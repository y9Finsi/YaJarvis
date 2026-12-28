import test from "node:test";
import assert from "node:assert/strict";
import {
  ambientStateLabel,
  approvedPublicFacts,
  enableAmbient,
  filterNeutralEvents,
  getAmbientFacts,
  getAmbientStatus,
  hasAmbientCapability,
  hasVoskLanSetup,
  hasCapability,
  isAmbientActive,
  isSilentPilot,
  normalizeVoskLanEndpoint,
  privateModeLabel,
  revokeAmbientFact,
  saveAmbientFact,
  saveVoskLanEndpoint,
  sendAmbientFeedback,
  stopAmbient,
  summarizeAggregates,
} from "./ambientApi.js";

function makeRecorder(response = { ok: true }) {
  const calls = [];
  const fn = async (method, url, body) => {
    calls.push({ method, url, body });
    return response;
  };
  return { calls, fn };
}

test("fx-15 old core without capabilities.ambient blocks all ambient calls", async () => {
  const oldCoreState = { version: "0.11.6", plugins: [] };
  assert.equal(hasAmbientCapability(oldCoreState), false);
  assert.equal(isAmbientActive(oldCoreState), false);

  const rec = makeRecorder();
  await assert.rejects(() => getAmbientStatus(oldCoreState, rec.fn));
  await assert.rejects(() => enableAmbient(oldCoreState, { ttl_minutes: 30, consent_ack: true, stt_provider: "local" }, rec.fn));
  await assert.rejects(() => stopAmbient(oldCoreState, rec.fn));
  await assert.rejects(() => sendAmbientFeedback(oldCoreState, { rating: "good", ts_ms: 1000 }, rec.fn));
  assert.equal(rec.calls.length, 0);
});

test("enableAmbient rejects missing consent_ack and out-of-range TTL", async () => {
  const state = { active:"p1", profiles:[{id:"p1",engine:"test"}],
    capabilities: { ambient: { available: true, version: "1.0", scope_bound_consent:true,
      consent_scope:{profile:"p1",engine:"test",route_generation:1,audience_generation:2} } },
    stt_plugins: [{ id: "my-stt", destination:"On device" }] };
  const expected = { expected_profile:"p1",expected_engine:"test",route_generation:1,audience_generation:2,expected_stt_destination:"On device" };
  const rec = makeRecorder();

  await assert.rejects(() => enableAmbient(state, { ttl_minutes: 30, consent_ack: false, stt_provider: "local" }, rec.fn));
  await assert.rejects(() => enableAmbient(state, { ttl_minutes: 0, consent_ack: true, stt_provider: "local" }, rec.fn));
  await assert.rejects(() => enableAmbient(state, { ttl_minutes: 481, consent_ack: true, stt_provider: "local" }, rec.fn));
  await assert.rejects(() => enableAmbient(state, { ttl_minutes: 30, consent_ack: true, stt_provider: "" }, rec.fn));
  assert.equal(rec.calls.length, 0);

  for (const input of [{}, {...expected,expected_profile:"p2"}, {...expected,expected_engine:"other"},
    {...expected,route_generation:0}, {...expected,audience_generation:3}, {...expected,expected_stt_destination:"other"}]) {
    await assert.rejects(() => enableAmbient(state, { ttl_minutes:60,consent_ack:true,stt_provider:"my-stt",...input },rec.fn));
  }
  await assert.rejects(() => enableAmbient({...state,ambient:{consent_scope:{...state.capabilities.ambient.consent_scope,route_generation:2}}},
    {ttl_minutes:60,consent_ack:true,stt_provider:"my-stt",...expected},rec.fn));
  assert.equal(rec.calls.length,0);
  await enableAmbient(state, { ttl_minutes: 60, consent_ack: true, stt_provider: "my-stt", ...expected, extra: "ignored" }, rec.fn);
  assert.equal(rec.calls.length, 1);
  assert.equal(rec.calls[0].method, "POST");
  assert.equal(rec.calls[0].url, "/api/ambient/enable");
  assert.deepEqual(rec.calls[0].body, { ttl_minutes: 60, consent_ack: true, stt_provider: "my-stt", ...expected });
});

