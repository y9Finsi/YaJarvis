import { get, writable } from "svelte/store";
import { toast } from "#helpers/core.js";

export const PIN_KEY = "yajarvis.nav.pinned";
export const pinnedSections = writable([]);

export function pinKey(url) {
  if (typeof url !== "string") return "";
  const trimmed = url.trim();
  if (!trimmed) return "";
  try {
    const parsed = new URL(trimmed, "http://localhost");
    return parsed.pathname + parsed.search + parsed.hash;
  } catch {
    return trimmed;
  }
}

export function samePinUrl(a, b) {
  const keyA = pinKey(a);
  return !!keyA && keyA === pinKey(b);
}

export function isPluginPinHref(href) {
  const key = pinKey(href);
  if (!key.startsWith("/plugins/")) return false;
  const id = key.slice("/plugins/".length).split(/[?#]/, 1)[0];
  return id.length > 0;
}

export function pluginPinLabel(href) {
  const key = pinKey(href);
  const raw = key.slice("/plugins/".length).split(/[?#]/, 1)[0];
  try { return decodeURIComponent(raw) || "Плагин"; }
  catch { return raw || "Плагин"; }
}

// Resolves saved pin URLs against current destinations and plugin inventory state.
// Preserves plugin pins when inventory is unloaded, loading, or errored; hides
// removed plugin links only after a clean successful inventory load.
export function resolvePinnedEntries(savedUrls, entries, inventory = null) {
  const list = Array.isArray(savedUrls) ? savedUrls : [];
  const available = Array.isArray(entries) ? entries : [];
  const byKey = new Map();
  for (const entry of available) {
    if (!Array.isArray(entry) || typeof entry[2] !== "string") continue;
    const key = pinKey(entry[2]);
    if (key && !byKey.has(key)) byKey.set(key, entry);
  }
  const pluginsConfirmed = inventory?.hasData === true && !inventory?.error && !inventory?.loading;
  const seen = new Set();
  const visible = [];
  const removedPluginHrefs = [];

  for (const raw of list) {
    const key = pinKey(raw);
    if (!key || seen.has(key)) continue;
    seen.add(key);

    const match = byKey.get(key);
    if (match) {
      visible.push({
        href: match[2],
        key,
        group: match[0],
        label: match[1],
        glyph: match[3],
        resolved: true,
        unavailable: false,
        statusText: "",
      });
      continue;
    }

    if (isPluginPinHref(key)) {
      if (pluginsConfirmed) {
        removedPluginHrefs.push(key);
        continue;
      }
      visible.push({
        href: key,
        key,
        group: "Плагины",
        label: pluginPinLabel(key),
        glyph: "puzzle",
        resolved: false,
        unavailable: true,
        statusText: inventory?.error ? "нет связи" : "проверка…",
      });
    }
  }

  return { visible, removedPluginHrefs };
}

export function loadPinnedSections(storage) {
  try {
    storage ??= globalThis.localStorage;
    const saved = JSON.parse(storage?.getItem(PIN_KEY) || "[]");
    if (Array.isArray(saved)) {
      const seen = new Set();
      const next = [];
      for (const value of saved) {
        const key = pinKey(value);
        if (!key || seen.has(key)) continue;
        seen.add(key);
        next.push(key);
      }
      pinnedSections.set(next);
    }
  } catch { /* Corrupt or blocked storage must not break navigation. */ }
}

export function togglePinnedSection(url, storage) {
  const key = pinKey(url);
  if (!key) return;
  const current = get(pinnedSections);
  const next = current.some((entry) => samePinUrl(entry, key))
    ? current.filter((entry) => !samePinUrl(entry, key))
    : [...current, key];
  savePins(next, storage);
}

function savePins(next, storage) {
  pinnedSections.set(next);
  try { (storage ?? globalThis.localStorage)?.setItem(PIN_KEY, JSON.stringify(next)); }
  catch { toast("Браузер не сохранил меню", true); }
}

export function movePinnedSection(href, neighbor, storage) {
  const next = [...get(pinnedSections)];
  const a = next.findIndex((entry) => samePinUrl(entry, href));
  const b = next.findIndex((entry) => samePinUrl(entry, neighbor));
  if (a < 0 || b < 0) return;
  [next[a], next[b]] = [next[b], next[a]];
  savePins(next, storage);
}

export function restorePinnedSection(href, index, storage) {
  const key = pinKey(href);
  if (!key) return;
  const next = [...get(pinnedSections)];
  if (next.some((entry) => samePinUrl(entry, key))) return;
  next.splice(Math.max(0, Math.min(index, next.length)), 0, key);
  savePins(next, storage);
}

// Stock opens a pinned link as a regular page, not as the settings overlay.
export function pinnedStockHref(url) {
  const [path, hash] = url.split("#", 2);
  return path + (path.includes("?") ? "&" : "?") + "pin" + (hash === undefined ? "" : "#" + hash);
}
