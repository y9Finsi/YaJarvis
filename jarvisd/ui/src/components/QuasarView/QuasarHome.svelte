<script>
  import { onMount } from "svelte";
  import { page } from "$app/state";
  import QuasarSubnav from "./QuasarSubnav.svelte";
  import { HOME_SECTIONS, homeSection, sectionTabs, widgetsForSection } from "./subcategories.js";
  import { hasDrafts, QUESTION } from "#helpers/drafts.js";
  import { api, icon, toast } from "#helpers/core.js";
  import { plCatalog, plHasUpdate, plLoad } from "#state/plugins.js";
  import { getPanel } from "#state/panelContext.js";
  import { S, speaker } from "#state/panelState.js";
  import { HOME_WIDGETS, moveHomeWidget, normalizeHomeLayout, readHomeLayout, writeHomeLayout } from "./homeLayout.js";
  import QuasarStats from "./QuasarStats.svelte";
  import { filterNeutralEvents, hasCapability } from "./ambientApi.js";
  import HomeChat from "../../routes/components/HomeChat/HomeChat.svelte";
  import HomeMetrics from "../../routes/components/HomeMetrics/HomeMetrics.svelte";
  import HomePlayer from "../../routes/components/HomePlayer/HomePlayer.svelte";
  import HomeSchedule from "../../routes/components/HomeSchedule.svelte";
  import HomeLogs from "../../routes/components/HomeLogs/HomeLogs.svelte";
  import { readOverview } from "../../routes/components/HomeOverview/overview.js";
  import QuasarPinned from "./QuasarPinned.svelte";

  let { training = false } = $props();

  const seenUpdates = "yajarvis.updates.dismissed";
  let updates = $state.raw(null);
  let updateKey = $derived(
    updates
      ? [updates.core, ...updates.official, ...updates.community].map((u) => u?.key || u).filter(Boolean).join(",")
      : ""
  );
  let dismissedUpdates = $state("");
  let showUpdates = $derived(!!updateKey && updateKey !== dismissedUpdates);

  async function loadUpdates() {
    try { dismissedUpdates = localStorage.getItem(seenUpdates) || ""; } catch {}
    try {
      const core = await api("GET", "/api/update");
      if (!core?.check) return;
      const inventory = await plLoad({ strict: true });
      await Promise.all([plCatalog(false, "official"), plCatalog(false, "community")]);
      const fresh = inventory.installed.filter((p) => plHasUpdate(p)).map((p) => ({
        name: p.name || p.id, official: !!p.official, key: `${p.id}@${p.version}`,
      }));
      updates = {
        core: core.available && core.latest ? { key: "core@" + core.latest, version: core.latest } : null,
        official: fresh.filter((p) => p.official),
        community: fresh.filter((p) => !p.official),
      };
    } catch { /* без сети — просто без карточки */ }
  }

  function dismissUpdates() {
    try { localStorage.setItem(seenUpdates, updateKey); } catch {}
    dismissedUpdates = updateKey;
  }

  function names(list) {
    return list.length > 2 ? `${list[0].name}, ${list[1].name} и ещё ${list.length - 2}` : list.map((p) => p.name).join(", ");
  }

  const { poll, onPoll } = getPanel();
  let overview = $state.raw(readOverview(S));
  let chat = $state();
  let metrics = $state();
  let logs = $state();
  let schedule = $state();
  let refreshing = $state(false);
  let neutralEvents = $derived.by(() => {
    if (!hasCapability($speaker, "events")) return [];
    const audience = $speaker?.audience || "unknown";
    return filterNeutralEvents($speaker?.events, audience);
  });

  let layout = $state.raw(normalizeHomeLayout());
  let editing = $state(false);
  const homeTabs = sectionTabs("/", HOME_SECTIONS);
  let category = $derived(homeSection(page.url));
  let availableWidgets = $derived(layout.order.filter((id) =>
    (id !== "events" || neutralEvents.length) && (id !== "updates" || showUpdates)));
  let hiddenAvailable = $derived(availableWidgets.filter((id) => layout.hidden.includes(id)));
  let ordered = $derived(widgetsForSection(
    category,
    category === "overview" ? availableWidgets.filter((id) => !layout.hidden.includes(id)) : availableWidgets
  ));

  function toggleHidden(id) {
    if (id === "chat" && !layout.hidden.includes(id) && hasDrafts() && !confirm(QUESTION)) return;
    setLayout({
      ...layout,
      hidden: layout.hidden.includes(id)
        ? layout.hidden.filter((entry) => entry !== id)
        : [...layout.hidden, id],
    });
  }

  function restoreAllHidden() {
    setLayout({ ...layout, hidden: [] });
  }

  function resetLayout() {
    setLayout(normalizeHomeLayout());
  }

  function setLayout(next) {
    layout = next;
    try { writeHomeLayout(next, localStorage); }
    catch { toast("Браузер не сохранил раскладку", true); }
  }

  function move(id, step) {
    setLayout(moveHomeWidget(layout, id, ordered[ordered.indexOf(id) + step]));
  }

  function toggleWidth(id) {
    setLayout({
      ...layout,
      full: layout.full.includes(id)
        ? layout.full.filter((entry) => entry !== id)
        : [...layout.full, id],
    });
  }

  onMount(() => {
    try { layout = readHomeLayout(localStorage); } catch { /* keep defaults */ }
    void loadUpdates();
    return onPoll(() => {
      overview = readOverview(S);
      chat?.refresh();
      metrics?.refresh();
      logs?.refresh();
      schedule?.refresh();
    });
  });

  async function refreshChat() {
    if (refreshing) return;
    refreshing = true;
    try {
      await poll();
      chat?.refresh();
    } finally {
      refreshing = false;
    }
  }
