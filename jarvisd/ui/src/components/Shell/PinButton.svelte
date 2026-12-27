<script>
  import { pinnedSections, togglePinnedSection } from "#state/pinnedSections.js";

  let { href, label, variant = "stock", onToggle } = $props();
  let pinned = $derived($pinnedSections.includes(href));
  let action = $derived((pinned ? "Открепить — " : "Закрепить — ") + label);
</script>

<button type="button" class:pin-section={variant === "stock"} class:q-btn={variant === "quasar"}
  class:q-pin-button={variant === "quasar"} aria-pressed={pinned} aria-label={action} title={action}
  onclick={() => onToggle ? onToggle(href) : togglePinnedSection(href)}>
  <svg class="ic" viewBox="0 0 24 24" aria-hidden="true"><path d="m16 3 5 5-3 1-4 5-.5 4-8-8 4-.5 5-4Z M9.5 14.5 3 21"/></svg>
</button>
