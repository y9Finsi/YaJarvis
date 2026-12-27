import assert from "node:assert/strict";
import { test } from "node:test";
import { createProfile } from "./profileDraft.js";
import { GEMINI_BIO, liveModelFor, modelValue, voiceSelectionKey, voiceSelections } from "./profileProviders.js";

const panel = { prompts: [{ id: "custom", name: "Custom" }], profiles: [], settings: {}, backend_models: [] };
const classic = { id: "p1", name: "Test", engine: "classic", tts_engine: "openai" };

test("editing another profile setting never selects the first character", () => {
  assert.equal(createProfile(classic, panel).prompt, "");
  assert.equal(createProfile({ ...classic, prompt: "" }, panel).prompt, "");
  assert.equal(createProfile({ ...classic, prompt: "legacy" }, panel).prompt, "legacy");
  assert.equal(createProfile({ ...classic, prompt: "custom" }, panel).prompt, "custom");
});

test("separate live providers and classic TTS remember their own voice choices", () => {
  const saved = voiceSelections({ engine: GEMINI_BIO, voice: "Charon", ttsProvider: "elevenlabs", ttsVoice: "tts-id" });
  assert.equal(saved.get(voiceSelectionKey(GEMINI_BIO, GEMINI_BIO)), "Charon");
  assert.equal(saved.get(voiceSelectionKey("gemini", "gemini")), undefined);
  assert.equal(saved.get(voiceSelectionKey("classic", "elevenlabs")), "tts-id");
  const openai = voiceSelectionKey("openai", "openai");
  saved.set(openai, "cedar");
  assert.equal(saved.get(voiceSelectionKey(GEMINI_BIO, GEMINI_BIO)), "Charon");
  assert.equal(saved.get(openai), "cedar");
  assert.notEqual(openai, voiceSelectionKey("classic", "openai"));
});

test("preserves UI engine model settings without shipping foreign model overrides", () => {
  const original = { engine: "openai", live_model: "gpt-live-custom" };
  const draft = { live: "gpt-live-custom", realtime: "eleven_realtime_v1_max" };
  assert.equal(liveModelFor(GEMINI_BIO, original, draft, ["gemini-4-live"]), "");
  assert.equal(liveModelFor(GEMINI_BIO, { engine: GEMINI_BIO, live_model: "gemini-4-live" }, draft, []), "gemini-4-live");
  assert.equal(liveModelFor("openai", original, draft, []), "gpt-live-custom");
  assert.equal(liveModelFor("eleven_realtime", original, draft, []), "eleven_realtime_v1_max");
  assert.equal(liveModelFor("gemini", original, draft, ["gemini-4-live"]), "gemini-4-live");
  const stages = { "test-stt-one": "whisper", "test-stt-two": "vosk", gemini: "gemini-4" };
  assert.equal(modelValue(stages, "test-stt-one"), "whisper");
  assert.equal(modelValue(stages, "test-stt-two"), "vosk");
  assert.equal(modelValue(stages, "grok"), "");
  assert.equal(modelValue(stages, "constructor"), "");
});
