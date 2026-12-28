//! Optional pinned offline recognizer, separately installed by the owner panel.
//! No capture, network, shell, new voice route or transcript persistence here.
use crate::engine::Engine;
use axum::body::Body;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{io::Read, path::{Path, PathBuf}, process::Stdio, sync::atomic::{AtomicBool, Ordering}, time::{Duration, Instant}};
use tokio::{io::{AsyncReadExt,AsyncWriteExt}, process::Command};

pub(crate) const ID: &str = "local_tinyasr";
const DIR: &str = "ambient-tinyasr";
const READY: &str = "lite-acceptance.json";
const MAX_PCM: usize = 9*16000;
const MAX_TEXT: usize = 4096;
const MAX_RSS_KIB: u64 = 100*1024;
const MIN_MEM_KIB: u64 = 128*1024;
const MAX_WALL_MS: u64 = 1200; // keep 300ms of existing 1.5s STT budget for orchestration
const PACKAGE_ID: &str = "tinyasr-v10-ru-20261227";
static MAINTENANCE: AtomicBool = AtomicBool::new(false);
#[derive(Clone, Copy)]
pub(crate) struct Part { pub(crate) path: &'static str, pub(crate) size: usize, pub(crate) sha: &'static str }
const PARTS: &[Part] = &[
    Part {path:"tinyasr-worker",size:999168,sha:"d9d0c5d684d5278621deed15d68f54ef5226bc0c9a7c4d028f77d68434bd23e9"},
    Part {path:"models/en-ru-uk.tzf",size:38257705,sha:"78ab8bfdf294829dcc804ec9403283bb9ce4e69483ea59812c49ea5934b7ee69"},
    Part {path:"models/silero_vad.onnx",size:2204103,sha:"f6f4407b41e05e277e7f5cfd9b9ae957b1dfe763c6076a934734c0b448e09b31"},
    Part {path:"fixtures/synthetic-ru.pcm",size:234742,sha:"d85117713c5af58ee588e6a7a533a3a74cbac5ed75fb91228737dea942801431"},
];
pub(crate) const PACKAGE_BYTES: usize = 999168+38257705+2204103+234742;

pub(crate) fn maintenance_busy() -> bool { MAINTENANCE.load(Ordering::Acquire) }
pub(crate) struct Maintenance;
impl Maintenance {
    pub(crate) fn acquire() -> Result<Self,&'static str> {
        MAINTENANCE.compare_exchange(false,true,Ordering::AcqRel,Ordering::Acquire)
            .map(|_| Self).map_err(|_|"Уже идёт установка или офлайн-проверка локального пакета.")
    }
}
impl Drop for Maintenance { fn drop(&mut self) { MAINTENANCE.store(false,Ordering::Release); } }
pub(crate) fn idle(e: &Engine) -> bool {
    !e.talking() && !e.player.playing() && !e.music.playing() && !e.music.alice_playing()
        && !e.timers.is_ringing() && !crate::multiroom::house::on_call() && !e.is_private_mode()
        && !e.ambient_policy.lock().unwrap().grant.is_active(Engine::now_ms())
}
fn memory_headroom(meminfo:&str)->bool {
    meminfo.lines().find(|l|l.starts_with("MemAvailable:"))
        .and_then(|s|s.split_whitespace().nth(1)?.parse::<u64>().ok()).is_some_and(|n|n>=MIN_MEM_KIB)
}
fn enough_memory() -> bool {std::fs::read_to_string("/proc/meminfo").ok().is_some_and(|s|memory_headroom(&s))}

