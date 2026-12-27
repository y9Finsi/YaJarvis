<script>
  import { onDestroy } from "svelte";
  import { speaker } from "#state/panelState.js";
  import { capabilityReason } from "./ambientApi.js";
  import { activeCommitments, canViewCommitments, completeCommitment, newDraftIdentity, proposeCommitment,
    confirmCommitment, cancelPendingCommitment, commitmentRouteGeneration, draftReadbackMatches } from "./commitmentsApi.js";

  let state = $derived($speaker);
  let cap = $derived(state?.capabilities?.commitments);
  let supported = $derived(cap?.version === "1.0");
  let connected = $derived(supported && cap?.available === true);
  let hiddenByPrivacy = $derived(
    connected && ((state?.audience != null && state.audience !== "owner_only") || state?.private_mode?.active === true)
  );
  let allowed = $derived(canViewCommitments(state));
  let shownProfile = $state("");
  let shownGeneration = $state(undefined);
  let open = $derived(allowed && shownProfile === state?.active && shownGeneration === commitmentRouteGeneration(state));
  let entries = $state.raw(null);
  let error = $state("");
  let finishing = $state("");
  let completionMessage = $state("");
  let drafting = $state(false), goal = $state(""), dueLocal = $state(""), draftZone = $state("");
  let draftAttempt;
  let request, mutation;

  function clearDraft() {
    drafting = false; goal = ""; dueLocal = ""; draftZone = ""; draftAttempt = undefined;
  }
  function openDraft() {
    if (!open || finishing || cap?.panel_only !== true || !state.settings?.timezone) return;
    clearDraft();
    draftZone = state.settings.timezone;
    drafting = true;
  }

  async function submitDraft(event) {
    event.preventDefault();
    if (!open || finishing || !drafting || !goal.trim() || !dueLocal) return;
    const profile = state.active;
    const signature = JSON.stringify([profile, goal.trim(), dueLocal, draftZone]);
    if (draftAttempt?.signature !== signature) draftAttempt = { signature, ...newDraftIdentity() };
    const controller = new AbortController(); mutation = controller; finishing = "draft";
    completionMessage = "";
    let saved = false, uncertain = false;
    try {
      await proposeCommitment(state, { ...draftAttempt, goal, dueLocal, timeZone: draftZone }, controller.signal);
      if (mutation !== controller || !open || profile !== state?.active) return;
      clearDraft();
      completionMessage = "Черновик подготовлен. Напоминание ещё не создано.";
      saved = true;
    } catch (e) {
      if (mutation === controller && open) {
        completionMessage = e.message || "Не удалось проверить результат подготовки черновика.";
        uncertain = true;
      }
    } finally {
      if (mutation === controller) {
        mutation = undefined; finishing = "";
        if (saved) void load();
        else if (uncertain) {
          const attempt = { id: draftAttempt?.id, goal: goal.trim(), dueLocal, timeZone: draftZone };
          const rows = await load();
          const currentDraft = { id: draftAttempt?.id, goal: goal.trim(), dueLocal, timeZone: draftZone };
          if (open && drafting && !finishing && draftReadbackMatches(attempt, currentDraft, rows)) {
            clearDraft();
            completionMessage = "Черновик найден в обновлённом списке. Проверьте срок; напоминание ещё не создано.";
          }
        }
      }
    }
  }

  async function pendingAction(item, confirmDraft) {
    if (!open || finishing || !entries?.some(row => row.id === item.id && row.status === "pending")) return;
    if (confirmDraft && item.expired) return;
    if (confirmDraft && !confirm(`Подтвердить «${item.goal}» на ${deadline(item)} и включить напоминание только в личной панели?`)) return;
    const controller = new AbortController(), profile = state.active;
    mutation = controller; finishing = item.id; completionMessage = "";
    let saved = false, uncertain = false;
    try {
      if (confirmDraft) {
        const synced = await confirmCommitment(state, item, true, controller.signal);
        if (mutation !== controller || !open || profile !== state?.active) return;
        completionMessage = synced ? "Договорённость подтверждена. Напоминание останется только в панели."
          : "Договорённость подтверждена. Срок синхронизируется автоматически.";
      } else {
        await cancelPendingCommitment(state, item, controller.signal);
        if (mutation !== controller || !open || profile !== state?.active) return;
        completionMessage = "Черновик отменён.";
      }
      saved = true;
    } catch (e) {
      if (mutation === controller && open) {
        completionMessage = e.message || "Не удалось проверить результат изменения черновика.";
        uncertain = true;
      }
    } finally {
      if (mutation === controller) {
        mutation = undefined; finishing = "";
        if (saved) void load();
        else if (uncertain) {
          const rows = await load();
          if (open && !finishing && rows) {
            const current = rows.find(row => row.id === item.id);
            if (confirmDraft && current?.status === "active" && current.reminderConsent === true && current.goal === item.goal && current.dueMs === item.dueMs && current.timeZone === item.timeZone)
              completionMessage = "Обновлённый список: договорённость уже подтверждена.";
            else if (!confirmDraft && !current)
              completionMessage = "Обновлённый список: черновик больше не отображается.";
          }
        }
      }
    }
  }

  let badgeMeta = $derived.by(() => {
    if (!supported) return { text: "не поддерживается", cls: "" };
    if (!connected) return { text: "не подключено", cls: "" };
    if (hiddenByPrivacy) return { text: "данные скрыты", cls: "warn" };
    if (!state?.active) return { text: "нет ассистента", cls: "" };
    if (!open) return { text: "данные скрыты", cls: "" };
    if (error) return { text: "ошибка загрузки", cls: "bad" };
    if (entries === null) return { text: "загрузка", cls: "" };
    if (entries.length === 0) return { text: "нет задач", cls: "" };
    return { text: String(entries.length), cls: "ok" };
  });

  function hide() {
    request?.abort();
    request = undefined;
    mutation?.abort();
    mutation = undefined;
    finishing = "";
    completionMessage = "";
    shownProfile = "";
    shownGeneration = undefined;
    entries = null;
    error = "";
    clearDraft();
  }

  $effect(() => {
    if (shownProfile && !open) hide();
  });

  onDestroy(hide);

  async function load() {
    if (!allowed || finishing) return;
    request?.abort();
    const loadRequest = new AbortController();
    request = loadRequest;
    shownProfile = state.active;
    shownGeneration = commitmentRouteGeneration(state);
    entries = null;
    error = "";
    try {
      const result = await activeCommitments(state, loadRequest.signal);
      if (request === loadRequest && open) {
        entries = result;
        return result;
      }
    } catch (e) {
      if (request === loadRequest && open) error = e.message || "Не удалось загрузить договорённости";
    }
  }

  async function complete(item) {
    if (!open || finishing || !entries?.some(row => row.id === item.id && row.status === "active")) return;
    const controller = new AbortController();
    const profile = state.active;
    mutation = controller;
    finishing = item.id;
    completionMessage = "";
    try {
      const synced = await completeCommitment(state, item.id, controller.signal);
      if (mutation !== controller || !open || profile !== state?.active) return;
      entries = entries.filter(row => row.id !== item.id);
      completionMessage = synced ? "Отмечено выполненным." : "Отмечено выполненным. Список таймеров обновится автоматически.";
    } catch (e) {
      if (mutation === controller && open) completionMessage = e.message || "Не удалось отметить выполненным.";
    } finally {
      if (mutation === controller) {
        mutation = undefined;
        finishing = "";
      }
    }
  }

  function deadline(item) {
    const date = new Date(item.dueMs);
    if (!item.dueMs || !Number.isFinite(date.getTime())) return "";
    const format = { dateStyle: "short", timeStyle: "short", timeZone: item.timeZone };
    try {
      return `${date.toLocaleString("ru-RU", format)}${item.timeZone ? ` (${item.timeZone})` : ""}`;
    } catch {
      return `${date.toISOString().slice(0, 16).replace("T", " ")} (UTC; пояс не распознан)`;
    }
  }
