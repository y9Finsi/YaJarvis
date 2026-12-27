import test from "node:test";
import assert from "node:assert/strict";
import { activeCommitments, canViewCommitments, completeCommitment, draftPayload, newDraftIdentity,
  proposeCommitment, confirmCommitment, cancelPendingCommitment, commitmentRouteGeneration, draftReadbackMatches } from "./commitmentsApi.js";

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
  const row = { id: attempt.id, goal: attempt.goal, status: "pending", timeZone: attempt.timeZone, reminderConsent: false };
  assert.equal(draftReadbackMatches(attempt, { ...attempt }, [row]), true);
  for (const edit of [{ goal: "new goal" }, { dueLocal: "2027-02-01T19:00" }, { timeZone: "Europe/Moscow" }, { id: "draft-2" }, { id: undefined }]) {
    assert.equal(draftReadbackMatches(attempt, { ...attempt, ...edit }, [row]), false);
  }
  for (const item of [{ ...row, goal: "another" }, { ...row, status: "active" }, { ...row, reminderConsent: true }, { ...row, reminderConsent: undefined }, { ...row, timeZone: "Europe/Moscow" }]) {
    assert.equal(draftReadbackMatches(attempt, attempt, [item]), false);
  }
  assert.equal(draftReadbackMatches(attempt, attempt, undefined), false);
});
