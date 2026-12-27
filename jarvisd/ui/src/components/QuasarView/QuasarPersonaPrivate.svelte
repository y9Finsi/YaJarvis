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
  let hasPersona = $derived(hasCapability(state, "persona"));
  let hasPrivate = $derived(hasCapability(state, "private_mode"));
</script>

<section class="q-section" aria-label="Характер и приватный режим">
  <h2 class="q-section-title">Характер и настроение</h2>
  <div class="q-panel">
    {#if !hasPersona}
      <p class="q-muted">
        Настройка характера и настроений появится после подключения возможности <code>capabilities.persona</code> в ядре (поставка C).
      </p>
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

  <h2 class="q-section-title">Приватный режим</h2>
  <div class="q-panel">
    {#if !hasPrivate}
      <p class="q-muted">{capabilityReason(state, "private_mode", "Приватный режим недоступен в этой версии ядра.")}</p>
    {:else}
      <span class="q-badge">{privateModeLabel(state?.private_mode)}</span>
      {#if state?.private_mode?.active && state?.private_mode?.expires_at_ms}
        <p class="q-small">Действует до {new Date(state.private_mode.expires_at_ms).toLocaleString("ru-RU")}.</p>
      {/if}
      <p class="q-muted">Здесь показан статус. Вход и подтверждение в этой панели не реализованы.</p>
    {/if}
  </div>
</section>
