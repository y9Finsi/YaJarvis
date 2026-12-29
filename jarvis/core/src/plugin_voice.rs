//! Сторонний Realtime-провайдер в плагине (#137). Ядро держит микрофон, плеер, журнал и
//! инструменты, плагин держит соединение с моделью (Qwen Realtime и т.п.).
//!
//! Ядро → плагин: `realtime.open`, `realtime.feed` (PCM 16 кГц, base64), `realtime.say`,
//! `realtime.close`. Плагин → ядро: `realtime.event` (речь, текст, голос, ошибки) и
//! `realtime.tool` (вызов инструмента Джарвиса, ответ — его результат).

use crate::{
    journal::Journal,
    plugins::{Host, Runtime, dialog_access::PromptAccess},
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
    pub tools: Option<Arc<Tools>>,
    pub plugin_started: bool,
    pub(crate) prompt_access: Option<PromptAccess>,
    pub journal: Arc<Journal>,
    pub music: Arc<crate::music::Music>,
    pub instructions: String,
    pub foreground_profile: Option<String>,
    pub allow_voice_claims: bool,
    pub wake_phrase: String,
    pub voice: String,
    pub model: String,
    pub language: String,
    pub private_mode: bool,
    pub options: Result<Option<serde_json::Map<String, Value>>, String>,
    pub web_search: bool,
    pub speaker: Option<crate::bio::Speaker>,
}

mod feedback;
mod scope;

pub struct PluginVoice {
    readback: bool,
    local_home: tokio::sync::Mutex<bool>,
    feedback: Option<feedback::Feedback>,
    id: String,
    plugin: String,
    dialog: Dialog,
    rt: tokio::runtime::Handle,
    tools: Option<Arc<Tools>>,
    journal: Arc<Journal>,
    music: Arc<crate::music::Music>,
    prompt_access: Option<PromptAccess>,
    pending: Mutex<Vec<i16>>,
    output: Mutex<scope::Output>,
    out_rx: Mutex<Option<Receiver<Vec<i16>>>>,
    rate: AtomicUsize,
    provider: Mutex<Option<Runtime>>,
    started: Mutex<Option<Receiver<Result<(), String>>>>,
    cancelled: AtomicBool,
    interrupted: AtomicBool,
    first_audio: AtomicBool,
    scoped_bio_cut: AtomicBool,
    reply: Mutex<ReplyActivity>,
    input_overflow: AtomicUsize,
    output_overflow: AtomicUsize,
    // Admission follows the actual foreground session's advertised capabilities.
    // Speaker events only report a safety downgrade to the room/ambient logic.
    advertised_tools: Mutex<HashSet<String>>,
    voice_claims: Mutex<HashSet<String>>,
    foreground_profile: Option<String>,
    wake_phrase: String,
    tool_calls: Mutex<HashMap<String, Option<tokio::sync::oneshot::Sender<()>>>>,
    room_audience: Mutex<crate::ambient_policy::Audience>,
    wake: tokio::sync::Notify,
    done: (Mutex<bool>, Condvar),
    last_failure: Mutex<Option<crate::voice_error::VoiceFailure>>,
}

#[derive(Default)]
struct ReplyActivity {
    // Both Bio and core advance this counter once per delivered turn_end.
    generation: u64,
    audio_seen: bool,
    cut: bool,
}

impl ReplyActivity {
    fn admit_audio(&mut self) -> Option<bool> {
        if self.cut { return None; }
        Some(!std::mem::replace(&mut self.audio_seen, true))
    }

    fn cut(&mut self, scoped: bool) -> Option<u64> {
        if !std::mem::take(&mut self.audio_seen) { return None; }
        self.cut = scoped;
        Some(self.generation)
    }

    fn turn_end(&mut self) {
        *self = Self { generation: self.generation.wrapping_add(1), ..Self::default() };
    }
}

fn new_id() -> String {
    format!("rt-{}", crate::settings::rand_hex(8))
}

impl PluginVoice {
    pub fn open(rt: &tokio::runtime::Handle, o: Open) -> Arc<PluginVoice> {
        Self::start(rt, o, false)
    }

