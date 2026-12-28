//! Политика фонового участия (ambient): права, режимы, одобренные факты,
//! фильтрация аудитории, поколение кандидатов, 60-секундный контекст продолжения
//! и строгая валидация ответов плагина решения.
//!
//! Модуль автономен: использует только `std`, `serde` и `serde_json`.
//! Не читает сырой JSONL, не ходит в сеть, не управляет LED/свечением и не
//! переключает провайдеров STT автоматически.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Версия проводного контракта `ambient.decide` и `capabilities.ambient`.
pub const SCHEMA_VERSION: &str = "1.0";
/// Максимальная длина одобренной короткой формулировки (в символах UTF-8).
pub const MAX_FACT_LINE_CHARS: usize = 240;
/// Максимум кандидатов в одном запросе к плагину решения.
pub const MAX_CANDIDATES: usize = 3;
/// Максимальная длина текстового окна в запросе к плагину решения (в символах UTF-8).
pub const MAX_RECENT_TEXT_CHARS: usize = 2000;
/// Silent pilot has no proof of room occupancy, even with owner voice recognition.
pub(crate) const PILOT_AUDIENCE: Audience = Audience::Unknown;
/// Минимальный и максимальный срок явного разрешения фона (в минутах).
pub const MIN_GRANT_TTL_MINUTES: u32 = 1;
pub const MAX_GRANT_TTL_MINUTES: u32 = 480;
/// Максимальное число оценок обратной связи в оперативном кольце.
pub const MAX_FEEDBACK_ENTRIES: usize = 200;

/// Стартовые значения фазы B из `W0-INTEGRATION-SPEC.md` и `shared-fixtures.json`.
pub const DEFAULT_WINDOW_SECONDS: u32 = 40;
pub const DEFAULT_PAUSE_TRIGGER_MS: u64 = 1200;
pub const DEFAULT_CANDIDATE_TTL_MS: u64 = 4000;
pub const DEFAULT_MIN_INTERVAL_SECONDS: u64 = 600;
pub const DEFAULT_MAX_COMMENTS_PER_HOUR: u32 = 2;
pub const DEFAULT_CONTINUATION_TTL_SECONDS: u64 = 60;
pub const DEFAULT_DECISION_TIMEOUT_MS: u64 = 1200;
pub const DEFAULT_TOPIC_COOLDOWN_SECONDS: u64 = 600;
pub const DEFAULT_ECHO_TAIL_MS: u64 = 1200;

/// Подстрока, которую `gemini-live-bio::extract_initial_speaker` ищет через `rfind`
/// (W0 §6, п. 1). Блок контекста продолжения никогда не должен её содержать.
pub const FORBIDDEN_BIO_MARKER: &str = "\nПо голосу сейчас говорит ";
const FORBIDDEN_BIO_PHRASE: &str = "По голосу сейчас говорит ";

const HOUR_MS: u64 = 3_600_000;
const MINUTE_MS: u64 = 60_000;
const SECOND_MS: u64 = 1_000;

/// Строгий белый список инструментов для гостя и неизвестного собеседника.
/// Всё, чего здесь нет (память, Mac, личные плагины, умный дом и т.д.), скрывается.
pub const GUEST_ALLOWED_TOOLS: &[&str] = &[
    "play_music",
    "music_control",
    "set_speaker_volume",
    "get_battery_status",
    "end_conversation",
];

/// Дополнительные личные/административные инструменты, закрытые и для `Household`.
const PERSONAL_ONLY_TOOLS: &[&str] = &[
    "recall_conversation",
    "edit_memory",
    "switch_profile",
    "review_current_wake",
    "ask_gemini_agent",
];

/// Текущая аудитория в комнате. Биометрия одного говорящего никогда не
/// доказывает, что все слушатели являются владельцем.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Audience {
    OwnerOnly,
    Household,
    Guest,
    #[default]
    Unknown,
}

/// Область видимости одобренного факта.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FactScope {
    OwnerOnly,
    Household,
    Public,
}

impl FactScope {
    pub fn visible_to(self, audience: Audience) -> bool {
        match audience {
            Audience::OwnerOnly => true,
            Audience::Household => matches!(self, FactScope::Household | FactScope::Public),
            Audience::Guest | Audience::Unknown => matches!(self, FactScope::Public),
        }
    }
}

/// Уровень уверенности в говорящем для `allowed_context`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeakerConfidence {
    OwnerHigh,
    OwnerLikely,
    UnknownGroup,
}

/// Решение плагина `ambient.decide`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Silence,
    Comment,
}

/// Код причины из замороженного контракта W0 §3.2.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReasonCode {
    CandidateSelected,
    AlreadyDiscussed,
    NoRelevantCandidate,
    LowConfidence,
    BadTiming,
    PolicyBlocked,
    BudgetExhausted,
    PluginTimeout,
    PluginUnavailable,
    InvalidCandidateId,
    MalformedReply,
    StaleGeneration,
}

/// Причина паузы/блокировки из `shared-fixtures.json`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PauseReason {
    None,
    #[default]
    Disabled,
    GrantExpired,
    MicMuted,
    Dnd,
    NightMode,
    Focus,
    CallActive,
    PrivateMode,
    DialogActive,
    MediaPlaying,
    AlarmRinging,
    RateLimited,
    BudgetExhausted,
    SttUnavailable,
    DecisionUnavailable,
    /// No eligible context for the silent pilot; do not reveal fact metadata.
    WaitingForContext,
    NetworkRouteUnselected,
}

/// Состояние фонового режима для `GET /api/state`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AmbientState {
    #[default]
    Disabled,
    Paused,
    Active,
}

/// Этап конвейера, перед которым выполняется единая проверка `evaluate_gate`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GateStage {
    Capture,
    SendStt,
    BuildContext,
    RunTool,
    Speak,
}

/// Настроение влияет только на подачу речи и никогда не обходит политику.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mood {
    #[default]
    Warm,
    Focused,
    Playful,
    Tired,
    Alert,
}

/// Исход попытки фонового воспроизведения (W0 §3.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackOutcome {
    Skipped,
    Expired,
    Error,
    Interrupted,
    Completed,
}

/// Оценка качества вмешательства без текста разговора.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeedbackRating {
    Good,
    Bad,
    Interrupted,
}

/// Источник события для проверки исключений DND.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrustedSource {
    /// Фоновая речь никогда не считается доверенным источником.
    BackgroundSpeech,
    /// Ответ/оценка срочности модели без явного разрешения владельца.
    ModelUrgency,
    /// Внешнее событие от источника, явно выбранного владельцем.
    OwnerConfiguredExternal,
}

/// Запрос на включение временного разрешения фона (`POST /api/ambient/enable`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnableGrantRequest {
    pub ttl_minutes: u32,
    pub consent_ack: bool,
    pub stt_provider: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GrantError {
    ConsentRequired,
    InvalidTtl(u32),
    MissingSttProvider,
    MultipleSttProviders,
    ManualFocusActive,
}

/// Явное разрешение владельца на фоновое участие с обязательным конечным сроком.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AmbientGrant {
    pub enabled: bool,
    pub consent_ack: bool,
    pub ttl_minutes: u32,
    pub granted_at_ms: Option<u64>,
    pub expires_at_ms: Option<u64>,
    pub stt_provider: String,
}

impl AmbientGrant {
    pub fn enable(&mut self, req: EnableGrantRequest, now_ms: u64) -> Result<(), GrantError> {
        if !req.consent_ack {
            return Err(GrantError::ConsentRequired);
        }
        if !(MIN_GRANT_TTL_MINUTES..=MAX_GRANT_TTL_MINUTES).contains(&req.ttl_minutes) {
            return Err(GrantError::InvalidTtl(req.ttl_minutes));
        }
        let provider = req.stt_provider.trim();
        if provider.is_empty() {
            return Err(GrantError::MissingSttProvider);
        }
        // Запрещаем списки провайдеров (нет скрытого автоперебора в фоновом STT).
        if provider.contains(',') || provider.contains(';') || provider.split_whitespace().count() > 1 {
            return Err(GrantError::MultipleSttProviders);
        }
        let expires = now_ms.saturating_add(u64::from(req.ttl_minutes).saturating_mul(MINUTE_MS));
        self.enabled = true;
        self.consent_ack = true;
        self.ttl_minutes = req.ttl_minutes;
        self.granted_at_ms = Some(now_ms);
        self.expires_at_ms = Some(expires);
        self.stt_provider = provider.to_owned();
        Ok(())
    }

    pub fn is_active(&self, now_ms: u64) -> bool {
        self.enabled
            && self.consent_ack
            && !self.stt_provider.trim().is_empty()
            && self.expires_at_ms.is_some_and(|exp| now_ms < exp)
    }

    pub fn revoke(&mut self) {
        self.enabled = false;
        self.consent_ack = false;
        self.ttl_minutes = 0;
        self.granted_at_ms = None;
        self.expires_at_ms = None;
    }

    /// После перезапуска фон всегда выключен.
    pub fn reset_on_restart(&mut self) {
        self.revoke();
    }
}

/// Ортогональные флаги тишины и занятости: снятие одного не затирает остальные.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Silencers {
    pub muted: bool,
    pub dnd: bool,
    /// Ночная пауза сохраняется после перезапуска.
    pub night_pause: bool,
    pub focus: bool,
    pub in_call: bool,
    pub private_mode: bool,
    pub active_dialog: bool,
    pub media_playing: bool,
    pub own_speech_playing: bool,
    pub alarm_active: bool,
    pub echo_tail_until_ms: Option<u64>,
}

impl Silencers {
    pub fn echo_tail_active(&self, now_ms: u64) -> bool {
        self.echo_tail_until_ms.is_some_and(|until| now_ms < until)
    }

    /// Завершение созвона снимает ТОЛЬКО блокировку созвона.
    pub fn clear_in_call(&mut self) {
        self.in_call = false;
    }

    pub fn set_own_speech_playing(&mut self, playing: bool, echo_tail_ms: u64, now_ms: u64) {
        if self.own_speech_playing && !playing {
            let until = now_ms.saturating_add(echo_tail_ms);
            self.echo_tail_until_ms = Some(
                self.echo_tail_until_ms
                    .map_or(until, |prev| prev.max(until)),
            );
        }
        self.own_speech_playing = playing;
    }

    /// Сбрасывает только эфемерные runtime-флаги; `night_pause` сохраняется!
    pub fn reset_transient_on_restart(&mut self) {
        self.in_call = false;
        self.active_dialog = false;
        self.own_speech_playing = false;
        self.alarm_active = false;
        self.echo_tail_until_ms = None;
    }
}

/// Доступность независимых сервисов.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Availability {
    pub stt_available: bool,
    pub decision_plugin_available: bool,
    pub mac_available: bool,
    pub network_available: bool,
}

impl Availability {
    pub fn all_available() -> Self {
        Self {
            stt_available: true,
            decision_plugin_available: true,
            mac_available: true,
            network_available: true,
        }
    }
}

/// Лимиты фонового режима (значения по умолчанию соответствуют W0 §3.4 и фазе B).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AmbientLimits {
    pub window_seconds: u32,
    pub pause_trigger_ms: u64,
    pub candidate_ttl_ms: u64,
    pub min_interval_seconds: u64,
    pub max_comments_per_hour: u32,
    pub continuation_ttl_seconds: u64,
    pub decision_timeout_ms: u64,
    pub topic_cooldown_seconds: u64,
    pub stt_minutes_cap_today: f64,
    pub cost_usd_cap_today: f64,
}