test("stopAmbient sends POST /api/ambient/stop", async () => {
  const state = { capabilities: { ambient: { available: true, version: "1.0" } } };
  const rec = makeRecorder();

  await stopAmbient(state, rec.fn);
  assert.equal(rec.calls.length, 1);
  assert.equal(rec.calls[0].method, "POST");
  assert.equal(rec.calls[0].url, "/api/ambient/stop");
  assert.deepEqual(rec.calls[0].body, { revoke_grant: true });
});

test("sendAmbientFeedback strips extra text fields and sends only rating + ts_ms", async () => {
  const state = { capabilities: { ambient: { available: true, version: "1.0" } } };
  const rec = makeRecorder();

  await sendAmbientFeedback(
    state,
    { rating: "interrupted", ts_ms: 1798346490000, text: "secret", transcript: "raw audio", note: "private" },
    rec.fn
  );
  assert.equal(rec.calls.length, 1);
  assert.equal(rec.calls[0].url, "/api/ambient/feedback");
  assert.deepEqual(rec.calls[0].body, { rating: "interrupted", ts_ms: 1798346490000 });
});

test("UI-3 capabilities stay inert when missing", () => {
  const oldCore = { version: "0.11.6", capabilities: {} };
  for (const cap of ["persona", "commitments", "mac", "private_mode", "quiet_hours", "events"]) {
    assert.equal(hasCapability(oldCore, cap), false);
  }
});

test("guest mode strips private items and raw output from neutral events summary", () => {
  const events = [
    { event_id: "e1", neutral_summary: "Задача завершена", status: "completed", private: false, raw_output: "secret log" },
    { event_id: "e2", neutral_summary: "Личное напоминание", status: "info", private: true },
    { event_id: "e3", neutral_summary: "Секрет владельца", status: "info", audience_scope: "owner_only" },
  ];
  const guestView = filterNeutralEvents(events, "guest");
  assert.equal(guestView.length, 1);
  assert.equal(guestView[0].id, "e1");
  assert.equal(guestView[0].title, "Задача завершена");
  assert.equal("raw_output" in guestView[0], false);
  assert.equal(filterNeutralEvents(events, "owner_only").length, 3);
});

const ready = { capabilities: { ambient: { available: true, version: "1.0" } }, profiles: [{ id: "test-profile" }] };

test("facts round trip the strict v1 schema and cannot include a private or unapproved phrase", async () => {
  const expiry = Date.now() + 60_000;
  const rec = makeRecorder({ removed: true });
  const input = {
    profile: "test-profile", topic: " bikes ", line: " Our group cycles ", source_ref: "synthetic note",
    audience_scope: "public", expires_at_ms: expiry, approved: false, revoked: true, transcript: "ignored",
  };
  await saveAmbientFact(ready, input, rec.fn);
  const { id, ...fields } = rec.calls[0].body;
  assert.match(id, /^fact-[a-f0-9]{32}$/);
  assert.deepEqual(fields, { profile: "test-profile", topic: "bikes", line: "Our group cycles", source_ref: "synthetic note",
    audience_scope: "public", approved: true, expires_at_ms: expiry, revoked: false });
  await getAmbientFacts(ready, rec.fn);
  await revokeAmbientFact(ready, "test/fact", rec.fn);
  assert.deepEqual(rec.calls.map(({ method, url }) => [method, url]), [
    ["POST", "/api/ambient/facts"], ["GET", "/api/ambient/facts"], ["DELETE", "/api/ambient/facts/test%2Ffact"],
  ]);
  for (const patch of [{ profile: "unknown" }, { topic: "" }, { source_ref: "" }, { expires_at_ms: null },
                       { expires_at_ms: 0 }, { expires_at_ms: "123" }, { audience_scope: "owner_only" }]) {
    await assert.rejects(() => saveAmbientFact(ready, { ...input, ...patch }, rec.fn));
  }
  assert.equal(rec.calls.length, 3);

  const fact = { id, ...fields };
  assert.deepEqual(approvedPublicFacts({ schema_version: "1.0", facts: [
    fact, { ...fact, id: "b", revoked: true }, { ...fact, id: "c", expires_at_ms: 0 },
    { ...fact, id: "d", audience_scope: "owner_only" }, { ...fact, id: "e", profile: "unknown" },
    { ...fact, id: "f", approved: false },
  ] }, "test-profile"), [{ id, line: fact.line, topic: fact.topic, expires_at_ms: expiry }]);
  assert.deepEqual(approvedPublicFacts({ schema_version: "1.0", items: [fact] }, "test-profile"), []);
});

