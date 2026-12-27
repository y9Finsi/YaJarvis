import { api } from "#helpers/core.js";

// Manual-focus publishes the exact active profile/provider generation in the
// authenticated journal even when focus is off. Old cores lack this metadata.
export function commitmentRouteGeneration(state) {
  const cap = state?.capabilities?.manual_focus;
  if (cap?.version !== "1.0" || cap.available !== true) return undefined;
  const scope = state.manual_focus;
  return scope?.profile === state.active && Number.isSafeInteger(scope.route_generation) && scope.route_generation >= 0
    ? scope.route_generation : null;
}
function routeGuard(state) {
  const generation = commitmentRouteGeneration(state);
  if (generation === null) throw new Error("Профиль изменился. Обновите список.");
  return generation === undefined ? {} : { expected_route_generation: generation };
}

export function canViewCommitments(state) {
  const cap = state?.capabilities?.commitments;
  // The actual request is owner-authenticated by the panel. An explicitly
  // reported non-owner audience or a private session still locks this view.
  return cap?.available === true && cap.version === "1.0" && !!state?.active &&
    (state.audience == null || state.audience === "owner_only") && state.private_mode?.active !== true && commitmentRouteGeneration(state) !== null;
}

export async function activeCommitments(state, signal) {
  if (!canViewCommitments(state)) throw new Error("Список договорённостей недоступен.");
  const generation = commitmentRouteGeneration(state);
  const response = await api("GET", `/api/commitments?profile=${encodeURIComponent(state.active)}`, undefined, { signal });
  if (generation !== undefined && response.route_generation !== generation) throw new Error("Профиль изменился. Обновите список.");
  const { commitments, server_now_ms: serverNow } = response;
  if (!Array.isArray(commitments)) throw new Error("Ядро не вернуло список договорённостей.");
  const list = new Map();
  for (const item of commitments) {
    if (item?.profile !== state.active || !["pending", "active"].includes(item.status) ||
        typeof item.id !== "string" || !item.id || typeof item.goal !== "string" || !item.goal.trim()) continue;
    list.set(item.id, {
      id: item.id,
      goal: item.goal,
      status: item.status,
      reminderConsent: typeof item.reminder_consent === "boolean" ? item.reminder_consent : undefined,
      dueMs: Number.isSafeInteger(item.due_at_ms) && item.due_at_ms > 0 ? item.due_at_ms : null,
      timeZone: typeof item.timezone === "string" ? item.timezone : undefined,
      expired: item.status === "pending" && Number.isSafeInteger(serverNow) &&
        Number.isSafeInteger(item.due_at_ms) && item.due_at_ms <= serverNow,
      offerDue: state.capabilities.commitments.panel_only === true && item.status === "active" &&
        item.reminder_consent === true && item.help_offered === true &&
        Number.isSafeInteger(item.due_at_ms) && item.due_at_ms > 0 &&
        Number.isSafeInteger(item.last_sent_at_ms) && item.last_sent_at_ms >= item.due_at_ms,
    });
  }
  return [...list.values()].sort((a, b) => (a.dueMs ?? Infinity) - (b.dueMs ?? Infinity));
}


function validCommitmentId(id) { return typeof id === "string" && /^[A-Za-z0-9_-]{1,48}$/.test(id); }
function canMutate(state) { return canViewCommitments(state) && state.capabilities.commitments.panel_only === true; }
function nonce() {
  const bytes = globalThis.crypto.getRandomValues(new Uint8Array(16));
  return Array.from(bytes, b => b.toString(16).padStart(2, "0")).join("");
}

export function newDraftIdentity() {
  const token = nonce();
  return { id: `draft-${token}`, event_id: `panel-${token}` };
}

