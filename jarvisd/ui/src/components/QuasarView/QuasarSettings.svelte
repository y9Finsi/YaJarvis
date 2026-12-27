<script>
  import { onMount } from "svelte";
  import { page } from "$app/state";
  import QuasarSubnav from "./QuasarSubnav.svelte";
  import { SETTINGS_SECTIONS, sectionTabs, selectedSection } from "./subcategories.js";
  import { api, copyText, icon, toast } from "#helpers/core.js";
  import { S, speaker } from "#state/panelState.js";
  import QuasarAmbientCard from "./QuasarAmbientCard.svelte";
  import QuasarPersonaPrivate from "./QuasarPersonaPrivate.svelte";
  import PinButton from "#components/Shell/PinButton.svelte";
  import QuasarPinned from "./QuasarPinned.svelte";
  import QuasarStats from "./QuasarStats.svelte";
  import { capabilityReason, hasCapability, summarizeAggregates } from "./ambientApi.js";
  import {
    LITE_COLORS,
    quasarModel,
    requestModelReset,
    setUiView,
    uiView,
    updateModelPrefs,
  } from "./viewMode.js";

  let { sidebar, logout } = $props();
  const tabs = sectionTabs("/speaker", SETTINGS_SECTIONS);
  let category = $derived(selectedSection(page.url, SETTINGS_SECTIONS));
  let state = $derived($speaker || S);
  let sys = $derived(state?.sys || {});
  let sp = $derived(state?.speaker || {});
  let ambientReported = $derived(state?.capabilities?.ambient?.version === "1.0" && !!state?.ambient?.aggregates);
  let quietSupported = $derived(hasCapability(state, "quiet_hours"));
  let agg = $derived(summarizeAggregates(state?.ambient));
  let logText = $state("Загрузка лога…");
  let logLoading = $state(false);

  const behaviorLinks = [
    ["Алиса и Джарвис", "/speaker#alice", "mic", "Автономный режим и таймеры"],
    ["Звук и эквалайзер", "/speaker#audio", "speaker", "Громкость, EQ, источник музыки"],
    ["Системные звуки", "/speaker#sounds", "speaker", "Мелодии и отклики"],
    ["Режимы", "/speaker#modes", "moon", "DND, ночной режим, кнопки"],
    ["Микрофоны и биометрия", "/speaker#wake", "mic", "Активация, отклик, голоса"],
    ["Свет и часы", "/speaker#light", "sun", "Существующие настройки экрана"],
  ];

  const networkLinks = [
    ["Сеть и Bluetooth", "/speaker#bluetooth", "wifi", "Wi-Fi точка доступа, BT"],
    ["Колонки дома", "/speaker#house", "home", "Мультирум, стереопара"],
  ];

  const maintenanceLinks = [
    ["Система и регион", "/speaker#system", "tune", "Город, часовой пояс, язык"],
    ["Безопасность", "/security", "shield", "Пароль, доступ, службы"],
    ["Обновления", "/security#updates", "bolt", "Версия и обновления"],
    ["Резервная копия", "/security#backup", "read", "Архив и восстановление"],
    ["Сброс и продажа", "/security#reset", "shield", "Очистка данных"],
    ["Графики", "/charts", "bolt", "CPU, температура, RAM, Wi-Fi"],
    ["Консоль", "/console", "terminal", "Терминал колонки"],
  ];

  function openQuickFind() {
    const ev = new KeyboardEvent("keydown", { key: "k", ctrlKey: true, bubbles: true });
    window.dispatchEvent(ev);
  }

  async function fetchLogs() {
    if (logLoading) return;
    logLoading = true;
    try {
      const data = await api("GET", "/api/logs?src=jarvis&n=200");
      if (data?.error) logText = data.error;
      else if (Array.isArray(data?.lines) && data.lines.length) logText = data.lines.join("\n");
      else logText = "Пока пусто";
    } catch (err) {
      logText = err.message || "Не удалось загрузить лог";
    } finally {
      logLoading = false;
    }
  }

  async function copyLogs() {
    if (!logText) return;
    try {
      await copyText(logText);
      toast("Лог скопирован");
    } catch {
      toast("Не удалось скопировать", true);
    }
  }

  onMount(() => { void fetchLogs(); });
</script>

