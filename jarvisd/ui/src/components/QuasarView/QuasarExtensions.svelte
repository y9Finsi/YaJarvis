<script>
  import { onMount } from "svelte";
  import { page } from "$app/state";
  import QuasarSubnav from "./QuasarSubnav.svelte";
  import { EXTENSION_SECTIONS, sectionTabs, selectedSection } from "./subcategories.js";
  import { api, toast } from "#helpers/core.js";
  import { speaker } from "#state/panelState.js";
  import QuasarCommitments from "./QuasarCommitments.svelte";
  import { hasCapability } from "./ambientApi.js";

  let { children } = $props();
  const tabs = sectionTabs("/plugins", EXTENSION_SECTIONS);
  let category = $derived(selectedSection(page.url, EXTENSION_SECTIONS));
  let hasMac = $derived(hasCapability($speaker, "mac"));
  let macTasks = $derived($speaker?.audience === "owner_only" && Array.isArray($speaker?.mac?.tasks) ? $speaker.mac.tasks : []);
  let scenarios = $state.raw([]);
  let scenariosError = $state("");
  let scenariosLoading = $state(true);
  let carousel = $state();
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

  onMount(() => { void loadScenarios(); });

  function scrollCarousel(dir) {
    if (!carousel) return;
    carousel.scrollBy({ left: dir * 284, behavior: "smooth" });
  }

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
      <h2 class="q-section-title">Сценарии</h2>
      <div class="q-section-actions">
        <a class="q-btn" href="/home-assistant#scenarios">Редактор сценариев</a>
        <button class="q-icon-btn-sm" type="button" onclick={() => scrollCarousel(-1)} title="Предыдущие сценарии" aria-label="Предыдущие сценарии">
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <path d="M19 12H5M12 19l-7-7 7-7" />
          </svg>
        </button>
        <button class="q-icon-btn-sm" type="button" onclick={() => scrollCarousel(1)} title="Следующие сценарии" aria-label="Следующие сценарии">
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <path d="M5 12h14M12 5l7 7-7 7" />
          </svg>
        </button>
        <a class="q-icon-btn" href="/home-assistant?scenario=new#scenarios" title="Новый сценарий" aria-label="Новый сценарий">+</a>
      </div>
    </div>

    {#if scenariosLoading}
      <div class="q-panel"><p class="q-muted">Загрузка сценариев…</p></div>
    {:else if scenariosError}
      <div class="q-panel">
        <p class="q-small">{scenariosError}</p>
        <div><button class="q-btn" type="button" onclick={loadScenarios}>Повторить</button></div>
      </div>
    {:else if !scenarios.length}
      <div class="q-panel">
        <p class="q-muted">Сценариев пока нет. Создайте их в штатном редакторе сценариев и умного дома.</p>
        <div><a class="q-btn" href="/home-assistant">Открыть умный дом и сценарии</a></div>
      </div>
    {:else}
      <div class="q-scenario-grid" bind:this={carousel}>
        {#each scenarios as sc (sc.id)}
          <article class="q-scenario-card" class:off={!sc.enabled}>
            <h4><a href={`/home-assistant?scenario=${encodeURIComponent(sc.id)}#scenarios`}>{sc.name || "Сценарий"}</a></h4>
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
    <p class="q-muted">Студия нод и YAM относятся к старому Go-мосту (нет аналога в API YaJarvis).</p>
  </section>

  {:else if category === "tasks"}
  <QuasarCommitments />

  <section class="q-section" aria-label="Задачи Mac">
    <h2 class="q-section-title">Задачи Mac</h2>
    <div class="q-panel">
      {#if !hasMac}
        <p class="q-muted">
          Статус задач Mac появится после подключения <code>capabilities.mac</code> (поставка D).
        </p>
      {:else if $speaker?.audience !== "owner_only"}
        <p class="q-muted">Личные задачи скрыты.</p>
      {:else if !macTasks.length}
        <p class="q-muted">Активных задач Mac нет.</p>
      {:else}
        <div class="q-fact-list">
          {#each macTasks as task (task.task_id)}
            <div class="q-fact-row">
              <div class="q-fact-body">
                <span>{task.neutral_summary || task.task_id}</span>
                <small class="q-muted">{task.status}</small>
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
