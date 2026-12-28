//! W10: Изолированная приватная сессия (Supply E).
//!
//! Актуальный W10 исключает облако независимо от политики хранения, а также
//! Mac и любые локальные сетевые серверы. Вся цепочка должна быть проверена
//! на самой колонке. Одной декларации провайдера «local» недостаточно.
//!
//! Изолированный конвейер проверяется синтетически. Публичный вход выключен до
//! настройки и аудита реальных отдельных адаптеров на устройстве.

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
        // A provider name, even "local", is not evidence of on-device execution.
        // No production adapters have been linked and audited. Test doubles are
        // admitted only into the test executable, never from a settings file.
        #[cfg(test)]
        if self.stt_provider == "fixture-stt" && self.llm_provider == "fixture-llm"
            && self.tts_provider == "fixture-tts"
            && [&self.llm_model, &self.tts_voice].iter().all(|id| {
                !id.is_empty() && id.len() <= 128 &&
                    id.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.'))
            }) {
            return Ok(());
        }
        Err("private speech requires verified on-device adapters")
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

/// Exact route and time bounds displayed and approved together by a trusted
/// panel. Never derive them from a token holder's later request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PrivateApproval {
    route: PrivateRouteConfig,
    session_ttl_ms: u64,
    idle_timeout_ms: u64,
}

impl PrivateApproval {
    fn validate(&self) -> Result<(), PrivateSessionError> {
        self.route.validate().map_err(PrivateSessionError::InvalidRoute)?;
        if self.session_ttl_ms == 0 || self.session_ttl_ms > MAX_SESSION_TTL_MS
            || self.idle_timeout_ms > MAX_SESSION_TTL_MS
        {
            return Err(PrivateSessionError::InvalidTtl);
        }
        Ok(())
    }
}

