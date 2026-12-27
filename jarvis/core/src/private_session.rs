//! W10: Изолированная приватная сессия (Supply E).
//!
//! Важно: локальная изоляция на колонке НЕ гарантирует эфемерность на стороне облачного
//! провайдера STT/LLM/TTS. Политика хранения (ZDR vs логирование) должна проверяться и
//! раскрываться владельцу отдельно для каждого выбранного провайдера (см. W10-PRIVATE-AUDIT.md).
//!
//! Изолированный конвейер проверяется синтетически. Публичный вход выключен до
//! настройки и аудита реальных отдельных адаптеров и безопасного транспорта.

#![allow(dead_code)]

use serde::{Deserialize, Serialize};

pub const DEFAULT_SESSION_TTL_MS: u64 = 30 * 60 * 1000;
pub const MAX_SESSION_TTL_MS: u64 = 480 * 60 * 1000;
pub const DEFAULT_IDLE_TIMEOUT_MS: u64 = 5 * 60 * 1000;
pub const MAX_CONFIRM_TOKEN_TTL_MS: u64 = 2 * 60 * 1000;

/// Выбранный одиночный маршрут STT -> LLM -> TTS для приватной сессии (без авто-переключения).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrivateRouteConfig {
    pub stt_provider: String,
    pub llm_provider: String,
    pub llm_model: String,
    pub tts_provider: String,
    pub tts_voice: String,
}

impl PrivateRouteConfig {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.stt_provider.trim().is_empty()
            || self.llm_provider.trim().is_empty()
            || self.llm_model.trim().is_empty()
            || self.tts_provider.trim().is_empty()
        {
            return Err("private route requires explicit single stt/llm/tts providers and model");
        }
        Ok(())
    }

    pub fn label(&self) -> String {
        format!("{}/{}/{}", self.stt_provider, self.llm_provider, self.tts_provider)
    }
}

/// 12 флагов изоляции, соответствующих поверхностям утечки из `docs/jarvis-next/W10-PRIVATE-AUDIT.md`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IsolationPolicy {
    pub skip_history: bool,         // engine.rs:3154-3166
    pub skip_memory: bool,          // main.rs:699-707, memory.rs:823
    pub skip_journal: bool,         // journal.rs:89-105,127-134, session.rs:309, text.rs:241
    pub skip_say_cache: bool,       // engine.rs:5640,5677,5774
    pub skip_ha_phrase_cache: bool, // engine.rs:5415,5638
    pub skip_heard_tape: bool,      // heard.rs:11-15, session.rs:148-156,334-340, web/talk.rs:150-151
    pub skip_missed_timers: bool,   // timers.rs:212-226
    pub skip_logkeep_text: bool,    // logkeep.rs:1-35, web/diagnostics.rs:1263
    pub block_ambient: bool,        // ambient_* pause_reason = "private_mode"
    pub block_mac_tools: bool,      // no Mac / HA / recall / edit_memory tools
    pub block_briefings: bool,      // no morning/summary briefings injected
    pub disable_failover: bool,     // engine.rs:3283,5280, cloud_voice.rs, classic_voice.rs, text.rs
}

impl IsolationPolicy {
    pub const fn strict() -> Self {
        Self {
            skip_history: true,
            skip_memory: true,
            skip_journal: true,
            skip_say_cache: true,
            skip_ha_phrase_cache: true,
            skip_heard_tape: true,
            skip_missed_timers: true,
            skip_logkeep_text: true,
            block_ambient: true,
            block_mac_tools: true,
            block_briefings: true,
            disable_failover: true,
        }
    }

