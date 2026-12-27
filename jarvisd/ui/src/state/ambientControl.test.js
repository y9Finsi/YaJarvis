import test from "node:test";
import assert from "node:assert/strict";
import { get } from "svelte/store";
import { ambientControl, stopAmbientFromPanel } from "./ambientControl.js";
import { speaker } from "./panelState.js";

test("both themes observe pending stop and send only one revocation while switching", async (t) => {
  const request = Promise.withResolvers();
  const active = { capabilities: { ambient: { version: "1.0", available: true } }, ambient: { enabled: true, state: "active" } };
  globalThis.document = { querySelector: () => null };
  t.after(() => { delete globalThis.document; });
  speaker.set(active);
  const calls = t.mock.method(globalThis, "fetch", async (url, options) => {
    if (url === "/api/ambient/stop") {
      assert.equal(options.method, "POST");
      assert.deepEqual(JSON.parse(options.body), { revoke_grant: true });
      await request.promise;
      return Response.json({ ok: true });
    }
    assert.equal(url, "/api/state");
    return Response.json({ ...active, ambient: { enabled: false, state: "disabled" } });
  });

  assert.equal(get(ambientControl).label, "фон активен");
  const stop = stopAmbientFromPanel();
  await stopAmbientFromPanel();
  assert.equal(get(ambientControl).pending, true);
  assert.equal(calls.mock.calls.length, 1);

  request.resolve();
  await stop;
  assert.equal(get(ambientControl), null);
  assert.equal(calls.mock.calls.length, 2);
});

test("paused ambient is still stoppable and a failed request leaves the stop available", async (t) => {
  globalThis.document = { querySelector: () => null };
  t.after(() => { delete globalThis.document; });
  speaker.set({ capabilities: { ambient: { version: "1.0", available: true } }, ambient: { enabled: true, state: "paused" } });
  assert.equal(get(ambientControl).paused, true);
  t.mock.method(globalThis, "fetch", async () => Response.json({}, { status: 503 }));
  await stopAmbientFromPanel();
  assert.equal(get(ambientControl).paused, true);
  assert.equal(get(ambientControl).pending, false);
});

test("unavailable active or paused grants stop once; the label is not a false green active status", async (t) => {
  globalThis.document = { querySelector: () => null };
  t.after(() => { delete globalThis.document; });
  let active;
  let stops = 0;
  let deferred;
  t.mock.method(globalThis, "fetch", async (url, options) => {
    if (url === "/api/ambient/stop") {
      stops++;
      assert.deepEqual(JSON.parse(options.body), { revoke_grant: true });
      await deferred.promise;
      return Response.json({ ok: true });
    }
    assert.equal(url, "/api/state");
    return Response.json({ ...active, ambient: { enabled: false, state: "disabled", grant_active: false } });
  });
  for (const state of ["active", "paused"]) {
    deferred = Promise.withResolvers();
    active = { capabilities: { ambient: { version: "1.0", available: false } },
      ambient: { enabled: true, state, grant_active: true } };
    speaker.set(active);
    assert.equal(get(ambientControl).label, "фон недоступен · отзовите разрешение");
    assert.equal(get(ambientControl).paused, true);
    const before = stops;
    const pending = stopAmbientFromPanel();
    await stopAmbientFromPanel();
    assert.equal(stops, before + 1);
    assert.equal(get(ambientControl).pending, true);
    deferred.resolve();
    await pending;
    assert.equal(get(ambientControl), null);
  }
});