export function draftPayload(state, draft) {
  if (!canMutate(state)) throw new Error("Черновик недоступен.");
  const goal = typeof draft.goal === "string" ? draft.goal.trim() : "";
  if (!goal || [...goal].length > 200 || /[\x00-\x1f\x7f-\x9f]/u.test(goal)) throw new Error("Укажите цель до 200 символов.");
  if (!validCommitmentId(draft.id) || !/^panel-[a-f0-9]{32}$/.test(draft.event_id || "")) throw new Error("Некорректный черновик.");
  if (!/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}$/.test(draft.dueLocal || "")) throw new Error("Укажите дату и время срока.");
  if (!draft.timeZone || draft.timeZone !== state.settings?.timezone) throw new Error("Часовой пояс изменился. Проверьте срок.");
  return { action: "propose", expected_profile: state.active, ...routeGuard(state), id: draft.id, event_id: draft.event_id,
    goal, due_local: draft.dueLocal, timezone: draft.timeZone };
}

// A lost proposal acknowledgement triggers readback, not another write.
// Do not discard a newer edit or an entirely different draft when that GET returns.
export function draftReadbackMatches(attempt, currentDraft, rows) {
  return !!attempt?.id && attempt.id === currentDraft?.id &&
    attempt.goal === currentDraft.goal && attempt.dueLocal === currentDraft.dueLocal &&
    attempt.timeZone === currentDraft.timeZone &&
    !!rows?.some(item => item.id === attempt.id && item.status === "pending" &&
      item.goal === attempt.goal && item.timeZone === attempt.timeZone && item.reminderConsent === false);
}

export async function proposeCommitment(state, draft, signal) {
  const payload = draftPayload(state, draft);
  const result = await api("POST", "/api/commitments", payload, { signal });
  const item = result?.result?.commitment;
  if (result?.ok !== true || item?.id !== payload.id || item.profile !== state.active || item.status !== "pending" ||
      item.reminder_consent !== false || item.timer_ref != null) throw new Error("Черновик не подтверждён сервером. Обновите список.");
  return item.id;
}

function reviewedDraft(item) {
  if (!validCommitmentId(item?.id) || item.status !== "pending" || typeof item.goal !== "string" || !item.goal.trim() ||
      !Number.isSafeInteger(item.dueMs) || item.dueMs <= 0 || !item.timeZone) throw new Error("Обновите срок черновика.");
  return { goal: item.goal, due_at_ms: item.dueMs, timezone: item.timeZone };
}

export async function confirmCommitment(state, item, consent, signal) {
  if (!canMutate(state) || consent !== true) throw new Error("Подтвердите срок и напоминание в панели.");
  if (item?.expired) throw new Error("Срок черновика уже истёк.");
  const id = item?.id, expected_draft = reviewedDraft(item);
  // One stable idempotency key per draft/action, even after a lost response.
  const result = await api("POST", "/api/commitments", { action: "confirm", id, expected_profile: state.active, ...routeGuard(state),
    event_id: `panel-confirm-${id}`, consent: true, expected_draft }, { signal });
  const confirmed = result?.result?.commitment;
  if (result?.ok !== true || confirmed?.id !== id || confirmed.profile !== state.active || confirmed.status !== "active" || confirmed.reminder_consent !== true)
    throw new Error("Не удалось подтвердить договорённость.");
  return result.timers_synced === true;
}

export async function cancelPendingCommitment(state, item, signal) {
  if (!canMutate(state)) throw new Error("Черновик недоступен.");
  const id = item?.id, expected_draft = reviewedDraft(item);
  const result = await api("POST", "/api/commitments", { action: "cancel", id, expected_profile: state.active, ...routeGuard(state),
    event_id: `panel-cancel-${id}`, expected_draft }, { signal });
  if (result?.ok !== true) throw new Error("Не удалось отменить черновик.");
}

export async function completeCommitment(state, id, signal) {
  if (!canViewCommitments(state) || state.capabilities.commitments.panel_only !== true ||
      typeof id !== "string" || !/^[A-Za-z0-9_-]{1,48}$/.test(id)) {
    throw new Error("Договорённость недоступна.");
  }
  const result = await api("POST", "/api/commitments", {
    action: "complete", id, expected_profile: state.active, ...routeGuard(state), event_id: `panel-${nonce()}`,
  }, { signal });
  if (result?.ok !== true) throw new Error("Не удалось отметить договорённость выполненной.");
  return result.timers_synced === true;
}