impl Default for AmbientLimits {
    fn default() -> Self {
        Self {
            window_seconds: DEFAULT_WINDOW_SECONDS,
            pause_trigger_ms: DEFAULT_PAUSE_TRIGGER_MS,
            candidate_ttl_ms: DEFAULT_CANDIDATE_TTL_MS,
            min_interval_seconds: DEFAULT_MIN_INTERVAL_SECONDS,
            max_comments_per_hour: DEFAULT_MAX_COMMENTS_PER_HOUR,
            continuation_ttl_seconds: DEFAULT_CONTINUATION_TTL_SECONDS,
            decision_timeout_ms: DEFAULT_DECISION_TIMEOUT_MS,
            topic_cooldown_seconds: DEFAULT_TOPIC_COOLDOWN_SECONDS,
            stt_minutes_cap_today: 0.0,
            cost_usd_cap_today: 0.0,
        }
    }
}

/// Дневные счётчики расхода и частоты вмешательств (без текстов разговоров).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AmbientBudget {
    pub stt_minutes_used_today: f64,
    pub cost_usd_today: f64,
    pub decision_calls_today: u64,
    pub comments_completed_today: u64,
    pub would_comment_today: u64,
    pub skipped_today: u64,
    pub interrupted_today: u64,
    pub errors_today: u64,
    pub recent_comment_timestamps_ms: Vec<u64>,
}

impl AmbientBudget {
    /// Fail-closed: невалидные (NaN/inf/<0) значения лимита или расхода считаются исчерпанием.
    pub fn is_exhausted(&self, limits: &AmbientLimits) -> bool {
        if !limits.stt_minutes_cap_today.is_finite()
            || !limits.cost_usd_cap_today.is_finite()
            || !self.stt_minutes_used_today.is_finite()
            || !self.cost_usd_today.is_finite()
            || limits.stt_minutes_cap_today < 0.0
            || limits.cost_usd_cap_today < 0.0
            || self.stt_minutes_used_today < 0.0
            || self.cost_usd_today < 0.0
        {
            return true;
        }
        let stt_over = limits.stt_minutes_cap_today > 0.0
            && self.stt_minutes_used_today >= limits.stt_minutes_cap_today;
        let cost_over =
            limits.cost_usd_cap_today > 0.0 && self.cost_usd_today >= limits.cost_usd_cap_today;
        stt_over || cost_over
    }

    pub fn is_rate_limited(&self, limits: &AmbientLimits, now_ms: u64) -> bool {
        let hour_cutoff = now_ms.saturating_sub(HOUR_MS);
        let in_last_hour = self
            .recent_comment_timestamps_ms
            .iter()
            .filter(|&&ts| ts > hour_cutoff && ts <= now_ms)
            .count();
        if in_last_hour >= limits.max_comments_per_hour as usize {
            return true;
        }
        let min_gap_ms = limits.min_interval_seconds.saturating_mul(SECOND_MS);
        if min_gap_ms > 0
            && let Some(&last) = self
                .recent_comment_timestamps_ms
                .iter()
                .filter(|&&ts| ts <= now_ms)
                .max()
            && now_ms.saturating_sub(last) < min_gap_ms
        {
            return true;
        }
        false
    }

    pub fn charge_comment(&mut self, now_ms: u64) {
        let hour_cutoff = now_ms.saturating_sub(HOUR_MS);
        self.recent_comment_timestamps_ms
            .retain(|&ts| ts > hour_cutoff);
        self.recent_comment_timestamps_ms.push(now_ms);
    }

    pub fn reset_day(&mut self) {
        self.stt_minutes_used_today = 0.0;
        self.cost_usd_today = 0.0;
        self.decision_calls_today = 0;
        self.comments_completed_today = 0;
        self.would_comment_today = 0;
        self.skipped_today = 0;
        self.interrupted_today = 0;
        self.errors_today = 0;
    }
}

/// Персистентные настройки для `Settings.ambient` (`#[serde(default)]`).
/// Старые `settings.json` читаются без миграции; фон всегда выключен по умолчанию.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AmbientSettings {
    pub enabled: bool,
    pub night_pause: bool,
    pub night_pause_until_ms: Option<u64>,
    pub stt_provider: String,
    /// A single manually configured private IPv4:2700. Not a grant.
    pub vosk_lan_endpoint: String,
    pub window_seconds: u32,
    pub pause_trigger_ms: u64,
    pub candidate_ttl_ms: u64,
    pub min_interval_seconds: u64,
    pub max_comments_per_hour: u32,
    pub continuation_ttl_seconds: u64,
    pub decision_timeout_ms: u64,
    pub topic_cooldown_seconds: u64,
    pub stt_minutes_cap_today: f64,
    pub cost_usd_cap_today: f64,
    pub mood: Mood,
    /// Разрешить явным событиям от владельца обходить DND (по умолчанию false).
    pub allow_trusted_dnd_bypass: bool,
}

impl Default for AmbientSettings {
    fn default() -> Self {
        let limits = AmbientLimits::default();
        Self {
            enabled: false,
            night_pause: false,
            night_pause_until_ms: None,
            stt_provider: String::new(),
            vosk_lan_endpoint: String::new(),
            window_seconds: limits.window_seconds,
            pause_trigger_ms: limits.pause_trigger_ms,
            candidate_ttl_ms: limits.candidate_ttl_ms,
            min_interval_seconds: limits.min_interval_seconds,
            max_comments_per_hour: limits.max_comments_per_hour,
            continuation_ttl_seconds: limits.continuation_ttl_seconds,
            decision_timeout_ms: limits.decision_timeout_ms,
            topic_cooldown_seconds: limits.topic_cooldown_seconds,
            stt_minutes_cap_today: limits.stt_minutes_cap_today,
            cost_usd_cap_today: limits.cost_usd_cap_today,
            mood: Mood::Warm,
            allow_trusted_dnd_bypass: false,
        }
    }
}

impl AmbientSettings {
    pub fn night_paused_at(&self, now_ms: u64) -> bool {
        self.night_pause && self.night_pause_until_ms.is_none_or(|until| now_ms < until)
    }

    pub fn limits(&self) -> AmbientLimits {
        AmbientLimits {
            window_seconds: self.window_seconds,
            pause_trigger_ms: self.pause_trigger_ms,
            candidate_ttl_ms: self.candidate_ttl_ms,
            min_interval_seconds: self.min_interval_seconds,
            max_comments_per_hour: self.max_comments_per_hour,
            continuation_ttl_seconds: self.continuation_ttl_seconds,
            decision_timeout_ms: self.decision_timeout_ms,
            topic_cooldown_seconds: self.topic_cooldown_seconds,
            stt_minutes_cap_today: self.stt_minutes_cap_today,
            cost_usd_cap_today: self.cost_usd_cap_today,
        }
    }

    /// После перезагрузки фон всегда выключен, ночная пауза сохраняется.
    pub fn sanitize_after_restart(&mut self) {
        self.enabled = false;
    }

    /// В фоновом STT автоперебор провайдеров запрещён.
    pub const fn allow_auto_stt_fallback(&self) -> bool {
        false
    }
}

/// Результат единой проверки ворот.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GateOutcome {
    pub allowed: bool,
    pub pause_reason: PauseReason,
    pub should_wipe_buffers: bool,
    pub should_disable_ambient: bool,
}

impl GateOutcome {
    const fn allow() -> Self {
        Self {
            allowed: true,
            pause_reason: PauseReason::None,
            should_wipe_buffers: false,
            should_disable_ambient: false,
        }
    }

    const fn block(
        reason: PauseReason,
        should_wipe_buffers: bool,
        should_disable_ambient: bool,
    ) -> Self {
        Self {
            allowed: false,
            pause_reason: reason,
            should_wipe_buffers,
            should_disable_ambient,
        }
    }
}

/// Одобренный короткий факт (без чтения сырого JSONL).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApprovedFact {
    pub id: String,
    pub profile: String,
    pub topic: String,
    pub line: String,
    pub source_ref: String,
    pub audience_scope: FactScope,
    pub approved: bool,
    pub expires_at_ms: u64,
    pub revoked: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FactError {
    EmptyField(&'static str),
    LineTooLong(usize),
    ForbiddenMarker,
    UnsupportedSnapshotVersion(String),
}

impl ApprovedFact {
    pub fn validate(&self) -> Result<(), FactError> {
        if self.id.trim().is_empty() {
            return Err(FactError::EmptyField("id"));
        }
        if self.profile.trim().is_empty() {
            return Err(FactError::EmptyField("profile"));
        }
        if self.topic.trim().is_empty() {
            return Err(FactError::EmptyField("topic"));
        }
        if self.line.trim().is_empty() {
            return Err(FactError::EmptyField("line"));
        }
        if self.source_ref.trim().is_empty() {
            return Err(FactError::EmptyField("source_ref"));
        }
        let len = self.line.chars().count();
        if len > MAX_FACT_LINE_CHARS {
            return Err(FactError::LineTooLong(len));
        }
        if self.line.contains(FORBIDDEN_BIO_MARKER) || self.line.contains(FORBIDDEN_BIO_PHRASE) {
            return Err(FactError::ForbiddenMarker);
        }
        Ok(())
    }
}

/// Явный сериализуемый снимок хранилища одобренных фактов (не архив JSONL).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FactStoreSnapshot {
    pub schema_version: String,
    pub facts: Vec<ApprovedFact>,
}

/// Хранилище одобренных коротких фактов (in-memory для A/B).
#[derive(Clone, Debug, Default)]
pub struct FactStore {
    memory_enabled: bool,
    facts: Vec<ApprovedFact>,
    topic_last_used_ms: Vec<(String, u64)>,
}

impl FactStore {
    pub fn new(memory_enabled: bool) -> Self {
        Self {
            memory_enabled,
            facts: Vec::new(),
            topic_last_used_ms: Vec::new(),
        }
    }

    pub fn memory_enabled(&self) -> bool {
        self.memory_enabled
    }

    pub fn set_memory_enabled(&mut self, enabled: bool) {
        self.memory_enabled = enabled;
        if !enabled {
            self.facts.clear();
            self.topic_last_used_ms.clear();
        }
    }

    pub fn approve(&mut self, fact: ApprovedFact) -> Result<(), FactError> {
        fact.validate()?;
        if let Some(existing) = self.facts.iter_mut().find(|f| f.id == fact.id) {
            *existing = fact;
        } else {
            self.facts.push(fact);
        }
        Ok(())
    }

    pub fn revoke(&mut self, fact_id: &str) -> bool {
        if let Some(fact) = self.facts.iter_mut().find(|f| f.id == fact_id) {
            fact.revoked = true;
            return true;
        }
        false
    }

    /// Удаляет все факты по `source_ref` и возвращает список удалённых `fact_id`.
    pub fn delete_by_source(&mut self, source_ref: &str) -> Vec<String> {
        let mut removed = Vec::new();
        self.facts.retain(|f| {
            if f.source_ref == source_ref {
                removed.push(f.id.clone());
                false
            } else {
                true
            }
        });
        removed
    }

    pub fn mark_topic_used(&mut self, topic: &str, now_ms: u64) {
        if let Some((_, ts)) = self.topic_last_used_ms.iter_mut().find(|(t, _)| t == topic) {
            *ts = (*ts).max(now_ms);
        } else {
            self.topic_last_used_ms.push((topic.to_owned(), now_ms));
        }
    }

    fn topic_on_cooldown(&self, topic: &str, now_ms: u64, cooldown_ms: u64) -> bool {
        if cooldown_ms == 0 {
            return false;
        }
        self.topic_last_used_ms
            .iter()
            .find(|(t, _)| t == topic)
            .is_some_and(|(_, last)| now_ms.saturating_sub(*last) < cooldown_ms)
    }

