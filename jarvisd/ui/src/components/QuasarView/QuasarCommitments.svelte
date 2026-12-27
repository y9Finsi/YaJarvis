<script>
  import { onDestroy } from "svelte";
  import { speaker } from "#state/panelState.js";
  import { activeCommitments, canViewCommitments } from "./commitmentsApi.js";

  let allowed = $derived(canViewCommitments($speaker));
  let shownProfile = $state("");
  let open = $derived(allowed && shownProfile === $speaker?.active);
  let entries = $state.raw(null);
  let error = $state("");
  let request;

  function hide() {
    request?.abort();
    request = undefined;
    shownProfile = "";
    entries = null;
    error = "";
  }

  $effect(() => {
    if (shownProfile && !open) hide();
  });

  onDestroy(hide);

  async function load() {
    if (!allowed) return;
    request?.abort();
    const loadRequest = new AbortController();
    request = loadRequest;
    shownProfile = $speaker.active;
    entries = null;
    error = "";
    try {
      const result = await activeCommitments($speaker, loadRequest.signal);
      if (request === loadRequest && open) entries = result;
    } catch (e) {
      if (request === loadRequest && open) error = e.message;
    }
  }

  function deadline(item) {
    const date = new Date(item.dueMs);
    if (!item.dueMs || !Number.isFinite(date.getTime())) return "";
    const format = { dateStyle: "short", timeStyle: "short", timeZone: item.timeZone };
    try {
      return date.toLocaleString("ru-RU", format);
    } catch {
      return date.toLocaleString("ru-RU");
    }
  }
</script>

<section class="q-section" aria-label="Договорённости">
  <div class="q-section-head">
    <h2 class="q-section-title">Договорённости</h2>
    {#if open}
      <button type="button" class="q-btn" onclick={hide}>Скрыть</button>
    {/if}
  </div>
  <div class="q-panel">
    {#if !allowed}
      <p class="q-muted">Личный список недоступен для текущего режима или не подключён.</p>
    {:else if !open}
      <p class="q-muted">Цели и сроки активного ассистента видит только владелец, вошедший в панель.</p>
      <div>
        <button type="button" class="q-btn" onclick={load}>Показать личный список</button>
      </div>
    {:else if error}
      <p class="q-err-text" role="alert">{error}</p>
      <div><button type="button" class="q-btn" onclick={load}>Повторить</button></div>
    {:else if entries === null}
      <p class="q-muted" role="status">Загрузка договорённостей…</p>
    {:else if entries.length === 0}
      <p class="q-muted">Активных договорённостей нет.</p>
    {:else}
      <div class="q-fact-list">
        {#each entries as item (item.id)}
          {@const due = deadline(item)}
          <div class="q-fact-row">
            <div class="q-fact-body">
              <span>{item.goal}</span>
              {#if due}<small class="q-muted">Срок: {due}{item.timeZone ? ` (${item.timeZone})` : ""}</small>{/if}
            </div>
            <span class="q-badge">{item.status === "active" ? "активна" : "ожидает подтверждения"}</span>
          </div>
        {/each}
      </div>
    {/if}
  </div>
</section>
