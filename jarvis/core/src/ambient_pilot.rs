//! Opt-in W5 participation and silent pilot. Audible mode uses only validated local ASR,
//! the local decision plug-in, and local TTS for owner-approved public phrases.
//! No cloud fallback, tool calls, shared history, or transcript persistence.

#[path = "ambient_pilot_window.rs"]
mod window;
#[path = "ambient_local_tts.rs"]
pub(crate) mod local_tts;

use crate::{
    ambient_audio::{AudioSegment, MicFrameSource, SegmentReason},
    ambient_policy::{
        self, AllowedContext, AmbientConsentScope, AmbientPolicy, AmbientStatusSnapshot, Audience, Decision,
        DecisionRequest, EnableGrantRequest, GateStage, PILOT_AUDIENCE, SpeakerConfidence,
    },
    engine::Engine,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    future::Future,
    sync::{Arc, Weak},
    time::{Duration, Instant},
};
use window::{EphemeralText, SpeechWindow};

const RNNT_ID: &str = "local_rnnt";
const VOSK_ID: &str = "vosk_lan";

#[derive(Clone, Copy, PartialEq, Eq)]
enum SttRoute {
    Rnnt,
    TinyAsr(crate::ambient_tinyasr::Fingerprint),
    Vosk(std::net::SocketAddrV4),
}

impl SttRoute {
    fn configured(e: &Engine, id: &str) -> Option<Self> {
        match id {
            RNNT_ID if crate::rnnt::available() => Some(Self::Rnnt),
            crate::ambient_tinyasr::ID => crate::ambient_tinyasr::configured(&e.data).map(Self::TinyAsr),
            VOSK_ID => e
                .store
                .with(|s| crate::ambient_vosk::endpoint(&s.ambient.vosk_lan_endpoint))
                .map(Self::Vosk),
            _ => None,
        }
    }

    fn destination(self) -> String {
        match self {
            Self::Rnnt => "на колонке".to_owned(),
            Self::TinyAsr(id) => crate::ambient_tinyasr::destination(id),
            Self::Vosk(address) => format!("локальный Vosk {address}; PCM передаётся по домашней сети без шифрования"),
        }
    }

    fn is_local(self)->bool{matches!(self,Self::Rnnt|Self::TinyAsr(_))}

    async fn transcribe(self, e: &Engine, pcm: &[i16]) -> Option<String> {
        match self {
            Self::Rnnt => crate::rnnt::recognize(&e.data, pcm).await,
            Self::TinyAsr(id) => crate::ambient_tinyasr::recognize(&e.data,id,pcm).await,
            Self::Vosk(address) => crate::ambient_vosk::recognize(address, pcm).await,
        }
    }
}
pub(crate) fn audible_local_route_current(e:&Engine,id:&str)->bool{matches!(id,RNNT_ID|crate::ambient_tinyasr::ID) && SttRoute::configured(e,id).is_some_and(SttRoute::is_local)}
const DECISION_PLUGIN: &str = "jarvis-brain-ext";
const PILOT_MINUTES_CAP: f64 = 10.0;
const FRAME_TICK: Duration = Duration::from_millis(20);

#[derive(Clone, Copy, PartialEq, Eq)]
struct ConsentScope {
    grant_generation: u64,
    observed_audience: Audience,
}

struct Capture {
    source: MicFrameSource,
    origin: Instant,
    generation: u64,
}

#[derive(Clone, Copy)]
struct SegmentTiming {
    started_at: Instant,
    utterance_end: Instant,
}

#[derive(Clone, Copy)]
struct Turn {
    scope: ConsentScope,
    generation: u64,
    pause_ms: u64,
}

#[derive(Clone, Copy)]
struct Now {
    wall: u64,
    monotonic: Instant,
}

impl Now {
    fn current() -> Self {
        Self {
            wall: Engine::now_ms(),
            monotonic: Instant::now(),
        }
    }
}

/// Only transient request identity, exact public-candidate manifest digest
/// and monotonic deadline; never speech text.
struct PendingDecision {
    id: String,
    generation: u64,
    deadline: Instant,
    manifest: [u8; 32],
}

// Bind the exact core-owned candidate IDs, topics, lines and audience to the
// pending decision. Never hash or retain the transcript in this manifest.
fn decision_manifest(request: &DecisionRequest) -> [u8; 32] {
    let wire = serde_json::to_vec(&(request.audience, &request.candidates))
        .expect("public candidate manifest");
    Sha256::digest(wire).into()
}

