<script>
  import ManualFocus from "./ManualFocus.svelte";
  import { api, toast } from "#helpers/core.js";
  import { acceptProactiveEvents, speaker } from "#state/panelState.js";
  let { compact = false, inBar = false } = $props();
  let state = $derived($speaker);
  let cap = $derived(state?.capabilities?.proactive_events);
  let supported = $derived(cap?.version === "1.0" && cap.available === true && cap.uses_microphone === false);
  let snapshot = $derived(state?.proactive_events);
  let active = $derived(snapshot?.enabled === true);
  let focused = $derived(state?.manual_focus?.active === true);
  let profile = $derived(state?.active || "");
  let engine = $derived(state?.profiles?.find(p => p.id === profile)?.engine || "");
  let catalog = $derived(cap?.audio_catalog);
  let fixedPhrases = $derived(Array.isArray(catalog?.phrases) ? catalog.phrases : []);
  let audioScope = $derived(snapshot?.audio_scope);
  let canApproveAudio = $derived(cap?.audible === true && !!profile && typeof engine === "string" && !!catalog?.revision && fixedPhrases.length > 0
    && Number.isSafeInteger(audioScope?.route_generation) && Number.isSafeInteger(audioScope?.audience_generation));
  let approvalScope = $derived(JSON.stringify([profile, engine, catalog?.revision, audioScope?.route_generation, audioScope?.audience_generation, focused]));
  let busy = $state(false);
  let error = $state("");
  let minutes = $state(60);
  let phrases = $state([]);
  let publicAck = $state(false);
  let selectedScope = $state("");
  $effect(() => {
    selectedScope = approvalScope;
    phrases = [];
    publicAck = false;
  });
  const eventLabels = {
    local_provider_unavailable: "Локальный голосовой плагин перестал быть доступен.",
    local_provider_available: "Локальный голосовой плагин снова доступен.",
    voice_reply_failed: "Последний голосовой запрос завершился сбоем.",
    voice_reply_recovered: "После сбоя снова получен голосовой ответ.",
  };
  let line = $derived(eventLabels[snapshot?.last_event?.kind] || "");
  async function toggle(enabled) {
    if (busy || (enabled && (focused || !supported || !profile || (phrases.length > 0 &&
        (!canApproveAudio || !publicAck || selectedScope !== approvalScope))))) return;
    const consent = phrases.length > 0
      ? { engine, audio_consent: { public_ack: publicAck, catalog_revision: catalog?.revision,
          route_generation: audioScope?.route_generation, audience_generation: audioScope?.audience_generation,
          phrases: [...phrases] } }
      : {};
    busy = true;
    error = "";
    try {
      const result = await api("POST", "/api/proactive/events", enabled
        ? { enabled: true, profile, ttl_minutes: minutes, consent_ack: true, ...consent }
        : { enabled: false });
      if (!acceptProactiveEvents(result)) throw new Error("Не удалось подтвердить состояние режима");
      // Every future enable requires freshly selected phrases and consent.
      phrases = [];
      publicAck = false;
      toast(enabled ? "Отслеживание событий включено" : "Отслеживание событий остановлено");
    } catch (e) {
      error = e.message;
    } finally { busy = false; }
  }
</script>

<ManualFocus {compact} {inBar} />
{#if (supported && (!compact || active)) || (inBar && active)}
  <section class="proactive-events" class:proactive-bar={inBar} aria-label="События без фонового микрофона">
    {#if !compact}<h2>События без фонового микрофона</h2>{/if}
    {#if !compact}
      <p>Показывает сбои и восстановление голоса, а также доступность локального голосового плагина текущего профиля. Ничего не прослушивает, не отправляет дополнительных запросов. По умолчанию без звука. Можно отдельно выбрать точные готовые фразы для колонки. Хранит только последний нейтральный статус до остановки или истечения срока.</p>
    {/if}
    {#if active}
      {#if !inBar}
        <p><b>События включены.</b> {line || "Новых изменений пока нет."} {snapshot?.audible ? "Локальные голосовые уведомления включены." : "Без звука."}</p>
      {/if}
      {#if snapshot?.expires_at_ms && !compact}<small>До {new Date(snapshot.expires_at_ms).toLocaleString("ru-RU")}</small>{/if}
      {#if snapshot?.audible && !compact && Array.isArray(snapshot.approved_phrases)}
        <small>Разрешено: {fixedPhrases.filter(p => snapshot.approved_phrases.includes(p.id)).map(p => `«${p.text}»`).join(" ")}</small>
      {/if}
      <button type="button" class={inBar ? "q-btn" : "btn q-btn"} title={inBar ? line || "Фоновые события без микрофона" : undefined} disabled={busy} onclick={() => toggle(false)}>Остановить события</button>
    {:else if !compact}
      <label class="period"><span>Срок</span>
        <select class="q-input" bind:value={minutes} disabled={busy}>
          <option value={30}>30 минут</option><option value={60}>1 час</option>
          <option value={120}>2 часа</option><option value={480}>8 часов</option>
        </select>
      </label>
      {#if canApproveAudio}
        <fieldset>
          <legend>Какие готовые фразы можно говорить вслух</legend>
          {#each fixedPhrases as item (item.id)}
            <label><input type="checkbox" value={item.id} bind:group={phrases} onchange={() => publicAck = false} disabled={busy} /> <span>«{item.text}»</span></label>
          {/each}
        </fieldset>
        {#if phrases.length > 0}
          <label><input type="checkbox" bind:checked={publicAck} disabled={busy} /> <span>Разрешаю только выбранные фразы. Все присутствующие согласны их слышать.</span></label>
        {/if}
      {/if}
      <button type="button" class="btn q-btn" disabled={busy || focused || !profile || (phrases.length > 0 && !publicAck)} onclick={() => toggle(true)}>Разрешить отслеживание событий</button>
    {/if}
    {#if error}<p class="err" role="alert">{error}</p>{/if}
  </section>
{/if}

<style>
  .proactive-events {display:flex;flex-direction:column;align-items:flex-start;gap:8px;min-width:0;padding:12px;border:1px solid var(--q-border,var(--soft-line));border-radius:var(--q-radius-ctl,12px);margin-block:8px}
  .proactive-bar {flex-direction:row;align-items:center;flex-wrap:wrap;margin:0;padding:0;border:0}
  h2 {font-size:15px;line-height:20px;margin:0} p {margin:0;font-size:13px;overflow-wrap:anywhere} small {opacity:.75}
  label {display:flex;align-items:center;gap:8px} .period > span {flex-shrink:0;white-space:nowrap} select {min-width:0}
  fieldset {margin:0;min-width:0;max-width:100%;padding:6px 8px;border:1px solid var(--q-border,var(--soft-line));border-radius:8px}
  fieldset label + label {margin-top:4px} input[type="checkbox"] {flex-shrink:0} button {white-space:normal;max-width:100%}
</style>