</script>

{#snippet chatWidget()}
  <section class="q-chat-shell" aria-label="Общение">
    <div
      class="dashboard q-native-widget q-chat-card"
      class:q-chat-compact={category === "overview"}
      class:q-chat-full={category === "chat"}
    >
      <section class="tg">
        <HomeChat compact={category === "overview"} {poll} {overview} bind:this={chat} />
      </section>
      <button
        class="q-icon-btn-sm q-chat-refresh"
        type="button"
        onclick={refreshChat}
        disabled={refreshing}
        title="Обновить диалоги"
        aria-label="Обновить диалоги"
      >
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
          <path d="M20 7v5h-5M4 17v-5h5M6.1 8a7 7 0 0 1 11.5-2.6L20 8M4 16l2.4 2.6A7 7 0 0 0 17.9 16" />
        </svg>
      </button>
    </div>
  </section>
{/snippet}

{#snippet eventsWidget()}
  <section class="q-section" aria-label="Сводка событий">
    <div class="q-section-head">
      <h2 class="q-section-title">События</h2>
    </div>
    <div class="q-panel q-surface-card">
      <div class="q-fact-list">
        {#each neutralEvents as ev (ev.id)}
          <div class="q-fact-row">
            <span>{ev.title}</span>
            <span class="q-badge">{ev.status}</span>
          </div>
        {/each}
      </div>
    </div>
  </section>
{/snippet}

{#snippet updatesWidget()}
  <aside class="q-panel q-surface-card" id="update-notice" aria-label="Доступны обновления">
    <div class="q-section-head">
      <b class="q-section-title">Вышли обновления</b>
      <button type="button" class="q-icon-btn-sm" id="update-dismiss" onclick={dismissUpdates} aria-label="Скрыть до следующих версий">
        {@html icon("x")}
      </button>
    </div>
    <div class="q-chip-row">
      {#if updates.core}
        <a class="q-btn" href="/security#updates">Ядро {updates.core.version}</a>
      {/if}
      {#if updates.official.length}
        <a class="q-btn" href="/plugins?section=updates" title={names(updates.official)}>
          {updates.official.length === 1 ? updates.official[0].name : "Плагины: " + names(updates.official)}
        </a>
      {/if}
      {#if updates.community.length}
        <a class="q-btn" href="/plugins?section=updates" title={names(updates.community)}>
          Сообщество: {names(updates.community)}
        </a>
      {/if}
    </div>
  </aside>
{/snippet}

<div class="q-home-group">
  <div class="q-home-bar">
    <div class="q-home-subnav-wrap">
      <QuasarSubnav tabs={homeTabs} active={category} label="Главная: разделы" />
    </div>
    {#if category === "overview"}
      <button
        type="button"
        class="q-btn q-edit-toggle"
        aria-expanded={editing}
        aria-label={editing ? "Готово" : "Настроить сетку"}
        title={editing ? "Готово" : "Настроить сетку"}
        onclick={() => editing = !editing}
      >
        <span class="q-edit-icon" aria-hidden="true">{@html icon(editing ? "check" : "tune")}</span>
        <span class="q-edit-label">{editing ? "Готово" : "Настроить сетку"}</span>
      </button>
    {/if}
  </div>

  {#if category === "overview" && editing}
    <div class="q-panel q-home-editor" role="region" aria-label="Настройка сетки главной">
      <div class="q-section-head">
        <span class="q-section-title">Раскладка обзора</span>
        <div class="q-section-actions" role="group" aria-label="Количество колонок">
          <button type="button" class="q-btn" aria-pressed={layout.columns === 1} onclick={() => setLayout({ ...layout, columns: 1 })}>1 колонка</button>
          <button type="button" class="q-btn" aria-pressed={layout.columns === 2} onclick={() => setLayout({ ...layout, columns: 2 })}>2 колонки</button>
          <button type="button" class="q-btn" onclick={resetLayout}>Сбросить сетку</button>
        </div>
      </div>
      {#if hiddenAvailable.length}
        <div class="q-editor-hidden">
          <span class="q-muted">Скрытые:</span>
          <div class="q-section-actions">
            {#each hiddenAvailable as id (id)}
              <button type="button" class="q-btn" onclick={() => toggleHidden(id)}>Показать: {HOME_WIDGETS[id]}</button>
            {/each}
            {#if hiddenAvailable.length > 1}
              <button type="button" class="q-btn" onclick={restoreAllHidden}>Показать все</button>
            {/if}
          </div>
        </div>
      {/if}
      <p class="q-muted">Стрелки меняют порядок виджетов. В режиме двух колонок широкий виджет занимает весь ряд; на узком экране виджеты всегда в одну колонку.</p>
    </div>
  {/if}
</div>

{#if category === "overview"}<QuasarPinned mode="quick" {training} />{/if}

{#if category === "overview" && ordered.length === 0}
  <div class="q-panel q-home-empty" role="status">
    <p class="q-small">Все виджеты на обзоре скрыты.</p>
    <div class="q-section-actions">
      <button type="button" class="q-btn primary" onclick={restoreAllHidden}>Показать все виджеты</button>
      <button type="button" class="q-btn" onclick={resetLayout}>Сбросить сетку</button>
      {#if !editing}
        <button type="button" class="q-btn" onclick={() => editing = true}>Настроить сетку</button>
      {/if}
    </div>
  </div>
{:else}
  <div class="q-home-grid" data-columns={layout.columns}>
    {#each ordered as id, i (id)}
      <div class="q-home-widget" data-widget={id} class:full={category !== "overview" || layout.full.includes(id) || ordered.length === 1}>
        {#if editing && category === "overview"}
          <div class="q-widget-tools" role="group" aria-label={"Раскладка: " + HOME_WIDGETS[id]}>
            <span>{HOME_WIDGETS[id]}</span>
            <div class="q-section-actions">
              <button type="button" class="q-btn" aria-label={"Переместить раньше: " + HOME_WIDGETS[id]} disabled={i === 0} onclick={() => move(id, -1)}>↑</button>
              <button type="button" class="q-btn" aria-label={"Переместить позже: " + HOME_WIDGETS[id]} disabled={i === ordered.length - 1} onclick={() => move(id, 1)}>↓</button>
              <button type="button" class="q-btn" aria-pressed={layout.full.includes(id)} disabled={layout.columns === 1} onclick={() => toggleWidth(id)}>На весь ряд</button>
              <button type="button" class="q-btn" onclick={() => toggleHidden(id)}>Скрыть</button>
            </div>
          </div>
        {/if}
        {#if id === "stats"}<QuasarStats />
        {:else if id === "chat"}{@render chatWidget()}
        {:else if id === "events"}{@render eventsWidget()}
        {:else if id === "player"}<div class="dashboard q-native-widget"><div class="music-panel"><HomePlayer /></div></div>
        {:else if id === "schedule"}<div class="dashboard q-native-widget"><HomeSchedule bind:this={schedule} /></div>
        {:else if id === "metrics"}<div class="dashboard q-native-widget"><HomeMetrics bind:this={metrics} /></div>
        {:else if id === "logs"}<div class="dashboard q-native-widget"><HomeLogs bind:this={logs} /></div>
        {:else if id === "updates"}{@render updatesWidget()}{/if}
      </div>
    {/each}
  </div>
{/if}

<style>
  .q-home-group {
    display: grid;
    gap: 12px;
    min-width: 0;
  }
  .q-home-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    flex-wrap: nowrap;
    min-width: 0;
  }
  .q-home-subnav-wrap {
    flex: 1 1 auto;
    min-width: 0;
  }
  .q-edit-toggle {
    flex: none;
    margin-left: auto;
    gap: 6px;
  }
  .q-edit-icon {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 16px;
    height: 16px;
  }
  .q-edit-icon :global(.ic) {
    width: 16px;
    height: 16px;
  }
  .q-home-editor,
  .q-surface-card,
  .q-home-empty {
    background: var(--q-card);
    border-radius: 16px;
  }
  .q-editor-hidden {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }
  .q-home-empty {
    align-items: flex-start;
  }
  .q-native-widget {
    display: block;
    min-width: 0;
    height: auto;
  }
  .q-native-widget :global(.card),
  .q-native-widget :global(.kpi),
  .q-native-widget :global(.tg) {
    background-color: var(--q-card);
    border-color: var(--q-border);
    border-radius: 16px;
  }
  .q-native-widget :global(.tg-body) {
    background-color: var(--q-surface);
  }
  .q-native-widget :global(.tg) {
    contain: none;
  }
  .q-native-widget :global(.tg-f) {
    scroll-margin-bottom: 16px;
  }
  .q-chat-shell {
    min-width: 0;
  }
  .q-chat-card {
    position: relative;
  }
  .q-chat-card :global(.tg-h) {
    height: 56px;
    padding: 0 56px 0 16px;
  }
  .q-chat-refresh {
    position: absolute;
    top: 8px;
    right: 8px;
    width: 40px;
    height: 40px;
    z-index: 2;
  }
  .q-chat-refresh:focus-visible,
  .q-edit-toggle:focus-visible {
    outline: 2px solid var(--q-accent);
    outline-offset: 2px;
  }
  .q-native-widget :global(.home-logs) {
    contain: none;
    height: 208px;
    min-height: 208px;
  }
  .q-native-widget :global(.home-logs .logbox) {
    min-height: 80px;
  }
  .q-chat-compact :global(.tg) {
    height: auto;
    min-height: 196px;
  }
  .q-chat-compact :global(.tg-body) {
    flex: none;
    height: auto;
    max-height: clamp(140px, 28dvh, 240px);
    min-height: 64px;
  }
  .q-chat-full :global(.tg) {
    height: min(620px, calc(100dvh - 140px));
    min-height: 200px;
  }
  @media (max-width: 760px) {
    .q-chat-card :global(.tg-h) {
      padding: 0 58px 0 12px;
    }
    .q-chat-refresh {
      top: 6px;
      right: 6px;
      width: 44px;
      height: 44px;
    }
    .q-chat-full :global(.tg) {
      height: min(560px, calc(100dvh - 120px));
      min-height: 180px;
    }
  }
  @media (max-width: 600px) {
    .q-edit-toggle {
      width: 44px;
      min-width: 44px;
      height: 44px;
      min-height: 44px;
      padding: 0;
      border-radius: 10px;
    }
    .q-edit-label {
      display: none;
    }
  }
</style>
