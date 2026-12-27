import test from "node:test";
import assert from "node:assert/strict";
import { get } from "svelte/store";
import {
  PIN_KEY,
  loadPinnedSections,
  movePinnedSection,
  pinKey,
  pinnedSections,
  pinnedStockHref,
  resolvePinnedEntries,
  restorePinnedSection,
  samePinUrl,
  togglePinnedSection,
} from "./pinnedSections.js";

function memoryStorage(initial = {}) {
  const data = new Map(Object.entries(initial));
  return {
    data,
    getItem: (key) => (data.has(key) ? data.get(key) : null),
    setItem: (key, value) => data.set(key, String(value)),
  };
}

test("Stock to Quasar preserves the existing pin storage for native and plugin pages", () => {
  const storage = memoryStorage({ [PIN_KEY]: '["/memory","/plugins/orbit","/memory",null,""]' });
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
  const storage = memoryStorage({ [PIN_KEY]: '["/memory","/plugins/orbit","/speaker#audio"]' });
  loadPinnedSections(storage);
  movePinnedSection("/speaker#audio", "/plugins/orbit", storage);
  togglePinnedSection("/memory", storage);
  restorePinnedSection("/memory", 0, storage);
  pinnedSections.set([]);
  loadPinnedSections(storage);
  assert.deepEqual(get(pinnedSections), ["/memory", "/speaker#audio", "/plugins/orbit"]);
});

test("pins compare by full URL (pathname + query + hash)", () => {
  assert.equal(samePinUrl("/speaker#audio", "/speaker#alice"), false);
  assert.equal(samePinUrl("/speaker#audio", "/speaker#audio"), true);
  assert.equal(
    samePinUrl("/home-assistant?scenario=morning#scenarios", "/home-assistant?scenario=night#scenarios"),
    false
  );
  assert.equal(pinKey(" /home-assistant?scenario=1#scenarios "), "/home-assistant?scenario=1#scenarios");

  const storage = memoryStorage();
  pinnedSections.set([]);
  togglePinnedSection("/speaker#audio", storage);
  togglePinnedSection("/speaker#alice", storage);
  togglePinnedSection("/home-assistant?scenario=morning#scenarios", storage);
  togglePinnedSection("/home-assistant?scenario=night#scenarios", storage);
  assert.deepEqual(get(pinnedSections), [
    "/speaker#audio",
    "/speaker#alice",
    "/home-assistant?scenario=morning#scenarios",
    "/home-assistant?scenario=night#scenarios",
  ]);

  togglePinnedSection("/speaker#audio", storage);
  assert.deepEqual(get(pinnedSections), [
    "/speaker#alice",
    "/home-assistant?scenario=morning#scenarios",
    "/home-assistant?scenario=night#scenarios",
  ]);

  const entries = [
    ["Колонка", "Звук", "/speaker#audio", "speaker"],
    ["Колонка", "Алиса и Джарвис", "/speaker#alice", "mic"],
    ["Расширения", "Сценарий утро", "/home-assistant?scenario=morning#scenarios", "home"],
    ["Расширения", "Сценарий ночь", "/home-assistant?scenario=night#scenarios", "home"],
  ];
  const resolved = resolvePinnedEntries(get(pinnedSections), entries, { hasData: true, loading: false, error: "" });
  assert.deepEqual(resolved.visible.map((item) => item.href), [
    "/speaker#alice",
    "/home-assistant?scenario=morning#scenarios",
    "/home-assistant?scenario=night#scenarios",
  ]);
});

test("plugin pins survive temporary API errors and unloaded states, but hide after confirmed removal", () => {
  const longName = "Очень длинное название установленного плагина для управления умным домом";
  const saved = ["/memory", "/plugins/smart-home", "/plugins/removed-one"];
  const baseEntries = [["Ассистент", "Память", "/memory", "read"]];
  const withSmartHome = [...baseEntries, ["Плагины", longName, "/plugins/smart-home", "puzzle"]];

  // Unloaded inventory: keep plugin pins visible with pending status instead of dropping them.
  const unloaded = resolvePinnedEntries(saved, baseEntries, { hasData: false, loading: false, error: "" });
  assert.equal(unloaded.visible.length, 3);
  assert.equal(unloaded.visible[1].unavailable, true);
  assert.equal(unloaded.visible[1].statusText, "проверка…");
  assert.deepEqual(unloaded.removedPluginHrefs, []);

  // API error (with or without stale data): keep missing plugin pins intact.
  const failed = resolvePinnedEntries(saved, withSmartHome, { hasData: true, loading: false, error: "503 Service Unavailable" });
  assert.equal(failed.visible.length, 3);
  assert.equal(failed.visible[1].label, longName);
  assert.equal(failed.visible[1].unavailable, false);
  assert.equal(failed.visible[2].unavailable, true);
  assert.equal(failed.visible[2].statusText, "нет связи");
  assert.deepEqual(failed.removedPluginHrefs, []);

  // Confirmed successful load without removed-one: do not display a broken link.
  const confirmed = resolvePinnedEntries(saved, withSmartHome, { hasData: true, loading: false, error: "" });
  assert.deepEqual(confirmed.visible.map((item) => item.href), ["/memory", "/plugins/smart-home"]);
  assert.equal(confirmed.visible[1].label, longName);
  assert.deepEqual(confirmed.removedPluginHrefs, ["/plugins/removed-one"]);
});

test("distinct URL variants of a plugin do not collide when resolving", () => {
  const entries = [["Плагины", "Орбита", "/plugins/orbit", "puzzle"]];
  const saved = ["/plugins/orbit", "/plugins/orbit#settings"];
  const confirmed = resolvePinnedEntries(saved, entries, { hasData: true, loading: false, error: "" });
  assert.deepEqual(confirmed.visible.map((item) => item.href), ["/plugins/orbit"]);
  assert.deepEqual(confirmed.removedPluginHrefs, ["/plugins/orbit#settings"]);
});