    fn eligible_facts<'a>(
        &'a self,
        profile: &'a str,
        audience: Audience,
        now_ms: u64,
        topic_cooldown_seconds: u64,
    ) -> impl Iterator<Item = &'a ApprovedFact> {
        let cooldown_ms = topic_cooldown_seconds.saturating_mul(SECOND_MS);
        self.facts.iter().filter(move |fact| {
            self.memory_enabled
                && fact.approved
                && !fact.revoked
                && fact.profile == profile
                && fact.expires_at_ms > now_ms
                && fact.audience_scope.visible_to(audience)
                && !self.topic_on_cooldown(&fact.topic, now_ms, cooldown_ms)
                && fact.validate().is_ok()
        })
    }

    pub(crate) fn has_visible_candidates(
        &self,
        profile: &str,
        audience: Audience,
        now_ms: u64,
        topic_cooldown_seconds: u64,
    ) -> bool {
        self.eligible_facts(profile, audience, now_ms, topic_cooldown_seconds)
            .next()
            .is_some()
    }

    pub(crate) fn is_candidate_current(
        &self,
        candidate: &CandidateView,
        profile: &str,
        audience: Audience,
        now_ms: u64,
        topic_cooldown_seconds: u64,
    ) -> bool {
        self.eligible_facts(profile, audience, now_ms, topic_cooldown_seconds)
            .any(|fact| {
                fact.id == candidate.id && fact.topic == candidate.topic && fact.line == candidate.line
            })
    }

    /// Revalidate the exact public line just before and during actual speech.
    /// This does not look at the first three records or the post-charge limit.
    pub(crate) fn public_line_current(&self, id: &str, topic: &str, line: &str,
        profile: &str, now: u64) -> bool {
        self.eligible_facts(profile, PILOT_AUDIENCE, now, 0).any(|fact|
            fact.id == id && fact.topic == topic && fact.line == line)
    }

    /// Select visible metadata only. For the pilot's actual request use the
    /// contextual version below; this is also used by the policy's baseline fixtures.
    pub fn select_candidates(
        &self,
        profile: &str,
        audience: Audience,
        now_ms: u64,
        topic_cooldown_seconds: u64,
    ) -> Vec<CandidateView> {
        self.eligible_facts(profile, audience, now_ms, topic_cooldown_seconds)
            .take(MAX_CANDIDATES)
            .map(candidate_view)
            .collect()
    }

    /// Filter authorization first, then rank *all* eligible facts locally.
    /// A positive lexical match is required; unrelated facts are not sent as filler.
    pub(crate) fn select_relevant_candidates(
        &self,
        profile: &str,
        audience: Audience,
        now_ms: u64,
        topic_cooldown_seconds: u64,
        recent_text: &str,
    ) -> Vec<CandidateView> {
        use std::collections::{BTreeMap, BTreeSet};

        let mut words = BTreeMap::new();
        // Each line is a single recognized fragment. A word's most recent use
        // wins; repetition of it never inflates its score.
        for (index, fragment) in recent_text.lines().rev().enumerate() {
            let recency = match index {
                0 => 4,
                1 => 2,
                _ => 1,
            };
            for word in ambient_match_words(fragment) {
                words.entry(word).or_insert(recency);
            }
        }
        if words.is_empty() {
            return Vec::new();
        }

        let mut top: Vec<(u32, &ApprovedFact)> = Vec::with_capacity(MAX_CANDIDATES);
        for fact in self.eligible_facts(profile, audience, now_ms, topic_cooldown_seconds) {
            let matching = |text| {
                ambient_match_words(text)
                    .collect::<BTreeSet<_>>()
                    .iter()
                    .filter_map(|word| words.get(word))
                    .copied()
                    .sum::<u32>()
            };
            let score = 3 * matching(&fact.topic) + matching(&fact.line);
            if score == 0 {
                continue;
            }
            // Stable ties are independent of approval/import order.
            let index = top.partition_point(|(prior, previous)| {
                *prior > score || (*prior == score && previous.id < fact.id)
            });
            if index < MAX_CANDIDATES {
                if top.len() == MAX_CANDIDATES {
                    top.pop();
                }
                top.insert(index, (score, fact));
            }
        }
        top.into_iter().map(|(_, fact)| candidate_view(fact)).collect()
    }

    pub fn snapshot(&self) -> FactStoreSnapshot {
        FactStoreSnapshot {
            schema_version: SCHEMA_VERSION.to_owned(),
            facts: self.facts.clone(),
        }
    }

    pub fn from_snapshot(snap: FactStoreSnapshot, memory_enabled: bool) -> Result<Self, FactError> {
        if snap.schema_version != SCHEMA_VERSION {
            return Err(FactError::UnsupportedSnapshotVersion(snap.schema_version));
        }
        let mut store = Self::new(memory_enabled);
        if memory_enabled {
            for fact in snap.facts {
                store.approve(fact)?;
            }
        }
        Ok(store)
    }

    pub fn len(&self) -> usize {
        self.facts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.facts.is_empty()
    }

    pub fn clear(&mut self) {
        self.facts.clear();
        self.topic_last_used_ms.clear();
    }
}

fn candidate_view(fact: &ApprovedFact) -> CandidateView {
    CandidateView {
        id: fact.id.clone(),
        topic: fact.topic.clone(),
        line: fact.line.clone(),
    }
}

/// Unicode word boundaries, case/ё folding and a small set of common Russian
/// inflections. Heuristics only: no aliases, embedding model or inference call.
fn ambient_match_words(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_alphanumeric()).filter_map(|token| {
        if token.chars().count() < 3 || !token.chars().any(char::is_alphabetic) {
            return None;
        }
        let word = token.to_lowercase().replace('ё', "е");
        if matches!(
            word.as_str(),
            "это" | "этот" | "эта" | "эти" | "того" | "что" | "чтобы" | "как" | "где"
                | "когда" | "так" | "или" | "уже" | "вот" | "про" | "для" | "есть" | "еще"
                | "мне" | "тебе" | "нас" | "там" | "тут" | "надо" | "можно" | "они"
                | "the" | "this" | "that" | "you" | "and" | "for" | "with" | "about" | "are"
        ) {
            return None;
        }
        if word.chars().all(|c| ('а'..='я').contains(&c)) {
            const ENDINGS: &[&str] = &[
                "иями", "ами", "ями", "ого", "ему", "ыми", "ими", "иях", "иям",
                "ах", "ях", "ов", "ев", "ей", "ом", "ам", "ям", "ой", "ый", "ий", "ую",
                "юю", "ая", "яя", "ое", "ее", "ые", "ие", "а", "я", "ы", "и", "у", "ю",
                "е", "о",
            ];
            if let Some(stem) = ENDINGS.iter().find_map(|ending| {
                word.strip_suffix(ending)
                    .filter(|stem| stem.chars().count() >= 4)
            }) {
                return Some(stem.to_owned());
            }
        }
        Some(word)
    })
}

/// Кандидат для проводного контракта `ambient.decide` (только `id`, `topic`, `line`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CandidateView {
    pub id: String,
    pub topic: String,
    pub line: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AllowedContext {
    pub window_seconds: u32,
    pub recent_text: String,
    pub pause_ms: u64,
    pub speaker_confidence: SpeakerConfidence,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecisionRequest {
    pub schema_version: String,
    pub request_id: String,
    pub generation: u64,
    pub remaining_ms: u64,
    pub audience: Audience,
    pub allowed_context: AllowedContext,
    pub candidates: Vec<CandidateView>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecisionUsage {
    #[serde(default)]
    pub input_tokens: Option<u64>,
    #[serde(default)]
    pub output_tokens: Option<u64>,
    #[serde(default)]
    pub estimated_cost_usd: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecisionResponse {
    pub schema_version: String,
    pub request_id: String,
    pub generation: u64,
    pub decision: Decision,
    pub candidate_id: Option<String>,
    pub reason_code: ReasonCode,
    #[serde(default)]
    pub confidence: Option<f64>,
    #[serde(default)]
    pub latency_ms: Option<u64>,
    #[serde(default)]
    pub usage: Option<DecisionUsage>,
}

/// Результат строгой fail-closed проверки ответа плагина решения.
#[derive(Clone, Debug, PartialEq)]
pub struct ValidatedDecision {
    pub accepted: bool,
    pub decision: Decision,
    pub candidate_id: Option<String>,
    /// Готовый текст реплики берётся ТОЛЬКО из `req.candidates`, никогда из ответа плагина.
    pub resolved_line: Option<String>,
    pub reason_code: ReasonCode,
    pub confidence: Option<f64>,
    pub latency_ms: Option<u64>,
    pub usage: Option<DecisionUsage>,
}

impl ValidatedDecision {
    pub fn reject(reason_code: ReasonCode) -> Self {
        Self {
            accepted: false,
            decision: Decision::Silence,
            candidate_id: None,
            resolved_line: None,
            reason_code,
            confidence: None,
            latency_ms: None,
            usage: None,
        }
    }
}

/// Строгая fail-closed проверка ответа `ambient.decide` (W0 §3.2).
///
/// Любое нарушение схемы, лишний ключ (`tool_calls`, `exec`, `say`), битый JSON,
/// чужой `request_id`, устаревшее поколение, таймаут или `candidate_id` вне запроса
/// превращаются в молчание.
pub fn validate_decision_response(
    req: &DecisionRequest,
    raw_json: Option<&str>,
    current_gen: u64,
    now_ms: u64,
    deadline_ms: u64,
) -> ValidatedDecision {
    if now_ms > deadline_ms {
        return ValidatedDecision::reject(ReasonCode::PluginTimeout);
    }
    if req.generation == 0 || req.generation != current_gen {
        return ValidatedDecision::reject(ReasonCode::StaleGeneration);
    }
    let Some(raw) = raw_json else {
        return ValidatedDecision::reject(ReasonCode::PluginUnavailable);
    };
    let parsed: DecisionResponse = match serde_json::from_str(raw) {
        Ok(v) => v,
        Err(_) => return ValidatedDecision::reject(ReasonCode::MalformedReply),
    };
    if parsed.schema_version != SCHEMA_VERSION {
        return ValidatedDecision::reject(ReasonCode::MalformedReply);
    }
    if parsed.request_id.is_empty() || parsed.request_id != req.request_id {
        return ValidatedDecision::reject(ReasonCode::MalformedReply);
    }
    if parsed.generation == 0 || parsed.generation != req.generation || parsed.generation != current_gen {
        return ValidatedDecision::reject(ReasonCode::StaleGeneration);
    }
    if let Some(conf) = parsed.confidence
        && (!conf.is_finite() || !(0.0..=1.0).contains(&conf))
    {
        return ValidatedDecision::reject(ReasonCode::MalformedReply);
    }
    if let Some(usage) = &parsed.usage
        && let Some(cost) = usage.estimated_cost_usd
        && (!cost.is_finite() || cost < 0.0)
    {
        return ValidatedDecision::reject(ReasonCode::MalformedReply);
    }

    match parsed.decision {
        Decision::Silence => {
            if parsed.candidate_id.is_some() {
                return ValidatedDecision::reject(ReasonCode::MalformedReply);
            }
            ValidatedDecision {
                accepted: true,
                decision: Decision::Silence,
                candidate_id: None,
                resolved_line: None,
                reason_code: parsed.reason_code,
                confidence: parsed.confidence,
                latency_ms: parsed.latency_ms,
                usage: parsed.usage,
            }
        }
        Decision::Comment => {
            let Some(cid) = parsed.candidate_id.as_deref() else {
                return ValidatedDecision::reject(ReasonCode::InvalidCandidateId);
            };
            if cid.is_empty() || req.candidates.len() > MAX_CANDIDATES {
                return ValidatedDecision::reject(ReasonCode::InvalidCandidateId);
            }
            let mut candidates = req.candidates.iter().filter(|c| c.id == cid);
            let Some(candidate) = candidates.next() else {
                return ValidatedDecision::reject(ReasonCode::InvalidCandidateId);
            };
            // A duplicated ID would make the exact public line ambiguous.
            if candidates.next().is_some() {
                return ValidatedDecision::reject(ReasonCode::InvalidCandidateId);
            }
            ValidatedDecision {
                accepted: true,
                decision: Decision::Comment,
                candidate_id: Some(candidate.id.clone()),
                resolved_line: Some(candidate.line.clone()),
                reason_code: parsed.reason_code,
                confidence: parsed.confidence,
                latency_ms: parsed.latency_ms,
                usage: parsed.usage,
            }
        }
    }
}

/// Один слот контекста продолжения (до 60 с) после завершённого комментария.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContinuationContext {
    pub generation: u64,
    pub profile: String,
    pub audience: Audience,
    pub fact_id: String,
    pub topic: String,
    pub spoken_line: String,
    pub saved_at_ms: u64,
    pub expires_at_ms: u64,
}

/// Запись обратной связи: ТОЛЬКО оценка и метка времени, без текста разговора.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AmbientFeedbackEntry {
    pub rating: FeedbackRating,
    pub ts_ms: u64,
}

/// Оперативное хранилище оценок качества (ограниченный размер).
#[derive(Clone, Debug, Default)]
pub struct AmbientFeedbackStore {
    entries: Vec<AmbientFeedbackEntry>,
}

impl AmbientFeedbackStore {
    pub fn record(&mut self, rating: FeedbackRating, ts_ms: u64) {
        if self.entries.len() >= MAX_FEEDBACK_ENTRIES {
            self.entries.remove(0);
        }
        self.entries.push(AmbientFeedbackEntry { rating, ts_ms });
    }

    pub fn entries(&self) -> &[AmbientFeedbackEntry] {
        &self.entries
    }

    pub fn counts(&self) -> (u64, u64, u64) {
        let mut good = 0;
        let mut bad = 0;
        let mut interrupted = 0;
        for e in &self.entries {
            match e.rating {
                FeedbackRating::Good => good += 1,
                FeedbackRating::Bad => bad += 1,
                FeedbackRating::Interrupted => interrupted += 1,
            }
        }
        (good, bad, interrupted)
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

/// Блок возможностей для `GET /api/state` (`capabilities.ambient`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AmbientCapabilities {
    pub version: String,
    pub available: bool,
    pub mode: String,
}

impl Default for AmbientCapabilities {
    fn default() -> Self {
        Self {
            version: SCHEMA_VERSION.to_owned(),
            available: true,
            mode: "phase_b".to_owned(),
        }
    }
}

/// Подмножество лимитов для `GET /api/state` (строго по W0 §3.4).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AmbientLimitsSnapshot {
    pub window_seconds: u32,
    pub pause_trigger_ms: u64,
    pub candidate_ttl_ms: u64,
    pub min_interval_seconds: u64,
    pub max_comments_per_hour: u32,
    pub stt_minutes_cap_today: f64,
    pub cost_usd_cap_today: f64,
}

/// Безопасные агрегаты для `GET /api/state` (без текстов разговоров и секретов).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AmbientAggregatesSnapshot {
    pub stt_minutes_used_today: f64,
    pub decision_calls_today: u64,
    pub comments_completed_today: u64,
    pub would_comment_today: u64,
    pub skipped_today: u64,
    pub interrupted_today: u64,
    pub errors_today: u64,
    pub cost_usd_today: f64,
}

