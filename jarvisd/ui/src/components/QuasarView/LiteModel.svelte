<script>
  import { onMount } from "svelte";
  import { LITE_COLORS, quasarModel, quasarResetSeq } from "./viewMode.js";

  let container = $state();
  let canvas = $state();
  let ready = $state(false);
  let failed = $state(false);
  let controller = null;
  let lastReset = 0;

  let activeColor = $derived(LITE_COLORS.find((c) => c.id === $quasarModel.color)?.hex || "#6a3fe6");
  let useCanvas = $derived(!$quasarModel.fallbackOnly && !failed);

  onMount(() => {
    let cancelled = false;
    const unsubModel = quasarModel.subscribe((prefs) => {
      if (prefs.fallbackOnly) {
        controller?.destroy();
        controller = null;
        ready = false;
        return;
      }
      if (!controller && !failed && container && canvas) {
        void load(prefs);
      } else {
        controller?.update(prefs);
      }
    });
    const unsubReset = quasarResetSeq.subscribe((seq) => {
      if (seq > lastReset) {
        lastReset = seq;
        controller?.reset();
      }
    });

    async function load(prefs) {
      try {
        const mod = await import("./liteModelRenderer.js");
        if (cancelled || !container || !canvas || $quasarModel.fallbackOnly) return;
        controller?.destroy();
        controller = mod.mountLiteModel(container, canvas, prefs);
        ready = true;
      } catch {
        if (!cancelled) {
          failed = true;
          ready = false;
        }
      }
    }

    return () => {
      cancelled = true;
      unsubModel();
      unsubReset();
      controller?.destroy();
      controller = null;
    };
  });
</script>

<div class="q-model-view" bind:this={container} role="group" aria-label="Яндекс Станция Лайт — интерактивная модель">
  {#if !ready || !useCanvas}
    <!-- Лёгкая статичная SVG-замена (до загрузки Canvas или если графика недоступна/отключена) -->
    <svg class="q-model-fallback" viewBox="0 0 259 247" aria-hidden="true">
      <ellipse cx="129.5" cy="197" rx="84" ry="24" fill="rgba(0,0,0,0.42)" />
      <path d="M56 154 L63 184 C70 198 189 198 196 184 L203 154 Z" fill="#1e2026" />
      <path d="M68 160 L76 189 M86 162 L94 193 M106 163 L113 195 M126 163 L133 195 M146 163 L152 195 M166 162 L171 193 M184 160 L189 189" stroke="#3b3c42" stroke-width="2.5" stroke-linecap="round" />
      <rect x="52" y="76" width="155" height="82" rx="0" fill={activeColor} />
      <ellipse cx="129.5" cy="158" rx="77.5" ry="21" fill={activeColor} />
      <ellipse cx="129.5" cy="76" rx="77.5" ry="23" fill={activeColor} stroke="rgba(255,255,255,0.12)" stroke-width="1" />
      <ellipse cx="129.5" cy="76" rx="68" ry="18" fill="none" stroke="rgba(20,10,40,0.28)" stroke-width="2" stroke-dasharray="2 4.5" />
      <ellipse cx="129.5" cy="76" rx="11.5" ry="4" fill="#f2f2f6" />
    </svg>
  {/if}
  <canvas
    bind:this={canvas}
    class="q-model-canvas"
    class:hidden={!useCanvas || !ready}
    aria-label="Станция Лайт 1-го поколения — вращайте мышью"
  ></canvas>
</div>
