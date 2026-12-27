import assert from "node:assert/strict";
import { test } from "node:test";
import { createProfile } from "./profileDraft.js";
import { GEMINI_BIO, liveModelFor, modelValue, voiceSelectionKey, voiceSelections, speechRecognitionRoute, classicSttEdited } from "./profileProviders.js";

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

test("loaded provider catalogue preserves unavailable profiles and isolates model draft maps", async (t) => {
  const panelState = await import("#state/panelState.js");
  const { availableEngines, brainOptions } = await import("./ProfileBrain/options.js");
  const { profilePayload } = await import("./profileDraft.js");
  const state = {
    ...panel, settings: { volume: 40, led: {} }, speaker: {},
    backend_models: ["gpt-fixture"], gemini_models: ["gemini-4-live", "gemini-fixture-alt"],
    plugins: { builtin: ["openai", "gemini"], enabled: [] },
    realtime_plugins: [{ id: GEMINI_BIO, name: "Fixture Bio", running: true }, { id: "off-voice", name: "Off", running: false }],
    stt_plugins: [{ id: "a-stt", name: "First STT" }, { id: "b-stt", name: "Second STT" }],
    tts_plugins: [{ id: "a-tts", name: "First TTS" }, { id: "b-tts", name: "Second TTS" }],
    text_plugins: [{ id: "a-llm", name: "First LLM" }, { id: "b-llm", name: "Second LLM" }],
  };
  t.mock.method(globalThis, "fetch", async (path, request) => {
    assert.equal(path, "/api/state");
    assert.equal(request.method, "GET");
    return { ok: true, status: 200, json: async () => structuredClone(state) };
  });
  await panelState.reload();
  const S = panelState.S;
  const catalogue = availableEngines(S, "removed-voice");
  assert.equal(catalogue.find(x => x.id === "removed-voice")?.unavailable, true);
  assert.equal(catalogue.find(x => x.id === "off-voice")?.unavailable, true);
  assert.equal(catalogue.find(x => x.id === GEMINI_BIO)?.unavailable, false);
  const base = { ...classic, prompt: "", stt_engine: "a-stt", stt_model: "stt-a-model",
    llm_engine: "a-llm", llm_model: "llm-a-model", tts_engine: "a-tts", tts_model: "tts-a-model" };
  const draft = brainOptions(S, base).initial;
  for (const [map, stage, value] of [[draft.stt,"stt","stt-a-model"], [draft.tts,"tts","tts-a-model"], [draft.customLlm,"llm","llm-a-model"]]) {
    assert.equal(modelValue(map, "a-" + stage), value);
    assert.equal(modelValue(map, "b-" + stage), "", `no foreign ${stage} model before edit`);
    map["b-" + stage] = `${stage}-b-model`;
    assert.equal(modelValue(map, "a-" + stage), value);
  }
  const profile = { ...base, stt_engine: "b-stt", llm_engine: "b-llm", tts_engine: "b-tts" };
  const payload = profilePayload(profile, { stt: modelValue(draft.stt, profile.stt_engine),
    tts: modelValue(draft.tts, profile.tts_engine), customLlm: modelValue(draft.customLlm, profile.llm_engine), idle: 8, effort: "low" });
  assert.deepEqual([payload.stt_model, payload.llm_model, payload.tts_model], ["stt-b-model", "llm-b-model", "tts-b-model"]);
  assert.equal(payload.llm_plugin, "b-llm");
  assert.equal(payload.prompt, "");
  const bio = { ...base, engine: GEMINI_BIO, mode: "live", live_model: "gemini-4-live", voice: "Puck" };
  const bioDraft = brainOptions(S, bio).initial;
  assert.equal(liveModelFor(GEMINI_BIO, bio, bioDraft, bioDraft.geminiModels), "gemini-4-live");
  assert.equal(liveModelFor("openai", bio, bioDraft, bioDraft.geminiModels), "gpt-live-1.2");
});

test("foreground speech route is provider-specific; only classic exposes separate STT", () => {
  const classic = speechRecognitionRoute("classic");
  assert.equal(classic.classic, true);
  assert.match(classic.description, /выбранному STT/);
  const gemini = speechRecognitionRoute("gemini"), bio = speechRecognitionRoute(GEMINI_BIO);
  for (const route of [gemini, bio]) {
    assert.equal(route.classic, false);
    assert.match(route.description, /inputTranscription/);
    assert.match(route.description, /не используется/);
  }
  assert.doesNotMatch(gemini.description, /Bio/);
  assert.match(bio.description, /Bio определяет, кто говорит, а не распознаёт слова/);
  for (const [engine, label] of [["openai", "GPT-Live"], ["chatgpt", "GPT-Live по подписке"],
    ["eleven_realtime", "ElevenLabs Realtime"], ["grok", "Grok Voice"], ["custom-plugin", "Realtime-плагин"]]) {
    const route = speechRecognitionRoute(engine);
    assert.equal(route.classic, false);
    assert.ok(route.description.includes(label));
    assert.match(route.description, /не используется/);
  }
  assert.match(speechRecognitionRoute("chatgpt", true).description, /Dot/);
});

test("classic STT draft survives switching to a live provider without overwriting hidden defaults", async () => {
  const { profilePayload } = await import("./profileDraft.js");
  const base = { ...classic, prompt: "", stt_engine: "openai", stt_model: "gpt-4o-transcribe", stt_silence_s: 1.3 };
  const other = { stt: "gpt-4o-mini-transcribe", idle: 8, sttSilence: 1.3, effort: "low" };
  for (const engine of ["gemini", GEMINI_BIO, "openai", "chatgpt", "grok", "eleven_realtime", "plugin"]) {
    const liveProfile = { ...base, engine };
    // Merely changing foreground engine never chooses the implicit draft model.
    const unchanged = profilePayload(liveProfile, { ...other, sttEdited: false });
    assert.equal(unchanged.stt_engine, "openai");
    assert.equal(unchanged.stt_model, "gpt-4o-transcribe");
    assert.equal(unchanged.stt_silence_s, 1.3);
    const edited = classicSttEdited("openai", "gpt-4o-transcribe", "openai", other.stt);
    const stored = profilePayload(liveProfile, { ...other, sttEdited: edited });
    assert.equal(stored.stt_model, other.stt);
    assert.equal(stored.mode, "live");
    const back = profilePayload({ ...stored, engine: "classic" }, { ...other, sttEdited: false });
    assert.equal(back.stt_model, other.stt);
    const switched = profilePayload({ ...liveProfile, stt_engine: "custom" }, {
      ...other, stt: "", sttEdited: classicSttEdited("openai", "gpt-4o-transcribe", "custom", ""),
    });
    assert.equal(switched.stt_engine, "custom");
    assert.equal(switched.stt_model, "", "avoid carrying a foreign model to a different STT provider");
  }
  assert.equal(classicSttEdited("openai", "gpt-4o-transcribe", "openai", "gpt-4o-transcribe"), false);
  assert.equal(profilePayload({ ...base, engine: GEMINI_BIO, stt_model: "" },
    { ...other, sttEdited: false }).stt_model, "");
});
