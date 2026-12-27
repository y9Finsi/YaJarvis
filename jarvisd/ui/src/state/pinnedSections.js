import { get, writable } from "svelte/store";
import { toast } from "#helpers/core.js";

export const PIN_KEY = "yajarvis.nav.pinned";
export const pinnedSections = writable([]);

export function loadPinnedSections(storage) {
  try {
    storage ??= globalThis.localStorage;
    const saved = JSON.parse(storage?.getItem(PIN_KEY) || "[]");
    if (Array.isArray(saved)) pinnedSections.set([...new Set(saved.filter((value) => typeof value === "string"))]);
  } catch { /* Corrupt or blocked storage must not break navigation. */ }
}

export function togglePinnedSection(url, storage) {
  const current = get(pinnedSections);
  const next = current.includes(url) ? current.filter((entry) => entry !== url) : [...current, url];
  savePins(next, storage);
}

function savePins(next, storage) {
  pinnedSections.set(next);
  try { (storage ?? globalThis.localStorage)?.setItem(PIN_KEY, JSON.stringify(next)); }
  catch { toast("Браузер не сохранил меню", true); }
}

export function movePinnedSection(href, neighbor, storage) {
  const next = [...get(pinnedSections)];
  const a = next.indexOf(href), b = next.indexOf(neighbor);
  if (a < 0 || b < 0) return;
  [next[a], next[b]] = [next[b], next[a]];
  savePins(next, storage);
}

export function restorePinnedSection(href, index, storage) {
  const next = [...get(pinnedSections)];
  if (next.includes(href)) return;
  next.splice(Math.max(0, Math.min(index, next.length)), 0, href);
  savePins(next, storage);
}

// Stock opens a pinned link as a regular page, not as the settings overlay.
export function pinnedStockHref(url) {
  const [path, hash] = url.split("#", 2);
  return path + (path.includes("?") ? "&" : "?") + "pin" + (hash === undefined ? "" : "#" + hash);
}