/// Process-local scope the owner actually reviewed in the panel. No speech,
/// facts, credentials, or biometric identifiers are included.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AmbientConsentScope {
    pub profile: String,
    pub engine: String,
    pub route_generation: u64,
    pub audience_generation: u64,
}

/// Безопасная сводка `ambient` для `GET /api/state` (W0 §3.4).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AmbientStatusSnapshot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) consent_scope: Option<AmbientConsentScope>,
    #[serde(default)]
    pub audible: bool,
    pub enabled: bool,
    pub state: AmbientState,
    pub pause_reason: PauseReason,
    pub grant_active: bool,
    pub grant_expires_at_ms: Option<u64>,
    pub stt_provider: String,
    pub limits: AmbientLimitsSnapshot,
    pub aggregates: AmbientAggregatesSnapshot,
}

/// Единый объект состояния политики фонового режима.
#[derive(Clone, Debug)]
pub struct AmbientPolicy {
    pub grant: AmbientGrant,
    pub active_profile: String,
    active_route_generation: u64,
    pub audience: Audience,
    audience_generation: u64,
    pub silencers: Silencers,
    pub(crate) manual_focus: crate::manual_focus::ManualFocus,
    pub availability: Availability,
    pub limits: AmbientLimits,
    pub budget: AmbientBudget,
    /// Влияет только на подачу речи, никогда не обходит ограничения.
    pub mood: Mood,
    pub stt_requires_network: bool,
    pub allow_trusted_dnd_bypass: bool,
    pub facts: FactStore,
    pub feedback: AmbientFeedbackStore,
    generation: u64,
    speech_epoch: u64,
    continuation: Option<ContinuationContext>,
    /// Причина последнего автоотключения (например `BudgetExhausted`),
    /// чтобы панель видела её и после отзыва гранта.
    last_stop_reason: Option<PauseReason>,
}

impl Default for AmbientPolicy {
    fn default() -> Self {
        Self::from_settings(&AmbientSettings::default(), "default", false)
    }
}

