//! Ambient (proactive) speech slot, playback gate, and single-outcome lifecycle.
//!
//! Designed for YaJarvis Next Wave 2 (W4) per `docs/jarvis-next/W0-INTEGRATION-SPEC.md` §3.3
//! and `docs/jarvis-next/shared-fixtures.json`.
//!
//! # Compatibility with standard `say` RPC
//!
//! Existing `say` paths (`engine.rs::say_aloud_with_profile`, `web/ha_bridge.rs` `/api/ha/announce`)
//! remain **completely untouched**:
//! - Standard `say` returns `Ok(bool)` which only reports completion of the call (or cache hit),
//!   NOT confirmed audible playback.
//! - Standard `say` keeps using `say-cache` and `ha-phrase-cache` when requested.
//! - Ambient speech MUST go through this module on top of `note_busy` (`engine.rs:5537`) and
//!   `play_said_rx` (`engine.rs:5840-5910`) with [`PlaybackPlan::skip_say_cache`],
//!   [`PlaybackPlan::skip_ha_phrase_cache`], and [`PlaybackPlan::skip_journal`] all hardcoded to
//!   `true` so ambient phrases are never persisted to long-term cache or journal.
//!
//! # Integrator hook points (zero circular dependency on `ambient_policy.rs`)
//!
//! 1. **Pre-synthesis:** call [`AmbientSpeechController::install_candidate`] then
//!    [`AmbientSpeechController::begin_synthesis`] with a [`PlaybackGateInput`] snapshot built
//!    from `ambient_policy` + engine state. Do not call `open_say_session` unless it returns `Ok`.
//! 2. **Synthesis complete:** call [`AmbientSpeechController::mark_synthesis_complete`] (optional
//!    but distinguishes mid-synthesis vs post-synthesis/pre-first-frame cancellation).
//! 3. **Pre-first-frame atomic gate:** right before `self.start_voice(sess)?` (`engine.rs:5892`),
//!    call [`AmbientSpeechController::check_before_first_frame`]. If `Err(result)`, emit NO audio.
//!    After `self.start_voice(sess)?` and the first `self.player.write(&pcm)?` succeed, call
//!    [`AmbientSpeechController::on_first_audio_frame`] to record the single rate-limit charge.
//!    (Callers driving an atomic sink can use [`AmbientSpeechController::try_emit_first_frame`].)
//! 4. **Cancellation:** call [`AmbientSpeechController::cancel`] (or
//!    [`AmbientSpeechController::cancel_attempt`]) on wakeword, new speech, `stop`/`stop_voice`
//!    (`engine.rs:5937`), UI `/api/ambient/stop`, `set_mic_muted(true)` (`engine.rs:6243`),
//!    profile switch, audience change, fact revocation/deletion, or grant expiry.
//! 5. **Completion / error:** call [`AmbientSpeechController::complete`] or
//!    [`AmbientSpeechController::fail`]. Every attempt produces **strictly one**
//!    [`PlaybackResult`]; racing/duplicate terminal calls return `None`.
//! 6. **Continuation:** store the 60-second continuation context in `ambient_policy` **only**
//!    when `result.stores_continuation` is `true` (which happens strictly when
//!    `result.outcome == PlaybackOutcome::Completed`).
//!
//! # Clock & concurrency
//!
//! All time checks take explicit `now_ms: u64` (no `Instant::now`, `SystemTime::now`, or sleeps),
//! making every race 100% deterministic under test. The controller itself is single-owner and
//! meant to be guarded by a `Mutex` (or owned by the playback coordinator) in `Engine`.

use serde::{Deserialize, Serialize};

/// Default TTL of an ambient candidate counted from `utterance_end_ms` (W0 §3.3).
pub const DEFAULT_CANDIDATE_TTL_MS: u64 = 4_000;

/// Default TTL of the follow-up continuation context after completed playback (W0 §3.3).
pub const DEFAULT_CONTINUATION_TTL_SECONDS: u64 = 60;

/// Maximum allowed length of a core-owned candidate line in characters (W0 §3.1).
pub const MAX_CANDIDATE_LINE_CHARS: usize = 240;

/// Wire event name emitted strictly once when the first audio frame is written.
pub const EVENT_FIRST_AUDIO_FRAME: &str = "first_audio_frame";

/// Wire event name emitted strictly once when a playback attempt reaches a terminal outcome.
pub const EVENT_PLAYBACK_RESULT: &str = "playback_result";

/// Audience scope matching `docs/jarvis-next/shared-fixtures.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Audience {
    OwnerOnly,
    Household,
    Guest,
    Unknown,
}

/// Lifecycle state of the single ambient candidate slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CandidateState {
    Pending,
    Synthesizing,
    Playing,
    Finished,
}

/// Terminal outcome of a playback attempt (W0 §3.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackOutcome {
    Skipped,
    Expired,
    Error,
    Interrupted,
    Completed,
}

/// Explicit cancellation reasons handled by [`AmbientSpeechController::cancel`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CancelReason {
    NewSpeech,
    Wakeword,
    MicMuted,
    VoiceStop,
    UiStop,
    ProfileChanged,
    AudienceChanged,
    FactRevoked,
    GrantExpired,
    AmbientDisabled,
    Replaced,
}

impl CancelReason {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NewSpeech => "new_speech",
            Self::Wakeword => "wakeword",
            Self::MicMuted => "mic_muted",
            Self::VoiceStop => "voice_stop",
            Self::UiStop => "ui_stop",
            Self::ProfileChanged => "profile_changed",
            Self::AudienceChanged => "audience_changed",
            Self::FactRevoked => "fact_revoked",
            Self::GrantExpired => "grant_expired",
            Self::AmbientDisabled => "disabled",
            Self::Replaced => "replaced",
        }
    }
}

/// Reason a new candidate could not be installed into the single slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RejectReason {
    InvalidCandidate,
    SlotBusy,
    GateBlocked,
}

/// Input specification for installing a new ambient speech candidate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewCandidate {
    pub candidate_id: String,
    pub topic: String,
    /// Core-owned text (never plugin-generated in Phase B).
    pub line: String,
    pub generation: u64,
    pub speech_epoch: u64,
    pub profile: String,
    pub audience: Audience,
    pub fact_id: String,
    pub utterance_end_ms: u64,
    /// Optional override; defaults to [`DEFAULT_CANDIDATE_TTL_MS`].
    #[serde(default)]
    pub ttl_ms: Option<u64>,
}

/// Single in-flight candidate stored by [`AmbientSpeechController`] (strictly no queue).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingCandidate {
    pub attempt_id: u64,
    pub candidate_id: String,
    pub topic: String,
    /// Core-owned text (never plugin-generated in Phase B).
    pub line: String,
    pub generation: u64,
    pub speech_epoch: u64,
    pub profile: String,
    pub audience: Audience,
    pub fact_id: String,
    pub utterance_end_ms: u64,
    pub ttl_ms: u64,
    pub state: CandidateState,
    synthesis_complete: bool,
    first_frame_sent: bool,
    rate_limit_charged: bool,
}

