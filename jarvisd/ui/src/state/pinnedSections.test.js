import test from "node:test";
import assert from "node:assert/strict";
import { get } from "svelte/store";
import { PIN_KEY, loadPinnedSections, pinnedSections, pinnedStockHref, togglePinnedSection, movePinnedSection, restorePinnedSection } from "./pinnedSections.js";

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

test("reordering and undo persist in the existing pin store across reloads", () => {
  let value = '["/memory","/plugins/orbit","/speaker#audio"]';
  const storage = { getItem:()=>value,setItem:(_,next)=>value=next };
  loadPinnedSections(storage);
  movePinnedSection("/speaker#audio","/plugins/orbit",storage);
  togglePinnedSection("/memory",storage);
  restorePinnedSection("/memory",0,storage);
  pinnedSections.set([]);loadPinnedSections(storage);
  assert.deepEqual(get(pinnedSections),["/memory","/speaker#audio","/plugins/orbit"]);
});