test("advertised but unavailable and unknown versions are inert", async () => {
  for (const capability of [
    { version: "1.0", available: false, reason: "Фоновый STT ещё не подключён" },
    { version: "2.0", available: true },
  ]) {
    const state = { capabilities: { ambient: capability } };
    const rec = makeRecorder();
    await assert.rejects(() => getAmbientFacts(state, rec.fn));
    await assert.rejects(() => saveAmbientFact(state, {}, rec.fn));
    await assert.rejects(() => revokeAmbientFact(state, "id", rec.fn));
    await assert.rejects(() => stopAmbient(state, rec.fn));
    assert.deepEqual(rec.calls, []);
  }
});

test("ambient and private labels follow core snapshot without invented states or zero latency", () => {
  assert.equal(ambientStateLabel({ enabled: true, state: "active" }), "фон активен");
  assert.equal(ambientStateLabel({ enabled: true, state: "paused", pause_reason: "mic_muted" }), "пауза: микрофон выключен");
  assert.equal(ambientStateLabel({ enabled: false, state: "disabled", pause_reason: "budget_exhausted" }), "выключен: исчерпан лимит");
  assert.equal(ambientStateLabel({ enabled: true, state: "unexpected" }), "статус недоступен");
  assert.equal(isAmbientActive({ ...ready, ambient: { enabled: true, state: "paused" } }), true);
  assert.equal(privateModeLabel({ active: false, pending_panel_confirm: true }), "ожидает подтверждения");
  assert.equal(summarizeAggregates({ aggregates: { skipped_today: 0, latency_p50_ms: null } }).skipped, 0);
  assert.equal(summarizeAggregates({ aggregates: { latency_p50_ms: null } }).latencyP50Ms, null);
});

test("real shared transport sends X-Jarvis and uses same-origin credentials", async (t) => {
  const mocked = t.mock.method(globalThis, "fetch", async () => new Response('{"ok":true}'));
  await stopAmbient(ready);
  const [url, options] = mocked.mock.calls[0].arguments;
  assert.equal(url, "/api/ambient/stop");
  assert.equal(options.headers["X-Jarvis"], "1");
  assert.equal(options.credentials, "same-origin");
  assert.deepEqual(JSON.parse(options.body), { revoke_grant: true });
});

test("silent pilot sends explicit opt-in via the declared local route only", async () => {
  const pilot = { ...ready, active:"p1", profiles:[{id:"p1",engine:"test"}], capabilities: { ambient: {
    available: true, version: "1.0", mode: "silent_pilot", scope_bound_consent:true,
    consent_scope:{profile:"p1",engine:"test",route_generation:1,audience_generation:2},
    stt_providers: [{ id: "local-rnnt-test", name: "Test", destination: "On device" }],
  } }, stt_plugins: [{ id: "remote-test" }] };
  const rec = makeRecorder();
  assert.equal(isSilentPilot(pilot), true);
  await assert.rejects(() => enableAmbient(pilot, { ttl_minutes: 15, consent_ack: true, stt_provider: "remote-test" }, rec.fn));
  const expected = { expected_profile:"p1",expected_engine:"test",route_generation:1,audience_generation:2,expected_stt_destination:"On device" };
  await enableAmbient(pilot, { ttl_minutes: 15, consent_ack: true, stt_provider: "local-rnnt-test", ...expected }, rec.fn);
  assert.deepEqual(rec.calls[0].body, { ttl_minutes: 15, consent_ack: true, stt_provider: "local-rnnt-test", ...expected, silent_pilot: true });
});