impl PendingCandidate {
    /// Returns `true` when the candidate has exceeded `ttl_ms` past `utterance_end_ms`.
    pub fn is_expired(&self, now_ms: u64) -> bool {
        now_ms.saturating_sub(self.utterance_end_ms) > self.ttl_ms
    }

    /// Returns whether synthesis has finished and the candidate is waiting for the first frame.
    pub fn is_synthesis_complete(&self) -> bool {
        self.synthesis_complete
    }

    /// Returns whether the first audio frame has already been emitted for this attempt.
    pub fn first_frame_sent(&self) -> bool {
        self.first_frame_sent
    }

    /// Returns whether the hourly/interval rate limit has been charged for this attempt.
    pub fn rate_limit_charged(&self) -> bool {
        self.rate_limit_charged
    }

    /// Returns the absolute deadline timestamp (`utterance_end_ms + ttl_ms`).
    pub fn deadline_ms(&self) -> u64 {
        self.utterance_end_ms.saturating_add(self.ttl_ms)
    }
}

/// Narrow snapshot evaluated atomically before synthesis and right before the first audio frame.
///
/// Decoupled from `ambient_policy.rs` so the integrator can wire both modules with ~5 lines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaybackGateInput {
    // 1. Ambient enabled & grant status.
    pub ambient_enabled: bool,
    pub grant_active: bool,
    pub grant_expires_at_ms: Option<u64>,
    // 2. Generation & speech epoch freshness.
    pub current_generation: u64,
    pub current_speech_epoch: u64,
    // 3. Context binding.
    pub current_profile: String,
    pub current_audience: Audience,
    /// Must be `true` iff the fact is approved, not revoked, not deleted, not expired, and memory is enabled.
    pub fact_valid: bool,
    // 4. Orthogonal silencers.
    pub mic_muted: bool,
    pub dnd: bool,
    pub night_mode: bool,
    pub focus: bool,
    pub call_active: bool,
    pub private_mode: bool,
    pub dialog_active: bool,
    pub media_playing: bool,
    pub own_speech_playing: bool,
    pub alarm_ringing: bool,
    // 5. Rate limits.
    pub comments_last_hour: u32,
    pub max_comments_per_hour: u32,
    pub seconds_since_last_comment: u64,
    pub min_interval_seconds: u64,
}

/// Plan returned when a candidate passes the pre-synthesis gate.
///
/// Carries explicit persistence-denial flags so ambient speech is never written to long-term
/// caches or the conversation journal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaybackPlan {
    pub attempt_id: u64,
    pub candidate_id: String,
    pub fact_id: String,
    pub topic: String,
    pub line: String,
    pub profile: String,
    pub audience: Audience,
    pub generation: u64,
    pub speech_epoch: u64,
    pub deadline_ms: u64,
    /// Always `true`: never write ambient speech to `say-cache`.
    pub skip_say_cache: bool,
    /// Always `true`: never write ambient speech to `ha-phrase-cache`.
    pub skip_ha_phrase_cache: bool,
    /// Always `true`: never record ambient speech in `journal`.
    pub skip_journal: bool,
}

impl PlaybackPlan {
    fn from_candidate(c: &PendingCandidate) -> Self {
        Self {
            attempt_id: c.attempt_id,
            candidate_id: c.candidate_id.clone(),
            fact_id: c.fact_id.clone(),
            topic: c.topic.clone(),
            line: c.line.clone(),
            profile: c.profile.clone(),
            audience: c.audience,
            generation: c.generation,
            speech_epoch: c.speech_epoch,
            deadline_ms: c.deadline_ms(),
            skip_say_cache: true,
            skip_ha_phrase_cache: true,
            skip_journal: true,
        }
    }
}

/// Event emitted strictly once when the first audio frame is written (W0 §3.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FirstFrameEvent {
    pub event: String,
    pub attempt_id: u64,
    pub generation: u64,
    pub speech_epoch: u64,
    /// Always `true` when this event is emitted.
    pub charges_rate_limit: bool,
}

/// Terminal event emitted strictly once per playback attempt (W0 §3.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaybackResult {
    pub event: String,
    pub attempt_id: u64,
    pub outcome: PlaybackOutcome,
    pub generation: u64,
    pub speech_epoch: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason_code: Option<String>,
    /// `true` strictly when `outcome == PlaybackOutcome::Completed`.
    pub stores_continuation: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub continuation_ttl_seconds: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub continuation_fact_id: Option<String>,
    /// `true` iff [`AmbientSpeechController::on_first_audio_frame`] fired for this attempt.
    pub rate_limit_charged: bool,
    /// Always `false`: ambient phrases must not enter `say-cache`.
    pub writes_say_cache: bool,
    /// Always `false`: ambient phrases must not enter `ha-phrase-cache`.
    pub writes_ha_phrase_cache: bool,
    /// Always `false`: ambient phrases must not enter `journal`.
    pub writes_journal: bool,
}

/// Outcome of calling [`AmbientSpeechController::install_candidate`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallOutcome {
    Installed {
        attempt_id: u64,
        /// Terminal outcome of a prior `Pending` candidate replaced by this one, if any.
        replaced: Option<PlaybackResult>,
    },
    Rejected {
        reason: RejectReason,
        detail: String,
        /// Populated if the new candidate itself failed the gate check.
        gate_reason_code: Option<String>,
    },
}

/// Error returned by [`AmbientSpeechController::on_first_audio_frame`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FirstFrameError {
    /// No active candidate is in the slot (already finished or never installed).
    NoActiveCandidate,
    /// First audio frame was already emitted for this attempt (never double-charges).
    AlreadyCharged,
    /// Candidate is not in `Synthesizing` state (e.g. still `Pending`).
    InvalidState(CandidateState),
}

/// Lightweight local counters verifying single-outcome and single-charge invariants.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AmbientSpeechStats {
    pub attempts_installed: u64,
    pub outcomes_emitted: u64,
    pub first_frames_emitted: u64,
    pub rate_limit_charges: u64,
    pub continuations_authorized: u64,
    pub skipped: u64,
    pub expired: u64,
    pub errors: u64,
    pub interrupted: u64,
    pub completed: u64,
    pub rejected_slot_busy: u64,
    pub rejected_invalid: u64,
    pub rejected_gate: u64,
}

/// Single-slot controller for ambient speech playback with deterministic controlled clock.
#[derive(Debug, Clone, Default)]
pub struct AmbientSpeechController {
    next_attempt_id: u64,
    slot: Option<PendingCandidate>,
    last_outcome: Option<PlaybackResult>,
    stats: AmbientSpeechStats,
}

impl AmbientSpeechController {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the currently active candidate, if any.
    pub fn current(&self) -> Option<&PendingCandidate> {
        self.slot.as_ref()
    }

    /// Returns the most recently emitted terminal [`PlaybackResult`], if any.
    pub fn last_outcome(&self) -> Option<&PlaybackResult> {
        self.last_outcome.as_ref()
    }

    /// Returns monotonic accounting counters.
    pub fn stats(&self) -> AmbientSpeechStats {
        self.stats
    }

