import test from "node:test";
import assert from "node:assert/strict";
import { activeCommitments, canViewCommitments, completeCommitment, draftPayload, newDraftIdentity,
  proposeCommitment, confirmCommitment, cancelPendingCommitment, commitmentRouteGeneration, draftReadbackMatches,
  newCommitmentEventId, rescheduleActiveCommitment, activeRescheduleReadbackMatches, closeActiveCommitment,
  shouldRefreshCommitmentOffers, armCommitmentVoice, reviewVoiceCommitment, revokeCommitmentVoice } from "./commitmentsApi.js";

test("only a visible, already open owner list refreshes pending real timer receipts", () => {
  const state = { active: "fixture", commitments_panel_allowed: true,
    capabilities: { commitments: { version: "1.0", available: true, panel_only: true, live_panel_offers: true } } };
  const row = { status: "active", reminderConsent: true, dueMs: 1800000000000, offerDue: false };
  const ready = { open: true, visible: true, busy: false };
  assert.equal(shouldRefreshCommitmentOffers(state, [row], ready), true);
  for (const scope of [{ open: false }, { visible: false }, { busy: true }]) {
    assert.equal(shouldRefreshCommitmentOffers(state, [row], { ...ready, ...scope }), false);
  }
  for (const access of [{ commitments_panel_allowed: false }, { private_mode: { active: true } }, { audience: "guest" }]) {
    assert.equal(shouldRefreshCommitmentOffers({ ...state, ...access }, [row], ready), false);
  }
  for (const lifecycle of [{ status: "pending" }, { reminderConsent: false }, { offerDue: true }, { dueMs: null }]) {
    assert.equal(shouldRefreshCommitmentOffers(state, [{ ...row, ...lifecycle }], ready), false);
  }
  assert.equal(shouldRefreshCommitmentOffers(state, [], ready), false);
  assert.equal(shouldRefreshCommitmentOffers({ ...state, capabilities: { commitments: {
    version: "1.0", available: true, panel_only: true,
  } } }, [row], ready), false, "older cores never gain polling implicitly");
});

test("only owner-initiated commitment reads can show pending or active rows for the active profile", async (t) => {
  const state = { active: "fixture", capabilities: { commitments: { version: "1.0", available: true } } };
  const entry = { id: "fixture-1", profile: "fixture", goal: "Synthetic approved goal", status: "active", due_at_ms: 1920000000000, timezone: "UTC", timer_ref: "internal" };
  const req = t.mock.method(globalThis, "fetch", async () => new Response(JSON.stringify({ commitments: [
    entry, { ...entry, id: "foreign", profile: "other" }, { ...entry, id: "completed", status: "completed" },
    { ...entry, id: "pending", status: "pending", due_at_ms: 1920000000001 },
  ] })));
  for (const blocked of [
    { active: "fixture" }, { ...state, audience: "guest" }, { ...state, audience: "unknown" },
    { ...state, private_mode: { active: true } }, { ...state, capabilities: { commitments: { version: "2.0", available: true } } },
  ]) {
    assert.equal(canViewCommitments(blocked), false);
    await assert.rejects(() => activeCommitments(blocked));
  }
  assert.equal(req.mock.calls.length, 0);
  const items = await activeCommitments(state);
  assert.equal(req.mock.calls[0].arguments[0], "/api/commitments?profile=fixture");
  assert.equal(req.mock.calls[0].arguments[1].method, "GET");
  assert.equal(req.mock.calls[0].arguments[1].credentials, "same-origin");
  assert.deepEqual(items.map(i => i.id), ["fixture-1", "pending"]);
  assert.equal(Object.hasOwn(items[0], "timer_ref"), false);
});


