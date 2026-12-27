import { api } from "#helpers/core.js";

export function canViewCommitments(state) {
  const cap = state?.capabilities?.commitments;
  // The actual request is owner-authenticated by the panel. An explicitly
  // reported non-owner audience or a private session still locks this view.
  return cap?.available === true && cap.version === "1.0" && !!state?.active &&
    (state.audience == null || state.audience === "owner_only") && state.private_mode?.active !== true;
}

export async function activeCommitments(state, signal) {
  if (!canViewCommitments(state)) throw new Error("Список договорённостей недоступен.");
  const { commitments } = await api("GET", "/api/commitments", undefined, { signal });
  if (!Array.isArray(commitments)) throw new Error("Ядро не вернуло список договорённостей.");
  const list = new Map();
  for (const item of commitments) {
    if (item?.profile !== state.active || !["pending", "active"].includes(item.status) ||
        typeof item.id !== "string" || !item.id || typeof item.goal !== "string" || !item.goal.trim()) continue;
    list.set(item.id, {
      id: item.id,
      goal: item.goal,
      status: item.status,
      dueMs: Number.isSafeInteger(item.due_at_ms) && item.due_at_ms > 0 ? item.due_at_ms : null,
      timeZone: typeof item.timezone === "string" ? item.timezone : undefined,
    });
  }
  return [...list.values()].sort((a, b) => (a.dueMs ?? Infinity) - (b.dueMs ?? Infinity));
}
