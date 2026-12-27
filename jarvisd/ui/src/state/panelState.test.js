import test from "node:test";
import assert from "node:assert/strict";
import { get } from "svelte/store";
import { acceptAmbientSetupState, readJournal, reload, speaker } from "./panelState.js";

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
