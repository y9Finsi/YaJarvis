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
  const { commitments } = await api("GET", `/api/commitments?profile=${encodeURIComponent(state.active)}`, undefined, { signal });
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
      offerDue: state.capabilities.commitments.panel_only === true && item.status === "active" &&
        item.reminder_consent === true && item.help_offered === true &&
        Number.isSafeInteger(item.due_at_ms) && item.due_at_ms > 0 &&
        Number.isSafeInteger(item.last_sent_at_ms) && item.last_sent_at_ms >= item.due_at_ms,
    });
  }
  return [...list.values()].sort((a, b) => (a.dueMs ?? Infinity) - (b.dueMs ?? Infinity));
}


export async function completeCommitment(state, id, signal) {
  if (!canViewCommitments(state) || state.capabilities.commitments.panel_only !== true ||
      typeof id !== "string" || !/^[A-Za-z0-9_-]{1,48}$/.test(id)) {
    throw new Error("Договорённость недоступна.");
  }
  const bytes = globalThis.crypto.getRandomValues(new Uint8Array(16));
  const nonce = Array.from(bytes, b => b.toString(16).padStart(2, "0")).join("");
  const result = await api("POST", "/api/commitments", {
    action: "complete", id, expected_profile: state.active, event_id: `panel-${nonce}`,
  }, { signal });
  if (result?.ok !== true) throw new Error("Не удалось отметить договорённость выполненной.");
  return result.timers_synced === true;
}
