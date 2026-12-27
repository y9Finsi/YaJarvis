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
  let ordered = $derived(widgetsForSection(category, category === "overview" ? availableWidgets.filter(id => !layout.hidden.includes(id)) : availableWidgets));
  function toggleHidden(id) {
    if (id === "chat" && !layout.hidden.includes(id) && hasDrafts() && !confirm(QUESTION)) return;
    setLayout({...layout, hidden: layout.hidden.includes(id) ? layout.hidden.filter(entry => entry !== id) : [...layout.hidden, id]});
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
    setLayout({ ...layout, full: layout.full.includes(id)
      ? layout.full.filter((entry) => entry !== id) : [...layout.full, id] });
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
<section class="q-section" aria-label="Общение">
  <div class="q-section-head">
    <h2 class="q-section-title">Общение</h2>
    <button
      class="q-icon-btn-sm"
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
  <div class="dashboard q-native-widget" class:q-chat-compact={category === "overview"} class:q-chat-full={category === "chat"}>
    <section class="tg"><HomeChat compact={category === "overview"} {poll} {overview} bind:this={chat} /></section>
  </div>
</section>
{/snippet}

{#snippet eventsWidget()}
  <section class="q-section" aria-label="Сводка событий">
    <h2 class="q-section-title">События</h2>
    <div class="q-panel">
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
  <aside class="q-panel" id="update-notice" aria-label="Доступны обновления">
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
        <a class="q-btn" href="/plugins" title={names(updates.official)}>
          {updates.official.length === 1 ? updates.official[0].name : "Плагины: " + names(updates.official)}
        </a>
      {/if}
      {#if updates.community.length}
        <a class="q-btn" href="/plugins" title={names(updates.community)}>
          Сообщество: {names(updates.community)}
        </a>
      {/if}
    </div>
  </aside>
{/snippet}

<div class="q-home-group">
  <QuasarSubnav tabs={homeTabs} active={category} label="Главная: разделы" />
  {#if category === "overview"}
<div class="q-home-layout">
  <button type="button" class="q-btn" aria-expanded={editing} onclick={() => editing = !editing}>
    {editing ? "Готово" : "Настроить сетку"}
  </button>
  {#if editing}
    <div class="q-panel">
      <div class="q-section-actions" role="group" aria-label="Количество колонок">
        <button type="button" class="q-btn" aria-pressed={layout.columns === 1} onclick={() => setLayout({ ...layout, columns: 1 })}>1 колонка</button>
        <button type="button" class="q-btn" aria-pressed={layout.columns === 2} onclick={() => setLayout({ ...layout, columns: 2 })}>2 колонки</button>
        <button type="button" class="q-btn" onclick={() => setLayout(normalizeHomeLayout())}>Сбросить сетку</button>
      </div>
      {#each availableWidgets.filter(id => layout.hidden.includes(id)) as id}<button type="button" class="q-btn" onclick={() => toggleHidden(id)}>Показать: {HOME_WIDGETS[id]}</button>{/each}
      <p class="q-muted">Стрелки меняют порядок виджетов. В режиме двух колонок широкий виджет занимает весь ряд; на узком экране виджеты всегда в одну колонку.</p>
    </div>
  {/if}
</div>
  {/if}
</div>

{#if category === "overview"}<QuasarPinned mode="quick" {training}/>{/if}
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

<style>
  .q-native-widget {display:block;min-width:0;height:auto}
  .q-native-widget :global(.card),.q-native-widget :global(.kpi),.q-native-widget :global(.tg) {background-color:var(--q-card);border-color:var(--q-border)}
  .q-native-widget :global(.tg-body) {background-color:var(--q-surface)}
  .q-native-widget :global(.tg) {contain:none}
  .q-native-widget :global(.home-logs) {contain:none;height:208px;min-height:208px}
  .q-native-widget :global(.home-logs .logbox) {min-height:80px}
  .q-chat-compact :global(.tg) {height:auto;min-height:174px}
  .q-chat-compact :global(.tg-body) {flex:none;height:auto;max-height:120px;min-height:44px}
  .q-chat-full :global(.tg) {height:min(620px,calc(100dvh - 100px));min-height:280px}
  .q-home-group {display:grid;gap:12px;min-width:0}
</style>