#[derive(Default)]
pub(crate) struct Pilot {
    task: Option<tokio::task::JoinHandle<()>>,
    budget_date: Option<jiff::civil::Date>,
    scope: Option<ConsentScope>,
    capture: Option<Capture>,
    speech: SpeechWindow,
    pending_decision: Option<PendingDecision>,
    audible: Option<local_tts::LocalVoice>,
}

impl Pilot {
    pub(crate) fn detach(&mut self, e: &Engine) {
        self.speech.clear();
        self.pending_decision = None;
        let audio = e.ambient_audio.lock().unwrap();
        if let Some(capture) = self.capture.take() {
            audio.detach_mic(&e.mic, capture.source);
        }
        audio.stop();
    }

    pub(crate) fn stop(&mut self, e: &Engine) {
        self.scope = None;
        self.audible = None;
        if let Some(task) = self.task.take() {
            task.abort();
        }
        self.detach(e);
    }

    fn invalidate_changed_consent(&mut self, policy: &mut AmbientPolicy, now_ms: u64) {
        if policy.grant.is_active(now_ms)
            && self
                .scope
                .is_none_or(|scope| scope.observed_audience != policy.audience)
        {
            // A valid policy grant must also belong to this pilot/audience.
            // Leave any capture/task attached here; its next prepare() sees
            // the revoked grant and securely detaches. Status never starts I/O.
            policy.stop_and_revoke();
            self.speech.clear();
            self.pending_decision = None;
        }
    }

    fn status(&mut self, policy: &mut AmbientPolicy, now_ms: u64) -> AmbientStatusSnapshot {
        self.invalidate_changed_consent(policy, now_ms);
        let snapshot = policy.status_snapshot(now_ms);
        if snapshot.state != ambient_policy::AmbientState::Active {
            self.speech.clear();
            self.pending_decision = None;
        }
        snapshot
    }

    fn synchronize(&mut self, policy: &mut AmbientPolicy, scope: ConsentScope, now: Now) -> bool {
        if self.scope != Some(scope) {
            return false; // An old task cannot touch a new grant's speech window.
        }
        self.invalidate_changed_consent(policy, now.wall);
        let allowed = policy.evaluate_pilot_gate(now.wall).allowed;
        if self.pending_decision.as_ref().is_some_and(|pending|
            pending.generation != policy.generation() || now.monotonic >= pending.deadline)
        {
            self.pending_decision = None;
        }
        if allowed {
            self.speech
                .reconcile(policy.generation(), now.monotonic, window_duration(policy));
        } else {
            self.speech.clear();
            self.pending_decision = None;
            if !policy.grant.is_active(now.wall) {
                self.scope = None;
            }
        }
        allowed
    }

    fn prepare(
        &mut self,
        e: &Engine,
        policy: &mut AmbientPolicy,
        scope: ConsentScope,
        now: Now,
    ) -> bool {
        if self.scope != Some(scope) {
            return false;
        }
        // Revoke a changed route even if refresh() was followed by a rapid
        // profile/engine round trip before this stage acquired the policy lock.
        let (profile, _, route_generation) = e.store.active_route_scope();
        policy.bind_active_route(profile, route_generation);
        if self
            .capture
            .as_ref()
            .is_some_and(|capture| capture.generation != policy.generation())
        {
            self.detach(e);
        }
        if !self.synchronize(policy, scope, now) {
            self.detach(e);
            return false;
        }
        true
    }

    // Called only under both the pilot and policy locks, after prepare(). During
    // STT/RPC, pump the existing bounded audio queue without consuming its next
    // segment. New speech cancels decisions, not the next piece of conversation.
    fn poll(&mut self, e: &Engine, turn: Turn, dequeue: bool) -> (Option<EphemeralSegment>, bool) {
        let audio = e.ambient_audio.lock().unwrap();
        let capture = self.capture.get_or_insert_with(|| {
            let mut cfg = audio.config();
            cfg.pause_trigger_ms = turn.pause_ms;
            cfg.max_segment_ms = 9_000; // RNNT max input is 10 seconds.
            audio.update_config(cfg);
            audio.set_muted(false);
            audio.set_enabled(true);
            Capture {
                origin: Instant::now(),
                source: audio.attach_mic(&e.mic),
                generation: turn.generation,
            }
        });
        audio.poll_mic(&e.mic, &mut capture.source);
        let counters = audio.counters();
        let busy = counters.active_samples != 0 || counters.consumer_segments_queued != 0;
        let segment = if dequeue {
            audio.pop_segment().map(|segment| EphemeralSegment {
                segment,
                origin: capture.origin,
            })
        } else {
            None
        };
        (segment, busy)
    }

