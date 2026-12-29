import { writable } from "svelte/store";
import { api, esc } from "#helpers/core.js";

export let S = null;
export let journal = [];
export let journalHasMore = false;

let stateRevision = 0;
let reloadRequest = 0;
let reloadApplied = 0;
let journalRequest = 0;
let journalApplied = 0;

export const speaker = writable(null);
export const access = writable({ status: "loading" });
export const routeRequests = writable(0);

export function showGate(setup) {
  access.set({ status: "gate", setup: Boolean(setup) });
}

export function refreshRoute() {
  routeRequests.update((revision) => revision + 1);
}

export async function reload(signal) {
  const request = ++reloadRequest;
  const state = await api("GET", "/api/state", undefined, { signal });
  if (request < reloadApplied) return;
  reloadApplied = request;
  state.live_voices ||= [];
  state.prompts ||= [];
  state.profiles ||= [];
  state.wake_profiles ||= [];
  state.security ||= [];
  state.gemini_models ||= [];
  state.backend_models ||= [];
  state.voice_groups ||= [];
  state.gemini_voice_groups ||= [];
  state.chatgpt_voice_groups ||= [];
  state.grok_voice_groups ||= [];
  state.chatgpt ||= {};
  state.sys ||= {};
  stateRevision++;
  S = state;
  speaker.set(state);
}

/** Ядро колонки обновилось, а вкладка открыта со старым. Перезагружает её App, когда нет несохранённых правок. */
export let coreUpdated = false;

// PUT Vosk setup returns the new capability and redacted status together.
// Publish them immediately; a stale GET begun before changing the destination
// must never restore the old route or present stale informed-consent text.
export function acceptAmbientSetupState(result) {
  if (!S || result?.ok !== true || result?.capability?.version !== "1.0" ||
      result.capability.vosk_lan_setup !== true || !result.ambient) return false;
  reloadApplied = ++reloadRequest;
  stateRevision++;
  S.capabilities = { ...S.capabilities, ambient: result.capability };
  S.ambient = result.ambient;
  speaker.set({ ...S });
  return true;
}

export function acceptProactiveEvents(result) {
  if (!S || result?.ok !== true || S.capabilities?.proactive_events?.version !== "1.0" ||
      typeof result.proactive_events?.enabled !== "boolean") return false;
  reloadApplied = ++reloadRequest;
  stateRevision++;
  S.proactive_events = result.proactive_events;
  speaker.set({ ...S });
  return true;
}

// A focus transition revokes existing grants. Publish all three snapshots
// together and ignore a journal/state request that started before the result.
export function acceptManualFocusState(result) {
  if (!S || result?.ok !== true || S.capabilities?.manual_focus?.version !== "1.0" ||
      typeof result.manual_focus?.active !== "boolean" ||
      typeof result.ambient?.grant_active !== "boolean" ||
      typeof result.proactive_events?.enabled !== "boolean") return false;
  reloadApplied = ++reloadRequest;
  stateRevision++;
  S.manual_focus = result.manual_focus;
  S.ambient = result.ambient;
  S.proactive_events = result.proactive_events;
  speaker.set({ ...S });
  return true;
}

