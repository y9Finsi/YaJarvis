import test from "node:test";
import assert from "node:assert/strict";
import { get } from "svelte/store";
import { pluginNav } from "#helpers/preferences.js";
import {
  PL, plCatalog, plEnable, plHasUpdate, plItems, plLoad, plSave,
  plUpdate, plUpload, plRefreshSaved, pluginInventory, resetPluginInventory,
} from "./plugins.js";

const response = (body, status = 200) => Response.json(body, { status });
const orbit = { id: "orbit", name: "Орбита", official: true, version: "1.0", enabled: true, running: true };

test("inventory distinguishes loading, 503, confirmed empty and stale data with retry", async (t) => {
  resetPluginInventory();
  const deferred = Promise.withResolvers();
  let next = deferred.promise;
  const fetchCalls = t.mock.method(globalThis, "fetch", async (url) => {
    assert.equal(url, "/api/plugins");
    return next;
  });
  const a = plLoad(), b = plLoad();
  assert.equal(fetchCalls.mock.calls.length, 1);
  assert.deepEqual(get(pluginInventory), { loading: true, error: "", hasData: false });
  deferred.resolve(response({}, 503));
  assert.equal(await a, null);
  assert.equal(await b, null);
  assert.deepEqual(get(pluginInventory), { loading: false, error: "Ошибка 503", hasData: false });
  next = response({ installed: [] });
  assert.deepEqual((await plLoad()).installed, []);
  assert.deepEqual(get(pluginInventory), { loading: false, error: "", hasData: true });

  next = response({ installed: [orbit] });
  await plLoad();
  next = response({}, 503);
  assert.deepEqual((await plLoad()).installed, [orbit]);
  assert.deepEqual(get(pluginInventory), { loading: false, error: "Ошибка 503", hasData: true });
  assert.equal(get(pluginNav)[0][1], "Орбита");

  next = response({ installed: [] });
  await plLoad();
  assert.equal(get(pluginInventory).error, "");
  assert.deepEqual(get(pluginNav), []);
});

test("stock and Quasar share one plugin entry per installed id; distinct community sources still work", async (t) => {
  resetPluginInventory();
  const release = { ...orbit, version: "1.1", repo: "fixtures/official" };
  const zip = { id: "local", name: "Архив", official: false, version: "1.0" };
  const fork = { id: "orbit", name: "Орбита (форк)", official: false, repo: "guest/orbit", version: "5.0" };
  t.mock.method(globalThis, "fetch", async (url) => {
    if (url === "/api/plugins") return response({ installed: [orbit, zip] });
    if (url.endsWith("scope=official")) return response({ items: [release, release] });
    return response({ items: [fork] });
  });
  await Promise.all([plLoad(), plCatalog(false), plCatalog(false, "community")]);
  const entries = plItems();
  assert.deepEqual(entries.filter((entry) => entry.inst).map((entry) => entry.id), ["orbit", "local"]);
  assert.deepEqual(entries.filter((entry) => !entry.inst).map((entry) => entry.name), ["Орбита (форк)"]);
  assert.equal(plHasUpdate(orbit), true);
  assert.equal(entries.find((entry) => entry.inst === PL.data.installed[0]).version, "1.1");
});

test("new inventory requests and sign-out prevent older results from replacing current state", async (t) => {
  resetPluginInventory();
  const pending = Promise.withResolvers();
  const catalog = Promise.withResolvers();
  let reply = pending.promise;
  t.mock.method(globalThis, "fetch", async (url) => url === "/api/plugins" ? reply : catalog.promise);
  const old = plLoad();
  reply = response({ installed: [orbit] });
  await plLoad({ fresh: true });
  pending.resolve(response({ installed: [] }));
  await old;
  assert.equal(plItems()[0].id, orbit.id);

  const oldCatalog = plCatalog(false);
  resetPluginInventory();
  catalog.resolve(response({ items: [orbit] }));
  await oldCatalog;
  assert.deepEqual(plItems(), []);
  assert.deepEqual(get(pluginInventory), { loading: false, error: "", hasData: false });
});

