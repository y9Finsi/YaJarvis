<script>
  import { onMount } from "svelte";
  import { page } from "$app/state";
  import { HOME_SECTIONS, homeSection, widgetsForSection } from "./subcategories.js";
  import { hasDrafts, QUESTION } from "#helpers/drafts.js";
  import { api, icon, toast } from "#helpers/core.js";
  import { plCatalog, plHasUpdate, plLoad } from "#state/plugins.js";
  import { getPanel } from "#state/panelContext.js";
  import { S, speaker } from "#state/panelState.js";
  import {
    HOME_WIDGETS,
    computeRenderedFull,
    moveHomeWidget,
    normalizeHomeLayout,
    readHomeLayout,
    writeHomeLayout,
  } from "./homeLayout.js";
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
  let previousLayout = $state.raw(null);
  let editing = $state(false);
  let category = $derived(homeSection(page.url));
  let sectionTitle = $derived(HOME_SECTIONS.find(([id]) => id === category)?.[1] || "Главная");
  let availableWidgets = $derived(layout.order.filter((id) =>
    (id !== "events" || neutralEvents.length) && (id !== "updates" || showUpdates)));
  let hiddenAvailable = $derived(availableWidgets.filter((id) => layout.hidden.includes(id)));
  let ordered = $derived(widgetsForSection(
    category,
    category === "overview" ? availableWidgets.filter((id) => !layout.hidden.includes(id)) : availableWidgets
  ));
  let renderedFull = $derived(category !== "overview" ? new Set(ordered) : computeRenderedFull(layout, ordered));
  let metricsVisible = $derived(ordered.includes("metrics"));

  function toggleHidden(id) {
    if (id === "chat" && !layout.hidden.includes(id) && hasDrafts() && !confirm(QUESTION)) return;
    previousLayout = null;
    setLayout({
      ...layout,
      hidden: layout.hidden.includes(id)
        ? layout.hidden.filter((entry) => entry !== id)
        : [...layout.hidden, id],
    });
  }

  function restoreAllHidden() {
    previousLayout = null;
    setLayout({ ...layout, hidden: [] });
  }

  function resetLayout() {
    previousLayout = layout;
    setLayout(normalizeHomeLayout());
  }

  function undoReset() {
    if (!previousLayout) return;
    setLayout(previousLayout);
    previousLayout = null;
  }

  function setLayout(next) {
    layout = next;
    try { writeHomeLayout(next, localStorage); }
    catch { toast("Браузер не сохранил раскладку", true); }
  }

  function move(id, step) {
    previousLayout = null;
    setLayout(moveHomeWidget(layout, id, ordered[ordered.indexOf(id) + step]));
  }

  function toggleWidth(id) {
    previousLayout = null;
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
      <div class="q-chat-tools">
        {#if category === "overview"}
          <a class="q-icon-btn-sm" href="/?section=chat" title="Открыть полный диалог" aria-label="Открыть полный диалог">
            {@html icon("ext")}
          </a>
        {/if}
        <button
          class="q-icon-btn-sm"
          type="button"
          onclick={refreshChat}
          disabled={refreshing}
          title="Обновить диалоги"
          aria-label="Обновить диалоги"
        >
          {@html icon("refresh")}
        </button>
      </div>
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
  {#if category === "overview"}
    <div class="q-home-bar">
      <div class="q-home-pins-wrap">
        <QuasarPinned mode="home" {training} />
      </div>
      <button
        type="button"
        class="q-btn q-edit-toggle"
        class:active={editing}
        aria-expanded={editing}
        aria-label={editing ? "Готово" : "Настроить сетку"}
        title={editing ? "Готово" : "Настроить сетку"}
        onclick={() => editing = !editing}
      >
        <span class="q-edit-icon" aria-hidden="true">{@html icon(editing ? "done" : "edit")}</span>
        <span class="q-edit-label">{editing ? "Готово" : "Настроить"}</span>
      </button>
    </div>
  {:else}
    <div class="q-subbar">
      <a class="q-btn" href="/">← Главная</a>
      <h1 class="q-home-section-title">{sectionTitle}</h1>
    </div>
  {/if}

  {#if category === "overview" && editing}
    <div class="q-panel q-home-editor" role="region" aria-label="Настройка сетки главной">
      <div class="q-section-head">
        <span class="q-section-title">Раскладка главной</span>
        <div class="q-section-actions">
          <div class="q-desktop-cols q-segmented" role="group" aria-label="На компьютере: количество колонок">
            <button type="button" class:active={layout.columns === 1} aria-pressed={layout.columns === 1} onclick={() => setLayout({ ...layout, columns: 1 })}>1 колонка</button>
            <button type="button" class:active={layout.columns === 2} aria-pressed={layout.columns === 2} onclick={() => setLayout({ ...layout, columns: 2 })}>2 колонки</button>
          </div>
          <button type="button" class="q-btn" onclick={resetLayout}>Сбросить сетку</button>
          {#if previousLayout}
            <button type="button" class="q-btn" onclick={undoReset}>Вернуть прежнюю</button>
          {/if}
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
      <p class="q-muted q-desktop-hint">В режиме двух колонок одиночная карточка перед широкой автоматически занимает весь ряд.</p>
    </div>
  {/if}
</div>

{#if category === "overview" && ordered.length === 0}
  <div class="q-panel q-home-empty" role="status">
    <p class="q-small">Все виджеты на главной скрыты.</p>
    <div class="q-section-actions">
      <button type="button" class="q-btn primary" onclick={restoreAllHidden}>Показать все виджеты</button>
      <button type="button" class="q-btn" onclick={resetLayout}>Сбросить сетку</button>
      {#if !editing}
        <button type="button" class="q-btn" onclick={() => editing = true}>Настроить</button>
      {/if}
    </div>
  </div>
{:else}
  <div class="q-home-grid" data-columns={layout.columns}>
    {#each ordered as id, i (id)}
      <div class="q-home-widget" data-widget={id} class:full={renderedFull.has(id)}>
        {#if editing && category === "overview"}
          <div class="q-widget-tools" role="group" aria-label={"Раскладка: " + HOME_WIDGETS[id]}>
            <span>{HOME_WIDGETS[id]}</span>
            <div class="q-section-actions">
              <button type="button" class="q-btn" aria-label={"Переместить раньше: " + HOME_WIDGETS[id]} disabled={i === 0} onclick={() => move(id, -1)}>↑</button>
              <button type="button" class="q-btn" aria-label={"Переместить позже: " + HOME_WIDGETS[id]} disabled={i === ordered.length - 1} onclick={() => move(id, 1)}>↓</button>
              <button type="button" class="q-btn q-desktop-only" aria-pressed={layout.full.includes(id)} disabled={layout.columns === 1} onclick={() => toggleWidth(id)}>Широкий</button>
              <button type="button" class="q-btn" onclick={() => toggleHidden(id)}>Скрыть</button>
            </div>
          </div>
        {/if}
        {#if id === "stats"}<QuasarStats {metricsVisible} />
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
    gap: 10px;
    min-width: 0;
  }
  .q-home-bar {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }
  .q-home-pins-wrap {
    flex: 1 1 auto;
    min-width: 0;
  }
  .q-home-section-title {
    margin: 0;
    font-size: 20px;
    line-height: 26px;
    font-weight: 600;
  }
  .q-edit-toggle {
    flex: none;
    min-height: 44px;
    gap: 6px;
    padding-inline: 12px;
    border-radius: 10px;
  }
  .q-edit-toggle.active {
    background: var(--q-accent-soft);
    color: var(--q-accent);
    border-color: rgba(106, 169, 255, 0.4);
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
  .q-desktop-cols {
    width: auto;
    flex: none;
  }
  .q-desktop-cols button {
    min-height: 36px;
    padding: 0 12px;
    white-space: nowrap;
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
    display: flex;
    flex-direction: column;
    min-width: 0;
    height: auto;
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
    height: 60px;
  }
  .q-chat-card :global(.tg-h .ib.lg) {
    position: absolute;
    top: 8px;
    right: 108px;
    z-index: 2;
  }
  .q-chat-tools {
    position: absolute;
    top: 8px;
    right: 8px;
    display: flex;
    align-items: center;
    gap: 6px;
    z-index: 2;
  }
  .q-chat-tools :is(a, button) {
    width: 44px;
    height: 44px;
    min-width: 44px;
    min-height: 44px;
    border-radius: 10px;
    border: 1px solid var(--q-border-strong);
    background: var(--q-elevated);
    color: var(--q-text-2);
    display: inline-flex;
    align-items: center;
    justify-content: center;
  }
  .q-chat-tools :is(a, button):hover {
    color: var(--q-text);
    background: var(--q-hover);
  }
  .q-chat-tools :global(.ic) {
    width: 16px;
    height: 16px;
  }
  .q-chat-tools :is(a, button):focus-visible,
  .q-edit-toggle:focus-visible {
    outline: 2px solid var(--q-accent);
    outline-offset: 2px;
  }
  .q-native-widget :global(.home-logs) {
    contain: none;
    min-height: 140px;
    height: auto;
    max-height: 240px;
  }
  .q-native-widget :global(.home-logs .logbox) {
    min-height: 80px;
  }
  .q-chat-compact :global(.tg) {
    height: auto;
    min-height: 184px;
  }
  .q-chat-compact :global(.tg-body) {
    flex: none;
    height: auto;
    max-height: clamp(120px, 24dvh, 210px);
    min-height: 56px;
  }
  .q-chat-full :global(.tg) {
    height: min(620px, calc(100dvh - 140px));
    min-height: 220px;
  }
  @media (max-width: 680px) {
    .q-desktop-cols,
    .q-desktop-only,
    .q-desktop-hint {
      display: none;
    }
  }
  @media (max-width: 600px) {
    .q-edit-toggle {
      width: 44px;
      min-width: 44px;
      height: 44px;
      padding: 0;
    }
    .q-edit-label {
      display: none;
    }
    .q-chat-card :global(.tg-h) {
      padding: 0 142px 0 12px;
    }
    .q-chat-card :global(.tg-h .ib.lg) {
      right: 100px;
    }
    .q-chat-tools {
      gap: 4px;
      right: 6px;
    }
    .q-chat-tools :is(a, button) {
      width: 42px;
      min-width: 42px;
    }
    .q-chat-full :global(.tg) {
      height: min(560px, calc(100dvh - 120px));
      min-height: 180px;
    }
  }
</style>
