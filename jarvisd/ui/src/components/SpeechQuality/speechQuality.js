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