test("due offers appear only for a consented active owner row, with no reminder body", async (t) => {
  const state = { active: "fixture", audience: "owner_only", capabilities: {
    commitments: { version: "1.0", available: true, panel_only: true },
  } };
  const entry = {
    id: "due", profile: "fixture", goal: "Synthetic approved goal", status: "active",
    due_at_ms: 1920000000000, last_sent_at_ms: 1920000000001, help_offered: true, reminder_consent: true,
  };
  t.mock.method(globalThis, "fetch", async () => new Response(JSON.stringify({ commitments: [
    entry, { ...entry, id: "unconsented", reminder_consent: false },
    { ...entry, id: "pending", status: "pending" }, { ...entry, id: "moved", due_at_ms: 1920000000050 },
    { ...entry, id: "other", profile: "different" },
  ] })));
  const items = await activeCommitments(state);
  assert.deepEqual(items.filter(i => i.offerDue).map(i => i.id), ["due"]);
  assert.equal(Object.hasOwn(items[0], "last_sent_at_ms"), false);
  assert.equal(items.find(i => i.id === "due").reminderConsent, true);
  assert.equal(items.find(i => i.id === "unconsented").reminderConsent, false);
});

test("typed drafts are owner-scoped, contain a local civil deadline and cannot self-confirm", async (t) => {
  const state = { active: "fixture", settings: { timezone: "Europe/Moscow" }, capabilities: {
    commitments: { version: "1.0", available: true, panel_only: true },
  } };
  const draft = { ...newDraftIdentity(), goal: "  Synthetic presentation  ", dueLocal: "2027-02-01T18:00", timeZone: "Europe/Moscow" };
  const pending = { id: draft.id, goal: draft.goal.trim(), dueMs: 1801500000000, timeZone: draft.timeZone, status: "pending" };
  const requests = [];
  t.mock.method(globalThis, "fetch", async (path, req) => {
    assert.equal(path, "/api/commitments");
    const body = JSON.parse(req.body); requests.push(body);
    if (body.action === "propose") return new Response(JSON.stringify({ ok: true, draft_only: true,
      result: { commitment: { id: body.id, profile: "fixture", status: "pending", reminder_consent: false, timer_ref: null } } }));
    if (body.action === "confirm") return new Response(JSON.stringify({ ok: true, timers_synced: true,
      result: { commitment: { id: body.id, profile: "fixture", status: "active", reminder_consent: true } } }));
    return new Response(JSON.stringify({ ok: true }));
  });
  await assert.rejects(() => proposeCommitment({ ...state, audience: "guest" }, draft));
  await assert.rejects(() => proposeCommitment({ ...state, private_mode: { active: true } }, draft));
  await assert.rejects(() => proposeCommitment({ ...state, settings: { timezone: "UTC" } }, draft));
  await assert.rejects(() => confirmCommitment(state, pending, false));
  await assert.rejects(() => confirmCommitment({ ...state, audience: "household" }, pending, true));
  await assert.rejects(() => confirmCommitment(state, { ...pending, status: "active" }, true));
  await assert.rejects(() => confirmCommitment(state, { ...pending, timeZone: "" }, true));
  assert.equal(requests.length, 0);
  assert.equal(await proposeCommitment(state, draft), draft.id);
  assert.deepEqual(requests[0], { action: "propose", expected_profile: "fixture", id: draft.id, event_id: draft.event_id,
    goal: "Synthetic presentation", due_local: "2027-02-01T18:00", timezone: "Europe/Moscow" });
  assert.equal(requests[0].consent, undefined);
  // Retrying the exact pending request uses the same opaque ids.
  assert.equal(await proposeCommitment(state, draft), draft.id);
  assert.deepEqual(requests[0], requests[1]);
  assert.equal(await confirmCommitment(state, pending, true), true);
  assert.equal(requests[2].action, "confirm");
  assert.equal(requests[2].consent, true);
  assert.equal(requests[2].goal, undefined);
  assert.equal(requests[2].expected_profile, "fixture");
  assert.deepEqual(requests[2].expected_draft, { goal: "Synthetic presentation", due_at_ms: pending.dueMs, timezone: pending.timeZone });
  await cancelPendingCommitment(state, pending);
  assert.equal(requests[3].action, "cancel");
  assert.equal(requests[3].consent, undefined);
  assert.throws(() => draftPayload(state, { ...draft, goal: "bad\nline" }));
});

