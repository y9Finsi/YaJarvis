import { writable } from "svelte/store";
import { dirty } from "#helpers/core.js";
import { QUESTION, hasDrafts } from "#helpers/drafts.js";

export const VIEW_KEY = "yajarvis.ui.view";
export const MODEL_KEY = "yajarvis.quasar.model";

// Official Station Lite (1st gen, YNDX-00025) colors from bridge/cmd/quasar-web/static/model-studio.js (MIT).
export const LITE_COLORS = [
  { id: "purple", label: "Фиолетовый", hex: "#6a3fe6" },
  { id: "yellow", label: "Жёлтый", hex: "#f0c43a" },
  { id: "green", label: "Зелёный", hex: "#59b96d" },
  { id: "pink", label: "Розовый", hex: "#ec2c7c" },
  { id: "red", label: "Красный", hex: "#d9473f" },
  { id: "beige", label: "Бежевый", hex: "#d8c6ab" },
];

const DEFAULT_MODEL = { color: "purple", autoRotate: false, fallbackOnly: false };

function readStoredView() {
  if (typeof window === "undefined") return "stock";
  try {
    const v = localStorage.getItem(VIEW_KEY);
    return v === "quasar" ? "quasar" : "stock";
  } catch {
    return "stock";
  }
}

function readStoredModel() {
  if (typeof window === "undefined") return { ...DEFAULT_MODEL };
  try {
    const parsed = JSON.parse(localStorage.getItem(MODEL_KEY) || "null");
    if (!parsed || typeof parsed !== "object") return { ...DEFAULT_MODEL };
    const color = LITE_COLORS.some((c) => c.id === parsed.color) ? parsed.color : DEFAULT_MODEL.color;
    return {
      color,
      autoRotate: Boolean(parsed.autoRotate),
      fallbackOnly: Boolean(parsed.fallbackOnly),
    };
  } catch {
    return { ...DEFAULT_MODEL };
  }
}

export const uiView = writable(readStoredView());
export const quasarModel = writable(readStoredModel());
export const quasarReturn = writable(null);
export const quasarResetSeq = writable(0);

// URL override (?view=stock or ?view=quasar) for direct safe recovery to stock panel.
export function applyInitialViewFromUrl() {
  if (typeof window === "undefined") return;
  try {
    const params = new URLSearchParams(window.location.search);
    const param = params.get("view");
    if (param === "stock" || param === "quasar") {
      try { localStorage.setItem(VIEW_KEY, param); } catch {}
      uiView.set(param);
    }
  } catch { /* ignore malformed URL */ }
}

export function setUiView(next, { force = false } = {}) {
  const mode = next === "quasar" ? "quasar" : "stock";
  let current = "stock";
  uiView.subscribe((v) => { current = v; })();
  if (mode === current && !force) return true;
  if (!force && (dirty || hasDrafts()) && !confirm(QUESTION)) return false;
  try {
    localStorage.setItem(VIEW_KEY, mode);
  } catch { /* works for current session even without localStorage */ }
  uiView.set(mode);
  return true;
}

export function updateModelPrefs(patch) {
  quasarModel.update((prev) => {
    const next = { ...prev, ...patch };
    if (!LITE_COLORS.some((c) => c.id === next.color)) next.color = DEFAULT_MODEL.color;
    try { localStorage.setItem(MODEL_KEY, JSON.stringify(next)); } catch {}
    return next;
  });
}

export function requestModelReset() {
  quasarResetSeq.update((n) => n + 1);
}

export function saveQuasarReturn(info) {
  quasarReturn.set(info ? { ...info, ts: Date.now() } : null);
}

export function clearQuasarReturn() {
  quasarReturn.set(null);
}
