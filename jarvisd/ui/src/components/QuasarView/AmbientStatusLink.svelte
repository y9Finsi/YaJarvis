<script>
  import AmbientStatus from "#components/Shell/AmbientStatus.svelte";
  import { ambientControl } from "#state/ambientControl.js";
  import { speaker } from "#state/panelState.js";
  import { ambientStateLabel, hasAmbientCapability, isAmbientActive } from "./ambientApi.js";

  let supported = $derived(hasAmbientCapability($speaker));
  let ambient = $derived($speaker?.ambient);
  let active = $derived(supported && ambient?.state === "active");
  let warn = $derived((!supported && isAmbientActive($speaker)) || ambient?.state === "paused");
  let statusText = $derived(
    ambient || $speaker?.capabilities?.ambient
      ? ambientStateLabel(ambient, supported)
      : "не поддерживается"
  );
</script>

<section class="q-section" aria-label="Фоновое участие и приватность">
  <div class="q-panel q-ambient-link">
    <div class="q-ambient-link-info">
      <div class="q-ambient-link-head">
        <h2 class="q-section-title">Фоновое участие и приватность</h2>
        {#if !$ambientControl}
          <span class="q-badge" class:ok={active} class:warn>{statusText}</span>
        {/if}
      </div>
      <p class="q-muted">Разрешение, маршрут распознавания и приватность управляются в одном разделе.</p>
    </div>
    <div class="q-section-actions q-ambient-link-actions">
      <AmbientStatus variant="quasar" stopLabel="Остановить" />
      <a class="q-btn" href="/speaker?section=ambient" data-q-focus>Настроить фон и приватность</a>
    </div>
  </div>
</section>

<style>
  .q-ambient-link {
    background: transparent;
    border-radius: 16px;
    flex-direction: row;
    align-items: center;
    justify-content: space-between;
    gap: 12px 16px;
    flex-wrap: wrap;
  }
  .q-ambient-link-info { display: flex; flex-direction: column; gap: 4px; min-width: 0; flex: 1 1 260px; }
  .q-ambient-link-head { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
  .q-ambient-link-head .q-section-title { font-size: 16px; line-height: 24px; font-weight: 500; }
  .q-ambient-link-info .q-muted { font-size: 13px; line-height: 19px; }
  .q-ambient-link-actions { flex: none; }
  .q-ambient-link-actions .q-btn { min-height: 36px; border-radius: var(--q-radius-ctl); }
  @media (max-width: 650px) {
    .q-ambient-link-actions { width: 100%; }
    .q-ambient-link-actions .q-btn { min-height: 44px; flex: 1 1 auto; }
  }
</style>
