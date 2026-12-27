<script>
  import PinButton from "#components/Shell/PinButton.svelte";
  import { icon } from "#helpers/core.js";
  import { preferenceDestinations, visiblePreferences } from "#helpers/preferences.js";
  import { pinnedSections, togglePinnedSection, movePinnedSection, restorePinnedSection } from "#state/pinnedSections.js";

  let { training = false, mode = "manage" } = $props();
  let selected = $state("");
  let query = $state("");
  let removed = $state(null);
  let entries = $derived(visiblePreferences($preferenceDestinations, training));
  let pinned = $derived($pinnedSections.map(href => entries.find(entry => entry[2] === href)).filter(Boolean));
  let shown = $derived(mode === "quick" ? pinned.slice(0, 6) : pinned);
  let choices = $derived(entries.filter(entry => !$pinnedSections.includes(entry[2]) && entry.slice(0,2).join(" ").toLowerCase().includes(query.trim().toLowerCase())));
  let groups = $derived([...new Set(choices.map(entry => entry[0]))]);

  function add(event) {
    event.preventDefault();
    if (!choices.some(entry => entry[2] === selected)) return;
    togglePinnedSection(selected);
    selected = "";
  }
  function remove(href) {
    removed = {href, index: $pinnedSections.indexOf(href)};
    togglePinnedSection(href);
  }
  function undo() {
    if (!removed) return;
    restorePinnedSection(removed.href, removed.index);
    removed = null;
  }
</script>

<section class="q-section" aria-label="Закреплённое">
  <div class="q-section-head">
    <h2 class="q-section-title" id={mode === "manage" ? "q-pinned" : undefined}>Закреплённое</h2>
    {#if mode === "quick"}<a class="btn" href="/speaker" data-q-focus>Все · Настроить</a>{/if}
  </div>
  <div class="q-panel preferences">
    {#if pinned.length}
      <ul class="q-pin-list" class:cols={mode === "quick"}>
        {#each shown as [, label, href, glyph], i (href)}
          <li class="pref-row">
            <a {href} title={label}>{@html icon(glyph)}<span class="pref-t">{label}</span></a>
            {#if mode === "manage"}
              <button type="button" class="pin-section" disabled={i === 0} aria-label={"Выше — " + label} onclick={() => movePinnedSection(href, pinned[i-1]?.[2])}>↑</button>
              <button type="button" class="pin-section" disabled={i === pinned.length - 1} aria-label={"Ниже — " + label} onclick={() => movePinnedSection(href, pinned[i+1]?.[2])}>↓</button>
              <PinButton {href} {label} onToggle={remove}/>
            {/if}
          </li>
        {/each}
      </ul>
    {:else}
      <p class="q-muted">Закрепите настройки или плагины для быстрого доступа.</p>
    {/if}
    {#if mode === "manage"}
      {#if removed}<button type="button" class="btn" onclick={undo}>Вернуть последнее закрепление</button>{/if}
      <label class="pref-search">{@html icon("search")}<input type="search" aria-label="Найти раздел для закрепления" placeholder="Найти раздел" bind:value={query}/></label>
      <form class="q-pin-form" onsubmit={add}>
        <select aria-label="Раздел для закрепления" bind:value={selected}>
          <option value="">Раздел или плагин</option>
          {#each groups as group (group)}
            <optgroup label={group}>
              {#each choices.filter(entry => entry[0] === group) as [, label, href] (href)}
                <option value={href}>{label}</option>
              {/each}
            </optgroup>
          {/each}
        </select>
        <button type="submit" class="btn" disabled={!selected || !choices.some(entry => entry[2] === selected)}>Закрепить</button>
      </form>
    {/if}
  </div>
</section>
<style>
  .q-pin-list {list-style:none;padding:0;margin:0 0 8px;gap:8px}
  .q-pin-list li {min-width:0}
  .q-pin-list a .pref-t {white-space:normal;overflow-wrap:anywhere}
  .q-pin-list button {opacity:1!important;flex:none}
  .q-pin-list button:disabled {opacity:.35!important}
  .pref-search {max-width:440px;margin-top:8px}
  .q-pin-form {display:flex;align-items:center;gap:8px;margin-top:8px}
  .q-pin-form select {min-width:0;width:min(280px,100%)}
  .q-pin-form button {flex:none}
  @media(max-width:480px) {.q-pin-form select {flex:1}}
</style>
