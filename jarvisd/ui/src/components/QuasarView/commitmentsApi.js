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
    state.commitments_panel_allowed !== false && (state.audience == null || state.audience === "owner_only") &&
    state.private_mode?.active !== true && commitmentRouteGeneration(state) !== null;
}

// Poll already-open owner panels only while waiting for an actual native
// timer receipt. Browser clock passage alone never marks a task due.
export function shouldRefreshCommitmentOffers(state, entries, { open, visible, busy }) {
  return open && visible && !busy && canViewCommitments(state) &&
    state.capabilities.commitments.live_panel_offers === true &&
    entries?.some(item => item.status === "active" && item.reminderConsent === true &&
      Number.isSafeInteger(item.dueMs) && item.dueMs > 0 && !item.offerDue) === true;
}

export async function armCommitmentVoice(state, consent, signal) {
  if (!canViewCommitments(state) || state.capabilities.commitments.owner_voice_window !== true || consent !== true)
    throw new Error("Откройте личный список и подтвердите, что вы одни.");
  const result = await api("POST", "/api/commitments", { action: "voice_arm", alone: true,
    expected_profile: state.active, ...routeGuard(state) }, { signal });
  if (result?.ok !== true || !/^[a-f0-9]{32}$/.test(result.window_id || "") || result.seconds !== 90)
    throw new Error("Голосовые договорённости не подключены.");
  return result.window_id;
}

export async function revokeCommitmentVoice(id) {
  if (!/^[a-f0-9]{32}$/.test(id || "")) return;
  await api("POST", "/api/commitments", { action: "voice_revoke", window_id: id });
}

export async function reviewVoiceCommitment(state, item, id, signal) {
  const kind = item?.voiceReview?.kind;
  if (!canViewCommitments(state) || !/^[a-f0-9]{32}$/.test(id || "") || item?.voiceReview?.windowId !== id ||
      !["reminder", "complete"].includes(kind)) throw new Error("Голосовой запрос уже изменился.");
  const reviewed = kind === "reminder" ? reviewedDraft(item) : reviewedActive(item);
  const result = await api("POST", "/api/commitments", { action: "voice_review", window_id: id, id: item.id,
    kind, consent: true, reviewed, expected_profile: state.active, ...routeGuard(state) }, { signal });
  if (result?.ok !== true) throw new Error("Не удалось подтвердить точную строку.");
}

