<script>
  import { api, toast } from "#helpers/core.js";
  import { acceptManualFocusState, speaker } from "#state/panelState.js";
  let { compact = false, inBar = false } = $props();
  let state = $derived($speaker);
  let cap = $derived(state?.capabilities?.manual_focus);
  let focus = $derived(state?.manual_focus);
  let supported = $derived(cap?.version === "1.0" && cap.available === true);
  let active = $derived(focus?.active === true);
  let routeMatches = $derived(!!focus?.profile && focus.profile === state?.active &&
    focus.engine === state?.profiles?.find(p => p.id === state?.active)?.engine &&
    Number.isSafeInteger(focus?.route_generation));
  let busy = $state(false);
  let error = $state("");
  let minutes = $state(60);

  async function toggle(enabled) {
    if (busy || (enabled && (!supported || active || !routeMatches))) return;
    busy = true;
    error = "";
    try {
      const result = await api("POST", "/api/focus", enabled
        ? { enabled: true, profile: focus.profile, engine: focus.engine,
            route_generation: focus.route_generation, consent_ack: true, ttl_minutes: minutes }
        : { enabled: false });
      if (!acceptManualFocusState(result)) throw new Error("Состояние фокуса не подтверждено.");
      toast(result.manual_focus.active ? "Фокус включён. Фон остановлен." : "Фокус завершён. Фон автоматически не запускается.");
    } catch (e) {
      error = e.message || "Не удалось изменить фокус.";
    } finally { busy = false; }
  }
</script>

{#if supported && (!compact || active)}
  <section class="manual-focus" class:manual-focus-bar={inBar} aria-label="Ручной фокус">
    {#if !compact}<h2>Ручной фокус</h2>{/if}
    {#if !compact}
      <p>Остановить фоновые реплики и системные события, отложить новые предложения помощи по договорённостям. Обычный вызов по имени, будильники и музыка не меняются. Фокус ограничен по времени, не сохраняется после перезапуска или смены профиля. После завершения фон сам не включится.</p>
    {/if}
    {#if active}
      {#if !inBar}
        <p><b>Фокус включён.</b>{#if focus?.expires_at_ms}{" "}До {new Date(focus.expires_at_ms).toLocaleString("ru-RU")}.{/if}</p>
      {/if}
      <button type="button" class={inBar ? "q-btn" : "btn q-btn"} disabled={busy} onclick={() => toggle(false)}>Завершить фокус</button>
    {:else if !compact}
      <label><span>Срок</span>
        <select class="q-input" bind:value={minutes} disabled={busy}>
          <option value={30}>30 минут</option><option value={60}>1 час</option>
          <option value={120}>2 часа</option><option value={480}>8 часов</option>
        </select>
      </label>
      <button type="button" class="btn q-btn" disabled={busy || !routeMatches} onclick={() => toggle(true)}>Включить фокус и остановить фон</button>
      {#if !routeMatches}<small>Обновите панель после смены профиля или голосового движка.</small>{/if}
    {/if}
    {#if error}<p class="err" role="alert">{error}</p>{/if}
  </section>
{/if}

<style>
  .manual-focus {display:flex;flex-direction:column;align-items:flex-start;gap:8px;min-width:0;padding:12px;border:1px solid var(--q-border,var(--soft-line));border-radius:var(--q-radius-ctl,12px);margin-block:8px}
  .manual-focus-bar {flex-direction:row;align-items:center;flex-wrap:wrap;margin:0;padding:0;border:0}
  h2 {font-size:15px;line-height:20px;margin:0} p {margin:0;font-size:13px;overflow-wrap:anywhere}
  label {display:flex;align-items:center;gap:8px} label span {flex-shrink:0;white-space:nowrap} select {min-width:0}
  button {white-space:normal;max-width:100%} small {opacity:.75}
</style>
