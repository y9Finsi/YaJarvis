<script>
  import { tick } from "svelte";
  let { tabs, active, label } = $props();
  let navEl = $state();

  $effect(() => {
    const current = active;
    const nav = navEl;
    if (!nav) return;
    function reveal() {
      const item = nav.querySelector('[aria-current="page"]');
      if (!item || item.dataset.section !== current) return;
      const visible = nav.getBoundingClientRect();
      const bounds = item.getBoundingClientRect();
      if (bounds.left < visible.left) nav.scrollLeft += bounds.left - visible.left;
      if (bounds.right > visible.right) nav.scrollLeft += bounds.right - visible.right;
    }
    void tick().then(reveal);
    const observer = new ResizeObserver(reveal);
    observer.observe(nav);
    return () => observer.disconnect();
  });
</script>

<nav class="q-subnav" aria-label={label} bind:this={navEl}>
  {#each tabs as tab (tab.id)}
    <a class="q-nav-pill" class:active={active === tab.id} href={tab.href} data-section={tab.id}
      aria-current={active === tab.id ? "page" : undefined}>{tab.label}</a>
  {/each}
</nav>

<style>
  /* Keep the native pill treatment and the same horizontal navigation
     pattern as the four main tabs. Only this inner strip scrolls. */
  .q-subnav {display:flex;justify-content:safe center;align-items:center;flex-wrap:nowrap;gap:8px;min-width:0;width:100%;overflow-x:auto;scrollbar-width:thin;overscroll-behavior-x:contain}
  .q-subnav :global(.q-nav-pill) {flex:none;min-width:0;height:auto;min-height:34px;padding:6px 12px;font-size:13px;line-height:20px;flex-direction:row;white-space:nowrap;text-align:center}
  @media(max-width:760px) {
    .q-subnav {justify-content:safe center;gap:4px}
    .q-subnav :global(.q-nav-pill) {min-height:40px;padding-inline:10px}
  }
</style>