export async function readJournal(signal) {
  const revision = stateRevision;
  const request = ++journalRequest;
  const data = await api("GET", "/api/journal", undefined, { signal });
  // An older poll must not replace newly confirmed stop/status or a new login's state.
  if (revision !== stateRevision || request < journalApplied) return true;
  journalApplied = request;
  coreUpdated = !!(data.version && S.version && data.version !== S.version);
  journal = data.items || [];
  journalHasMore = !!data.has_more;
  let changed = false;
  S.speaker.mic = data.mic;
  // Mute alone must invalidate prepared/active calibration in subscribers.
  if (typeof data.muted === "boolean" && data.muted !== S.speaker.muted) {
    S.speaker.muted = data.muted;
    changed = true;
  }
  S.speaker.mic_why = data.mic_why || "";
  S.speaker.talking = data.talking;
  S.speaker.phase = data.phase || "";
  if (data.volume >= 0) S.speaker.volume = data.volume;
  if (data.volume_pct >= 0) S.speaker.volume_pct = data.volume_pct;
  if ((data.last_profile || null) !== (S.last_profile || null)) {
    S.last_profile = data.last_profile || null;
    changed = true;
  }
  // System cards subscribe to speaker rather than the journal itself. Publish
  // updated telemetry even when profiles and ambient status stay unchanged.
  const sys = data.sys || {};
  if (JSON.stringify(sys) !== JSON.stringify(S.sys)) {
    S.sys = sys;
    changed = true;
  }
  if (data.active && S.active !== data.active) {
    S.active = data.active;
    changed = true;
  }
  // Existing authenticated journal poll supplies only redacted mode snapshots.
  // Older cores omit them; no second timer or read request is added.
  for (const key of ["ambient", "private_mode", "proactive_events", "manual_focus"]) {
    if (S.capabilities?.[key]?.version !== "1.0") continue;
    const snapshot = data[key];
    if (snapshot && typeof snapshot === "object" && !Array.isArray(snapshot) &&
        JSON.stringify(snapshot) !== JSON.stringify(S[key])) {
      S[key] = snapshot;
      changed = true;
    }
  }
  if (typeof data.commitments_panel_allowed === "boolean" && data.commitments_panel_allowed !== S.commitments_panel_allowed) {
    S.commitments_panel_allowed = data.commitments_panel_allowed;
    changed = true;
  }
  const commitmentCap = data.commitments_capability;
  if (S.capabilities?.commitments?.version === "1.0" && commitmentCap?.version === "1.0" &&
      typeof commitmentCap.available === "boolean" &&
      JSON.stringify(commitmentCap) !== JSON.stringify(S.capabilities.commitments)) {
    S.capabilities = { ...S.capabilities, commitments: commitmentCap };
    changed = true;
  }
  if (changed) speaker.set({ ...S });
  return true;
}

export function profileWakeWords(profile) {
  if (!profile) return [];
  const raw = Array.isArray(profile.wake_words)
    ? profile.wake_words
    : (profile.wake_word ? [profile.wake_word] : []);
  const clean = [];
  for (const item of raw) {
    const trimmed = typeof item === "string" ? item.trim() : "";
    if (trimmed && !clean.includes(trimmed)) clean.push(trimmed);
  }
  return clean;
}

export function wakeWordPhrase(wakeWord, state = S) {
  if (!wakeWord) return "";
  if (wakeWord === "jarvis") return "Джарвис";
  if (wakeWord === "alice") return "Алиса";
  if (wakeWord === "yandex") return "Яндекс";
  if (wakeWord.startsWith("profile:")) {
    const id = wakeWord.slice("profile:".length);
    return (state?.wake_profiles || []).find((w) => w.id === id)?.phrase || "своё слово";
  }
  return wakeWord;
}

