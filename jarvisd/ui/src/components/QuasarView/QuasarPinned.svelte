<script>
  import PinButton from "#components/Shell/PinButton.svelte";
  import { icon } from "#helpers/core.js";
  import { preferenceDestinations, visiblePreferences } from "#helpers/preferences.js";
  import { pinnedSections, togglePinnedSection } from "#state/pinnedSections.js";

  let { training = false } = $props();
  let selected = $state("");
  let entries = $derived(visiblePreferences($preferenceDestinations, training));
  let pinned = $derived($pinnedSections.map((href) => entries.find((entry) => entry[2] === href)).filter(Boolean));
  let choices = $derived(entries.filter((entry) => !$pinnedSections.includes(entry[2])));
  let groups = $derived([...new Set(choices.map((entry) => entry[0]))]);

  function add(event) {
    event.preventDefault();
    if (!choices.some((entry) => entry[2] === selected)) return;
    togglePinnedSection(selected);
    selected = "";
  }
</script>

<section class="q-section" aria-labelledby="q-pinned">
  <h2 class="q-section-title" id="q-pinned">Закреплённое</h2>
  <div class="q-panel">
    {#if pinned.length}
      <ul class="q-pin-list">
        {#each pinned as [, label, href, glyph] (href)}
          <li>
            <a class="q-chip" {href}>{@html icon(glyph)}<span>{label}</span></a>
            <PinButton variant="quasar" {href} {label} />
          </li>
        {/each}
      </ul>
    {:else}
      <p class="q-muted">Закрепите настройки или плагины для быстрого доступа.</p>
    {/if}
    {#if choices.length}
      <form class="q-pin-form" onsubmit={add}>
        <select class="q-input" aria-label="Раздел для закрепления" bind:value={selected}>
          <option value="">Выберите раздел или плагин</option>
          {#each groups as group (group)}
            <optgroup label={group}>
              {#each choices.filter((entry) => entry[0] === group) as [, label, href] (href)}
                <option value={href}>{label}</option>
              {/each}
            </optgroup>
          {/each}
        </select>
        <button type="submit" class="q-btn" disabled={!selected}>Закрепить</button>
      </form>
    {/if}
  </div>
</section>

<style>
  .q-pin-list {display:flex;flex-wrap:wrap;gap:8px 12px;list-style:none;padding:0;margin:0 0 12px}
  .q-pin-list li,.q-pin-form {display:flex;align-items:center;gap:6px;min-width:0;max-width:100%}
  .q-pin-list li span {overflow:hidden;text-overflow:ellipsis}
  .q-pin-list li :global(.ic) {width:15px;height:15px;flex:none}
  .q-pin-form select {min-width:0;width:min(280px,100%);height:34px}
  .q-pin-form button {flex:none}
</style>
