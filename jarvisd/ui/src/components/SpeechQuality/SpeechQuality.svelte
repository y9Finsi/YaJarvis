<script>
  import { onMount } from "svelte";
  import { api, icon } from "#helpers/core.js";
  import { readInitialAudio, readVqeStatus, readVoiceInput, measurement, amplitudeMeasurement, gainMeasurement } from "./speechQuality.js";

  let audio = $state(null);
  let vqe = $state(null);
  let voice = $state(null);
  let audioError = $state(false);
  let vqeError = $state(false);
  let voiceError = $state(false);
  let loading = $state(true);
  let controller;

  const latest = $derived([
    ["До активации · накоплено", audio?.last?.prerollMs],
    ["До активации · передано", audio?.last?.prerollFedMs],
    ["После активации · накоплено", audio?.last?.holdMs],
    ["Всего передано в сессию", audio?.last?.fedMs],
    ["До активации · исключено", audio?.last?.droppedPrerollMs],
    ["После активации · отброшено", audio?.last?.droppedHoldMs],
  ]);

  async function refresh() {
    if (controller) return;
    const request = new AbortController();
    controller = request;
    loading = true;
    audioError = false;
    vqeError = false;
    voiceError = false;
    audio = null;
    vqe = null;
    voice = null;
    const { signal } = request;
    // Existing read-only status endpoints, requested only while this card is
    // displayed or manually refreshed. Hardware status is not a log-tail API;
    // only its aggregate voice_input field is selected. No audio or transcript calls.
    try {
      const results = await Promise.allSettled([
        api("GET", "/api/state", undefined, { signal }).then(readInitialAudio),
        api("GET", "/api/hw/vqe", undefined, { signal }).then(readVqeStatus),
        api("GET", "/api/logs/hardware", undefined, { signal }).then(readVoiceInput),
      ]);
      if (signal.aborted) return;
      audio = results[0].status === "fulfilled" ? results[0].value : null;
      vqe = results[1].status === "fulfilled" ? results[1].value : null;
      audioError = results[0].status === "rejected";
      vqeError = results[1].status === "rejected";
      voice = results[2].status === "fulfilled" ? results[2].value : null;
      voiceError = results[2].status === "rejected";
    } finally {
      if (controller === request) {
        controller = undefined;
        loading = false;
      }
    }
  }

  onMount(() => {
    void refresh();
    return () => controller?.abort();
  });
</script>

