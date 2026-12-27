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
  import { capabilityReason, hasCapability, summarizeAggregates } from "./ambientApi.js";
  import {
    LITE_COLORS,
    quasarModel,
    requestModelReset,
    setUiView,
    uiView,
    updateModelPrefs,
  } from "./viewMode.js";

  let { sidebar, logout, inDialog = false, onNavigate } = $props();
  const tabs = sectionTabs("/speaker", SETTINGS_SECTIONS);
  let dialogCategory = $state("general");
  let category = $derived(inDialog ? dialogCategory : selectedSection(page.url, SETTINGS_SECTIONS));

  function handleDialogClick(event) {
    if (!inDialog) return;
    const link = event.target.closest?.("a[href]");
    if (!link) return;
    const url = new URL(link.href, location.origin);
    if (url.origin === location.origin && url.pathname === "/speaker" && !url.hash) {
      event.preventDefault();
      dialogCategory = selectedSection(url, SETTINGS_SECTIONS);
      return;
    }
    onNavigate?.();
  }
  let state = $derived($speaker || S);
  let sys = $derived(state?.sys || {});
  let sp = $derived(state?.speaker || {});
  let ambientCap = $derived(state?.capabilities?.ambient);
  let ambientContract = $derived(ambientCap?.version === "1.0");
  let ambientAvailable = $derived(hasCapability(state, "ambient"));
  let ambientReported = $derived(ambientContract && !!state?.ambient?.aggregates);
  let ambientAggBadge = $derived.by(() => {
    if (!ambientContract) return { text: "не поддерживается", cls: "" };
    if (ambientAvailable && ambientReported) return { text: "доступно", cls: "ok" };
    if (!ambientAvailable && ambientReported) return { text: "данные сохранены", cls: "warn" };
    if (!ambientAvailable) return { text: "не подключено", cls: "" };
    return { text: "нет данных", cls: "" };
  });
  let quietCap = $derived(state?.capabilities?.quiet_hours);
  let quietSupported = $derived(hasCapability(state, "quiet_hours"));
  let agg = $derived(summarizeAggregates(state?.ambient));
  let logText = $state("Загрузка лога…");
  let logError = $state("");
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
    ["Графики", "/charts", "bolt", "CPU, температура, RAM, Wi-Fi"],
    ["Консоль", "/console", "terminal", "Терминал колонки"],
  ];

  const dangerLinks = [
    ["Сброс и продажа", "/security#reset", "shield", "Очистка данных и отвязка устройства"],
  ];

  function openQuickFind() {
    onNavigate?.();
    const ev = new KeyboardEvent("keydown", { key: "k", ctrlKey: true, bubbles: true });
    window.dispatchEvent(ev);
  }

  async function fetchLogs() {
    if (logLoading) return;
    logLoading = true;
    logError = "";
    try {
      const data = await api("GET", "/api/logs?src=jarvis&n=200");
      if (data?.error) {
        logError = data.error;
        logText = "";
      } else if (Array.isArray(data?.lines) && data.lines.length) {
        logText = data.lines.join("\n");
      } else {
        logText = "Пока пусто";
      }
    } catch (err) {
      logError = err.message || "Не удалось загрузить лог";
      logText = "";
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
<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="q-pane-inner q-inner-columns" class:q-in-dialog={inDialog} onclick={handleDialogClick}>
  <QuasarSubnav {tabs} active={category} vertical label="Настройки: разделы" />
  <div class="q-inner-content">
  <div class="q-settings-head">
    <span class="q-settings-title">{tabs.find((t) => t.id === category)?.label || "Настройки"}</span>
    <button type="button" class="q-btn q-settings-search" onclick={openQuickFind} aria-label="Поиск по настройкам" title="Поиск (Ctrl/Cmd + K)">
      {@html icon("search")}
      <span>Поиск</span>
    </button>
  </div>
  {#if category === "general"}
  <section class="q-section" aria-label="Оформление панели">
    <div class="q-section-head">
      <h2 class="q-section-title">Оформление панели</h2>
    </div>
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
        Выбор запоминается только в этом браузере. Штатный вид всегда доступен напрямую по адресу <code>/?view=stock</code>.
      </p>
    </div>
  </section>

  <QuasarPinned mode="manage" training={sidebar?.training} />

  <section class="q-section" aria-label="3D-модель">
    <div class="q-section-head">
      <h2 class="q-section-title">3D-модель</h2>
      <span class="q-muted q-mono">YNDX-00025 · MIT</span>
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
      <p class="q-muted">Цвет, вращение и режим отображения сохраняются только в этом браузере.</p>
    </div>
  </section>

  <section class="q-section" aria-label="Сеанс">
    <div class="q-section-head">
      <h2 class="q-section-title">Сеанс</h2>
    </div>
    <div class="q-panel q-pref-card">
      <div class="preferences">
        <button type="button" class="q-card-link" onclick={logout}>
          <span class="q-card-link-ic">{@html icon("x")}</span>
          <span class="q-card-link-body">
            <b>Выйти</b>
            <small>Завершить сеанс панели</small>
          </span>
        </button>
      </div>
    </div>
  </section>

  {:else if category === "device"}
  <section class="q-section" aria-label="Поведение и звук">
    <div class="q-section-head">
      <h2 class="q-section-title">Поведение и звук</h2>
    </div>
    <div class="q-panel q-pref-card">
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
    </div>
  </section>

  {:else if category === "network"}
  <section class="q-section" aria-label="Сеть и подключённые устройства">
    <div class="q-section-head">
      <h2 class="q-section-title">Сеть и подключённые устройства</h2>
    </div>
    <div class="q-panel q-pref-card">
      <div class="preferences">
        {#each networkLinks as [label, href, ic, desc] (href)}
          {@render preferenceRow(label, href, ic, desc)}
        {/each}
      </div>
    </div>
  </section>

  {:else if category === "ambient"}
  <QuasarAmbientCard showFacts />
  <QuasarPersonaPrivate />

  <section class="q-section" aria-label="Агрегаты фона">
    <div class="q-section-head">
      <h2 class="q-section-title">Фоновое участие — статистика</h2>
      <span class="q-badge" class:ok={ambientAggBadge.cls === "ok"} class:warn={ambientAggBadge.cls === "warn"}>
        {ambientAggBadge.text}
      </span>
    </div>
    <div class="q-panel">
      {#if !ambientContract}
        <p class="q-muted">Статистика фонового режима не поддерживается в этой версии ядра.</p>
      {:else}
        {#if !ambientAvailable}
          <p class="q-muted">
            {capabilityReason(state, "ambient", "Фоновый провайдер сейчас не подключён.")}
            {#if ambientReported} Ниже показаны уже накопленные счётчики.{/if}
          </p>
        {/if}
        {#if !ambientReported}
          {#if ambientAvailable}
            <p class="q-muted">Данных статистики пока нет.</p>
          {/if}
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
      {/if}
    </div>
  </section>

  <section class="q-section" aria-label="Тихие часы и фокус">
    <div class="q-section-head">
      <h2 class="q-section-title">Тихие часы и фокус</h2>
      <span class="q-badge" class:ok={quietSupported}>
        {quietSupported ? "доступно" : quietCap ? "не подключено" : "не поддерживается"}
      </span>
    </div>
    <div class="q-panel">
      {#if !quietSupported}
        <p class="q-muted">
          {#if quietCap}
            {capabilityReason(state, "quiet_hours", "Расширенные индикаторы тихих часов и фокуса пока не подключены.")}
          {:else}
            Расширенные индикаторы тихих часов, фокуса и созвонов не поддерживаются в этой версии ядра.
          {/if}
          Базовые режимы «Не беспокоить» и ночной паузы доступны в разделе «Режимы».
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
    <div class="q-section-head">
      <h2 class="q-section-title">Оборудование и сеть</h2>
    </div>
    <div class="q-spec-grid">
      <div class="q-spec-card">
        <div class="lbl">Устройство</div>
        <div class="val">{sp.model || "Яндекс Станция"}</div>
        <div class="sub">{sp.local_domain || "yajarvis.local"}</div>
      </div>
      <div class="q-spec-card">
        <div class="lbl">Версия YaJarvis</div>
        <div class="val">{state?.version ? `v${state.version}` : "—"}</div>
        <div class="sub">{sp.mic_why || (sp.mic === false ? "Нет микрофона" : sp.muted ? "Микрофон выкл." : "Микрофон подключён")}</div>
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
        <div class="val">{sys.wifi_dbm != null ? `${sys.wifi_dbm} дБм` : "—"}</div>
        <div class="sub">{sys.wifi_dbm != null ? "Уровень сигнала" : "Нет данных"}</div>
      </div>
    </div>
  </section>

  <section class="q-section" aria-label="Обслуживание">
    <div class="q-section-head">
      <h2 class="q-section-title">Обслуживание</h2>
    </div>
    <div class="q-panel q-pref-card">
      <div class="preferences">
        {#each maintenanceLinks as [label, href, ic, desc] (href)}
          {@render preferenceRow(label, href, ic, desc)}
        {/each}
      </div>
    </div>
  </section>

  <section class="q-section" aria-label="Сброс устройства">
    <div class="q-section-head">
      <h2 class="q-section-title q-danger-title">Сброс устройства</h2>
    </div>
    <div class="q-panel q-danger-panel">
      <div class="preferences">
        {#each dangerLinks as [label, href, ic, desc] (href)}
          <div class="pref-row pref-row-danger">
            <a {href} title={label}>{@html icon(ic)}<span class="pref-t"><b>{label}</b><small>{desc}</small></span></a>
            <PinButton {href} {label}/>
          </div>
        {/each}
      </div>
    </div>
  </section>

  <section class="q-section" aria-label="Системный журнал">
    <div class="q-section-head">
      <h2 class="q-section-title">Системный журнал</h2>
      <div class="q-section-actions">
        <button type="button" class="q-btn" onclick={fetchLogs} disabled={logLoading}>
          {logLoading ? "…" : "Обновить"}
        </button>
        <button type="button" class="q-btn" onclick={copyLogs} disabled={!logText}>Копировать</button>
        <a class="q-btn" href="/logs">Все логи</a>
      </div>
    </div>
    {#if logError}
      <div class="q-panel">
        <p class="q-small q-err-text" role="alert">Ошибка загрузки: {logError}</p>
        <div class="q-section-actions">
          <button type="button" class="q-btn" onclick={fetchLogs} disabled={logLoading}>Повторить</button>
        </div>
      </div>
    {:else}
      <pre class="q-log-viewer">{logText}</pre>
    {/if}
  </section>
  {/if}
  </div>
</div>

<style>
  .q-in-dialog { gap: 16px; }
  .q-in-dialog .q-settings-head { padding-bottom: 4px; }
  .q-settings-head { display: flex; align-items: center; justify-content: space-between; gap: 12px; }
  .q-settings-title { font-size: 20px; line-height: 26px; font-weight: 600; color: var(--q-text); }
  .q-settings-search { min-height: 36px; gap: 6px; padding-inline: 12px; }
  .q-settings-search :global(.ic) { width: 15px; height: 15px; }
  .q-section-title { font-size: 16px; line-height: 22px; font-weight: 600; }
  .q-panel { background: transparent; border-radius: 16px; }
  .q-pref-card { padding: 8px 12px; gap: 0; }
  .q-pref-card .preferences { display: grid; gap: 2px; }
  .q-muted, .q-small { font-size: 13px; line-height: 19px; overflow-wrap: anywhere; }
  .q-mono { font-family: var(--q-mono); font-size: 12px; }
  .q-btn { min-height: 36px; border-radius: var(--q-radius-ctl); }
  .q-spec-card { background: transparent; border-radius: var(--q-radius-card); padding: 14px 16px; }
  .q-card-link { min-height: 48px; margin-top: 4px; border-radius: var(--q-radius-ctl); background: transparent; border-color: var(--q-border); }
  .q-card-link-body b { white-space: normal; overflow-wrap: anywhere; }
  .q-card-link-body small { white-space: normal; overflow-wrap: anywhere; font-size: 12px; }
  .pref-row .pref-t { white-space: normal; display: grid; gap: 2px; overflow-wrap: anywhere; }
  .pref-row .pref-t b { font-size: 14px; font-weight: 500; color: var(--q-text); }
  .pref-row .pref-t small { font-size: 13px; line-height: 18px; color: var(--q-muted); }
  .pref-row a { min-height: 44px; padding: 6px 8px; }
  .pref-row a::after { inset: 0; }
  .pref-row :global(.pin-section) { opacity: 1; min-width: 36px; min-height: 36px; }
  .q-danger-title { color: var(--q-bad); }
  .q-danger-panel { border-color: rgba(229, 72, 77, 0.28); padding: 8px 12px; gap: 0; }
  .q-danger-panel .preferences { display: grid; gap: 6px; }
  .pref-row-danger a .pref-t b { color: var(--q-bad); }
  .pref-row-danger a :global(.ic) { color: var(--q-bad); }
  @media (max-width: 650px) {
    .q-btn, .q-chip { min-height: 44px; }
    .pref-row :global(.pin-section) { min-width: 44px; min-height: 44px; }
  }
</style>
