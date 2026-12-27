<script>
  import AmbientStatus from "#components/Shell/AmbientStatus.svelte";
  import { ambientControl } from "#state/ambientControl.js";
  import { speaker } from "#state/panelState.js";
  import { ambientStateLabel, hasAmbientCapability } from "./ambientApi.js";
</script>
<section class="q-section" aria-label="Участие в разговоре">
  <div class="q-panel">
    <div class="q-section-head">
      <h2 class="q-section-title">Фоновое участие и приватность</h2>
      {#if !$ambientControl}<span class="q-badge">{ambientStateLabel($speaker?.ambient, hasAmbientCapability($speaker))}</span>{/if}
    </div>
    <div class="q-section-actions"><AmbientStatus variant="quasar" stopLabel="Остановить"/><a class="q-btn" href="/speaker?section=ambient" data-q-focus>Настроить фон и приватность</a></div>
  </div>
</section>
