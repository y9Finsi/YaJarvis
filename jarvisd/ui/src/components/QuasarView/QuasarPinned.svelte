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
            <a class="q-pin-link" {href} title={label}>{@html icon(glyph)}<span>{label}</span></a>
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
          <option value="">Раздел или плагин</option>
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
  .q-pin-list {display:grid;grid-template-columns:repeat(var(--q-pin-cols,3),minmax(0,1fr));gap:8px;list-style:none;padding:0;margin:0}
  .q-pin-list li {display:flex;align-items:center;gap:4px;min-width:0;min-height:56px;padding:4px 8px;border:1px solid var(--q-border);border-radius:8px;background:var(--q-bg)}
  .q-pin-link {display:flex;align-items:center;gap:8px;min-width:0;flex:1;padding:8px;color:var(--q-text);text-decoration:none;font-size:13px;font-weight:500;line-height:18px;border-radius:6px;overflow-wrap:anywhere}
  .q-pin-link:hover {color:var(--q-accent);background:var(--q-hover)}
  .q-pin-link :global(.ic) {width:16px;height:16px;flex:none;color:var(--q-muted)}
  .q-pin-list li span {display:-webkit-box;-webkit-line-clamp:2;-webkit-box-orient:vertical;overflow:hidden}
  .q-pin-list :global(.q-pin-button) {min-width:32px;width:32px;min-height:32px;height:32px;padding:0;flex:none;color:var(--q-muted);background:transparent;border:0;border-radius:6px}
  .q-pin-list :global(.q-pin-button:hover) {color:var(--q-text);background:var(--q-elevated)}
  .q-pin-list :global(.q-pin-button svg) {fill:none}
  .q-pin-form {display:flex;align-items:center;gap:8px;min-width:0;max-width:100%}
  .q-pin-form select {min-width:0;max-width:360px;flex:1}
  .q-pin-form button {flex:none}
</style>
