<script>
  import { icon } from "#helpers/core.js";
  let { tabs, active, label, vertical = false } = $props();
</script>

<nav class="q-subnav" class:is-vertical={vertical} aria-label={label}>
  {#each tabs as tab (tab.id)}
    <a class="q-subnav-item" href={tab.href} data-section={tab.id} data-q-focus
      aria-current={active === tab.id ? "page" : undefined}>
      {#if tab.glyph}<span class="side-icon">{@html icon(tab.glyph)}</span>{/if}
      <span class="subnav-label">{tab.label}</span>
      {#if tab.badge}
        <span class="q-badge" aria-label={`Обновлений: ${tab.badge}`}>{tab.badge}</span>
      {/if}
    </a>
  {/each}
</nav>

<style>
  .q-subnav {
    display: flex;
    flex-wrap: wrap;
    align-items: stretch;
    gap: 2px 6px;
    min-width: 0;
    padding-bottom: 4px;
    border-bottom: 1px solid var(--q-border);
    scroll-margin-top: calc(var(--q-sticky-h, 58px) + 12px);
  }
  .q-subnav-item {
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: var(--q-ctl-h, 44px);
    padding: 6px 10px;
    border-bottom: 2px solid transparent;
    color: var(--q-text-2);
    font-size: 13px;
    line-height: 1.35;
    font-weight: 500;
    text-decoration: none;
    overflow-wrap: anywhere;
  }
  .q-subnav-item:hover { color: var(--q-text); }
  .q-subnav-item[aria-current="page"] {
    color: var(--q-accent);
    border-bottom-color: var(--q-accent);
  }
  .subnav-label { min-width: 0; }
  .side-icon { display: inline-flex; flex: none; opacity: 0.85; }
  .side-icon :global(.ic) { width: 16px; height: 16px; }
  @media (max-width: 600px) {
    .q-subnav { column-gap: 4px; }
    .q-subnav-item { min-height: 44px; padding-inline: 8px; }
  }
  @media (min-width: 900px) {
    .q-subnav.is-vertical {
      flex-direction: column;
      flex-wrap: nowrap;
      align-self: start;
      gap: 4px;
      padding-bottom: 0;
      border-bottom: 0;
    }
    .is-vertical .q-subnav-item {
      border: 0;
      border-radius: var(--q-radius-ctl);
    }
    .is-vertical .q-subnav-item:hover { background: var(--q-btn-hover, var(--q-card)); }
    .is-vertical .q-subnav-item[aria-current="page"] { background: var(--q-accent-soft); }
    .is-vertical .q-badge { margin-left: auto; }
  }
</style>
