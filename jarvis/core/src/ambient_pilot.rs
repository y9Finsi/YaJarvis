//! Opt-in silent ambient pilot. The only speech recognizer here is on-device RNNT.
//! No cloud fallback, audible output, tool calls, shared history, or retained transcript.
use crate::{
    ambient_audio::{AudioSegment, MicFrameSource, ResetReason, SegmentReason},
    ambient_policy::{
        self, AllowedContext, AmbientStatusSnapshot, Audience, Decision, DecisionRequest,
        EnableGrantRequest, GateStage, SpeakerConfidence,
    },
    engine::Engine,
};
use serde_json::{Value, json};
use std::{future::Future, sync::{Arc, Weak}, time::Duration};

const RNNT_ID: &str = "local_rnnt";
const VOSK_ID: &str = "vosk_lan";

#[derive(Clone, Copy, PartialEq, Eq)]
enum SttRoute {
    Rnnt,
    Vosk(std::net::SocketAddrV4),
}

impl SttRoute {
    fn configured(e: &Engine, id: &str) -> Option<Self> {
        match id {
            RNNT_ID if crate::rnnt::available() => Some(Self::Rnnt),
            VOSK_ID => e.store.with(|s| crate::ambient_vosk::endpoint(&s.ambient.vosk_lan_endpoint)).map(Self::Vosk),
            _ => None,
        }
    }

    async fn transcribe(self, e: &Engine, pcm: &[i16]) -> Option<String> {
        match self {
            Self::Rnnt => crate::rnnt::recognize(&e.data, pcm).await,
            Self::Vosk(address) => crate::ambient_vosk::recognize(address, pcm).await,
        }
    }
}
const DECISION_PLUGIN: &str = "jarvis-brain-ext";
const PILOT_MINUTES_CAP: f64 = 10.0;
const FRAME_TICK: Duration = Duration::from_millis(20);

#[derive(Default)]
pub(crate) struct Pilot {
    task: Option<tokio::task::JoinHandle<()>>,
    budget_date: Option<jiff::civil::Date>,
    source: Option<MicFrameSource>,
}

impl Pilot {
    pub(crate) fn detach(&mut self, e: &Engine) {
        let audio = e.ambient_audio.lock().unwrap();
        if let Some(source) = self.source.take() {
            audio.detach_mic(&e.mic, source);
        }
        audio.stop();
    }

    pub(crate) fn stop(&mut self, e: &Engine) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
        self.detach(e);
    }

    fn poll(&mut self, e: &Engine, generation: u64, pause_ms: u64) -> (Option<AudioSegment>, bool) {
        let policy = e.ambient_policy.lock().unwrap();
        if policy.generation() != generation
            || !policy.evaluate_gate(GateStage::Capture, Engine::now_ms()).allowed
        {
            return (None, false);
        }
        let audio = e.ambient_audio.lock().unwrap();
        let source = self.source.get_or_insert_with(|| {
            let mut cfg = audio.config();
            cfg.pause_trigger_ms = pause_ms.clamp(250, 4000);
            cfg.max_segment_ms = 9_000; // RNNT max input is 10 seconds.
            audio.update_config(cfg);
            audio.set_muted(false);
            audio.set_enabled(true);
            audio.attach_mic(&e.mic)
        });
        audio.poll_mic(&e.mic, source);
        let segment = audio.pop_segment();
        let onset = audio.counters().active_samples != 0;
        (segment, onset)
    }
}