test("reused plugin actions send update, dynamic settings, enable and raw ZIP requests", async (t) => {
  resetPluginInventory();
  globalThis.document = { querySelector: () => null };
  t.after(() => { delete globalThis.document; });
  const row = { ...orbit };
  const zip = { id: "zip", name: "Архив", version: "1.0" };
  let installed = [row];
  const calls = [];
  t.mock.method(globalThis, "fetch", async (url, opts) => {
    if (opts.method === "GET") return url === "/api/plugins" ? response({ installed })
      : response({ items: [{ ...orbit, version: "1.1", repo: "fixtures/official" }] });
    const body = url.endsWith("/upload") ? new Uint8Array(await opts.body.arrayBuffer()) : JSON.parse(opts.body);
    calls.push({ url, body });
    if (url.endsWith("/install")) {
      row.version = "1.1";
      return response({ plugin: row, changed: true });
    }
    if (url.endsWith("/enable")) row.enabled = row.running = body.on;
    if (url.endsWith("/settings")) row.values = body;
    if (url.endsWith("/upload")) {
      installed = [...installed, zip];
      return response({ plugin: zip });
    }
    return response({});
  });
  await Promise.all([plLoad(), plCatalog(false)]);
  await plUpdate(null, "orbit");
  await plSave(null, "orbit", { greeting: "Новый текст" });
  await plEnable("orbit", false);
  await plUpload(new Blob([Uint8Array.of(0x50, 0x4b, 5, 6)]));
  assert.deepEqual(calls, [
    { url: "/api/plugins/install", body: { id: "orbit", expected_version: "1.1", update: true } },
    { url: "/api/plugins/orbit/settings", body: { greeting: "Новый текст" } },
    { url: "/api/plugins/orbit/enable", body: { on: false } },
    { url: "/api/plugins/upload", body: Uint8Array.of(0x50, 0x4b, 5, 6) },
  ]);
  assert.equal(PL.data.installed[0].enabled, false);
  assert.equal(PL.data.installed[1].id, "zip");
});


test("accepted plugin settings write survives readback 503 and retries GET only", async (t) => {
  resetPluginInventory();
  globalThis.document = { querySelector: () => null };
  t.after(() => { delete globalThis.document; });
  const calls = [];
  let readFails = true, ack = 0, refreshed = 0;
  t.mock.method(globalThis, "fetch", async (url, opts) => {
    calls.push([opts.method, url]);
    if (opts.method === "POST") return response({});
    return readFails ? response({}, 503) : response({ installed: [orbit] });
  });
  let r = await plSave(null, "orbit", { greeting: "mock" }, () => refreshed++, () => ack++);
  assert.deepEqual(r, { acknowledged: true, refreshed: false });
  assert.equal(ack, 1);
  assert.equal(refreshed, 0);
  readFails = false;
  assert.equal(await plRefreshSaved(() => refreshed++), true);
  assert.equal(refreshed, 1);
  assert.deepEqual(calls, [["POST", "/api/plugins/orbit/settings"], ["GET", "/api/plugins"], ["GET", "/api/plugins"]]);
});

test("failed settings POST leaves draft unacknowledged and does not attempt readback", async (t) => {
  resetPluginInventory();
  globalThis.document = { querySelector: () => null };
  t.after(() => { delete globalThis.document; });
  let ack = 0, refreshed = 0;
  const calls = [];
  t.mock.method(globalThis, "fetch", async (url, opts) => {
    calls.push([opts.method, url]);
    return response({}, 503);
  });
  assert.deepEqual(await plSave(null, "orbit", { greeting: "mock" }, () => refreshed++, () => ack++),
    { acknowledged: false, refreshed: false });
  assert.equal(ack, 0);
  assert.equal(refreshed, 0);
  assert.deepEqual(calls, [["POST", "/api/plugins/orbit/settings"]]);
});

test("sign-out during settings write never refreshes a new inventory session", async (t) => {
  resetPluginInventory();
  const pending = Promise.withResolvers();
  const calls = [];
  let ack = 0;
  t.mock.method(globalThis, "fetch", async (url, opts) => { calls.push([opts.method, url]); return pending.promise; });
  const saving = plSave(null, "orbit", { greeting: "mock" }, undefined, () => ack++);
  resetPluginInventory();
  pending.resolve(response({}));
  assert.deepEqual(await saving, { acknowledged: true, refreshed: false });
  assert.equal(ack, 0);
  assert.deepEqual(calls, [["POST", "/api/plugins/orbit/settings"]]);
});