// Что сейчас делает колонка: вид кольца, заголовок, пояснение и точная причина состояния.
export function speakerState() {
  const sp = S.speaker, word = S.settings.wake_word || "Джарвис";
  if (sp.muted) return { ring: "mute", reason: "muted", title: "Микрофон выключен", text: "Чтобы снова говорить, включите микрофон на колонке" };
  if (sp.talking) return { ring: "talk", reason: "talking", title: "Идёт разговор", text: "Говорите — пока разговор открыт, звать по имени не нужно" };
  if (!sp.mic) return { ring: "off", reason: "no_mic", title: "Микрофон не подключён", text: sp.mic_why ? `Колонка не присылает звук: ${sp.mic_why}. Подробности — в «Журнале».` : "Колонка не присылает звук. Проверьте, что она включена и установка завершилась." };
  const phrases = [];
  const addPhrase = (p) => {
    const trimmed = (p || "").trim();
    if (!trimmed) return;
    if (!phrases.some((x) => x.toLowerCase() === trimmed.toLowerCase())) phrases.push(trimmed);
  };
  let hasSlot = false;
  let hasCustomProfileWord = false;
  const hasJarvisProfile = (S.profiles || []).some((p) => profileWakeWords(p).includes("jarvis"));
  const wantsJarvis = hasJarvisProfile || (S.settings.wake_training && S.settings.wake_profile);
  if (sp.wake_model && wantsJarvis) {
    hasSlot = true;
    addPhrase(hasJarvisProfile ? "Джарвис" : word);
  }
  for (const p of S.profiles || []) {
    for (const ww of profileWakeWords(p)) {
      if (ww === "jarvis") {
        if (sp.wake_model) {
          hasSlot = true;
          addPhrase("Джарвис");
        }
        continue;
      }
      if ((ww === "alice" || ww === "yandex") && !S.standalone?.vqe_socket) continue;
      if (ww === "alice" && !S.standalone?.alice_wake_available) continue;
      if (ww === "yandex" && !S.standalone?.yandex_wake_available) continue;
      if (ww.startsWith("profile:")) {
        hasCustomProfileWord = true;
        if (!sp.wake_model || !S.settings.wake_training) continue;
      }
      hasSlot = true;
      addPhrase(wakeWordPhrase(ww, S));
    }
  }
  if (!phrases.length && hasJarvisProfile) addPhrase("Джарвис");
  const labels = phrases.map((x) => `«${x}»`).join(", ");
  if (hasSlot && S.settings.wake_enabled) {
    return {
      ring: "idle",
      reason: "ready",
      title: phrases.length > 1 ? `Жду: ${labels}` : `Жду фразу ${labels}`,
      text: phrases.length > 1 ? `Скажите любое слово активации (${labels}) или нажмите «Поговорить»` : `Скажите «${phrases[0]}, …» или нажмите «Поговорить»`,
    };
  }
  const missingWakeModel = S.settings.wake_enabled && !sp.wake_model && (wantsJarvis || hasCustomProfileWord);
  const reason = !S.settings.wake_enabled
    ? "wake_disabled"
    : (missingWakeModel ? "no_wake_model" : "no_wake_word");
  return {
    ring: "mute",
    reason,
    title: "Жду кнопку «Поговорить»",
    text: reason === "wake_disabled"
      ? (labels ? `Микрофон включён, отклик на ${labels} выключен` : "Микрофон включён, голосовая активация выключена")
      : (reason === "no_wake_model"
        ? `Микрофон включён, модель для «${word}» ещё не установлена`
        : "Микрофон включён, слова активации не выбраны в настройках ассистентов"),
  };
}

export const ORB_TEXT = {
  idle: "Колонка ждёт фразу активации",
  listening: "Слушает",
  thinking: "Думает",
  speaking: "Говорит",
  off: "Нет звука с колонки",
  mute: "На связи, голосовая активация недоступна",
};
const ORB_REASON_TEXT = {
  muted: "Микрофон выключен",
  no_mic: "Нет звука с колонки",
  wake_disabled: "Микрофон включён, активация по слову выключена",
  no_wake_model: "Микрофон включён, модель слова активации не установлена",
  no_wake_word: "Микрофон включён, слово активации не выбрано",
};
const ORB_REASON_LABEL = {
  muted: "Микрофон выкл.",
  no_mic: "Нет микрофона",
  wake_disabled: "Активация выкл.",
  no_wake_model: "Нет модели слова",
  no_wake_word: "Только по кнопке",
  ready: "На связи",
};
export function readOrb() {
  const st = speakerState(), ph = S.speaker.phase;
  const o = st.ring === "off" ? "off" : S.speaker.talking ? (ph || "listening") : st.ring === "mute" ? "mute" : "idle";
  const micState = st.reason || (o === "off" ? "no_mic" : S.speaker.talking ? "talking" : "ready");
  const text = ORB_REASON_TEXT[micState] || ORB_TEXT[o];
  const statusLabel = micState === "talking" ? (ORB_TEXT[o] || "Слушает") : (ORB_REASON_LABEL[micState] || ORB_TEXT[o]);
  return { state: o, text, micState, statusLabel, detail: st.text };
}