test("station clock and route generation reject expired/stale drafts, retries use stable event ids", async (t) => {
  const state = { active: "p1", settings: { timezone: "UTC" }, capabilities: {
    commitments: { version: "1.0", available: true, panel_only: true }, manual_focus: { version: "1.0", available: true },
  }, manual_focus: { profile: "p1", route_generation: 7 } };
  const row = { id: "expired", profile: "p1", goal: "fixture", status: "pending", due_at_ms: 1000, timezone: "UTC" };
  const calls = [];
  t.mock.method(globalThis, "fetch", async (path, req) => {
    if (req.method === "GET") return new Response(JSON.stringify({ commitments: [row], route_generation: 7, server_now_ms: 1000 }));
    const body = JSON.parse(req.body); calls.push(body);
    return new Response(JSON.stringify({ ok: true, timers_synced: false, result: { commitment: {
      id: body.id, profile: "p1", status: "active", reminder_consent: true,
    } } }));
  });
  const [expired] = await activeCommitments(state);
  assert.equal(expired.expired, true, "use station time equal to deadline, not browser clock");
  await assert.rejects(() => confirmCommitment(state, expired, true));
  assert.equal(calls.length, 0);
  const pending = { ...expired, expired: false, dueMs: 2000 };
  for (let i=0;i<2;i++) await confirmCommitment(state, pending, true);
  assert.equal(calls[0].event_id, calls[1].event_id, "retry exact consent event");
  assert.equal(calls[0].expected_route_generation, 7);
  for (let i=0;i<2;i++) await cancelPendingCommitment(state, expired);
  assert.equal(calls[2].event_id, calls[3].event_id, "expired draft can be cancelled idempotently");
  const restored = { ...state, manual_focus: { profile: "p1", route_generation: 9 } };
  assert.equal(commitmentRouteGeneration(restored), 9);
  await assert.rejects(() => activeCommitments(restored), /Профиль изменился/);
  assert.equal(canViewCommitments({ ...state, manual_focus: { profile: "p2", route_generation: 8 } }), false);
});

test("complete sends an explicit owner-scoped mutation, never called for guests", async (t) => {
  const state = { active: "fixture", audience: "owner_only", capabilities: {
    commitments: { version: "1.0", available: true, panel_only: true },
  } };
  const req = t.mock.method(globalThis, "fetch", async () => new Response(JSON.stringify({ ok: true, timers_synced: false })));
  await assert.rejects(() => completeCommitment({ ...state, audience: "guest" }, "slides"));
  await assert.rejects(() => completeCommitment(state, "foreign:slides"));
  assert.equal(req.mock.calls.length, 0);
  assert.equal(await completeCommitment(state, "slides"), false);
  assert.equal(req.mock.calls[0].arguments[0], "/api/commitments");
  const { method, body } = req.mock.calls[0].arguments[1];
  assert.equal(method, "POST");
  const mutation = JSON.parse(body);
  assert.match(mutation.event_id, /^panel-[a-f0-9]{32}$/);
  assert.deepEqual({ ...mutation, event_id: null }, {
    action: "complete", id: "slides", expected_profile: "fixture", event_id: null,
  });
});

