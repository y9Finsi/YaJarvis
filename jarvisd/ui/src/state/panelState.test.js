import test from "node:test";
import assert from "node:assert/strict";
import { get } from "svelte/store";
import { acceptAmbientSetupState, acceptProactiveEvents, acceptManualFocusState, readJournal, readOrb, reload, speaker, speakerState } from "./panelState.js";

test("the existing journal poll refreshes policy statuses, without undoing a newer state fetch", async (t) => {
  const state = {
    version: "fixture",
    speaker: {},
    settings: {},
    capabilities: { ambient: { version: "1.0", available: true }, private_mode: { version: "1.0", available: false } },
    ambient: { enabled: true, state: "active" },
    private_mode: { active: false, pending_panel_confirm: false },
  };
  const makeResponse = (x) => new Response(JSON.stringify(x));
  let journalReply;
  let delayJournal;
  const fetchCalls = t.mock.method(globalThis, "fetch", async (url) => {
    if (url === "/api/state") return makeResponse(state);
    assert.equal(url, "/api/journal");
    return delayJournal ? delayJournal : makeResponse(journalReply);
  });

  await reload();
  journalReply = {
    version: "fixture", items: [],
    ambient: { enabled: true, state: "paused", pause_reason: "mic_muted" },
    private_mode: { active: false, pending_panel_confirm: true },
  };
  await readJournal();
  assert.equal(get(speaker).ambient.state, "paused");
  assert.equal(get(speaker).private_mode.pending_panel_confirm, true);

  const old = Promise.withResolvers();
  delayJournal = old.promise;
  const stalePoll = readJournal();
  delayJournal = null;
  state.ambient = { enabled: false, state: "disabled" };
  await reload();
  old.resolve(makeResponse(journalReply));
  await stalePoll;
  assert.equal(get(speaker).ambient.state, "disabled");

  // Stock/older core with no capability or snapshot sees the same journal, without
  // accidentally enabling controls from fields it did not opt into.
  delete state.capabilities;
  delete state.ambient;
  delete state.private_mode;
  await reload();
  await readJournal();
  assert.equal(get(speaker).ambient, undefined);
  assert.equal(get(speaker).private_mode, undefined);
  assert.deepEqual(fetchCalls.mock.calls.map(c => c.arguments[0]), [
    "/api/state", "/api/journal", "/api/journal", "/api/state", "/api/state", "/api/journal",
  ]);
});

test("confirmed Vosk setup atomically publishes the new consent destination and defeats stale state reads", async (t) => {
  const oldCapability = { version: "1.0", available: true, vosk_lan_setup: true, vosk_lan_endpoint: "192.168.10.2:2700" };
  const oldState = { version: "fixture", speaker: {}, settings: {}, capabilities: { ambient: oldCapability },
    ambient: { enabled: true, state: "active", stt_provider: "vosk_lan" } };
  let delay;
  const response = data => new Response(JSON.stringify(data));
  t.mock.method(globalThis, "fetch", async () => delay ? delay.promise : response(oldState));
  await reload();
  delay = Promise.withResolvers();
  const staleState = reload();
  const next = { ok: true, endpoint: "192.168.10.4:2700",
    capability: { ...oldCapability, vosk_lan_endpoint: "192.168.10.4:2700", available: false },
    ambient: { enabled: false, state: "disabled" },
  };
  assert.equal(acceptAmbientSetupState(next), true);
  delay.resolve(response(oldState));
  await staleState;
  assert.equal(get(speaker).capabilities.ambient.vosk_lan_endpoint, "192.168.10.4:2700");
  assert.equal(get(speaker).ambient.enabled, false);
});

test("journal RAM telemetry alone triggers speaker subscribers, and unchanged snapshots do not", async (t) => {
  const snapshot = { version: "fixture", speaker: {}, settings: {}, sys: { mem_total_mb: 512, mem_avail_mb: 100 } };
  let journalReply = { version: "fixture", sys: { mem_total_mb: 512, mem_avail_mb: 200 } };
  t.mock.method(globalThis, "fetch", async (url) => Response.json(url === "/api/state" ? snapshot : journalReply));
  await reload();
  const values = [];
  const unsubscribe = speaker.subscribe((state) => values.push(state.sys.mem_avail_mb));
  t.after(unsubscribe);
  await readJournal();
  await readJournal();
  journalReply = { ...journalReply, sys: { mem_total_mb: 512, mem_avail_mb: 250 } };
  await readJournal();
  assert.deepEqual(values, [100, 200, 250]);
});

