<script>
  import { onMount } from "svelte";
  import { api, icon } from "#helpers/core.js";
  import { PL, plCatalog, plHasUpdate } from "#state/plugins.js";
  import { getPanel } from "#state/panelContext.js";
  import { S, speaker } from "#state/panelState.js";
  import QuasarStats from "./QuasarStats.svelte";
  import { filterNeutralEvents, hasCapability } from "./ambientApi.js";
  import HomeChat from "../../routes/components/HomeChat/HomeChat.svelte";
  import HomeMetrics from "../../routes/components/HomeMetrics/HomeMetrics.svelte";
  import HomePlayer from "../../routes/components/HomePlayer/HomePlayer.svelte";
  import HomeSchedule from "../../routes/components/HomeSchedule.svelte";
  import HomeLogs from "../../routes/components/HomeLogs/HomeLogs.svelte";
  import { readOverview } from "../../routes/components/HomeOverview/overview.js";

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
      PL.data = await api("GET", "/api/plugins");
      await Promise.all([plCatalog(false, "official"), plCatalog(false, "community")]);
      const fresh = (PL.data?.installed || []).filter((p) => plHasUpdate(p)).map((p) => ({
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

  onMount(() => {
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

<QuasarStats />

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
  <div class="q-feed">
    <HomeChat {poll} {overview} bind:this={chat} />
  </div>
</section>

{#if neutralEvents.length}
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
{/if}

<div class="q-home-extra" aria-label="Плеер, расписание и диагностика">
  <HomePlayer />
  <HomeSchedule bind:this={schedule} />
  <HomeMetrics bind:this={metrics} />
  <HomeLogs bind:this={logs} />
</div>

{#if showUpdates}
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
{/if}
