//! Сторонний Realtime-провайдер в плагине (#137). Ядро держит микрофон, плеер, журнал и
//! инструменты, плагин держит соединение с моделью (Qwen Realtime и т.п.).
//!
//! Ядро → плагин: `realtime.open`, `realtime.feed` (PCM 16 кГц, base64), `realtime.say`,
//! `realtime.close`. Плагин → ядро: `realtime.event` (речь, текст, голос, ошибки) и
//! `realtime.tool` (вызов инструмента Джарвиса, ответ — его результат).

use crate::{
    journal::Journal,
    plugins::{Host, Runtime},
    session::{Dialog, Session, queue_mic, take_mic},
    tools::Tools,
};
use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Condvar, LazyLock, Mutex, Weak,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{Receiver, SyncSender, sync_channel},
    },
    time::{Duration, Instant},
};

/// Сколько звука микрофона (16 кГц) уходит плагину за такт 20 мс.
const FEED_MAX: usize = 3200;
const OPEN_TIMEOUT: Duration = Duration::from_secs(20);
pub const READY_TIMEOUT: Duration = Duration::from_secs(OPEN_TIMEOUT.as_secs() + 3);
/// Частота голоса модели, если плагин не сказал свою.
const DEFAULT_RATE: usize = 24_000;
/// Кусок голоса в одном событии: не больше 2 с на 48 кГц.
const MAX_AUDIO_B64: usize = 400 * 1024;

/// Имена движков ядра: плагин с таким id не может стать Realtime-провайдером.
pub const RESERVED: &[&str] = &["", "live", "openai", "gemini", "grok", "eleven_realtime", "elevenlabs", "chatgpt", "classic"];

static SESSIONS: LazyLock<Mutex<HashMap<String, Weak<PluginVoice>>>> = LazyLock::new(Mutex::default);
type AudienceCb = Arc<dyn Fn(crate::ambient_policy::Audience) + Send + Sync>;
static AUDIENCE_CB: LazyLock<Mutex<Option<AudienceCb>>> = LazyLock::new(Mutex::default);

/// Регистрирует обработчик смены аудитории/говорящего (событие `speaker_changed` от W6).
pub fn set_audience_callback(cb: AudienceCb) {
    *AUDIENCE_CB.lock().unwrap() = Some(cb);
}

fn parse_speaker_changed_audience(v: &Value) -> Option<crate::ambient_policy::Audience> {
    use crate::ambient_policy::Audience;
    match v["audience"].as_str()? {
        // An identity is not proof of room occupancy or panel consent.
        "owner" | "known_speaker" | "unknown" => Some(Audience::Unknown),
        "guest" => Some(Audience::Guest),
        _ => None,
    }
}

/// Сюда не попадают история, память, продолжение фона или заметки биометрии.
pub(crate) fn foreground_instructions(prompt: &str, selected: Option<&str>, phrase: &str, language: &str) -> String {
    let builtin = match prompt {
        "bro" => crate::settings::BRO_PROMPT,
        _ => crate::settings::DEFAULT_PROMPT,
    };
    // Other providers get only public names, never a custom wake phrase.
    let name = match phrase.trim().to_lowercase().as_str() {
        "алиса" | "alice" => "Алиса",
        "яндекс" | "yandex" => "Яндекс",
        "джарвис" | "jarvis" | "" => crate::wake_profiles::DEFAULT_PHRASE,
        _ if selected.is_some() => phrase.trim(),
        _ => crate::wake_profiles::DEFAULT_PHRASE,
    };
    let persona = selected.filter(|p| !p.trim().is_empty()).unwrap_or(builtin)
        .replacen("Ты — Джарвис", &format!("Ты — «{name}»"), 1);
    let language = if language.is_empty() { "русском" } else { language };
    let mut text = format!(
        "{persona}\n\nПонимай речь на {language} языке и отвечай на {language}. Если не расслышал слово, переспроси, не придумывай сказанное. \
Если человек только позвал тебя или сделал паузу, дождись продолжения. Реагируй на прямое обращение. \
Не считай распознавание голоса разрешением на личные данные или действия. \
Не выдумывай личные данные, историю или результат инструмента. \
Для действий вызывай доступные инструменты и дождись результата. При явной просьбе замолчать вызови end_conversation и не отвечай вслух."
    );
    if name == "Алиса" {
        text.push_str(" Говори о себе в женском роде.");
    }
    text + &crate::rules::identity(name)
}

