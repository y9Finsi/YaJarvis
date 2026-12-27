<script>
  import { onMount, setContext, tick } from "svelte";
  import { beforeNavigate, goto } from "$app/navigation";
  import { page as route } from "$app/state";
  import { api, icon, toast } from "#helpers/core.js";
  import { profilePath } from "#helpers/paths.js";
  import { reload, speaker } from "#state/panelState.js";
  import { pluginUpdates } from "#state/plugins.js";
  import LiteModel from "./LiteModel.svelte";
  import QuasarHome from "./QuasarHome.svelte";
  import QuasarExtensions from "./QuasarExtensions.svelte";
  import QuasarSettings from "./QuasarSettings.svelte";
  import QuasarAmbientCard from "./QuasarAmbientCard.svelte";
  import QuasarPersonaPrivate from "./QuasarPersonaPrivate.svelte";
  import { ambientStateLabel, isAmbientActive, stopAmbient } from "./ambientApi.js";
  import { clearQuasarReturn, quasarReturn, saveQuasarReturn, setUiView } from "./viewMode.js";
  import "./quasar.css";

  let { logout, sidebar, orb, navigation, children } = $props();
  let profiles = $derived(sidebar?.profiles || []);
  let navKey = $derived(navigation?.nav || "home");
  let activeProfileId = $derived(
    profiles.find((p) => p.active)?.id || profiles[0]?.id || "new"
  );
  let hasPluginUpdates = $derived($pluginUpdates.length > 0);
  let chooser = $state();
  let switching = $state(false);
  let stoppingAmbient = $state(false);
  let navEl = $state();
  let ambientActive = $derived(isAmbientActive($speaker));

  async function stopAmbientNow() {
    if (!ambientActive || stoppingAmbient) return;
    stoppingAmbient = true;
    try {
      await stopAmbient($speaker);
      await reload();
      if (isAmbientActive($speaker)) toast("Ядро не подтвердило остановку фона", true);
      else toast("Фоновый режим остановлен");
    } catch (err) {
      toast(err.message, true);
    } finally {
      stoppingAmbient = false;
    }
  }

  setContext("openAssistantPicker", () => chooser?.showModal());

  // Determine which of the 4 exact Quasar tabs is active for the current route.
  let activeTab = $derived.by(() => {
    const path = route.url.pathname;
    if (path === "/") return "home";
    if (
      path.startsWith("/profiles") ||
      path.startsWith("/connections") ||
      path.startsWith("/characters") ||
      path.startsWith("/memory")
    ) return "ai";
    if (path.startsWith("/plugins") || path.startsWith("/home-assistant")) return "ext";
    return "settings";
  });

  let isTabHome = $derived(route.url.pathname === "/");
  let isTabExtLanding = $derived(route.url.pathname === "/plugins");
  let isTabSettingsLanding = $derived(route.url.pathname === "/speaker" && !route.url.hash);
  let isAiRoute = $derived(activeTab === "ai");

  let statusMeta = $derived.by(() => {
    const st = orb?.state || "idle";
    if (st === "off") return { text: "Нет микрофона", cls: "warn" };
    if (st === "mute") return { text: "Микрофон выкл.", cls: "warn" };
    if (st === "listening") return { text: "Слушает", cls: "live" };
    if (st === "thinking") return { text: "Думает", cls: "live" };
    if (st === "speaking") return { text: "Говорит", cls: "live" };
    return { text: "На связи", cls: "ok" };
  });

  let tabDefs = $derived([
    { id: "home", label: "Главная", href: "/" },
    { id: "ai", label: "Настройка ИИ", href: profilePath(activeProfileId) },
    { id: "ext", label: "Расширения", href: "/plugins", dot: hasPluginUpdates },
    { id: "settings", label: "Настройки", href: "/speaker", dot: Boolean(sidebar?.updateAvailable) },
  ]);

  let showBackBar = $derived(
    !isTabHome &&
    !isTabExtLanding &&
    !isTabSettingsLanding &&
    !route.url.pathname.startsWith("/profiles")
  );

  let backTarget = $derived.by(() => {
    const ret = $quasarReturn;
    if (ret?.tab === activeTab && ret.path !== route.url.pathname) {
      return {
        href: ret.path,
        scrollY: ret.scrollY || 0,
        label:
          ret.tab === "ext" ? "Расширения"
          : ret.tab === "ai" ? "Настройка ИИ"
          : ret.tab === "home" ? "Главная"
          : "Настройки",
      };
    }
    if (activeTab === "ext") return { href: "/plugins", scrollY: 0, label: "Расширения" };
    if (activeTab === "ai") return { href: profilePath(activeProfileId), scrollY: 0, label: "Настройка ИИ" };
    return { href: "/speaker", scrollY: 0, label: "Настройки" };
  });

  async function returnBack(event) {
    event.preventDefault();
    const target = backTarget;
    await goto(target.href);
    await tick();
    if (route.url.pathname + route.url.search + route.url.hash !== target.href) return;
    clearQuasarReturn();
    if (target.scrollY > 0) window.scrollTo({ top: target.scrollY, behavior: "instant" });
  }

  // Catalog and shared profile links use their stock components. Remember the
  // tab's offset even for those links, without reimplementing plugin routing.
  beforeNavigate(({ from, to }) => {
    if (!from || !to || from.url.pathname === to.url.pathname && from.url.hash === to.url.hash) return;
    if (isTabExtLanding && (to.url.pathname.startsWith("/plugins/") || to.url.pathname === "/home-assistant")) {
      saveQuasarReturn({ tab: "ext", path: "/plugins", scrollY: window.scrollY });
    } else if (isTabSettingsLanding && to.url.pathname !== "/") {
      saveQuasarReturn({ tab: "settings", path: "/speaker", scrollY: window.scrollY });
    } else if (from.url.pathname === profilePath(activeProfileId) &&
      ["/connections", "/characters", "/memory"].some(path => to.url.pathname === path || to.url.pathname.startsWith(path + "/"))) {
      saveQuasarReturn({ tab: "ai", path: from.url.pathname, scrollY: window.scrollY });
    }
  });

  // Keep active tab pill scrolled into view on mobile viewports.
  $effect(() => {
    const current = activeTab;
    void tick().then(() => {
      navEl?.querySelector(`[data-qtab="${current}"]`)?.scrollIntoView({
        block: "nearest",
        inline: "nearest",
      });
    });
  });

  async function activateProfile(id) {
    if (switching) return;
    switching = true;
    try {
      await api("POST", "/api/active", { id });
      await reload();
      chooser?.close();
      if (navKey.startsWith("p:")) await goto(profilePath(id));
      const name = profiles.find((p) => p.id === id)?.name || id;
      toast(`Ассистент по умолчанию — «${name}»`);
    } catch (err) {
      toast(err.message, true);
    } finally {
      switching = false;
    }
  }

  onMount(() => {
    // Clear stale return pointer when user lands directly on a tab root.
    if (isTabHome || isTabExtLanding || isTabSettingsLanding) clearQuasarReturn();
  });
