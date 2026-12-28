<script>
  import { page } from "$app/state";
  import QuasarSubnav from "./QuasarSubnav.svelte";
  import { EXTENSION_SECTIONS, selectedSection } from "./subcategories.js";
  import { extensionSectionTabs } from "./navigation.js";
  import { api, icon, toast } from "#helpers/core.js";
  import { speaker } from "#state/panelState.js";
  import { pluginUpdates } from "#state/plugins.js";
  import QuasarCommitments from "./QuasarCommitments.svelte";
  import { capabilityReason } from "./ambientApi.js";
  import { optionalCapabilityStatus, canShowMacTasks } from "./optionalCapabilities.js";

  let { children } = $props();
  let updateCount = $derived($pluginUpdates.length);
  let tabs = $derived(extensionSectionTabs(updateCount));
  let category = $derived(selectedSection(page.url, EXTENSION_SECTIONS));
  let macContract = $derived(optionalCapabilityStatus($speaker, "mac"));
  let mayShowMac = $derived(canShowMacTasks($speaker));
  let macTasks = $derived(mayShowMac && Array.isArray($speaker?.mac?.tasks) ? $speaker.mac.tasks : []);
  let macBadge = $derived.by(() => {
    if (macContract === "unsupported") return { text: "не поддерживается", cls: "" };
    if (macContract === "unavailable") return { text: "не подключено", cls: "" };
    if (!mayShowMac) return { text: "данные скрыты", cls: "warn" };
    if (!macTasks.length) return { text: "нет задач", cls: "" };
    return { text: String(macTasks.length), cls: "ok" };
  });
  let scenarios = $state.raw([]);
  let scenariosError = $state("");
  let scenarioRuns = $state.raw({});
  let refreshTimer;
  const scenarioRunLabels = {
    running: "Выполняется",
    finished: "Шаги обработаны",
    partial: "Часть шагов не выполнена",
    failed: "Не выполнен",
    skipped: "Пропущен: колонка занята или в тихом режиме",
  };
  let scenariosLoading = $state(true);
  async function loadScenarios({ quiet = false } = {}) {
    if (!quiet) scenariosLoading = true;
    scenariosError = "";
    try {
      const data = await api("GET", "/api/home");
      scenarios = Array.isArray(data?.scenarios) ? data.scenarios : [];
      scenarioRuns = data?.scenario_runs || {};
    } catch (err) {
      if (!quiet) scenariosError = err.message || "Не удалось загрузить сценарии";
    } finally {
      scenariosLoading = false;
    }
  }

  $effect(() => {
    if (category !== "scenarios") return;
    void loadScenarios();
    return () => clearTimeout(refreshTimer);
  });

  async function runScenario(sc) {
    try {
      await api("POST", `/api/home/scenarios/${encodeURIComponent(sc.id)}/run`);
      toast(`Запуск «${sc.name}» запрошен`);
      if (category === "scenarios") {
        clearTimeout(refreshTimer);
        refreshTimer = setTimeout(() => void loadScenarios({ quiet: true }), 700);
      }
    } catch (err) {
      toast(err.message, true);
    }
  }

  async function toggleScenario(sc) {
    try {
      await api("POST", "/api/home/scenarios", { ...sc, enabled: !sc.enabled });
      await loadScenarios();
    } catch (err) {
      toast(err.message, true);
    }
  }

</script>