test("speakerState and readOrb distinguish physical mute, missing mic, disabled wake word and missing wake model", async (t) => {
  let state;
  t.mock.method(globalThis, "fetch", async () => Response.json(state));

  // 1. Physical mute
  state = { version: "fixture", speaker: { mic: true, muted: true, wake_model: true }, settings: { wake_enabled: true }, profiles: [{ id: "p1", wake_words: ["jarvis"] }] };
  await reload();
  assert.equal(speakerState().ring, "mute");
  assert.equal(speakerState().reason, "muted");
  assert.equal(readOrb().state, "mute");
  assert.equal(readOrb().micState, "muted");
  assert.equal(readOrb().statusLabel, "Микрофон выкл.");

  // 2. Missing mic (mic === false)
  state = { version: "fixture", speaker: { mic: false, muted: false, mic_why: "alsa error", wake_model: true }, settings: { wake_enabled: true }, profiles: [{ id: "p1", wake_words: ["jarvis"] }] };
  await reload();
  assert.equal(speakerState().ring, "off");
  assert.equal(speakerState().reason, "no_mic");
  assert.equal(readOrb().state, "off");
  assert.equal(readOrb().micState, "no_mic");
  assert.equal(readOrb().statusLabel, "Нет микрофона");

  // 3. Mic enabled, wake word disabled (keeps Stock ring="mute" while exposing exact reason)
  state = { version: "fixture", speaker: { mic: true, muted: false, wake_model: true }, settings: { wake_enabled: false }, profiles: [{ id: "p1", wake_words: ["jarvis"] }] };
  await reload();
  assert.equal(speakerState().ring, "mute");
  assert.equal(speakerState().reason, "wake_disabled");
  assert.equal(readOrb().state, "mute");
  assert.equal(readOrb().micState, "wake_disabled");
  assert.equal(readOrb().statusLabel, "Активация выкл.");

  // 4. Mic enabled, wake enabled, wake model missing
  state = { version: "fixture", speaker: { mic: true, muted: false, wake_model: false }, settings: { wake_enabled: true, wake_word: "Джарвис" }, profiles: [{ id: "p1", wake_words: ["jarvis"] }] };
  await reload();
  assert.equal(speakerState().ring, "mute");
  assert.equal(speakerState().reason, "no_wake_model");
  assert.equal(readOrb().state, "mute");
  assert.equal(readOrb().micState, "no_wake_model");
  assert.equal(readOrb().statusLabel, "Нет модели слова");

  // 5. Mic enabled, wake enabled, no wake words selected
  state = { version: "fixture", speaker: { mic: true, muted: false, wake_model: true }, settings: { wake_enabled: true }, profiles: [{ id: "p1", wake_words: [] }] };
  await reload();
  assert.equal(speakerState().ring, "mute");
  assert.equal(speakerState().reason, "no_wake_word");
  assert.equal(readOrb().micState, "no_wake_word");
  assert.equal(readOrb().statusLabel, "Только по кнопке");

  // 6. Ready and listening by wake word
  state = { version: "fixture", speaker: { mic: true, muted: false, wake_model: true }, settings: { wake_enabled: true }, profiles: [{ id: "p1", wake_words: ["jarvis"] }] };
  await reload();
  assert.equal(speakerState().ring, "idle");
  assert.equal(speakerState().reason, "ready");
  assert.equal(readOrb().state, "idle");
  assert.equal(readOrb().micState, "ready");
  assert.equal(readOrb().statusLabel, "На связи");

  // 7. Active conversation phase
  state = { version: "fixture", speaker: { mic: true, muted: false, talking: true, phase: "speaking", wake_model: true }, settings: { wake_enabled: true }, profiles: [{ id: "p1", wake_words: ["jarvis"] }] };
  await reload();
  assert.equal(speakerState().ring, "talk");
  assert.equal(readOrb().state, "speaking");
  assert.equal(readOrb().micState, "talking");
  assert.equal(readOrb().statusLabel, "Говорит");
});


test("proactive event opt-in and stop are published immediately and stale polling cannot revive them", async (t) => {
  const state = { version: "fixture", speaker: {}, settings: {}, capabilities: { proactive_events: { version: "1.0", available: true, audible: true, uses_microphone: false } }, proactive_events: { enabled: false, audible: false, last_event: null } };
  let delay;
  let reply = { version: "fixture", proactive_events: { enabled: true, audible: true, last_event: { sequence: 1, kind: "voice_reply_recovered" } } };
  t.mock.method(globalThis, "fetch", async url => url === "/api/state" ? Response.json(state) : delay ? delay.promise : Response.json(reply));
  await reload();
  assert.equal(acceptProactiveEvents({ ok: true, proactive_events: { enabled: true, audible: true, last_event: null } }), true);
  await readJournal();
  assert.equal(get(speaker).proactive_events.last_event.kind, "voice_reply_recovered");
  delay = Promise.withResolvers();
  const stalePoll = readJournal();
  assert.equal(acceptProactiveEvents({ ok: true, proactive_events: { enabled: false, audible: false, last_event: null } }), true);
  delay.resolve(Response.json(reply));
  await stalePoll;
  assert.equal(get(speaker).proactive_events.enabled, false);
  assert.equal(get(speaker).proactive_events.last_event, null);
});

