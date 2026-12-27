import test from "node:test";
import assert from "node:assert/strict";
import { openProfileBeforeActivation } from "./paths.js";

test("refusing to discard an edited profile cannot activate another assistant", async () => {
  for (const reason of ["navigation cancelled", "navigation aborted"]) {
    assert.equal(await openProfileBeforeActivation("p2", () => "p1", async () => {
      throw new Error(reason);
    }), false);
  }
});

test("activation can proceed after reaching the requested editor, or without leaving chat", async () => {
  let editingId = "p1";
  const navigate = async (path, opts) => {
    assert.equal(path, "/profiles/p2");
    assert.equal(opts.keepFocus, true);
    editingId = "p2";
  };
  assert.equal(await openProfileBeforeActivation("p2", () => editingId, navigate), true);
  assert.equal(await openProfileBeforeActivation("p2", () => undefined, () => assert.fail("chat should not navigate")), true);
  assert.equal(await openProfileBeforeActivation("p2", () => "p1", async () => {}), false);
});