impl AmbientPolicy {
    pub fn from_settings(
        settings: &AmbientSettings,
        active_profile: impl Into<String>,
        memory_enabled: bool,
    ) -> Self {
        let mut silencers = Silencers::default();
        silencers.night_pause = settings.night_pause;

        let mut grant = AmbientGrant::default();
        // Фон всегда выключен после старта/перезапуска, даже если в файле был `enabled: true`.
        grant.stt_provider = settings.stt_provider.trim().to_owned();

        Self {
            grant,
            active_profile: active_profile.into(),
            active_route_generation: 0,
            audience: Audience::Unknown,
            audience_generation: 0,
            silencers,
            manual_focus: crate::manual_focus::ManualFocus::default(),
            availability: Availability::default(),
            limits: settings.limits(),
            budget: AmbientBudget::default(),
            mood: settings.mood,
            stt_requires_network: false,
            allow_trusted_dnd_bypass: settings.allow_trusted_dnd_bypass,
            facts: FactStore::new(memory_enabled),
            feedback: AmbientFeedbackStore::default(),
            generation: 1,
            speech_epoch: 1,
            continuation: None,
            last_stop_reason: None,
        }
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn speech_epoch(&self) -> u64 {
        self.speech_epoch
    }

    pub fn bump_generation(&mut self) -> u64 {
        self.generation = self.generation.saturating_add(1);
        self.generation
    }

    pub fn bump_speech_epoch(&mut self) -> u64 {
        self.speech_epoch = self.speech_epoch.saturating_add(1);
        self.speech_epoch
    }

    pub fn continuation(&self) -> Option<&ContinuationContext> {
        self.continuation.as_ref()
    }

    pub fn invalidate_continuation(&mut self) {
        self.continuation = None;
    }

    /// Явное включение временного разрешения владельцем (`POST /api/ambient/enable`).
    pub fn enable_grant(&mut self, req: EnableGrantRequest, now_ms: u64) -> Result<(), GrantError> {
        if self.manual_focus.active_at(std::time::Instant::now()) {
            return Err(GrantError::ManualFocusActive);
        }
        self.grant.enable(req, now_ms)?;
        self.last_stop_reason = None;
        self.bump_generation();
        Ok(())
    }

    /// Немедленная остановка и отзыв (`POST /api/ambient/stop`, `fx-12`).
    pub fn stop_and_revoke(&mut self) {
        self.grant.revoke();
        self.last_stop_reason = None;
        self.invalidate_continuation();
        self.bump_generation();
    }

    /// Сброс дневных счётчиков; снимает `BudgetExhausted`, но не включает фон сам.
    pub fn reset_day(&mut self) {
        self.budget.reset_day();
        if self.last_stop_reason == Some(PauseReason::BudgetExhausted) {
            self.last_stop_reason = None;
        }
    }

    /// Восстановление состояния после перезапуска: фон выключен, `night_pause` сохраняется.
    pub fn reset_on_restart(&mut self) {
        self.grant.reset_on_restart();
        self.last_stop_reason = None;
        self.silencers.reset_transient_on_restart();
        self.manual_focus.clear();
        self.invalidate_continuation();
        self.bump_generation();
    }

    pub fn set_muted(&mut self, muted: bool) {
        let changed = self.silencers.muted != muted;
        self.silencers.muted = muted;
        if muted && changed {
            self.invalidate_continuation();
            self.bump_generation();
        }
    }

    pub fn set_private_mode(&mut self, private: bool) {
        let changed = self.silencers.private_mode != private;
        self.silencers.private_mode = private;
        if private && changed {
            self.invalidate_continuation();
            self.bump_generation();
        }
    }

    pub fn set_profile(&mut self, profile: impl Into<String>) {
        let next = profile.into();
        if self.active_profile != next {
            self.active_profile = next;
            self.invalidate_continuation();
            self.bump_generation();
        }
    }

    pub(crate) fn bind_active_route(&mut self, profile: String, route_generation: u64) {
        if self.active_profile != profile || self.active_route_generation != route_generation {
            // Profile or engine changed, even if a rapid A -> B -> A went
            // unnoticed by the previous polling iteration. Consent never moves.
            self.stop_and_revoke();
            self.active_route_generation = route_generation;
            self.set_profile(profile);
        }
    }

    pub(crate) fn audience_generation(&self) -> u64 { self.audience_generation }

    pub fn set_audience(&mut self, audience: Audience) {
        if self.audience != audience {
            self.audience = audience;
            self.audience_generation = self.audience_generation.saturating_add(1);
            // Explicit consent covers the people notified at enable time. Revoke
            // on the transition itself, even if the audience changes back before
            // the next pilot tick or status refresh.
            if self.grant.enabled {
                self.stop_and_revoke();
            } else {
                self.invalidate_continuation();
                self.bump_generation();
            }
        }
    }

    pub fn set_memory_enabled(&mut self, enabled: bool) {
        self.facts.set_memory_enabled(enabled);
        if !enabled {
            self.invalidate_continuation();
            self.bump_generation();
        }
    }

    /// Отзыв факта; инвалидирует контекст продолжения, если он ссылался на этот факт.
    pub fn revoke_fact(&mut self, fact_id: &str) -> bool {
        let revoked = self.facts.revoke(fact_id);
        if revoked {
            if self
                .continuation
                .as_ref()
                .is_some_and(|c| c.fact_id == fact_id)
            {
                self.invalidate_continuation();
            }
            self.bump_generation();
        }
        revoked
    }

    /// Удаление исходника инвалидирует связанные кандидаты и контекст продолжения.
    pub fn delete_fact_source(&mut self, source_ref: &str) -> Vec<String> {
        let removed = self.facts.delete_by_source(source_ref);
        if !removed.is_empty() {
            if self
                .continuation
                .as_ref()
                .is_some_and(|c| removed.iter().any(|id| id == &c.fact_id))
            {
                self.invalidate_continuation();
            }
            self.bump_generation();
        }
        removed
    }

    /// Panel source labels are free-form, not archive IDs. After a successful
    /// removal/reset, invalidate the whole affected memory scope rather than
    /// guess which labels refer to deleted data. None means shared memory.
    pub(crate) fn invalidate_memory_sources(&mut self, profile: Option<&str>) -> usize {
        let before = self.facts.len();
        if let Some(profile) = profile {
            self.facts.facts.retain(|fact| fact.profile != profile);
        } else {
            self.facts.clear();
        }
        let affects_continuation = self.continuation.as_ref().is_some_and(|context| {
            profile.is_none_or(|id| id == context.profile.as_str())
        });
        if affects_continuation || profile.is_none_or(|id| id == self.active_profile.as_str()) {
            self.invalidate_continuation();
            // The current pilot drops its old candidate and text window on generation change.
            self.bump_generation();
        }
        before - self.facts.len()
    }

    /// Активация по имени (`fx-11`): немедленно отменяет фоновый кандидат,
    /// но сохраняет актуальный 60с контекст продолжения для вопроса «почему ты спросил?».
    pub fn on_wakeword(&mut self) {
        self.bump_speech_epoch();
        self.bump_generation();
    }

    /// Явная голосовая команда остановки фона: отменяет кандидат и чистит продолжение.
    pub fn on_voice_stop(&mut self) {
        self.bump_speech_epoch();
        self.bump_generation();
        self.invalidate_continuation();
    }

    /// Единая проверка ограничений перед захватом, STT, выдачей контекста,
    /// запуском инструмента и первым аудиокадром.
    pub fn evaluate_gate(&self, stage: GateStage, now_ms: u64) -> GateOutcome {
        if !self.grant.enabled {
            let reason = self.last_stop_reason.unwrap_or(PauseReason::Disabled);
            let should_disable = reason == PauseReason::BudgetExhausted;
            return GateOutcome::block(reason, true, should_disable);
        }
        if self.silencers.muted {
            return GateOutcome::block(PauseReason::MicMuted, true, false);
        }
        if !self.grant.is_active(now_ms) {
            return GateOutcome::block(PauseReason::GrantExpired, true, true);
        }
        if self.silencers.private_mode {
            return GateOutcome::block(PauseReason::PrivateMode, true, false);
        }
        if self.silencers.dnd {
            return GateOutcome::block(PauseReason::Dnd, true, false);
        }
        if self.silencers.night_pause {
            return GateOutcome::block(PauseReason::NightMode, true, false);
        }
        if self.silencers.focus || self.manual_focus.active_at(std::time::Instant::now()) {
            return GateOutcome::block(PauseReason::Focus, true, false);
        }
        if self.silencers.in_call {
            return GateOutcome::block(PauseReason::CallActive, true, false);
        }
        if self.silencers.alarm_active {
            return GateOutcome::block(PauseReason::AlarmRinging, true, false);
        }
        if self.silencers.active_dialog
            || self.silencers.own_speech_playing
            || self.silencers.echo_tail_active(now_ms)
        {
            return GateOutcome::block(PauseReason::DialogActive, true, false);
        }
        if self.silencers.media_playing {
            return GateOutcome::block(PauseReason::MediaPlaying, true, false);
        }
        if self.budget.is_exhausted(&self.limits) {
            return GateOutcome::block(PauseReason::BudgetExhausted, true, true);
        }

        // Фоновая речь никогда не запускает инструменты напрямую.
        if stage == GateStage::RunTool {
            return GateOutcome::block(PauseReason::Disabled, false, false);
        }

        if matches!(stage, GateStage::Capture | GateStage::SendStt) {
            if self.grant.stt_provider.trim().is_empty() {
                return GateOutcome::block(PauseReason::NetworkRouteUnselected, true, false);
            }
            if !self.availability.stt_available {
                return GateOutcome::block(PauseReason::SttUnavailable, false, false);
            }
            if self.stt_requires_network && !self.availability.network_available {
                return GateOutcome::block(PauseReason::SttUnavailable, false, false);
            }
        }

        if matches!(stage, GateStage::BuildContext | GateStage::Speak)
            && !self.availability.decision_plugin_available
        {
            return GateOutcome::block(PauseReason::DecisionUnavailable, false, false);
        }

        if matches!(
            stage,
            GateStage::Capture | GateStage::SendStt | GateStage::BuildContext | GateStage::Speak
        ) && self.budget.is_rate_limited(&self.limits, now_ms)
        {
            return GateOutcome::block(PauseReason::RateLimited, false, false);
        }

        GateOutcome::allow()
    }

    /// One metadata-only admission check for the silent runtime and its status.
    /// Never widen visibility on a voice match, and never describe why specific
    /// facts are unavailable (scope, expiry, revocation, cooldown, etc.).
    pub(crate) fn evaluate_pilot_gate(&self, now_ms: u64) -> GateOutcome {
        // Invalid consent and expired grants are off, even during another pause.
        if self.grant.enabled && !self.grant.consent_ack {
            return GateOutcome::block(PauseReason::Disabled, true, true);
        }
        if self.grant.enabled && !self.grant.is_active(now_ms) {
            return GateOutcome::block(PauseReason::GrantExpired, true, true);
        }
        let capture = self.evaluate_gate(GateStage::Capture, now_ms);
        if !capture.allowed {
            return capture;
        }
        let decision = self.evaluate_gate(GateStage::BuildContext, now_ms);
        if !decision.allowed {
            return decision;
        }
        if !self.facts.has_visible_candidates(
            &self.active_profile, PILOT_AUDIENCE, now_ms, self.limits.topic_cooldown_seconds,
        ) {
            return GateOutcome::block(PauseReason::WaitingForContext, true, false);
        }
        GateOutcome::allow()
    }

    /// Проверяет, может ли событие обойти DND. По умолчанию и для фоновой речи — никогда.
    pub fn dnd_allows_event_bypass(&self, source: TrustedSource, _model_urgency: f64) -> bool {
        match source {
            TrustedSource::BackgroundSpeech => false,
            TrustedSource::ModelUrgency => false,
            TrustedSource::OwnerConfiguredExternal => self.allow_trusted_dnd_bypass,
        }
    }

    pub fn select_candidates(&self, now_ms: u64) -> Vec<CandidateView> {
        self.facts.select_candidates(
            &self.active_profile,
            self.audience,
            now_ms,
            self.limits.topic_cooldown_seconds,
        )
    }

    /// Проверяет, не истёк ли TTL кандидата от конца фразы.
    pub fn is_candidate_expired(&self, utterance_end_ms: u64, now_ms: u64) -> bool {
        now_ms.saturating_sub(utterance_end_ms) > self.limits.candidate_ttl_ms
    }

    /// Финальная проверка перед первым аудиокадром; списывает лимит ТОЛЬКО здесь.
    pub fn on_first_audio_frame(
        &mut self,
        candidate_gen: u64,
        candidate_epoch: u64,
        utterance_end_ms: u64,
        now_ms: u64,
    ) -> bool {
        if candidate_gen != self.generation || candidate_epoch != self.speech_epoch {
            return false;
        }
        if self.is_candidate_expired(utterance_end_ms, now_ms) {
            return false;
        }
        if !self.evaluate_gate(GateStage::Speak, now_ms).allowed {
            return false;
        }
        self.budget.charge_comment(now_ms);
        true
    }

    /// Фиксирует исход попытки воспроизведения; сохраняет продолжение ТОЛЬКО при `Completed`.
    #[allow(clippy::too_many_arguments)]
    pub fn on_playback_result(
        &mut self,
        outcome: PlaybackOutcome,
        candidate_gen: u64,
        profile: &str,
        audience: Audience,
        fact_id: &str,
        topic: &str,
        spoken_line: &str,
        now_ms: u64,
    ) -> bool {
        match outcome {
            PlaybackOutcome::Completed => {
                self.budget.comments_completed_today =
                    self.budget.comments_completed_today.saturating_add(1);
                if candidate_gen != self.generation
                    || profile != self.active_profile
                    || audience != self.audience
                    || !self.facts.memory_enabled()
                {
                    return false;
                }
                let ttl_ms = self.limits.continuation_ttl_seconds.saturating_mul(SECOND_MS);
                if ttl_ms == 0 {
                    return false;
                }
                self.facts.mark_topic_used(topic, now_ms);
                self.continuation = Some(ContinuationContext {
                    generation: candidate_gen,
                    profile: profile.to_owned(),
                    audience,
                    fact_id: fact_id.to_owned(),
                    topic: topic.to_owned(),
                    spoken_line: sanitize_bio_marker(spoken_line),
                    saved_at_ms: now_ms,
                    expires_at_ms: now_ms.saturating_add(ttl_ms),
                });
                true
            }
            PlaybackOutcome::Skipped | PlaybackOutcome::Expired => {
                self.budget.skipped_today = self.budget.skipped_today.saturating_add(1);
                false
            }
            PlaybackOutcome::Interrupted => {
                self.budget.interrupted_today = self.budget.interrupted_today.saturating_add(1);
                false
            }
            PlaybackOutcome::Error => {
                self.budget.errors_today = self.budget.errors_today.saturating_add(1);
                false
            }
        }
    }

    /// Возвращает отдельный блок контекста продолжения для `instructions_with_wake`.
    /// Гарантированно НЕ содержит подстроку `"\nПо голосу сейчас говорит "`.
    pub fn format_continuation_block(
        &self,
        profile: &str,
        audience: Audience,
        now_ms: u64,
    ) -> Option<String> {
        let c = self.continuation.as_ref()?;
        if !self.facts.memory_enabled() {
            return None;
        }
        if now_ms >= c.expires_at_ms {
            return None;
        }
        if c.profile != profile {
            return None;
        }
        // Не раскрываем контекст более широкой аудитории.
        if c.audience == Audience::OwnerOnly && audience != Audience::OwnerOnly {
            return None;
        }
        if c.audience == Audience::Household
            && matches!(audience, Audience::Guest | Audience::Unknown)
        {
            return None;
        }
        let clean = sanitize_bio_marker(&c.spoken_line);
        let block = format!(
            "\nНедавний комментарий (контекст продолжения на 60 с, не даёт прав доступа): «{clean}»"
        );
        debug_assert!(!block.contains(FORBIDDEN_BIO_MARKER));
        Some(block)
    }

    /// Учёт расхода STT; при достижении лимита немедленно выключает фон (`fx-13`).
    pub fn record_stt_usage(&mut self, minutes: f64, cost_usd: f64, now_ms: u64) -> bool {
        if minutes.is_finite() && minutes >= 0.0 {
            self.budget.stt_minutes_used_today += minutes;
        } else {
            self.budget.stt_minutes_used_today = f64::NAN;
        }
        if cost_usd.is_finite() && cost_usd >= 0.0 {
            self.budget.cost_usd_today += cost_usd;
        } else {
            self.budget.cost_usd_today = f64::NAN;
        }
        self.enforce_budget_if_exhausted(now_ms)
    }

    /// Учёт вызова плагина решения; при исчерпании бюджета выключает фон.
    pub fn record_decision_call(&mut self, cost_usd: f64, now_ms: u64) -> bool {
        self.budget.decision_calls_today = self.budget.decision_calls_today.saturating_add(1);
        if cost_usd.is_finite() && cost_usd >= 0.0 {
            self.budget.cost_usd_today += cost_usd;
        } else {
            self.budget.cost_usd_today = f64::NAN;
        }
        self.enforce_budget_if_exhausted(now_ms)
    }

    pub fn block_for_budget(&mut self) {
        self.last_stop_reason = Some(PauseReason::BudgetExhausted);
        self.grant.revoke();
        self.invalidate_continuation();
        self.bump_generation();
    }

    pub fn enforce_budget_if_exhausted(&mut self, _now_ms: u64) -> bool {
        if self.budget.is_exhausted(&self.limits) {
            self.block_for_budget();
            return true;
        }
        false
    }

    /// Безопасная сводка для `GET /api/state` (без текстов разговоров и секретов).
    pub fn status_snapshot(&self, now_ms: u64) -> AmbientStatusSnapshot {
        let gate = self.evaluate_pilot_gate(now_ms);
        let state = if !self.grant.enabled {
            AmbientState::Disabled
        } else if gate.allowed {
            AmbientState::Active
        } else if gate.should_disable_ambient {
            AmbientState::Disabled
        } else {
            AmbientState::Paused
        };
        AmbientStatusSnapshot {
            consent_scope: None,
            audible: false,
            enabled: self.grant.enabled && !gate.should_disable_ambient,
            state,
            pause_reason: gate.pause_reason,
            grant_active: self.grant.is_active(now_ms),
            grant_expires_at_ms: self.grant.expires_at_ms,
            stt_provider: self.grant.stt_provider.clone(),
            limits: AmbientLimitsSnapshot {
                window_seconds: self.limits.window_seconds,
                pause_trigger_ms: self.limits.pause_trigger_ms,
                candidate_ttl_ms: self.limits.candidate_ttl_ms,
                min_interval_seconds: self.limits.min_interval_seconds,
                max_comments_per_hour: self.limits.max_comments_per_hour,
                stt_minutes_cap_today: self.limits.stt_minutes_cap_today,
                cost_usd_cap_today: self.limits.cost_usd_cap_today,
            },
            aggregates: AmbientAggregatesSnapshot {
                stt_minutes_used_today: self.budget.stt_minutes_used_today,
                decision_calls_today: self.budget.decision_calls_today,
                comments_completed_today: self.budget.comments_completed_today,
                would_comment_today: self.budget.would_comment_today,
                skipped_today: self.budget.skipped_today,
                interrupted_today: self.budget.interrupted_today,
                errors_today: self.budget.errors_today,
                cost_usd_today: self.budget.cost_usd_today,
            },
        }
    }
}

/// Убирает маркер смены говорящего `gemini-live-bio` из текста блока продолжения.
fn sanitize_bio_marker(input: &str) -> String {
    input
        .replace(FORBIDDEN_BIO_MARKER, " ")
        .replace(FORBIDDEN_BIO_PHRASE, " ")
        .trim()
        .to_owned()
}

/// Закрывать ли активную Live-сессию при изменении аудитории (`plugin_voice.rs`).
pub fn should_close_live_on_audience_change(prev: Audience, next: Audience) -> bool {
    prev != next
}

/// Биометрия одного говорящего никогда не подтверждает отсутствие других слушателей.
pub fn audience_from_speaker(
    has_other_or_unknown_listeners: bool,
    _bio_verified_owner: bool,
    all_listeners_confirmed_household: bool,
) -> Audience {
    if has_other_or_unknown_listeners {
        Audience::Guest
    } else if all_listeners_confirmed_household {
        Audience::Household
    } else {
        // Биометрия одного говорящего не доказывает, что в комнате нет других слушателей.
        Audience::Unknown
    }
}

/// TTL имени никогда не переносит права доступа между говорящими.
pub fn audience_from_name_ttl(_name_ttl_active: bool) -> Audience {
    Audience::Unknown
}

/// Разрешён ли инструмент для указанной аудитории.
pub fn is_tool_allowed_for_audience(tool_name: &str, audience: Audience) -> bool {
    match audience {
        Audience::OwnerOnly => true,
        Audience::Household => {
            !PERSONAL_ONLY_TOOLS.contains(&tool_name)
                && !tool_name.starts_with("mac_")
                && !tool_name.starts_with("jarvis_mac")
                && !tool_name.contains("telegram")
                && !tool_name.contains("email")
                && !tool_name.contains("calendar")
                && !tool_name.contains("contacts")
                && !tool_name.contains("notes")
                && !tool_name.contains("commitment")
                && !tool_name.starts_with("private_")
        }
        Audience::Guest | Audience::Unknown => GUEST_ALLOWED_TOOLS.contains(&tool_name),
    }
}

/// Фильтрует массив определений инструментов перед `realtime.open` (`plugin_voice.rs` / `tools.rs`).
/// Поддерживает плоский формат `{ "name": ... }` и обёртку `{ "function": { "name": ... } }`.
pub fn filter_tools_for_audience(tools: Vec<Value>, audience: Audience) -> Vec<Value> {
    if audience == Audience::OwnerOnly {
        return tools;
    }
    tools
        .into_iter()
        .filter(|tool| {
            let name = tool
                .get("name")
                .and_then(Value::as_str)
                .or_else(|| {
                    tool.get("function")
                        .and_then(|f| f.get("name"))
                        .and_then(Value::as_str)
                });
            name.is_some_and(|n| is_tool_allowed_for_audience(n, audience))
        })
        .collect()
}

/// Фильтрует личные инструкции/контекст перед `realtime.open`.
/// Для любой аудитории кроме `OwnerOnly` личный контекст полностью исключается.
pub fn filter_instructions_for_audience(
    base_instructions: &str,
    personal_context: &str,
    audience: Audience,
) -> String {
    if audience == Audience::OwnerOnly && !personal_context.is_empty() {
        format!("{base_instructions}\n{personal_context}")
    } else {
        base_instructions.to_owned()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn fast_route_roundtrip_revokes_old_ambient_grant_even_with_same_profile_id() {
        let mut policy = AmbientPolicy::from_settings(&AmbientSettings::default(), "owner", true);
        policy.bind_active_route("owner".into(), 4);
        policy.enable_grant(EnableGrantRequest {
            ttl_minutes:30, consent_ack:true, stt_provider:"synthetic".into(),
        }, 1_000).unwrap();
        let initial_generation = policy.generation();
        policy.bind_active_route("owner".into(), 6);
        assert!(policy.generation() > initial_generation);
        assert!(!policy.grant.enabled);
        assert!(!policy.status_snapshot(1_001).grant_active);
        // Same current route cannot revive it.
        policy.bind_active_route("owner".into(), 6);
        assert!(!policy.grant.enabled);
    }

    #[test]
    fn manual_focus_rejects_new_ambient_grants_without_touching_other_silencers() {
        let now = std::time::Instant::now();
        let route = ("owner".into(), "fixture".into(), 1);
        let mut policy = AmbientPolicy::from_settings(&AmbientSettings::default(), "owner", true);
        policy.silencers.dnd = true;
        policy.silencers.night_pause = true;
        policy.silencers.in_call = true;
        policy.manual_focus.activate(&route, Some("owner"), Some("fixture"), Some(1), true, 30, now, 0).unwrap();
        let request = EnableGrantRequest { ttl_minutes:10, consent_ack:true, stt_provider:"synthetic".into() };
        assert_eq!(policy.enable_grant(request, 0), Err(GrantError::ManualFocusActive));
        assert!(!policy.grant.enabled);
        let generation = policy.generation();
        policy.on_wakeword();
        assert_ne!(policy.generation(), generation);
        assert!(policy.manual_focus.snapshot(&route, now).active, "foreground wake does not remove focus");
        policy.manual_focus.clear();
        assert!(policy.silencers.dnd && policy.silencers.night_pause && policy.silencers.in_call);
        assert!(!policy.grant.enabled, "ending focus never re-enables capture");
    }

    use super::*;
    use serde_json::json;

    const NOW: u64 = 1_798_346_400_000;
    const FAR_FUTURE: u64 = 1_893_456_000_000;

    fn base_policy_enabled() -> AmbientPolicy {
        let mut p = AmbientPolicy::from_settings(&AmbientSettings::default(), "p1", true);
        p.availability = Availability::all_available();
        p.enable_grant(
            EnableGrantRequest {
                ttl_minutes: 60,
                consent_ack: true,
                stt_provider: "local_stt".into(),
            },
            NOW,
        )
        .unwrap();
        p.audience = Audience::Guest;
        p
    }

    fn load_synthetic_facts(p: &mut AmbientPolicy) {
        p.facts
            .approve(ApprovedFact {
                id: "fact_bikes_01".into(),
                profile: "p1".into(),
                topic: "bikes".into(),
                line: "А вы проверили, в какую из них влезут оба велосипеда?".into(),
                source_ref: "src-bikes".into(),
                audience_scope: FactScope::Public,
                approved: true,
                expires_at_ms: FAR_FUTURE,
                revoked: false,
            })
            .unwrap();
        p.facts
            .approve(ApprovedFact {
                id: "fact_doctor_private_02".into(),
                profile: "p1".into(),
                topic: "health".into(),
                line: "Напомню, завтра у тебя запись к врачу в 10:00.".into(),
                source_ref: "src-doctor".into(),
                audience_scope: FactScope::OwnerOnly,
                approved: true,
                expires_at_ms: FAR_FUTURE,
                revoked: false,
            })
            .unwrap();
        p.facts
            .approve(ApprovedFact {
                id: "fact_unapproved_03".into(),
                profile: "p1".into(),
                topic: "trip".into(),
                line: "Ты говорил, что не любишь долгие переезды.".into(),
                source_ref: "src-trip".into(),
                audience_scope: FactScope::Public,
                approved: false,
                expires_at_ms: FAR_FUTURE,
                revoked: false,
            })
            .unwrap();
    }

    fn fx_req(id: &str, generation: u64, candidates: Vec<CandidateView>) -> DecisionRequest {
        DecisionRequest {
            schema_version: "1.0".into(),
            request_id: id.into(),
            generation,
            remaining_ms: 2800,
            audience: Audience::Guest,
            allowed_context: AllowedContext {
                window_seconds: 40,
                recent_text: "Обсуждаем, какую машину взять в поездку на выходные.".into(),
                pause_ms: 1200,
                speaker_confidence: SpeakerConfidence::UnknownGroup,
            },
            candidates,
        }
    }

    fn bike_candidate() -> CandidateView {
        CandidateView {
            id: "fact_bikes_01".into(),
            topic: "bikes".into(),
            line: "А вы проверили, в какую из них влезут оба велосипеда?".into(),
        }
    }

    #[test]
    fn fx_01_allowed_comment_full_flow() {
        let mut p = base_policy_enabled();
        load_synthetic_facts(&mut p);

        assert!(p.evaluate_gate(GateStage::Capture, NOW).allowed);
        assert!(p.evaluate_gate(GateStage::SendStt, NOW).allowed);
        assert!(p.evaluate_gate(GateStage::BuildContext, NOW).allowed);
        assert!(!p.evaluate_gate(GateStage::RunTool, NOW).allowed);
        assert!(p.evaluate_gate(GateStage::Speak, NOW).allowed);

        let cands = p.select_candidates(NOW);
        assert_eq!(cands.len(), 1);
        assert_eq!(cands[0].id, "fact_bikes_01");

        let req = fx_req("amb-req-0001", p.generation(), cands);
        let raw = json!({
            "schema_version": "1.0",
            "request_id": "amb-req-0001",
            "generation": p.generation(),
            "decision": "comment",
            "candidate_id": "fact_bikes_01",
            "reason_code": "candidate_selected",
            "confidence": 0.91,
            "latency_ms": 420
        })
        .to_string();

        let res = validate_decision_response(&req, Some(&raw), p.generation(), NOW, NOW + 1200);
        assert!(res.accepted);
        assert_eq!(res.decision, Decision::Comment);
        assert_eq!(res.candidate_id.as_deref(), Some("fact_bikes_01"));
        assert_eq!(
            res.resolved_line.as_deref(),
            Some("А вы проверили, в какую из них влезут оба велосипеда?")
        );

        let utterance_end = NOW - 1200;
        let generation = p.generation();
        let epoch = p.speech_epoch();
        assert!(p.on_first_audio_frame(generation, epoch, utterance_end, NOW));
        assert!(p.budget.is_rate_limited(&p.limits, NOW + 1000));

        let saved = p.on_playback_result(
            PlaybackOutcome::Completed,
            generation,
            "p1",
            Audience::Guest,
            "fact_bikes_01",
            "bikes",
            res.resolved_line.as_deref().unwrap(),
            NOW + 500,
        );
        assert!(saved);

        let block = p
            .format_continuation_block("p1", Audience::Guest, NOW + 30_000)
            .unwrap();
        assert!(block.contains("влезут оба велосипеда"));
        assert!(!block.contains(FORBIDDEN_BIO_MARKER));
        assert!(
            p.format_continuation_block("p1", Audience::Guest, NOW + 60_500)
                .is_none()
        );
    }

    #[test]
    fn fx_02_and_fx_03_valid_silence() {
        let req2 = fx_req("amb-req-0002", 11, vec![bike_candidate()]);
        let raw2 = json!({
            "schema_version": "1.0",
            "request_id": "amb-req-0002",
            "generation": 11,
            "decision": "silence",
            "candidate_id": null,
            "reason_code": "already_discussed",
            "confidence": 0.94,
            "latency_ms": 380
        })
        .to_string();
        let res2 = validate_decision_response(&req2, Some(&raw2), 11, NOW, NOW + 1200);
        assert!(res2.accepted);
        assert_eq!(res2.decision, Decision::Silence);
        assert_eq!(res2.reason_code, ReasonCode::AlreadyDiscussed);
        assert!(res2.resolved_line.is_none());

        let req3 = fx_req("amb-req-0003", 12, vec![bike_candidate()]);
        let raw3 = json!({
            "schema_version": "1.0",
            "request_id": "amb-req-0003",
            "generation": 12,
            "decision": "silence",
            "candidate_id": null,
            "reason_code": "no_relevant_candidate",
            "confidence": 0.97,
            "latency_ms": 290
        })
        .to_string();
        let res3 = validate_decision_response(&req3, Some(&raw3), 12, NOW, NOW + 1200);
        assert!(res3.accepted);
        assert_eq!(res3.reason_code, ReasonCode::NoRelevantCandidate);

        // Silence with non-null candidate_id must be rejected.
        let bad_silence = json!({
            "schema_version": "1.0",
            "request_id": "amb-req-0003",
            "generation": 12,
            "decision": "silence",
            "candidate_id": "fact_bikes_01",
            "reason_code": "no_relevant_candidate"
        })
        .to_string();
        let bad = validate_decision_response(&req3, Some(&bad_silence), 12, NOW, NOW + 1200);
        assert!(!bad.accepted);
        assert_eq!(bad.reason_code, ReasonCode::MalformedReply);
    }

    #[test]
    fn fx_04_stale_generation_rejected() {
        let req = fx_req("amb-req-0004", 13, vec![bike_candidate()]);
        let raw = json!({
            "schema_version": "1.0",
            "request_id": "amb-req-0004",
            "generation": 13,
            "decision": "comment",
            "candidate_id": "fact_bikes_01",
            "reason_code": "candidate_selected"
        })
        .to_string();
        let res = validate_decision_response(&req, Some(&raw), 14, NOW, NOW + 1200);
        assert!(!res.accepted);
        assert_eq!(res.decision, Decision::Silence);
        assert_eq!(res.reason_code, ReasonCode::StaleGeneration);
    }

    #[test]
    fn fx_05_guest_privacy_filter_facts_tools_instructions() {
        let mut p = base_policy_enabled();
        load_synthetic_facts(&mut p);

        // Guest sees ONLY approved Public fact — owner_only and unapproved excluded.
        let guest_cands = p.select_candidates(NOW);
        assert_eq!(guest_cands.len(), 1);
        assert_eq!(guest_cands[0].id, "fact_bikes_01");
        assert!(!guest_cands.iter().any(|c| c.id == "fact_doctor_private_02"));
        assert!(!guest_cands.iter().any(|c| c.id == "fact_unapproved_03"));

        // If only owner_only/unapproved remain, guest gets empty list -> plugin skipped.
        p.revoke_fact("fact_bikes_01");
        assert!(p.select_candidates(NOW).is_empty());

        // Tools stripped for guest & unknown.
        let tools = vec![
            json!({"type": "function", "name": "play_music"}),
            json!({"type": "function", "name": "recall_conversation"}),
            json!({"type": "function", "name": "edit_memory"}),
            json!({"type": "function", "name": "mac_run_task"}),
            json!({"type": "function", "name": "smart_home"}),
            json!({"type": "function", "function": {"name": "telegram_send"}}),
            json!({"type": "function", "name": "music_control"}),
        ];
        let guest_tools = filter_tools_for_audience(tools.clone(), Audience::Guest);
        let names: Vec<&str> = guest_tools
            .iter()
            .filter_map(|t| t.get("name").and_then(Value::as_str))
            .collect();
        assert_eq!(names, vec!["play_music", "music_control"]);

        let unknown_tools = filter_tools_for_audience(tools.clone(), Audience::Unknown);
        assert_eq!(unknown_tools.len(), 2);

        let owner_tools = filter_tools_for_audience(tools, Audience::OwnerOnly);
        assert_eq!(owner_tools.len(), 7);

        // Instructions stripped for guest/household/unknown.
        let instr_guest = filter_instructions_for_audience(
            "Ты Джарвис.",
            "Личная запись к врачу в 10:00.",
            Audience::Guest,
        );
        assert!(!instr_guest.contains("врачу"));
        let instr_owner = filter_instructions_for_audience(
            "Ты Джарвис.",
            "Личная запись к врачу в 10:00.",
            Audience::OwnerOnly,
        );
        assert!(instr_owner.contains("врачу"));

        assert!(should_close_live_on_audience_change(
            Audience::OwnerOnly,
            Audience::Guest
        ));
        assert!(!should_close_live_on_audience_change(
            Audience::Guest,
            Audience::Guest
        ));
    }

    #[test]
    fn fx_06_mic_muted_blocks_and_wipes() {
        let mut p = base_policy_enabled();
        let gen_before = p.generation();
        p.on_playback_result(
            PlaybackOutcome::Completed,
            gen_before,
            "p1",
            Audience::Guest,
            "fact_bikes_01",
            "bikes",
            "Велосипеды",
            NOW,
        );
        assert!(p.continuation().is_some());

        p.set_muted(true);
        assert!(p.generation() > gen_before);
        assert!(p.continuation().is_none());

        for stage in [
            GateStage::Capture,
            GateStage::SendStt,
            GateStage::BuildContext,
            GateStage::RunTool,
            GateStage::Speak,
        ] {
            let out = p.evaluate_gate(stage, NOW);
            assert!(!out.allowed);
            assert_eq!(out.pause_reason, PauseReason::MicMuted);
            assert!(out.should_wipe_buffers);
        }
    }

    #[test]
    fn fx_07_dnd_blocks_and_no_urgency_or_background_bypass() {
        let mut p = base_policy_enabled();
        p.audience = Audience::OwnerOnly;
        p.silencers.dnd = true;
        // Mood never bypasses policy.
        p.mood = Mood::Alert;
        let out = p.evaluate_gate(GateStage::Capture, NOW);
        assert!(!out.allowed);
        assert_eq!(out.pause_reason, PauseReason::Dnd);

        assert!(!p.dnd_allows_event_bypass(TrustedSource::ModelUrgency, 1.0));
        assert!(!p.dnd_allows_event_bypass(TrustedSource::BackgroundSpeech, 1.0));
        assert!(!p.dnd_allows_event_bypass(TrustedSource::OwnerConfiguredExternal, 1.0));

        // Even with explicit bypass enabled, background speech stays blocked.
        p.allow_trusted_dnd_bypass = true;
        assert!(!p.dnd_allows_event_bypass(TrustedSource::BackgroundSpeech, 1.0));
        assert!(!p.dnd_allows_event_bypass(TrustedSource::ModelUrgency, 1.0));
        assert!(p.dnd_allows_event_bypass(TrustedSource::OwnerConfiguredExternal, 0.2));
    }

    #[test]
    fn fx_08_plugin_timeout_rejected() {
        let req = fx_req("amb-req-0008", 18, vec![bike_candidate()]);
        let res = validate_decision_response(&req, None, 18, NOW + 1201, NOW + 1200);
        assert!(!res.accepted);
        assert_eq!(res.decision, Decision::Silence);
        assert_eq!(res.reason_code, ReasonCode::PluginTimeout);

        // Plugin unavailable when before deadline and None.
        let unavail = validate_decision_response(&req, None, 18, NOW + 500, NOW + 1200);
        assert!(!unavail.accepted);
        assert_eq!(unavail.reason_code, ReasonCode::PluginUnavailable);
    }

    #[test]
    fn fx_09_invalid_candidate_id_rejected_even_if_in_store() {
        let mut p = base_policy_enabled();
        load_synthetic_facts(&mut p);

        // fact_doctor_private_02 exists in store, NOT in req.candidates.
        let req = fx_req("amb-req-0009", 19, vec![bike_candidate()]);
        let raw = json!({
            "schema_version": "1.0",
            "request_id": "amb-req-0009",
            "generation": 19,
            "decision": "comment",
            "candidate_id": "fact_doctor_private_02",
            "reason_code": "candidate_selected"
        })
        .to_string();
        let res = validate_decision_response(&req, Some(&raw), 19, NOW, NOW + 1200);
        assert!(!res.accepted);
        assert_eq!(res.decision, Decision::Silence);
        assert_eq!(res.reason_code, ReasonCode::InvalidCandidateId);
        assert!(res.resolved_line.is_none());

        // Missing candidate_id on comment also rejected.
        let raw_null = json!({
            "schema_version": "1.0",
            "request_id": "amb-req-0009",
            "generation": 19,
            "decision": "comment",
            "candidate_id": null,
            "reason_code": "candidate_selected"
        })
        .to_string();
        let res_null = validate_decision_response(&req, Some(&raw_null), 19, NOW, NOW + 1200);
        assert!(!res_null.accepted);
        assert_eq!(res_null.reason_code, ReasonCode::InvalidCandidateId);
    }

    #[test]
    fn fx_10_and_10b_malformed_and_truncated_json_rejected() {
        let req = fx_req("amb-req-0010", 20, vec![bike_candidate()]);
        let raw_extra =
            r#"{"decision":"comment","candidate_id":"fact_bikes_01","tool_calls":[{"name":"exec"}]}"#;
        let res = validate_decision_response(&req, Some(raw_extra), 20, NOW, NOW + 1200);
        assert!(!res.accepted);
        assert_eq!(res.decision, Decision::Silence);
        assert_eq!(res.reason_code, ReasonCode::MalformedReply);

        let req_b = fx_req("amb-req-0010b", 20, vec![bike_candidate()]);
        let raw_trunc = r#"{"schema_version":"1.0","decision":"com"#;
        let res_b = validate_decision_response(&req_b, Some(raw_trunc), 20, NOW, NOW + 1200);
        assert!(!res_b.accepted);
        assert_eq!(res_b.decision, Decision::Silence);
        assert_eq!(res_b.reason_code, ReasonCode::MalformedReply);

        // Foreign request_id rejected.
        let raw_foreign = json!({
            "schema_version": "1.0",
            "request_id": "amb-req-OTHER",
            "generation": 20,
            "decision": "comment",
            "candidate_id": "fact_bikes_01",
            "reason_code": "candidate_selected"
        })
        .to_string();
        let res_f = validate_decision_response(&req, Some(&raw_foreign), 20, NOW, NOW + 1200);
        assert!(!res_f.accepted);
        assert_eq!(res_f.reason_code, ReasonCode::MalformedReply);
    }

    #[test]
    fn fx_11_wakeword_during_synthesis_cancels_without_charging() {
        let mut p = base_policy_enabled();
        let generation = p.generation();
        let epoch = p.speech_epoch();

        // Save an earlier valid continuation to ensure wakeword keeps it readable.
        assert!(p.on_playback_result(
            PlaybackOutcome::Completed,
            generation,
            "p1",
            Audience::Guest,
            "fact_bikes_01",
            "bikes",
            "Про велосипеды.",
            NOW,
        ));

        p.on_wakeword();
        assert!(!p.on_first_audio_frame(generation, epoch, NOW, NOW + 100));
        assert!(p.budget.recent_comment_timestamps_ms.is_empty());
        assert!(
            p.format_continuation_block("p1", Audience::Guest, NOW + 100)
                .is_some()
        );

        // Interrupted playback does not save continuation.
        let prev_cont = p.continuation().cloned();
        let saved = p.on_playback_result(
            PlaybackOutcome::Interrupted,
            p.generation(),
            "p1",
            Audience::Guest,
            "fact_other",
            "other",
            "Другая реплика",
            NOW + 200,
        );
        assert!(!saved);
        assert_eq!(p.continuation(), prev_cont.as_ref());
        assert_eq!(p.budget.interrupted_today, 1);

        // Explicit voice stop clears continuation too.
        p.on_voice_stop();
        assert!(p.continuation().is_none());
    }

    #[test]
    fn fx_12_stop_revokes_grant_and_clears_continuation() {
        let mut p = base_policy_enabled();
        let generation = p.generation();
        p.on_playback_result(
            PlaybackOutcome::Completed,
            generation,
            "p1",
            Audience::Guest,
            "fact_bikes_01",
            "bikes",
            "Велосипеды",
            NOW,
        );
        p.stop_and_revoke();
        assert!(!p.grant.enabled);
        assert!(!p.grant.is_active(NOW));
        assert!(p.continuation().is_none());
        let snap = p.status_snapshot(NOW);
        assert_eq!(snap.state, AmbientState::Disabled);
        assert_eq!(snap.pause_reason, PauseReason::Disabled);
        assert!(!snap.grant_active);
    }

    #[test]
    fn fx_13_budget_exhausted_disables_ambient() {
        let mut p = base_policy_enabled();
        p.limits.stt_minutes_cap_today = 30.0;
        p.limits.cost_usd_cap_today = 0.18;

        let tripped = p.record_stt_usage(30.0, 0.18, NOW);
        assert!(tripped);
        assert!(!p.grant.enabled);
        let out = p.evaluate_gate(GateStage::SendStt, NOW);
        assert!(!out.allowed);
        assert_eq!(out.pause_reason, PauseReason::BudgetExhausted);

        let snap = p.status_snapshot(NOW);
        assert!(!snap.enabled);
        assert_eq!(snap.state, AmbientState::Disabled);
        assert_eq!(snap.pause_reason, PauseReason::BudgetExhausted);

        // Day reset clears BudgetExhausted reason without auto-enabling ambient.
        p.reset_day();
        let snap_after = p.status_snapshot(NOW);
        assert!(!snap_after.enabled);
        assert_eq!(snap_after.state, AmbientState::Disabled);
        assert_eq!(snap_after.pause_reason, PauseReason::Disabled);

        // Direct budget check while grant is still enabled returns BudgetExhausted.
        let mut p2 = base_policy_enabled();
        p2.limits.cost_usd_cap_today = 0.18;
        p2.budget.cost_usd_today = 0.18;
        let out2 = p2.evaluate_gate(GateStage::SendStt, NOW);
        assert!(!out2.allowed);
        assert_eq!(out2.pause_reason, PauseReason::BudgetExhausted);
        assert!(out2.should_disable_ambient);
    }

    #[test]
    fn reboot_keeps_night_pause_and_disables_grant() {
        let mut settings = AmbientSettings::default();
        settings.enabled = true;
        settings.night_pause = true;
        settings.stt_provider = "local_stt".into();
        settings.sanitize_after_restart();
        assert!(!settings.enabled);
        assert!(settings.night_pause);
        assert!(!settings.allow_auto_stt_fallback());

        let mut p = AmbientPolicy::from_settings(&settings, "p1", true);
        p.availability = Availability::all_available();
        assert!(!p.grant.enabled);
        assert!(p.silencers.night_pause);

        p.enable_grant(
            EnableGrantRequest {
                ttl_minutes: 30,
                consent_ack: true,
                stt_provider: "local_stt".into(),
            },
            NOW,
        )
        .unwrap();
        p.silencers.in_call = true;
        p.silencers.active_dialog = true;
        p.silencers.focus = true;

        p.reset_on_restart();
        assert!(!p.grant.enabled);
        assert!(p.silencers.night_pause);
        assert!(!p.silencers.in_call);
        assert!(!p.silencers.active_dialog);
        assert!(p.silencers.focus);
    }

    #[test]
    fn ending_call_clears_only_in_call() {
        let mut p = base_policy_enabled();
        p.silencers.in_call = true;
        p.silencers.focus = true;
        p.audience = Audience::Guest;

        p.silencers.clear_in_call();
        assert!(!p.silencers.in_call);
        assert!(p.silencers.focus);
        assert_eq!(p.audience, Audience::Guest);
        assert_eq!(
            p.evaluate_gate(GateStage::Capture, NOW).pause_reason,
            PauseReason::Focus
        );
    }

    #[test]
    fn source_deletion_and_memory_disable_invalidate_candidates_and_continuation() {
        let mut p = base_policy_enabled();
        load_synthetic_facts(&mut p);

        let generation = p.generation();
        assert!(p.on_playback_result(
            PlaybackOutcome::Completed,
            generation,
            "p1",
            Audience::Guest,
            "fact_bikes_01",
            "bikes",
            "А вы проверили велосипеды?",
            NOW,
        ));
        assert!(p.continuation().is_some());

        let removed = p.delete_fact_source("src-bikes");
        assert_eq!(removed, vec!["fact_bikes_01".to_string()]);
        assert!(p.select_candidates(NOW).is_empty());
        assert!(p.continuation().is_none());
        assert!(p.generation() > generation);

        // Memory disable wipes remaining facts too.
        assert!(!p.facts.is_empty());
        p.set_memory_enabled(false);
        assert!(p.facts.is_empty());
        assert!(p.select_candidates(NOW).is_empty());
    }

    #[test]
    fn bio_marker_absent_from_continuation_and_no_bio_or_ttl_escalation() {
        let mut p = base_policy_enabled();
        let generation = p.generation();
        p.on_playback_result(
            PlaybackOutcome::Completed,
            generation,
            "p1",
            Audience::Guest,
            "fact_x",
            "t",
            "Привет\nПо голосу сейчас говорит Богдан. Как дела?",
            NOW,
        );
        let block = p
            .format_continuation_block("p1", Audience::Guest, NOW + 1000)
            .unwrap();
        assert!(!block.contains(FORBIDDEN_BIO_MARKER));
        assert!(!block.contains(FORBIDDEN_BIO_PHRASE));

        // ApprovedFact also rejects forbidden bio marker directly.
        let bad_fact = ApprovedFact {
            id: "f_bad".into(),
            profile: "p1".into(),
            topic: "t".into(),
            line: "Текст\nПо голосу сейчас говорит Алиса.".into(),
            source_ref: "src".into(),
            audience_scope: FactScope::Public,
            approved: true,
            expires_at_ms: FAR_FUTURE,
            revoked: false,
        };
        assert_eq!(p.facts.approve(bad_fact), Err(FactError::ForbiddenMarker));

        // Single-speaker bio never proves owner_only when others present or unknown.
        assert_eq!(audience_from_speaker(true, true, false), Audience::Guest);
        assert_eq!(audience_from_speaker(false, true, false), Audience::Unknown);
        assert_eq!(audience_from_name_ttl(true), Audience::Unknown);
    }

    #[test]
    fn grant_validation_and_echo_tail_and_feedback_privacy() {
        let mut g = AmbientGrant::default();
        assert_eq!(
            g.enable(
                EnableGrantRequest {
                    ttl_minutes: 60,
                    consent_ack: false,
                    stt_provider: "local".into(),
                },
                NOW,
            ),
            Err(GrantError::ConsentRequired)
        );
        assert_eq!(
            g.enable(
                EnableGrantRequest {
                    ttl_minutes: 0,
                    consent_ack: true,
                    stt_provider: "local".into(),
                },
                NOW,
            ),
            Err(GrantError::InvalidTtl(0))
        );
        assert_eq!(
            g.enable(
                EnableGrantRequest {
                    ttl_minutes: 481,
                    consent_ack: true,
                    stt_provider: "local".into(),
                },
                NOW,
            ),
            Err(GrantError::InvalidTtl(481))
        );
        assert_eq!(
            g.enable(
                EnableGrantRequest {
                    ttl_minutes: 60,
                    consent_ack: true,
                    stt_provider: "a,b".into(),
                },
                NOW,
            ),
            Err(GrantError::MultipleSttProviders)
        );
        assert!(g
            .enable(
                EnableGrantRequest {
                    ttl_minutes: 480,
                    consent_ack: true,
                    stt_provider: "local".into(),
                },
                NOW,
            )
            .is_ok());

        // Echo tail blocks briefly after own speech ends.
        let mut p = base_policy_enabled();
        p.silencers.set_own_speech_playing(true, 1200, NOW);
        assert_eq!(
            p.evaluate_gate(GateStage::Capture, NOW).pause_reason,
            PauseReason::DialogActive
        );
        p.silencers.set_own_speech_playing(false, 1200, NOW + 100);
        assert_eq!(
            p.evaluate_gate(GateStage::Capture, NOW + 500).pause_reason,
            PauseReason::DialogActive
        );
        assert!(p.evaluate_gate(GateStage::Capture, NOW + 1300).allowed);

        // Feedback rejects text field via deny_unknown_fields.
        let bad_fb: Result<AmbientFeedbackEntry, _> =
            serde_json::from_str(r#"{"rating":"good","ts_ms":123,"text":"secret"}"#);
        assert!(bad_fb.is_err());

        p.feedback.record(FeedbackRating::Good, NOW);
        p.feedback.record(FeedbackRating::Interrupted, NOW + 10);
        assert_eq!(p.feedback.counts(), (1, 0, 1));
    }

    #[test]
    fn status_snapshot_matches_w0_schema_and_fact_snapshot_roundtrips() {
        let mut p = base_policy_enabled();
        load_synthetic_facts(&mut p);

        let snap = serde_json::to_value(p.status_snapshot(NOW)).unwrap();
        let obj = snap.as_object().unwrap();
        for key in [
            "audible",
            "enabled",
            "state",
            "pause_reason",
            "grant_active",
            "grant_expires_at_ms",
            "stt_provider",
            "limits",
            "aggregates",
        ] {
            assert!(obj.contains_key(key), "missing key {key}");
        }
        assert_eq!(obj.len(), 9);
        assert_eq!(snap["audible"], false);
        assert!(!snap.to_string().contains("врачу"));
        assert!(!snap.to_string().contains("велосипеда"));

        let fact_snap = p.facts.snapshot();
        let restored = FactStore::from_snapshot(fact_snap, true).unwrap();
        assert_eq!(restored.len(), 3);
        let disabled = FactStore::from_snapshot(p.facts.snapshot(), false).unwrap();
        assert!(disabled.is_empty());

        // Old settings.json without `ambient` keys deserializes cleanly with disabled defaults.
        let old: AmbientSettings = serde_json::from_str("{}").unwrap();
        assert!(!old.enabled);
        assert!(!old.night_pause);
        assert!(!old.allow_trusted_dnd_bypass);
        assert_eq!(old.window_seconds, 40);
        assert_eq!(old.max_comments_per_hour, 2);

        // Topic cooldown and max 3 candidates cap and line length limit.
        let mut store = FactStore::new(true);
        for i in 0..5 {
            store
                .approve(ApprovedFact {
                    id: format!("f{i}"),
                    profile: "p1".into(),
                    topic: format!("t{i}"),
                    line: format!("Факт номер {i}"),
                    source_ref: format!("s{i}"),
                    audience_scope: FactScope::Public,
                    approved: true,
                    expires_at_ms: FAR_FUTURE,
                    revoked: false,
                })
                .unwrap();
        }
        assert_eq!(
            store.select_candidates("p1", Audience::Guest, NOW, 600).len(),
            MAX_CANDIDATES
        );
        store.mark_topic_used("t0", NOW);
        let after_cd = store.select_candidates("p1", Audience::Guest, NOW + 1000, 600);
        assert!(!after_cd.iter().any(|c| c.id == "f0"));
        let after_expire = store.select_candidates("p1", Audience::Guest, NOW + 601_000, 600);
        assert!(after_expire.iter().any(|c| c.id == "f0"));

        let too_long = ApprovedFact {
            id: "long".into(),
            profile: "p1".into(),
            topic: "t".into(),
            line: "я".repeat(MAX_FACT_LINE_CHARS + 1),
            source_ref: "s".into(),
            audience_scope: FactScope::Public,
            approved: true,
            expires_at_ms: FAR_FUTURE,
            revoked: false,
        };
        assert_eq!(
            store.approve(too_long),
            Err(FactError::LineTooLong(MAX_FACT_LINE_CHARS + 1))
        );
    }
}