pub struct Open {
    pub host: Arc<Host>,
    pub plugin: String,
    pub tools: Arc<Tools>,
    pub journal: Arc<Journal>,
    pub music: Arc<crate::music::Music>,
    pub instructions: String,
    pub foreground_profile: Option<String>,
    pub voice: String,
    pub model: String,
    pub language: String,
    pub private_mode: bool,
}

pub struct PluginVoice {
    id: String,
    plugin: String,
    dialog: Dialog,
    rt: tokio::runtime::Handle,
    tools: Arc<Tools>,
    journal: Arc<Journal>,
    music: Arc<crate::music::Music>,
    pending: Mutex<Vec<i16>>,
    out_tx: Mutex<Option<SyncSender<Vec<i16>>>>,
    out_rx: Mutex<Option<Receiver<Vec<i16>>>>,
    rate: AtomicUsize,
    provider: Mutex<Option<Runtime>>,
    started: Mutex<Option<Receiver<Result<(), String>>>>,
    cancelled: AtomicBool,
    interrupted: AtomicBool,
    first_audio: AtomicBool,
    reply_audio_seen: AtomicBool,
    input_overflow: AtomicUsize,
    output_overflow: AtomicUsize,
    // Admission follows the actual foreground session's advertised capabilities.
    // Speaker events only report a safety downgrade to the room/ambient logic.
    advertised_tools: Mutex<HashSet<String>>,
    foreground_profile: Option<String>,
    room_audience: Mutex<crate::ambient_policy::Audience>,
    wake: tokio::sync::Notify,
    done: (Mutex<bool>, Condvar),
    last_failure: Mutex<Option<crate::voice_error::VoiceFailure>>,
}

fn new_id() -> String {
    format!("rt-{}", crate::settings::rand_hex(8))
}

impl PluginVoice {
    pub fn open(rt: &tokio::runtime::Handle, o: Open) -> Arc<PluginVoice> {
        let (tx, rx) = sync_channel(400);
        let (stx, srx) = sync_channel(1);
        let name = o.host.inner.lock().unwrap().plugins.get(&o.plugin).map_or_else(|| o.plugin.clone(), |p| p.manifest.name.clone());
        let s = Arc::new(PluginVoice {
            id: new_id(),
            plugin: o.plugin.clone(),
            dialog: Dialog::new(o.journal.clone(), &name, if o.model.is_empty() { &name } else { &o.model }),
            rt: rt.clone(),
            tools: o.tools.clone(),
            journal: o.journal.clone(),
            music: o.music.clone(),
            pending: Mutex::default(),
            out_tx: Mutex::new(Some(tx)),
            out_rx: Mutex::new(Some(rx)),
            rate: AtomicUsize::new(DEFAULT_RATE),
            provider: Mutex::default(),
            started: Mutex::new(Some(srx)),
            cancelled: AtomicBool::new(false),
            interrupted: AtomicBool::new(false),
            first_audio: AtomicBool::new(false),
            reply_audio_seen: AtomicBool::new(false),
            input_overflow: AtomicUsize::new(0),
            output_overflow: AtomicUsize::new(0),
            advertised_tools: Mutex::default(),
            foreground_profile: o.foreground_profile.clone(),
            room_audience: Mutex::default(),
            wake: tokio::sync::Notify::new(),
            done: (Mutex::new(false), Condvar::new()),
            last_failure: Mutex::new(None),
        });
        let me = s.clone();
        rt.spawn(async move { me.run(o, stx).await });
        s
    }

    fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.wake.notify_one();
    }

    fn fail(&self, stage: crate::voice_error::Stage, error: &str) {
        *self.last_failure.lock().unwrap() =
            Some(crate::voice_error::classify(&self.plugin, stage, error, None, false));
    }

    async fn run(self: Arc<Self>, o: Open, started: SyncSender<Result<(), String>>) {
        // A third-party Realtime provider is not an audited W10 private route.
        if o.private_mode || self.journal.is_private() {
            let _ = started.send(Err("В приватном режиме сторонний Realtime недоступен".into()));
            return self.finish();
        }
        let n = match o.host.realtime_provider(&self.plugin) {
            Ok(n) => n,
            Err(e) => {
                let _ = started.send(Err(e));
                return self.finish();
            }
        };
        *self.provider.lock().unwrap() = Some(n.clone());
        let tools = self.tools.realtime_definitions(&self.plugin, self.foreground_profile.as_deref());
        let mut instructions = o.instructions;
        if tools.iter().any(|t| t["name"] == "get_weather") {
            instructions.push_str("\nДля погоды вызови get_weather. Если город не назван, не указывай city, плагин знает город по умолчанию. Не угадывай прогноз.");
        }
        *self.advertised_tools.lock().unwrap() = tools.iter()
            .filter_map(|tool| tool["name"].as_str().map(str::to_owned))
            .collect();
        SESSIONS.lock().unwrap().insert(self.id.clone(), Arc::downgrade(&self));
        let mut args = json!({
            "id": self.id,
            "instructions": instructions,
            "voice": o.voice,
            "model": o.model,
            "language": o.language,
            "input_rate": 16000,
            "tools": tools,
        });
        // The built-in Bio integration keys optional persona preferences on
        // this ID. Unselected/third-party sessions must not receive it.
        if self.plugin == "gemini-live-bio" && let Some(profile) = &self.foreground_profile {
            args["profile"] = json!(profile);
        }
        let open = n.request("realtime.open", args, OPEN_TIMEOUT);
        let res = tokio::select! {
            r = open => r,
            _ = self.wake.notified() => Err("разговор отменён".into()),
        };
        let res = res.map(|reply| {
            if let Some(rate) = reply["rate"].as_u64().filter(|r| (8000..=48000).contains(r)) {
                self.rate.store(rate as usize, Ordering::Relaxed);
            }
            if let Some(model) = reply["model"].as_str().filter(|m| !m.is_empty()) {
                self.dialog.set_model(model);
            }
        });
        if let Err(e) = &res
            && !self.cancelled.load(Ordering::SeqCst)
        {
            self.fail(crate::voice_error::Stage::Connect, e);
        }
        let ok = res.is_ok();
        let _ = started.send(res);
        let (mut input_sent, mut input_peak, mut saturated) = (0usize, 0u16, 0usize);
        let mut tick = tokio::time::interval(Duration::from_millis(20));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        while ok && !self.cancelled.load(Ordering::SeqCst) && !self.journal.is_private() {
            tokio::select! {
                _ = self.wake.notified() => continue,
                _ = tick.tick() => {}
            }
            if self.cancelled.load(Ordering::SeqCst) || self.journal.is_private() {
                break;
            }
            let pcm = take_mic(&mut self.pending.lock().unwrap(), FEED_MAX);
            if pcm.is_empty() {
                continue;
            }
            self.dialog.sent_audio(&pcm);
            input_sent += pcm.len();
            let bytes: Vec<u8> = pcm.iter().flat_map(|v| {
                let peak = v.unsigned_abs();
                input_peak = input_peak.max(peak);
                saturated += usize::from(peak >= 32760);
                v.to_le_bytes()
            }).collect();
            if let Err(e) = n.request("realtime.feed", json!({"id": self.id, "pcm": B64.encode(bytes)}), Duration::from_secs(3)).await {
                log::info!("{}: realtime.feed: {e}", self.plugin);
                self.fail(crate::voice_error::Stage::Stream, &e);
                break;
            }
        }
        self.out_tx.lock().unwrap().take();
        SESSIONS.lock().unwrap().remove(&self.id);
        let _ = n.request("realtime.close", json!({"id": self.id}), Duration::from_secs(1)).await;
        if input_sent != 0 {
            log::debug!("{}: PCM вход 16 кГц, {} мс, peak {}, около клиппинга {} из {} отсчётов",
                self.plugin, input_sent / 16, input_peak, saturated, input_sent);
        }
        let input_lost = self.input_overflow.load(Ordering::Relaxed);
        if input_lost > 0 {
            log::warn!("{}: входной буфер PCM переполнен, пропущено {} мс", self.plugin, input_lost / 16);
        }
        let lost = self.output_overflow.load(Ordering::Relaxed);
        if lost > 0 {
            log::warn!("{}: очередь голоса переполнилась, пропущено кадров — {lost}", self.plugin);
        }
        self.finish();
    }

    fn finish(&self) {
        self.out_tx.lock().unwrap().take();
        *self.done.0.lock().unwrap() = true;
        self.done.1.notify_all();
    }

    fn audio(&self, b64: &str) {
        if b64.len() > MAX_AUDIO_B64 {
            return log::info!("{}: слишком большой кусок голоса", self.plugin);
        }
        let Ok(data) = B64.decode(b64) else { return };
        if data.len() % 2 != 0 || data.is_empty() {
            return;
        }
        let pcm = data.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect();
        if let Some(tx) = self.out_tx.lock().unwrap().as_ref()
            && let Err(std::sync::mpsc::TrySendError::Full(_)) = tx.try_send(pcm)
        {
            self.output_overflow.fetch_add(1, Ordering::Relaxed);
        }
    }
}