</script>

<section class="q-section" aria-label="Договорённости">
  <div class="q-section-head">
    <h2 class="q-section-title">Договорённости</h2>
    <div class="q-section-actions">
      <span class="q-badge" class:ok={badgeMeta.cls === "ok"} class:warn={badgeMeta.cls === "warn"} class:bad={badgeMeta.cls === "bad"}>{badgeMeta.text}</span>
      {#if open}
        {#if cap?.panel_only === true && !drafting && state.settings?.timezone}
          <button type="button" class="q-btn" disabled={!!finishing} onclick={openDraft}>Новая договорённость</button>
        {/if}
        <button type="button" class="q-btn" disabled={!!finishing} onclick={load}>Обновить</button>
        <button type="button" class="q-btn" onclick={hide}>Скрыть</button>
      {/if}
    </div>
  </div>
  <div class="q-panel">
    {#if open && completionMessage}<p class="q-small" role="status">{completionMessage}</p>{/if}
    {#if open && drafting}
      <form class="f" onsubmit={submitDraft} aria-label="Черновик договорённости">
        <label for="q-commitment-goal">Цель</label>
        <input id="q-commitment-goal" class="q-input" type="text" autocomplete="off" spellcheck="false" placeholder="Например, закончить презентацию" maxlength="200" required bind:value={goal} disabled={!!finishing}>
        <label for="q-commitment-due">Срок ({draftZone})</label>
        <input id="q-commitment-due" class="q-input" type="datetime-local" required bind:value={dueLocal} disabled={!!finishing}>
        <p class="q-muted">Черновик хранится локально до отдельного подтверждения, не создаёт таймер и не озвучивается.</p>
        {#if draftZone !== state.settings?.timezone}<p class="q-small q-err-text">Часовой пояс изменился. Откройте черновик заново и проверьте срок.</p>{/if}
        <div class="q-section-actions">
          <button type="submit" class="q-btn primary" disabled={!!finishing || !goal.trim() || !dueLocal || draftZone !== state.settings?.timezone}>Подготовить черновик</button>
          <button type="button" class="q-btn" disabled={!!finishing} onclick={clearDraft}>Отмена</button>
        </div>
      </form>
    {/if}
    {#if !supported}
      <p class="q-muted">Список договорённостей не поддерживается в этой версии ядра.</p>
    {:else if !connected}
      <p class="q-muted">{capabilityReason(state, "commitments", "Список договорённостей не подключён.")}</p>
    {:else if hiddenByPrivacy}
      <p class="q-muted">Личные данные скрыты в текущем режиме доступа.</p>
    {:else if !state?.active}
      <p class="q-muted">Выберите активного ассистента, чтобы посмотреть договорённости.</p>
    {:else if !open}
      <p class="q-muted">Цели и сроки активного ассистента скрыты до нажатия. Их видит только владелец, вошедший в панель.</p>
      <div class="q-section-actions">
        <button type="button" class="q-btn" onclick={load}>Показать личный список</button>
      </div>
    {:else if error}
      <p class="q-small q-err-text" role="alert">Ошибка загрузки: {error}</p>
      <div class="q-section-actions"><button type="button" class="q-btn" onclick={load}>Повторить</button></div>
    {:else if entries === null}
      <p class="q-muted" role="status">Загрузка договорённостей…</p>
    {:else if entries.length === 0}
      <p class="q-muted">Нет задач и активных договорённостей.</p>
    {:else}
      <div class="q-fact-list">
        {#each entries as item (item.id)}
          {@const due = deadline(item)}
          <div class="q-fact-row">
            <div class="q-fact-body">
              <span>{item.goal}</span>
              {#if due}<small class="q-muted">Срок: {due}</small>{/if}
              {#if item.offerDue}<small>Срок наступил. Если нужна помощь, напишите ассистенту.</small>{/if}
              {#if item.expired}<small>Срок черновика истёк. Отмените его и задайте новый.</small>{/if}
            </div>
            <div class="q-section-actions">
              <span class="q-badge">{item.status === "active" ? "активна" : "ожидает подтверждения"}</span>
              {#if cap?.panel_only === true && item.status === "active"}
                <button type="button" class="q-btn" disabled={!!finishing} onclick={() => complete(item)}>Выполнено</button>
              {:else if cap?.panel_only === true && item.status === "pending"}
                <button type="button" class="q-btn" disabled={!!finishing || !item.dueMs || item.expired} onclick={() => pendingAction(item, true)}>Подтвердить срок</button>
                <button type="button" class="q-btn" disabled={!!finishing} onclick={() => pendingAction(item, false)}>Отменить черновик</button>
              {/if}
            </div>
          </div>
        {/each}
      </div>
    {/if}
  </div>
</section>

<style>
  .q-muted, .q-small { font-size: 13px; line-height: 19px; overflow-wrap: anywhere; }
  .q-badge { flex: none; white-space: nowrap; }
  .q-fact-row { flex-wrap: wrap; }
  .q-fact-body { min-width: 0; flex: 1 1 12rem; overflow-wrap: anywhere; }
  .q-fact-row .q-section-actions { flex: none; flex-wrap: wrap; max-width: 100%; }
  .q-fact-row .q-btn { white-space: nowrap; min-height: 44px; }
  @media (max-width: 480px) {
    .q-fact-row { flex-wrap: wrap; align-items: flex-start; }
    .q-fact-body { flex: 1 1 100%; }
    .q-fact-row .q-section-actions { width: 100%; justify-content: flex-start; }
  }
</style>
