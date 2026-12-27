<script>
  import { tick } from "svelte";
  import { icon } from "#helpers/core.js";
  let { tabs, active, label, vertical = false } = $props();
  let navEl = $state();
  let fadeLeft = $state(false);
  let fadeRight = $state(false);

  function hasBadge(badge) {
    return badge !== undefined && badge !== null && badge !== "" && badge !== 0 && badge !== false;
  }

  function updateFades() {
    if (!navEl || vertical) { fadeLeft = false; fadeRight = false; return; }
    fadeLeft = navEl.scrollLeft > 4;
    fadeRight = navEl.scrollLeft + navEl.clientWidth < navEl.scrollWidth - 4;
  }

  $effect(() => {
    const current = active;
    const nav = navEl;
    if (!nav) return;
    function reveal() {
      const item = nav.querySelector('[aria-current="page"]');
      if (item && item.dataset.section === current && !vertical && nav.scrollWidth > nav.clientWidth + 1) {
        const targetLeft = item.offsetLeft - (nav.clientWidth - item.offsetWidth) / 2;
        nav.scrollLeft = Math.max(0, Math.min(targetLeft, nav.scrollWidth - nav.clientWidth));
      }
      updateFades();
    }
    void tick().then(reveal);
    const observer = new ResizeObserver(reveal);
    observer.observe(nav);
    return () => observer.disconnect();
  });
</script>

<div class="q-subnav-wrap" class:q-side-wrap={vertical} class:fade-left={fadeLeft} class:fade-right={fadeRight}>
<nav class="q-subnav" class:q-side={vertical} aria-label={label} bind:this={navEl} onscroll={updateFades}>
  {#each tabs as tab (tab.id)}
    <a class="q-nav-pill q-subnav-item" class:active={active === tab.id} href={tab.href} data-section={tab.id} data-q-focus
      aria-current={active === tab.id ? "page" : undefined}>
      {#if vertical && tab.glyph}<span class="side-icon">{@html icon(tab.glyph)}</span>{/if}
      <span class="subnav-label">{tab.label}</span>
      {#if hasBadge(tab.badge)}
        <span class="subnav-badge" aria-label={`Обновлений: ${tab.badge}`}>{tab.badge}</span>
      {/if}
    </a>
  {/each}
</nav>
</div>

<style>
  .q-subnav-wrap {
    position: relative;
    min-width: 0;
    width: 100%;
  }
  .q-subnav-wrap::before,
  .q-subnav-wrap::after {
    content: "";
    position: absolute;
    top: 0;
    bottom: 1px;
    width: 28px;
    pointer-events: none;
    opacity: 0;
    transition: opacity 160ms var(--q-ease);
    z-index: 2;
  }
  .q-subnav-wrap::before { left: 0; background: linear-gradient(to right, var(--q-bg), transparent); }
  .q-subnav-wrap::after { right: 0; background: linear-gradient(to left, var(--q-bg), transparent); }
  .q-subnav-wrap.fade-left::before,
  .q-subnav-wrap.fade-right::after { opacity: 1; }
  /* Horizontal subnav uses a clean underline indicator; vertical desktop
     sidebar uses 44px rows with 12px radius and soft blue active fill. */
  .q-subnav {
    display: flex;
    justify-content: safe flex-start;
    align-items: stretch;
    flex-wrap: nowrap;
    gap: 4px;
    min-width: 0;
    width: 100%;
    overflow-x: auto;
    scrollbar-width: none;
    overscroll-behavior-x: contain;
    border-bottom: 1px solid var(--q-border);
    scroll-margin-top: calc(var(--q-sticky-h, 58px) + 12px);
  }
  .q-subnav::-webkit-scrollbar { display: none; }
  .q-subnav :global(.q-subnav-item) {
    position: relative;
    flex: none;
    min-width: 0;
    height: auto;
    min-height: 40px;
    padding: 8px 12px;
    gap: 8px;
    border: 0;
    border-bottom: 2px solid transparent;
    border-radius: 8px 8px 0 0;
    background: transparent;
    color: var(--q-text-2);
    font-size: 13px;
    line-height: 20px;
    font-weight: 500;
    flex-direction: row;
    white-space: nowrap;
    text-align: center;
  }
  .q-subnav :global(.q-subnav-item:hover) {
    color: var(--q-text);
    background: rgba(255, 255, 255, 0.03);
  }
  .q-subnav :global(.q-subnav-item.active) {
    color: var(--q-accent);
    background: transparent;
    border-bottom-color: var(--q-accent);
  }
  .subnav-label { min-width: 0; }
  .subnav-badge {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    min-width: 18px;
    height: 18px;
    padding: 0 5px;
    border-radius: 999px;
    background: var(--q-accent-soft);
    color: var(--q-accent);
    font-family: var(--q-mono);
    font-size: 11px;
    line-height: 1;
    font-weight: 500;
    font-variant-numeric: tabular-nums;
    flex: none;
  }
  @media (max-width: 760px) {
    .q-subnav { gap: 2px; }
    .q-subnav :global(.q-subnav-item) { min-height: 44px; padding: 10px 10px; }
  }
  .side-icon { display: none; }
  @media (min-width: 1101px) {
    .q-side-wrap::before, .q-side-wrap::after { display: none; }
    .q-side {
      flex-direction: column;
      justify-content: flex-start;
      align-items: stretch;
      gap: 4px;
      overflow: visible;
      border-bottom: 0;
    }
    .q-side :global(.q-subnav-item) {
      display: flex;
      justify-content: flex-start;
      gap: 12px;
      min-height: 44px;
      padding: 0 14px;
      border: 0;
      border-radius: 12px;
      background: none;
      color: var(--q-text-2);
      font-size: 14px;
      font-weight: 500;
      white-space: normal;
      text-align: left;
    }
    .q-side :global(.q-subnav-item:hover) { background: var(--q-card); color: var(--q-text); }
    .q-side :global(.q-subnav-item.active) { background: var(--q-accent-soft); color: var(--q-accent); font-weight: 600; }
    .q-side .subnav-badge { margin-left: auto; }
    .side-icon { display: flex; flex: none; }
    .side-icon :global(.ic) { width: 20px; height: 20px; }
  }
</style>
