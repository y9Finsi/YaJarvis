<script>
  import { icon } from "#helpers/core.js";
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

<section class="q-panel q-stats-panel" aria-label="Состояние колонки">
  <a class="q-stats-head" href="/?section=diagnostics" data-q-focus aria-label="Состояние колонки — открыть диагностику">
    <span class="q-section-title">Состояние колонки</span>
    <span class="q-stats-link">Диагностика {@html icon("right")}</span>
  </a>

  <div class="q-stats-rows">
    <div class="q-stats-group" aria-label="Ассистент">
      <div class="q-stats-cell">
        <span class="q-stat-value">{providerLabel}</span>
        <span class="q-stat-label">Провайдер</span>
      </div>
      {#if modelLabel}
        <button
          type="button"
          class="q-stats-cell q-stats-btn"
          aria-expanded={showFullModel}
          onclick={() => showFullModel = !showFullModel}
        >
          <span class="q-stat-value" class:is-expanded={showFullModel}>{modelLabel}</span>
          <span class="q-stat-label">Модель</span>
        </button>
      {/if}
      <div class="q-stats-cell">
        <span class="q-stat-value">{ttsLabel}</span>
        <span class="q-stat-label">Голос</span>
      </div>
      <div class="q-stats-cell">
        <span class="q-stat-value">{fallbackLabel}</span>
        <span class="q-stat-label">Резерв</span>
      </div>
    </div>
    <div class="q-stats-cell q-stats-device">
      <span class="q-stat-value">{deviceLabel}</span>
      <span class="q-stat-label">{deviceCaption}</span>
    </div>
  </div>
</section>

<style>
  .q-stats-panel {
    background: var(--q-card);
    border-radius: 16px;
    padding: 16px;
    gap: 12px;
  }
  .q-stats-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    min-height: 32px;
    color: var(--q-text);
    text-decoration: none;
  }
  .q-stats-head:hover .q-stats-link { color: var(--q-accent); }
  .q-stats-head:focus-visible { outline: 2px solid var(--q-accent); outline-offset: 2px; border-radius: 8px; }
  .q-stats-link {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: 13px;
    color: var(--q-text-2);
    flex: none;
  }
  .q-stats-link :global(.ic) { width: 14px; height: 14px; }
  .q-stats-rows {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    gap: 8px;
    align-items: stretch;
  }
  .q-stats-group {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(120px, 1fr));
    gap: 8px;
    min-width: 0;
  }
  .q-stats-cell {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
    padding: 10px 12px;
    border-radius: 12px;
    background: var(--q-elevated);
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
    font-size: 14px;
    line-height: 20px;
    font-weight: 500;
    color: var(--q-text);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .q-stat-value.is-expanded { white-space: normal; overflow-wrap: anywhere; }
  .q-stat-label { font-size: 13px; line-height: 18px; color: var(--q-muted); }
  .q-stats-device { min-width: 118px; }
  @media (max-width: 600px) {
    .q-stats-rows { grid-template-columns: 1fr; }
    .q-stats-group { grid-template-columns: repeat(2, minmax(0, 1fr)); }
    .q-stats-device { min-width: 0; }
  }
</style>