    /// Returns `true` when the single slot currently holds a candidate.
    pub fn is_occupied(&self) -> bool {
        self.slot.is_some()
    }

    /// Installs a candidate into the single slot (strictly no queue).
    ///
    /// - Rejects malformed candidates without disturbing an existing active slot.
    /// - Rejects with [`RejectReason::SlotBusy`] if an existing candidate is already
    ///   `Synthesizing` or `Playing`.
    /// - Validates the new candidate against `gate` before replacing any prior `Pending` slot.
    /// - If a prior `Pending` candidate exists and the new one is valid, cancels the prior one
    ///   with [`CancelReason::Replaced`] and returns its single terminal [`PlaybackResult`].
    pub fn install_candidate(
        &mut self,
        spec: NewCandidate,
        gate: &PlaybackGateInput,
        now_ms: u64,
    ) -> InstallOutcome {
        if let Err(detail) = validate_new_candidate(&spec) {
            self.stats.rejected_invalid += 1;
            return InstallOutcome::Rejected {
                reason: RejectReason::InvalidCandidate,
                detail,
                gate_reason_code: None,
            };
        }

        if let Some(existing) = self.slot.as_ref() {
            if matches!(existing.state, CandidateState::Synthesizing | CandidateState::Playing) {
                self.stats.rejected_slot_busy += 1;
                return InstallOutcome::Rejected {
                    reason: RejectReason::SlotBusy,
                    detail: "active ambient candidate is already synthesizing or playing".into(),
                    gate_reason_code: None,
                };
            }
        }

        let attempt_id = self.next_attempt_id.wrapping_add(1).max(1);
        let candidate = PendingCandidate {
            attempt_id,
            candidate_id: spec.candidate_id,
            topic: spec.topic,
            line: spec.line,
            generation: spec.generation,
            speech_epoch: spec.speech_epoch,
            profile: spec.profile,
            audience: spec.audience,
            fact_id: spec.fact_id,
            utterance_end_ms: spec.utterance_end_ms,
            ttl_ms: spec.ttl_ms.unwrap_or(DEFAULT_CANDIDATE_TTL_MS),
            state: CandidateState::Pending,
            synthesis_complete: false,
            first_frame_sent: false,
            rate_limit_charged: false,
        };

        if let Err((_, reason_code)) = evaluate_gate(&candidate, gate, now_ms) {
            self.stats.rejected_gate += 1;
            return InstallOutcome::Rejected {
                reason: RejectReason::GateBlocked,
                detail: format!("candidate blocked by playback gate: {reason_code}"),
                gate_reason_code: Some(reason_code.to_string()),
            };
        }

        let replaced = if self.slot.is_some() {
            self.cancel(CancelReason::Replaced)
        } else {
            None
        };

        self.next_attempt_id = attempt_id;
        self.slot = Some(candidate);
        self.stats.attempts_installed += 1;
        InstallOutcome::Installed {
            attempt_id,
            replaced,
        }
    }

    /// Pre-synthesis gate check. Transitions `Pending -> Synthesizing` and returns a
    /// [`PlaybackPlan`] with all persistence flags disabled, or finalizes the attempt with a
    /// single terminal [`PlaybackResult`] and zero rate-limit charge.
    pub fn begin_synthesis(
        &mut self,
        gate: &PlaybackGateInput,
        now_ms: u64,
    ) -> Result<PlaybackPlan, Option<PlaybackResult>> {
        let state = match self.slot.as_ref() {
            Some(c) => c.state,
            None => return Err(None),
        };
        if state != CandidateState::Pending {
            return Err(None);
        }

        let check = {
            let c = self.slot.as_ref().expect("slot checked above");
            evaluate_gate(c, gate, now_ms)
        };
        if let Err((outcome, reason_code)) = check {
            return Err(self.finalize(outcome, Some(reason_code)));
        }

        let c = self.slot.as_mut().expect("slot checked above");
        c.state = CandidateState::Synthesizing;
        Ok(PlaybackPlan::from_candidate(c))
    }

    /// Marks synthesis output as ready while still awaiting the first audio frame.
    /// Returns `true` if the candidate transitioned to post-synthesis / pre-first-frame wait.
    pub fn mark_synthesis_complete(&mut self) -> bool {
        let Some(c) = self.slot.as_mut() else {
            return false;
        };
        if c.state != CandidateState::Synthesizing {
            return false;
        }
        c.synthesis_complete = true;
        true
    }

    /// Atomic pre-first-frame gate check (call right before `self.start_voice(sess)?` at
    /// `engine.rs:5892`). Does NOT charge the rate limit yet.
    ///
    /// If the gate fails, finalizes the candidate immediately with zero charge and returns
    /// `Err(Some(result))`. If there is no active candidate (e.g. already cancelled), returns
    /// `Err(None)`.
    pub fn check_before_first_frame(
        &mut self,
        gate: &PlaybackGateInput,
        now_ms: u64,
    ) -> Result<(), Option<PlaybackResult>> {
        let check = match self.slot.as_ref() {
            Some(c) if c.state == CandidateState::Synthesizing && !c.first_frame_sent => {
                evaluate_gate(c, gate, now_ms)
            }
            _ => return Err(None),
        };

        if let Err((outcome, reason_code)) = check {
            return Err(self.finalize(outcome, Some(reason_code)));
        }
        Ok(())
    }

    /// Records emission of the first audible frame and charges the rate limit strictly once.
    ///
    /// Idempotent against duplicate calls: a second invocation returns
    /// `Err(FirstFrameError::AlreadyCharged)` and never double-charges.
    pub fn on_first_audio_frame(&mut self) -> Result<FirstFrameEvent, FirstFrameError> {
        let Some(c) = self.slot.as_mut() else {
            return Err(FirstFrameError::NoActiveCandidate);
        };
        if c.first_frame_sent || c.rate_limit_charged {
            return Err(FirstFrameError::AlreadyCharged);
        }
        if c.state != CandidateState::Synthesizing {
            return Err(FirstFrameError::InvalidState(c.state));
        }

        c.first_frame_sent = true;
        c.rate_limit_charged = true;
        c.state = CandidateState::Playing;
        self.stats.first_frames_emitted += 1;
        self.stats.rate_limit_charges += 1;

        Ok(FirstFrameEvent {
            event: EVENT_FIRST_AUDIO_FRAME.to_string(),
            attempt_id: c.attempt_id,
            generation: c.generation,
            speech_epoch: c.speech_epoch,
            charges_rate_limit: true,
        })
    }

    /// Convenience helper combining [`Self::check_before_first_frame`] and
    /// [`Self::on_first_audio_frame`] in a single atomic step.
    pub fn try_emit_first_frame(
        &mut self,
        gate: &PlaybackGateInput,
        now_ms: u64,
    ) -> Result<FirstFrameEvent, Option<PlaybackResult>> {
        self.check_before_first_frame(gate, now_ms)?;
        self.on_first_audio_frame().map_err(|_| None)
    }

