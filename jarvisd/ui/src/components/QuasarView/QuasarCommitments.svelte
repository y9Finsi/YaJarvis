<script>
  import { onDestroy } from "svelte";
  import { speaker } from "#state/panelState.js";
  import { capabilityReason } from "./ambientApi.js";
  import { activeCommitments, canViewCommitments } from "./commitmentsApi.js";

  let state = $derived($speaker);
  let cap = $derived(state?.capabilities?.commitments);
  let supported = $derived(cap?.version === "1.0");
  let connected = $derived(supported && cap?.available === true);
  let hiddenByPrivacy = $derived(
    connected && ((state?.audience != null && state.audience !== "owner_only") || state?.private_mode?.active === true)
  );
  let allowed = $derived(canViewCommitments(state));
  let shownProfile = $state("");
  let open = $derived(allowed && shownProfile === state?.active);
  let entries = $state.raw(null);
  let error = $state("");
  let request;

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
    shownProfile = state.active;
    entries = null;
    error = "";
    try {
      const result = await activeCommitments(state, loadRequest.signal);
      if (request === loadRequest && open) entries = result;
    } catch (e) {
      if (request === loadRequest && open) error = e.message || "Не удалось загрузить договорённости";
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
    <div class="q-section-actions">
      <span class="q-badge" class:ok={badgeMeta.cls === "ok"} class:warn={badgeMeta.cls === "warn"} class:bad={badgeMeta.cls === "bad"}>{badgeMeta.text}</span>
      {#if open}
        <button type="button" class="q-btn" onclick={hide}>Скрыть</button>
      {/if}
    </div>
  </div>
  <div class="q-panel">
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
              {#if due}<small class="q-muted">Срок: {due}{item.timeZone ? ` (${item.timeZone})` : ""}</small>{/if}
            </div>
            <span class="q-badge">{item.status === "active" ? "активна" : "ожидает подтверждения"}</span>
          </div>
        {/each}
      </div>
    {/if}
  </div>
</section>

<style>
  .q-section-title { font-size: 16px; line-height: 24px; font-weight: 500; }
  .q-panel { background: transparent; border-radius: 16px; }
  .q-muted, .q-small { font-size: 13px; line-height: 19px; overflow-wrap: anywhere; }
  .q-btn { min-height: 36px; border-radius: var(--q-radius-ctl); }
  .q-badge { flex: none; white-space: nowrap; }
  @media (max-width: 650px) { .q-btn { min-height: 44px; } }
</style>