test("Vosk setup can be configured or cleared while recognition is unavailable; only an explicit settings PUT is sent", async (t) => {
  const state = { capabilities: { ambient: { version: "1.0", available: false, vosk_lan_setup: true, vosk_lan_endpoint: null } } };
  assert.equal(hasAmbientCapability(state), false);
  assert.equal(hasVoskLanSetup(state), true);
  assert.equal(hasVoskLanSetup({ capabilities: { ambient: { version: "2.0", vosk_lan_setup: true } } }), false);
  for (const addr of ["10.0.0.2:2700", "127.0.0.1:2700", "172.16.0.5:2700", "172.31.0.8:2700", "192.168.10.2:2700"]) {
    assert.equal(normalizeVoskLanEndpoint(addr), addr);
  }
  for (const addr of ["1.0.0.1:2700", "172.32.0.1:2700", "172.15.0.1:2700", "169.254.0.1:2700",
    "ws://192.168.10.2:2700", "host.local:2700", "192.168.10.2:443", "192.168.010.2:2700", "192.168.256.1:2700",
    "192.168.10.2:2700/extra", "192.168.10.2:2700?extra", 123, undefined]) {
    assert.equal(normalizeVoskLanEndpoint(addr), undefined);
  }
  const fetchCalls = t.mock.method(globalThis, "fetch", async (url, opts) => {
    assert.equal(url, "/api/ambient/vosk-lan");
    assert.equal(opts.method, "PUT");
    assert.equal(opts.credentials, "same-origin");
    assert.equal(opts.headers["X-Jarvis"], "1");
    const { endpoint } = JSON.parse(opts.body);
    assert.deepEqual(Object.keys(JSON.parse(opts.body)), ["endpoint"]);
    return new Response(JSON.stringify({
      ok: true, endpoint, capability: { ...state.capabilities.ambient, vosk_lan_endpoint: endpoint },
      ambient: { enabled: false, state: "disabled" },
    }));
  });
  await assert.rejects(() => saveVoskLanEndpoint({}, "192.168.10.2:2700"));
  await assert.rejects(() => saveVoskLanEndpoint(state, "example.test:2700"));
  await saveVoskLanEndpoint(state, "192.168.10.2:2700");
  await saveVoskLanEndpoint(state, null);
  assert.equal(fetchCalls.mock.calls.length, 2);
  assert.deepEqual(fetchCalls.mock.calls.map(c => JSON.parse(c.arguments[1].body)), [
    { endpoint: "192.168.10.2:2700" }, { endpoint: null }
  ]);
});

test("revoking a known grant does not depend on recognition or Brain Ext availability", async () => {
  for (const ambient of [
    { enabled: true, state: "active", grant_active: true },
    { enabled: true, state: "paused", grant_active: true },
    { enabled: false, state: "disabled", grant_active: true },
  ]) {
    const state = {
      capabilities: { ambient: { version: "1.0", available: false, mode: "silent_pilot" } },
      ambient,
    };
    const recorder = makeRecorder();
    assert.equal(isAmbientActive(state), true);
    assert.equal(hasAmbientCapability(state), false);
    assert.equal(ambientStateLabel(ambient, false), "фон недоступен · отзовите разрешение");
    await assert.rejects(() => enableAmbient(state, { ttl_minutes: 30, consent_ack: true, stt_provider: "local_rnnt" }, recorder.fn));
    await stopAmbient(state, recorder.fn);
    assert.deepEqual(recorder.calls, [{ method: "POST", url: "/api/ambient/stop", body: { revoke_grant: true } }]);
    // Never use an unknown contract, even if its snapshot reports a grant.
    await assert.rejects(() => stopAmbient({ ...state, capabilities: { ambient: { version: "2.0", available: false } } }, recorder.fn));
  }
});

