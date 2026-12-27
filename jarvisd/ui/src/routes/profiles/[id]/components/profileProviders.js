export const GEMINI_BIO = "gemini-live-bio";
export const isGeminiLive = (engine) => engine === "gemini" || engine === GEMINI_BIO;
export const usesTtsVoice = (engine) => engine === "classic" || engine === "eleven_realtime";
export const hasLiveVoicePicker = (engine) => ["openai", "chatgpt", "gemini", GEMINI_BIO, "grok"].includes(engine);

export function voiceSelectionKey(engine, provider) {
  return usesTtsVoice(engine) ? `tts:${provider}` : `live:${engine}`;
}

export function voiceSelections(initial) {
  const selected = new Map([[voiceSelectionKey(initial.engine, initial.ttsProvider),
    (usesTtsVoice(initial.engine) ? initial.ttsVoice : initial.voice) || ""]]);
  // Realtime profiles can also keep an inactive classic TTS selection.
  const tts = voiceSelectionKey("classic", initial.ttsProvider);
  if (!selected.has(tts) && initial.ttsVoice) selected.set(tts, initial.ttsVoice);
  return selected;
}

export function modelValue(selections, provider) {
  const value = selections[provider];
  return typeof value === "string" ? value : "";
}

export function liveModelFor(engine, original, draft, geminiModels) {
  if (engine === "gemini") return geminiModels[0] || "";
  if (engine === "eleven_realtime") return draft.realtime;
  if (engine === "openai") return draft.live;
  // A separately installed plugin owns its configuration. Preserve a stored
  // override on unrelated edits but never carry it to a different engine.
  return engine === original.engine ? original.live_model || "" : "";
}

/** The selected foreground conversation route, not a report of current connectivity. */
export function speechRecognitionRoute(engine, dotEnabled = false) {
  const classic = engine === "classic";
  if (classic) return { classic, description: "Готовая фраза после паузы передаётся выбранному STT. Расшифровка идёт в текстовую модель или локальные команды." };
  if (isGeminiLive(engine)) return { classic, description:
    "Gemini Live получает аудио и возвращает расшифровку речи (inputTranscription)." +
    (engine === GEMINI_BIO ? " Bio определяет, кто говорит, а не распознаёт слова." : "") +
    " Отдельный STT своего пайплайна не используется в этом диалоге." };
  const provider = ({
    chatgpt: dotEnabled ? "Голосовой звонок Dot" : "GPT-Live по подписке",
    openai: "GPT-Live", eleven_realtime: "ElevenLabs Realtime", grok: "Grok Voice",
  })[engine];
  return { classic, description: provider && typeof provider === "string"
    ? `${provider} обрабатывает речь в живом разговоре. Отдельный STT своего пайплайна здесь не используется.`
    : "Распознавание в живом разговоре обрабатывает выбранный Realtime-плагин. Отдельный STT своего пайплайна здесь не используется." };
}

// A hidden classic selection can still have a deliberate unsaved edit from
// before switching to live. Do not materialize implicit defaults simply by
// saving unrelated live settings.
export function classicSttEdited(initialProvider, initialModel, provider, model) {
  return initialProvider !== provider || initialModel !== model;
}
