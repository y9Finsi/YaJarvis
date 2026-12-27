// Display only known aggregate fields of the existing authenticated contracts.
// Never coerce null, strings or booleans to a numeric measurement.
function count(value) {
  return Number.isSafeInteger(value) && value >= 0 ? value : null;
}

function object(value) {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

function flag(value) {
  return typeof value === "boolean" ? value : null;
}

export function readInitialAudio(state) {
  const d = state?.initial_audio;
  if (!object(d)) return null;
  const last = object(d.last) ? d.last : null;
  return {
    activations: count(d.activations),
    aborted: count(d.aborted),
    totalFedMs: count(d.total_fed_ms),
    totalDroppedHoldMs: count(d.total_dropped_hold_ms),
    last: last ? {
      prerollMs: count(last.preroll_ms),
      prerollFedMs: count(last.preroll_fed_ms),
      holdMs: count(last.hold_ms),
      fedMs: count(last.fed_ms),
      droppedPrerollMs: count(last.dropped_preroll_ms),
      droppedHoldMs: count(last.dropped_hold_ms),
      aborted: flag(last.aborted),
      hasWakeReply: flag(last.has_wake_reply),
    } : null,
  };
}

export function readVqeStatus(value) {
  // The endpoint serializes its default struct on unavailable hardware.
  // Even an available status without captured blocks is not a measurement.
  if (!object(value) || value.available !== true) return null;
  const frames = count(value.frames);
  const measured = frames !== null && frames > 0;
  return {
    frames: measured ? frames : null,
    xruns: measured ? count(value.xruns) : null,
    reopens: measured ? count(value.reopens) : null,
    fallbackRaw: flag(value.fallback_raw),
    degraded: flag(value.degraded),
    refActive: measured ? flag(value.ref_active) : null,
  };
}

export function measurement(value, unit = "") {
  const n = count(value);
  return n === null ? "Нет измерения" : n.toLocaleString("ru-RU") + (unit ? " " + unit : "");
}

const VOICE_STAGES = [
  ["vqe_input", "Вход Джарвиса (VQE)"],
  ["global_gain_output", "После общего усиления"],
  ["aec_output", "После обработки эха (AEC)"],
  ["provider_input", "Перед голосовым провайдером"],
];

function amplitude(value) {
  return typeof value === "number" && Number.isFinite(value) &&
    value >= 0 && value <= 32768 ? value : null;
}

function readVoiceStage(value) {
  const samples = count(value?.samples);
  if (samples === null || samples === 0) return null;
  const near = count(value.near_clip_samples);
  const peak = count(value.peak);
  return {
    samples,
    peak: peak !== null && peak <= 32768 ? peak : null,
    rms: amplitude(value.rms),
    nearClipSamples: near !== null && near <= samples ? near : null,
  };
}

// The hardware endpoint contains other status fields. Only allowlisted
// foreground voice aggregates reach the view; never copy the whole response.
export function readVoiceInput(hardware) {
  const voice = hardware?.voice_input;
  if (!object(voice) || voice.scope !== "foreground_listening_only") return null;
  const stages = VOICE_STAGES.map(([key, label]) => ({
    key, label, level: readVoiceStage(voice[key]),
  }));
  return {
    sampling: flag(voice.sampling),
    gainDb: Number.isSafeInteger(voice.global_gain_db) ? voice.global_gain_db : null,
    boostDb: Number.isSafeInteger(voice.ai_boost_db) ? voice.ai_boost_db : null,
    stages,
    measured: stages.some((stage) => stage.level !== null),
  };
}

export function amplitudeMeasurement(value) {
  const n = amplitude(value);
  return n === null ? "Нет измерения" : n.toLocaleString("ru-RU", {maximumFractionDigits: 1});
}

export function gainMeasurement(value) {
  return Number.isSafeInteger(value) ? value.toLocaleString("ru-RU") + " дБ" : "Нет измерения";
}


const CALIBRATION_MAX_TTL_MS = 90_000;
const CALIBRATION_STATES = ["armed", "sampling", "ready"];

export function readCalibrationCapability(hardware) {
  const cap = hardware?.voice_calibration;
  if (!object(cap) || !["1.0", "2.0"].includes(cap.version) ||
      typeof cap.available !== "boolean" || typeof cap.can_arm !== "boolean") return null;
  const ttlMs = count(cap.ttl_ms);
  if (!ttlMs || ttlMs > CALIBRATION_MAX_TTL_MS) return null;
  const scope = cap.version === "2.0" ? readCalibrationConsentScope(cap.consent_scope) : null;
  const idleReported = cap.available && cap.can_arm;
  return { version: cap.version, available: cap.available, idleReported,
    canArm: idleReported && scope !== null, ttlMs, scope };
}

function readCalibrationConsentScope(value) {
  if (!object(value) || count(value.route_generation) === null ||
      !Number.isSafeInteger(value.gain_db) || !Number.isSafeInteger(value.boost_db) ||
      !Number.isSafeInteger(value.consent_epoch) || value.consent_epoch <= 0) return null;
  return { route_generation: value.route_generation, gain_db: value.gain_db, boost_db: value.boost_db,
    consent_epoch: value.consent_epoch };
}

export function readCalibrationState(voice) {
  if (!object(voice) || voice.scope !== "foreground_listening_only" ||
      !CALIBRATION_STATES.includes(voice.state)) return null;
  const remaining = count(voice.remaining_ms);
  // A malformed duration is unknown, not zero. Retain the ability to revoke
  // a recognized active state without inventing its expiry.
  if (remaining === 0) return null;
  return {
    state: voice.state,
    remainingMs: remaining !== null && remaining <= CALIBRATION_MAX_TTL_MS ? remaining : null,
  };
}

export function readSpeechHardware(hardware) {
  const capability = readCalibrationCapability(hardware);
  const state = capability ? readCalibrationState(hardware?.voice_input) : null;
  // On a versioned core, do not treat expired/invalid one-shot data as the
  // previous passive foreground contract. Older cores still render as before.
  const oneShotStateKnown = object(hardware?.voice_input) && Object.hasOwn(hardware.voice_input, "state");
  const voice = ((capability || oneShotStateKnown || object(hardware?.voice_calibration)) && !state || state?.remainingMs === null)
    ? null : readVoiceInput(hardware);
  return { capability, state, voice };
}

export function readCalibrationAction(response) {
  if (response?.ok !== true || !Object.hasOwn(response, "voice_input")) return null;
  if (response.voice_input === null) return { state: null, voice: null, cleared: true };
  const state = readCalibrationState(response.voice_input);
  return state ? {state, voice: state.remainingMs === null ? null : readVoiceInput(response), cleared: false} : null;
}

export function calibrationErrorMessage(status, clearing) {
  if (!clearing && status === 403) return "Измерение доступно только из домашней сети.";
  if (!clearing && status === 409) return "Сейчас измерение нельзя начать. Обновите статус.";
  if (!clearing && status === 400) return "Разрешение не подтверждено. Обновите статус.";
  return clearing
    ? "Не удалось подтвердить очистку измерения. Обновите статус или повторите очистку."
    : "Не удалось подтвердить запуск измерения. Обновите статус перед повторной попыткой.";
}

// Observe the active route on the existing journal/store. Its process-local
// generation distinguishes A → B → A even if the intermediate poll was missed.
function observedCalibrationRoute(state) {
  const active = typeof state?.active === "string" ? state.active : null;
  const profileEngine = state?.profiles?.find(profile => profile.id === active)?.engine ?? null;
  const caps = state?.capabilities;
  const ambient = caps?.ambient?.version === "1.0"
    ? (state?.ambient && Object.hasOwn(state.ambient, "consent_scope")
      ? state.ambient.consent_scope : caps.ambient.consent_scope) : null;
  const focus = caps?.manual_focus?.version === "1.0" ? state?.manual_focus : null;
  const proactiveGeneration = caps?.proactive_events?.version === "1.0" ? state?.proactive_events?.audio_scope?.route_generation : null;
  // Journal route snapshots include the live engine even when the profile
  // list has not yet been reloaded after an edit in another tab.
  const scopedEngine = scope => scope?.profile === active && typeof scope.engine === "string" ? scope.engine : null;
  const engine = scopedEngine(ambient) ?? scopedEngine(focus) ?? profileEngine;
  const matchesRoute = scope => !scope || (scope.profile == null || scope.profile === active) &&
    (scope.engine == null || scope.engine === engine);
  const routeGeneration = !matchesRoute(ambient) || !matchesRoute(focus)
    ? null : count(ambient?.route_generation) ?? count(focus?.route_generation) ?? count(proactiveGeneration);
  return { active, engine, routeGeneration, gain: state?.settings?.mic_gain_db ?? null,
    boost: state?.settings?.mic_boost_db ?? null, muted: state?.speaker?.muted === true,
    private: caps?.private_mode?.version === "1.0" && state?.private_mode?.active === true };
}

export function calibrationScope(state) {
  return JSON.stringify(observedCalibrationRoute(state));
}

// Retain only the scope from the existing diagnostic state GET, never the
// raw profile or hardware response. The journal does not publish gain changes.
export function readCalibrationPanelScope(state) {
  const scope = observedCalibrationRoute(state);
  const profileEngine = state?.profiles?.find(profile => profile.id === scope.active)?.engine;
  if (!scope.active || !scope.engine || profileEngine !== scope.engine || scope.routeGeneration === null ||
      !Number.isSafeInteger(scope.gain) || !Number.isSafeInteger(scope.boost)) return null;
  return scope;
}

// Hardware's exact idle scope must agree with the new state GET and the live
// journal identity. Gain changes need a new manual GET, not a page reload.
export function calibrationConsentMatches(capability, state, panelScope) {
  if (!capability?.canArm || capability.version !== "2.0" || !panelScope) return false;
  const scope = capability.scope;
  const current = observedCalibrationRoute(state);
  return Boolean(scope && current.active && current.engine &&
    !current.muted && !current.private && !panelScope.muted && !panelScope.private &&
    panelScope.active === current.active && panelScope.engine === current.engine &&
    panelScope.routeGeneration === current.routeGeneration &&
    scope.route_generation === panelScope.routeGeneration &&
    scope.gain_db === panelScope.gain && scope.boost_db === panelScope.boost);
}