/// Package identity uses only file metadata on the hot path. Full fixed SHA256
/// checks precede acceptance; replacing any file changes its generation.
fn identity(root: &Path) -> Option<String> {
    if !std::fs::symlink_metadata(root).ok()?.is_dir() {return None;}
    for sub in ["models","fixtures"] {if !std::fs::symlink_metadata(root.join(sub)).ok()?.is_dir(){return None;}}
    let mut hash=Sha256::new(); hash.update(PACKAGE_ID.as_bytes());
    for part in PARTS {
        let meta=std::fs::symlink_metadata(root.join(part.path)).ok()?;
        if !meta.is_file() || meta.len()!=part.size as u64 {return None;}
        #[cfg(unix)] {
            use std::os::unix::fs::MetadataExt;
            if part.path=="tinyasr-worker" && meta.mode() & 0o100 == 0 {return None;}
            hash.update(meta.dev().to_le_bytes()); hash.update(meta.ino().to_le_bytes());
            hash.update(meta.mode().to_le_bytes()); hash.update(meta.ctime().to_le_bytes());
            hash.update(meta.ctime_nsec().to_le_bytes());
        }
        hash.update(meta.len().to_le_bytes());
        hash.update(meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos().to_le_bytes());
    }
    Some(hex::encode(hash.finalize()))
}
pub(crate) fn verify_part(root:&Path, part:Part) -> bool {
    let Ok(mut f)=std::fs::File::open(root.join(part.path)) else{return false;};
    let mut h=Sha256::new(); let mut remaining=part.size;let mut buf=[0u8;32*1024];
    while remaining>0 {let cap=remaining.min(buf.len());let Ok(n)=f.read(&mut buf[..cap]) else{return false;};if n==0{return false;}
        h.update(&buf[..n]);remaining-=n;}
    let mut trailing=[0u8;1];f.read(&mut trailing).ok()==Some(0) && hex::encode(h.finalize())==part.sha
}
fn verify_package(root:&Path) -> bool { identity(root).is_some() && PARTS.iter().all(|p|verify_part(root,*p)) }
#[derive(Debug,Clone,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Metrics { abi:u32, pass:bool, load_ms:u64, process_ms:u64, rss_kib:Option<u64> }
impl Metrics { fn eligible(&self,wall_ms:u64)->bool { self.abi==10 && self.pass && self.rss_kib.is_some_and(|rss|rss>0 && rss<=MAX_RSS_KIB)
    && self.load_ms.saturating_add(self.process_ms)<=wall_ms && wall_ms<=MAX_WALL_MS }}