test("waiting for eligible context is a neutral paused state with a revocable grant", async () => {
  const state = {
    capabilities: { ambient: { version: "1.0", available: true } },
    ambient: { enabled: true, grant_active: true, state: "paused", pause_reason: "waiting_for_context" },
  };
  const recorder = makeRecorder();
  assert.equal(ambientStateLabel(state.ambient), "пауза: Ожидается допустимый контекст");
  assert.equal(isAmbientActive(state), true);
  await stopAmbient(state, recorder.fn);
  assert.deepEqual(recorder.calls, [{ method: "POST", url: "/api/ambient/stop", body: { revoke_grant: true } }]);
});


test("audible opt-in refuses LAN, missing voice, or stale scope, and explicitly sends local voice mode", async () => {
  const scope = {profile:"owner",engine:"live",route_generation:9,audience_generation:3};
  const capability = {available:true,version:"1.0",audible:true,audible_route:"local_rnnt",audible_tts:"local_espeak",
    scope_bound_consent:true,mode:"silent_pilot",consent_scope:scope,stt_providers:[
      {id:"local_rnnt",destination:"on-device"},{id:"vosk_lan",destination:"LAN"}]};
  const state = {active:"owner",profiles:[{id:"owner",engine:"live"}],ambient:{consent_scope:scope},capabilities:{ambient:capability}};
  const rec=makeRecorder();
  const fields={expected_profile:"owner",expected_engine:"live",route_generation:9,audience_generation:3,expected_stt_destination:"on-device"};
  const base={ttl_minutes:15,consent_ack:true,audible:true,stt_provider:"local_rnnt",...fields};
  await assert.rejects(() => enableAmbient(state,{...base,stt_provider:"vosk_lan",expected_stt_destination:"LAN"},rec.fn));
  await assert.rejects(() => enableAmbient({...state,capabilities:{ambient:{...capability,audible:false}}},base,rec.fn));
  await assert.rejects(() => enableAmbient(state,{...base,audience_generation:4},rec.fn));
  assert.equal(rec.calls.length,0);
  await enableAmbient(state,base,rec.fn);
  assert.deepEqual(rec.calls[0].body,{ttl_minutes:15,consent_ack:true,stt_provider:"local_rnnt",...fields,silent_pilot:false,audible_tts:"local_espeak"});
});

test("TinyASR setup requires explicit offline confirmation, exact bytes and no active ambient grant",async()=>{
  const {tinyAsrSetup,installTinyAsrPackage,testTinyAsrPackage}=await import("./ambientApi.js");
  const info={package:"tinyasr-v10-ru-20261227",bytes:9,state:"package_missing"};
  const base={capabilities:{ambient:{version:"1.0",tinyasr:info}},ambient:{grant_active:false}};
  assert.equal(tinyAsrSetup(base),info);
  const uploadCalls=[];let upload=async(...args)=>{uploadCalls.push(args);return {ok:true,capability:{tinyasr:{state:"selftest_required"}},ambient:{grant_active:false}};};
  await assert.rejects(()=>installTinyAsrPackage(base,{size:9},false,false,upload));
  await assert.rejects(()=>installTinyAsrPackage(base,{size:8},true,false,upload));
  await assert.rejects(()=>installTinyAsrPackage({...base,ambient:{grant_active:true}},{size:9},true,false,upload));
  await installTinyAsrPackage(base,{size:9},true,false,upload);assert.equal(uploadCalls[0][3].extraHeaders["X-Jarvis-Tinyasr-Package"],"install-v1");
  const installed={...base,capabilities:{ambient:{version:"1.0",tinyasr:{...info,state:"selftest_required"}}}};
  await assert.rejects(()=>installTinyAsrPackage(installed,{size:9},true,false,upload));
  const rec=makeRecorder({ok:true,test:{pass:false},capability:{tinyasr:{state:"selftest_required"}},ambient:{grant_active:false}});
  await assert.rejects(()=>testTinyAsrPackage(installed,false,rec.fn));await assert.rejects(()=>testTinyAsrPackage(base,true,rec.fn));
  await testTinyAsrPackage(installed,true,rec.fn);assert.deepEqual(rec.calls[0].body,{confirm_offline_test:true});
});

