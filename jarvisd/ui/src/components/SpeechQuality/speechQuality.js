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
  if (!object(cap) || cap.version !== "1.0" ||
      typeof cap.available !== "boolean" || typeof cap.can_arm !== "boolean") return null;
  const ttlMs = count(cap.ttl_ms);
  if (!ttlMs || ttlMs > CALIBRATION_MAX_TTL_MS) return null;
  return { available: cap.available, canArm: cap.available && cap.can_arm, ttlMs };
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
  const state = readCalibrationState(hardware?.voice_input);
  // On a versioned core, do not treat expired/invalid one-shot data as the
  // previous passive foreground contract. Older cores still render as before.
  const oneShotStateKnown = object(hardware?.voice_input) && Object.hasOwn(hardware.voice_input, "state");
  const voice = ((capability || oneShotStateKnown) && !state || state?.remainingMs === null)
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
