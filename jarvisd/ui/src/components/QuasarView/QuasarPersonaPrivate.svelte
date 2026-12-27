<script>
  import { speaker } from "#state/panelState.js";
  import { capabilityReason, hasCapability, privateModeLabel } from "./ambientApi.js";

  const MOODS = [
    ["warm", "Тёплый"],
    ["focused", "Собранный"],
    ["playful", "Игривый"],
    ["tired", "Спокойный"],
    ["alert", "Бодрый"],
  ];

  let state = $derived($speaker);
  let personaCap = $derived(state?.capabilities?.persona);
  let bioPlugin = $derived(state?.realtime_plugins?.find((plugin) => plugin.id === "gemini-live-bio"));
  let hasPersona = $derived(hasCapability(state, "persona"));
  let privateCap = $derived(state?.capabilities?.private_mode);
  let hasPrivate = $derived(hasCapability(state, "private_mode"));
  let personaStatus = $derived(hasPersona ? "доступно" : bioPlugin?.running ? "в плагине" : bioPlugin ? "плагин выключен" : "в профиле");
  let privateStatus = $derived(hasPrivate ? privateModeLabel(state?.private_mode) : privateCap ? "не подключено" : "не поддерживается");
</script>

<section class="q-section" aria-label="Характер и настроение">
  <div class="q-section-head">
    <h2 class="q-section-title">Характер и настроение</h2>
    <span class="q-badge" class:ok={hasPersona}>{personaStatus}</span>
  </div>
  <div class="q-panel">
    {#if !hasPersona}
      <p class="q-muted">
        Характер выбирается в профиле ассистента. {#if bioPlugin}
          Юмор, прямота, эмпатия, подробность и настроение Gemini Live + Bio настраиваются отдельно в плагине. Состояние текущего разговора здесь не показывается.
        {:else if personaCap}
          {capabilityReason(state, "persona", "Дополнительные настройки настроения не подключены.")}
        {:else}
          Дополнительные настройки настроения требуют плагина Gemini Live + Bio.
        {/if}
      </p>
      <div class="row">
        <a class="btn sm" href="/characters">Открыть характеры</a>
        {#if bioPlugin}<a class="btn sm" href="/plugins/gemini-live-bio">Настройки Gemini Live + Bio</a>{/if}
      </div>
    {:else}
      {@const persona = state?.persona || {}}
      <div class="q-chip-row">
        {#each MOODS as [id, label] (id)}
          <span class="q-chip" class:active={persona.mood === id}>{label}</span>
        {/each}
      </div>
      <div class="q-spec-grid">
        <div class="q-spec-card"><div class="lbl">Юмор</div><div class="val">{persona.humor ?? "—"}</div></div>
        <div class="q-spec-card"><div class="lbl">Прямота</div><div class="val">{persona.directness ?? "—"}</div></div>
        <div class="q-spec-card"><div class="lbl">Эмпатия</div><div class="val">{persona.empathy ?? "—"}</div></div>
        <div class="q-spec-card"><div class="lbl">Подробность</div><div class="val">{persona.verbosity ?? "—"}</div></div>
      </div>
      <p class="q-muted">Прямота влияет только на подачу речи. Достоверность и ограничения доступа не ослабляются.</p>
    {/if}
  </div>
</section>

<section class="q-section" aria-label="Приватный режим">
  <div class="q-section-head">
    <h2 class="q-section-title">Приватный режим</h2>
    <span class="q-badge" class:ok={hasPrivate && state?.private_mode?.active === true} class:warn={hasPrivate && state?.private_mode?.pending_panel_confirm === true}>{privateStatus}</span>
  </div>
  <div class="q-panel">
    {#if !hasPrivate}
      <p class="q-muted">
        {#if privateCap}
          {capabilityReason(state, "private_mode", "Приватный режим пока не подключён.")}
        {:else}
          Приватный режим не поддерживается в этой версии ядра.
        {/if}
      </p>
    {:else}
      {#if state?.private_mode?.active && state?.private_mode?.expires_at_ms}
        <p class="q-small">Действует до {new Date(state.private_mode.expires_at_ms).toLocaleString("ru-RU")}.</p>
      {:else if state?.private_mode?.pending_panel_confirm}
        <p class="q-small">Ожидает подтверждения.</p>
      {:else}
        <p class="q-small">Сейчас приватный режим выключен.</p>
      {/if}
      <p class="q-muted">Здесь показан только статус. Вход и подтверждение в этой панели не поддерживаются.</p>
    {/if}
  </div>
</section>

<style>
  .q-section-title { font-size: 16px; line-height: 24px; font-weight: 500; }
  .q-panel { background: transparent; border-radius: 16px; }
  .q-muted, .q-small { font-size: 13px; line-height: 19px; overflow-wrap: anywhere; }
  .q-badge { flex: none; white-space: nowrap; }
</style>
