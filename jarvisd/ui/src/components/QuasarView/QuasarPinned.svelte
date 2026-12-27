<script>
  import { icon, plural } from "#helpers/core.js";
  import { matches, preferenceDestinations, visiblePreferences } from "#helpers/preferences.js";
  import { pluginInventory } from "#state/plugins.js";
  import {
    movePinnedSection,
    pinKey,
    pinnedSections,
    pinnedStockHref,
    resolvePinnedEntries,
    restorePinnedSection,
    samePinUrl,
    togglePinnedSection,
  } from "#state/pinnedSections.js";

  let { training = false, mode = "manage", activeHref = "" } = $props();
  let query = $state("");
  let removed = $state(null);
  let dialogEl = $state();
  let openBtn = $state();
  let dialogTab = $state("pins");

  const homeExtraLinks = [
    ["Главная", "Полный диалог", "/?section=chat", "read"],
    ["Главная", "Плеер", "/player", "music"],
    ["Главная", "Расписание", "/?section=schedule", "clock"],
    ["Главная", "Диагностика", "/?section=diagnostics", "bolt"],
  ];

  let isNavMode = $derived(mode === "nav");
  let isRowMode = $derived(mode === "home" || mode === "quick");
  let entries = $derived(
    visiblePreferences($preferenceDestinations, training)
      .filter((entry) => entry[2] !== "/" && entry[2] !== "")
  );
  let allPinCandidates = $derived.by(() => {
    const seen = new Set(entries.map((e) => pinKey(e[2])));
    return [...entries, ...homeExtraLinks.filter((e) => !seen.has(pinKey(e[2])))];
  });
  let resolved = $derived(resolvePinnedEntries($pinnedSections, allPinCandidates, $pluginInventory));
  let pinned = $derived(resolved.visible);
  let countText = $derived(
    pinned.length ? `${pinned.length} ${plural(pinned.length, "раздел", "раздела", "разделов")}` : "Пока нет"
  );

  // Exclude already-pinned items so the editor does not list the same entry twice.
  let availableEntries = $derived.by(() => {
    const q = query.trim();
    const unpinned = allPinCandidates.filter(
      (entry) => !$pinnedSections.some((saved) => samePinUrl(saved, entry[2]))
    );
    if (!q) return unpinned;
    return unpinned.filter((entry) => matches(q, entry[0], entry[1], entry[4] || ""));
  });
  let groups = $derived([...new Set(availableEntries.map((entry) => entry[0]))]);

  function openDialog(tab = "pins") {
    dialogTab = tab;
    if (!dialogEl) return;
    if (!dialogEl.open) dialogEl.showModal();
  }

  function closeDialog() {
    dialogEl?.close();
    openBtn?.focus();
  }

  function onBackdropClick(event) {
    if (event.target === dialogEl) closeDialog();
  }

  function remove(href, label) {
    const key = pinKey(href);
    const index = $pinnedSections.findIndex((saved) => samePinUrl(saved, key));
    if (index < 0) return;
    removed = { href: key, label: label || key, index };
    togglePinnedSection(key);
  }

  function undo() {
    if (!removed) return;
    restorePinnedSection(removed.href, removed.index);
    removed = null;
  }

  function stripPinParam(href) {
    try {
      const u = new URL(href, "http://localhost");
      u.searchParams.delete("pin");
      return u.pathname + u.search + u.hash;
    } catch { return href; }
  }

  function isActivePin(href) {
    return Boolean(activeHref) && samePinUrl(stripPinParam(activeHref), href);
  }
</script>

