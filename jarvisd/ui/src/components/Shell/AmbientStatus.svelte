<script>
  import { ambientControl, stopAmbientFromPanel } from "#state/ambientControl.js";

  let { variant = "stock", stopLabel = "Стоп" } = $props();
</script>

{#if $ambientControl}
  <div class="ambient-control" class:stock={variant === "stock"}>
    {#if variant === "quasar"}
      <a class="ambient-label" class:paused={$ambientControl.paused} href="/speaker?section=ambient" title={$ambientControl.label}>
        <span role="status">{$ambientControl.pending ? "Останавливаю фон…" : $ambientControl.label}</span>
      </a>
    {:else}
      <span class="ambient-label" class:paused={$ambientControl.paused} title={$ambientControl.label} role="status">
        {$ambientControl.pending ? "Останавливаю фон…" : $ambientControl.label}
      </span>
    {/if}
    <button type="button" disabled={$ambientControl.pending} onclick={stopAmbientFromPanel} aria-label="Остановить фоновое участие">
      {stopLabel}
    </button>
  </div>
{/if}

<style>
  .ambient-control {display:flex;align-items:center;gap:6px;min-width:0}
  .stock {position:sticky;z-index:3;top:0;width:fit-content;max-width:100%;margin:0 0 12px auto;padding:2px 6px;background:var(--card);border:1px solid var(--soft-line);border-radius:8px}
  .ambient-label {color:var(--q-ok,#69d69b);font-size:12px;line-height:20px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;text-decoration:none}
  a.ambient-label:hover {text-decoration:underline}
  .ambient-label.paused {color:var(--q-warn,#efba61)}
  button {min-width:42px;min-height:32px;padding:0 8px;border:1px solid #e5484d55;border-radius:7px;background:#e5484d18;color:#ff8c90;cursor:pointer;font:inherit;font-size:12px;font-weight:500;line-height:1.2}
  button:hover:not(:disabled) {background:#a4222b;color:#fff}
  button:disabled {opacity:.55;cursor:wait}
  :global(.qview) .ambient-control button,
  :global(.q-settings-overlay) .ambient-control button {min-height:36px;padding:0 12px;border:1px solid rgba(229,72,77,0.50);border-radius:var(--q-radius-ctl,12px);background:transparent;color:#ff8c90;font-weight:500}
  :global(.qview) .ambient-control button:hover:not(:disabled),
  :global(.q-settings-overlay) .ambient-control button:hover:not(:disabled) {background:rgba(229,72,77,0.14);border-color:#ff6b70;color:#fff}
</style>