<section class="card speech-quality" aria-labelledby="speech-quality-title" aria-busy={loading}>
  <header class="quality-head">
    <div>
      <h2 id="speech-quality-title">Качество речи</h2>
      <p class="quality-muted">Передача начала фразы и состояние захвата. Не оценка точности распознавания.</p>
    </div>
    <button class="btn q-btn" type="button" disabled={loading} onclick={refresh} aria-label="Обновить качество речи">
      {@html icon("refresh")} {loading ? "Обновляю…" : "Обновить"}
    </button>
  </header>

  {#if loading}
    <p class="quality-muted" role="status">Загружаю измерения…</p>
  {:else}
    <div class="quality-group">
      <div class="quality-group-head">
        <h3>Последняя активация</h3>
        {#if audio?.last?.aborted === true}<span class="quality-note">Открытие сессии отменено</span>
        {:else if audio?.last?.hasWakeReply === true}<span class="quality-muted">Режим локального отклика</span>{/if}
      </div>
      {#if audioError}
        <p class="quality-muted" role="status">Не удалось загрузить данные. Нет измерения.</p>
      {:else if !audio?.last}
        <p class="quality-muted">Нет измерения. Ядро ещё не передало данные о начале голосовой сессии.</p>
      {:else}
        <dl class="quality-grid quality-grid-latest">
          {#each latest as [label, value] (label)}
            <div class="quality-value">
              <dt>{label}</dt>
              <dd>{measurement(value, "мс")}</dd>
            </div>
          {/each}
        </dl>
        <p class="quality-muted">Исключённый звук до активации может быть словом обращения или тишиной. Отбрасывание после активации в неотменённой сессии может означать пропуск начала команды; при отмене сессии сброс буфера ожидаем.</p>
      {/if}
    </div>

    <details class="quality-group">
      <summary>С начала работы Джарвиса</summary>
      <dl class="quality-grid">
        <div class="quality-value"><dt>Открытий сессий</dt><dd>{measurement(audio?.activations)}</dd></div>
        <div class="quality-value"><dt>Отменено открытий</dt><dd>{measurement(audio?.aborted)}</dd></div>
        <div class="quality-value"><dt>Всего передано в начале сессий</dt><dd>{measurement(audio?.totalFedMs, "мс")}</dd></div>
        <div class="quality-value"><dt>Отброшено после активации</dt><dd>{measurement(audio?.totalDroppedHoldMs, "мс")}</dd></div>
      </dl>
    </details>

    <div class="quality-group">
      <div class="quality-group-head">
        <h3>Захват и обработка</h3>
        {#if vqe?.fallbackRaw === true}<span class="quality-note">Резервный необработанный поток</span>
        {:else if vqe?.degraded === true}<span class="quality-note">Обработка сообщает о сбое</span>{/if}
      </div>
      {#if vqeError}
        <p class="quality-muted" role="status">Не удалось загрузить статус обработки. Нет измерения.</p>
      {:else if !vqe}
        <p class="quality-muted">Нет измерения. Локальная обработка VQE недоступна на текущем аудиомаршруте.</p>
      {:else}
        <dl class="quality-grid">
          <div class="quality-value"><dt>Блоки захвата VQE</dt><dd>{measurement(vqe.frames)}</dd></div>
          <div class="quality-value"><dt>Сбои считывания ALSA</dt><dd>{measurement(vqe.xruns)}</dd></div>
          <div class="quality-value"><dt>Переоткрытия захвата</dt><dd>{measurement(vqe.reopens)}</dd></div>
          <div class="quality-value"><dt>Опорный сигнал динамика</dt><dd>{vqe.refActive === null ? "Нет измерения" : vqe.refActive ? "Есть" : "Не наблюдается"}</dd></div>
        </dl>
        <p class="quality-muted">Счётчики относятся к текущему запуску VQE; наличие опорного сигнала не гарантирует подавление эха.</p>
      {/if}
    </div>

    <div class="quality-group">
      <div class="quality-group-head">
        <h3>Уровни голосового входа</h3>
        {#if voice?.measured}
          <span class="quality-muted">Снимок на момент обновления</span>
        {/if}
      </div>
      {#if voiceError}
        <p class="quality-muted" role="status">Не удалось загрузить уровни входа. Нет измерения.</p>
      {:else if !voice}
        <p class="quality-muted">Нет измерения текущей голосовой сессии. Уровни доступны только во время активной сессии, если ядро их предоставляет.</p>
      {:else if !voice.measured}
        <p class="quality-muted">Нет измеренных отсчётов в текущей сессии. Обновите статус во время обычного голосового диалога.</p>
      {:else}
        <p class="quality-muted">
          Общее усиление: {gainMeasurement(voice.gainDb)} · Усиление для ИИ: {gainMeasurement(voice.boostDb)}
          {#if voice.sampling === true} · На момент обновления замер шёл
          {:else if voice.sampling === false} · На момент обновления замер был приостановлен{/if}.
        </p>
        <div class="quality-grid" role="group" aria-label="Стадии измерения голосового входа">
          {#each voice.stages as stage (stage.key)}
            <article class="quality-value">
              <h4 class="quality-stage-title">{stage.label}</h4>
              {#if stage.level}
                <p class="quality-muted quality-samples">{measurement(stage.level.samples)} отсч.</p>
                <dl class="quality-stage-values">
                  <dt>Пик</dt><dd>{amplitudeMeasurement(stage.level.peak)}</dd>
                  <dt>RMS</dt><dd>{amplitudeMeasurement(stage.level.rms)}</dd>
                  <dt>У предела ≥ 32700</dt><dd>{measurement(stage.level.nearClipSamples)}</dd>
                </dl>
              {:else}
                <p class="quality-muted quality-samples">Нет измерения</p>
              {/if}
            </article>
          {/each}
        </div>
        <p class="quality-muted">Пик и RMS — линейная амплитуда PCM16 (0–32768), не дБFS. «У предела» — число отсчётов с большой амплитудой, не подтверждение клиппинга. Стадии могут иметь разное число отсчётов; замер не охватывает весь разговор.</p>
      {/if}
    </div>

    <p class="quality-muted">Очередь микрофона и передачи звука, точный клиппинг, эффективность AEC и число прерываний разговора: нет измерения в доступном статусе. Для оценки ошибок в распознанных словах (WER) нужен эталонный текст и расшифровка; здесь их не собираем.</p>
  {/if}
</section>

<style>
  .speech-quality {
    display: grid; gap: 12px; min-width: 0;
    container: speech-quality / inline-size;
    padding: 16px; margin-block: 0 16px;
    background: var(--q-card, var(--card));
    border: 1px solid var(--q-border, var(--soft-line));
    border-radius: var(--q-radius-card, 14px);
  }
  .quality-head, .quality-group-head {
    display: flex; flex-wrap: wrap; align-items: flex-start;
    justify-content: space-between; gap: 8px 12px;
  }
  .quality-head > div { flex: 1 1 210px; min-width: 0; }
  .quality-head h2, .quality-group-head h3 { margin: 0; line-height: 1.4; font-weight: 600; }
  .quality-head h2 { font-size: 16px; }
  .quality-group-head h3, summary { font-size: 14px; }
  .quality-head .btn { flex: none; min-height: 44px; }
  .quality-muted { color: var(--q-muted, var(--fg2)); font-size: 13px; line-height: 1.45; margin: 0; overflow-wrap: anywhere; }
  .quality-head .quality-muted { margin-top: 4px; }
  .quality-note { color: var(--q-warn, #dda657); font-size: 12px; line-height: 1.4; }
  .quality-group { display: grid; gap: 8px; border-top: 1px solid var(--q-border, var(--soft-line)); padding-top: 12px; min-width: 0; }
  details.quality-group { display: block; }
  details.quality-group[open] .quality-grid { margin-top: 8px; }
  summary { min-height: 44px; cursor: pointer; color: var(--q-text, var(--fg)); font-weight: 500; padding-block: 10px; }
  .quality-grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 8px;
    margin: 0;
  }
  /* Four-counter summaries get 2/4 columns; the six-counter handoff gets
     2/3/6. Based on usable card width, not viewport or the surrounding skin. */
  @container speech-quality (min-width: 470px) {
    .quality-grid-latest { grid-template-columns: repeat(3, minmax(0, 1fr)); }
  }
  @container speech-quality (min-width: 560px) {
    .quality-grid:not(.quality-grid-latest) { grid-template-columns: repeat(4, minmax(0, 1fr)); }
  }
  @container speech-quality (min-width: 840px) {
    .quality-grid-latest { grid-template-columns: repeat(6, minmax(0, 1fr)); }
  }
  @container speech-quality (max-width: 239px) {
    .quality-grid { grid-template-columns: minmax(0, 1fr); }
  }
  .quality-value { padding: 8px 10px; border-radius: var(--q-radius-inner, 8px); background: var(--q-surface, var(--raise)); min-width: 0; }
  .quality-value dt { color: var(--q-text-2, var(--fg2)); font-size: 12px; line-height: 1.35; overflow-wrap: anywhere; }
  .quality-value dd { font-size: 14px; margin: 4px 0 0; font-variant-numeric: tabular-nums; overflow-wrap: anywhere; }
  .quality-stage-title { font-size: 13px; line-height: 1.4; margin: 0; font-weight: 600; overflow-wrap: anywhere; }
  .quality-samples { margin-block: 4px 8px; }
  .quality-stage-values {
    display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, auto);
    align-items: baseline; gap: 6px; margin: 0;
  }
  .quality-stage-values dd { text-align: right; margin: 0; }
  .quality-stage-values dt { min-width: 0; }
  @container speech-quality (max-width: 420px) {
    .quality-stage-values { grid-template-columns: minmax(0, 1fr); gap: 2px; }
    .quality-stage-values dd { text-align: left; margin-bottom: 4px; }
  }
  @media(max-width:600px) {
    .speech-quality { padding: 12px; }
  }
</style>