    fn decide_request(
        &mut self,
        policy: &mut AmbientPolicy,
        turn: Turn,
        now: Now,
        timing: SegmentTiming,
        spoken: EphemeralText,
        speech_pending: bool,
    ) -> Option<PilotRequest> {
        if !self.synchronize(policy, turn.scope, now) || policy.generation() != turn.generation {
            return None;
        }
        // Every newly recognized fragment supersedes the older decision slot.
        // A broken timestamp must not contaminate the retained text window.
        self.pending_decision = None;
        if timing.started_at > timing.utterance_end || timing.utterance_end > now.monotonic {
            return None;
        }
        let window_seconds = policy.limits.window_seconds.clamp(1, 60);
        let window = window_duration(policy);
        if !self
            .speech
            .push(timing.started_at, now.monotonic, window, spoken)
            || speech_pending
        {
            return None;
        }
        let (mut text, window_remaining_ms) = self.speech.render(now.monotonic, window)?;
        let remaining_ms = decision_remaining_ms(policy, timing, now)?.min(window_remaining_ms);
        let candidates = policy.facts.select_relevant_candidates(
            &policy.active_profile,
            PILOT_AUDIENCE,
            now.wall,
            policy.limits.topic_cooldown_seconds,
            &text.0,
        );
        if remaining_ms == 0 || candidates.is_empty() || policy.record_decision_call(0.0, now.wall)
        {
            return None;
        }
        let id = format!("amb-{}", crate::settings::rand_hex(8));
        let request = DecisionRequest {
            schema_version: ambient_policy::SCHEMA_VERSION.into(),
            request_id: id,
            generation: turn.generation,
            remaining_ms,
            audience: PILOT_AUDIENCE,
            allowed_context: AllowedContext {
                window_seconds,
                recent_text: std::mem::take(&mut text.0),
                pause_ms: turn.pause_ms,
                speaker_confidence: SpeakerConfidence::UnknownGroup,
            },
            candidates,
        };
        self.pending_decision = Some(PendingDecision {
            id: request.request_id.clone(),
            generation: turn.generation,
            deadline: now.monotonic + Duration::from_millis(remaining_ms),
            manifest: decision_manifest(&request),
        });
        Some(PilotRequest(request))
    }

    /// A response may resolve its exact request once, and only while the same
    /// grant/generation and monotonic deadline remain current.
    fn finish_decision(
        &mut self,
        policy: &mut AmbientPolicy,
        turn: Turn,
        request: &DecisionRequest,
        decision: ambient_policy::ValidatedDecision,
        now: Now,
        timing: SegmentTiming,
    ) -> Option<(local_tts::LocalVoice, crate::ambient_speech::NewCandidate)> {
        if self.scope != Some(turn.scope) || !self.pending_decision.as_ref().is_some_and(|pending|
            pending.id == request.request_id && pending.generation == request.generation)
        {
            return None;
        }
        let pending = self.pending_decision.take().unwrap();
        if pending.generation != turn.generation || request.generation != policy.generation()
            || now.monotonic >= pending.deadline || !policy.evaluate_pilot_gate(now.wall).allowed
        {
            return None;
        }
        if pending.manifest == decision_manifest(request)
            && request.audience == PILOT_AUDIENCE
            && decision.accepted
            && decision.decision == Decision::Comment
            && let Some(candidate) = request.candidates.iter()
                .find(|c| Some(&c.id) == decision.candidate_id.as_ref())
            && decision.resolved_line.as_deref() == Some(candidate.line.as_str())
            && policy.facts.is_candidate_current(
                candidate, &policy.active_profile, PILOT_AUDIENCE, now.wall,
                policy.limits.topic_cooldown_seconds,
            )
        {
            if let Some(voice) = self.audible.clone() {
                // The public scope is part of the signed-off candidate, but
                // output is bound to the exact observed audience of this grant.
                let age_ms = now.monotonic.checked_duration_since(timing.utterance_end)?.as_millis() as u64;
                return Some((voice, crate::ambient_speech::NewCandidate {
                    candidate_id: request.request_id.clone(),
                    topic: candidate.topic.clone(),
                    line: candidate.line.clone(),
                    generation: policy.generation(), speech_epoch: policy.speech_epoch(),
                    profile: policy.active_profile.clone(),
                    audience: speech_audience(policy.audience),
                    fact_id: candidate.id.clone(),
                    utterance_end_ms: now.wall.saturating_sub(age_ms),
                    ttl_ms: Some(policy.limits.candidate_ttl_ms.min(4000)),
                }));
            }
            policy.budget.would_comment_today = policy.budget.would_comment_today.saturating_add(1);
            policy.facts.mark_topic_used(&candidate.topic, now.wall);
        } else {
            policy.budget.skipped_today = policy.budget.skipped_today.saturating_add(1);
        }
        None
    }

}

