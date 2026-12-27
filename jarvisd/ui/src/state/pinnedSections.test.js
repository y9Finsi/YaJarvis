import test from "node:test";
import assert from "node:assert/strict";
import { get } from "svelte/store";
import { PIN_KEY, loadPinnedSections, pinnedSections, pinnedStockHref, togglePinnedSection } from "./pinnedSections.js";

test("Stock to Quasar preserves the existing pin storage for native and plugin pages", () => {
  const data = new Map([[PIN_KEY, '["/memory","/plugins/orbit","/memory",null]']]);
  const storage = { getItem: (key) => data.get(key), setItem: (key, value) => data.set(key, value) };
  loadPinnedSections(storage);
  assert.deepEqual(get(pinnedSections), ["/memory", "/plugins/orbit"]);
  togglePinnedSection("/memory", storage);
  togglePinnedSection("/speaker#audio", storage);
  pinnedSections.set([]);
  loadPinnedSections(storage);
  assert.deepEqual(get(pinnedSections), ["/plugins/orbit", "/speaker#audio"]);
  assert.equal(pinnedStockHref("/speaker#audio"), "/speaker?pin#audio");
  assert.equal(pinnedStockHref("/plugins/orbit"), "/plugins/orbit?pin");
});
