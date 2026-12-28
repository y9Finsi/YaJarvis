//! W5 local text-to-PCM adapter. Never accepts captured speech, user-supplied
//! executable paths, shell commands, network fallback, or persistent audio.
use std::{path::{Path, PathBuf}, process::Stdio, time::{Duration,Instant}};
use crate::ambient_tinyasr::{Part, Maintenance, Stage, idle, maintenance_busy, stream_parts, install_stage, verify_part};
use crate::engine::Engine;
use axum::body::Body;
use serde::{Deserialize, Serialize};
use sha2::{Digest,Sha256};
use tokio::{io::{AsyncReadExt, AsyncWriteExt}, process::Command};

pub(crate) const ID: &str = "local_espeak";
pub(crate) const NOTICE: &str = "Включаю временное участие в разговоре. Речь обрабатывается на колонке и не сохраняется. Скажите: не вмешивайся, чтобы остановить.";
const MAX_BYTES: usize = 1_048_576;
const MAX_SECONDS: usize = 16;
const PACKAGE_ID: &str = "espeak-ng-1.52.0-arm64-20261227";
const DIR: &str = "ambient-local-tts";
const READY: &str = "lite-tts-acceptance.json";
pub(crate) const PACKAGE_BYTES: usize = 9875867;
const PARTS: &[Part] = &[
Part {path:"espeak-ng",size:429872,sha:"8b41a137a975b0513f1dc24874624ece67035cff01c2fc763aa7cae174e6813e"},
Part {path:"espeak-ng-data/en_dict",size:168204,sha:"1053f74a34af38abb6fbd64b7838dacbc655a687c48ce1bb663d364a127b05de"},
Part {path:"espeak-ng-data/ru_dict",size:8538195,sha:"5fe35e079e1fc44feed6429acd8c12e4cd974ad43e96f1968018c4d92a6dddd6"},
Part {path:"espeak-ng-data/intonations",size:2312,sha:"031a105bf6bb2ebcd73a2c579ccfb42469b27266db0078af65ae298fd3588b21"},
Part {path:"espeak-ng-data/phondata",size:554740,sha:"a0b643b155cb6b12628d9e7865b57d9fca0d35844614f2594a5e009c80c80bb4"},
Part {path:"espeak-ng-data/phondata-manifest",size:21866,sha:"252ddec97d5cdd47c983a0db71f82fb3635c3b1b222b070f1db32d7943f426b2"},
Part {path:"espeak-ng-data/phonindex",size:43316,sha:"384e5fa6f714ba5356c58008249b78699c31c1ad044b243068d263fb806b7d73"},
Part {path:"espeak-ng-data/phontab",size:58652,sha:"1b40690667e1e9aa1ba5e5234773c799e7e72ea751426e5150423d53c3f24fa2"},
Part {path:"espeak-ng-data/lang/zle/ru",size:57,sha:"9f52d00a279aaeaa45a786b4fd3a98b34e95fedbf823f8cdb9fecc1339751d3a"},
Part {path:"espeak-ng-data/lang/gmw/en",size:140,sha:"4605d5330801de3641c6e366d15f129ea1f5ffbce8722642aba01ace07ab9c83"},
Part {path:"licenses/COPYING",size:35147,sha:"8ceb4b9ee5adedde47b31e975c1d90c73ad27b6b165a1dcd80c7c545eb65b903"},
Part {path:"licenses/COPYING.APACHE",size:11358,sha:"cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30"},
Part {path:"licenses/COPYING.BSD2",size:1244,sha:"a8b0c1c7d7af6c0415c068be8cf373799d1a42b0707b79dc4ccfcaf593cd902d"},
Part {path:"licenses/COPYING.UCD",size:2788,sha:"be029c50df83105a810e391778b6edcb522d6cb4b4e142332aca54437a499bf7"},
Part {path:"PROVENANCE.md",size:2688,sha:"c28861f2374784b3fc91046c0c0ac55cf3905ae62b0796efb55caf8cb8e5a9ec"},
Part {path:"arm-synthesis-test.json",size:3836,sha:"f20a6ca09c89cfc8e0a3d7e67c70ee5e8b670a835e495f9a21102f3234d59e10"},
Part {path:"SHA256SUMS",size:1452,sha:"35b2a830ffc81c5cce0849414640180f8dbf0f3ddd11ce890cd9d22b63559bd0"},
];
const DIRS: &[&str] = &["espeak-ng-data","espeak-ng-data/lang","espeak-ng-data/lang/zle","espeak-ng-data/lang/gmw","licenses"];
const MAX_WALL_MS: u64 = 850;
fn platform()->bool {cfg!(all(target_os="linux",target_arch="aarch64"))}
fn enough_memory()->bool { std::fs::read_to_string("/proc/meminfo").ok().is_some_and(|s| memory_headroom(&s)) }
fn memory_headroom(s:&str)->bool {s.lines().find(|line|line.starts_with("MemAvailable:")).and_then(|line|line.split_whitespace().nth(1)?.parse::<u64>().ok()).is_some_and(|n|n>=32*1024)}
fn identity(root:&Path)->Option<String>{
    if !std::fs::symlink_metadata(root).ok()?.is_dir(){return None;}
    for sub in DIRS {if !std::fs::symlink_metadata(root.join(sub)).ok()?.is_dir(){return None;}}
    // Reject unexpected paths (e.g. data or voice additions). The sole optional
    // runtime file is our receipt; no uploaded path is interpreted.
    for sub in std::iter::once("").chain(DIRS.iter().copied()) {
        let parent=root.join(sub);
        for entry in std::fs::read_dir(&parent).ok()? {
            let entry=entry.ok()?;let path=entry.path();let rel=path.strip_prefix(root).ok()?.to_str()?;
            if rel!=READY && !DIRS.contains(&rel) && !PARTS.iter().any(|p|p.path==rel){return None;}
        }
    }
    let mut hash=Sha256::new();hash.update(PACKAGE_ID.as_bytes());
    for part in PARTS {
        let meta=std::fs::symlink_metadata(root.join(part.path)).ok()?;
        if !meta.is_file() || meta.len()!=part.size as u64{return None;}
        #[cfg(unix)] { use std::os::unix::fs::MetadataExt;
            let exec=meta.mode()&0o111!=0;
            if exec!=(part.path=="espeak-ng") || meta.nlink()!=1{return None;}
            hash.update(meta.dev().to_le_bytes());hash.update(meta.ino().to_le_bytes());hash.update(meta.mode().to_le_bytes());hash.update(meta.ctime().to_le_bytes());hash.update(meta.ctime_nsec().to_le_bytes());
        }
        hash.update(meta.len().to_le_bytes());hash.update(meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos().to_le_bytes());
    }
    Some(hex::encode(hash.finalize()))
}
fn verify_package(root:&Path)->bool {identity(root).is_some() && PARTS.iter().all(|p|verify_part(root,*p))}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {package:String,identity:String,wall_ms:u64,rate:usize,samples:usize,peak:u16}
impl Receipt {fn eligible(&self)->bool {self.wall_ms<=MAX_WALL_MS && self.rate==16000 && self.samples>0 && self.samples<=self.rate*MAX_SECONDS && self.peak>0}}
fn receipt(root:&Path,id:&str)->Option<Receipt>{
    let path=root.join(READY);let meta=std::fs::symlink_metadata(&path).ok()?;if !meta.is_file()||meta.len()>2048{return None;}
    let r:Receipt=serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    (r.package==PACKAGE_ID&&r.identity==id&&r.eligible()).then_some(r)
}
pub(crate) fn capability(data:&Path)->serde_json::Value {
    let root=data.join(DIR);let id=identity(&root);let accepted=id.as_deref().and_then(|id|receipt(&root,id));
    let state=if !platform(){"unsupported_platform"}else if id.is_none(){"package_missing"}else if accepted.is_none(){"selftest_required"}else{"ready"};
    serde_json::json!({"package":PACKAGE_ID,"bytes":PACKAGE_BYTES,"state":state,"maintenance_busy":maintenance_busy(),"memory_headroom":enough_memory(),"metrics":accepted.map(|r|serde_json::json!({"wall_ms":r.wall_ms,"rate":r.rate,"samples":r.samples,"peak":r.peak}))})
}
pub(crate) async fn install(e:&Engine,body:Body,replace:bool,authorized:impl Fn()->bool)->Result<(),&'static str>{
    let _guard=Maintenance::acquire()?;
    if !platform(){return Err("Локальный голос поддерживается только на ARM64 Linux.");}
    if !authorized()||!idle(e){return Err("Колонка занята, сначала остановите фоновое разрешение.");}
    let dest=e.data.join(DIR);let prior=e.data.join("ambient-local-tts.previous");
    if std::fs::symlink_metadata(&dest).is_ok() && (!replace || identity(&dest).is_none()){return Err("Неизвестный или существующий пакет голосового синтеза; автоматической замены нет.");}
    if std::fs::symlink_metadata(&prior).is_ok(){return Err("Резервная копия уже существует; замена остановлена.");}
    if crate::plugins::install::free_mb(&e.data)<(PACKAGE_BYTES as u64/(1024*1024)+16){return Err("Недостаточно места для локального голоса.");}
    let stage=e.data.join(format!("ambient-local-tts.stage-{}",crate::settings::rand_hex(16)));
    let mut dirs=std::fs::DirBuilder::new();#[cfg(unix)]{use std::os::unix::fs::DirBuilderExt;dirs.mode(0o700);}
    dirs.create(&stage).map_err(|_|"Не удалось создать временный каталог.")?;let stage=Stage(stage);
    for sub in DIRS {dirs.create(stage.0.join(sub)).map_err(|_|"Не удалось создать каталог пакета.")?;}
    stream_parts(&stage.0,body,PARTS,||authorized()&&idle(e)).await?;
    if !authorized()||!idle(e)||identity(&stage.0).is_none(){return Err("Установка прервана.");}
    install_stage(&stage.0,&dest,&prior,replace)
}
pub(crate) async fn selftest(e:&Engine,authorized:impl Fn()->bool)->Result<serde_json::Value,&'static str>{
    let _guard=Maintenance::acquire()?;
    if !platform(){return Err("Локальный голос поддерживается только на ARM64 Linux.");}
    if !authorized()||!idle(e)||!enough_memory(){return Err("Колонка занята или недостаточно оперативной памяти.");}
    let root=e.data.join(DIR);let id=identity(&root).ok_or("Точный пакет локального голоса не установлен.")?;
    let old=root.join(READY);if std::fs::symlink_metadata(&old).is_ok(){std::fs::remove_file(&old).map_err(|_|"Не удалось сбросить результат проверки.")?;}
    let checked=root.clone();if !tokio::task::spawn_blocking(move||verify_package(&checked)).await.unwrap_or(false)||identity(&root).as_deref()!=Some(&id){return Err("Пакет не соответствует контрольным суммам.");}
    if !authorized()||!idle(e)||!enough_memory(){return Err("Проверка отменена.");}
    let voice=LocalVoice{root:root.clone(),identity:id.clone()};let start=Instant::now();let fut=voice.render_inner(NOTICE);tokio::pin!(fut);
    let pcm=loop{tokio::select!{value=&mut fut=>break value.ok_or("Локальный голос не завершил синтез. Фон не включён.")?,
        _=tokio::time::sleep(Duration::from_millis(25))=>{if !authorized()||!idle(e)||!enough_memory()||start.elapsed()>Duration::from_millis(MAX_WALL_MS){return Err("Офлайн-проверка прервана.");}}}};
    let r=Receipt{package:PACKAGE_ID.into(),identity:id.clone(),wall_ms:start.elapsed().as_millis() as u64,rate:pcm.rate,samples:pcm.samples.len(),peak:pcm.samples.iter().map(|x|x.unsigned_abs()).max().unwrap_or(0)};
    drop(pcm);
    if !authorized()||!idle(e)||identity(&root).as_deref()!=Some(&id){return Err("Проверка отменена.");}
    let pass=r.eligible();let result=serde_json::json!({"pass":pass,"wall_ms":r.wall_ms,"rate":r.rate,"samples":r.samples,"peak":r.peak});
    if pass{
        let tmp=root.join(format!("lite-tts-acceptance.{}.tmp",crate::settings::rand_hex(8)));
        let mut opt=std::fs::OpenOptions::new();opt.write(true).create_new(true);#[cfg(unix)]{use std::os::unix::fs::OpenOptionsExt;opt.mode(0o600);}
        let mut file=opt.open(&tmp).map_err(|_|"Не удалось сохранить результат проверки.")?;
        use std::io::Write;let wrote=(||{file.write_all(&serde_json::to_vec(&r).map_err(std::io::Error::other)?)?;file.sync_all()?;std::fs::rename(&tmp,&old)})();
        if wrote.is_err(){let _=std::fs::remove_file(&tmp);return Err("Не удалось записать результат проверки.");}
    }
    Ok(result)
}


