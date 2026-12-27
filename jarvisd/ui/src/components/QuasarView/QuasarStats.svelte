<script>
  import { engineName, isClassicProfile, voiceEnabled, voiceName, speaker } from "#state/panelState.js";
  import { readOverview } from "../../routes/components/HomeOverview/overview.js";

  let state = $derived($speaker);
  let activeProfile = $derived(
    state?.profiles?.find((p) => p.id === state.active) || state?.profiles?.[0] || null
  );
  let overview = $derived(state ? readOverview(state) : null);

  let providerLabel = $derived(activeProfile ? engineName(activeProfile) : "Не задан");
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
  let sysLabel = $derived.by(() => {
    const sys = state?.sys || {};
    if (sys.mem_total_mb && sys.mem_avail_mb != null) {
      const used = sys.mem_total_mb - sys.mem_avail_mb;
      return `${used}/${sys.mem_total_mb} МБ`;
    }
    if (overview?.micMuted) return "Микрофон выкл.";
    if (overview?.micOnline) return "На связи";
    return state?.version ? `v${state.version}` : "—";
  });
</script>

<section class="q-section" aria-label="Инфо">
  <h2 class="q-section-title">Инфо</h2>
  <div class="q-stat-grid">
    <div class="q-stat-card" title={providerLabel}>
      <span class="q-stat-value">{providerLabel}</span>
      <span class="q-stat-label">Провайдер</span>
    </div>
    <div class="q-stat-card" title={fallbackLabel}>
      <span class="q-stat-value">{fallbackLabel}</span>
      <span class="q-stat-label">Резерв</span>
    </div>
    <div class="q-stat-card" title={ttsLabel}>
      <span class="q-stat-value">{ttsLabel}</span>
      <span class="q-stat-label">Голос ответа</span>
    </div>
    <div class="q-stat-card" title={sysLabel}>
      <span class="q-stat-value">{sysLabel}</span>
      <span class="q-stat-label">Система</span>
    </div>
  </div>
</section>