impl Drop for Pilot {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

pub fn capability(e: &Engine) -> Value {
    let vosk_endpoint = e.store.with(|s| {
        crate::ambient_vosk::endpoint(&s.ambient.vosk_lan_endpoint).map(|p| p.to_string())
    });
    let rnnt = SttRoute::configured(e, RNNT_ID);
    let vosk = SttRoute::configured(e, VOSK_ID);
    let decision = e.host.local_ambient_decision_available(DECISION_PLUGIN);
    let mut routes = vec![];
    if rnnt.is_some() {
        routes.push(json!({"id":RNNT_ID,"name":"Локальное распознавание RNNT","destination":"на колонке"}));
    }
    if let Some(SttRoute::Vosk(address)) = vosk {
        routes.push(json!({"id":VOSK_ID,"name":"Домашний Vosk (без TLS)","destination":format!("локальный Vosk {address}; PCM передаётся по домашней сети без шифрования")}));
    }
    let reason = if routes.is_empty() {
        Some("Нет RNNT на устройстве или настроенного домашнего Vosk. Запасной облачный маршрут не используется.")
    } else if !decision {
        Some("Для проверки без озвучки включите локальный плагин Jarvis Brain Ext.")
    } else {
        None
    };
    json!({
        "version": ambient_policy::SCHEMA_VERSION,
        "available": reason.is_none(),
        "mode": "silent_pilot",
        "audible": false,
        "reason": reason,
        "stt_providers": routes,
        "vosk_lan_setup": true,
        "vosk_lan_endpoint": vosk_endpoint,
    })
}

/// Synchronize policy from actual hardware/activity and selected profile. Reads
/// metadata only; this does not subscribe or start any recognition.
pub(crate) fn refresh(e: &Engine, now: u64) {
    let (active, memory, dnd, night_pause, limits) = e.store.with(|s| {
        (s.active_profile().id, !s.memory.off, s.dnd(), s.ambient.night_paused_at(now),
         s.ambient.limits())
    });
    let was_night = night_pause || e.store.is_night();
    let (talking, playing) = (e.talking(), e.player.playing());
    let stt_id = {
        let policy = e.ambient_policy.lock().unwrap();
        policy.grant.enabled.then(|| policy.grant.stt_provider.clone())
    };
    let ready = stt_id.as_deref().is_some_and(|id| SttRoute::configured(e, id).is_some());
    let decision_ready = stt_id.is_some() && e.host.local_ambient_decision_available(DECISION_PLUGIN);
    let mut policy = e.ambient_policy.lock().unwrap();
    if policy.active_profile != active {
        policy.stop_and_revoke();
        policy.set_profile(active);
    }
    if policy.facts.memory_enabled() != memory {
        policy.set_memory_enabled(memory);
    }
    policy.set_private_mode(e.is_private_mode());
    policy.set_muted(e.mic.is_muted());
    policy.silencers.dnd = dnd;
    policy.silencers.night_pause = was_night;
    policy.silencers.active_dialog = talking;
    policy.silencers.set_own_speech_playing(playing, ambient_policy::DEFAULT_ECHO_TAIL_MS, now);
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
    e.ambient_policy.lock().unwrap().status_snapshot(now)
}

pub(crate) async fn enable(e: &Arc<Engine>, request: EnableGrantRequest) -> Result<(), String> {
    // Validate affirmative grant before making even a metadata-only probe.
    let mut validation = ambient_policy::AmbientGrant::default();
    validation.enable(request.clone(), Engine::now_ms())
        .map_err(|why| format!("Разрешение не выдано: {why:?}"))?;
    let intent_generation = e.ambient_policy.lock().unwrap().generation();
    let route = SttRoute::configured(e, &request.stt_provider)
        .ok_or("Указанный локальный провайдер не настроен.")?;
    if !e.host.local_ambient_decision_available(DECISION_PLUGIN) {
        return Err("Не подключён локальный плагин решения.".into());
    }
    if let SttRoute::Vosk(address) = route
        && !tokio::time::timeout(Duration::from_secs(2), crate::ambient_vosk::probe(address)).await.unwrap_or(false)
    {
        return Err("Домашний Vosk не ответил при проверке. Аудио не отправлено.".into());
    }
    if SttRoute::configured(e, &request.stt_provider) != Some(route) {
        return Err("Провайдер изменился во время проверки. Повторите подтверждение.".into());
    }
    let now = Engine::now_ms();
    refresh(e, now);
    let mut pilot = e.ambient_pilot.lock().unwrap();
    let date = e.store.now().date();
    {
        let mut policy = e.ambient_policy.lock().unwrap();
        if policy.generation() != intent_generation {
            return Err("Разрешение изменилось во время проверки. Повторите подтверждение.".into());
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
        policy.enable_grant(request, now)
            .map_err(|why| format!("Разрешение не выдано: {why:?}"))?;
    }
    pilot.budget_date = Some(date);
    pilot.stop(e);
    pilot.task = Some(e.rt.spawn(run(Arc::downgrade(e), route)));
    Ok(())
}

async fn run(weak: Weak<Engine>, route: SttRoute) {
    let mut tick = tokio::time::interval(FRAME_TICK);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tick.tick().await;
        let Some(e) = weak.upgrade() else { return };
        let now = Engine::now_ms();
        refresh(&e, now);
        let (active, allowed, generation, pause_ms) = {
            let mut pilot = e.ambient_pilot.lock().unwrap();
            let date = e.store.now().date();
            let mut policy = e.ambient_policy.lock().unwrap();
            if pilot.budget_date.is_some_and(|previous| date > previous) {
                policy.reset_day();
                pilot.budget_date = Some(date);
            }
            let matches_route = SttRoute::configured(&e, &policy.grant.stt_provider) == Some(route);
            if policy.grant.enabled && !matches_route {
                policy.stop_and_revoke();
            }
            (policy.grant.is_active(now),
             policy.evaluate_gate(GateStage::Capture, now).allowed &&
                 policy.availability.decision_plugin_available && !policy.select_candidates(now).is_empty(),
             policy.generation(), policy.limits.pause_trigger_ms)
        };
        if !allowed {
            e.ambient_pilot.lock().unwrap().detach(&e);
        }
        if !active {
            return;
        }
        if !allowed {
            continue;
        }
        let (mut segment, _) = e.ambient_pilot.lock().unwrap().poll(&e, generation, pause_ms);
        if let Some(segment) = segment.take() {
            process_segment(&e, segment, generation, pause_ms, route).await;
        }
    }
}

fn gate(e: &Engine, stage: GateStage, generation: u64) -> bool {
    let now = Engine::now_ms();
    refresh(e, now);
    let policy = e.ambient_policy.lock().unwrap();
    policy.generation() == generation && policy.evaluate_gate(stage, now).allowed
}

async fn while_current<T>(
    e: &Engine, generation: u64, pause_ms: u64, stage: GateStage, call: impl Future<Output = T>,
) -> Option<T> {
    let mut tick = tokio::time::interval(FRAME_TICK);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    tokio::pin!(call);
    loop {
        tokio::select! {
            biased;
            _ = tick.tick() => {
                if !gate(e, stage, generation) {
                    return None;
                }
                let (segment, onset) = e.ambient_pilot.lock().unwrap().poll(e, generation, pause_ms);
                if onset || segment.is_some() {
                    e.ambient_audio.lock().unwrap().reset(ResetReason::Manual);
                    return None;
                }
            }
            result = &mut call => return gate(e, stage, generation).then_some(result),
        }
    }
}

/// Check and charge an entire STT segment before handing it to RNNT. An
/// aborted recognition still consumed its allocation. A too-large segment does
/// not fall through to any other route.
fn reserve_stt(e: &Engine, segment: &AudioSegment, generation: u64) -> bool {
    if segment.reason != SegmentReason::Pause || !gate(e, GateStage::SendStt, generation) {
        return false;
    }
    let now = Engine::now_ms();
    let mut policy = e.ambient_policy.lock().unwrap();
    if generation != policy.generation() || !policy.evaluate_gate(GateStage::SendStt, now).allowed {
        return false;
    }
    let minutes = segment.duration_ms() as f64 / 60_000.0;
    if policy.budget.stt_minutes_used_today + minutes >= policy.limits.stt_minutes_cap_today {
        // Mark exhaustion even if the remaining fraction cannot fit this segment.
        policy.block_for_budget();
        return false;
    }
    !policy.record_stt_usage(minutes, 0.0, now)
}

struct EphemeralSegment(AudioSegment);
impl Drop for EphemeralSegment {
    fn drop(&mut self) {
        self.0.clear_and_zero();
    }
}

async fn process_segment(e: &Engine, segment: AudioSegment, generation: u64, pause_ms: u64, route: SttRoute) {
    let end = Engine::now_ms().saturating_sub(pause_ms);
    let audio = EphemeralSegment(segment);
    if !reserve_stt(e, &audio.0, generation) {
        return;
    }
    let text = tokio::time::timeout(
        Duration::from_millis(1500),
        while_current(e, generation, pause_ms, GateStage::SendStt,
            route.transcribe(e, &audio.0.pcm)),
    ).await.ok().flatten().flatten();
    drop(audio);
    let Some(text) = text else { return };
    let now = Engine::now_ms();
    if !gate(e, GateStage::BuildContext, generation) {
        return;
    }
    let request = {
        let mut policy = e.ambient_policy.lock().unwrap();
        if policy.generation() != generation || !policy.evaluate_gate(GateStage::BuildContext, now).allowed {
            return;
        }
        let remaining_ms = end.saturating_add(policy.limits.candidate_ttl_ms).saturating_sub(now)
            .min(policy.limits.decision_timeout_ms).min(4000);
        // Speaker identity is not room occupancy. The pilot offers *only* public
        // candidates even if any voice plugin reported a recognized owner.
        let candidates = policy.facts.select_candidates(
            &policy.active_profile, Audience::Unknown, now, policy.limits.topic_cooldown_seconds,
        );
        if remaining_ms == 0 || candidates.is_empty() || policy.record_decision_call(0.0, now) {
            return;
        }
        DecisionRequest {
            schema_version: ambient_policy::SCHEMA_VERSION.into(),
            request_id: format!("amb-{}", crate::settings::rand_hex(8)),
            generation,
            remaining_ms,
            audience: Audience::Unknown,
            allowed_context: AllowedContext {
                window_seconds: policy.limits.window_seconds.clamp(1, 60),
                recent_text: text.chars().take(2_000).collect(),
                pause_ms,
                speaker_confidence: SpeakerConfidence::UnknownGroup,
            },
            candidates,
        }
    };
    drop(text);
    let result = while_current(e, generation, pause_ms, GateStage::BuildContext,
        e.host.call_local_ambient_decide(DECISION_PLUGIN, &request, now),
    ).await;
    if let Some(decision) = result {
        let mut policy = e.ambient_policy.lock().unwrap();
        let now = Engine::now_ms();
        if policy.generation() != generation || !policy.evaluate_gate(GateStage::BuildContext, now).allowed {
            return;
        }
        if decision.accepted && decision.decision == Decision::Comment
            && let Some(candidate) = request.candidates.iter().find(|c| Some(&c.id) == decision.candidate_id.as_ref())
        {
            policy.budget.would_comment_today = policy.budget.would_comment_today.saturating_add(1);
            policy.facts.mark_topic_used(&candidate.topic, now);
        } else {
            policy.budget.skipped_today = policy.budget.skipped_today.saturating_add(1);
        }
    }
}