    pub const fn is_fully_isolated(&self) -> bool {
        self.skip_history
            && self.skip_memory
            && self.skip_journal
            && self.skip_say_cache
            && self.skip_ha_phrase_cache
            && self.skip_heard_tape
            && self.skip_missed_timers
            && self.skip_logkeep_text
            && self.block_ambient
            && self.block_mac_tools
            && self.block_briefings
            && self.disable_failover
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanelConfirmRequest {
    pub prompt_text: &'static str,
    pub requested_at_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PendingToken {
    token: String,
    owner_id: String,
    expires_at_ms: u64,
    used: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrivateSessionState {
    pub session_id: u64,
    pub owner_id: String,
    pub route: PrivateRouteConfig,
    pub policy: IsolationPolicy,
    pub started_at_ms: u64,
    pub last_activity_ms: u64,
    pub expires_at_ms: u64,
    pub idle_timeout_ms: u64,
    pub ephemeral_turns: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExitReason {
    UserExit,
    SessionTtlExpired,
    IdleTimeout,
    SpeakerChanged,
    CrashRecovery,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeardownReport {
    pub session_id: u64,
    pub reason: ExitReason,
    pub wiped_ephemeral_turns: usize,
    pub ambient_stays_disabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrivatePanelStatus {
    pub active: bool,
    pub pending_panel_confirm: bool,
    pub expires_at_ms: Option<u64>,
    pub route_label: Option<String>,
    pub policy_strict: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PrivateSessionError {
    NoPendingToken,
    InvalidToken,
    TokenExpired,
    TokenAlreadyUsed,
    OwnerMismatch,
    InvalidRoute(&'static str),
    InvalidTtl,
    EmptyTokenOrOwner,
}

#[derive(Default)]
pub struct PrivateSessionManager {
    next_id: u64,
    pending_request: Option<PanelConfirmRequest>,
    pending_token: Option<PendingToken>,
    active: Option<PrivateSessionState>,
    in_flight: Option<u64>,
}

impl PrivateSessionManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Голосовая фраза НИКОГДА не активирует приватный режим сама — только запрашивает
    /// подтверждение владельца в доверенной панели.
    pub fn request_entry_from_voice(&mut self, now_ms: u64) -> PanelConfirmRequest {
        let req = PanelConfirmRequest {
            prompt_text: "Подтвердите вход в приватный режим в панели настроек.",
            requested_at_ms: now_ms,
        };
        self.pending_request = Some(req.clone());
        req
    }

    /// Выдаёт одноразовый токен подтверждения для доверенной панели (cookie + X-Jarvis: 1).
    pub fn issue_panel_token(
        &mut self,
        owner_id: impl Into<String>,
        token: impl Into<String>,
        ttl_ms: u64,
        now_ms: u64,
    ) -> Result<(), PrivateSessionError> {
        if ttl_ms == 0 || ttl_ms > MAX_CONFIRM_TOKEN_TTL_MS {
            return Err(PrivateSessionError::InvalidTtl);
        }
        let owner_id = owner_id.into();
        let token = token.into();
        if owner_id.trim().is_empty() || token.trim().is_empty() {
            return Err(PrivateSessionError::EmptyTokenOrOwner);
        }
        self.pending_token = Some(PendingToken {
            token,
            owner_id,
            expires_at_ms: now_ms.saturating_add(ttl_ms),
            used: false,
        });
        Ok(())
    }

    /// Активирует изолированную сессию после подтверждения владельцем в панели.
    pub fn confirm_from_panel(
        &mut self,
        token: &str,
        owner_id: &str,
        route: PrivateRouteConfig,
        session_ttl_ms: u64,
        idle_timeout_ms: u64,
        now_ms: u64,
    ) -> Result<&PrivateSessionState, PrivateSessionError> {
        route.validate().map_err(PrivateSessionError::InvalidRoute)?;
        if session_ttl_ms == 0 || session_ttl_ms > MAX_SESSION_TTL_MS {
            return Err(PrivateSessionError::InvalidTtl);
        }
        let pending = self
            .pending_token
            .as_mut()
            .ok_or(PrivateSessionError::NoPendingToken)?;
        if pending.used {
            return Err(PrivateSessionError::TokenAlreadyUsed);
        }
        if now_ms >= pending.expires_at_ms {
            return Err(PrivateSessionError::TokenExpired);
        }
        if pending.owner_id != owner_id {
            return Err(PrivateSessionError::OwnerMismatch);
        }
        if pending.token != token {
            return Err(PrivateSessionError::InvalidToken);
        }
        pending.used = true;
        self.pending_request = None;

        self.next_id += 1;
        let idle = if idle_timeout_ms == 0 {
            DEFAULT_IDLE_TIMEOUT_MS
        } else {
            idle_timeout_ms.min(session_ttl_ms)
        };
        self.active = Some(PrivateSessionState {
            session_id: self.next_id,
            owner_id: owner_id.to_string(),
            route,
            policy: IsolationPolicy::strict(),
            started_at_ms: now_ms,
            last_activity_ms: now_ms,
            expires_at_ms: now_ms.saturating_add(session_ttl_ms),
            idle_timeout_ms: idle,
            ephemeral_turns: Vec::new(),
        });
        Ok(self.active.as_ref().unwrap())
    }

    pub fn active(&self) -> Option<&PrivateSessionState> {
        self.active.as_ref()
    }

    pub fn is_active(&self) -> bool {
        self.active.is_some()
    }

    pub fn policy(&self) -> Option<IsolationPolicy> {
        self.active.as_ref().map(|s| s.policy)
    }

    pub fn record_ephemeral_turn(&mut self, note: String, now_ms: u64) -> bool {
        let Some(s) = self.active.as_mut() else {
            return false;
        };
        s.last_activity_ms = now_ms;
        s.ephemeral_turns.push(note);
        true
    }

    pub fn on_activity(&mut self, now_ms: u64) {
        if let Some(s) = self.active.as_mut() {
            s.last_activity_ms = now_ms;
        }
    }

    pub fn check_timeout(&mut self, now_ms: u64) -> Option<TeardownReport> {
        let reason = match self.active.as_ref() {
            Some(s) if now_ms >= s.expires_at_ms => ExitReason::SessionTtlExpired,
            Some(s) if now_ms.saturating_sub(s.last_activity_ms) >= s.idle_timeout_ms => {
                ExitReason::IdleTimeout
            }
            _ => return None,
        };
        self.exit(reason)
    }

    pub fn on_speaker_change(&mut self, speaker_id: Option<&str>) -> Option<TeardownReport> {
        let owner = self.active.as_ref()?.owner_id.as_str();
        if speaker_id == Some(owner) {
            return None;
        }
        self.exit(ExitReason::SpeakerChanged)
    }

    pub fn exit(&mut self, reason: ExitReason) -> Option<TeardownReport> {
        self.pending_request = None;
        self.pending_token = None;
        self.in_flight = None;
        let mut s = self.active.take()?;
        let wiped = s.ephemeral_turns.len();
        for t in &mut s.ephemeral_turns {
            t.clear();
        }
        s.ephemeral_turns.clear();
        Some(TeardownReport {
            session_id: s.session_id,
            reason,
            wiped_ephemeral_turns: wiped,
            ambient_stays_disabled: true,
        })
    }

    /// После аварийного перезапуска приватная сессия всегда выключена, эфемерные буферы пусты.
    pub fn recover_after_crash(&mut self) -> Option<TeardownReport> {
        self.pending_request = None;
        self.pending_token = None;
        self.exit(ExitReason::CrashRecovery)
    }

    /// Безопасный статус для панели — без текста разговоров, ключей и токенов.
    pub fn panel_status(&self) -> PrivatePanelStatus {
        match self.active.as_ref() {
            Some(s) => PrivatePanelStatus {
                active: true,
                pending_panel_confirm: false,
                expires_at_ms: Some(s.expires_at_ms),
                route_label: Some(s.route.label()),
                policy_strict: s.policy.is_fully_isolated(),
            },
            None => PrivatePanelStatus {
                active: false,
                pending_panel_confirm: self.pending_request.is_some(),
                expires_at_ms: None,
                route_label: None,
                policy_strict: true,
            },
        }
    }
}

/// The production panel must not create this lease unless it first binds a
/// specifically approved STT/LLM/TTS tuple to a dedicated adapter. A provider
/// is passed explicitly; there is no reference to Engine, Tools, shared
/// memory, journal, persistence or the normal Classic failover path.
pub(crate) trait IsolatedProvider: Sync {
    fn config(&self) -> &PrivateRouteConfig;
    fn stt<'a>(&'a self, pcm: &'a [i16]) -> PrivateStage<'a, String>;
    fn llm<'a>(&'a self, prompt: &'static str, text: &'a str) -> PrivateStage<'a, String>;
    fn tts<'a>(&'a self, text: &'a str) -> PrivateStage<'a, PrivateAudio>;
}

type PrivateStage<'a, T> =
    std::pin::Pin<Box<dyn std::future::Future<Output = Result<T, ()>> + Send + 'a>>;
const MAX_PRIVATE_SAMPLES: usize = 16_000 * 15;
const MAX_PRIVATE_CHARS: usize = 4_000;
const PRIVATE_PROMPT: &str =
    "Ответь только на текущую реплику. История и инструменты недоступны. Не выдумывай их результаты.";

pub(crate) struct PrivateAudio {
    pub rate: u32,
    pub pcm: Vec<i16>,
}
impl Drop for PrivateAudio {
    fn drop(&mut self) {
        self.pcm.fill(0);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PrivateTurnError {
    NotAuthorized,
    Busy,
    InvalidInput,
    SttFailed,
    LlmFailed,
    TtsFailed,
}

struct VolatileText(String);
impl Drop for VolatileText {
    fn drop(&mut self) {
        // Keep the initialized string valid before dropping it; no hidden
        // assumption about allocations made inside an external provider.
        unsafe { self.0.as_mut_vec() }.fill(0);
    }
}

struct PrivateTurnLease<'a> {
    manager: &'a std::sync::Mutex<PrivateSessionManager>,
    id: u64,
    now_ms: &'a (dyn Fn() -> u64 + Sync),
}

impl PrivateTurnLease<'_> {
    fn is_current(&self) -> bool {
        let now = (self.now_ms)();
        let mut manager = self.manager.lock().unwrap();
        manager.check_timeout(now);
        manager.active().is_some_and(|s| s.session_id == self.id && s.policy.is_fully_isolated())
    }

    async fn stage<T>(
        &self, call: PrivateStage<'_, T>, failure: PrivateTurnError,
    ) -> Result<T, PrivateTurnError> {
        use std::time::Duration;
        if !self.is_current() {
            return Err(PrivateTurnError::NotAuthorized);
        }
        let mut tick = tokio::time::interval(Duration::from_millis(25));
        let deadline = tokio::time::sleep(Duration::from_secs(8));
        tokio::pin!(call, deadline);
        loop {
            tokio::select! {
                biased;
                _ = tick.tick() => if !self.is_current() {
                    return Err(PrivateTurnError::NotAuthorized);
                },
                _ = &mut deadline => return Err(failure),
                output = &mut call => {
                    if !self.is_current() { return Err(PrivateTurnError::NotAuthorized); }
                    return output.map_err(|_| failure);
                }
            }
        }
    }
}

impl Drop for PrivateTurnLease<'_> {
    fn drop(&mut self) {
        let mut manager = self.manager.lock().unwrap();
        if manager.in_flight == Some(self.id) {
            manager.in_flight = None;
        }
    }
}

/// Isolated one-turn path, locally verified against synthetic providers. Do
/// not fall through to normal dialogue on any failure or lost authorization.
/// The caller owns a RAM-only PCM buffer and must consume the returned audio
/// in the same still-authorized session without caches or archives.
pub(crate) async fn run_isolated_turn(
    manager: &std::sync::Mutex<PrivateSessionManager>,
    owner: &str,
    pcm: &[i16],
    provider: &impl IsolatedProvider,
    now_ms: &(dyn Fn() -> u64 + Sync),
) -> Result<PrivateAudio, PrivateTurnError> {
    use PrivateTurnError::*;
    if pcm.is_empty() || pcm.len() > MAX_PRIVATE_SAMPLES {
        return Err(InvalidInput);
    }
    let id = {
        let now = now_ms();
        let mut guard = manager.lock().unwrap();
        guard.check_timeout(now);
        let state = guard.active().filter(|s| s.owner_id == owner && s.policy.is_fully_isolated()
            && &s.route == provider.config()).ok_or(NotAuthorized)?;
        let id = state.session_id;
        if guard.in_flight.is_some() {
            return Err(Busy);
        }
        guard.in_flight = Some(id);
        guard.on_activity(now);
        id
    };
    let lease = PrivateTurnLease { manager, id, now_ms };
    // Setup of each provider call is inert; the route owns exactly one broker
    // per role. Audio and text stages are never handed an instruction to retry.
    let text = VolatileText(lease.stage(Box::pin(async { provider.stt(pcm).await }), SttFailed).await?);
    if text.0.is_empty() || text.0.chars().count() > MAX_PRIVATE_CHARS
        || text.0.chars().any(|c| c.is_control() && !c.is_whitespace())
    {
        return Err(SttFailed);
    }
    let answer = VolatileText(lease.stage(Box::pin(async { provider.llm(PRIVATE_PROMPT, &text.0).await }), LlmFailed).await?);
    drop(text);
    if answer.0.is_empty() || answer.0.chars().count() > MAX_PRIVATE_CHARS {
        return Err(LlmFailed);
    }
    let audio = lease.stage(Box::pin(async { provider.tts(&answer.0).await }), TtsFailed).await?;
    if !(8000..=48_000).contains(&audio.rate)
        || audio.pcm.is_empty() || audio.pcm.len() > audio.rate as usize * 30
    {
        return Err(TtsFailed);
    }
    Ok(audio)
}

/// Буферы для теста на утечку синтетической фразы-канарейки (clean exit + crash/SIGKILL).
#[derive(Clone, Debug, Default)]
pub struct MockPersistenceBuffers {
    pub journal: Vec<String>,
    pub memory: Vec<String>,
    pub say_cache: Vec<String>,
    pub ha_phrase_cache: Vec<String>,
    pub heard_tape: Vec<String>,
    pub missed_timers: Vec<String>,
    pub logkeep_text: Vec<String>,
    pub next_turn_prompt: String,
}

impl MockPersistenceBuffers {
    /// Записывает событие только если соответствующий флаг `IsolationPolicy` его разрешает.
    pub fn record_turn_if_allowed(
        &mut self,
        policy: Option<IsolationPolicy>,
        user_text: &str,
        bot_text: &str,
    ) {
        let p = policy.unwrap_or(IsolationPolicy {
            skip_history: false,
            skip_memory: false,
            skip_journal: false,
            skip_say_cache: false,
            skip_ha_phrase_cache: false,
            skip_heard_tape: false,
            skip_missed_timers: false,
            skip_logkeep_text: false,
            block_ambient: false,
            block_mac_tools: false,
            block_briefings: false,
            disable_failover: false,
        });
        if !p.skip_journal {
            self.journal.push(format!("{user_text} | {bot_text}"));
        }
        if !p.skip_memory {
            self.memory.push(user_text.to_string());
        }
        if !p.skip_say_cache {
            self.say_cache.push(bot_text.to_string());
        }
        if !p.skip_ha_phrase_cache {
            self.ha_phrase_cache.push(bot_text.to_string());
        }
        if !p.skip_heard_tape {
            self.heard_tape.push(user_text.to_string());
        }
        if !p.skip_missed_timers {
            self.missed_timers.push(bot_text.to_string());
        }
        if !p.skip_logkeep_text {
            self.logkeep_text.push(format!("reply={bot_text}"));
        }
        if !p.skip_history {
            self.next_turn_prompt.push_str(user_text);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CanaryReport {
    pub leaked_surfaces: Vec<&'static str>,
}

impl CanaryReport {
    pub fn is_clean(&self) -> bool {
        self.leaked_surfaces.is_empty()
    }
}

pub fn scan_for_canary(canary: &str, buffers: &MockPersistenceBuffers) -> CanaryReport {
    let mut leaked = Vec::new();
    let check_vec = |items: &[String]| items.iter().any(|s| s.contains(canary));
    if check_vec(&buffers.journal) {
        leaked.push("journal");
    }
    if check_vec(&buffers.memory) {
        leaked.push("memory");
    }
    if check_vec(&buffers.say_cache) {
        leaked.push("say_cache");
    }
    if check_vec(&buffers.ha_phrase_cache) {
        leaked.push("ha_phrase_cache");
    }
    if check_vec(&buffers.heard_tape) {
        leaked.push("heard_tape");
    }
    if check_vec(&buffers.missed_timers) {
        leaked.push("missed_timers");
    }
    if check_vec(&buffers.logkeep_text) {
        leaked.push("logkeep_text");
    }
    if buffers.next_turn_prompt.contains(canary) {
        leaked.push("next_turn_prompt");
    }
    CanaryReport { leaked_surfaces: leaked }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CANARY_IN: &str = "CANARY-PRIV-9F3K-7284-TEAPOT";
    const CANARY_OUT: &str = "CANARY-REPLY-4M8P-TEAPOT";

    fn route() -> PrivateRouteConfig {
        PrivateRouteConfig {
            stt_provider: "vosk".into(),
            llm_provider: "openai".into(),
            llm_model: "gpt-4o-mini".into(),
            tts_provider: "elevenlabs".into(),
            tts_voice: "test-voice".into(),
        }
    }

    struct TestRoute {
        config: PrivateRouteConfig,
        calls: std::sync::Mutex<Vec<&'static str>>,
        wait_stt: bool,
    }

    impl IsolatedProvider for TestRoute {
        fn config(&self) -> &PrivateRouteConfig { &self.config }
        fn stt<'a>(&'a self, pcm: &'a [i16]) -> PrivateStage<'a, String> {
            Box::pin(async move {
                assert_eq!(pcm, [1, -2, 1, -2]);
                self.calls.lock().unwrap().push("stt");
                if self.wait_stt { std::future::pending::<()>().await; }
                Ok(CANARY_IN.into())
            })
        }
        fn llm<'a>(&'a self, prompt: &'static str, text: &'a str) -> PrivateStage<'a, String> {
            Box::pin(async move {
                assert_eq!(prompt, PRIVATE_PROMPT);
                assert!(!prompt.contains(CANARY_IN));
                assert_eq!(text, CANARY_IN);
                self.calls.lock().unwrap().push("llm");
                Ok(CANARY_OUT.into())
            })
        }
        fn tts<'a>(&'a self, answer: &'a str) -> PrivateStage<'a, PrivateAudio> {
            Box::pin(async move {
                assert_eq!(answer, CANARY_OUT);
                self.calls.lock().unwrap().push("tts");
                Ok(PrivateAudio { rate: 16_000, pcm: vec![1; 16] })
            })
        }
    }

    fn entered() -> std::sync::Mutex<PrivateSessionManager> {
        let mut mgr = PrivateSessionManager::new();
        mgr.issue_panel_token("owner", "synthetic-token", 10_000, 1_000).unwrap();
        mgr.confirm_from_panel("synthetic-token", "owner", route(), 60_000, 10_000, 2_000).unwrap();
        std::sync::Mutex::new(mgr)
    }

    #[tokio::test]
    async fn isolated_canary_goes_once_through_each_selected_provider_without_history() {
        let mgr = entered();
        let adapter = TestRoute { config: route(), calls: Default::default(), wait_stt: false };
        let pcm = [1, -2, 1, -2];
        assert!(matches!(run_isolated_turn(&mgr, "guest", &pcm, &adapter, &|| 3_000).await,
            Err(PrivateTurnError::NotAuthorized)));
        let reply = run_isolated_turn(&mgr, "owner", &pcm, &adapter, &|| 3_000).await.unwrap();
        assert_eq!(reply.rate, 16_000);
        assert_eq!(*adapter.calls.lock().unwrap(), ["stt", "llm", "tts"]);
        let mut mgr = mgr.lock().unwrap();
        assert!(mgr.active().unwrap().ephemeral_turns.is_empty());
        assert_eq!(mgr.exit(ExitReason::UserExit).unwrap().wiped_ephemeral_turns, 0);
        let status = serde_json::to_string(&mgr.panel_status()).unwrap();
        assert!(!status.contains(CANARY_IN) && !status.contains(CANARY_OUT));
    }

    #[tokio::test]
    async fn exit_during_stt_never_calls_llm_or_tts() {
        let mgr = entered();
        let adapter = TestRoute { config: route(), calls: Default::default(), wait_stt: true };
        let pcm = [1, -2, 1, -2];
        let (result, _) = tokio::join!(
            run_isolated_turn(&mgr, "owner", &pcm, &adapter, &|| 3_000),
            async {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                mgr.lock().unwrap().on_speaker_change(Some("other"));
            }
        );
        assert!(matches!(result, Err(PrivateTurnError::NotAuthorized)));
        assert_eq!(*adapter.calls.lock().unwrap(), ["stt"]);
        assert!(!mgr.lock().unwrap().is_active());
    }

    #[test]
    fn voice_phrase_never_activates_without_panel_confirmation() {
        let mut mgr = PrivateSessionManager::new();
        let req = mgr.request_entry_from_voice(1000);
        assert!(!req.prompt_text.is_empty());
        assert!(!mgr.is_active());
        assert!(mgr.panel_status().pending_panel_confirm);
        assert_eq!(
            mgr.confirm_from_panel("tok", "p1", route(), DEFAULT_SESSION_TTL_MS, 0, 1100),
            Err(PrivateSessionError::NoPendingToken)
        );
    }

    #[test]
    fn panel_token_is_single_use_owner_bound_and_ttl_limited() {
        let mut mgr = PrivateSessionManager::new();
        assert_eq!(
            mgr.issue_panel_token("p1", "tok1", MAX_CONFIRM_TOKEN_TTL_MS + 1, 1000),
            Err(PrivateSessionError::InvalidTtl)
        );
        mgr.issue_panel_token("p1", "tok1", 60_000, 1000).unwrap();
        assert_eq!(
            mgr.confirm_from_panel("wrong", "p1", route(), 60_000, 0, 2000),
            Err(PrivateSessionError::InvalidToken)
        );
        assert_eq!(
            mgr.confirm_from_panel("tok1", "guest", route(), 60_000, 0, 2000),
            Err(PrivateSessionError::OwnerMismatch)
        );
        assert_eq!(
            mgr.confirm_from_panel("tok1", "p1", route(), 60_000, 0, 61_000),
            Err(PrivateSessionError::TokenExpired)
        );

        mgr.issue_panel_token("p1", "tok2", 60_000, 70_000).unwrap();
        let st = mgr
            .confirm_from_panel("tok2", "p1", route(), 600_000, 120_000, 71_000)
            .unwrap();
        assert!(st.policy.is_fully_isolated());
        assert!(st.policy.disable_failover);
        assert!(st.policy.block_ambient);
        assert_eq!(
            mgr.confirm_from_panel("tok2", "p1", route(), 600_000, 120_000, 72_000),
            Err(PrivateSessionError::TokenAlreadyUsed)
        );
    }

    #[test]
    fn teardown_on_idle_ttl_speaker_change_and_crash_keeps_ambient_off() {
        let mut mgr = PrivateSessionManager::new();
        mgr.issue_panel_token("p1", "t1", 60_000, 0).unwrap();
        mgr.confirm_from_panel("t1", "p1", route(), 600_000, 60_000, 1000).unwrap();
        mgr.record_ephemeral_turn(CANARY_IN.into(), 2000);
        assert!(mgr.check_timeout(61_999).is_none());
        let rep = mgr.check_timeout(62_000).unwrap();
        assert_eq!(rep.reason, ExitReason::IdleTimeout);
        assert_eq!(rep.wiped_ephemeral_turns, 1);
        assert!(rep.ambient_stays_disabled);
        assert!(!mgr.is_active());

        // Speaker change to guest/unknown tears down immediately.
        mgr.issue_panel_token("p1", "t2", 60_000, 70_000).unwrap();
        mgr.confirm_from_panel("t2", "p1", route(), 600_000, 60_000, 71_000).unwrap();
        assert!(mgr.on_speaker_change(Some("p1")).is_none());
        let rep = mgr.on_speaker_change(Some("guest")).unwrap();
        assert_eq!(rep.reason, ExitReason::SpeakerChanged);
        assert!(rep.ambient_stays_disabled);

        // Hard TTL expiry.
        mgr.issue_panel_token("p1", "t3", 60_000, 80_000).unwrap();
        mgr.confirm_from_panel("t3", "p1", route(), 100_000, 200_000, 81_000).unwrap();
        let rep = mgr.check_timeout(181_000).unwrap();
        assert_eq!(rep.reason, ExitReason::SessionTtlExpired);

        // Crash recovery wipes ephemeral turns and never leaves private mode active.
        mgr.issue_panel_token("p1", "t4", 60_000, 200_000).unwrap();
        mgr.confirm_from_panel("t4", "p1", route(), 100_000, 50_000, 201_000).unwrap();
        mgr.record_ephemeral_turn(CANARY_IN.into(), 202_000);
        let rep = mgr.recover_after_crash().unwrap();
        assert_eq!(rep.reason, ExitReason::CrashRecovery);
        assert_eq!(rep.wiped_ephemeral_turns, 1);
        assert!(rep.ambient_stays_disabled);
        assert!(!mgr.is_active());
    }

    #[test]
    fn canary_phrase_never_leaks_on_clean_or_crash_exit() {
        let mut mgr = PrivateSessionManager::new();
        let mut bufs = MockPersistenceBuffers::default();

        // Private session active -> zero writes to any of the audited surfaces.
        mgr.issue_panel_token("p1", "t1", 60_000, 0).unwrap();
        mgr.confirm_from_panel("t1", "p1", route(), 600_000, 60_000, 1000).unwrap();
        bufs.record_turn_if_allowed(mgr.policy(), CANARY_IN, CANARY_OUT);
        let _ = mgr.exit(ExitReason::UserExit).unwrap();
        assert!(scan_for_canary(CANARY_IN, &bufs).is_clean());
        assert!(scan_for_canary(CANARY_OUT, &bufs).is_clean());

        // Crash path -> still zero leaks.
        mgr.issue_panel_token("p1", "t2", 60_000, 2000).unwrap();
        mgr.confirm_from_panel("t2", "p1", route(), 600_000, 60_000, 2100).unwrap();
        bufs.record_turn_if_allowed(mgr.policy(), CANARY_IN, CANARY_OUT);
        let _ = mgr.recover_after_crash().unwrap();
        assert!(scan_for_canary(CANARY_IN, &bufs).is_clean());
        assert!(scan_for_canary(CANARY_OUT, &bufs).is_clean());

        // Negative control: scanner catches leaks when isolation is off.
        bufs.record_turn_if_allowed(None, CANARY_IN, CANARY_OUT);
        let report = scan_for_canary(CANARY_IN, &bufs);
        assert!(!report.is_clean());
        assert!(report.leaked_surfaces.contains(&"journal"));
        assert!(report.leaked_surfaces.contains(&"heard_tape"));
        assert!(report.leaked_surfaces.contains(&"next_turn_prompt"));
    }

    #[test]
    fn route_validation_and_redacted_panel_status() {
        let bad = PrivateRouteConfig { stt_provider: "".into(), ..route() };
        assert!(bad.validate().is_err());

        let mut mgr = PrivateSessionManager::new();
        mgr.issue_panel_token("p1", "secret-tok", 60_000, 0).unwrap();
        mgr.confirm_from_panel("secret-tok", "p1", route(), 600_000, 60_000, 1000).unwrap();
        mgr.record_ephemeral_turn(CANARY_IN.into(), 2000);
        let json = serde_json::to_string(&mgr.panel_status()).unwrap();
        assert!(!json.contains(CANARY_IN));
        assert!(!json.contains("secret-tok"));
        assert!(json.contains("\"policy_strict\":true"));
        assert!(json.contains("vosk/openai/elevenlabs"));
    }
}