pub(crate) fn speech_audience(aud: Audience) -> crate::ambient_speech::Audience {
    use crate::ambient_speech::Audience as A;
    match aud {
        Audience::OwnerOnly => A::OwnerOnly, Audience::Household => A::Household,
        Audience::Guest => A::Guest, Audience::Unknown => A::Unknown,
    }
}

fn window_duration(policy: &AmbientPolicy) -> Duration {
    Duration::from_secs(u64::from(policy.limits.window_seconds.clamp(1, 60)))
}

fn decision_remaining_ms(policy: &AmbientPolicy, timing: SegmentTiming, now: Now) -> Option<u64> {
    let age = now
        .monotonic
        .checked_duration_since(timing.utterance_end)?
        .as_millis() as u64;
    Some(
        policy
            .limits
            .candidate_ttl_ms
            .saturating_sub(age)
            .min(policy.limits.decision_timeout_ms)
            .min(policy.grant.expires_at_ms?.saturating_sub(now.wall))
            .min(4000),
    )
}

struct PilotRequest(DecisionRequest);

impl Drop for PilotRequest {
    fn drop(&mut self) {
        window::wipe(&mut self.0.allowed_context.recent_text);
    }
}

impl Drop for Pilot {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

pub(crate) fn consent_scope_locked(e: &Engine, policy: &AmbientPolicy) -> AmbientConsentScope {
    let (profile, engine, route_generation) = e.store.active_route_scope();
    AmbientConsentScope { profile, engine, route_generation, audience_generation: policy.audience_generation() }
}

pub(crate) fn consent_scope(e: &Engine) -> AmbientConsentScope {
    consent_scope_locked(e, &e.ambient_policy.lock().unwrap())
}

fn verify_consent_scope(expected: &AmbientConsentScope, current: &AmbientConsentScope) -> Result<(), &'static str> {
    if expected != current || current.profile.is_empty() {
        return Err("Профиль, голосовой движок или аудитория изменились. Подтвердите согласие заново.");
    }
    Ok(())
}

fn verify_destination(route: SttRoute, expected: &str) -> Result<(), &'static str> {
    if expected.is_empty() || route.destination() != expected {
        return Err("Маршрут распознавания изменился. Проверьте адрес и подтвердите согласие заново.");
    }
    Ok(())
}

