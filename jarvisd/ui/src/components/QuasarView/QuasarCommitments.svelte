<script>
  import { onDestroy, onMount } from "svelte";
  import { speaker } from "#state/panelState.js";
  import { capabilityReason } from "./ambientApi.js";
  import { activeCommitments, canViewCommitments, completeCommitment, newDraftIdentity, proposeCommitment,
    confirmCommitment, cancelPendingCommitment, commitmentRouteGeneration, draftReadbackMatches,
    newCommitmentEventId, rescheduleActiveCommitment, activeRescheduleReadbackMatches, closeActiveCommitment,
    shouldRefreshCommitmentOffers, armCommitmentVoice, revokeCommitmentVoice, reviewVoiceCommitment } from "./commitmentsApi.js";

  let state = $derived($speaker);
  let cap = $derived(state?.capabilities?.commitments);
  let supported = $derived(cap?.version === "1.0");
  let connected = $derived(supported && cap?.available === true);
  let hiddenByPrivacy = $derived(
    connected && (state?.commitments_panel_allowed === false ||
      (state?.audience != null && state.audience !== "owner_only") || state?.private_mode?.active === true)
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
  let editingItem = $state.raw(null), moveLocal = $state(""), moveZone = $state("");
  let moveAttempt;
  let request, mutation, offerRequest, voiceArmRequest, voiceDeadline;
  let voiceWindow = $state("");

  function closeVoiceWindow() {
    if (voiceArmRequest) { voiceArmRequest = null; }
    clearTimeout(voiceDeadline);
    if (!voiceWindow) return;
    const id = voiceWindow;
    voiceWindow = "";
    void revokeCommitmentVoice(id).catch(() => {}); // The station also expires it.
  }

  async function openVoiceWindow() {
    if (!open || finishing || voiceArmRequest || voiceWindow || document.visibilityState !== "visible") return;
    if (!confirm("Открыть короткий доступ к договорённостям? Подтвердите, что вы одни. Окно действует 90 секунд и не включает микрофон само.")) return;
    const scope = state, marker = {};
    voiceArmRequest = marker;
    completionMessage = "";
    try {
      const id = await armCommitmentVoice(scope, true);
      if (voiceArmRequest !== marker || !open || state.active !== scope.active || document.visibilityState !== "visible") {
        void revokeCommitmentVoice(id).catch(() => {});
        return;
      }
      voiceWindow = id;
      voiceDeadline = setTimeout(closeVoiceWindow, 90000);
    } catch (e) {
      if (voiceArmRequest === marker && open) completionMessage = e.message || "Не удалось разрешить голосовое управление.";
    } finally { if (voiceArmRequest === marker) voiceArmRequest = null; }
  }

  async function reviewVoice(item) {
    if (!voiceWindow || finishing || !open || item.voiceReview?.windowId !== voiceWindow) return;
    const kind = item.voiceReview.kind;
    const operation = kind === "reminder" ? "поставить напоминание" : "завершить договорённость";
    if (!confirm(`Разрешить голосом ${operation}: «${item.goal}», ${deadline(item)}?`)) return;
    const controller = new AbortController(); mutation = controller; finishing = item.id;
    try {
      await reviewVoiceCommitment(state, item, voiceWindow, controller.signal);
      if (mutation !== controller || !open) return;
      completionMessage = kind === "reminder"
        ? "Скажите «подтверждаю напоминание». Если разговор уже закончился, сначала позовите ассистента."
        : "Скажите «подтверждаю завершение». Если разговор уже закончился, сначала позовите ассистента.";
    } catch (e) {
      if (mutation === controller && open) completionMessage = e.message || "Не удалось разрешить подтверждение.";
    } finally {
      if (mutation === controller) { mutation = undefined; finishing = ""; }
    }
  }

  function canRefreshOffers() {
    if (voiceWindow && open && document.visibilityState === "visible" && !finishing && !drafting && !editingItem && !error) return true;
    return shouldRefreshCommitmentOffers(state, entries, {
      open, visible: document.visibilityState === "visible",
      busy: !!(finishing || drafting || editingItem || error || state?.manual_focus?.active),
    });
  }

  async function refreshOffers() {
    if (request || offerRequest || !canRefreshOffers()) return;
    const pending = new AbortController();
    const profile = state.active, generation = commitmentRouteGeneration(state);
    offerRequest = pending;
    try {
      const rows = await activeCommitments(state, pending.signal);
      if (offerRequest === pending && canRefreshOffers() && state.active === profile &&
          commitmentRouteGeneration(state) === generation) entries = rows;
    } catch { /* The existing list stays usable; retry while the owner keeps it visible. */ }
    finally { if (offerRequest === pending) offerRequest = undefined; }
  }

  function abortOfferRead() {
    offerRequest?.abort();
    offerRequest = undefined;
  }

  onMount(() => {
    const timer = setInterval(() => void refreshOffers(), 8000);
    const voiceRefresh = setInterval(() => { if (voiceWindow) void refreshOffers(); }, 1200);
    const onVisibility = () => {
      if (document.visibilityState === "visible") void refreshOffers();
      else { abortOfferRead(); closeVoiceWindow(); }
    };
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      clearInterval(timer); clearInterval(voiceRefresh);
      document.removeEventListener("visibilitychange", onVisibility);
      abortOfferRead();
    };
  });

  function clearDraft() {
    drafting = false; goal = ""; dueLocal = ""; draftZone = ""; draftAttempt = undefined;
  }
  function openDraft() {
    if (!open || finishing || editingItem || cap?.panel_only !== true || !state.settings?.timezone) return;
    clearDraft();
    draftZone = state.settings.timezone;
    drafting = true;
  }

  function clearMove() {
    editingItem = null; moveLocal = ""; moveZone = ""; moveAttempt = undefined;
  }

  function exactActiveRow(item) {
    return entries?.some(row => row.id === item.id && row.status === "active" && row.reminderConsent === true &&
      row.goal === item.goal && row.dueMs === item.dueMs && row.timeZone === item.timeZone);
  }

  function openMove(item) {
    if (!open || finishing || drafting || cap?.panel_only !== true || !state.settings?.timezone || !exactActiveRow(item)) return;
    clearMove(); editingItem = item; moveZone = state.settings.timezone;
  }

  async function submitMove(event) {
    event.preventDefault();
    const item = editingItem, local = moveLocal, zone = moveZone;
    if (!open || finishing || !item || !local || zone !== state.settings?.timezone || !exactActiveRow(item)) return;
    const profile = state.active, generation = commitmentRouteGeneration(state);
    const signature = JSON.stringify([profile, generation, item.id, item.goal, item.dueMs, item.timeZone, local, zone]);
    if (moveAttempt?.signature !== signature) moveAttempt = { signature, eventId: newCommitmentEventId() };
    if (!confirm(`Перенести «${item.goal}» на ${local.replace("T", " ")} (${zone})?`)) return;
    const controller = new AbortController(); mutation = controller; finishing = item.id; completionMessage = "";
    const scoped = () => mutation === controller && open && state.active === profile && commitmentRouteGeneration(state) === generation;
    const applyRow = row => { entries = entries.map(previous => previous.id === item.id ? row : previous); clearMove(); };
    try {
      const { row, timersSynced } = await rescheduleActiveCommitment(state, item, local, zone, moveAttempt.eventId, controller.signal);
      if (!scoped()) return;
      applyRow(row);
      completionMessage = timersSynced ? "Новый срок подтверждён." : "Новый срок подтверждён. Таймер синхронизируется автоматически.";
    } catch (e) {
      if (!scoped()) return;
      completionMessage = e.message || "Новый срок не подтверждён.";
      // Do not replace the list on an uncertain POST. Only its exact owner row
      // with the requested new deadline can reconcile this operation.
      try {
        const rows = await activeCommitments(state, controller.signal);
        if (!scoped()) return;
        const row = rows.find(candidate => activeRescheduleReadbackMatches(item, local, zone, candidate));
        if (row && editingItem === item && moveLocal === local && moveZone === zone) {
          applyRow(row); completionMessage = "Новый срок подтверждён обновлённым списком.";
        }
      } catch { /* Preserve original row and entered date. */ }
    } finally {
      if (mutation === controller) { mutation = undefined; finishing = ""; }
    }
  }

  async function closeActive(item, action) {
    if (!open || finishing || drafting || editingItem || cap?.panel_only !== true || !exactActiveRow(item)) return;
    const question = action === "delete" ? `Удалить «${item.goal}» и её личные данные без возможности восстановления?`
      : `Отменить «${item.goal}» и остановить её напоминание?`;
    if (!confirm(question)) return;
    const profile = state.active, generation = commitmentRouteGeneration(state);
    const controller = new AbortController(); mutation = controller; finishing = item.id; completionMessage = "";
    const scoped = () => mutation === controller && open && state.active === profile && commitmentRouteGeneration(state) === generation;
    try {
      const synced = await closeActiveCommitment(state, item, action, true, newCommitmentEventId(), controller.signal);
      if (!scoped()) return;
      entries = entries.filter(row => row.id !== item.id);
      completionMessage = (action === "delete" ? "Договорённость удалена." : "Договорённость отменена.") +
        (synced ? "" : " Список таймеров синхронизируется автоматически.");
    } catch (e) {
      if (scoped()) completionMessage = (e.message || "Результат действия не подтверждён.") + " Исходная строка сохранена до обновления списка.";
    } finally {
      if (mutation === controller) { mutation = undefined; finishing = ""; }
    }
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
    closeVoiceWindow();
    abortOfferRead();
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
    clearMove();
  }

  $effect(() => {
    if (shownProfile && !open) hide();
    else if (finishing || drafting || editingItem || state?.manual_focus?.active) abortOfferRead();
  });

  onDestroy(hide);

  async function load() {
    if (!allowed || finishing) return;
    abortOfferRead();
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
    } finally { if (request === loadRequest) request = undefined; }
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
        {#if cap?.panel_only === true && !drafting && !editingItem && state.settings?.timezone}
          <button type="button" class="q-btn" disabled={!!finishing} onclick={openDraft}>Новая договорённость</button>
        {/if}
        {#if cap?.owner_voice_window === true && !voiceWindow}
          <button type="button" class="q-btn" disabled={!!finishing || !!editingItem} onclick={openVoiceWindow}>Голосовое окно на 90 секунд</button>
        {:else if voiceWindow}
          <button type="button" class="q-btn" onclick={closeVoiceWindow}>Закрыть голосовое окно</button>
        {/if}
        <button type="button" class="q-btn" disabled={!!finishing || !!editingItem} onclick={load}>Обновить</button>
        <button type="button" class="q-btn" onclick={hide}>Скрыть</button>
      {/if}
    </div>
  </div>
  <div class="q-panel">
    {#if open && voiceWindow}
      <p class="q-small" role="status">Позовите ассистента в течение 90 секунд. Например: «Надо закончить презентацию завтра в восемнадцать часов» или «Что осталось?». Цели видны только здесь; для напоминания нужно дополнительно подтвердить черновик.</p>
    {/if}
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
    {#if open && editingItem}
      <form class="f" onsubmit={submitMove} aria-label="Перенос срока договорённости">
        <p class="q-small">{editingItem.goal}</p>
        <label for="q-commitment-move-due">Новый срок ({moveZone})</label>
        <input id="q-commitment-move-due" class="q-input" type="datetime-local" required bind:value={moveLocal} disabled={!!finishing}>
        {#if moveZone !== state.settings?.timezone}<p class="q-small q-err-text">Часовой пояс изменился. Откройте перенос заново.</p>{/if}
        <div class="q-section-actions">
          <button type="submit" class="q-btn primary" disabled={!!finishing || !moveLocal || moveZone !== state.settings?.timezone}>Подтвердить перенос</button>
          <button type="button" class="q-btn" disabled={!!finishing} onclick={clearMove}>Отмена</button>
        </div>
      </form>
    {/if}
    {#if !supported}
      <p class="q-muted">Список договорённостей не поддерживается в этой версии ядра.</p>
    {:else if !connected}
      <p class="q-muted">{capabilityReason(state, "commitments", "Список договорённостей не подключён.")}</p>
      {#if ["opt_in_required", "runtime_unavailable"].includes(cap?.readiness)}
        <a class="q-btn" href="/plugins/jarvis-brain-ext">Настройки Jarvis Brain Ext</a>
      {/if}
    {:else if hiddenByPrivacy}
      <p class="q-muted">Личные данные скрыты в текущем режиме доступа.</p>
    {:else if !state?.active}
      <p class="q-muted">Выберите активного ассистента, чтобы посмотреть договорённости.</p>
    {:else if !open}
      <p class="q-muted">Цели и сроки активного ассистента скрыты до нажатия. Их видит только владелец, вошедший в панель.</p>
      {#if cap?.live_panel_offers === true}
        <p class="q-muted">Напоминания появляются в открытом списке после срабатывания штатного таймера. Колонка их не озвучивает.</p>
      {/if}
      <div class="q-section-actions">
        <button type="button" class="q-btn" onclick={load}>Показать личный список</button>
        {#if cap?.readiness === "ready"}
          <a class="q-btn" href="/plugins/jarvis-brain-ext">Настройки напоминаний</a>
        {/if}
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
              {#if item.offerDue}<small role="status">Срок наступил. Нужна помощь? Напишите ассистенту.</small>{/if}
              {#if item.expired}<small>Срок черновика истёк. Отмените его и задайте новый.</small>{/if}
            </div>
            <div class="q-section-actions">
              <span class="q-badge">{item.status === "active" ? "активна" : "ожидает подтверждения"}</span>
              {#if voiceWindow && item.voiceReview?.windowId === voiceWindow && !item.voiceReview.acknowledged}
                <button type="button" class="q-btn" disabled={!!finishing} onclick={() => reviewVoice(item)}>Разрешить голосовое подтверждение</button>
              {/if}
              {#if cap?.panel_only === true && item.status === "active"}
                <button type="button" class="q-btn" disabled={!!finishing || !!editingItem} onclick={() => complete(item)}>Выполнено</button>
                <button type="button" class="q-btn" disabled={!!finishing || drafting || !!editingItem || !item.dueMs || !item.timeZone || item.reminderConsent !== true || !state.settings?.timezone} onclick={() => openMove(item)}>Перенести</button>
                <button type="button" class="q-btn" disabled={!!finishing || drafting || !!editingItem || !item.dueMs || !item.timeZone || item.reminderConsent !== true} onclick={() => closeActive(item, "cancel")}>Отменить</button>
                <button type="button" class="q-btn" disabled={!!finishing || drafting || !!editingItem || !item.dueMs || !item.timeZone || item.reminderConsent !== true} onclick={() => closeActive(item, "delete")}>Удалить</button>
              {:else if cap?.panel_only === true && item.status === "pending"}
                <button type="button" class="q-btn" disabled={!!finishing || !!editingItem || !item.dueMs || item.expired} onclick={() => pendingAction(item, true)}>Подтвердить срок</button>
                <button type="button" class="q-btn" disabled={!!finishing || !!editingItem} onclick={() => pendingAction(item, false)}>Отменить черновик</button>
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