<div class="q-pane-inner q-inner-columns">
  <QuasarSubnav {tabs} active={category} vertical label="Расширения: разделы" />
  <div class="q-inner-content">
  {#if category === "scenarios"}
  <section class="q-section" aria-label="Сценарии">
    <div class="q-section-head">
      <h1 class="q-route-title">Сценарии</h1>
      <div class="q-section-actions">
        <button class="q-btn" type="button" onclick={() => loadScenarios()} disabled={scenariosLoading}>Обновить статус</button>
        <a class="q-btn" href="/home-assistant#scenarios">Редактор и шаблоны</a>
        <a class="q-btn primary" href="/home-assistant?scenario=new#scenarios">
          {@html icon("plus")} Новый сценарий
        </a>
      </div>
    </div>

    {#if scenariosLoading}
      <div class="q-panel"><p class="q-muted">Загрузка сценариев…</p></div>
    {:else if scenariosError}
      <div class="q-panel">
        <p class="q-small q-err-text" role="alert">Ошибка загрузки: {scenariosError}</p>
        <div class="q-section-actions"><button class="q-btn" type="button" onclick={() => loadScenarios()}>Повторить</button></div>
      </div>
    {:else if !scenarios.length}
      <div class="q-panel">
        <p class="q-muted">Сценариев пока нет. В редакторе можно сохранить шаблоны «Доброе утро», «Спокойной ночи» и «Время отдыха». Они не включаются сами.</p>
        <div class="q-section-actions"><a class="q-btn" href="/home-assistant">Открыть умный дом и сценарии</a></div>
      </div>
    {:else}
      <div class="q-scenario-grid">
        {#each scenarios as sc (sc.id)}
          {@const run = Object.hasOwn(scenarioRuns, sc.id) ? scenarioRuns[sc.id] : null}
          <article class="q-scenario-card">
            <div class="q-scenario-head">
              <h3><a href={`/home-assistant?scenario=${encodeURIComponent(sc.id)}#scenarios`}>{sc.name || "Сценарий"}</a></h3>
              <span class="q-badge" class:ok={sc.enabled}>{sc.enabled ? "Включён" : "Выключен"}</span>
            </div>
            <p>
              {sc.triggers?.length ? `Триггеров: ${sc.triggers.length}` : "Запуск вручную"}
              {sc.actions?.length ? ` · шагов: ${sc.actions.length}` : ""}
            </p>
            {#if run && Object.hasOwn(scenarioRunLabels, run.state)}
              <p class="q-small" aria-live="polite">Последний запуск: {scenarioRunLabels[run.state]}{run.failed_steps ? ` · ошибок: ${run.failed_steps}` : ""}</p>
            {/if}
            <div class="q-scenario-foot">
              <button class="q-btn" type="button" onclick={() => toggleScenario(sc)}>
                {sc.enabled ? "Выкл." : "Вкл."}
              </button>
              <button class="q-btn primary" type="button" onclick={() => runScenario(sc)} disabled={!sc.enabled}>Запустить</button>
            </div>
          </article>
        {/each}
      </div>
    {/if}
  </section>

  {:else if category === "tasks"}
  <h1 class="q-route-title">Задачи</h1>
  <QuasarCommitments />

  <section class="q-section" aria-label="Задачи Mac">
    <div class="q-section-head">
      <h2 class="q-section-title">Задачи Mac</h2>
      <span class="q-badge" class:ok={macBadge.cls === "ok"} class:warn={macBadge.cls === "warn"}>{macBadge.text}</span>
    </div>
    <div class="q-panel">
      {#if macContract === "unsupported"}
        <p class="q-muted">Управление задачами Mac не поддерживается в этой версии ядра.</p>
      {:else if macContract === "unavailable"}
        <p class="q-muted">{capabilityReason($speaker, "mac", "Интеграция с Mac пока не подключена.")}</p>
      {:else if !mayShowMac}
        <p class="q-muted">Личные задачи скрыты в текущем режиме доступа.</p>
      {:else if !macTasks.length}
        <p class="q-muted">Активных задач Mac нет.</p>
      {:else}
        <div class="q-fact-list">
          {#each macTasks as task (task.task_id)}
            <div class="q-fact-row">
              <div class="q-fact-body">
                <span>{task.neutral_summary || task.task_id}</span>
              </div>
              <span class="q-badge">{task.status}</span>
            </div>
          {/each}
        </div>
        <p class="q-muted">Сырой вывод и секреты не показываются; чувствительные действия требуют подтверждения на Mac.</p>
      {/if}
    </div>
  </section>

  {:else}
  <section class="q-section q-reused" id="q-catalog" aria-label="Плагины и инструменты">
    {@render children?.()}
  </section>

  {/if}
  </div>
</div>

<style>
  .q-route-title { margin: 0; }
  .q-scenario-head { display: flex; flex-wrap: wrap; align-items: start; gap: 8px; }
  .q-scenario-head h3 { flex: 1 1 110px; min-width: 0; }
  .q-scenario-head a { color: inherit; }
  .q-scenario-head a:hover { color: var(--q-accent); }
</style>