fn session(plugin: &str, params: &Value) -> Option<Arc<PluginVoice>> {
    let id = params["id"].as_str()?;
    let s = SESSIONS.lock().unwrap().get(id).and_then(Weak::upgrade)?;
    // Плагин видит только свои разговоры.
    (s.plugin == plugin && !s.cancelled.load(Ordering::SeqCst) && !s.journal.is_private()).then_some(s)
}

/// `realtime.event {id, kind, value, final}` от плагина.
pub fn on_event(plugin: &str, p: Value) {
    let Some(s) = session(plugin, &p) else { return };
    let kind = p["kind"].as_str().unwrap_or("");
    let text = p["value"].as_str().unwrap_or("");
    match kind {
        "speech_started" => {
            s.reply_audio_seen.store(false, Ordering::Release);
            s.dialog.confirmed_speech(Instant::now());
            if s.first_audio.load(Ordering::Acquire) {
                s.interrupted.store(true, Ordering::Release);
            }
        }
        "user" => {
            if p["final"].as_bool() == Some(true) {
                s.dialog.on_streamed_user_final(text);
            } else {
                s.dialog.on_user(text);
            }
        }
        "bot" => s.dialog.on_bot(text),
        "audio" => {
            s.first_audio.store(true, Ordering::Release);
            if !s.reply_audio_seen.swap(true, Ordering::AcqRel) {
                s.dialog.heard_voice();
            }
            s.audio(text);
        }
        "turn_end" => {
            s.dialog.provider_turn_complete();
            s.reply_audio_seen.store(false, Ordering::Release);
        }
        "heard" => s.dialog.heard_voice(),
        "model" => s.dialog.set_model(text),
        "working" => {
            let delta = p["value"].as_i64().unwrap_or(0) as i32;
            if delta > 0 {
                s.dialog.note_tool_call();
            }
            s.dialog.working(delta);
        }
        "error" => {
            log::info!("{plugin}: ошибка Realtime: {}", crate::plugins::clip(text, 240));
            s.fail(crate::voice_error::Stage::Stream, text);
            s.dialog.finish_turn(text);
        }
        "closed" => s.cancel(),
        "speaker_changed" => {
            if let Some(next) = parse_speaker_changed_audience(&p["value"]) {
                let prev = {
                    let mut g = s.room_audience.lock().unwrap();
                    let prev = *g;
                    *g = next;
                    prev
                };
                if let Some(cb) = AUDIENCE_CB.lock().unwrap().clone() {
                    cb(next);
                }
                if crate::ambient_policy::should_close_live_on_audience_change(prev, next) {
                    log::info!("{plugin}: смена аудитории ({prev:?} → {next:?}) — закрываю личную сессию");
                    s.dialog.mute();
                    s.pending.lock().unwrap().clear();
                    s.interrupted.store(true, Ordering::Release);
                    s.cancel();
                }
            }
        }
        _ => {}
    }
}

