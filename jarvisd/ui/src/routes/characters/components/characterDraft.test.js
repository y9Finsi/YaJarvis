import assert from "node:assert/strict";
import { test } from "node:test";
import { CHARACTER_MAX_BYTES, canSaveCharacter, characterBytes } from "./characterDraft.js";

test("character validation uses UTF-8 bytes of the actual submitted text", () => {
  assert.equal(characterBytes("  Привет 😊  "), 17);
  assert.equal(characterBytes("я".repeat(10_000)), CHARACTER_MAX_BYTES);
  assert.equal(canSaveCharacter(" Тест ", CHARACTER_MAX_BYTES), true);
  assert.equal(canSaveCharacter(" Тест ", CHARACTER_MAX_BYTES + 2), false);
  assert.equal(canSaveCharacter(" ", 1), false);
  assert.equal(canSaveCharacter("X".repeat(41), 1), false);
  assert.equal(canSaveCharacter("X", 0), false);
});