    /// Cancels the active candidate (even mid-synthesis or mid-playback).
    ///
    /// Guarantees strictly one terminal outcome per attempt; returns `None` if already finalized.
    pub fn cancel(&mut self, reason: CancelReason) -> Option<PlaybackResult> {
        let outcome = {
            let c = self.slot.as_ref()?;
            cancel_outcome_for(c.state, c.synthesis_complete, reason)
        };
        self.finalize(outcome, Some(reason.as_str()))
    }

    /// Cancels only if `attempt_id` matches the currently active candidate.
    /// Prevents a late cancel for an older attempt from terminating a newer attempt.
    pub fn cancel_attempt(&mut self, attempt_id: u64, reason: CancelReason) -> Option<PlaybackResult> {
        if self.slot.as_ref()?.attempt_id != attempt_id {
            return None;
        }
        self.cancel(reason)
    }

    /// Marks playback as failed with `reason_code`. Keeps any charge already taken on first frame,
    /// never charges if called before first frame, and never saves continuation context.
    pub fn fail(&mut self, reason_code: impl Into<String>) -> Option<PlaybackResult> {
        self.slot.as_ref()?;
        let reason = reason_code.into();
        let reason = if reason.trim().is_empty() {
            "playback_error".to_string()
        } else {
            reason
        };
        self.finalize(PlaybackOutcome::Error, Some(&reason))
    }

    /// Fails only if `attempt_id` matches the currently active candidate.
    pub fn fail_attempt(&mut self, attempt_id: u64, reason_code: impl Into<String>) -> Option<PlaybackResult> {
        if self.slot.as_ref()?.attempt_id != attempt_id {
            return None;
        }
        self.fail(reason_code)
    }

    /// Marks playback as successfully completed.
    ///
    /// Returns `Some(result)` with `stores_continuation: true` **only** if the candidate reached
    /// `Playing` (i.e. first audio frame was emitted) and was not already cancelled or failed.
    /// Calling `complete()` on a duplicate/already-finalized attempt returns `None`.
    pub fn complete(&mut self) -> Option<PlaybackResult> {
        let state = self.slot.as_ref()?.state;
        if state != CandidateState::Playing {
            return None;
        }
        self.finalize(PlaybackOutcome::Completed, None)
    }

    /// Completes only if `attempt_id` matches the currently active candidate.
    pub fn complete_attempt(&mut self, attempt_id: u64) -> Option<PlaybackResult> {
        if self.slot.as_ref()?.attempt_id != attempt_id {
            return None;
        }
        self.complete()
    }

    fn finalize(&mut self, outcome: PlaybackOutcome, reason_code: Option<&str>) -> Option<PlaybackResult> {
        let mut c = self.slot.take()?;
        c.state = CandidateState::Finished;

        let stores_continuation = outcome == PlaybackOutcome::Completed;
        let result = PlaybackResult {
            event: EVENT_PLAYBACK_RESULT.to_string(),
            attempt_id: c.attempt_id,
            outcome,
            generation: c.generation,
            speech_epoch: c.speech_epoch,
            reason_code: reason_code.map(str::to_string),
            stores_continuation,
            continuation_ttl_seconds: stores_continuation.then_some(DEFAULT_CONTINUATION_TTL_SECONDS),
            continuation_fact_id: stores_continuation.then_some(c.fact_id),
            rate_limit_charged: c.rate_limit_charged,
            writes_say_cache: false,
            writes_ha_phrase_cache: false,
            writes_journal: false,
        };

        self.stats.outcomes_emitted += 1;
        if stores_continuation {
            self.stats.continuations_authorized += 1;
        }
        match outcome {
            PlaybackOutcome::Skipped => self.stats.skipped += 1,
            PlaybackOutcome::Expired => self.stats.expired += 1,
            PlaybackOutcome::Error => self.stats.errors += 1,
            PlaybackOutcome::Interrupted => self.stats.interrupted += 1,
            PlaybackOutcome::Completed => self.stats.completed += 1,
        }

        self.last_outcome = Some(result.clone());
        Some(result)
    }
}

fn validate_new_candidate(spec: &NewCandidate) -> Result<(), String> {
    if spec.candidate_id.trim().is_empty() {
        return Err("candidate_id must not be empty".into());
    }
    if spec.topic.trim().is_empty() {
        return Err("topic must not be empty".into());
    }
    if spec.line.trim().is_empty() {
        return Err("line must not be empty".into());
    }
    if spec.line.chars().count() > MAX_CANDIDATE_LINE_CHARS {
        return Err(format!("line exceeds {MAX_CANDIDATE_LINE_CHARS} characters"));
    }
    if spec.profile.trim().is_empty() {
        return Err("profile must not be empty".into());
    }
    if spec.fact_id.trim().is_empty() {
        return Err("fact_id must not be empty".into());
    }
    if spec.generation == 0 {
        return Err("generation must be >= 1".into());
    }
    if spec.ttl_ms == Some(0) {
        return Err("ttl_ms must be > 0".into());
    }
    Ok(())
}

fn cancel_outcome_for(
    state: CandidateState,
    synthesis_complete: bool,
    reason: CancelReason,
) -> PlaybackOutcome {
    if state == CandidateState::Playing {
        return PlaybackOutcome::Interrupted;
    }
    if reason == CancelReason::GrantExpired {
        return PlaybackOutcome::Expired;
    }
    if state == CandidateState::Synthesizing && !synthesis_complete {
        return match reason {
            CancelReason::NewSpeech
            | CancelReason::Wakeword
            | CancelReason::VoiceStop
            | CancelReason::UiStop => PlaybackOutcome::Interrupted,
            CancelReason::MicMuted
            | CancelReason::ProfileChanged
            | CancelReason::AudienceChanged
            | CancelReason::FactRevoked
            | CancelReason::GrantExpired
            | CancelReason::AmbientDisabled
            | CancelReason::Replaced => PlaybackOutcome::Skipped,
        };
    }
    // Pending, or between synthesis completion and first audio frame.
    PlaybackOutcome::Skipped
}