#[derive(Debug,Clone,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt { package:String, identity:String, wall_ms:u64, metrics:Metrics }
fn receipt(root:&Path, id:&str)->Option<Receipt> {
    let file=root.join(READY);let meta=std::fs::symlink_metadata(&file).ok()?;
    if !meta.is_file() || meta.len()>2048{return None;}
    let r:Receipt=serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
    (r.package==PACKAGE_ID && r.identity==id && r.metrics.eligible(r.wall_ms)).then_some(r)
}
fn platform()->bool {cfg!(all(target_os="linux",target_arch="aarch64"))}
fn root(data:&Path)->PathBuf {data.join(DIR)}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub(crate) struct Fingerprint([u8;32]);
pub(crate) fn configured(data:&Path)->Option<Fingerprint>{
    if !platform() || maintenance_busy(){return None;}
    let root=root(data);let id=identity(&root)?;receipt(&root,&id)?;
    Some(Fingerprint(hex::decode(id).ok()?.try_into().ok()?))
}
pub(crate) fn destination(id:Fingerprint)->String {format!("TinyASR на колонке, локально, русский, пакет {}",hex::encode(id.0))}
pub(crate) fn capability(data:&Path)->serde_json::Value {
    let root=root(data);let id=identity(&root);let accepted=id.as_deref().and_then(|id|receipt(&root,id));
    let state=if !platform(){"unsupported_platform"}else if id.is_none(){"package_missing"}else if accepted.is_none(){"selftest_required"}else{"ready"};
    serde_json::json!({"package":PACKAGE_ID,"bytes":PACKAGE_BYTES,"state":state,"maintenance_busy":maintenance_busy(),"memory_headroom":enough_memory(),
        "metrics":accepted.map(|r|serde_json::json!({"wall_ms":r.wall_ms,"load_ms":r.metrics.load_ms,"process_ms":r.metrics.process_ms,"rss_kib":r.metrics.rss_kib}))})
}
struct WipeBytes(Vec<u8>);
impl Drop for WipeBytes {fn drop(&mut self){for b in &mut self.0{unsafe{std::ptr::write_volatile(b,0)}}}}
struct WipeBlock([u8;1280]);
impl Drop for WipeBlock {fn drop(&mut self){for b in &mut self.0{unsafe{std::ptr::write_volatile(b,0)}}}}
async fn process(root:&Path, mode:&str, pcm:Option<&[i16]>, cap:usize)->Option<Vec<u8>> {
    let mut cmd=Command::new(root.join("tinyasr-worker"));
    cmd.arg(mode).env_clear().current_dir(root).kill_on_drop(true).stdout(Stdio::piped()).stderr(Stdio::null());
    cmd.stdin(if pcm.is_some(){Stdio::piped()}else{Stdio::null()});
    let mut child=cmd.spawn().ok()?;
    if let Some(pcm)=pcm {
        let mut input=child.stdin.take()?;
        let mut bytes=WipeBlock([0u8;1280]);
        for chunk in pcm.chunks(640) {for (s,b) in chunk.iter().zip(bytes.0.chunks_exact_mut(2)){b.copy_from_slice(&s.to_le_bytes());}
            let result=input.write_all(&bytes.0[..chunk.len()*2]).await;bytes.0.fill(0);result.ok()?;}
        drop(input);
    }
    let mut out=WipeBytes(Vec::new());child.stdout.take()?.take((cap+1) as u64).read_to_end(&mut out.0).await.ok()?;
    if out.0.len()>cap || !child.wait().await.ok()?.success(){return None;}
    Some(std::mem::take(&mut out.0))
}
pub(crate) async fn recognize(data:&Path,id:Fingerprint,pcm:&[i16])->Option<String>{
    if pcm.is_empty() || pcm.len()>MAX_PCM || !enough_memory() || configured(data)!=Some(id){return None;}
    let bytes=tokio::time::timeout(Duration::from_millis(1400),process(&root(data),"decode",Some(pcm),MAX_TEXT+1)).await.ok()??;
    if configured(data)!=Some(id){let mut b=bytes;b.fill(0);return None;}
    // Worker returns only a finalized opaque string. Existing W5 EphemeralText
    // owns this allocation and zeroes it; never enter a command/model tool path.
    let mut text=match String::from_utf8(bytes){Ok(text)=>text,Err(error)=>{drop(WipeBytes(error.into_bytes()));return None;}};
    if text.ends_with('\n'){text.pop();}
    if text.is_empty() || text.chars().any(char::is_control) {drop(WipeBytes(text.into_bytes()));return None;}
    Some(text)
}
pub(crate) async fn probe(e:&Engine,id:Fingerprint)->bool {
    if !idle(e) || !enough_memory() || configured(&e.data)!=Some(id){return false;}
    let root=root(&e.data);let future=process(&root,"probe",None,64);tokio::pin!(future);let start=Instant::now();
    let result=loop {tokio::select!{value=&mut future=>break value,
        _=tokio::time::sleep(Duration::from_millis(25))=>{if !idle(e) || maintenance_busy() || start.elapsed()>Duration::from_millis(1400){return false;}}}};
    result.is_some_and(|b|b==b"tinyasr-v10-ru\n") && idle(e) && configured(&e.data)==Some(id)
}
pub(crate) async fn selftest(e:&Engine,authorized:impl Fn()->bool)->Result<serde_json::Value,&'static str>{
    let _guard=Maintenance::acquire()?;
    if !platform(){return Err("TinyASR поддерживается только на ARM64 Linux.");}
    if !authorized() || !idle(e){return Err("Колонка занята, сначала остановите фоновое разрешение.");}
    if !enough_memory(){return Err("Недостаточно свободной оперативной памяти для TinyASR.");}
    let root=root(&e.data);let id=identity(&root).ok_or("Пакет TinyASR не установлен.")?;
    let old=root.join(READY);if old.exists(){std::fs::remove_file(&old).map_err(|_|"Не удалось сбросить результат проверки.")?;}
    let checked=root.clone();
    if !tokio::task::spawn_blocking(move||verify_package(&checked)).await.unwrap_or(false) || identity(&root).as_deref()!=Some(&id){return Err("Пакет не соответствует контрольным суммам.");}
    if !authorized() || !idle(e) || !enough_memory(){return Err("Проверка отменена: колонка занята или недостаточно памяти.");}
    let start=Instant::now();let fut=process(&root,"selftest",None,512);tokio::pin!(fut);
    let bytes=loop {tokio::select! {ret=&mut fut=>break ret.ok_or("Распознавание тестовой фразы не завершилось.")?,
        _=tokio::time::sleep(Duration::from_millis(25))=>{if !authorized() || !idle(e) || start.elapsed()>Duration::from_secs(4){return Err("Офлайн-проверка прервана.");}}}};
    let wall_ms=start.elapsed().as_millis() as u64;
    let metrics:Metrics=serde_json::from_slice(&bytes).map_err(|_|"Некорректный результат проверки TinyASR.")?;
    let report=serde_json::json!({"pass":metrics.eligible(wall_ms),"wall_ms":wall_ms,"load_ms":metrics.load_ms,"process_ms":metrics.process_ms,"rss_kib":metrics.rss_kib});
    if !authorized() || !idle(e) || identity(&root).as_deref()!=Some(&id) {return Err("Проверка отменена, разрешение не выдано.");}
    if metrics.eligible(wall_ms) {
        let r=Receipt{package:PACKAGE_ID.into(),identity:id,wall_ms,metrics};
        let tmp=root.join(format!("lite-acceptance.{}.tmp",crate::settings::rand_hex(8)));
        let mut opt=std::fs::OpenOptions::new();opt.write(true).create_new(true);#[cfg(unix)] {use std::os::unix::fs::OpenOptionsExt;opt.mode(0o600);}
        let file=opt.open(&tmp).map_err(|_|"Не удалось сохранить результат проверки.")?;
        use std::io::Write;
        let mut file=file;let result=(||{file.write_all(&serde_json::to_vec(&r).map_err(std::io::Error::other)?)?;file.sync_all()?;std::fs::rename(&tmp,&old)})();
        if result.is_err(){let _=std::fs::remove_file(&tmp);return Err("Не удалось записать результат проверки.");}
    }
    Ok(report)
}