pub fn capability(e: &Engine) -> Value {
    let vosk_endpoint = e.store.with(|s| {
        crate::ambient_vosk::endpoint(&s.ambient.vosk_lan_endpoint).map(|p| p.to_string())
    });
    let rnnt = SttRoute::configured(e, RNNT_ID);
    let tinyasr = SttRoute::configured(e, crate::ambient_tinyasr::ID);
    let vosk = SttRoute::configured(e, VOSK_ID);
    let decision = e.host.local_ambient_decision_available(DECISION_PLUGIN);
    let tts_ready = local_tts::LocalVoice::configured(&e.data).is_some();
    // Preserve existing RNNT when it is already installed. TinyASR is a separate explicit route.
    let local_id = if rnnt.is_some(){Some(RNNT_ID)}else if tinyasr.is_some(){Some(crate::ambient_tinyasr::ID)}else{None};
    let audible_available = local_id.is_some() && decision && tts_ready;
    let mut routes = vec![];
    if rnnt.is_some() {
        routes.push(
            json!({"id":RNNT_ID,"name":"Локальное распознавание RNNT","destination":SttRoute::Rnnt.destination()}),
        );
    }
    if let Some(SttRoute::TinyAsr(id)) = tinyasr {
        routes.push(json!({"id":crate::ambient_tinyasr::ID,"name":"Локальное распознавание TinyASR (русский)","destination":SttRoute::TinyAsr(id).destination()}));
    }
    if let Some(SttRoute::Vosk(address)) = vosk {
        routes.push(json!({"id":VOSK_ID,"name":"Домашний Vosk (без TLS)","destination":SttRoute::Vosk(address).destination()}));
    }
    let reason = if routes.is_empty() {
        Some(
            "Нет проверенного локального RNNT/TinyASR или настроенного домашнего Vosk. Запасной облачный маршрут не используется.",
        )
    } else if !decision {
        Some("Для проверки без озвучки включите локальный плагин Jarvis Brain Ext.")
    } else {
        None
    };
    let audible_blockers = [
        (!tts_ready).then_some("local_tts_unavailable"),
        local_id.is_none().then_some("local_stt_unavailable"),
        (!decision).then_some("local_decision_unavailable"),
    ].into_iter().flatten().collect::<Vec<_>>();
    json!({
        "version": ambient_policy::SCHEMA_VERSION,
        "available": reason.is_none(),
        "mode": "silent_pilot",
        "audible": audible_available,
        "audible_route": if audible_available{local_id}else{None},
        "tinyasr": crate::ambient_tinyasr::capability(&e.data),
        "tts": local_tts::capability(&e.data),
        "audible_routes": if audible_available {[rnnt.map(|_|RNNT_ID),tinyasr.map(|_|crate::ambient_tinyasr::ID)].into_iter().flatten().collect::<Vec<_>>()}else{vec![]},
        "audible_tts": audible_available.then_some(local_tts::ID),
        "scope_bound_consent": true,
        "consent_scope": consent_scope(e),
        "audible_blockers": audible_blockers,
        "reason": reason,
        "local_decision_ready": decision,
        "stt_providers": routes,
        "vosk_lan_setup": true,
        "vosk_lan_endpoint": vosk_endpoint,
    })
}

/// Synchronize policy from actual hardware/activity and selected profile. Reads
/// metadata only; this does not subscribe or start any recognition.
pub(crate) fn refresh(e: &Engine, now: u64) {
    let (memory, dnd, night_pause, limits) = e.store.with(|s| {
        (
            !s.memory.off,
            s.dnd(),
            s.ambient.night_paused_at(now),
            s.ambient.limits(),
        )
    });
    let was_night = night_pause || e.store.is_night();
    let (talking, playing) = (e.talking(), e.player.playing());
    let stt_id = {
        let policy = e.ambient_policy.lock().unwrap();
        policy
            .grant
            .enabled
            .then(|| policy.grant.stt_provider.clone())
    };
    let ready = stt_id
        .as_deref()
        .is_some_and(|id| SttRoute::configured(e, id).is_some());
    let decision_ready =
        stt_id.is_some() && e.host.local_ambient_decision_available(DECISION_PLUGIN);
    let mut policy = e.ambient_policy.lock().unwrap();
    let route = e.store.active_route_scope();
    policy.manual_focus.synchronize(&route, Instant::now());
    policy.bind_active_route(route.0, route.2);
    if policy.facts.memory_enabled() != memory {
        policy.set_memory_enabled(memory);
    }
    policy.set_private_mode(e.is_private_mode());
    policy.set_muted(e.mic.is_muted());
    policy.silencers.dnd = dnd;
    policy.silencers.night_pause = was_night;
    policy.silencers.active_dialog = talking;
    policy
        .silencers
        .set_own_speech_playing(playing, ambient_policy::DEFAULT_ECHO_TAIL_MS, now);
    policy.silencers.in_call = crate::multiroom::house::on_call();
    policy.silencers.media_playing = e.music.playing() || e.music.alice_playing();
    policy.silencers.alarm_active = e.timers.is_ringing();
    policy.availability.stt_available = ready && e.mic.online();
    policy.availability.decision_plugin_available = decision_ready;
    policy.limits = limits;
    // 0 in generic settings means unlimited; the silent hardware pilot always
    // has a finite bound even when the owner has not chosen a smaller value.
    if policy.limits.stt_minutes_cap_today == 0.0 {
        policy.limits.stt_minutes_cap_today = PILOT_MINUTES_CAP;
    }
}

pub(crate) fn snapshot(e: &Engine) -> AmbientStatusSnapshot {
    let now = Engine::now_ms();
    refresh(e, now);
    let mut pilot = e.ambient_pilot.lock().unwrap();
    let mut policy = e.ambient_policy.lock().unwrap();
    let scope = consent_scope_locked(e, &policy);
    policy.bind_active_route(scope.profile.clone(), scope.route_generation);
    let mut status = pilot.status(&mut policy, Engine::now_ms());
    status.consent_scope = Some(scope);
    status.audible = status.grant_active && pilot.audible.is_some();
    status
}

