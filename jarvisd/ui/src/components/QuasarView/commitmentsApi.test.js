import test from "node:test";
import assert from "node:assert/strict";
import { activeCommitments, canViewCommitments } from "./commitmentsApi.js";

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
  assert.equal(req.mock.calls[0].arguments[0], "/api/commitments");
  assert.equal(req.mock.calls[0].arguments[1].method, "GET");
  assert.equal(req.mock.calls[0].arguments[1].credentials, "same-origin");
  assert.deepEqual(items.map(i => i.id), ["fixture-1", "pending"]);
  assert.equal(Object.hasOwn(items[0], "timer_ref"), false);
});