/// Evaluates all W0 §3.3 playback gate invariants in deterministic order.
pub fn evaluate_gate(
    candidate: &PendingCandidate,
    gate: &PlaybackGateInput,
    now_ms: u64,
) -> Result<(), (PlaybackOutcome, &'static str)> {
    // 1. Ambient enabled & grant validity.
    if !gate.ambient_enabled {
        return Err((PlaybackOutcome::Skipped, "disabled"));
    }
    if !gate.grant_active {
        return Err((PlaybackOutcome::Expired, "grant_expired"));
    }
    if let Some(expires_at_ms) = gate.grant_expires_at_ms {
        if now_ms >= expires_at_ms {
            return Err((PlaybackOutcome::Expired, "grant_expired"));
        }
    }

    // 2. Generation & speech_epoch freshness.
    if gate.current_generation != candidate.generation {
        return Err((PlaybackOutcome::Skipped, "stale_generation"));
    }
    if gate.current_speech_epoch != candidate.speech_epoch {
        // Matches fx-11: speech_epoch bumped mid-synthesis interrupts before first frame.
        if candidate.state == CandidateState::Synthesizing && !candidate.synthesis_complete {
            return Err((PlaybackOutcome::Interrupted, "speech_epoch_changed"));
        }
        return Err((PlaybackOutcome::Skipped, "stale_speech_epoch"));
    }

    // 3. Profile, audience, and fact revocation/validity.
    if gate.current_profile != candidate.profile {
        return Err((PlaybackOutcome::Skipped, "profile_changed"));
    }
    if gate.current_audience != candidate.audience {
        return Err((PlaybackOutcome::Skipped, "audience_changed"));
    }
    if !gate.fact_valid {
        return Err((PlaybackOutcome::Skipped, "fact_revoked"));
    }

    // 4. Orthogonal silencers (ordered to match shared-fixtures.json pause_reasons).
    if gate.mic_muted {
        return Err((PlaybackOutcome::Skipped, "mic_muted"));
    }
    if gate.private_mode {
        return Err((PlaybackOutcome::Skipped, "private_mode"));
    }
    if gate.alarm_ringing {
        return Err((PlaybackOutcome::Skipped, "alarm_ringing"));
    }
    if gate.call_active {
        return Err((PlaybackOutcome::Skipped, "call_active"));
    }
    if gate.dnd {
        return Err((PlaybackOutcome::Skipped, "dnd"));
    }
    if gate.night_mode {
        return Err((PlaybackOutcome::Skipped, "night_mode"));
    }
    if gate.focus {
        return Err((PlaybackOutcome::Skipped, "focus"));
    }
    if gate.dialog_active {
        return Err((PlaybackOutcome::Skipped, "dialog_active"));
    }
    if gate.media_playing {
        return Err((PlaybackOutcome::Skipped, "media_playing"));
    }
    if gate.own_speech_playing {
        return Err((PlaybackOutcome::Skipped, "own_speech_playing"));
    }

    // 5. Candidate TTL relative to utterance end.
    if candidate.is_expired(now_ms) {
        return Err((PlaybackOutcome::Expired, "candidate_expired"));
    }

    // 6. Rate limits.
    if gate.comments_last_hour >= gate.max_comments_per_hour {
        return Err((PlaybackOutcome::Skipped, "rate_limited"));
    }
    if gate.seconds_since_last_comment < gate.min_interval_seconds {
        return Err((PlaybackOutcome::Skipped, "rate_limited"));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE_NOW_MS: u64 = 1_798_346_400_000;
    const BASE_UTTERANCE_END_MS: u64 = 1_798_346_398_800;

    fn allowed_gate() -> PlaybackGateInput {
        PlaybackGateInput {
            ambient_enabled: true,
            grant_active: true,
            grant_expires_at_ms: Some(1_798_350_000_000),
            current_generation: 10,
            current_speech_epoch: 4,
            current_profile: "p1".into(),
            current_audience: Audience::Guest,
            fact_valid: true,
            mic_muted: false,
            dnd: false,
            night_mode: false,
            focus: false,
            call_active: false,
            private_mode: false,
            dialog_active: false,
            media_playing: false,
            own_speech_playing: false,
            alarm_ringing: false,
            comments_last_hour: 0,
            max_comments_per_hour: 2,
            seconds_since_last_comment: 3_600,
            min_interval_seconds: 600,
        }
    }

    fn bike_candidate() -> NewCandidate {
        NewCandidate {
            candidate_id: "fact_bikes_01".into(),
            topic: "bikes".into(),
            line: "А вы проверили, в какую из них влезут оба велосипеда?".into(),
            generation: 10,
            speech_epoch: 4,
            profile: "p1".into(),
            audience: Audience::Guest,
            fact_id: "fact_bikes_01".into(),
            utterance_end_ms: BASE_UTTERANCE_END_MS,
            ttl_ms: None, // defaults to 4000
        }
    }

    fn assert_never_persisted(result: &PlaybackResult) {
        assert!(!result.writes_say_cache);
        assert!(!result.writes_ha_phrase_cache);
        assert!(!result.writes_journal);
    }

    #[test]
    fn happy_path_charges_once_and_stores_continuation_only_on_complete() {
        let mut ctrl = AmbientSpeechController::new();
        let gate = allowed_gate();

        let installed = ctrl.install_candidate(bike_candidate(), &gate, BASE_NOW_MS);
        let attempt_id = match installed {
            InstallOutcome::Installed { attempt_id, replaced } => {
                assert!(replaced.is_none());
                attempt_id
            }
            other => panic!("expected Installed, got {other:?}"),
        };
        assert_eq!(ctrl.current().unwrap().state, CandidateState::Pending);
        assert_eq!(ctrl.current().unwrap().ttl_ms, DEFAULT_CANDIDATE_TTL_MS);

        let plan = ctrl.begin_synthesis(&gate, BASE_NOW_MS + 100).unwrap();
        assert_eq!(plan.attempt_id, attempt_id);
        assert!(plan.skip_say_cache);
        assert!(plan.skip_ha_phrase_cache);
        assert!(plan.skip_journal);
        assert_eq!(ctrl.current().unwrap().state, CandidateState::Synthesizing);
        assert_eq!(ctrl.stats().rate_limit_charges, 0);

        assert!(ctrl.mark_synthesis_complete());
        ctrl.check_before_first_frame(&gate, BASE_NOW_MS + 500).unwrap();
        assert_eq!(ctrl.stats().rate_limit_charges, 0);

        let first_frame = ctrl.on_first_audio_frame().unwrap();
        assert_eq!(first_frame.event, "first_audio_frame");
        assert_eq!(first_frame.attempt_id, attempt_id);
        assert_eq!(first_frame.generation, 10);
        assert_eq!(first_frame.speech_epoch, 4);
        assert!(first_frame.charges_rate_limit);
        assert_eq!(ctrl.current().unwrap().state, CandidateState::Playing);
        assert_eq!(ctrl.stats().rate_limit_charges, 1);

        let res = ctrl.complete().expect("expected completed outcome");
        assert_eq!(res.event, "playback_result");
        assert_eq!(res.outcome, PlaybackOutcome::Completed);
        assert_eq!(res.generation, 10);
        assert_eq!(res.speech_epoch, 4);
        assert_eq!(res.reason_code, None);
        assert!(res.stores_continuation);
        assert_eq!(res.continuation_ttl_seconds, Some(60));
        assert_eq!(res.continuation_fact_id.as_deref(), Some("fact_bikes_01"));
        assert!(res.rate_limit_charged);
        assert_never_persisted(&res);

        assert!(!ctrl.is_occupied());
        assert_eq!(ctrl.stats().outcomes_emitted, 1);
        assert_eq!(ctrl.stats().rate_limit_charges, 1);
        assert_eq!(ctrl.stats().continuations_authorized, 1);
        assert_eq!(ctrl.stats().completed, 1);
    }

    #[test]
    fn cancel_during_synthesis_zero_charge_no_continuation() {
        for (reason, expected_outcome) in [
            (CancelReason::NewSpeech, PlaybackOutcome::Interrupted),
            (CancelReason::Wakeword, PlaybackOutcome::Interrupted),
            (CancelReason::VoiceStop, PlaybackOutcome::Interrupted),
            (CancelReason::UiStop, PlaybackOutcome::Interrupted),
            (CancelReason::MicMuted, PlaybackOutcome::Skipped),
            (CancelReason::ProfileChanged, PlaybackOutcome::Skipped),
            (CancelReason::AudienceChanged, PlaybackOutcome::Skipped),
            (CancelReason::FactRevoked, PlaybackOutcome::Skipped),
            (CancelReason::GrantExpired, PlaybackOutcome::Expired),
        ] {
            let mut ctrl = AmbientSpeechController::new();
            let gate = allowed_gate();
            ctrl.install_candidate(bike_candidate(), &gate, BASE_NOW_MS);
            let plan = ctrl.begin_synthesis(&gate, BASE_NOW_MS + 50).unwrap();
            assert!(plan.skip_say_cache && plan.skip_ha_phrase_cache && plan.skip_journal);

            let res = ctrl.cancel(reason).expect("must emit outcome");
            assert_eq!(res.outcome, expected_outcome, "reason={reason:?}");
            assert_eq!(res.reason_code.as_deref(), Some(reason.as_str()));
            assert!(!res.rate_limit_charged);
            assert!(!res.stores_continuation);
            assert_eq!(res.continuation_fact_id, None);
            assert_eq!(res.continuation_ttl_seconds, None);
            assert_never_persisted(&res);
            assert_eq!(ctrl.stats().rate_limit_charges, 0);
            assert_eq!(ctrl.stats().outcomes_emitted, 1);
        }
    }

    #[test]
    fn cancel_between_synthesis_complete_and_first_frame_is_skipped_zero_charge() {
        let mut ctrl = AmbientSpeechController::new();
        let gate = allowed_gate();
        ctrl.install_candidate(bike_candidate(), &gate, BASE_NOW_MS);
        let _ = ctrl.begin_synthesis(&gate, BASE_NOW_MS + 100).unwrap();
        assert!(ctrl.mark_synthesis_complete());

        let res = ctrl.cancel(CancelReason::Wakeword).unwrap();
        assert_eq!(res.outcome, PlaybackOutcome::Skipped);
        assert_eq!(res.reason_code.as_deref(), Some("wakeword"));
        assert!(!res.rate_limit_charged);
        assert!(!res.stores_continuation);
        assert_never_persisted(&res);
        assert_eq!(ctrl.stats().rate_limit_charges, 0);
        assert_eq!(ctrl.stats().outcomes_emitted, 1);

        // Late first-frame attempt after cancel must be rejected without charging.
        assert_eq!(ctrl.on_first_audio_frame(), Err(FirstFrameError::NoActiveCandidate));
        assert_eq!(ctrl.stats().rate_limit_charges, 0);
    }

    #[test]
    fn cancel_mid_playback_keeps_one_charge_and_no_continuation() {
        let mut ctrl = AmbientSpeechController::new();
        let gate = allowed_gate();
        ctrl.install_candidate(bike_candidate(), &gate, BASE_NOW_MS);
        let _ = ctrl.begin_synthesis(&gate, BASE_NOW_MS + 50).unwrap();
        let _ = ctrl.try_emit_first_frame(&gate, BASE_NOW_MS + 200).unwrap();

        let res = ctrl.cancel(CancelReason::NewSpeech).unwrap();
        assert_eq!(res.outcome, PlaybackOutcome::Interrupted);
        assert_eq!(res.reason_code.as_deref(), Some("new_speech"));
        assert!(res.rate_limit_charged);
        assert!(!res.stores_continuation);
        assert_eq!(res.continuation_fact_id, None);
        assert_never_persisted(&res);
        assert_eq!(ctrl.stats().rate_limit_charges, 1);
        assert_eq!(ctrl.stats().continuations_authorized, 0);
        assert_eq!(ctrl.stats().outcomes_emitted, 1);
    }

    #[test]
    fn ttl_expiry_before_synthesis_and_before_first_frame() {
        // Before synthesis (4001ms after utterance_end_ms).
        let mut ctrl = AmbientSpeechController::new();
        let gate = allowed_gate();
        ctrl.install_candidate(bike_candidate(), &gate, BASE_NOW_MS);
        let res = ctrl
            .begin_synthesis(&gate, BASE_UTTERANCE_END_MS + 4_001)
            .unwrap_err()
            .expect("must emit expired outcome");
        assert_eq!(res.outcome, PlaybackOutcome::Expired);
        assert_eq!(res.reason_code.as_deref(), Some("candidate_expired"));
        assert!(!res.rate_limit_charged);
        assert!(!res.stores_continuation);
        assert_eq!(ctrl.stats().rate_limit_charges, 0);

        // Exact TTL boundary (4000ms) is still allowed; 4001ms right before first frame expires.
        let mut ctrl2 = AmbientSpeechController::new();
        ctrl2.install_candidate(bike_candidate(), &gate, BASE_NOW_MS);
        let _ = ctrl2.begin_synthesis(&gate, BASE_UTTERANCE_END_MS + 3_900).unwrap();
        ctrl2.check_before_first_frame(&gate, BASE_UTTERANCE_END_MS + 4_000).unwrap();
        let res2 = ctrl2
            .try_emit_first_frame(&gate, BASE_UTTERANCE_END_MS + 4_001)
            .unwrap_err()
            .expect("must emit expired outcome");
        assert_eq!(res2.outcome, PlaybackOutcome::Expired);
        assert_eq!(res2.reason_code.as_deref(), Some("candidate_expired"));
        assert!(!res2.rate_limit_charged);
        assert!(!res2.stores_continuation);
        assert_eq!(ctrl2.stats().rate_limit_charges, 0);
    }

    #[test]
    fn stale_generation_and_speech_epoch_mismatch() {
        // Stale generation before synthesis -> skipped, 0 charge (fx-04).
        let mut ctrl = AmbientSpeechController::new();
        let gate = allowed_gate();
        ctrl.install_candidate(bike_candidate(), &gate, BASE_NOW_MS);
        let mut stale_gen = gate.clone();
        stale_gen.current_generation = 11;
        let res = ctrl.begin_synthesis(&stale_gen, BASE_NOW_MS + 50).unwrap_err().unwrap();
        assert_eq!(res.outcome, PlaybackOutcome::Skipped);
        assert_eq!(res.reason_code.as_deref(), Some("stale_generation"));
        assert!(!res.rate_limit_charged);
        assert!(!res.stores_continuation);

        // Stale speech_epoch before synthesis -> skipped, 0 charge.
        let mut ctrl2 = AmbientSpeechController::new();
        ctrl2.install_candidate(bike_candidate(), &gate, BASE_NOW_MS);
        let mut stale_epoch = gate.clone();
        stale_epoch.current_speech_epoch = 5;
        let res2 = ctrl2.begin_synthesis(&stale_epoch, BASE_NOW_MS + 50).unwrap_err().unwrap();
        assert_eq!(res2.outcome, PlaybackOutcome::Skipped);
        assert_eq!(res2.reason_code.as_deref(), Some("stale_speech_epoch"));
        assert!(!res2.rate_limit_charged);

        // Speech epoch bumped mid-synthesis right before first frame -> interrupted, 0 charge (fx-11).
        let mut ctrl3 = AmbientSpeechController::new();
        ctrl3.install_candidate(bike_candidate(), &gate, BASE_NOW_MS);
        let _ = ctrl3.begin_synthesis(&gate, BASE_NOW_MS + 50).unwrap();
        let res3 = ctrl3
            .check_before_first_frame(&stale_epoch, BASE_NOW_MS + 200)
            .unwrap_err()
            .unwrap();
        assert_eq!(res3.outcome, PlaybackOutcome::Interrupted);
        assert_eq!(res3.reason_code.as_deref(), Some("speech_epoch_changed"));
        assert!(!res3.rate_limit_charged);
        assert!(!res3.stores_continuation);
        assert_eq!(ctrl3.stats().rate_limit_charges, 0);
    }

    #[test]
    fn policy_blockers_skip_with_zero_charge_before_first_frame() {
        let cases: Vec<(&str, Box<dyn Fn(&mut PlaybackGateInput)>, PlaybackOutcome)> = vec![
            ("disabled", Box::new(|g| g.ambient_enabled = false), PlaybackOutcome::Skipped),
            ("grant_expired", Box::new(|g| g.grant_active = false), PlaybackOutcome::Expired),
            ("grant_expired", Box::new(|g| g.grant_expires_at_ms = Some(BASE_NOW_MS)), PlaybackOutcome::Expired),
            ("profile_changed", Box::new(|g| g.current_profile = "p2".into()), PlaybackOutcome::Skipped),
            ("audience_changed", Box::new(|g| g.current_audience = Audience::OwnerOnly), PlaybackOutcome::Skipped),
            ("fact_revoked", Box::new(|g| g.fact_valid = false), PlaybackOutcome::Skipped),
            ("mic_muted", Box::new(|g| g.mic_muted = true), PlaybackOutcome::Skipped),
            ("private_mode", Box::new(|g| g.private_mode = true), PlaybackOutcome::Skipped),
            ("alarm_ringing", Box::new(|g| g.alarm_ringing = true), PlaybackOutcome::Skipped),
            ("call_active", Box::new(|g| g.call_active = true), PlaybackOutcome::Skipped),
            ("dnd", Box::new(|g| g.dnd = true), PlaybackOutcome::Skipped),
            ("night_mode", Box::new(|g| g.night_mode = true), PlaybackOutcome::Skipped),
            ("focus", Box::new(|g| g.focus = true), PlaybackOutcome::Skipped),
            ("dialog_active", Box::new(|g| g.dialog_active = true), PlaybackOutcome::Skipped),
            ("media_playing", Box::new(|g| g.media_playing = true), PlaybackOutcome::Skipped),
            ("own_speech_playing", Box::new(|g| g.own_speech_playing = true), PlaybackOutcome::Skipped),
            ("rate_limited", Box::new(|g| g.comments_last_hour = 2), PlaybackOutcome::Skipped),
            ("rate_limited", Box::new(|g| g.seconds_since_last_comment = 599), PlaybackOutcome::Skipped),
        ];

        for (expected_reason, mutate, expected_outcome) in cases {
            let mut ctrl = AmbientSpeechController::new();
            let base = allowed_gate();
            ctrl.install_candidate(bike_candidate(), &base, BASE_NOW_MS);
            let _ = ctrl.begin_synthesis(&base, BASE_NOW_MS + 10).unwrap();

            let mut changed = base.clone();
            mutate(&mut changed);
            let res = ctrl
                .try_emit_first_frame(&changed, BASE_NOW_MS + 20)
                .unwrap_err()
                .expect("expected gate rejection");
            assert_eq!(res.outcome, expected_outcome, "reason={expected_reason}");
            assert_eq!(res.reason_code.as_deref(), Some(expected_reason));
            assert!(!res.rate_limit_charged);
            assert!(!res.stores_continuation);
            assert_never_persisted(&res);
            assert_eq!(ctrl.stats().rate_limit_charges, 0);
        }
    }

    #[test]
    fn duplicate_and_racing_terminal_calls_emit_strictly_one_outcome() {
        // Race 1: cancel wins over complete mid-playback.
        let mut ctrl = AmbientSpeechController::new();
        let gate = allowed_gate();
        let InstallOutcome::Installed { attempt_id, .. } =
            ctrl.install_candidate(bike_candidate(), &gate, BASE_NOW_MS)
        else {
            panic!("expected installed");
        };
        let _ = ctrl.begin_synthesis(&gate, BASE_NOW_MS + 10).unwrap();
        let _ = ctrl.try_emit_first_frame(&gate, BASE_NOW_MS + 20).unwrap();

        let first = ctrl.cancel_attempt(attempt_id, CancelReason::UiStop).unwrap();
        assert_eq!(first.outcome, PlaybackOutcome::Interrupted);
        assert!(ctrl.complete_attempt(attempt_id).is_none());
        assert!(ctrl.fail_attempt(attempt_id, "late_error").is_none());
        assert!(ctrl.cancel(CancelReason::NewSpeech).is_none());
        assert_eq!(ctrl.stats().outcomes_emitted, 1);
        assert_eq!(ctrl.stats().rate_limit_charges, 1);
        assert_eq!(ctrl.stats().continuations_authorized, 0);

        // Race 2: error wins over complete before first frame -> 0 charge.
        let mut ctrl2 = AmbientSpeechController::new();
        ctrl2.install_candidate(bike_candidate(), &gate, BASE_NOW_MS);
        let _ = ctrl2.begin_synthesis(&gate, BASE_NOW_MS + 10).unwrap();
        let err = ctrl2.fail("tts_error").unwrap();
        assert_eq!(err.outcome, PlaybackOutcome::Error);
        assert_eq!(err.reason_code.as_deref(), Some("tts_error"));
        assert!(!err.rate_limit_charged);
        assert!(!err.stores_continuation);
        assert!(ctrl2.complete().is_none());
        assert!(ctrl2.cancel(CancelReason::Wakeword).is_none());
        assert_eq!(ctrl2.stats().outcomes_emitted, 1);
        assert_eq!(ctrl2.stats().rate_limit_charges, 0);

        // Race 3: complete wins over late cancel/error.
        let mut ctrl3 = AmbientSpeechController::new();
        ctrl3.install_candidate(bike_candidate(), &gate, BASE_NOW_MS);
        let _ = ctrl3.begin_synthesis(&gate, BASE_NOW_MS + 10).unwrap();
        let _ = ctrl3.try_emit_first_frame(&gate, BASE_NOW_MS + 20).unwrap();
        let done = ctrl3.complete().unwrap();
        assert_eq!(done.outcome, PlaybackOutcome::Completed);
        assert!(done.stores_continuation);
        assert!(ctrl3.cancel(CancelReason::MicMuted).is_none());
        assert!(ctrl3.fail("late_close_error").is_none());
        assert_eq!(ctrl3.stats().outcomes_emitted, 1);
        assert_eq!(ctrl3.stats().continuations_authorized, 1);
    }

    #[test]
    fn single_slot_replaces_pending_and_rejects_while_active() {
        let mut ctrl = AmbientSpeechController::new();
        let mut gate = allowed_gate();

        let InstallOutcome::Installed { attempt_id: a1, replaced } =
            ctrl.install_candidate(bike_candidate(), &gate, BASE_NOW_MS)
        else {
            panic!("expected installed");
        };
        assert!(replaced.is_none());

        // Replacing a Pending candidate cancels the prior one with Replaced (no queue!).
        let mut newer = bike_candidate();
        newer.generation = 11;
        newer.candidate_id = "fact_bikes_02".into();
        gate.current_generation = 11;
        let InstallOutcome::Installed { attempt_id: a2, replaced } =
            ctrl.install_candidate(newer, &gate, BASE_NOW_MS + 50)
        else {
            panic!("expected replacement");
        };
        assert_ne!(a1, a2);
        let prev = replaced.expect("prior pending candidate must produce one terminal outcome");
        assert_eq!(prev.attempt_id, a1);
        assert_eq!(prev.outcome, PlaybackOutcome::Skipped);
        assert_eq!(prev.reason_code.as_deref(), Some("replaced"));
        assert!(!prev.rate_limit_charged);
        assert_eq!(ctrl.current().unwrap().attempt_id, a2);

        // Stale cancel for a1 must NOT affect a2.
        assert!(ctrl.cancel_attempt(a1, CancelReason::Wakeword).is_none());
        assert_eq!(ctrl.current().unwrap().attempt_id, a2);

        // Once a2 is Synthesizing, another install is explicitly rejected as SlotBusy.
        let _ = ctrl.begin_synthesis(&gate, BASE_NOW_MS + 60).unwrap();
        let mut third = bike_candidate();
        third.generation = 11;
        third.candidate_id = "fact_bikes_03".into();
        let res = ctrl.install_candidate(third, &gate, BASE_NOW_MS + 70);
        assert!(matches!(res, InstallOutcome::Rejected { reason: RejectReason::SlotBusy, .. }));
        assert_eq!(ctrl.current().unwrap().attempt_id, a2);
        assert_eq!(ctrl.stats().rejected_slot_busy, 1);

        // Invalid new candidate does not disturb active slot either.
        let mut bad = bike_candidate();
        bad.line = "   ".into();
        let mut ctrl2 = AmbientSpeechController::new();
        let g2 = allowed_gate();
        ctrl2.install_candidate(bike_candidate(), &g2, BASE_NOW_MS);
        let bad_res = ctrl2.install_candidate(bad, &g2, BASE_NOW_MS + 10);
        assert!(matches!(bad_res, InstallOutcome::Rejected { reason: RejectReason::InvalidCandidate, .. }));
        assert_eq!(ctrl2.current().unwrap().candidate_id, "fact_bikes_01");
    }

    #[test]
    fn double_first_audio_frame_never_double_charges() {
        let mut ctrl = AmbientSpeechController::new();
        let gate = allowed_gate();
        ctrl.install_candidate(bike_candidate(), &gate, BASE_NOW_MS);
        let _ = ctrl.begin_synthesis(&gate, BASE_NOW_MS + 10).unwrap();

        let evt = ctrl.on_first_audio_frame().unwrap();
        assert!(evt.charges_rate_limit);
        assert_eq!(ctrl.on_first_audio_frame(), Err(FirstFrameError::AlreadyCharged));
        assert_eq!(ctrl.stats().first_frames_emitted, 1);
        assert_eq!(ctrl.stats().rate_limit_charges, 1);

        let done = ctrl.complete().unwrap();
        assert!(done.rate_limit_charged);
        assert_eq!(ctrl.stats().rate_limit_charges, 1);
    }

    #[test]
    fn complete_before_first_frame_is_rejected_and_start_voice_error_keeps_zero_charge() {
        let mut ctrl = AmbientSpeechController::new();
        let gate = allowed_gate();
        ctrl.install_candidate(bike_candidate(), &gate, BASE_NOW_MS);
        // Cannot complete while Pending.
        assert!(ctrl.complete().is_none());

        let _ = ctrl.begin_synthesis(&gate, BASE_NOW_MS + 10).unwrap();
        // Cannot complete while Synthesizing (no first audio frame yet).
        assert!(ctrl.complete().is_none());

        // Pre-first-frame gate passed, then engine.start_voice() fails before any audio frame.
        ctrl.check_before_first_frame(&gate, BASE_NOW_MS + 20).unwrap();
        let err = ctrl.fail("start_voice_failed").unwrap();
        assert_eq!(err.outcome, PlaybackOutcome::Error);
        assert!(!err.rate_limit_charged);
        assert!(!err.stores_continuation);
        assert_eq!(ctrl.stats().rate_limit_charges, 0);
    }

    #[test]
    fn skip_persistence_flags_are_always_enforced_across_all_outcomes() {
        let mut ctrl = AmbientSpeechController::new();
        let gate = allowed_gate();
        ctrl.install_candidate(bike_candidate(), &gate, BASE_NOW_MS);
        let plan = ctrl.begin_synthesis(&gate, BASE_NOW_MS + 10).unwrap();
        assert!(plan.skip_say_cache);
        assert!(plan.skip_ha_phrase_cache);
        assert!(plan.skip_journal);

        let _ = ctrl.try_emit_first_frame(&gate, BASE_NOW_MS + 20).unwrap();
        let res = ctrl.complete().unwrap();
        assert_never_persisted(&res);
    }

    #[test]
    fn wire_events_serialize_with_w0_field_names() {
        let mut ctrl = AmbientSpeechController::new();
        let gate = allowed_gate();
        ctrl.install_candidate(bike_candidate(), &gate, BASE_NOW_MS);
        let _ = ctrl.begin_synthesis(&gate, BASE_NOW_MS + 10).unwrap();
        let ff = ctrl.try_emit_first_frame(&gate, BASE_NOW_MS + 20).unwrap();
        let ff_json: serde_json::Value = serde_json::to_value(&ff).unwrap();
        assert_eq!(ff_json["event"], "first_audio_frame");
        assert_eq!(ff_json["generation"], 10);
        assert_eq!(ff_json["speech_epoch"], 4);
        assert_eq!(ff_json["charges_rate_limit"], true);

        let res = ctrl.complete().unwrap();
        let res_json: serde_json::Value = serde_json::to_value(&res).unwrap();
        assert_eq!(res_json["event"], "playback_result");
        assert_eq!(res_json["outcome"], "completed");
        assert_eq!(res_json["generation"], 10);
        assert_eq!(res_json["stores_continuation"], true);
        assert_eq!(res_json["continuation_ttl_seconds"], 60);
        assert_eq!(res_json["continuation_fact_id"], "fact_bikes_01");
        assert_eq!(res_json["writes_say_cache"], false);
        assert_eq!(res_json["writes_ha_phrase_cache"], false);
        assert_eq!(res_json["writes_journal"], false);
        assert!(res_json.get("reason_code").is_none());
    }
}