test("lost proposal ACK readback cannot erase a newly edited or replaced draft", () => {
  const attempt = { id: "draft-1", goal: "Synthetic goal", dueLocal: "2027-02-01T18:00", timeZone: "UTC" };
  const row = { id: attempt.id, goal: attempt.goal, status: "pending", timeZone: attempt.timeZone, reminderConsent: false,
    dueMs: Date.parse("2027-02-01T18:00:00Z") };
  assert.equal(draftReadbackMatches(attempt, { ...attempt }, [row]), true);
  for (const edit of [{ goal: "new goal" }, { dueLocal: "2027-02-01T19:00" }, { timeZone: "Europe/Moscow" }, { id: "draft-2" }, { id: undefined }]) {
    assert.equal(draftReadbackMatches(attempt, { ...attempt, ...edit }, [row]), false);
  }
  for (const item of [{ ...row, goal: "another" }, { ...row, status: "active" }, { ...row, reminderConsent: true }, { ...row, reminderConsent: undefined }, { ...row, timeZone: "Europe/Moscow" }]) {
    assert.equal(draftReadbackMatches(attempt, attempt, [item]), false);
  }
  assert.equal(draftReadbackMatches(attempt, attempt, undefined), false);
  for (const dueMs of [undefined, null, row.dueMs + 3600000, row.dueMs + 1000, row.dueMs + 1]) {
    assert.equal(draftReadbackMatches(attempt, attempt, [{ ...row, dueMs }]), false);
  }
  const moscow = { ...attempt, timeZone: "Europe/Moscow" };
  assert.equal(draftReadbackMatches(moscow, moscow, [{ ...row, timeZone: moscow.timeZone,
    dueMs: Date.parse("2027-02-01T15:00:00Z") }]), true);
  assert.equal(draftReadbackMatches(moscow, moscow, [{ ...row, timeZone: moscow.timeZone }]), false);
  const fold = { ...attempt, dueLocal: "2027-10-31T02:30", timeZone: "Europe/Berlin" };
  for (const instant of ["2027-10-31T00:30:00Z", "2027-10-31T01:30:00Z"]) {
    assert.equal(draftReadbackMatches(fold, fold, [{ ...row, timeZone: fold.timeZone, dueMs: Date.parse(instant) }]), false);
  }
});

test("active reschedule requires owner scope, station civil time, exact reviewed old row and exact acknowledgement", async t => {
  const state = { active: "p1", audience: "owner_only", settings: { timezone: "Europe/Moscow" }, capabilities: {
    commitments: { version: "1.0", available: true, panel_only: true }, manual_focus: { version: "1.0", available: true },
  }, manual_focus: { profile: "p1", route_generation: 7 } };
  const item = { id: "task", goal: "Synthetic goal", status: "active", reminderConsent: true,
    dueMs: Date.parse("2027-02-01T10:00:00Z"), timeZone: "UTC" };
  const local = "2027-02-02T18:00", zone = "Europe/Moscow", eventId = newCommitmentEventId();
  const absolute = Date.parse("2027-02-02T15:00:00Z");
  let response = { id: item.id, goal: item.goal, profile: "p1", status: "active", reminder_consent: true,
    due_at_ms: absolute, timezone: zone };
  const calls = [];
  t.mock.method(globalThis, "fetch", async (_, req) => {
    calls.push(JSON.parse(req.body));
    return new Response(JSON.stringify({ ok: true, timers_synced: true, result: { commitment: response } }));
  });
  for (const blocked of [{ ...state, audience: "guest" }, { ...state, private_mode: { active: true } },
    { ...state, manual_focus: { profile: "other", route_generation: 7 } }])
    await assert.rejects(() => rescheduleActiveCommitment(blocked, item, local, zone, eventId));
  await assert.rejects(() => rescheduleActiveCommitment(state, item, local, "UTC", eventId));
  await assert.rejects(() => rescheduleActiveCommitment(state, { ...item, reminderConsent: false }, local, zone, eventId));
  assert.equal(calls.length, 0);
  const result = await rescheduleActiveCommitment(state, item, local, zone, eventId);
  assert.equal(result.row.dueMs, absolute); assert.equal(result.timersSynced, true);
  assert.deepEqual(calls[0], { action: "reschedule", id: item.id, expected_profile: "p1", expected_route_generation: 7,
    expected_active: { goal: item.goal, due_at_ms: item.dueMs, timezone: "UTC" }, event_id: eventId,
    due_local: local, timezone: zone });
  await rescheduleActiveCommitment(state, item, local, zone, eventId);
  assert.deepEqual(calls[1], calls[0]);
  response = { ...response, due_at_ms: absolute + 3600000 };
  await assert.rejects(() => rescheduleActiveCommitment(state, item, local, zone, eventId), /точный новый срок/);
  assert.equal(activeRescheduleReadbackMatches(item, local, zone, result.row), true);
  for (const wrong of [{ ...result.row, dueMs: absolute + 1 }, { ...result.row, goal: "other" },
    { ...result.row, timeZone: "UTC" }, { ...result.row, status: "pending" }, { ...result.row, reminderConsent: false }])
    assert.equal(activeRescheduleReadbackMatches(item, local, zone, wrong), false);
});