pub(crate) async fn enable(e: &Arc<Engine>, request: EnableGrantRequest,
    expected_scope: AmbientConsentScope, expected_destination: &str,
    audible_tts: Option<&str>) -> Result<(), String> {
    // Validate affirmative grant before making even a metadata-only probe.
    let mut validation = ambient_policy::AmbientGrant::default();
    validation
        .enable(request.clone(), Engine::now_ms())
        .map_err(|why| format!("Разрешение не выдано: {why:?}"))?;
    // Refresh local metadata first. In particular, a rapid profile/engine
    // switch must revoke the old grant before admitting a new one.
    refresh(e, Engine::now_ms());
    let intent_generation = {
        let policy = e.ambient_policy.lock().unwrap();
        verify_consent_scope(&expected_scope, &consent_scope_locked(e, &policy))?;
        if policy.grant.is_active(Engine::now_ms()) {
            return Err("Сначала остановите действующее разрешение.".into());
        }
        if policy.manual_focus.active_at(Instant::now()) {
            return Err("Фокус активен. Завершите паузу перед новым разрешением.".into());
        }
        if e.is_private_mode() {
            return Err("Приватный режим активен. Фоновое разрешение не выдано.".into());
        }
        policy.generation()
    };
    if crate::ambient_tinyasr::maintenance_busy(){return Err("Идёт установка или офлайн-проверка локального пакета; дождитесь завершения.".into());}
    let route = SttRoute::configured(e, &request.stt_provider)
        .ok_or("Указанный локальный провайдер не настроен.")?;
    verify_destination(route, expected_destination)?;
    if !e.host.local_ambient_decision_available(DECISION_PLUGIN) {
        return Err("Не подключён локальный плагин решения.".into());
    }
    // Fail closed on a stale panel before even the optional route-only probe.
    {
        let policy = e.ambient_policy.lock().unwrap();
        verify_consent_scope(&expected_scope, &consent_scope_locked(e, &policy))?;
        if policy.generation() != intent_generation {
            return Err("Разрешение изменилось. Повторите подтверждение.".into());
        }
    }
    if let SttRoute::Vosk(address) = route
        && !tokio::time::timeout(Duration::from_secs(2), crate::ambient_vosk::probe(address))
            .await
            .unwrap_or(false)
    {
        return Err("Домашний Vosk не ответил при проверке. Аудио не отправлено.".into());
    }
    if let SttRoute::TinyAsr(id)=route && !crate::ambient_tinyasr::probe(e,id).await {
        return Err("TinyASR недоступен или недостаточно свободной памяти; аудио не отправлено.".into());
    }
    if SttRoute::configured(e, &request.stt_provider) != Some(route) {
        return Err("Провайдер изменился во время проверки. Повторите подтверждение.".into());
    }
    let audible = if let Some(id) = audible_tts {
        if id != local_tts::ID || !route.is_local() {
            return Err("Голосовое участие требует проверенного локального распознавания и локального голоса; LAN STT только для тихой проверки.".into());
        }
        let voice = local_tts::LocalVoice::configured(&e.data).ok_or("Локальный голос ещё не установлен или не прошёл офлайн-проверку.")?;
        let announcement = voice.render(local_tts::NOTICE).await.ok_or("Локальный голос не смог озвучить уведомление. Фон не включён.")?;
        let engine = e.clone();
        let announce_scope = expected_scope.clone();
        let spoken = tokio::task::spawn_blocking(move || engine.announce_ambient_enable(announcement, &announce_scope, intent_generation)).await.unwrap_or(false);
        if !spoken {
            return Err("Не удалось воспроизвести уведомление о фоне. Участие не включено.".into());
        }
        Some(voice)
    } else { None };
    let now = Engine::now_ms();
    refresh(e, now);
    let mut pilot = e.ambient_pilot.lock().unwrap();
    let date = e.store.now().date();
    let scope = {
        let mut policy = e.ambient_policy.lock().unwrap();
        verify_consent_scope(&expected_scope, &consent_scope_locked(e, &policy))?;
        let current_route = SttRoute::configured(e, &request.stt_provider)
            .ok_or("Маршрут распознавания больше не настроен.")?;
        verify_destination(current_route, expected_destination)?;
        if current_route != route || policy.generation() != intent_generation || crate::ambient_tinyasr::maintenance_busy() {
            return Err("Разрешение изменилось во время проверки. Повторите подтверждение.".into());
        }
        if policy.manual_focus.active_at(Instant::now()) {
            return Err("Фокус активен. Завершите паузу перед новым разрешением.".into());
        }
        if pilot.budget_date.is_some_and(|previous| date > previous) {
            policy.reset_day();
        }
        if policy.grant.is_active(now) {
            return Err("Сначала остановите действующее разрешение.".into());
        }
        if policy.status_snapshot(now).pause_reason == ambient_policy::PauseReason::BudgetExhausted
            || policy.enforce_budget_if_exhausted(now)
        {
            return Err("Дневной лимит локального распознавания исчерпан.".into());
        }
        policy
            .enable_grant(request, now)
            .map_err(|why| format!("Разрешение не выдано: {why:?}"))?;
        ConsentScope {
            grant_generation: policy.generation(),
            observed_audience: policy.audience,
        }
    };
    pilot.budget_date = Some(date);
    pilot.stop(e);
    pilot.scope = Some(scope);
    pilot.audible = audible;
    pilot.task = Some(e.rt.spawn(run(Arc::downgrade(e), scope, route)));
    Ok(())
}