{#snippet preferenceRow(label, href, ic, desc)}
  <div class="pref-row">
    <a {href} title={label}>{@html icon(ic)}<span class="pref-t"><b>{label}</b><small>{desc}</small></span></a>
    <PinButton {href} {label}/>
  </div>
{/snippet}
<div class="q-pane-inner q-inner-columns">
  <QuasarSubnav {tabs} active={category} vertical label="Настройки: разделы" />
  <div class="q-inner-content">
  {#if category === "general"}
  <QuasarPinned training={sidebar?.training} />
  <QuasarStats />

  <section class="q-section" aria-label="Оформление панели">
    <h2 class="q-section-title">Оформление панели</h2>
    <div class="q-panel">
      <div class="q-segmented" role="group" aria-label="Выбор вида панели">
        <button type="button" class:active={$uiView === "stock"} onclick={() => setUiView("stock")}>
          Штатный вид
        </button>
        <button type="button" class:active={$uiView === "quasar"} onclick={() => setUiView("quasar")}>
          Quasar Bridge
        </button>
      </div>
      <p class="q-muted">
        Запоминается только в этом браузере. При сбое можно открыть штатную панель напрямую по адресу <code>/?view=stock</code>.
      </p>
    </div>
  </section>

  <section class="q-section" aria-label="3D-модель">
    <div class="q-section-head">
      <h2 class="q-section-title">3D-модель</h2>
      <span class="q-muted">YNDX-00025 · MIT</span>
    </div>
    <div class="q-panel">
      <div class="q-chip-row" role="group" aria-label="Цвет корпуса">
        {#each LITE_COLORS as c (c.id)}
          <button
            type="button"
            class="q-chip"
            class:active={$quasarModel.color === c.id}
            onclick={() => updateModelPrefs({ color: c.id })}
          >
            <span class={"q-swatch q-swatch-" + c.id} aria-hidden="true"></span>
            <span>{c.label}</span>
          </button>
        {/each}
      </div>
      <div class="q-section-actions">
        <button
          type="button"
          class="q-btn"
          aria-pressed={$quasarModel.autoRotate}
          onclick={() => updateModelPrefs({ autoRotate: !$quasarModel.autoRotate })}
        >
          {$quasarModel.autoRotate ? "Остановить вращение" : "Автовращение"}
        </button>
        <button
          type="button"
          class="q-btn"
          aria-pressed={$quasarModel.fallbackOnly}
          onclick={() => updateModelPrefs({ fallbackOnly: !$quasarModel.fallbackOnly })}
        >
          {$quasarModel.fallbackOnly ? "Включить 3D" : "Статичная схема"}
        </button>
        <button type="button" class="q-btn" onclick={requestModelReset}>Сбросить ракурс</button>
      </div>
      <p class="q-muted">Загрузка по требованию без Three.js и STL. Галерея концептов (1.6 МБ STL) и эффекты подсветки не перенесены.</p>
    </div>
  </section>

  {:else if category === "device"}
  <section class="q-section" aria-label="Поведение и звук">
    <h2 class="q-section-title">Поведение и звук</h2>
    <div class="preferences">
      {#each behaviorLinks as [label, href, ic, desc] (href)}
        {@render preferenceRow(label, href, ic, desc)}
      {/each}
      {#if sidebar?.training}
        <a class="q-card-link" href="/training">
          <span class="q-card-link-ic">{@html icon("mic")}</span>
          <span class="q-card-link-body">
            <b>Обучение слова</b>
            <small>Записи и диагностика активации</small>
          </span>
        </a>
      {/if}
    </div>
    <p class="q-muted">Настройки старого Go-моста (SIGHUP, перезапуск моста, «Слушать после ответа») не имеют аналога в YaJarvis.</p>
  </section>

  {:else if category === "network"}
  <section class="q-section" aria-label="Сеть и подключённые устройства">
    <h2 class="q-section-title">Сеть и подключённые устройства</h2>
    <div class="preferences">
      {#each networkLinks as [label, href, ic, desc] (href)}
        {@render preferenceRow(label, href, ic, desc)}
      {/each}
    </div>
  </section>

  {:else if category === "ambient"}
  <QuasarAmbientCard showFacts />
  <QuasarPersonaPrivate />

  <section class="q-section" aria-label="Агрегаты фона">
    <h2 class="q-section-title">Фоновое участие — статистика</h2>
    <div class="q-panel">
      {#if !ambientReported}
        <p class="q-muted">
          {capabilityReason(state, "ambient", "Эта версия ядра не показывает статистику фонового режима.")}
        </p>
      {:else}
        <div class="q-spec-grid">
          <div class="q-spec-card">
            <div class="lbl">STT сегодня</div>
            <div class="val">{agg.sttUsed?.toFixed(1) ?? "—"} / {agg.sttCap?.toFixed(1) ?? "—"} мин</div>
          </div>
          <div class="q-spec-card">
            <div class="lbl">Расход сегодня</div>
            <div class="val">${agg.costUsed?.toFixed(4) ?? "—"} / ${agg.costCap?.toFixed(2) ?? "—"}</div>
          </div>
          <div class="q-spec-card">
            <div class="lbl">Задержка p50 / p95</div>
            <div class="val">{agg.latencyP50Ms ?? "—"} / {agg.latencyP95Ms ?? "—"} мс</div>
          </div>
          <div class="q-spec-card">
            <div class="lbl">Решения / исходы</div>
            <div class="val">{agg.decisionCalls ?? "—"} · {agg.completed ?? "—"}/{agg.skipped ?? "—"}/{agg.interrupted ?? "—"}/{agg.errors ?? "—"}</div>
            <div class="sub">завершено / пропуск / перебито / ошибок</div>
          </div>
        </div>
        <p class="q-muted">Только числовые счётчики, без текстов и аудиозаписей.</p>
      {/if}
    </div>
  </section>

  <section class="q-section" aria-label="Тихие часы и фокус">
    <h2 class="q-section-title">Тихие часы и фокус</h2>
    <div class="q-panel">
      {#if !quietSupported}
        <p class="q-muted">
          Расширенные индикаторы тихих часов, фокуса и созвонов появятся с <code>capabilities.quiet_hours</code> (поставка C). Базовые режимы DND и ночи доступны в разделе «Режимы».
        </p>
      {:else}
        {@const qh = state?.quiet_hours || {}}
        <div class="q-chip-row">
          <span class="q-chip" class:active={Boolean(qh.dnd)}>DND</span>
          <span class="q-chip" class:active={Boolean(qh.night_pause)}>Ночная пауза</span>
          <span class="q-chip" class:active={Boolean(qh.focus)}>Фокус</span>
          <span class="q-chip" class:active={Boolean(qh.in_call)}>Звонок</span>
        </div>
        <p class="q-muted">При неизвестном статусе встречи автоматическая тишина не обещается — используйте ручной фокус.</p>
      {/if}
    </div>
  </section>

  {:else if category === "system"}
  <section class="q-section" aria-label="Оборудование и сеть">
    <h2 class="q-section-title">Оборудование и сеть</h2>
    <div class="q-spec-grid">
      <div class="q-spec-card">
        <div class="lbl">Устройство</div>
        <div class="val">{sp.model || "Яндекс Станция"}</div>
        <div class="sub">{sp.local_domain || "yajarvis.local"}</div>
      </div>
      <div class="q-spec-card">
        <div class="lbl">Версия YaJarvis</div>
        <div class="val">{state?.version ? `v${state.version}` : "—"}</div>
        <div class="sub">{sp.mic_why || (sp.mic ? "Микрофон подключён" : "Нет микрофона")}</div>
      </div>
      <div class="q-spec-card">
        <div class="lbl">Память RAM</div>
        <div class="val">
          {sys.mem_total_mb && sys.mem_avail_mb != null
            ? `${sys.mem_total_mb - sys.mem_avail_mb} / ${sys.mem_total_mb} МБ`
            : "—"}
        </div>
        <div class="sub">{sys.temp_c ? `CPU ${Math.round(sys.temp_c)}°C` : "Температура н/д"}</div>
      </div>
      <div class="q-spec-card">
        <div class="lbl">Wi-Fi</div>
        <div class="val">{sys.wifi_dbm ? `${sys.wifi_dbm} дБм` : "—"}</div>
        <div class="sub">{sp.muted ? "Микрофон выкл." : "Активно"}</div>
      </div>
    </div>
  </section>
  <section class="q-section" aria-label="Обслуживание">
    <h2 class="q-section-title">Обслуживание</h2>
    <div class="preferences">
      {#each maintenanceLinks as [label, href, ic, desc] (href)}
        {@render preferenceRow(label, href, ic, desc)}
      {/each}
      <button type="button" class="q-card-link" onclick={openQuickFind}>
        <span class="q-card-link-ic">{@html icon("search")}</span>
        <span class="q-card-link-body">
          <b>Поиск</b>
          <small>Ctrl/Cmd + K</small>
        </span>
      </button>
      <button type="button" class="q-card-link" onclick={logout}>
        <span class="q-card-link-ic">{@html icon("x")}</span>
        <span class="q-card-link-body">
          <b>Выйти</b>
          <small>Завершить сеанс панели</small>
        </span>
      </button>
    </div>
  </section>

  <section class="q-section" aria-label="Системный журнал">
    <div class="q-section-head">
      <h2 class="q-section-title">Системный журнал</h2>
      <div class="q-section-actions">
        <button type="button" class="q-btn" onclick={fetchLogs} disabled={logLoading}>
          {logLoading ? "…" : "Обновить"}
        </button>
        <button type="button" class="q-btn" onclick={copyLogs}>Копировать</button>
        <a class="q-btn" href="/logs">Все логи</a>
      </div>
    </div>
    <pre class="q-log-viewer">{logText}</pre>
  </section>
  {/if}
  </div>
</div>

<style>
  .pref-row .pref-t {white-space:normal;display:grid;gap:2px;overflow-wrap:anywhere}
  .pref-row .pref-t small {font-size:12px;color:var(--q-muted)}
  .pref-row a {min-height:44px}
  .pref-row :global(.pin-section) {opacity:1}
</style>