test("TinyASR audible route remains explicit and cannot substitute for LAN", async()=>{
  const state={active:"p1",profiles:[{id:"p1",engine:"test"}],capabilities:{ambient:{version:"1.0",available:true,mode:"silent_pilot",scope_bound_consent:true,consent_scope:{profile:"p1",engine:"test",route_generation:1,audience_generation:2},audible:true,audible_tts:"local_espeak",audible_route:"local_rnnt",audible_routes:["local_rnnt","local_tinyasr"],stt_providers:[{id:"local_rnnt",destination:"on-device"},{id:"local_tinyasr",destination:"on-device-pinned"},{id:"vosk_lan",destination:"LAN"}]}}};
  const rec=makeRecorder();const fields={expected_profile:"p1",expected_engine:"test",route_generation:1,audience_generation:2};
  await enableAmbient(state,{ttl_minutes:15,consent_ack:true,audible:true,stt_provider:"local_tinyasr",...fields,expected_stt_destination:"on-device-pinned"},rec.fn);
  assert.equal(rec.calls[0].body.stt_provider,"local_tinyasr");assert.equal(rec.calls[0].body.audible_tts,"local_espeak");
  await assert.rejects(()=>enableAmbient(state,{ttl_minutes:15,consent_ack:true,audible:true,stt_provider:"vosk_lan",...fields,expected_stt_destination:"LAN"},rec.fn));
});

test("local TTS setup requires explicit offline confirmation, exact bytes and no active ambient grant",async()=>{
  const {localTtsSetup,installLocalTtsPackage,testLocalTtsPackage}=await import("./ambientApi.js");
  const info={package:"tts-v10-ru-20261227",bytes:9,state:"package_missing"};
  const base={capabilities:{ambient:{version:"1.0",tts:info}},ambient:{grant_active:false}};
  assert.equal(localTtsSetup(base),info);
  const uploadCalls=[];let upload=async(...args)=>{uploadCalls.push(args);return {ok:true,capability:{tts:{state:"selftest_required"}},ambient:{grant_active:false}};};
  await assert.rejects(()=>installLocalTtsPackage(base,{size:9},false,false,upload));
  await assert.rejects(()=>installLocalTtsPackage(base,{size:8},true,false,upload));
  await assert.rejects(()=>installLocalTtsPackage({...base,ambient:{grant_active:true}},{size:9},true,false,upload));
  await installLocalTtsPackage(base,{size:9},true,false,upload);assert.equal(uploadCalls[0][3].extraHeaders["X-Jarvis-Ambient-Tts-Package"],"install-v1");
  const installed={...base,capabilities:{ambient:{version:"1.0",tts:{...info,state:"selftest_required"}}}};
  await assert.rejects(()=>installLocalTtsPackage(installed,{size:9},true,false,upload));
  const rec=makeRecorder({ok:true,test:{pass:false},capability:{tts:{state:"selftest_required"}},ambient:{grant_active:false}});
  await assert.rejects(()=>testLocalTtsPackage(installed,false,rec.fn));await assert.rejects(()=>testLocalTtsPackage(base,true,rec.fn));
  await testLocalTtsPackage(installed,true,rec.fn);assert.deepEqual(rec.calls[0].body,{confirm_offline_test:true});
});
