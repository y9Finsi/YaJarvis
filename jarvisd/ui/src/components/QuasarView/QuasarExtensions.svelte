<script>
  import { onMount } from "svelte";
  import { goto } from "$app/navigation";
  import { api, toast } from "#helpers/core.js";
  import { pluginNav } from "#helpers/preferences.js";
  import { PL, plCatItem, plHasUpdate, plIcon, plLoad, plState, plUpload } from "#state/plugins.js";
  import { speaker } from "#state/panelState.js";
  import QuasarCommitments from "./QuasarCommitments.svelte";
  import { hasCapability } from "./ambientApi.js";
  import { saveQuasarReturn } from "./viewMode.js";

  let { children } = $props();
  let hasMac = $derived(hasCapability($speaker, "mac"));
  let macTasks = $derived($speaker?.audience === "owner_only" && Array.isArray($speaker?.mac?.tasks) ? $speaker.mac.tasks : []);
  let scenarios = $state.raw([]);
  let scenariosError = $state("");
  let scenariosLoading = $state(true);
  let carousel = $state();
  let fileInput = $state();
  let installed = $state.raw([]);
  let uploading = $state(false);
  let addMenu = $state();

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

  function syncInstalled() {
    installed = Array.isArray(PL.data?.installed) ? [...PL.data.installed] : [];
  }

  onMount(() => {
    void loadScenarios();
    syncInstalled();
    void plLoad().then(syncInstalled);
    const unsub = pluginNav.subscribe(() => syncInstalled());
    return unsub;
  });

  function scrollCarousel(dir) {
    if (!carousel) return;
    carousel.scrollBy({ left: dir * 284, behavior: "smooth" });
  }

  function rememberHere() {
    saveQuasarReturn({ tab: "ext", path: "/plugins", scrollY: window.scrollY });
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

  async function onZipPicked(event) {
    const input = event.currentTarget;
    const file = input.files?.[0];
    input.value = "";
    if (!file || uploading) return;
    if (addMenu) addMenu.open = false;
    uploading = true;
    try {
      await plUpload(file, (plugin) => {
        syncInstalled();
        if (plugin?.id) {
          rememberHere();
          void goto("/plugins/" + encodeURIComponent(plugin.id));
        }
      });
    } finally {
      uploading = false;
    }
  }

  function pluginStatus(p) {
    const cat = plCatItem(p);
    const st = plState(cat ? { ...cat, inst: p } : { ...p, inst: p });
    return {
      text: st.text,
      cls: st.cls === "ok" ? "ok" : st.cls === "bad" ? "bad" : st.cls === "warn" ? "warn" : "",
      hasUpdate: plHasUpdate(p, cat),
    };
  }
</script>

<div class="q-pane-inner">
  <section class="q-section" aria-label="Сценарии">
    <div class="q-section-head">
      <h2 class="q-section-title">Сценарии</h2>
      <div class="q-section-actions">
        <a class="q-btn" href="/home-assistant#scenarios" onclick={rememberHere}>Редактор сценариев</a>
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
        <a class="q-icon-btn" href="/home-assistant?scenario=new#scenarios" onclick={rememberHere} title="Новый сценарий" aria-label="Новый сценарий">+</a>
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
        <div><a class="q-btn" href="/home-assistant" onclick={rememberHere}>Открыть умный дом и сценарии</a></div>
      </div>
    {:else}
      <div class="q-scenario-grid" bind:this={carousel}>
        {#each scenarios as sc (sc.id)}
          <article class="q-scenario-card" class:off={!sc.enabled}>
            <h4><a href={`/home-assistant?scenario=${encodeURIComponent(sc.id)}#scenarios`} onclick={rememberHere}>{sc.name || "Сценарий"}</a></h4>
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

  <section class="q-section" aria-label="Плагины и инструменты">
    <div class="q-section-head">
      <h2 class="q-section-title">Плагины и инструменты</h2>
      <details class="q-add-menu" bind:this={addMenu}>
        <summary class="q-icon-btn" title="Добавить плагин" aria-label="Добавить плагин">+</summary>
        <div class="q-add-menu-list">
          <button type="button" onclick={() => { if (addMenu) addMenu.open = false; fileInput?.click(); }}>
            {uploading ? "Устанавливаю…" : "Загрузить .zip"}
          </button>
          <a href="#q-catalog" onclick={() => { if (addMenu) addMenu.open = false; }}>Открыть каталог</a>
        </div>
      </details>
      <input bind:this={fileInput} type="file" accept=".zip,application/zip" hidden onchange={onZipPicked} />
    </div>

    {#if installed.length}
      <div class="q-grid-2">
        {#each installed as p (p.id)}
          {@const st = pluginStatus(p)}
          <a
            class="q-card-link"
            class:off={!p.enabled}
            href={"/plugins/" + encodeURIComponent(p.id)}
            onclick={rememberHere}
          >
            <span class="q-card-link-ic">{@html plIcon(p.icon, p.id)}</span>
            <span class="q-card-link-body">
              <b>{p.name || p.id}</b>
              <small>
                {p.version ? `v${p.version} · ` : ""}{st.text}
              </small>
            </span>
            {#if st.hasUpdate}<span class="q-badge warn">upd</span>{/if}
          </a>
        {/each}
      </div>
    {:else}
      <div class="q-panel">
        <p class="q-muted">Установленных плагинов пока нет. Выберите пакет в каталоге ниже или загрузите .zip.</p>
      </div>
    {/if}
  </section>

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

  <section class="q-section q-reused" id="q-catalog" aria-label="Каталог плагинов">
    {@render children?.()}
  </section>
</div>
