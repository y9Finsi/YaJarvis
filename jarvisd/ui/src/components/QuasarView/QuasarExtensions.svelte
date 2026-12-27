<script>
  import { page } from "$app/state";
  import QuasarSubnav from "./QuasarSubnav.svelte";
  import { EXTENSION_SECTIONS, selectedSection } from "./subcategories.js";
  import { extensionSectionTabs } from "./navigation.js";
  import { api, icon, toast } from "#helpers/core.js";
  import { speaker } from "#state/panelState.js";
  import { pluginUpdates } from "#state/plugins.js";
  import QuasarCommitments from "./QuasarCommitments.svelte";
  import { capabilityReason, hasCapability } from "./ambientApi.js";

  let { children } = $props();
  let updateCount = $derived($pluginUpdates.length);
  let tabs = $derived(extensionSectionTabs(updateCount));
  let category = $derived(selectedSection(page.url, EXTENSION_SECTIONS));
  let macCap = $derived($speaker?.capabilities?.mac);
  let hasMac = $derived(hasCapability($speaker, "mac"));
  let macVersionUnsupported = $derived(Boolean(macCap?.version && macCap.version !== "1.0"));
  let macTasks = $derived($speaker?.audience === "owner_only" && Array.isArray($speaker?.mac?.tasks) ? $speaker.mac.tasks : []);
  let macBadge = $derived.by(() => {
    if (!macCap || macVersionUnsupported) return { text: "не поддерживается", cls: "" };
    if (!hasMac) return { text: "не подключено", cls: "" };
    if ($speaker?.audience !== "owner_only") return { text: "данные скрыты", cls: "warn" };
    if (!macTasks.length) return { text: "нет задач", cls: "" };
    return { text: String(macTasks.length), cls: "ok" };
  });
  let scenarios = $state.raw([]);
  let scenariosError = $state("");
  let scenariosLoading = $state(true);
  async function loadScenarios() {
    scenariosLoading = true;
    scenariosError = "";
    try {
      const data = await api("GET", "/api/home");
      scenarios = Array.isArray(data?.scenarios) ? data.scenarios : [];
    } catch (err) {
      scenariosError = err.message || "Не удалось загрузить сценарии";
    } finally {
      scenariosLoading = false;
    }
  }

  let scenariosRequested = false;
  $effect(() => {
    if (category === "scenarios" && !scenariosRequested) {
      scenariosRequested = true;
      void loadScenarios();
    }
  });

  async function runScenario(sc) {
    try {
      await api("POST", `/api/home/scenarios/${encodeURIComponent(sc.id)}/run`);
      toast(`«${sc.name}» запущен`);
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
        <a class="q-btn" href="/home-assistant#scenarios">Редактор сценариев</a>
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
        <div class="q-section-actions"><button class="q-btn" type="button" onclick={loadScenarios}>Повторить</button></div>
      </div>
    {:else if !scenarios.length}
      <div class="q-panel">
        <p class="q-muted">Сценариев пока нет. Создайте их в штатном редакторе сценариев и умного дома.</p>
        <div class="q-section-actions"><a class="q-btn" href="/home-assistant">Открыть умный дом и сценарии</a></div>
      </div>
    {:else}
      <div class="q-scenario-grid">
        {#each scenarios as sc (sc.id)}
          <article class="q-scenario-card">
            <div class="q-scenario-head">
              <h3><a href={`/home-assistant?scenario=${encodeURIComponent(sc.id)}#scenarios`}>{sc.name || "Сценарий"}</a></h3>
              <span class="q-badge" class:ok={sc.enabled}>{sc.enabled ? "Включён" : "Выключен"}</span>
            </div>
            <p>
              {sc.triggers?.length ? `Триггеров: ${sc.triggers.length}` : "Запуск вручную"}
              {sc.actions?.length ? ` · шагов: ${sc.actions.length}` : ""}
            </p>
            <div class="q-scenario-foot">
              <button class="q-btn" type="button" onclick={() => toggleScenario(sc)}>
                {sc.enabled ? "Выкл." : "Вкл."}
              </button>
              <button class="q-btn primary" type="button" onclick={() => runScenario(sc)}>Запустить</button>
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
      {#if !macCap || macVersionUnsupported}
        <p class="q-muted">Управление задачами Mac не поддерживается в этой версии ядра.</p>
      {:else if !hasMac}
        <p class="q-muted">{capabilityReason($speaker, "mac", "Интеграция с Mac пока не подключена.")}</p>
      {:else if $speaker?.audience !== "owner_only"}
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