async fn run(weak: Weak<Engine>, scope: ConsentScope, route: SttRoute) {
    let mut tick = tokio::time::interval(FRAME_TICK);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tick.tick().await;
        let Some(e) = weak.upgrade() else { return };
        refresh(&e, Engine::now_ms());
        let (segment, turn) = {
            let mut pilot = e.ambient_pilot.lock().unwrap();
            if pilot.scope != Some(scope) {
                return;
            }
            let date = e.store.now().date();
            let mut policy = e.ambient_policy.lock().unwrap();
            let now = Now::current();
            if pilot.budget_date.is_some_and(|previous| date > previous) {
                policy.reset_day();
                pilot.budget_date = Some(date);
            }
            let matches_route = SttRoute::configured(&e, &policy.grant.stt_provider) == Some(route);
            if policy.grant.enabled && !matches_route {
                policy.stop_and_revoke();
            }
            if !pilot.prepare(&e, &mut policy, scope, now) {
                if pilot.scope.is_none() {
                    return;
                }
                continue;
            }
            let turn = Turn {
                scope,
                generation: policy.generation(),
                pause_ms: policy.limits.pause_trigger_ms.clamp(250, 4000),
            };
            (pilot.poll(&e, turn, true).0, turn)
        };
        if let Some(segment) = segment {
            process_segment(&e, segment, turn, route).await;
        }
    }
}

fn current<T>(
    e: &Engine,
    turn: Turn,
    f: impl FnOnce(&mut Pilot, &mut AmbientPolicy, Now) -> T,
) -> Option<T> {
    refresh(e, Engine::now_ms());
    let mut pilot = e.ambient_pilot.lock().unwrap();
    let mut policy = e.ambient_policy.lock().unwrap();
    let now = Now::current();
    if !pilot.prepare(e, &mut policy, turn.scope, now) || policy.generation() != turn.generation {
        return None;
    }
    Some(f(&mut pilot, &mut policy, now))
}

async fn while_current<T>(
    e: &Engine,
    turn: Turn,
    cancel_on_speech: bool,
    call: impl Future<Output = T>,
) -> Option<T> {
    let mut tick = tokio::time::interval(FRAME_TICK);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    tokio::pin!(call);
    let check = || {
        current(e, turn, |pilot, _, _| {
            !pilot.poll(e, turn, false).1 || !cancel_on_speech
        }) == Some(true)
    };
    loop {
        tokio::select! {
            biased;
            _ = tick.tick() => {
                if !check() {
                    return None;
                }
            }
            result = &mut call => return check().then_some(result),
        }
    }
}

