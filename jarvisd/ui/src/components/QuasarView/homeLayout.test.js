import test from "node:test";
import assert from "node:assert/strict";
import { HOME_LAYOUT_KEY, HOME_WIDGETS, moveHomeWidget, normalizeHomeLayout, readHomeLayout, writeHomeLayout } from "./homeLayout.js";

test("Quasar keeps default two-column grouping and heals incomplete/corrupt preferences", () => {
  assert.deepEqual(readHomeLayout({ getItem: () => "{" }), normalizeHomeLayout());
  const layout = normalizeHomeLayout({ columns: 12, order: ["logs", "stats", "logs", "missing"], full: ["chat", "missing"] });
  assert.equal(layout.columns, 2);
  assert.deepEqual(layout.order.slice(0, 2), ["logs", "stats"]);
  assert.equal(layout.order.length, Object.keys(HOME_WIDGETS).length);
  assert.deepEqual(layout.full, ["chat"]);
});

test("one/two columns, widget spans and user order survive a new dashboard mount", () => {
  const storage = new Map();
  const adapter = { getItem: (key) => storage.get(key), setItem: (key, value) => storage.set(key, value) };
  const layout = moveHomeWidget(normalizeHomeLayout(), "schedule", "player");
  writeHomeLayout({ ...layout, columns: 1 }, adapter);
  assert.equal(readHomeLayout(adapter).columns, 1);
  writeHomeLayout({ ...layout, columns: 2, full: [...layout.full, "schedule"] }, adapter);
  const next = readHomeLayout(adapter);
  assert.equal(next.columns, 2);
  assert.ok(next.full.includes("schedule"));
  assert.ok(next.order.indexOf("schedule") < next.order.indexOf("player"));
  assert.equal(JSON.parse(storage.get(HOME_LAYOUT_KEY)).order.length, Object.keys(HOME_WIDGETS).length);
});

 test("hidden overview widgets persist independently of widget order and spans", () => {
  let value; const storage = { getItem:()=>value,setItem:(_,next)=>value=next };
  assert.deepEqual(normalizeHomeLayout().hidden, ["metrics","logs"]);
  assert.deepEqual(normalizeHomeLayout({columns:1,order:["logs","metrics"]}).hidden, []);
  writeHomeLayout({...normalizeHomeLayout(),hidden:["player","bogus","player"]},storage);
  assert.deepEqual(readHomeLayout(storage).hidden,["player"]);
  assert.ok(readHomeLayout(storage).order.includes("player"));
});