test("cancel/delete active row are separate explicit owner confirmations, each guarded by reviewed exact data", async t => {
  const state = { active: "p1", audience: "owner_only", capabilities: {
    commitments: { version: "1.0", available: true, panel_only: true },
  } };
  const row = { id: "task", goal: "Synthetic goal", status: "active", reminderConsent: true, dueMs: 2000, timeZone: "UTC" };
  const eventId = newCommitmentEventId(), calls = [];
  let ok = true;
  t.mock.method(globalThis, "fetch", async (_, req) => {
    calls.push(JSON.parse(req.body)); return new Response(JSON.stringify({ ok, timers_synced: true }));
  });
  for (const action of ["cancel", "delete"]) {
    await assert.rejects(() => closeActiveCommitment(state, row, action, false, eventId));
    await assert.rejects(() => closeActiveCommitment({ ...state, audience: "guest" }, row, action, true, eventId));
    await assert.rejects(() => closeActiveCommitment(state, { ...row, dueMs: null }, action, true, eventId));
  }
  assert.equal(calls.length, 0);
  for (const action of ["cancel", "delete"]) {
    const id = newCommitmentEventId();
    assert.equal(await closeActiveCommitment(state, row, action, true, id), true);
    assert.deepEqual(calls.at(-1), { action, id: row.id, expected_profile: "p1",
      expected_active: { goal: row.goal, due_at_ms: row.dueMs, timezone: row.timeZone }, event_id: id });
  }
  ok = false;
  await assert.rejects(() => closeActiveCommitment(state, row, "delete", true, newCommitmentEventId()), /не подтвердил/);
});


test("voice windows and exact row review are explicit, bounded and do not mutate a timer", async t => {
  const state = { active: "owner", audience: "owner_only", capabilities: {
    commitments: { version: "1.0", available: true, owner_voice_window: true, panel_only: true },
    manual_focus: { version: "1.0", available: true },
  }, manual_focus: { profile: "owner", route_generation: 19 } };
  const windowId = "a".repeat(32);
  const calls = [];
  const req = t.mock.method(globalThis, "fetch", async (_, args) => {
    calls.push(JSON.parse(args.body));
    return new Response(JSON.stringify({ ok: true, window_id: windowId, seconds: 90 }));
  });
  await assert.rejects(() => armCommitmentVoice(state, false));
  await assert.rejects(() => armCommitmentVoice({ ...state, audience: "guest" }, true));
  await assert.rejects(() => armCommitmentVoice({ ...state, private_mode: { active: true } }, true));
  assert.equal(req.mock.calls.length, 0);
  assert.equal(await armCommitmentVoice(state, true), windowId);
  assert.deepEqual(calls[0], { action: "voice_arm", alone: true, expected_profile: "owner", expected_route_generation: 19 });
  const item = { id: "draft", goal: "Synthetic slides", dueMs: 1798423200000, timeZone: "UTC", status: "pending",
    voiceReview: { windowId, kind: "reminder", acknowledged: false } };
  await assert.rejects(() => reviewVoiceCommitment(state, item, "b".repeat(32)));
  await reviewVoiceCommitment(state, item, windowId);
  assert.deepEqual(calls[1], { action: "voice_review", window_id: windowId, id: "draft", kind: "reminder", consent: true,
    reviewed: { goal: item.goal, due_at_ms: item.dueMs, timezone: item.timeZone }, expected_profile: "owner", expected_route_generation: 19 });
  await revokeCommitmentVoice(windowId);
  assert.deepEqual(calls[2], { action: "voice_revoke", window_id: windowId });
  assert.equal(calls.length, 3);
});
