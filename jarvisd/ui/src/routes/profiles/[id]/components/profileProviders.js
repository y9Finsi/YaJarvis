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
