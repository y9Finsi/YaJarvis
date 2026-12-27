import test from "node:test";
import assert from "node:assert/strict";
import { activeCommitments, canViewCommitments, completeCommitment } from "./commitmentsApi.js";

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