</script>

<div class="qview" data-qview="quasar">
  <div class="qview-inner">
    <header class="q-header">
      <a class="q-brand" href="/">
        <span>Яндекс Станция</span>
      </a>
      <div class={["q-status", statusMeta.cls]} role="status" aria-live="polite" title={orb?.text || statusMeta.text}>
        {#if ambientActive}
          <span class="q-badge q-ambient-state" title={ambientStateLabel($speaker?.ambient)} class:ok={$speaker?.ambient?.state === "active"} class:warn={$speaker?.ambient?.state === "paused"}>{ambientStateLabel($speaker?.ambient)}</span>
          <button type="button" class="q-amb-stop" disabled={stoppingAmbient} onclick={stopAmbientNow} aria-label="Остановить фоновое участие">
            Стоп
          </button>
        {/if}
        <span>{statusMeta.text}</span>
      </div>
    </header>

    <section class="q-hero" aria-label="Модель устройства">
      <LiteModel />
    </section>

    <nav class="q-nav" aria-label="Разделы" bind:this={navEl}>
      {#each tabDefs as t (t.id)}
        <a
          class="q-nav-pill"
          class:active={activeTab === t.id}
          data-qtab={t.id}
          aria-current={activeTab === t.id ? "page" : undefined}
          href={t.href}
        >
          {#if t.id === "home"}
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m3 9 9-7 9 7v11a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/><polyline points="9 22 9 12 15 12 15 22"/></svg>
          {:else if t.id === "ai"}
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M4 21v-7M4 10V3M12 21v-9M12 8V3M20 21v-5M20 12V3M1 14h6M9 8h6M17 16h6"/></svg>
          {:else if t.id === "ext"}
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M20.5 11H19V7a2 2 0 0 0-2-2h-4V3.5a2.5 2.5 0 0 0-5 0V5H4a2 2 0 0 0-2 2v3.8a2.5 2.5 0 0 1 0 5V20a2 2 0 0 0 2 2h3.8a2.5 2.5 0 0 0 5 0H17a2 2 0 0 0 2-2v-4h1.5a2.5 2.5 0 0 0 0-5z"/></svg>
          {:else}
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 0 1 0 2.83 2 2 0 0 1-2.83 0l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-2 2 2 2 0 0 1-2-2v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 0 1-2.83 0 2 2 0 0 1 0-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1-2-2 2 2 0 0 1 2-2h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 0 1 0-2.83 2 2 0 0 1 2.83 0l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 2-2 2 2 0 0 1 2 2v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 0 1 2.83 0 2 2 0 0 1 0 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 2 2 2 2 0 0 1-2 2h-.09a1.65 1.65 0 0 0-1.51 1z"/></svg>
          {/if}
          <span>{t.label}</span>
          {#if t.dot}<span class="q-nav-dot" aria-label="Есть обновления"></span>{/if}
        </a>
      {/each}
    </nav>

    <main class="q-main" id="view" data-route={navKey} tabindex="-1">
      <svelte:boundary>
        {#if isTabHome}
          <QuasarHome />
        {:else if isTabExtLanding}
          <QuasarExtensions {children} />
        {:else if isTabSettingsLanding}
          <QuasarSettings {sidebar} {logout} />
        {:else if isAiRoute}
          <div class="q-pane-inner">
            <section class="q-section" aria-label="Разделы настройки ИИ">
              <div class="q-chip-row">
                {#each profiles as p (p.id)}
                  <a
                    class="q-chip"
                    class:active={route.url.pathname === profilePath(p.id)}
                    href={profilePath(p.id)}
                  >
                    {p.name}{p.active ? " · актив." : ""}
                  </a>
                {/each}
                <a class="q-chip" class:active={route.url.pathname === "/profiles/new"} href="/profiles/new">+ Новый</a>
                <a class="q-chip" class:active={route.url.pathname.startsWith("/connections")} href="/connections">Провайдеры</a>
                <a class="q-chip" class:active={route.url.pathname === "/characters"} href="/characters">Характеры</a>
                <a class="q-chip" class:active={route.url.pathname === "/memory"} href="/memory">Память</a>
              </div>
              {#if showBackBar}
                <div class="q-subbar">
                  <a class="q-btn" href={backTarget.href} onclick={returnBack}>← {backTarget.label}</a>
                </div>
              {/if}
            </section>
            <div class="q-reused">
              {@render children?.()}
            </div>
            <QuasarAmbientCard showFacts={route.url.pathname === "/memory"} />
            <QuasarPersonaPrivate />
            <p class="q-muted">
              Свой Silero/Uniproxy TTS, классификатор маршрутов и CRUD OpenAI-совместимых провайдеров — функции старого Go-моста (нет аналога в API YaJarvis).
            </p>
          </div>
        {:else}
          <div class="q-pane-inner">
            {#if showBackBar}
              <div class="q-subbar">
                <a class="q-btn" href={backTarget.href} onclick={returnBack}>← {backTarget.label}</a>
              </div>
            {/if}
            <div class="q-reused">
              {@render children?.()}
            </div>
          </div>
        {/if}

        {#snippet failed(error, reset)}
          <div class="q-panel" role="alert">
            <h2 class="q-section-title">Ошибка в виде Quasar</h2>
            <p class="q-small">{error?.message || "Не удалось отобразить раздел."}</p>
            <div class="q-section-actions">
              <button type="button" class="q-btn" onclick={reset}>Повторить</button>
              <button type="button" class="q-btn primary" onclick={() => setUiView("stock", { force: true })}>
                Открыть штатный вид
              </button>
            </div>
          </div>
        {/snippet}
      </svelte:boundary>
    </main>
  </div>

  <dialog class="assistant-sheet" bind:this={chooser} aria-labelledby="q-who-title">
    <div class="sheet-head">
      <h2 id="q-who-title">Ассистент по умолчанию</h2>
      <button type="button" aria-label="Закрыть" onclick={() => chooser?.close()}>{@html icon("x")}</button>
    </div>
    {#each profiles as p (p.id)}
      <div class="sheet-profile">
        <button
          class="choose"
          type="button"
          aria-pressed={p.active}
          disabled={switching}
          onclick={() => {
            if (!p.active) return activateProfile(p.id);
            chooser?.close();
            if (navKey.startsWith("p:")) void goto(profilePath(p.id));
          }}
        >
          <span class={"av c" + p.color}>{p.initial}</span>
          <span><b>{p.name}</b><small>{p.detail}</small></span>
          {#if p.active}<span class="selected">✓</span>{/if}
        </button>
        <a aria-label={"Настроить " + p.name} href={profilePath(p.id)} onclick={() => chooser?.close()}>
          {@html icon("tune")}
        </a>
      </div>
    {/each}
    <a class="create" href={profilePath("new")} onclick={() => chooser?.close()}>
      {@html icon("plus")}Новый ассистент
    </a>
  </dialog>
</div>