/// `realtime.tool {id, name, arguments}`: выполнить инструмент Джарвиса. Ответ: `{result}`.
pub async fn on_tool(plugin: &str, p: Value) -> Result<Value, String> {
    let s = session(plugin, &p).ok_or("Разговор уже закрыт")?;
    let name = p["name"].as_str().filter(|n| !n.is_empty()).ok_or("Нужно имя инструмента")?.to_string();
    if !s.advertised_tools.lock().unwrap().contains(&name) || !s.tools.host.supports_realtime(plugin) {
        return Err("Инструмент недоступен в этом разговоре".into());
    }
    let arguments = match &p["arguments"] {
        Value::String(raw) => raw.clone(),
        Value::Null => "{}".into(),
        other => other.to_string(),
    };
    s.reply_audio_seen.store(false, Ordering::Release);
    s.dialog.note_tool_call();
    s.dialog.working(1);
    let result = tokio::time::timeout(
        Duration::from_secs(15),
        s.tools.call_realtime(plugin, s.foreground_profile.as_deref(), &name, &arguments, &s.music),
    )
    .await
    .unwrap_or_else(|_| Err("Инструмент не ответил вовремя".into()));
    s.dialog.working(-1);
    if s.cancelled.load(Ordering::SeqCst) || s.journal.is_private() {
        return Err("Разговор уже закрыт".into());
    }
    let result = result?;
    log::info!("{plugin}: инструмент {name} завершён");
    Ok(json!({"result": result}))
}

impl Session for PluginVoice {
    fn confirms_barge_in_before_cloud(&self) -> bool {
        self.plugin == "gemini-live-bio"
    }
    fn speech_onset(&self) {
        if self.cancelled.load(Ordering::SeqCst) || self.journal.is_private() {
            return;
        }
        if self.first_audio.load(Ordering::Acquire) {
            self.interrupted.store(true, Ordering::Release);
            if let Some(n) = self.provider.lock().unwrap().clone() {
                let p = json!({"id": self.id});
                self.rt.spawn(async move {
                    let _ = n.request("realtime.interrupt", p, Duration::from_millis(500)).await;
                });
            }
        }
    }
    fn interrupted(&self) -> bool {
        self.interrupted.swap(false, Ordering::AcqRel)
    }
    fn feed(&self, pcm: &[i16]) {
        if !self.cancelled.load(Ordering::SeqCst) && !self.journal.is_private() {
            let mut pending = self.pending.lock().unwrap();
            let before = pending.len();
            queue_mic(&mut pending, pcm);
            self.input_overflow.fetch_add(pcm.len().saturating_sub(pending.len() - before), Ordering::Relaxed);
        }
    }
    fn take_audio(&self) -> Option<Receiver<Vec<i16>>> {
        self.out_rx.lock().unwrap().take()
    }
    fn rate(&self) -> usize {
        self.rate.load(Ordering::Relaxed)
    }
    fn ready(&self, timeout: Duration) -> Result<(), String> {
        let Some(rx) = self.started.lock().unwrap().take() else { return Ok(()) };
        rx.recv_timeout(timeout).unwrap_or_else(|_| Err("Realtime-плагин не ответил вовремя".into()))
    }
    fn say(&self, text: &str) -> Result<(), String> {
        if self.cancelled.load(Ordering::SeqCst) || self.journal.is_private() {
            return Err("Разговор уже закрыт".into());
        }
        let n = self.provider.lock().unwrap().clone().ok_or("Realtime-плагин не готов")?;
        let p = json!({"id": self.id, "text": text});
        self.rt.block_on(async move { n.request("realtime.say", p, Duration::from_secs(20)).await }).map(|_| ())
    }
    fn close(&self) {
        self.cancel();
        let g = self.done.0.lock().unwrap();
        let _ = self.done.1.wait_timeout_while(g, Duration::from_secs(3), |d| !*d);
    }
    fn dialog(&self) -> &Dialog {
        &self.dialog
    }
    fn last_failure(&self) -> Option<crate::voice_error::VoiceFailure> {
        self.last_failure.lock().unwrap().clone()
    }
}