/// Check and charge an entire STT segment before handing it to the explicitly
/// selected route. An aborted recognition still consumed its allocation.
fn reserve_stt(e: &Engine, segment: &AudioSegment, turn: Turn, timing: SegmentTiming) -> bool {
    segment.reason == SegmentReason::Pause
        && current(e, turn, |pilot, policy, now| {
            if !policy.evaluate_gate(GateStage::SendStt, now.wall).allowed
                || now
                    .monotonic
                    .checked_duration_since(timing.started_at)
                    .is_none_or(|age| age >= window_duration(policy))
            {
                return false;
            }
            let minutes = segment.duration_ms() as f64 / 60_000.0;
            if policy.budget.stt_minutes_used_today + minutes >= policy.limits.stt_minutes_cap_today
            {
                // Mark exhaustion even if the remaining fraction cannot fit this segment.
                policy.block_for_budget();
                pilot.scope = None;
                pilot.detach(e);
                return false;
            }
            !policy.record_stt_usage(minutes, 0.0, now.wall)
        }) == Some(true)
}

struct EphemeralSegment {
    segment: AudioSegment,
    origin: Instant,
}

impl EphemeralSegment {
    fn timing(&self, pause_ms: u64) -> Option<SegmentTiming> {
        Some(SegmentTiming {
            started_at: self
                .origin
                .checked_add(Duration::from_millis(self.segment.start_ms))?,
            utterance_end: self.origin.checked_add(Duration::from_millis(
                self.segment
                    .end_ms
                    .saturating_sub(pause_ms)
                    .max(self.segment.start_ms),
            ))?,
        })
    }
}

impl Drop for EphemeralSegment {
    fn drop(&mut self) {
        self.segment.clear_and_zero();
    }
}

async fn process_segment(e: &Arc<Engine>, audio: EphemeralSegment, turn: Turn, route: SttRoute) {
    let Some(timing) = audio.timing(turn.pause_ms) else {
        return;
    };
    if !reserve_stt(e, &audio.segment, turn, timing) {
        return;
    }
    let text = tokio::time::timeout(
        Duration::from_millis(1500),
        while_current(e, turn, false, async {
            route
                .transcribe(e, &audio.segment.pcm)
                .await
                .map(EphemeralText)
        }),
    )
    .await
    .ok()
    .flatten()
    .flatten();
    drop(audio);
    let Some(text) = text else { return };
    let Some((request, sent_at)) = current(e, turn, |pilot, policy, now| {
        let speech_pending = pilot.poll(e, turn, false).1;
        pilot
            .decide_request(policy, turn, now, timing, text, speech_pending)
            .map(|request| (request, now))
    })
    .flatten() else {
        return;
    };
    let deadline = sent_at.monotonic + Duration::from_millis(request.0.remaining_ms);
    let result = tokio::time::timeout_at(
        deadline.into(),
        while_current(e, turn, true, async {
            // Do not hand a request to the process if it expired while waiting
            // to be polled, even when the grant is still otherwise valid.
            if Instant::now() >= deadline {
                return None;
            }
            Some(
                e.host
                    .call_local_ambient_decide(DECISION_PLUGIN, &request.0, sent_at.wall)
                    .await,
            )
        }),
    )
    .await
    .ok()
    .flatten()
    .flatten();
    if let Some(decision) = result {
        let audible = current(e, turn, |pilot, policy, now| {
            if pilot.poll(e, turn, false).1 { return None; }
            pilot.finish_decision(policy, turn, &request.0, decision, now, timing)
        }).flatten();
        drop(request);
        if let Some((voice, candidate)) = audible {
            let speech_deadline = timing.utterance_end + Duration::from_secs(4);
            let pcm = tokio::time::timeout_at(speech_deadline.into(),
                while_current(e, turn, true, voice.render(&candidate.line))).await.ok().flatten().flatten();
            if let Some(pcm) = pcm {
                // The engine rechecks the exact approved fact, revisions and
                // output lease before the first frame; never give it transcript.
                if current(e, turn, |pilot, _, _| {
                    if pilot.poll(e, turn, false).1 { return false; }
                    // Do not sample the device's own emitted phrase. This also
                    // destroys queued raw audio/text before opening the speaker.
                    pilot.detach(e);
                    true
                }) == Some(true) {
                    let engine = e.clone();
                    let _ = tokio::task::spawn_blocking(move || engine.play_ambient(candidate, pcm, speech_deadline)).await;
                }
            }
        }
    } else {
        let mut pilot = e.ambient_pilot.lock().unwrap();
        if pilot.scope == Some(turn.scope) && pilot.pending_decision.as_ref().is_some_and(|pending|
            pending.id == request.0.request_id && pending.generation == request.0.generation)
        {
            pilot.pending_decision = None;
        }
    }
}


#[cfg(test)]
#[path = "ambient_pilot_tests.rs"]
mod tests;