pub(crate) struct Stage(pub(crate) PathBuf);
impl Drop for Stage {fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}
struct PartDigest{remaining:usize,hash:Sha256}
impl PartDigest{
    fn new(part:Part)->Self{Self{remaining:part.size,hash:Sha256::new()}}
    fn push(&mut self,bytes:&[u8])->Result<usize,&'static str>{let n=bytes.len().min(self.remaining);self.hash.update(&bytes[..n]);self.remaining-=n;Ok(n)}
    fn valid(self,part:Part)->bool{self.remaining==0 && hex::encode(self.hash.finalize())==part.sha}
}
pub(crate) async fn stream_parts(stage:&Path, body:Body, parts:&[Part], authorized:impl Fn()->bool)->Result<(),&'static str>{
    let mut stream=body.into_data_stream();let mut pending=axum::body::Bytes::new();
    let started=Instant::now();
    for &part in parts {
        let path=stage.join(part.path);let mut opt=tokio::fs::OpenOptions::new();opt.write(true).create_new(true);
        #[cfg(unix)] {opt.mode(if matches!(part.path,"tinyasr-worker"|"espeak-ng"){0o700}else{0o600});}
        let mut file=opt.open(path).await.map_err(|_|"Не удалось сохранить пакет.")?;
        let mut digest=PartDigest::new(part);
        while digest.remaining>0 {
            if !authorized() || started.elapsed()>Duration::from_secs(90){return Err("Установка прервана.");}
            if pending.is_empty(){pending=tokio::time::timeout(Duration::from_secs(3),stream.next()).await
                .map_err(|_|"Поток установки прерван.")?.ok_or("Неполный пакет.")?.map_err(|_|"Поток установки прерван.")?;continue;}
            let n=digest.push(&pending)?;file.write_all(&pending.split_to(n)).await.map_err(|_|"Не удалось записать пакет.")?;
        }
        if !digest.valid(part){return Err("Контрольная сумма пакета не совпадает.");}
        file.sync_all().await.map_err(|_|"Не удалось сохранить пакет.")?;
    }
    if !pending.is_empty(){return Err("Лишние байты в пакете.");}
    loop {match tokio::time::timeout(Duration::from_secs(3),stream.next()).await.map_err(|_|"Поток установки прерван.")? {
        None=>break,Some(Ok(b)) if b.is_empty()=>continue,_=>return Err("Лишние байты в пакете.")}}
    if !authorized(){return Err("Установка прервана.");}Ok(())
}
pub(crate) fn install_stage(stage:&Path,dest:&Path,prior:&Path,replace:bool)->Result<(),&'static str>{
    let existing=std::fs::symlink_metadata(dest).ok();
    if existing.is_some() && (!replace || !existing.as_ref().is_some_and(|m|m.is_dir())){return Err("Пакет уже установлен или каталог недопустим.");}
    if existing.is_some() && std::fs::symlink_metadata(prior).is_ok(){return Err("Предыдущая копия уже существует; замена остановлена.");}
    if existing.is_some(){std::fs::rename(dest,prior).map_err(|_|"Не удалось сохранить предыдущий пакет.")?;}
    if std::fs::rename(stage,dest).is_err(){
        if existing.is_some() && std::fs::rename(prior,dest).is_err(){return Err("Установка остановлена; прежний пакет сохранён для восстановления.");}
        return Err("Не удалось установить пакет.");
    }
    Ok(())
}
pub(crate) async fn install(e:&Engine,body:Body,replace:bool,authorized:impl Fn()->bool)->Result<(),&'static str>{
    let _guard=Maintenance::acquire()?;
    if !platform(){return Err("TinyASR поддерживается только на ARM64 Linux.");}
    if !authorized() || !idle(e){return Err("Колонка занята, сначала остановите фоновое разрешение.");}
    let dest=root(&e.data);let prior=e.data.join("ambient-tinyasr.previous");
    if std::fs::symlink_metadata(&dest).is_ok() && !replace{return Err("Пакет уже установлен; замена требует отдельного подтверждения.");}
    if std::fs::symlink_metadata(&prior).is_ok(){return Err("Резервная копия уже существует; замена остановлена.");}
    let free=crate::plugins::install::free_mb(&e.data);if free < (PACKAGE_BYTES as u64/(1024*1024)+16){return Err("Недостаточно места для TinyASR.");}
    let stage=e.data.join(format!("ambient-tinyasr.stage-{}",crate::settings::rand_hex(16)));
    let mut dirs=std::fs::DirBuilder::new();#[cfg(unix)] {use std::os::unix::fs::DirBuilderExt;dirs.mode(0o700);}
    dirs.create(&stage).map_err(|_|"Не удалось создать временный каталог.")?;let stage=Stage(stage);
    for sub in ["models","fixtures"]{dirs.create(stage.0.join(sub)).map_err(|_|"Не удалось создать каталог пакета.")?;}
    stream_parts(&stage.0,body,PARTS,||authorized() && idle(e)).await?;
    if !authorized() || !idle(e) || identity(&stage.0).is_none(){return Err("Установка прервана.");}
    // Never copy an acceptance receipt or automatically execute the recognizer.
    install_stage(&stage.0,&dest,&prior,replace)
}