struct PendingToken {
    token: VolatileText,
    owner_id: String,
    issued_at_ms: u64,
    expires_at_ms: u64,
    approval: PrivateApproval,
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
    // A counter suffices for test diagnostics. No conversation text is retained.
    pub ephemeral_turn_count: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExitReason {
    UserExit,
    SessionTtlExpired,
    IdleTimeout,
    SpeakerChanged,
    CrashRecovery,
    ClockRollback,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeardownReport {
    pub session_id: u64,
    pub reason: ExitReason,
    pub wiped_ephemeral_turns: usize,
    pub ambient_stays_disabled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrivateProductionBlocker {
    TrustedOwnerConfirmationNotWired,
    DedicatedSingleRouteAdaptersNotVerified,
    DedicatedInputOutputNotVerified,
    ProviderRetentionAndTransportNotAudited,
    RealLeakAndCancellationTestsMissing,
}

const PRODUCTION_BLOCKERS: [PrivateProductionBlocker; 5] = [
    PrivateProductionBlocker::TrustedOwnerConfirmationNotWired,
    PrivateProductionBlocker::DedicatedSingleRouteAdaptersNotVerified,
    PrivateProductionBlocker::DedicatedInputOutputNotVerified,
    PrivateProductionBlocker::ProviderRetentionAndTransportNotAudited,
    PrivateProductionBlocker::RealLeakAndCancellationTestsMissing,
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrivatePanelStatus {
    pub active: bool,
    pub pending_panel_confirm: bool,
    pub expires_at_ms: Option<u64>,
    pub route_label: Option<String>,
    pub policy_strict: bool,
    pub production_ready: bool,
    pub blockers: Vec<PrivateProductionBlocker>,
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
    ApprovalMismatch,
    SessionAlreadyActive,
    ClockRollback,
}

#[derive(Default)]
pub struct PrivateSessionManager {
    next_id: u64,
    pending_request: Option<PanelConfirmRequest>,
    pending_token: Option<PendingToken>,
    active: Option<PrivateSessionState>,
    in_flight: Option<u64>,
    last_clock_ms: Option<u64>,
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
        let _ = self.check_timeout(now_ms);
        if self.last_clock_ms == Some(now_ms) && !self.is_active() {
            self.pending_request = Some(req.clone());
        }
        req
    }

    /// Выдаёт одноразовый токен подтверждения для доверенной панели (cookie + X-Jarvis: 1).
    pub fn issue_panel_token(
        &mut self,
        owner_id: impl Into<String>,
        token: impl Into<String>,
        approval: PrivateApproval,
        ttl_ms: u64,
        now_ms: u64,
    ) -> Result<(), PrivateSessionError> {
        if self.check_timeout(now_ms).is_some_and(|r| r.reason == ExitReason::ClockRollback)
            || self.last_clock_ms.is_some_and(|last| now_ms < last)
        {
            return Err(PrivateSessionError::ClockRollback);
        }
        if self.is_active() {
            return Err(PrivateSessionError::SessionAlreadyActive);
        }
        approval.validate()?;
        if ttl_ms == 0 || ttl_ms > MAX_CONFIRM_TOKEN_TTL_MS {
            return Err(PrivateSessionError::InvalidTtl);
        }
        let owner_id = owner_id.into();
        let token = VolatileText(token.into());
        if owner_id.is_empty() || owner_id.len() > 64 ||
            !owner_id.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
            || token.0.is_empty() || token.0.len() > 256 || token.0.chars().any(|c| c.is_control() || c.is_whitespace())
        {
            return Err(PrivateSessionError::EmptyTokenOrOwner);
        }
        self.pending_token = Some(PendingToken {
            token,
            owner_id,
            issued_at_ms: now_ms,
            expires_at_ms: now_ms.saturating_add(ttl_ms),
            approval,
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
        let approval = PrivateApproval { route, session_ttl_ms, idle_timeout_ms };
        approval.validate()?;
        // Never allow an older clock reading to revive a previously expired grant.
        if self.last_clock_ms.is_some_and(|last| now_ms < last) {
            self.exit(ExitReason::ClockRollback);
            return Err(PrivateSessionError::ClockRollback);
        }
        self.last_clock_ms = Some(now_ms);
        let pending = self
            .pending_token
            .as_mut()
            .ok_or(PrivateSessionError::NoPendingToken)?;
        if pending.used {
            return Err(PrivateSessionError::TokenAlreadyUsed);
        }
        if now_ms < pending.issued_at_ms || now_ms >= pending.expires_at_ms {
            return Err(PrivateSessionError::TokenExpired);
        }
        if pending.owner_id != owner_id {
            return Err(PrivateSessionError::OwnerMismatch);
        }
        if pending.token.0 != token {
            return Err(PrivateSessionError::InvalidToken);
        }
        if pending.approval != approval {
            return Err(PrivateSessionError::ApprovalMismatch);
        }
        if self.active.is_some() {
            return Err(PrivateSessionError::SessionAlreadyActive);
        }
        pending.used = true;
        wipe_string(&mut pending.token.0);
        self.pending_request = None;

        self.next_id += 1;
        let idle = if idle_timeout_ms == 0 {
            DEFAULT_IDLE_TIMEOUT_MS.min(session_ttl_ms)
        } else {
            idle_timeout_ms.min(session_ttl_ms)
        };
        self.active = Some(PrivateSessionState {
            session_id: self.next_id,
            owner_id: owner_id.to_string(),
            route: approval.route,
            policy: IsolationPolicy::strict(),
            started_at_ms: now_ms,
            last_activity_ms: now_ms,
            expires_at_ms: now_ms.saturating_add(session_ttl_ms),
            idle_timeout_ms: idle,
            ephemeral_turn_count: 0,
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
        let _owned_text = VolatileText(note); // discard content even on a failed authorization.
        self.check_timeout(now_ms);
        let Some(s) = self.active.as_mut() else {
            return false;
        };
        s.last_activity_ms = now_ms;
        s.ephemeral_turn_count = s.ephemeral_turn_count.saturating_add(1);
        true
    }

    pub fn on_activity(&mut self, now_ms: u64) {
        self.check_timeout(now_ms);
        if let Some(s) = self.active.as_mut() {
            s.last_activity_ms = now_ms;
        }
    }

    pub fn check_timeout(&mut self, now_ms: u64) -> Option<TeardownReport> {
        if self.last_clock_ms.is_some_and(|last| now_ms < last) {
            return self.exit(ExitReason::ClockRollback);
        }
        self.last_clock_ms = Some(now_ms);
        if self.pending_request.as_ref().is_some_and(|r|
            now_ms.saturating_sub(r.requested_at_ms) >= MAX_CONFIRM_TOKEN_TTL_MS)
        {
            self.pending_request = None;
        }
        if self.pending_token.as_ref().is_some_and(|t| now_ms >= t.expires_at_ms) {
            self.pending_token = None;
        }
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
        // An audience change invalidates pending grants too; do not activate
        // later on an old owner's confirmation in the changed room.
        if self.active.as_ref().is_some_and(|s| speaker_id == Some(s.owner_id.as_str())) {
            return None;
        }
        self.exit(ExitReason::SpeakerChanged)
    }

    pub fn exit(&mut self, reason: ExitReason) -> Option<TeardownReport> {
        self.pending_request = None;
        self.pending_token = None;
        // The revoked lease must actually drop before another route starts.
        // A late old result cannot unblock or overwrite a later active turn.
        let s = self.active.take()?;
        let wiped = s.ephemeral_turn_count;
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
                production_ready: false,
                blockers: PRODUCTION_BLOCKERS.to_vec(),
            },
            None => PrivatePanelStatus {
                active: false,
                pending_panel_confirm: self.pending_request.is_some(),
                expires_at_ms: None,
                route_label: None,
                policy_strict: true,
                production_ready: false,
                blockers: PRODUCTION_BLOCKERS.to_vec(),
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
        for sample in &mut self.pcm {
            // SAFETY: sample references initialized, unique i16 storage.
            unsafe { std::ptr::write_volatile(sample, 0) };
        }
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

fn wipe_string(text: &mut String) {
    // SAFETY: replacing initialized UTF-8 bytes with NUL leaves valid UTF-8.
    // The guarantee covers only this allocation, not copies owned by adapters.
    for byte in unsafe { text.as_bytes_mut() } {
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
    text.clear();
}

struct VolatileText(String);
impl Drop for VolatileText {
    fn drop(&mut self) { wipe_string(&mut self.0); }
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
        manager.in_flight == Some(self.id) &&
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

/// Result owns the same private lease through delivery. The raw samples
/// remain private to this module; dropping a result wipes the owned PCM and
/// releases the turn. No production output adapter is registered.
pub(crate) struct PendingPrivateAudio<'a> {
    audio: PrivateAudio,
    lease: PrivateTurnLease<'a>,
}

impl PendingPrivateAudio<'_> {
    /// Synthetic-only consumer. The callback sees at most 20ms of samples
    /// while the lease is current, and must not cache or invoke the manager.
    /// This is not a production player: proper interruption/draining and
    /// physical first-frame authorization still require a dedicated adapter.
    #[cfg(test)]
    fn consume_fixture(self, mut consume: impl FnMut(u32, &[i16])) -> Result<(), PrivateTurnError> {
        let rate = self.audio.rate;
        for chunk in self.audio.pcm.chunks((rate / 50) as usize) {
            let now = (self.lease.now_ms)();
            let mut manager = self.lease.manager.lock().unwrap();
            manager.check_timeout(now);
            if manager.in_flight != Some(self.lease.id)
                || !manager.active().is_some_and(|s| s.session_id == self.lease.id && s.policy.is_fully_isolated())
            {
                return Err(PrivateTurnError::NotAuthorized);
            }
            consume(rate, chunk);
        }
        if !self.lease.is_current() {
            return Err(PrivateTurnError::NotAuthorized);
        }
        Ok(())
    }
}

/// Isolated one-turn path, locally verified against synthetic providers. Do
/// not fall through to normal dialogue on any failure or lost authorization.
/// Caller input must already be RAM-only. A pending result never grants an
/// unguarded read of its output PCM.
pub(crate) async fn run_isolated_turn<'a>(
    manager: &'a std::sync::Mutex<PrivateSessionManager>,
    owner: &str,
    pcm: &[i16],
    provider: &impl IsolatedProvider,
    now_ms: &'a (dyn Fn() -> u64 + Sync),
) -> Result<PendingPrivateAudio<'a>, PrivateTurnError> {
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
    let text = lease.stage(Box::pin(async { provider.stt(pcm).await.map(VolatileText) }), SttFailed).await?;
    if !valid_private_text(&text.0)
    {
        return Err(SttFailed);
    }
    let answer = lease.stage(Box::pin(async { provider.llm(PRIVATE_PROMPT, &text.0).await.map(VolatileText) }), LlmFailed).await?;
    drop(text);
    if !valid_private_text(&answer.0) {
        return Err(LlmFailed);
    }
    let audio = lease.stage(Box::pin(async { provider.tts(&answer.0).await }), TtsFailed).await?;
    if !(8000..=48_000).contains(&audio.rate)
        || audio.pcm.is_empty() || audio.pcm.len() > audio.rate as usize * 30
    {
        return Err(TtsFailed);
    }
    Ok(PendingPrivateAudio { audio, lease })
}

fn valid_private_text(text: &str) -> bool {
    !text.trim().is_empty() && text.len() <= MAX_PRIVATE_CHARS * 4
        && text.chars().count() <= MAX_PRIVATE_CHARS
        && !text.chars().any(|c| c.is_control() && !c.is_whitespace())
}

/// Synthetic-only persistence surface model. This does not perform an
/// actual process restart, filesystem audit, or SIGKILL test.
#[cfg(test)]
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

#[cfg(test)]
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

#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CanaryReport {
    pub leaked_surfaces: Vec<&'static str>,
}

#[cfg(test)]
impl CanaryReport {
    pub fn is_clean(&self) -> bool {
        self.leaked_surfaces.is_empty()
    }
}

#[cfg(test)]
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
            stt_provider: "fixture-stt".into(),
            llm_provider: "fixture-llm".into(),
            llm_model: "fixture-model".into(),
            tts_provider: "fixture-tts".into(),
            tts_voice: "test-voice".into(),
        }
    }

    fn issue(mgr: &mut PrivateSessionManager, owner: &str, token: &str, token_ttl: u64,
        now: u64, session_ttl_ms: u64, idle_timeout_ms: u64) -> Result<(), PrivateSessionError> {
        mgr.issue_panel_token(owner, token, PrivateApproval { route: route(), session_ttl_ms, idle_timeout_ms }, token_ttl, now)
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Fault { None, Stt, Llm, Tts, BadStt, BadLlm, BadTts, WaitStt, WaitLlm, WaitTts }

    struct TestRoute {
        config: PrivateRouteConfig,
        calls: std::sync::Mutex<Vec<&'static str>>,
        fault: Fault,
        long_audio: bool,
    }

    fn fixture(fault: Fault) -> TestRoute {
        TestRoute { config: route(), calls: Default::default(), fault, long_audio: false }
    }

    impl IsolatedProvider for TestRoute {
        fn config(&self) -> &PrivateRouteConfig { &self.config }
        fn stt<'a>(&'a self, pcm: &'a [i16]) -> PrivateStage<'a, String> {
            Box::pin(async move {
                assert_eq!(pcm, [1, -2, 1, -2]);
                self.calls.lock().unwrap().push("stt");
                if self.fault == Fault::WaitStt { std::future::pending::<()>().await; }
                match self.fault {
                    Fault::Stt => Err(()),
                    Fault::BadStt => Ok("   ".into()),
                    _ => Ok(CANARY_IN.into()),
                }
            })
        }
        fn llm<'a>(&'a self, prompt: &'static str, text: &'a str) -> PrivateStage<'a, String> {
            Box::pin(async move {
                assert_eq!(prompt, PRIVATE_PROMPT);
                assert!(!prompt.contains(CANARY_IN));
                assert_eq!(text, CANARY_IN);
                self.calls.lock().unwrap().push("llm");
                if self.fault == Fault::WaitLlm { std::future::pending::<()>().await; }
                match self.fault {
                    Fault::Llm => Err(()),
                    Fault::BadLlm => Ok("synthetic\0invalid".into()),
                    _ => Ok(CANARY_OUT.into()),
                }
            })
        }
        fn tts<'a>(&'a self, answer: &'a str) -> PrivateStage<'a, PrivateAudio> {
            Box::pin(async move {
                assert_eq!(answer, CANARY_OUT);
                self.calls.lock().unwrap().push("tts");
                if self.fault == Fault::WaitTts { std::future::pending::<()>().await; }
                match self.fault {
                    Fault::Tts => Err(()),
                    Fault::BadTts => Ok(PrivateAudio { rate: 0, pcm: vec![1; 16] }),
                    _ => Ok(PrivateAudio { rate: 16_000, pcm: vec![1; if self.long_audio { 640 } else { 16 }] }),
                }
            })
        }
    }

    fn entered() -> std::sync::Mutex<PrivateSessionManager> {
        let mut mgr = PrivateSessionManager::new();
        issue(&mut mgr, "owner", "synthetic-token", 10_000, 1_000, 60_000, 10_000).unwrap();
        mgr.confirm_from_panel("synthetic-token", "owner", route(), 60_000, 10_000, 2_000).unwrap();
        std::sync::Mutex::new(mgr)
    }

    #[tokio::test]
    async fn isolated_canary_goes_once_through_each_selected_provider_without_history() {
        let mgr = entered();
        let adapter = fixture(Fault::None);
        let pcm = [1, -2, 1, -2];
        assert!(matches!(run_isolated_turn(&mgr, "guest", &pcm, &adapter, &|| 3_000).await,
            Err(PrivateTurnError::NotAuthorized)));
        let reply = run_isolated_turn(&mgr, "owner", &pcm, &adapter, &|| 3_000).await.unwrap();
        let mut frames = 0;
        reply.consume_fixture(|rate, pcm| { assert_eq!(rate, 16_000); frames += pcm.len(); }).unwrap();
        assert_eq!(frames, 16);
        assert_eq!(*adapter.calls.lock().unwrap(), ["stt", "llm", "tts"]);
        let mut mgr = mgr.lock().unwrap();
        assert_eq!(mgr.active().unwrap().ephemeral_turn_count, 0);
        assert_eq!(mgr.exit(ExitReason::UserExit).unwrap().wiped_ephemeral_turns, 0);
        let status = serde_json::to_string(&mgr.panel_status()).unwrap();
        assert!(!status.contains(CANARY_IN) && !status.contains(CANARY_OUT));
    }

    #[tokio::test]
    async fn exit_during_stt_never_calls_llm_or_tts() {
        let mgr = entered();
        let adapter = fixture(Fault::WaitStt);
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

    #[tokio::test]
    async fn malformed_stage_output_and_failures_never_advance_or_fallback() {
        let cases: &[(Fault, PrivateTurnError, &[&str])] = &[
            (Fault::Stt, PrivateTurnError::SttFailed, &["stt"]),
            (Fault::BadStt, PrivateTurnError::SttFailed, &["stt"]),
            (Fault::Llm, PrivateTurnError::LlmFailed, &["stt", "llm"]),
            (Fault::BadLlm, PrivateTurnError::LlmFailed, &["stt", "llm"]),
            (Fault::Tts, PrivateTurnError::TtsFailed, &["stt", "llm", "tts"]),
            (Fault::BadTts, PrivateTurnError::TtsFailed, &["stt", "llm", "tts"]),
        ];
        for (fault, error, calls) in cases {
            let mgr = entered();
            let bad = fixture(*fault);
            let result = run_isolated_turn(&mgr, "owner", &[1,-2,1,-2], &bad, &|| 3_000).await;
            assert!(matches!(result, Err(actual) if actual == *error));
            assert_eq!(bad.calls.lock().unwrap().as_slice(), *calls);
            assert!(mgr.lock().unwrap().in_flight.is_none());
            assert_eq!(mgr.lock().unwrap().active().unwrap().ephemeral_turn_count, 0);
        }
    }

    #[tokio::test]
    async fn exit_between_provider_stages_and_output_is_fail_closed() {
        use std::sync::atomic::{AtomicU64, Ordering};
        for (fault, expected) in [(Fault::WaitLlm, &["stt", "llm"][..]), (Fault::WaitTts, &["stt", "llm", "tts"][..])] {
            let mgr = entered();
            let adapter = fixture(fault);
            let (result, _) = tokio::join!(
                run_isolated_turn(&mgr, "owner", &[1,-2,1,-2], &adapter, &|| 3_000),
                async {
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                    mgr.lock().unwrap().exit(ExitReason::UserExit);
                }
            );
            assert!(matches!(result, Err(PrivateTurnError::NotAuthorized)));
            assert_eq!(adapter.calls.lock().unwrap().as_slice(), expected);
        }

        let mgr = entered();
        let adapter = fixture(Fault::None);
        let pending = run_isolated_turn(&mgr, "owner", &[1,-2,1,-2], &adapter, &|| 3_000).await.unwrap();
        assert!(matches!(run_isolated_turn(&mgr, "owner", &[1,-2,1,-2], &adapter, &|| 3_000).await,
            Err(PrivateTurnError::Busy)));
        mgr.lock().unwrap().exit(ExitReason::UserExit);
        let mut frames = 0;
        assert_eq!(pending.consume_fixture(|_, pcm| frames += pcm.len()), Err(PrivateTurnError::NotAuthorized));
        assert_eq!(frames, 0);

        let mgr = entered();
        let adapter = TestRoute { long_audio: true, ..fixture(Fault::None) };
        let clock = AtomicU64::new(3_000);
        let now = || clock.load(Ordering::SeqCst);
        let pending = run_isolated_turn(&mgr, "owner", &[1,-2,1,-2], &adapter, &now).await.unwrap();
        let mut frames = 0;
        assert_eq!(pending.consume_fixture(|_, pcm| {
            frames += pcm.len();
            clock.store(62_000, Ordering::SeqCst);
        }), Err(PrivateTurnError::NotAuthorized));
        assert_eq!(frames, 320, "expiry after first fixture chunk prevents next chunk");
        assert!(!mgr.lock().unwrap().is_active());
    }

    #[tokio::test]
    async fn new_session_waits_for_revoked_old_turn_to_release_its_lease() {
        let mgr = entered();
        let adapter = fixture(Fault::None);
        let pending = run_isolated_turn(&mgr, "owner", &[1,-2,1,-2], &adapter, &|| 3_000).await.unwrap();
        {
            let mut guard = mgr.lock().unwrap();
            guard.exit(ExitReason::UserExit);
            issue(&mut guard, "owner", "new", 10_000, 3_100, 60_000, 10_000).unwrap();
            guard.confirm_from_panel("new", "owner", route(), 60_000, 10_000, 3_200).unwrap();
        }
        assert!(matches!(run_isolated_turn(&mgr, "owner", &[1,-2,1,-2], &adapter, &|| 3_300).await,
            Err(PrivateTurnError::Busy)));
        // Drop the old pending result; it cannot output to or unlock the new session.
        drop(pending);
        let fresh = run_isolated_turn(&mgr, "owner", &[1,-2,1,-2], &adapter, &|| 3_400).await.unwrap();
        fresh.consume_fixture(|_, _| {}).unwrap();
        assert_eq!(*adapter.calls.lock().unwrap(), ["stt", "llm", "tts", "stt", "llm", "tts"]);
    }

    #[tokio::test]
    async fn another_route_and_invalid_input_do_not_call_any_adapter() {
        let mgr = entered();
        let different = TestRoute { config: PrivateRouteConfig { tts_voice: "another".into(), ..route() }, ..fixture(Fault::None) };
        assert!(matches!(run_isolated_turn(&mgr, "owner", &[1,-2,1,-2], &different, &|| 3_000).await,
            Err(PrivateTurnError::NotAuthorized)));
        assert!(matches!(run_isolated_turn(&mgr, "owner", &[], &different, &|| 3_000).await,
            Err(PrivateTurnError::InvalidInput)));
        assert!(different.calls.lock().unwrap().is_empty());
    }

    #[test]
    fn exact_route_session_ttl_idle_and_audience_bind_the_panel_token() {
        let mut mgr = PrivateSessionManager::new();
        issue(&mut mgr, "p1", "t1", 10_000, 1_000, 60_000, 10_000).unwrap();
        for (config, ttl, idle) in [
            (PrivateRouteConfig { tts_voice: "another".into(), ..route() }, 60_000, 10_000),
            (PrivateRouteConfig { llm_model: "another".into(), ..route() }, 60_000, 10_000),
            (route(), 60_001, 10_000),
            (route(), 60_000, 10_001),
        ] {
            assert_eq!(mgr.confirm_from_panel("t1", "p1", config, ttl, idle, 2_000),
                Err(PrivateSessionError::ApprovalMismatch));
            assert!(!mgr.is_active());
        }
        mgr.on_speaker_change(Some("guest"));
        assert_eq!(mgr.confirm_from_panel("t1", "p1", route(), 60_000, 10_000, 2_000),
            Err(PrivateSessionError::NoPendingToken));

        issue(&mut mgr, "p1", "t2", 10_000, 2_000, 60_000, 10_000).unwrap();
        mgr.confirm_from_panel("t2", "p1", route(), 60_000, 10_000, 3_000).unwrap();
        assert_eq!(issue(&mut mgr, "p1", "replacement", 10_000, 3_000, 60_000, 10_000),
            Err(PrivateSessionError::SessionAlreadyActive));
        assert_eq!(mgr.check_timeout(2_999).unwrap().reason, ExitReason::ClockRollback);
        assert!(!mgr.is_active());
        assert_eq!(mgr.confirm_from_panel("t2", "p1", route(), 60_000, 10_000, 3_000),
            Err(PrivateSessionError::NoPendingToken));
    }

    #[test]
    fn pending_prompt_expires_without_ever_activating_a_session() {
        let mut mgr = PrivateSessionManager::new();
        mgr.request_entry_from_voice(1_000);
        assert!(mgr.panel_status().pending_panel_confirm);
        assert!(mgr.check_timeout(1_000 + MAX_CONFIRM_TOKEN_TTL_MS).is_none());
        assert!(!mgr.panel_status().pending_panel_confirm);
        assert!(!mgr.is_active());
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
            issue(&mut mgr, "p1", "tok1", MAX_CONFIRM_TOKEN_TTL_MS + 1, 1000, 60_000, 0),
            Err(PrivateSessionError::InvalidTtl)
        );
        issue(&mut mgr, "p1", "tok1", 60_000, 1000, 60_000, 0).unwrap();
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

        issue(&mut mgr, "p1", "tok2", 60_000, 70_000, 600_000, 120_000).unwrap();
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
        issue(&mut mgr, "p1", "t1", 60_000, 0, 600_000, 60_000).unwrap();
        mgr.confirm_from_panel("t1", "p1", route(), 600_000, 60_000, 1000).unwrap();
        mgr.record_ephemeral_turn(CANARY_IN.into(), 2000);
        assert!(mgr.check_timeout(61_999).is_none());
        let rep = mgr.check_timeout(62_000).unwrap();
        assert_eq!(rep.reason, ExitReason::IdleTimeout);
        assert_eq!(rep.wiped_ephemeral_turns, 1);
        assert!(rep.ambient_stays_disabled);
        assert!(!mgr.is_active());

        // Speaker change to guest/unknown tears down immediately.
        issue(&mut mgr, "p1", "t2", 60_000, 70_000, 600_000, 60_000).unwrap();
        mgr.confirm_from_panel("t2", "p1", route(), 600_000, 60_000, 71_000).unwrap();
        assert!(mgr.on_speaker_change(Some("p1")).is_none());
        let rep = mgr.on_speaker_change(Some("guest")).unwrap();
        assert_eq!(rep.reason, ExitReason::SpeakerChanged);
        assert!(rep.ambient_stays_disabled);

        // Hard TTL expiry.
        issue(&mut mgr, "p1", "t3", 60_000, 80_000, 100_000, 200_000).unwrap();
        mgr.confirm_from_panel("t3", "p1", route(), 100_000, 200_000, 81_000).unwrap();
        let rep = mgr.check_timeout(181_000).unwrap();
        assert_eq!(rep.reason, ExitReason::SessionTtlExpired);

        // Crash recovery wipes ephemeral turns and never leaves private mode active.
        issue(&mut mgr, "p1", "t4", 60_000, 200_000, 100_000, 50_000).unwrap();
        mgr.confirm_from_panel("t4", "p1", route(), 100_000, 50_000, 201_000).unwrap();
        mgr.record_ephemeral_turn(CANARY_IN.into(), 202_000);
        let rep = mgr.recover_after_crash().unwrap();
        assert_eq!(rep.reason, ExitReason::CrashRecovery);
        assert_eq!(rep.wiped_ephemeral_turns, 1);
        assert!(rep.ambient_stays_disabled);
        assert!(!mgr.is_active());
    }

    #[test]
    fn synthetic_surface_model_filters_canary_when_all_flags_are_set() {
        let mut mgr = PrivateSessionManager::new();
        let mut bufs = MockPersistenceBuffers::default();

        // Private session active -> zero writes to any of the audited surfaces.
        issue(&mut mgr, "p1", "t1", 60_000, 0, 600_000, 60_000).unwrap();
        mgr.confirm_from_panel("t1", "p1", route(), 600_000, 60_000, 1000).unwrap();
        bufs.record_turn_if_allowed(mgr.policy(), CANARY_IN, CANARY_OUT);
        let _ = mgr.exit(ExitReason::UserExit).unwrap();
        assert!(scan_for_canary(CANARY_IN, &bufs).is_clean());
        assert!(scan_for_canary(CANARY_OUT, &bufs).is_clean());

        // Crash path -> still zero leaks.
        issue(&mut mgr, "p1", "t2", 60_000, 2000, 600_000, 60_000).unwrap();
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
    fn private_voice_never_accepts_network_or_self_declared_local_providers() {
        for id in ["mac", "localhost", "local", "gemini-live-bio", "http://host"] {
            for stage in 0..3 {
                let mut config = route();
                let fields = [&mut config.stt_provider, &mut config.llm_provider, &mut config.tts_provider];
                *fields[stage] = id.into();
                assert!(config.validate().is_err());
            }
        }
    }

    #[test]
    fn route_validation_and_redacted_panel_status() {
        let bad = PrivateRouteConfig { stt_provider: "".into(), ..route() };
        assert!(bad.validate().is_err());

        let mut mgr = PrivateSessionManager::new();
        issue(&mut mgr, "p1", "secret-tok", 60_000, 0, 600_000, 60_000).unwrap();
        mgr.confirm_from_panel("secret-tok", "p1", route(), 600_000, 60_000, 1000).unwrap();
        mgr.record_ephemeral_turn(CANARY_IN.into(), 2000);
        let json = serde_json::to_string(&mgr.panel_status()).unwrap();
        assert!(!json.contains(CANARY_IN));
        assert!(!json.contains("secret-tok"));
        assert!(json.contains("\"policy_strict\":true"));
        assert!(json.contains("fixture-stt/fixture-llm/fixture-tts"));
        assert!(json.contains("\"production_ready\":false"));
        assert!(json.contains("dedicated_input_output_not_verified"));
    }


    // Process/filesystem test of the existing isolated runner, not production
    // ingress or hardware. Synthetic values only; no Player, Mic, or network.
    #[cfg(unix)]
    mod process_leak_fixture {
        use super::*;
        use std::{collections::BTreeMap, fs, path::{Path, PathBuf}, process::{Child, Command, Stdio},
            time::{Duration, Instant}};

        const CHILD_TEST: &str = "private_session::tests::process_leak_fixture::isolated_child";
        const MODE_ENV: &str = "JARVIS_W10_FIXTURE_MODE";
        const ROOT_ENV: &str = "JARVIS_W10_FIXTURE_ROOT";
        const BASELINE: &str = "fixture-normal-journal-baseline";
        const LOG_BASELINE: &str = "fixture-local-log-baseline";
        const PCM_IN: &[u8] = b"CANARY-PCM-IN-7B9E-0001X";
        const PCM_OUT: &[u8] = b"CANARY-PCM-OUT-7B9E-0001";

        fn samples(bytes: &[u8]) -> Vec<i16> {
            assert_eq!(bytes.len() % 2, 0);
            bytes.chunks_exact(2).map(|p| i16::from_le_bytes([p[0],p[1]])).collect()
        }

        fn no_canary(bytes: &[u8]) {
            use base64::{Engine as _, engine::general_purpose::STANDARD};
            let mut needles=vec![CANARY_IN.as_bytes().to_vec(),CANARY_OUT.as_bytes().to_vec(),PCM_IN.to_vec(),PCM_OUT.to_vec()];
            for marker in [PCM_IN,PCM_OUT] {
                needles.push(serde_json::to_vec(&samples(marker)).unwrap());
                needles.push(STANDARD.encode(marker).into_bytes());
            }
            for needle in needles {
                assert!(!bytes.windows(needle.len()).any(|w| w == needle.as_slice()),
                    "synthetic canary found in a tested persistence surface");
            }
        }

        // Real isolated runner, dedicated deterministic test provider only.
        struct ProcessRoute { config: PrivateRouteConfig, calls: std::sync::Mutex<Vec<&'static str>> }
        impl IsolatedProvider for ProcessRoute {
            fn config(&self) -> &PrivateRouteConfig { &self.config }
            fn stt<'a>(&'a self, pcm: &'a [i16]) -> PrivateStage<'a,String> {
                Box::pin(async move {
                    assert!(pcm==samples(PCM_IN).as_slice());
                    self.calls.lock().unwrap().push("stt");
                    Ok(CANARY_IN.into())
                })
            }
            fn llm<'a>(&'a self,prompt:&'static str,text:&'a str) -> PrivateStage<'a,String> {
                Box::pin(async move {
                    assert_eq!(prompt,PRIVATE_PROMPT);
                    no_canary(prompt.as_bytes());
                    assert!(text == CANARY_IN);
                    self.calls.lock().unwrap().push("llm");
                    Ok(CANARY_OUT.into())
                })
            }
            fn tts<'a>(&'a self,text:&'a str) -> PrivateStage<'a,PrivateAudio> {
                Box::pin(async move {
                    assert!(text == CANARY_OUT);
                    self.calls.lock().unwrap().push("tts");
                    Ok(PrivateAudio { rate:16_000,pcm:samples(PCM_OUT) })
                })
            }
        }

        fn inventory(dir:&Path) -> BTreeMap<PathBuf,Vec<u8>> {
            fn walk(dir:&Path, root:&Path, out:&mut BTreeMap<PathBuf,Vec<u8>>) {
                for entry in fs::read_dir(dir).unwrap() {
                    let entry=entry.unwrap();
                    let ty=entry.file_type().unwrap();
                    let path=entry.path();
                    assert!(!ty.is_symlink(),"fixture must not follow symlinks");
                    if ty.is_dir() {
                        walk(&path,root,out);
                    } else if ty.is_file() {
                        let bytes=fs::read(&path).unwrap();
                        no_canary(bytes.as_slice());
                        no_canary(path.strip_prefix(root).unwrap().to_string_lossy().as_bytes());
                        out.insert(path.strip_prefix(root).unwrap().to_owned(),bytes);
                    }
                }
            }
            let mut out=BTreeMap::new();
            walk(dir,dir,&mut out);
            out
        }

        fn wait_for_file(path:&Path) {
            let deadline=Instant::now()+Duration::from_secs(10);
            while !path.is_file() {
                assert!(Instant::now()<deadline,"fixture handshake timed out");
                std::thread::sleep(Duration::from_millis(10));
            }
        }

        struct TempRoot(PathBuf);
        impl Drop for TempRoot { fn drop(&mut self) { let _=fs::remove_dir_all(&self.0); } }
        struct FixtureChild(Child);
        impl Drop for FixtureChild {
            fn drop(&mut self) { let _=self.0.kill(); let _=self.0.wait(); }
        }
        impl FixtureChild {
            fn marker(&mut self,path:&Path) {
                let deadline=Instant::now()+Duration::from_secs(10);
                while !path.is_file() {
                    assert!(self.0.try_wait().unwrap().is_none(),"fixture child exited before handshake");
                    assert!(Instant::now()<deadline,"fixture child handshake timed out");
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
            fn finish(&mut self) -> std::process::ExitStatus {
                let deadline=Instant::now()+Duration::from_secs(10);
                loop {
                    if let Some(status)=self.0.try_wait().unwrap() { return status; }
                    assert!(Instant::now()<deadline,"fixture child did not exit");
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        }

        fn spawn(root:&Path, mode:&str) -> FixtureChild {
            let stdout=fs::File::create(root.join(format!("{mode}.stdout"))).unwrap();
            let stderr=fs::File::create(root.join(format!("{mode}.stderr"))).unwrap();
            FixtureChild(Command::new(std::env::current_exe().unwrap())
                .args(["--exact",CHILD_TEST,"--ignored","--nocapture","--test-threads=1"])
                .current_dir(root).env_clear().env("HOME",root).env("TMPDIR",root)
                .env(MODE_ENV,mode).env(ROOT_ENV,root)
                .stdin(Stdio::null()).stdout(Stdio::from(stdout)).stderr(Stdio::from(stderr))
                .spawn().unwrap())
        }

        // Ignored in ordinary discovery; invoked only by our test binary
        // parent with a fresh temp directory and a cleared environment.
        #[test]
        #[ignore = "isolated W10 subprocess helper"]
        fn isolated_child() {
            let mode=std::env::var(MODE_ENV).expect("fixture subprocess only");
            assert!(matches!(mode.as_str(),"clean"|"cancel"|"crash"|"restart"));
            let root=PathBuf::from(std::env::var_os(ROOT_ENV).expect("fixture root"));
            assert_eq!(fs::canonicalize(&root).unwrap(),fs::canonicalize(std::env::current_dir().unwrap()).unwrap());
            assert!(root.file_name().unwrap().to_string_lossy().starts_with("w10-fixture-"));
            let data=root.join("data");
            fs::create_dir_all(&data).unwrap();
            let _store=crate::settings::Store::open(data.join("settings.json")).unwrap();
            let memory=crate::memory::Memory::load(data.join("chatgpt-chat.json"),Box::new(||true),
                Box::new(||jiff::Timestamp::from_second(1_800_000_000).unwrap().to_zoned(jiff::tz::TimeZone::UTC)));
            if mode=="restart" {
                assert!(!PrivateSessionManager::new().is_active());
                let context=memory.context(4000);
                assert!(context.contains(BASELINE),"ordinary baseline still readable after restart");
                no_canary(context.as_bytes());
                inventory(&data);
                return;
            }

            // Prove the real normal journal→memory persistence path and logging
            // are working, not mocked/empty. The private runner receives none
            // of these handles and may not alter their baseline.
            let journal=crate::journal::Journal::default();
            let memory_hook=memory.clone();
            *journal.on_remember.lock().unwrap()=Some(Box::new(move |turn|memory_hook.add(&turn.text,&turn.answer)));
            journal.note("fixture",BASELINE,"ordinary fixture response");
            assert!(memory.context(4000).contains(BASELINE));
            assert_eq!(journal.history().len(),1);
            crate::logkeep::start(&data);
            crate::logkeep::push(log::Level::Info,&format!("{LOG_BASELINE}\n"));
            crate::logkeep::flush();
            let tape=crate::heard::store().open();
            crate::heard::store().push(tape,&[17,23]);
            let normal_journal=serde_json::to_vec(&journal.items(100)).unwrap();
            let normal_history=serde_json::to_vec(&journal.history()).unwrap();
            let normal_context=memory.context(4000);
            fs::write(root.join("baseline-ready"),b"ready").unwrap();
            wait_for_file(&root.join("go"));

            let mgr=entered();
            let adapter=ProcessRoute{config:route(),calls:Default::default()};
            let pcm=samples(PCM_IN);
            let rt=tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
            rt.block_on(async {
                let reply=run_isolated_turn(&mgr,"owner",&pcm,&adapter,&||3_000).await.unwrap();
                assert_eq!(*adapter.calls.lock().unwrap(),["stt","llm","tts"]);
                assert_eq!(crate::heard::store().pos(tape),2);
                assert_eq!(crate::heard::store().open(),tape+1);
                assert!(normal_journal==serde_json::to_vec(&journal.items(100)).unwrap());
                assert!(normal_history==serde_json::to_vec(&journal.history()).unwrap());
                assert!(normal_context==memory.context(4000));
                if mode=="crash" {
                    // Hold an outstanding output lease and synthetic bytes in
                    // memory. Parent kills only this test subprocess, never
                    // a real service. No destructors run in the crash branch.
                    fs::write(root.join("private-ready"),b"ready").unwrap();
                    std::thread::sleep(Duration::from_secs(10));
                    drop(reply);
                    panic!("parent failed to terminate isolated fixture");
                }
                if mode=="cancel" {
                    mgr.lock().unwrap().exit(ExitReason::UserExit).unwrap();
                    let mut frames=0;
                    assert!(matches!(reply.consume_fixture(|_,_|frames+=1),Err(PrivateTurnError::NotAuthorized)));
                    assert_eq!(frames,0);
                } else {
                    let mut actual=Vec::new();
                    reply.consume_fixture(|rate,chunk|{
                        assert_eq!(rate,16_000);
                        actual.extend_from_slice(chunk);
                    }).unwrap();
                    assert!(actual==samples(PCM_OUT));
                    mgr.lock().unwrap().exit(ExitReason::UserExit).unwrap();
                }
                assert!(!mgr.lock().unwrap().is_active());
                no_canary(&serde_json::to_vec(&mgr.lock().unwrap().panel_status()).unwrap());
            });
            assert!(normal_journal==serde_json::to_vec(&journal.items(100)).unwrap());
            assert!(normal_history==serde_json::to_vec(&journal.history()).unwrap());
            assert!(normal_context==memory.context(4000));
            no_canary(memory.context(4000).as_bytes());
            crate::logkeep::flush();
        }

        #[test]
        fn private_runner_process_filesystem_canaries_clean_cancel_crash_and_restart() {
            let temp=TempRoot(std::env::temp_dir().join(format!("w10-fixture-{}",crate::settings::rand_hex(8))));
            fs::create_dir(&temp.0).unwrap();
            for mode in ["clean","cancel","crash"] {
                let root=temp.0.join(format!("w10-fixture-{mode}"));
                fs::create_dir(&root).unwrap();
                let mut child=spawn(&root,mode);
                child.marker(&root.join("baseline-ready"));
                let baseline=inventory(&root.join("data"));
                assert!(baseline.keys().any(|p|p.ends_with("settings.json")));
                assert!(baseline.values().any(|b|b.windows(BASELINE.len()).any(|w|w==BASELINE.as_bytes())));
                assert!(baseline.values().any(|b|b.windows(LOG_BASELINE.len()).any(|w|w==LOG_BASELINE.as_bytes())));
                fs::write(root.join("go"),b"go").unwrap();
                if mode=="crash" {
                    child.marker(&root.join("private-ready"));
                    child.0.kill().unwrap();
                    assert!(!child.finish().success());
                } else {
                    assert!(child.finish().success(),"clean/cancel fixture failed");
                }
                let after=inventory(&root.join("data"));
                assert!(baseline==after,"private fixture unexpectedly changed persisted baseline");
                // Includes captured stdout/stderr and binary file bytes, not
                // just JSON fields or file names.
                inventory(&root);
                if mode=="crash" {
                    let mut restart=spawn(&root,"restart");
                    assert!(restart.finish().success(),"restart fixture failed");
                    inventory(&root);
                }
            }
        }
    }
}