    pub(crate) fn readback(rt: &tokio::runtime::Handle, o: Open) -> Arc<PluginVoice> {
        Self::start(rt, o, true)
    }

    fn start(rt: &tokio::runtime::Handle, mut o: Open, readback: bool) -> Arc<PluginVoice> {
        let (tx, rx) = sync_channel(400);
        let (stx, srx) = sync_channel(1);
        let (name, feedback) = {
            let g = o.host.inner.lock().unwrap();
            let m = g.plugins.get(&o.plugin).map(|p| &p.manifest);
            let name = m.map_or(&o.plugin, |m| &m.name).clone();
            let enabled = m.is_some_and(|m| m.permissions.iter().any(|s| s == "realtime.feedback.v1"));
            (name, enabled.then(feedback::Feedback::default))
        };
        let s = Arc::new(PluginVoice {
            readback,
            local_home: tokio::sync::Mutex::new(false),
            feedback,
            id: new_id(),
            plugin: o.plugin.clone(),
            dialog: Dialog::new(o.journal.clone(), &name, if o.model.is_empty() { &name } else { &o.model })
                .with_plugin_opening(o.plugin_started),
            rt: rt.clone(),
            tools: o.tools.clone(),
            journal: o.journal.clone(),
            music: o.music.clone(),
            prompt_access: o.prompt_access.take(),
            pending: Mutex::default(),
            output: Mutex::new(scope::Output::new(tx)),
            out_rx: Mutex::new(Some(rx)),
            rate: AtomicUsize::new(DEFAULT_RATE),
            provider: Mutex::default(),
            started: Mutex::new(Some(srx)),
            cancelled: AtomicBool::new(false),
            interrupted: AtomicBool::new(false),
            first_audio: AtomicBool::new(false),
            scoped_bio_cut: AtomicBool::new(false),
            reply: Mutex::default(),
            input_overflow: AtomicUsize::new(0),
            output_overflow: AtomicUsize::new(0),
            advertised_tools: Mutex::default(),
            voice_claims: Mutex::default(),
            foreground_profile: o.foreground_profile.clone(),
            wake_phrase: o.wake_phrase.clone(),
            tool_calls: Mutex::default(),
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
        self.dialog.request_close();
        self.wake.notify_one();
    }

    fn fail(&self, stage: crate::voice_error::Stage, error: &str) -> String {
        let mut failure = crate::voice_error::classify(&self.plugin, stage, error, None, false);
        let message = crate::plugins::dialog_access::provider_message(self.prompt_access.as_ref(), &mut failure, error);
        *self.last_failure.lock().unwrap() = Some(failure);
        message
    }

    async fn run(self: Arc<Self>, o: Open, started: SyncSender<Result<(), String>>) {
        // A third-party Realtime provider is not an audited W10 private route.
        if o.private_mode || self.journal.is_private() {
            let _ = started.send(Err("В приватном режиме сторонний Realtime недоступен".into()));
            return self.finish();
        }
        let options = match o.options {
            Ok(options) => options,
            Err(e) => {
                let _ = started.send(Err(e));
                return self.finish();
            }
        };
        let revoked = || self.prompt_access.as_ref().is_some_and(PromptAccess::revoked);
        if revoked() {
            let _ = started.send(Err("Плагину запрещено задавать инструкции".into()));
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
        let (instructions, tools) = if self.readback {
            (o.instructions, Vec::new())
        } else {
            let tools = match &self.tools {
                Some(t) => t.realtime_definitions(&self.plugin, self.foreground_profile.as_deref()),
                None => Vec::new(),
            };
            let mut instructions = o.instructions;
            instructions.push_str(&crate::bio::speaker_note(o.speaker).await);
            if tools.iter().any(|t| t["name"] == "get_weather") {
                instructions.push_str("\nДля погоды вызови get_weather. Если город не назван, не указывай city, плагин знает город по умолчанию. Не угадывай прогноз.");
            }
            (instructions, tools)
        };
        *self.advertised_tools.lock().unwrap() = tools.iter()
            .filter_map(|tool| tool["name"].as_str().map(str::to_owned))
            .collect();
        if revoked() || self.cancelled.load(Ordering::SeqCst) {
            let _ = started.send(Err("разговор отменён".into()));
            return self.finish();
        }
        SESSIONS.lock().unwrap().insert(self.id.clone(), Arc::downgrade(&self));
        let mut params = json!({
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
        if o.allow_voice_claims {
            params["voice_claims"] = json!(true);
        }
        if let Some(options) = options {
            params["profile"] = json!({"options":options,"web_search":o.web_search && !self.readback});
        }
        if self.confirms_barge_in_before_cloud() {
            params["barge_in_owner"] = json!("core");
            if let Some(profile) = &self.foreground_profile {
                params["profile"] = json!(profile);
                params["wake_phrase"] = json!(self.wake_phrase);
            }
        }
        if self.readback {
            params["purpose"] = json!("readback");
        } else if self.feedback.is_some() {
            params["extensions"] = json!(["input.v1", "output.v1", "cut.v2", "turn.v1", "fragments.v1"]);
        }
        let open = n.request("realtime.open", params, OPEN_TIMEOUT);
        let res = tokio::select! {
            r = open => r,
            _ = self.wake.notified() => Err("разговор отменён".into()),
        };
        let res = if revoked() { Err("разговор отменён".into()) } else { res };
        let res = res.map(|reply| {
            self.scoped_bio_cut.store(self.confirms_barge_in_before_cloud()
                && reply["barge_in_owner"].as_str() == Some("core"), Ordering::Release);
            if o.allow_voice_claims && self.tools.as_ref().is_some_and(|t| t.host.supports_realtime_voice_claim(&self.plugin)) {
                *self.voice_claims.lock().unwrap() = declared_voice_claims(&reply["voice_claims"]);
            }
            if self.feedback.is_some() && reply["transcript"] == "fragments" {
                self.dialog.mark_fragments();
            }
            if let Some(rate) = reply["rate"].as_u64().filter(|r| (8000..=48000).contains(r)) {
                self.rate.store(rate as usize, Ordering::Relaxed);
            }
            if let Some(model) = reply["model"].as_str().filter(|m| !m.is_empty()) {
                self.dialog.set_model(model);
            }
        });
        let res = res.map_err(|e| {
            if self.cancelled.load(Ordering::SeqCst) { "разговор отменён".into() }
            else { self.fail(crate::voice_error::Stage::Connect, &e) }
        });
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
            if revoked() || self.cancelled.load(Ordering::SeqCst) || self.journal.is_private() {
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
            let mut feed = json!({"id": self.id, "pcm": B64.encode(bytes)});
            if let Some(f) = &self.feedback { f.attach(&mut feed); }
            if let Err(e) = n.request("realtime.feed", feed, Duration::from_secs(3)).await {
                let e = self.fail(crate::voice_error::Stage::Stream, &e);
                log::info!("{}: realtime.feed: {e}", self.plugin);
                break;
            }
        }
        self.output.lock().unwrap().tx.take();
        SESSIONS.lock().unwrap().remove(&self.id);
        let mut closing = json!({"id": self.id});
        if let Some(f) = &self.feedback {
            f.output("stopped");
            f.attach(&mut closing);
        }
        let _ = n.request("realtime.close", closing, Duration::from_secs(1)).await;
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
        self.output.lock().unwrap().tx.take();
        *self.done.0.lock().unwrap() = true;
        self.done.1.notify_all();
    }

    fn audio(&self, b64: &str, generation: Option<u64>) {
        if b64.len() > MAX_AUDIO_B64 {
            return log::info!("{}: слишком большой кусок голоса", self.plugin);
        }
        let Ok(data) = B64.decode(b64) else { return };
        if data.len() % 2 != 0 || data.is_empty() {
            return;
        }
        if generation.is_some() && data.len() > 4 * self.rate() { return; }
        let pcm = data.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect();
        let mut output = self.output.lock().unwrap();
        if !output.admit(generation) { return; }
        let Some(tx) = &output.tx else { return };
        match tx.try_send(pcm) {
            Ok(()) => {
                if generation.is_some() { output.queued += 1; }
                drop(output);
                if !self.first_audio.swap(true, Ordering::AcqRel) { self.dialog.heard_voice(); }
                self.playback("queued");
            }
            Err(std::sync::mpsc::TrySendError::Full(_)) => {
                self.output_overflow.fetch_add(1, Ordering::Relaxed);
            }
            Err(_) => {}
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
    if s.readback && !matches!(kind, "audio" | "error" | "closed") {
        return;
    }
    let text = p["value"].as_str().unwrap_or("");
    match kind {
        "speech_started" => {
            let scoped = s.scoped_bio_cut.load(Ordering::Acquire);
            let fresh_cut = s.reply.lock().unwrap().cut(scoped).is_some();
            if scoped && !fresh_cut {
                // Core already cut this generation, or no audio from it arrived.
                // Do not turn the cloud acknowledgement into a second player cut.
                return;
            }
            if fresh_cut {
                s.dialog.interrupt_tools();
            } else if s.dialog.delegations() > 0 && s.dialog.user_finalized() {
                s.dialog.interrupt_tools();
            }
            s.dialog.confirmed_speech(Instant::now());
            if s.first_audio.load(Ordering::Acquire) && !s.output.lock().unwrap().labelled() {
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
        "audio" => s.audio(text, None),
        "audio_part" if s.feedback.is_some() => {
            if let (Some(seq @ 1..), Some(data)) = (p["value"]["seq"].as_u64(), p["value"]["pcm"].as_str()) {
                s.audio(data, Some(seq));
            }
        }
        "turn_begin" | "user_part" | "bot_part" if s.feedback.is_some() => {
            s.dialog.addressed(kind, &p["value"]);
        }
        "utterance" if s.feedback.is_some() => {
            if s.dialog.addressed_onset(p["value"]["turn"].as_u64())
                && let Some(seq) = p["value"]["seq"].as_u64() {
                s.output.lock().unwrap().cancel(seq);
            }
        }
        "cancel_output" if s.feedback.is_some() => {
            if let Some(seq) = p["value"].as_u64() { s.output.lock().unwrap().cancel(seq); }
        }
        "turn_end" => {
            s.dialog.provider_turn_complete();
            s.reply.lock().unwrap().turn_end();
        }
        "heard" => s.dialog.heard_voice(),
        "model" => s.dialog.set_model(text),
        "tool_cancel" => {
            if let Some(id) = tool_call_id(&p["value"]) {
                let mut calls = s.tool_calls.lock().unwrap();
                if let Some(slot) = calls.get_mut(id) {
                    if let Some(cancel) = slot.take() { let _ = cancel.send(()); }
                } else if calls.len() < 1024 {
                    calls.insert(id.to_owned(), None);
                }
            }
        }
        // Bio 0.1.4 sent a second pair of waiting events around the same RPC.
        "working" if plugin != "gemini-live-bio" => {
            let delta = p["value"].as_i64().unwrap_or(0) as i32;
            if delta > 0 {
                s.dialog.note_tool_call();
            }
            s.dialog.working(delta);
        }
        "error" => {
            let message = s.fail(crate::voice_error::Stage::Stream, text);
            log::info!("{plugin}: ошибка Realtime: {}", crate::plugins::clip(&message, 240));
            s.dialog.finish_turn(&message);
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

fn tool_call_id(value: &Value) -> Option<&str> {
    value.as_str().filter(|id| !id.is_empty() && id.len() <= 128)
}

/// RPC call IDs are optional for older Realtime plugins.
pub async fn on_tool(plugin: &str, p: Value) -> Result<Value, String> {
    let s = session(plugin, &p).ok_or("Разговор уже закрыт")?;
    let tools = s.tools.as_ref().ok_or("Инструменты недоступны в этом разговоре")?;
    let name = p["name"].as_str().filter(|n| !n.is_empty()).ok_or("Нужно имя инструмента")?;
    if !s.advertised_tools.lock().unwrap().contains(name) || !tools.host.supports_realtime(plugin) {
        return Err("Инструмент недоступен в этом разговоре".into());
    }
    let arguments = match &p["arguments"] {
        Value::String(raw) => raw.clone(),
        Value::Null => "{}".into(),
        other => other.to_string(),
    };
    let call_id = tool_call_id(&p["call_id"]);
    let mut cancelled_call = if let Some(id) = call_id {
        let mut calls = s.tool_calls.lock().unwrap();
        if calls.len() >= 1024 || calls.contains_key(id) {
            return Err("Повторный или отменённый вызов инструмента".into());
        }
        let (tx, rx) = tokio::sync::oneshot::channel();
        calls.insert(id.to_owned(), Some(tx));
        Some(rx)
    } else {
        None
    };
    if s.readback {
        return Err("Для чтения готового текста инструменты недоступны".into());
    }
    if plugin == "gemini-live-bio" {
        if name != "play_music" { s.dialog.mark_acted(); }
    } else {
        s.dialog.note_tool_call();
    }
    let mut cancelled_turn = s.dialog.watch_tools();
    if s.dialog.stop_requested() || s.dialog.close_requested() {
        return Err("Разговор уже закрыт".into());
    }
    let pending = (name != "play_music").then(|| s.dialog.pending_tool());
    let result = tokio::select! {
        biased;
        _ = cancelled_turn.changed() => Err("Реплика завершена".into()),
        _ = async {
            match &mut cancelled_call {
                Some(cancelled) => { let _ = cancelled.await; }
                None => std::future::pending::<()>().await,
            }
        } => Err("Вызов инструмента отменён".into()),
        result = tokio::time::timeout(
            Duration::from_secs(15),
            tools.call_realtime(plugin, s.foreground_profile.as_deref(), name, &arguments, &s.music,
                Some((&s.dialog, &s.wake_phrase))),
        ) => result.unwrap_or_else(|_| Err("Инструмент не ответил вовремя".into())),
    };
    if let Some(id) = call_id {
        s.tool_calls.lock().unwrap().insert(id.to_owned(), None);
    }
    drop(pending);
    if s.cancelled.load(Ordering::SeqCst) || s.journal.is_private() || s.dialog.stop_requested() {
        return Err("Разговор уже закрыт".into());
    }
    let result = result?;
    log::info!("{plugin}: инструмент {name} завершён");
    Ok(json!({"result": result}))
}

fn declared_voice_claims(value: &Value) -> HashSet<String> {
    let Some(items) = value.as_array().filter(|v| v.len() <= 192) else { return HashSet::new() };
    items.iter().filter_map(Value::as_str).filter(|s| s.len() <= 96 && s.split_whitespace().count() <= 8)
        .map(crate::fastcmd::norm_text).filter(|s| !s.is_empty()).collect()
}

fn matches_voice_claim(claims: &HashSet<String>, raw: &str, command: &str) -> bool {
    if claims.is_empty() || raw.len() > 512
        || raw.chars().any(|c| matches!(c, '«' | '»' | '"' | '“' | '”' | '„' | '‘' | '’' | '\'' | '?' | '？')) { return false; }
    let n = crate::fastcmd::norm_text(command);
    let n = crate::fastcmd::strip_lead(n.strip_prefix("яндекс ").unwrap_or(&n));
    let bare = n.strip_prefix("пожалуйста ").unwrap_or(&n);
    claims.contains(bare.strip_suffix(" пожалуйста").unwrap_or(bare))
}

impl Session for PluginVoice {
    fn local_home(&self) -> Option<&tokio::sync::Mutex<bool>> { Some(&self.local_home) }
    fn retry_silent_say(&self) -> bool { false }
    fn input_state(&self, active: bool, muted: bool, gated: bool) {
        if let Some(f) = &self.feedback { f.input(active, muted, gated); }
    }
    fn playback(&self, event: &'static str) {
        if let Some(f) = &self.feedback { f.output(event); }
    }
    fn wants_playback(&self) -> bool { self.feedback.is_some() }
    fn advertises_tool(&self, name: &str) -> bool {
        self.advertised_tools.lock().unwrap().contains(name)
    }

    fn claims_own_command(&self, raw: &str, command: &str) -> bool {
        !self.cancelled.load(Ordering::Acquire)
            && self.tools.as_ref().is_some_and(|t| t.host.supports_realtime_voice_claim(&self.plugin))
            && matches_voice_claim(&self.voice_claims.lock().unwrap(), raw, command)
    }

    fn confirms_barge_in_before_cloud(&self) -> bool {
        self.plugin == "gemini-live-bio"
    }
    fn speech_onset(&self) {
        if let Some(f) = &self.feedback {
            f.edge("double_talk");
        }
        // Ответ с номерами отменяет сам провайдер: он знает, к какой реплике относится звук.
        if self.output.lock().unwrap().labelled() { return; }
        if self.cancelled.load(Ordering::SeqCst) || self.journal.is_private() {
            return;
        }
        if self.first_audio.load(Ordering::Acquire) {
            let scoped = self.scoped_bio_cut.load(Ordering::Acquire);
            let reply = self.reply.lock().unwrap().cut(scoped);
            if reply.is_some() || self.dialog.delegations() > 0 {
                self.dialog.interrupt_tools();
            }
            self.interrupted.store(true, Ordering::Release);
            // Buffered audio can outlive the completed cloud reply. It still
            // needs a local cut, but must never trigger a cut of a later reply.
            if scoped && reply.is_none() { return; }
            if let Some(n) = self.provider.lock().unwrap().clone() {
                let p = if scoped { json!({"id": self.id, "reply": reply}) } else { json!({"id": self.id}) };
                self.rt.spawn(async move {
                    let _ = n.request("realtime.interrupt", p, Duration::from_millis(500)).await;
                });
            }
        }
    }
    fn wake_interrupt(&self) {
        let mut output = self.output.lock().unwrap();
        if output.cancel_current() {
            self.dialog.mute_for_wake();
        } else {
            self.dialog.mute();
        }
    }
    fn addressed_audio(&self) -> bool {
        self.feedback.is_some() && self.output.lock().unwrap().addressed()
    }
    fn cut_output(&self, out: &Receiver<Vec<i16>>, frame: &mut Result<Vec<i16>, std::sync::mpsc::RecvTimeoutError>) -> bool {
        self.feedback.is_some() && self.output.lock().unwrap().consume(out, frame)
    }
    fn interrupted(&self) -> bool {
        self.interrupted.swap(false, Ordering::AcqRel) && !self.output.lock().unwrap().labelled()
    }
    fn feed(&self, pcm: &[i16]) {
        if self.readback { return; }
        if self.prompt_access.as_ref().is_some_and(PromptAccess::revoked) {
            self.pending.lock().unwrap().clear();
            return;
        }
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
        if self.prompt_access.is_some() {
            return Err("Команды недоступны в разговоре плагина с инструкциями".into());
        }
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

#[cfg(test)]
mod reply_tests {
    use super::*;

    #[test]
    fn foreground_claims_are_bounded_exact_and_preserve_meta_questions() {
        let claims = declared_voice_claims(&json!(["настройка провайдера", "выключи юмор", "включи голос на Kore"]));
        assert_eq!(claims.len(), 3);
        assert!(matches_voice_claim(&claims, "Джарвис, выключи юмор!", "джарвис выключи юмор"));
        assert!(matches_voice_claim(&claims, "Включи голос на Kore, пожалуйста", "включи голос на Kore пожалуйста"));
        assert!(!matches_voice_claim(&claims, "Выключи юмор?", "выключи юмор"));
        assert!(!matches_voice_claim(&claims, "«выключи юмор»", "выключи юмор"));
        assert!(!matches_voice_claim(&claims, "включи голос на колонке", "включи голос на колонке"));
        assert!(declared_voice_claims(&json!(vec!["synthetic command"; 193])).is_empty());
    }

    #[test]
    fn bio_cut_drops_late_pcm_and_duplicate_acknowledgements_only_for_that_reply() {
        let mut reply = ReplyActivity::default();
        assert_eq!(reply.cut(true), None, "no reply before audio");
        assert_eq!(reply.admit_audio(), Some(true));
        assert_eq!(reply.admit_audio(), Some(false));
        assert_eq!(reply.cut(true), Some(0), "real user cut");
        assert_eq!(reply.admit_audio(), None, "late audio after local cut");
        assert_eq!(reply.cut(true), None, "cloud duplicate of the same cut");
        reply.turn_end();
        assert_eq!(reply.cut(true), None, "completed generation has no active reply");
        assert_eq!(reply.admit_audio(), Some(true));
        assert_eq!(reply.cut(true), Some(1), "server can still cut the next active reply");
    }

    #[test]
    fn non_bio_plugins_can_send_pcm_after_an_unscoped_cut() {
        let mut reply = ReplyActivity::default();
        assert_eq!(reply.admit_audio(), Some(true));
        assert_eq!(reply.cut(false), Some(0));
        assert_eq!(reply.admit_audio(), Some(true));
    }
    }

#[tokio::test]
async fn opening_session_accepts_audio_but_never_tools() {
    let dir = std::env::temp_dir().join(format!("jarvis-realtime-{}", new_id()));
    let s = PluginVoice::open(&tokio::runtime::Handle::current(), Open {
        host: Host::new(dir.clone(), crate::plugins::Hooks::default()),
        plugin: "voice".into(), tools: None, plugin_started: false, prompt_access: None,
        journal: Arc::new(Journal::default()), instructions: String::new(),
        voice: String::new(), model: String::new(), language: "ru".into(), options: Ok(None), web_search: false, speaker: None,
    });
    SESSIONS.lock().unwrap().insert(s.id.clone(), Arc::downgrade(&s));
    let audio = s.take_audio().unwrap();
    on_event("voice", json!({"id":s.id, "kind":"audio", "value":B64.encode([1u8, 0, 2, 0])}));
    assert_eq!(audio.try_recv().unwrap(), [1, 2]);
    let call = json!({"id":s.id, "name":"play_music", "arguments":{}});
    assert_eq!(on_tool("voice", call).await.unwrap_err(), "Инструменты недоступны в этом разговоре");
    on_event("voice", json!({"id":s.id, "kind":"error", "value":"stream interrupted"}));
    assert!(s.last_failure().is_some());
    SESSIONS.lock().unwrap().remove(&s.id);
    s.cancel();
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn revoked_prompt_does_not_open_a_realtime_provider() {
    let dir = std::env::temp_dir().join(format!("jarvis-realtime-{}", new_id()));
    let host = Host::new(dir.clone(), crate::plugins::Hooks::default());
    let s = PluginVoice::open(&tokio::runtime::Handle::current(), Open {
        prompt_access: Some(PromptAccess::new(&host, "talker")),
        host, plugin: "voice".into(), tools: None, plugin_started: true,
        journal: Arc::new(Journal::default()), instructions: "Отвечай кратко".into(),
        voice: String::new(), model: String::new(), language: "ru".into(), options: Ok(None), web_search: false, speaker: None,
    });
    s.feed(&[1; 320]);
    assert!(s.pending.lock().unwrap().is_empty());
    assert!(s.say("команда").is_err());
    let wait = s.clone();
    let result = tokio::task::spawn_blocking(move || wait.ready(Duration::from_secs(3))).await.unwrap();
    assert_eq!(result.unwrap_err(), "Плагину запрещено задавать инструкции");
    assert!(s.provider.lock().unwrap().is_none());
    assert!(!SESSIONS.lock().unwrap().contains_key(&s.id));
    let message = s.fail(crate::voice_error::Stage::Connect, "bad instructions: test-private-prompt");
    assert!(!message.contains("test-private-prompt"));
    assert!(!s.last_failure().unwrap().log_line().contains("test-private-prompt"));
    let _ = std::fs::remove_dir_all(dir);
}