export async function activeCommitments(state, signal) {
  if (!canViewCommitments(state)) throw new Error("Список договорённостей недоступен.");
  const generation = commitmentRouteGeneration(state);
  const response = await api("GET", `/api/commitments?profile=${encodeURIComponent(state.active)}`, undefined, { signal });
  if (generation !== undefined && response.route_generation !== generation) throw new Error("Профиль изменился. Обновите список.");
  const { commitments, server_now_ms: serverNow, voice_review: voiceReview } = response;
  if (!Array.isArray(commitments)) throw new Error("Ядро не вернуло список договорённостей.");
  const list = new Map();
  for (const item of commitments) {
    if (item?.profile !== state.active || !["pending", "active"].includes(item.status) ||
        typeof item.id !== "string" || !item.id || typeof item.goal !== "string" || !item.goal.trim()) continue;
    list.set(item.id, {
      id: item.id,
      goal: item.goal,
      status: item.status,
      ...(voiceReview?.id === item.id && ["reminder", "complete"].includes(voiceReview.kind) && /^[a-f0-9]{32}$/.test(voiceReview.window_id || "")
        ? { voiceReview: { kind: voiceReview.kind, windowId: voiceReview.window_id, acknowledged: voiceReview.acknowledged === true } } : {}),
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
function exactCivilDeadline(dueMs, timeZone, expected) {
  if (!Number.isSafeInteger(dueMs) || dueMs <= 0 || dueMs % 1000 !== 0 ||
      !timeZone || !/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}$/.test(expected || "")) return false;
  try {
    const format = new Intl.DateTimeFormat("en-CA", {
      timeZone, calendar: "iso8601", numberingSystem: "latn", hourCycle: "h23",
      year: "numeric", month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit", second: "2-digit",
    });
    const civil = ms => {
      const p = Object.fromEntries(format.formatToParts(new Date(ms)).map(part => [part.type, part.value]));
      return `${p.year}-${p.month}-${p.day}T${p.hour}:${p.minute}:${p.second}`;
    };
    const desired = `${expected}:00`;
    if (civil(dueMs) !== desired) return false;
    // The core rejects ambiguous clock hours on submit. On readback also
    // decline a fold: the same civil hour could refer to a different instant.
    const offset = ms => Date.parse(`${civil(ms)}Z`) - ms;
    const currentOffset = offset(dueMs);
    for (const delta of [-86400000, 86400000]) {
      const otherOffset = offset(dueMs + delta);
      if (!Number.isFinite(otherOffset)) return false;
      if (otherOffset !== currentOffset && civil(dueMs + currentOffset - otherOffset) === desired) return false;
    }
    return true;
  } catch { return false; }
}

export function draftReadbackMatches(attempt, currentDraft, rows) {
  return !!attempt?.id && attempt.id === currentDraft?.id &&
    attempt.goal === currentDraft.goal && attempt.dueLocal === currentDraft.dueLocal &&
    attempt.timeZone === currentDraft.timeZone &&
    !!rows?.some(item => item.id === attempt.id && item.status === "pending" &&
      item.goal === attempt.goal && item.timeZone === attempt.timeZone && item.reminderConsent === false &&
      exactCivilDeadline(item.dueMs, attempt.timeZone, attempt.dueLocal));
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

export function newCommitmentEventId() { return `panel-${nonce()}`; }

function reviewedActive(item) {
  if (!validCommitmentId(item?.id) || item.status !== "active" || item.reminderConsent !== true ||
      typeof item.goal !== "string" || !item.goal.trim() || !item.timeZone ||
      !Number.isSafeInteger(item.dueMs) || item.dueMs <= 0) throw new Error("Обновите активную договорённость.");
  return { goal: item.goal, due_at_ms: item.dueMs, timezone: item.timeZone };
}

export function activeRescheduleReadbackMatches(item, dueLocal, timeZone, row) {
  return !!row && row.id === item?.id && row.status === "active" && row.reminderConsent === true &&
    row.goal === item.goal && row.timeZone === timeZone && exactCivilDeadline(row.dueMs, timeZone, dueLocal);
}

export async function rescheduleActiveCommitment(state, item, dueLocal, timeZone, eventId, signal) {
  if (!canMutate(state) || !/^panel-[a-f0-9]{32}$/.test(eventId || "")) throw new Error("Договорённость недоступна.");
  const expected_active = reviewedActive(item);
  if (!/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}$/.test(dueLocal || "") || !timeZone || timeZone !== state.settings?.timezone)
    throw new Error("Проверьте новый срок и часовой пояс станции.");
  const result = await api("POST", "/api/commitments", { action: "reschedule", id: item.id,
    expected_profile: state.active, ...routeGuard(state), expected_active, event_id: eventId,
    due_local: dueLocal, timezone: timeZone }, { signal });
  const raw = result?.result?.commitment;
  const row = raw ? { id: raw.id, goal: raw.goal, status: raw.status, reminderConsent: raw.reminder_consent,
    dueMs: raw.due_at_ms, timeZone: raw.timezone, offerDue: raw.help_offered === true &&
      Number.isSafeInteger(raw.last_sent_at_ms) && raw.last_sent_at_ms >= raw.due_at_ms } : null;
  if (result?.ok !== true || raw?.profile !== state.active || !activeRescheduleReadbackMatches(item, dueLocal, timeZone, row))
    throw new Error("Сервер не подтвердил точный новый срок. Обновите список.");
  return { row, timersSynced: result.timers_synced === true };
}

export async function closeActiveCommitment(state, item, action, consent, eventId, signal) {
  if (!canMutate(state) || !["cancel", "delete"].includes(action) || consent !== true ||
      !/^panel-[a-f0-9]{32}$/.test(eventId || "")) throw new Error("Подтвердите действие с договорённостью.");
  const result = await api("POST", "/api/commitments", { action, id: item.id, expected_profile: state.active,
    ...routeGuard(state), expected_active: reviewedActive(item), event_id: eventId }, { signal });
  if (result?.ok !== true) throw new Error("Сервер не подтвердил действие. Обновите список.");
  return result.timers_synced === true;
}
