import test from "node:test";
import assert from "node:assert/strict";
import { memoryDraftChanged, memoryScope, scopedMemoryBody, scopedMemoryQuery } from "./memoryScope.js";

test("edits and archive actions keep the scope served, not the current default", () => {
  const served = memoryScope({ profile_id: "old profile", settings: { separate: true } }, "new-profile");
  assert.deepEqual(scopedMemoryBody(served, { summary: "edited" }), { summary: "edited", expected_profile: "old profile" });
  assert.equal(new URLSearchParams(scopedMemoryQuery(served, { all: "1" })).get("expected_profile"), "old profile");
  assert.equal(scopedMemoryQuery(""), "expected_profile=");
  assert.equal(memoryScope({ settings: { separate: true } }, "old-profile"), "old-profile");
});

test("all kinds of memory drafts are tracked without marking untouched fields", () => {
  assert.equal(memoryDraftChanged(" нового факта ", null, ""), true);
  for (const kind of ["fact", "summary", "month"]) {
    assert.equal(memoryDraftChanged("", { kind, original: "first" }, "updated"), true);
    assert.equal(memoryDraftChanged("", { kind, original: "first" }, "first"), false);
  }
  assert.equal(memoryDraftChanged("", { kind: "fact", original: " first " }, "first"), false);
});