#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct LocalVoice {
    root: PathBuf,
    identity: String,
}

pub(crate) struct Pcm {
    pub(crate) samples: Vec<i16>,
    pub(crate) rate: usize,
}

impl Pcm {
    fn to_speaker_rate(self) -> Self {
        // Current Station voice path uses a 16kHz mono source. Preserve
        // duration without relying on the hardware's nonstandard-rate support.
        const TARGET: usize = 16000;
        if self.rate == TARGET { return self; }
        let n = self.samples.len() * TARGET / self.rate;
        let mut samples = Vec::with_capacity(n);
        for i in 0..n {
            let phase = i * self.rate;
            let start = phase / TARGET;
            let fraction = (phase % TARGET) as i32;
            let left = self.samples[start] as i32;
            let right = self.samples.get(start + 1).copied().unwrap_or(left as i16) as i32;
            samples.push((left + (right - left) * fraction / TARGET as i32) as i16);
        }
        Self { samples, rate: TARGET }
    }
}

impl Drop for Pcm {
    fn drop(&mut self) {
        self.samples.fill(0);
    }
}

impl LocalVoice {
    /// A separately provisioned local runtime. Never discover an executable
    /// through PATH; the app's package install directory is its trust boundary.
    pub(crate) fn configured(data: &Path) -> Option<Self> {
        if !platform() || maintenance_busy(){return None;}
        let root=data.join(DIR);let id=identity(&root)?;receipt(&root,&id)?;
        Some(Self { root, identity:id })
    }