// ---------------------------------------------------------------- сайдбар
export const avatar = (p, big = false) => `<span class="av c${p.color || 1}${big ? " big" : ""}">${esc((p.name || "?").trim()[0] || "?")}</span>`;
export const voiceName = (id) => (S.live_voices.find((v) => v.id === id)?.name) || id || "cedar";
const BUILTIN_VOICE = ["chatgpt", "openai", "gemini", "grok", "elevenlabs"];
export const voicePlugin = (engine) => ({ live: "openai", eleven_realtime: "elevenlabs" })[engine] || engine;
export const voiceEnabled = (engine) => {
  if (!engine) return false;
  const id = voicePlugin(engine);
  const builtin = S.plugins?.builtin || BUILTIN_VOICE;
  return builtin.includes(id) || !!S.plugins?.enabled?.includes(id);
};
export const isClassicProfile = (p) => !!p && p.engine !== "eleven_realtime" && (p.mode === "classic" || p.engine === "elevenlabs" || p.engine === "classic");
export const sttReady = (id) => ["openai", "elevenlabs", "gemini"].includes(id) ? voiceEnabled(id) : (S.stt_plugins || []).some((x) => x.id === id);
export const ttsReady = (id) => id === "none" ? true : ["openai", "elevenlabs", "gemini"].includes(id) ? voiceEnabled(id) : (S.tts_plugins || []).some((x) => x.id === id);
export const classicEnabled = () =>
  voiceEnabled("openai") || voiceEnabled("elevenlabs") || voiceEnabled("gemini") || (S.stt_plugins || []).length > 0;
export const engineName = (p) => {
  if (isClassicProfile(p)) {
    const stt = p.stt_engine || "elevenlabs";
    const tts = p.tts_engine || (p.engine === "openai" ? "openai" : "elevenlabs");
    if (!sttReady(stt) || !ttsReady(tts)) return "Плагин пайплайна выключен";
    if (p.llm_engine === "local") return tts === "none" ? "Локальный · без озвучки" : "Локальный (без LLM)";
    if (tts === "none") return "Пайплайн · без озвучки";
    return stt === "elevenlabs" && tts === "elevenlabs" ? "ElevenLabs" : "Пайплайн";
  }
  if (!p.engine) return "Голос не настроен";
  if (!voiceEnabled(p.engine)) return "Голосовой плагин выключен";
  const realtime = (S.realtime_plugins || []).find(({ id }) => id === p.engine);
  if (realtime) return realtime.name;
  return ({ openai: "GPT-Live", live: "GPT-Live", gemini: "Gemini Live", chatgpt: "GPT-Live по подписке", grok: "Grok Voice", elevenlabs: "ElevenLabs", eleven_realtime: "ElevenLabs Live" })[p.engine] || "Голосовой плагин";
};

export function readSidebar(state) {
  const profiles = state.profiles.map((p) => {
    const classic = isClassicProfile(p);
    const tts = p.tts_engine || (p.engine === "openai" ? "openai" : "elevenlabs");
    const showVoice = classic ? ["openai", "gemini"].includes(tts) && ttsReady(tts) : voiceEnabled(p.engine);
    const sideVoice = showVoice && p.voice ? voiceName(p.voice) : "";
    const wakes = profileWakeWords(p).map((w) => wakeWordPhrase(w, state)).filter(Boolean);
    const parts = [];
    if (wakes.length) parts.push(wakes.map((w) => `«${w}»`).join(", "));
    parts.push(engineName(p));
    if (sideVoice) parts.push(sideVoice);
    return {
      id: p.id, name: p.name, initial: (p.name || "?").trim()[0] || "?", color: p.color || 1,
      detail: parts.join(" · "), active: p.id === state.active,
    };
  });
  return { profiles, version: state.version, training: Boolean(state.settings.wake_training), updateAvailable: Boolean(state.update_available), menu: state.panel?.menu };
}
