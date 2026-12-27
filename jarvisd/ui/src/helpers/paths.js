const LEGACY_PAGES = new Set(["characters", "charts", "console", "home-assistant", "logs", "memory", "player", "security", "speaker", "training"]);

export function profilePath(id) {
  return "/profiles/" + encodeURIComponent(id);
}

// Do not change the default assistant if the editor's draft guard rejects navigation.
export async function openProfileBeforeActivation(id, currentId, navigate) {
  const editingId = currentId();
  if (editingId === undefined || editingId === id) return true;
  try {
    await navigate(profilePath(id), { keepFocus: true });
  } catch (error) {
    if (error?.message === "navigation cancelled" || error?.message === "navigation aborted") return false;
    throw error;
  }
  return currentId() === id;
}

export function legacyHashPath(hash) {
  if (!hash || hash[0] !== "#") return "";
  const route = hash.slice(1).replace(/^\/+/, "");
  if (!route) return "";
  if (route === "home") return "/";
  if (route === "plugins") return "/plugins";
  if (route === "connections" || route.startsWith("connections/")) return "/" + route;
  if (route.startsWith("p/")) {
    const raw = route.slice(2);
    if (!raw) return "";
    let id = raw;
    try { id = decodeURIComponent(raw); } catch { /* keep raw */ }
    return profilePath(id);
  }
  return LEGACY_PAGES.has(route) ? "/" + route : "";
}