    pub(crate) async fn render(&self, approved_line: &str) -> Option<Pcm> {
        if maintenance_busy() || !enough_memory() || identity(&self.root).as_deref()!=Some(&self.identity) || receipt(&self.root,&self.identity).is_none(){return None;}
        let pcm=self.render_inner(approved_line).await?;
        if maintenance_busy() || identity(&self.root).as_deref()!=Some(&self.identity) || receipt(&self.root,&self.identity).is_none(){return None;}
        Some(pcm)
    }

    async fn render_inner(&self, approved_line: &str) -> Option<Pcm> {
        if approved_line.trim().is_empty()
            || approved_line.chars().count() > crate::ambient_speech::MAX_CANDIDATE_LINE_CHARS
            || approved_line.chars().any(char::is_control)
        {
            return None;
        }
        tokio::time::timeout(Duration::from_millis(850), async {
            let mut proc = Command::new(self.root.join("espeak-ng"));
            // Fixed arguments, no markup or implicit cloud model. The selected
            // data directory is private to the installed package.
            proc.arg("--stdout").arg("--stdin").arg("-v").arg("ru")
                .arg(format!("--path={}", self.root.display()))
                .env_clear().stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
                .current_dir(&self.root).kill_on_drop(true);
            // The pinned synthesizer has a small measured working set. Limit
            // unexpected resource use in addition to the wall-time deadline.
            #[cfg(target_os="linux")]
            unsafe {
                use std::os::unix::process::CommandExt;
                proc.as_std_mut().pre_exec(|| {
                    let mem=libc::rlimit{rlim_cur:64*1024*1024,rlim_max:64*1024*1024};
                    let cpu=libc::rlimit{rlim_cur:1,rlim_max:2};
                    if libc::setrlimit(libc::RLIMIT_AS,&mem)!=0 || libc::setrlimit(libc::RLIMIT_CPU,&cpu)!=0 {return Err(std::io::Error::last_os_error());}
                    Ok(())
                });
            }
            let mut proc = proc.spawn().ok()?;
            let mut input = proc.stdin.take()?;
            input.write_all(approved_line.as_bytes()).await.ok()?;
            drop(input);
            let mut bytes = Vec::new();
            proc.stdout.take()?.take((MAX_BYTES + 1) as u64).read_to_end(&mut bytes).await.ok()?;
            if bytes.len() > MAX_BYTES || !proc.wait().await.ok()?.success() { return None; }
            let pcm=parse_pcm_wave(&bytes).map(Pcm::to_speaker_rate);bytes.fill(0);pcm
        }).await.ok().flatten()
    }
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

fn parse_pcm_wave(bytes: &[u8]) -> Option<Pcm> {
    if bytes.get(..4)? != b"RIFF" || bytes.get(8..12)? != b"WAVE" { return None; }
    let mut at = 12usize;
    let mut rate = None;
    while at.checked_add(8)? <= bytes.len() {
        let kind = bytes.get(at..at + 4)?;
        let size = usize::try_from(u32_at(bytes, at + 4)?).ok()?;
        let begin = at.checked_add(8)?;
        match kind {
            b"fmt " if rate.is_none() && size >= 16 => {
                if u16_at(bytes, begin)? != 1 || u16_at(bytes, begin + 2)? != 1
                    || u16_at(bytes, begin + 14)? != 16 || u16_at(bytes, begin + 12)? != 2
                { return None; }
                let sample_rate = u32_at(bytes, begin + 4)? as usize;
                if !matches!(sample_rate, 16000 | 22050 | 24000) { return None; }
                rate = Some(sample_rate);
            }
            b"data" => {
                let sample_rate = rate?;
                // eSpeak stdout leaves a sentinel length because its output is
                // a pipe. EOF is authoritative only for that documented form.
                let size = if size >= 0x7fff_0000 && size <= 0x7fff_ffff {
                    bytes.len().checked_sub(begin)?
                } else { size };
                if size == 0 || size % 2 != 0 || size / 2 > sample_rate * MAX_SECONDS { return None; }
                let data = bytes.get(begin..begin.checked_add(size)?)?;
                let samples = data.chunks_exact(2).map(|p| i16::from_le_bytes([p[0], p[1]])).collect::<Vec<_>>();
                if !samples.iter().any(|&v| v != 0) { return None; }
                return Some(Pcm { samples, rate: sample_rate });
            }
            _ => {}
        }
        at = begin.checked_add(size)?.checked_add(size & 1)?;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinned_package_and_receipt_bounds() {
        assert_eq!(PARTS.iter().map(|p|p.size).sum::<usize>(),PACKAGE_BYTES);
        assert_eq!(PARTS.len(),17);
        assert!(memory_headroom("MemAvailable: 32768 kB"));
        assert!(!memory_headroom("MemAvailable: 32767 kB"));
        let mut r=Receipt{package:PACKAGE_ID.into(),identity:"fixture".into(),wall_ms:100,rate:16000,samples:120000,peak:5};
        assert!(r.eligible());r.wall_ms=851;assert!(!r.eligible());r.wall_ms=100;r.peak=0;assert!(!r.eligible());
        r.peak=5;r.samples=16000*17;assert!(!r.eligible());
    }

    #[cfg(unix)]
    #[test]
    fn synthetic_layout_is_not_an_accepted_package_and_receipt_revokes_on_change() {
        use std::{fs,os::unix::fs::PermissionsExt,io::Write};
        let path=std::env::temp_dir().join(format!("jarvis-tts-fixture-{}",crate::settings::rand_hex(8)));
        fs::create_dir(&path).unwrap();let stage=Stage(path.clone());
        for dir in DIRS{fs::create_dir(path.join(dir)).unwrap();}
        for p in PARTS{let f=fs::File::create(path.join(p.path)).unwrap();f.set_len(p.size as u64).unwrap();fs::set_permissions(path.join(p.path),fs::Permissions::from_mode(if p.path=="espeak-ng"{0o700}else{0o600})).unwrap();}
        let id=identity(&path).unwrap();assert!(!verify_package(&path));assert!(receipt(&path,&id).is_none());
        let r=Receipt{package:PACKAGE_ID.into(),identity:id.clone(),wall_ms:50,rate:16000,samples:124000,peak:100};
        fs::write(path.join(READY),serde_json::to_vec(&r).unwrap()).unwrap();assert!(receipt(&path,&id).is_some());
        fs::OpenOptions::new().write(true).open(path.join("espeak-ng-data/lang/zle/ru")).unwrap().write_all(b"x").unwrap();
        let next=identity(&path).unwrap();assert_ne!(id,next);assert!(receipt(&path,&next).is_none());
        fs::write(path.join("extra"),b"x").unwrap();assert!(identity(&path).is_none());
        drop(stage);
    }

    fn wav(size: u32) -> Vec<u8> {
        let mut b = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
        b.extend_from_slice(&22050u32.to_le_bytes());
        b.extend_from_slice(&44100u32.to_le_bytes());
        b.extend_from_slice(&[2, 0, 16, 0]);
        b.extend_from_slice(b"data");
        b.extend_from_slice(&size.to_le_bytes());
        b.extend_from_slice(&[0x01, 0x02, 0xfe, 0xff]);
        b
    }

    #[test]
    fn espeak_local_pcm_and_streamed_riff_length() {
        for size in [4, 0x7fff_f000] {
            let p = parse_pcm_wave(&wav(size)).unwrap();
            assert_eq!(p.rate, 22050);
            assert_eq!(p.samples, [513, -2]);
        }
    }

    #[test]
    fn rejects_silent_truncated_or_unsupported_audio() {
        for size in [0, 3, 5, 0xffff_ffff] {
            assert!(parse_pcm_wave(&wav(size)).is_none());
        }
        let mut b = wav(4);
        b[44..].fill(0);
        assert!(parse_pcm_wave(&b).is_none());
        b = wav(4);
        b[22] = 2;
        assert!(parse_pcm_wave(&b).is_none());
        b = wav(4);
        b.truncate(39);
        assert!(parse_pcm_wave(&b).is_none());
    }
}