test("manual focus publishes grant revocation and stale poll cannot quietly restore background", async (t) => {
  const running = {
    manual_focus: { active:false, profile:"p1", engine:"fixture", route_generation:1 },
    proactive_events:{enabled:true}, ambient:{enabled:true, grant_active:true},
  };
  const state = {version:"fixture", speaker:{},settings:{},
    capabilities:{manual_focus:{version:"1.0",available:true},ambient:{version:"1.0"},proactive_events:{version:"1.0"}},
    ...running};
  let delayed;
  t.mock.method(globalThis,"fetch",async url => url === "/api/state" ? Response.json(state) :
    delayed ? delayed.promise : Response.json({version:"fixture",...running}));
  await reload();
  delayed = Promise.withResolvers();
  const stale = readJournal();
  const paused = {
    manual_focus:{...running.manual_focus,active:true,expires_at_ms:12345},
    proactive_events:{enabled:false},ambient:{enabled:false,grant_active:false},
  };
  assert.equal(acceptManualFocusState({ok:true,...paused}),true);
  delayed.resolve(Response.json({version:"fixture",...running}));
  await stale;
  assert.equal(get(speaker).manual_focus.active,true);
  assert.equal(get(speaker).ambient.grant_active,false);
  assert.equal(get(speaker).proactive_events.enabled,false);
  assert.equal(acceptManualFocusState({ok:true,manual_focus:{active:false}}),false);
  assert.equal(acceptManualFocusState({ok:true,...paused,manual_focus:{...paused.manual_focus,active:false}}),true);
  assert.equal(get(speaker).manual_focus.active,false);
  assert.equal(get(speaker).ambient.grant_active,false);
  assert.equal(get(speaker).proactive_events.enabled,false);
});

test("journal mute-only transition publishes once and unchanged/malformed mute does not", async (t) => {
  const snapshot = { version: "fixture", speaker: { mic: true, muted: false }, settings: {}, sys: { mem_avail_mb: 200 } };
  let journalReply = { version: "fixture", mic: true, muted: false, sys: snapshot.sys };
  const fetchCalls = t.mock.method(globalThis, "fetch", async (url) => Response.json(url === "/api/state" ? snapshot : journalReply));
  await reload();
  const values = [];
  const unsubscribe = speaker.subscribe((state) => values.push(state.speaker.muted));
  t.after(unsubscribe);
  await readJournal();
  journalReply = { ...journalReply, muted: true };
  await readJournal();
  await readJournal();
  journalReply = { ...journalReply, muted: "false" };
  await readJournal();
  journalReply = { ...journalReply, muted: false };
  await readJournal();
  assert.deepEqual(values, [false, true, false]);
  assert.deepEqual(fetchCalls.mock.calls.map(c=>c.arguments[0]), [
    "/api/state", "/api/journal", "/api/journal", "/api/journal", "/api/journal", "/api/journal"
  ]);
});

test("journal revokes commitment access and reflects the separate plugin opt-in", async (t) => {
  const ready = { version: "1.0", available: true, readiness: "ready", panel_only: true, live_panel_offers: true };
  const snapshot = { version: "fixture", speaker: {}, settings: {}, sys: {},
    commitments_panel_allowed: true, capabilities: { commitments: ready } };
  const optOut = { ...ready, available: false, readiness: "opt_in_required" };
  const reply = { version: "fixture", sys: {}, commitments_panel_allowed: false, commitments_capability: optOut };
  const calls = t.mock.method(globalThis, "fetch", async (url) => Response.json(url === "/api/state" ? snapshot : reply));
  await reload();
  assert.equal(get(speaker).capabilities.commitments.available, true);
  await readJournal();
  assert.equal(get(speaker).commitments_panel_allowed, false);
  assert.deepEqual(get(speaker).capabilities.commitments, optOut);
  assert.deepEqual(calls.mock.calls.map(call => call.arguments[0]), ["/api/state", "/api/journal"]);
  assert.equal(Object.hasOwn(get(speaker), "commitments"), false, "status poll does not expose a private list");
});
