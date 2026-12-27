<script>
  import { icon } from "#helpers/core.js";
  import ProactiveEvents from "#components/ProactiveEvents.svelte";
  import { engineName, isClassicProfile, voiceEnabled, voiceName, speaker } from "#state/panelState.js";
  import { readOverview } from "../../routes/components/HomeOverview/overview.js";

  let { metricsVisible = false } = $props();
  let state = $derived($speaker);
  let showFullModel = $state(false);
  let activeProfile = $derived(
    state?.profiles?.find((p) => p.id === state.active) || state?.profiles?.[0] || null
  );
  let overview = $derived(state ? readOverview(state) : null);

  let providerLabel = $derived(activeProfile ? engineName(activeProfile) : "Не задан");
  let modelLabel = $derived.by(() => {
    const model = activeProfile?.model;
    return typeof model === "string" && model.trim() ? model.trim() : "";
  });
  let fallbackLabel = $derived.by(() => {
    const fb = activeProfile?.voice_fallback;
    if (!fb || !String(fb).trim()) return "Не задан";
    return voiceName(fb);
  });
  let ttsLabel = $derived.by(() => {
    if (!activeProfile) return "—";
    if (isClassicProfile(activeProfile)) {
      const tts = activeProfile.tts_engine || "";
      if (tts === "none") return "Без озвучки";
      if (!tts) return "—";
      const pluginName = (state?.tts_plugins || []).find((x) => x.id === tts)?.name;
      return activeProfile.tts_voice || pluginName || tts;
    }
    if (!voiceEnabled(activeProfile.engine)) return "Выключен";
    return activeProfile.voice ? voiceName(activeProfile.voice) : "По умолчанию";
  });
  let deviceLabel = $derived.by(() => {
    const sys = state?.sys || {};
    if (!metricsVisible && sys.mem_total_mb && sys.mem_avail_mb != null) {
      const used = sys.mem_total_mb - sys.mem_avail_mb;
      return `${used}/${sys.mem_total_mb} МБ`;
    }
    if (overview?.micMuted) return "Микрофон выкл.";
    if (overview?.micOnline) return "На связи";
    return state?.version ? `v${state.version}` : "—";
  });
  let deviceCaption = $derived(
    !metricsVisible && state?.sys?.mem_total_mb && state?.sys?.mem_avail_mb != null
      ? "Память"
      : "Колонка"
  );
</script>

<section class="q-section q-stats-section" aria-label="Инфо">
  <div class="q-stats-head-row">
    <h2 class="q-stats-title">Инфо</h2>
    <a class="q-stats-link" href="/?section=diagnostics" data-q-focus aria-label="Открыть диагностику">
      Диагностика {@html icon("right")}
    </a>
  </div>

  <div class="q-stats-rows">
    <div class="q-stats-cell" title={providerLabel}>
      <span class="q-stat-value">{providerLabel}</span>
      <span class="q-stat-label">Провайдер</span>
    </div>
    {#if modelLabel}
      <button
        type="button"
        class="q-stats-cell q-stats-btn"
        aria-expanded={showFullModel}
        onclick={() => showFullModel = !showFullModel}
        title={modelLabel}
      >
        <span class="q-stat-value" class:is-expanded={showFullModel}>{modelLabel}</span>
        <span class="q-stat-label">Модель</span>
      </button>
    {/if}
    <div class="q-stats-cell" title={ttsLabel}>
      <span class="q-stat-value">{ttsLabel}</span>
      <span class="q-stat-label">Голос</span>
    </div>
    <div class="q-stats-cell" title={fallbackLabel}>
      <span class="q-stat-value">{fallbackLabel}</span>
      <span class="q-stat-label">Резерв</span>
    </div>
    <div class="q-stats-cell" title={deviceLabel}>
      <span class="q-stat-value">{deviceLabel}</span>
      <span class="q-stat-label">{deviceCaption}</span>
    </div>
  </div>
  <ProactiveEvents compact />
</section>

<style>
  .q-stats-section {
    display: flex;
    flex-direction: column;
    gap: 12px;
    min-width: 0;
  }
  .q-stats-head-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    min-height: 24px;
  }
  .q-stats-title {
    margin: 0;
    color: var(--q-text);
    font-size: 14px;
    line-height: 22px;
    font-weight: 400;
  }
  .q-stats-link {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: 13px;
    line-height: 20px;
    color: var(--q-muted);
    text-decoration: none;
    flex: none;
  }
  .q-stats-link:hover { color: var(--q-accent); }
  .q-stats-link:focus-visible { outline: 2px solid var(--q-accent); outline-offset: 2px; border-radius: var(--q-radius-inner); }
  .q-stats-link :global(.ic) { width: 14px; height: 14px; }
  .q-stats-rows {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(140px, 1fr));
    gap: 8px;
    align-items: stretch;
  }
  .q-stats-cell {
    display: flex;
    flex-direction: column;
    justify-content: center;
    gap: 4px;
    min-width: 0;
    min-height: 62px;
    padding: 10px 12px;
    border-radius: var(--q-radius-ctl);
    background: transparent;
    border: 1px solid var(--q-border);
    text-align: left;
  }
  .q-stats-btn {
    font: inherit;
    color: inherit;
    cursor: pointer;
  }
  .q-stats-btn:focus-visible { outline: 2px solid var(--q-accent); outline-offset: 2px; }
  .q-stat-value {
    font-family: var(--q-mono);
    font-size: 14px;
    line-height: 20px;
    font-weight: 400;
    font-variant-numeric: tabular-nums;
    color: var(--q-text);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .q-stat-value.is-expanded { white-space: normal; overflow-wrap: anywhere; }
  .q-stat-label { font-size: 12px; line-height: 16px; color: var(--q-muted); }
  @media (max-width: 600px) {
    .q-stats-rows { grid-template-columns: repeat(2, minmax(0, 1fr)); }
    .q-stats-rows > :last-child:nth-child(odd) { grid-column: 1 / -1; }
  }
</style>