{#snippet editorDialog()}
  <dialog
    class="q-pin-dialog"
    bind:this={dialogEl}
    aria-labelledby="q-pin-dialog-title"
    onclick={onBackdropClick}
    onclose={() => openBtn?.focus()}
  >
    <div class="q-pin-sheet">
      <div class="q-pin-sheet-head">
        <h3 id="q-pin-dialog-title">{dialogTab === "all" ? "Разделы и закрепления" : "Закреплённые разделы"}</h3>
        <button type="button" class="q-icon-btn-sm" onclick={closeDialog} aria-label="Закрыть">
          {@html icon("x")}
        </button>
      </div>

      <div class="q-pin-sheet-body">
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
                  <a class="q-pin-link" href={pinnedStockHref(item.href)} title={item.label} onclick={closeDialog}>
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
          <p class="q-muted">Закрепите разделы или плагины для быстрого доступа прямо в шапке.</p>
        {/if}

        {#if dialogTab === "all"}
          <div class="q-pin-group">
            <h4 class="q-pin-group-title">Полные экраны главной</h4>
            <ul class="q-pin-list">
              {#each homeExtraLinks as [, label, href, glyph] (href)}
                <li class="q-pin-row">
                  <a class="q-pin-link" {href} title={label} onclick={closeDialog}>
                    <span class="q-pin-ic">{@html icon(glyph)}</span>
                    <span class="q-pin-text">{label}</span>
                  </a>
                </li>
              {/each}
            </ul>
          </div>
        {/if}

        <div class="q-pin-browser">
          <label class="q-pin-search">
            {@html icon("search")}
            <input
              type="search"
              aria-label="Найти раздел или плагин для закрепления"
              placeholder="Добавить раздел или плагин"
              bind:value={query}
            />
          </label>

          {#if availableEntries.length}
            <div class="q-pin-catalog" role="region" aria-label="Доступные разделы и плагины">
              {#each groups as group (group)}
                <div class="q-pin-group">
                  <h4 class="q-pin-group-title">{group}</h4>
                  <ul class="q-pin-list">
                    {#each availableEntries.filter((entry) => entry[0] === group) as [, label, href, glyph] (pinKey(href))}
                      <li class="q-pin-row">
                        <span class="q-pin-link" title={label}>
                          <span class="q-pin-ic">{@html icon(glyph)}</span>
                          <span class="q-pin-text">{label}</span>
                        </span>
                        <button
                          type="button"
                          class="q-btn q-pin-toggle"
                          aria-pressed="false"
                          aria-label={"Закрепить — " + label}
                          onclick={() => togglePinnedSection(pinKey(href))}
                        >Закрепить</button>
                      </li>
                    {/each}
                  </ul>
                </div>
              {/each}
            </div>
          {:else}
            <p class="q-muted">
              {query.trim() ? `Ничего не найдено по запросу «${query.trim()}».` : "Все доступные разделы уже закреплены."}
            </p>
          {/if}
        </div>
      </div>
    </div>
  </dialog>
{/snippet}

{#if isNavMode}
  <div class="q-nav-pins" aria-label="Закреплённое">
    <div class="q-nav-pins-scroll">
      {#each pinned as item (item.key)}
        {#if item.unavailable}
          <span class="q-nav-pill q-nav-pin-item is-unavailable" title={item.label} aria-label={`${item.label}: ${item.statusText}`}>
            <span class="q-pin-ic">{@html icon(item.glyph)}</span>
            <span class="q-nav-pin-text">{item.label}</span>
          </span>
        {:else}
          <a
            class="q-nav-pill q-nav-pin-item"
            class:active={isActivePin(item.href)}
            href={pinnedStockHref(item.href)}
            title={item.label}
            aria-label={item.label}
          >
            <span class="q-pin-ic">{@html icon(item.glyph)}</span>
            <span class="q-nav-pin-text">{item.label}</span>
          </a>
        {/if}
      {/each}
    </div>
    <button
      type="button"
      class="q-nav-pill q-nav-pin-add"
      bind:this={openBtn}
      onclick={() => openDialog("all")}
      aria-haspopup="dialog"
      aria-label="Добавить или изменить закрепления"
      title="Закрепления и разделы"
    >
      {@html icon("plus")}
    </button>
  </div>
  {@render editorDialog()}
{:else if isRowMode}
  <div class="q-pin-strip" aria-label="Закреплённое">
    <div class="q-pin-scroll" role="list">
      {#each pinned as item (item.key)}
        <div role="listitem" class="q-pin-chip-wrap">
          {#if item.unavailable}
            <span class="q-nav-pill is-unavailable" title={item.label} aria-label={`${item.label}: ${item.statusText}`}>
              <span class="q-pin-ic">{@html icon(item.glyph)}</span>
              <span class="q-nav-pin-text">{item.label}</span>
            </span>
          {:else}
            <a class="q-nav-pill" href={pinnedStockHref(item.href)} title={item.label} aria-label={item.label}>
              <span class="q-pin-ic">{@html icon(item.glyph)}</span>
              <span class="q-nav-pin-text">{item.label}</span>
            </a>
          {/if}
        </div>
      {/each}
      {#if !pinned.length}
        <button
          type="button"
          class="q-nav-pill"
          bind:this={openBtn}
          onclick={() => openDialog("all")}
          aria-haspopup="dialog"
        >
          <span class="q-pin-ic">{@html icon("plus")}</span>
          <span>Закрепить раздел</span>
        </button>
      {/if}
    </div>
    <button
      type="button"
      class="q-nav-pill q-nav-pin-add"
      bind:this={openBtn}
      onclick={() => openDialog("all")}
      aria-haspopup="dialog"
      aria-label="Добавить или изменить закрепления"
      title="Закрепления и разделы"
    >
      {@html icon("plus")}
    </button>
  </div>
  {@render editorDialog()}
{:else}
  <section class="q-section" aria-label="Закреплённые разделы">
    <div class="q-section-head">
      <h2 class="q-section-title" id="q-pinned">Закреплённые разделы</h2>
    </div>
    <button
      type="button"
      class="q-panel q-pin-summary"
      bind:this={openBtn}
      onclick={() => openDialog("pins")}
      aria-haspopup="dialog"
    >
      <span class="q-pin-summary-count">{countText}</span>
      <span class="q-pin-summary-action">Изменить {@html icon("right")}</span>
    </button>
    {@render editorDialog()}
  </section>
{/if}

<style>
  .q-nav-pins {
    display: flex;
    align-items: center;
    gap: 2px;
    min-width: 0;
    flex: 0 1 auto;
  }
  .q-nav-pins-scroll {
    display: flex;
    align-items: center;
    gap: 4px;
    min-width: 0;
    overflow-x: auto;
    scrollbar-width: none;
    overscroll-behavior-x: contain;
    -webkit-mask-image: linear-gradient(to right, #000 calc(100% - 20px), transparent);
    mask-image: linear-gradient(to right, #000 calc(100% - 20px), transparent);
    padding-right: 12px;
  }
  .q-nav-pins-scroll::-webkit-scrollbar { display: none; }
  .q-nav-pin-item {
    height: 36px;
    padding: 0 12px;
    gap: 8px;
    font-size: 13px;
    font-weight: 500;
    max-width: 176px;
    color: var(--q-text-2);
  }
  .q-nav-pin-text {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .q-nav-pin-add {
    width: 36px;
    min-width: 36px;
    height: 36px;
    padding: 0;
    color: var(--q-muted);
    flex: none;
  }
  .q-nav-pin-add:hover { color: var(--q-text); }
  .q-nav-pin-add :global(.ic) { width: 16px; height: 16px; }

  .q-pin-strip { display: flex; align-items: center; gap: 4px; min-width: 0; }
  .q-pin-scroll { flex: 1 1 auto; min-width: 0; display: flex; align-items: center; gap: 4px; overflow-x: auto; scrollbar-width: none; }
  .q-pin-scroll::-webkit-scrollbar { display: none; }
  .q-pin-chip-wrap { flex: none; }

  .q-pin-ic { display: grid; place-items: center; width: 15px; height: 15px; flex: none; color: inherit; opacity: 0.85; }
  .q-pin-ic :global(.ic) { width: 15px; height: 15px; }
  .is-unavailable { opacity: 0.55; cursor: default; }

  .q-pin-summary { width: 100%; flex-direction: row; align-items: center; justify-content: space-between; gap: 12px; padding: 14px 16px; background: transparent; border-radius: 16px; color: var(--q-text); font: inherit; font-size: 14px; cursor: pointer; text-align: left; }
  .q-pin-summary:hover { background: rgba(255, 255, 255, 0.04); border-color: var(--q-border-strong); }
  .q-pin-summary-count { color: var(--q-text); font-weight: 500; }
  .q-pin-summary-action { display: inline-flex; align-items: center; gap: 4px; color: var(--q-accent); font-size: 13px; font-weight: 500; flex: none; }
  .q-pin-summary-action :global(.ic) { width: 14px; height: 14px; }

  .q-pin-dialog { width: min(540px, calc(100% - 20px)); max-width: none; max-height: 85dvh; margin: auto; padding: 0; border: 1px solid var(--q-border-strong); border-radius: var(--q-radius-card); background: var(--q-card); color: var(--q-text); box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.06), 0 24px 64px rgba(0, 0, 0, 0.65); }
  .q-pin-dialog::backdrop { background: rgba(3, 4, 6, 0.78); backdrop-filter: blur(6px); }
  .q-pin-sheet { display: flex; flex-direction: column; max-height: 85dvh; }
  .q-pin-sheet-head { display: flex; align-items: center; justify-content: space-between; gap: 12px; padding: 14px 16px; border-bottom: 1px solid var(--q-border); }
  .q-pin-sheet-head h3 { margin: 0; font-size: 16px; font-weight: 600; }
  .q-pin-sheet-body { display: flex; flex-direction: column; gap: 14px; padding: 14px 16px; overflow-y: auto; }
  .q-pin-undo { display: flex; align-items: center; justify-content: space-between; gap: 12px; flex-wrap: wrap; padding: 10px 14px; border: 1px solid var(--q-border-strong); border-radius: 12px; background: transparent; font-size: 13px; }
  .q-pin-list { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 6px; }
  .q-pin-row { display: flex; align-items: center; justify-content: space-between; gap: 8px; min-width: 0; padding: 4px 6px 4px 12px; border: 1px solid var(--q-border); border-radius: 12px; background: transparent; }
  .q-pin-link { display: flex; align-items: center; gap: 8px; flex: 1; min-width: 0; min-height: 36px; color: var(--q-text); text-decoration: none; font-size: 13px; line-height: 1.3; }
  a.q-pin-link:hover { color: var(--q-accent); }
  .q-pin-text { min-width: 0; flex: 1; overflow-wrap: anywhere; }
  .q-pin-actions { display: flex; align-items: center; gap: 4px; flex: none; }
  .q-pin-move { min-width: 32px; min-height: 32px; padding: 0; border-radius: var(--q-radius-ctl); background: transparent; border-color: var(--q-border-strong); color: var(--q-text-2); }
  .q-pin-toggle { flex: none; min-height: 32px; padding: 0 12px; border-radius: var(--q-radius-ctl); background: transparent; border-color: var(--q-border-strong); color: var(--q-text-2); font-size: 12px; }
  .q-pin-toggle:hover { color: var(--q-text); background: rgba(255, 255, 255, 0.04); }
  .q-pin-toggle[aria-pressed="true"] { color: var(--q-accent); background: transparent; border-color: rgba(106, 169, 255, 0.58); }
  .q-pin-browser { display: flex; flex-direction: column; gap: 10px; padding-top: 12px; border-top: 1px solid var(--q-border); }
  .q-pin-search { display: flex; align-items: center; gap: 8px; min-height: 42px; padding: 0 12px; border: 1px solid var(--q-border-strong); border-radius: 12px; background: transparent; color: var(--q-text-2); }
  .q-pin-search:focus-within { border-color: var(--q-accent); }
  .q-pin-search :global(.ic) { width: 16px; height: 16px; flex: none; }
  .q-pin-search input { flex: 1; min-width: 0; height: 40px; padding: 0; border: 0; background: none; color: var(--q-text); font: inherit; font-size: 14px; }
  .q-pin-search input:focus { outline: none; }
  .q-pin-catalog { display: flex; flex-direction: column; gap: 12px; }
  .q-pin-group { display: flex; flex-direction: column; gap: 6px; }
  .q-pin-group-title { margin: 0; padding: 0 4px; color: var(--q-muted); font-size: 12px; font-weight: 500; }
  .q-nav-pin-item:focus-visible, .q-nav-pin-add:focus-visible, .q-pin-link:focus-visible, .q-pin-move:focus-visible, .q-pin-toggle:focus-visible, .q-pin-summary:focus-visible { outline: 2px solid rgba(106, 169, 255, 0.55); outline-offset: 2px; }

  @media (max-width: 820px) {
    .q-nav-pins { width: 100%; justify-content: space-between; }
    .q-nav-pin-item { min-height: 36px; height: 36px; max-width: 150px; padding: 0 10px; }
    .q-nav-pin-add { width: 38px; min-width: 38px; height: 36px; }
  }
  @media (max-width: 600px) {
    .q-pin-row { flex-wrap: wrap; padding: 8px; }
    .q-pin-link { flex-basis: 100%; }
    .q-pin-actions { width: 100%; justify-content: flex-end; }
    .q-pin-row > .q-pin-toggle { margin-left: auto; }
    .q-pin-move, .q-pin-toggle { min-height: 40px; min-width: 40px; }
  }
</style>
