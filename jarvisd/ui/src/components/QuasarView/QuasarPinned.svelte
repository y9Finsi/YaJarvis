<script>
  import { icon } from "#helpers/core.js";
  import { matches, preferenceDestinations, visiblePreferences } from "#helpers/preferences.js";
  import { pluginInventory } from "#state/plugins.js";
  import {
    movePinnedSection,
    pinKey,
    pinnedSections,
    resolvePinnedEntries,
    restorePinnedSection,
    samePinUrl,
    togglePinnedSection,
  } from "#state/pinnedSections.js";

  let { training = false, mode = "manage" } = $props();
  let query = $state("");
  let removed = $state(null);

  let entries = $derived(visiblePreferences($preferenceDestinations, training));
  let resolved = $derived(resolvePinnedEntries($pinnedSections, entries, $pluginInventory));
  let pinned = $derived(resolved.visible);
  let shown = $derived(mode === "quick" ? pinned.slice(0, 6) : pinned);
  let quickActionLabel = $derived(
    pinned.length > 6 ? `Все (${pinned.length}) · Изменить` : "Все · Изменить"
  );

  let filteredEntries = $derived.by(() => {
    const q = query.trim();
    if (!q) return entries;
    return entries.filter((entry) => matches(q, entry[0], entry[1], entry[4] || ""));
  });
  let groups = $derived([...new Set(filteredEntries.map((entry) => entry[0]))]);

  function isPinned(href) {
    return $pinnedSections.some((saved) => samePinUrl(saved, href));
  }

  function remove(href, label) {
    const key = pinKey(href);
    const index = $pinnedSections.findIndex((saved) => samePinUrl(saved, key));
    if (index < 0) return;
    removed = { href: key, label: label || key, index };
    togglePinnedSection(key);
  }

  function toggleRow(href, label) {
    if (isPinned(href)) remove(href, label);
    else togglePinnedSection(href);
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
    {#if mode === "quick" && pinned.length}
      <a class="q-btn q-pin-manage-link" href="/speaker" data-q-focus>{quickActionLabel}</a>
    {/if}
  </div>

  {#if mode === "quick"}
    {#if shown.length}
      <ul class="q-pin-quick" aria-label="Быстрые ссылки">
        {#each shown as item (item.key)}
          <li class="q-pin-quick-item">
            {#if item.unavailable}
              <div class="q-pin-quick-link is-unavailable" title={item.label}>
                <span class="q-pin-ic">{@html icon(item.glyph)}</span>
                <span class="q-pin-text">{item.label}</span>
                <span class="q-badge">{item.statusText}</span>
              </div>
            {:else}
              <a class="q-pin-quick-link" href={item.href} title={item.label}>
                <span class="q-pin-ic">{@html icon(item.glyph)}</span>
                <span class="q-pin-text">{item.label}</span>
              </a>
            {/if}
          </li>
        {/each}
      </ul>
    {:else}
      <div class="q-panel q-pin-empty">
        <span class="q-muted">Быстрых ссылок пока нет</span>
        <a class="q-btn" href="/speaker" data-q-focus>Добавить закрепление</a>
      </div>
    {/if}
  {:else}
    <div class="q-panel q-pin-manage">
      {#if removed}
        <div class="q-pin-undo" role="status">
          <span>«{removed.label}» откреплено</span>
          <button type="button" class="q-btn" onclick={undo}>Вернуть</button>
        </div>
      {/if}

      {#if pinned.length}
        <ul class="q-pin-list" aria-label="Текущие закрепления">
          {#each pinned as item, i (item.key)}
            <li class="q-pin-row">
              {#if item.unavailable}
                <div class="q-pin-link is-unavailable" title={item.label}>
                  <span class="q-pin-ic">{@html icon(item.glyph)}</span>
                  <span class="q-pin-text">{item.label}</span>
                  <span class="q-badge">{item.statusText}</span>
                </div>
              {:else}
                <a class="q-pin-link" href={item.href} title={item.label}>
                  <span class="q-pin-ic">{@html icon(item.glyph)}</span>
                  <span class="q-pin-text">{item.label}</span>
                </a>
              {/if}
              <div class="q-pin-actions">
                <button
                  type="button"
                  class="q-btn q-pin-move"
                  disabled={i === 0}
                  aria-label={"Выше — " + item.label}
                  onclick={() => movePinnedSection(item.key, pinned[i - 1]?.key)}
                >↑</button>
                <button
                  type="button"
                  class="q-btn q-pin-move"
                  disabled={i === pinned.length - 1}
                  aria-label={"Ниже — " + item.label}
                  onclick={() => movePinnedSection(item.key, pinned[i + 1]?.key)}
                >↓</button>
                <button
                  type="button"
                  class="q-btn q-pin-toggle"
                  aria-pressed="true"
                  aria-label={"Открепить — " + item.label}
                  onclick={() => remove(item.key, item.label)}
                >Открепить</button>
              </div>
            </li>
          {/each}
        </ul>
      {:else}
        <p class="q-muted">Закрепите настройки или плагины для быстрого доступа на главной.</p>
      {/if}

      <div class="q-pin-browser">
        <label class="q-pin-search">
          {@html icon("search")}
          <input
            type="search"
            aria-label="Найти раздел или плагин для закрепления"
            placeholder="Поиск разделов и плагинов"
            bind:value={query}
          />
        </label>

        {#if filteredEntries.length}
          <div class="q-pin-catalog" role="region" aria-label="Доступные разделы и плагины">
            {#each groups as group (group)}
              <div class="q-pin-group">
                <h3 class="q-pin-group-title">{group}</h3>
                <ul class="q-pin-list">
                  {#each filteredEntries.filter((entry) => entry[0] === group) as [, label, href, glyph] (pinKey(href))}
                    {@const active = isPinned(href)}
                    <li class="q-pin-row">
                      <a class="q-pin-link" {href} title={label}>
                        <span class="q-pin-ic">{@html icon(glyph)}</span>
                        <span class="q-pin-text">{label}</span>
                      </a>
                      <button
                        type="button"
                        class="q-btn q-pin-toggle"
                        aria-pressed={active}
                        aria-label={(active ? "Открепить — " : "Закрепить — ") + label}
                        onclick={() => toggleRow(href, label)}
                      >{active ? "Открепить" : "Закрепить"}</button>
                    </li>
                  {/each}
                </ul>
              </div>
            {/each}
          </div>
        {:else}
          <p class="q-muted">Ничего не найдено по запросу «{query.trim()}».</p>
        {/if}
      </div>
    </div>
  {/if}
</section>

<style>
  .q-pin-quick {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 8px;
  }
  .q-pin-quick-item {
    min-width: 0;
  }
  .q-pin-quick-link {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    min-height: 44px;
    padding: 8px 12px;
    border: 1px solid var(--q-border);
    border-radius: 12px;
    background: var(--q-card);
    color: var(--q-text);
    text-decoration: none;
    font-size: 13px;
    line-height: 1.3;
    transition: background-color 160ms var(--q-ease), border-color 160ms var(--q-ease);
  }
  a.q-pin-quick-link:hover {
    background: var(--q-hover);
    border-color: var(--q-border-strong);
  }
  .q-pin-quick-link:focus-visible,
  .q-pin-link:focus-visible,
  .q-pin-move:focus-visible,
  .q-pin-toggle:focus-visible,
  .q-pin-manage-link:focus-visible {
    outline: 2px solid var(--q-accent);
    outline-offset: 2px;
  }
  .q-pin-ic {
    display: grid;
    place-items: center;
    width: 18px;
    height: 18px;
    flex: none;
    color: var(--q-accent);
  }
  .q-pin-ic :global(.ic) {
    width: 16px;
    height: 16px;
  }
  .q-pin-text {
    min-width: 0;
    flex: 1;
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    overflow: hidden;
    overflow-wrap: anywhere;
  }
  .is-unavailable {
    opacity: 0.72;
    cursor: default;
  }
  .q-pin-empty {
    flex-direction: row;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    padding: 12px 16px;
    background: var(--q-card);
    border-radius: 16px;
  }
  .q-pin-manage {
    background: var(--q-card);
    border-radius: 16px;
    gap: 14px;
  }
  .q-pin-undo {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
    padding: 10px 12px;
    border: 1px solid var(--q-border-strong);
    border-radius: 10px;
    background: var(--q-elevated);
    color: var(--q-text);
    font-size: 13px;
  }
  .q-pin-list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .q-pin-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    min-width: 0;
    padding: 4px 6px 4px 8px;
    border: 1px solid var(--q-border);
    border-radius: 10px;
    background: var(--q-surface);
  }
  .q-pin-link {
    display: flex;
    align-items: center;
    gap: 8px;
    flex: 1;
    min-width: 0;
    min-height: 38px;
    color: var(--q-text);
    text-decoration: none;
    font-size: 13px;
    line-height: 1.3;
  }
  a.q-pin-link:hover {
    color: var(--q-accent);
  }
  .q-pin-actions {
    display: flex;
    align-items: center;
    gap: 4px;
    flex: none;
  }
  .q-pin-move {
    min-width: 36px;
    min-height: 36px;
    padding: 0 8px;
  }
  .q-pin-toggle {
    flex: none;
    min-height: 36px;
    padding: 0 12px;
  }
  .q-pin-toggle[aria-pressed="true"] {
    color: var(--q-accent);
    background: var(--q-accent-soft);
    border-color: rgba(106, 169, 255, 0.32);
  }
  .q-pin-browser {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding-top: 12px;
    border-top: 1px solid var(--q-border);
  }
  .q-pin-search {
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 40px;
    padding: 0 12px;
    border: 1px solid var(--q-border-strong);
    border-radius: 10px;
    background: var(--q-input);
    color: var(--q-text-2);
  }
  .q-pin-search:focus-within {
    border-color: var(--q-accent);
  }
  .q-pin-search :global(.ic) {
    width: 16px;
    height: 16px;
    flex: none;
  }
  .q-pin-search input {
    flex: 1;
    min-width: 0;
    height: 38px;
    padding: 0;
    border: 0;
    background: none;
    color: var(--q-text);
    font: inherit;
    font-size: 14px;
  }
  .q-pin-search input:focus {
    outline: none;
  }
  .q-pin-catalog {
    display: flex;
    flex-direction: column;
    gap: 12px;
    max-height: 380px;
    overflow-y: auto;
    padding-right: 2px;
  }
  .q-pin-group {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .q-pin-group-title {
    margin: 0;
    padding: 0 2px;
    color: var(--q-muted);
    font-size: 12px;
    font-weight: 500;
  }
  @media (max-width: 760px) {
    .q-pin-quick {
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }
    .q-pin-move,
    .q-pin-toggle {
      min-height: 40px;
    }
  }
  @media (max-width: 420px) {
    .q-pin-row {
      flex-wrap: wrap;
      padding: 8px;
    }
    .q-pin-link {
      flex-basis: 100%;
    }
    .q-pin-actions {
      width: 100%;
      justify-content: flex-end;
    }
    .q-pin-row > .q-pin-toggle {
      margin-left: auto;
    }
    .q-pin-quick-link {
      padding: 8px 10px;
      gap: 6px;
      font-size: 12px;
    }
  }
</style>
