import test from "node:test";
import assert from "node:assert/strict";
import { HOME_LAYOUT_KEY, HOME_WIDGETS, computeRenderedFull, moveHomeWidget, normalizeHomeLayout, readHomeLayout, writeHomeLayout } from "./homeLayout.js";
import { widgetsForSection } from "./subcategories.js";

function memoryStorage(initial = {}) {
  const data = new Map(Object.entries(initial));
  return {
    data,
    getItem: (key) => (data.has(key) ? data.get(key) : null),
    setItem: (key, value) => data.set(key, String(value)),
  };
}

test("new profile uses chat-first defaults and heals incomplete/corrupt preferences", () => {
  const defaults = normalizeHomeLayout();
  assert.equal(defaults.columns, 2);
  assert.deepEqual(defaults.order.slice(0, 4), ["chat", "player", "schedule", "stats"]);
  assert.ok(defaults.full.includes("chat"));
  assert.ok(defaults.full.includes("stats"));
  assert.ok(!defaults.full.includes("player"));
  assert.ok(!defaults.full.includes("schedule"));
  assert.deepEqual(defaults.hidden, ["metrics", "logs"]);

  assert.deepEqual(readHomeLayout(memoryStorage()), defaults);
  assert.deepEqual(readHomeLayout({ getItem: () => "{" }), defaults);
  assert.deepEqual(readHomeLayout({ getItem: () => "[]" }), defaults);
  assert.deepEqual(readHomeLayout({ getItem: () => "42" }), defaults);
  assert.deepEqual(readHomeLayout({ getItem: () => "null" }), defaults);

  const healed = normalizeHomeLayout({ columns: 12, order: ["logs", "stats", "logs", "missing"], full: ["chat", "missing"] });
  assert.equal(healed.columns, 2);
  assert.deepEqual(healed.order.slice(0, 2), ["logs", "stats"]);
  assert.equal(healed.order.length, Object.keys(HOME_WIDGETS).length);
  assert.deepEqual(healed.full, ["chat"]);
});

test("legacy saved layouts stay compatible while explicit reset restores new defaults", () => {
  const oldSaved = {
    columns: 2,
    order: ["stats", "chat", "events", "player", "schedule", "metrics", "logs", "updates"],
    full: ["stats", "chat", "events", "updates"],
    hidden: ["metrics", "logs"],
  };
  const storage = memoryStorage({ [HOME_LAYOUT_KEY]: JSON.stringify(oldSaved) });
  assert.deepEqual(readHomeLayout(storage), oldSaved);

  writeHomeLayout(normalizeHomeLayout(), storage);
  const reset = readHomeLayout(storage);
  assert.deepEqual(reset.order.slice(0, 4), ["chat", "player", "schedule", "stats"]);
  assert.deepEqual(reset.hidden, ["metrics", "logs"]);
});

test("one/two columns, widget spans and user order survive a new dashboard mount", () => {
  const storage = memoryStorage();
  const layout = moveHomeWidget(normalizeHomeLayout(), "schedule", "player");
  writeHomeLayout({ ...layout, columns: 1 }, storage);
  assert.equal(readHomeLayout(storage).columns, 1);

  writeHomeLayout({ ...layout, columns: 2, full: [...layout.full, "schedule"] }, storage);
  const next = readHomeLayout(storage);
  assert.equal(next.columns, 2);
  assert.ok(next.full.includes("schedule"));
  assert.ok(next.order.indexOf("schedule") < next.order.indexOf("player"));
  assert.equal(JSON.parse(storage.data.get(HOME_LAYOUT_KEY)).order.length, Object.keys(HOME_WIDGETS).length);
});

test("hidden overview widgets persist independently, support hiding all, and stay available in diagnostics", () => {
  const storage = memoryStorage();
  assert.deepEqual(normalizeHomeLayout().hidden, ["metrics", "logs"]);
  assert.deepEqual(normalizeHomeLayout({ columns: 1, order: ["logs", "metrics"] }).hidden, []);

  writeHomeLayout({ ...normalizeHomeLayout(), hidden: ["player", "bogus", "player"] }, storage);
  assert.deepEqual(readHomeLayout(storage).hidden, ["player"]);
  assert.ok(readHomeLayout(storage).order.includes("player"));

  const allIds = Object.keys(HOME_WIDGETS);
  writeHomeLayout({ ...normalizeHomeLayout(), hidden: allIds }, storage);
  const reloaded = readHomeLayout(storage);
  assert.deepEqual(reloaded.hidden, allIds);
  assert.deepEqual(widgetsForSection("overview", reloaded.order.filter((id) => !reloaded.hidden.includes(id))), []);
  assert.deepEqual(widgetsForSection("diagnostics", reloaded.order), ["updates", "metrics", "logs"]);

  writeHomeLayout({ ...reloaded, hidden: [] }, storage);
  assert.deepEqual(readHomeLayout(storage).hidden, []);
});

test("computeRenderedFull stretches trailing odd narrow widgets without mutating saved layout", () => {
  const layout = { columns: 2, order: ["chat", "player", "schedule", "stats"], full: ["stats"], hidden: [] };
  const rendered = computeRenderedFull(layout, ["chat", "player", "schedule", "stats"]);
  assert.deepEqual([...rendered].sort(), ["schedule", "stats"]);
  assert.deepEqual(layout.full, ["stats"]);

  const single = computeRenderedFull(layout, ["player"]);
  assert.deepEqual([...single], ["player"]);

  const oneCol = computeRenderedFull({ ...layout, columns: 1 }, ["chat", "player", "schedule"]);
  assert.deepEqual([...oneCol].sort(), ["chat", "player", "schedule"]);

  const defaults = normalizeHomeLayout();
  assert.ok(defaults.full.includes("metrics"));
});