#[cfg(test)]
mod tests{
    use super::*;
    const ONE:Part=Part{path:"part",size:3,sha:"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"};
    fn temp()->Stage{let p=std::env::temp_dir().join(format!("tinyasr-fixture-{}",crate::settings::rand_hex(8)));std::fs::create_dir(&p).unwrap();Stage(p)}
    #[tokio::test] async fn stream_exact_hash_size_partial_and_revocation(){
        for (body,allowed,ok) in [("abc",true,true),("abx",true,false),("ab",true,false),("abcd",true,false),("abc",false,false)]{
            let s=temp();assert_eq!(stream_parts(&s.0,Body::from(body),&[ONE],||allowed).await.is_ok(),ok);}
        let s=temp();let checks=std::cell::Cell::new(0);assert!(stream_parts(&s.0,Body::from("abc"),&[ONE],||{checks.set(checks.get()+1);checks.get()<2}).await.is_err());
    }
    #[test] fn replacement_cannot_overwrite_previous_and_failure_preserves_old(){
        let tmp=temp();let stage=tmp.0.join("stage");let dest=tmp.0.join("live");let prior=tmp.0.join("old");
        std::fs::create_dir(&dest).unwrap();std::fs::write(dest.join("original"),b"x").unwrap();
        assert!(install_stage(&stage,&dest,&prior,true).is_err());assert!(dest.join("original").exists());assert!(!prior.exists());
        std::fs::create_dir(&stage).unwrap();assert!(install_stage(&stage,&dest,&prior,false).is_err());
        assert!(install_stage(&stage,&dest,&prior,true).is_ok());assert!(prior.join("original").exists());
        std::fs::create_dir(&stage).unwrap();assert!(install_stage(&stage,&dest,&prior,true).is_err());
    }
    #[test] fn concurrent_maintenance_is_rejected(){let first=Maintenance::acquire().unwrap();assert!(Maintenance::acquire().is_err());drop(first);assert!(Maintenance::acquire().is_ok());}
    #[test] fn memory_headroom_and_package_bounds_are_fail_closed(){
        assert_eq!(PARTS.iter().map(|p|p.size).sum::<usize>(),PACKAGE_BYTES);
        assert!(memory_headroom("MemAvailable: 131072 kB"));assert!(!memory_headroom("MemAvailable: 131071 kB"));
        assert!(!memory_headroom("MemFree: 999999 kB"));assert!(!memory_headroom("MemAvailable: invalid kB"));
    }
    #[cfg(unix)]
    #[test] fn symlink_or_replaced_generation_cannot_reuse_receipt(){
        use std::os::unix::fs::{symlink,PermissionsExt};
        let tmp=temp();for dir in ["models","fixtures"]{std::fs::create_dir(tmp.0.join(dir)).unwrap();}
        for p in PARTS{let path=tmp.0.join(p.path);std::fs::File::create(&path).unwrap().set_len(p.size as u64).unwrap();
            if p.path=="tinyasr-worker"{std::fs::set_permissions(path,std::fs::Permissions::from_mode(0o700)).unwrap();}}
        let id=identity(&tmp.0).unwrap();let m=Metrics{abi:10,pass:true,load_ms:100,process_ms:200,rss_kib:Some(80*1024)};
        let rec=Receipt{package:PACKAGE_ID.into(),identity:id.clone(),wall_ms:400,metrics:m};
        std::fs::write(tmp.0.join(READY),serde_json::to_vec(&rec).unwrap()).unwrap();assert!(receipt(&tmp.0,&id).is_some());
        assert!(!verify_package(&tmp.0),"same-size wrong-content files must not pass test");
        std::fs::remove_file(tmp.0.join("tinyasr-worker")).unwrap();symlink(tmp.0.join("models/en-ru-uk.tzf"),tmp.0.join("tinyasr-worker")).unwrap();assert!(identity(&tmp.0).is_none());
        std::fs::remove_file(tmp.0.join("tinyasr-worker")).unwrap();let path=tmp.0.join("tinyasr-worker");std::fs::File::create(&path).unwrap().set_len(PARTS[0].size as u64).unwrap();std::fs::set_permissions(&path,std::fs::Permissions::from_mode(0o700)).unwrap();
        let new_id=identity(&tmp.0).unwrap();assert_ne!(id,new_id);assert!(receipt(&tmp.0,&new_id).is_none());
    }
    #[test] fn metric_gate_is_real_and_bounded(){
        let mut m=Metrics{abi:10,pass:true,load_ms:100,process_ms:200,rss_kib:Some(80*1024)};
        assert!(m.eligible(400));assert!(!m.eligible(1201));assert!(!m.eligible(200));m.rss_kib=None;assert!(!m.eligible(400));
        m.rss_kib=Some(101*1024);assert!(!m.eligible(400));m.rss_kib=Some(80*1024);m.pass=false;assert!(!m.eligible(400));
    }
}
