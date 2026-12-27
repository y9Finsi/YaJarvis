<script>
  import { onMount, setContext, tick } from "svelte";
  import { beforeNavigate, goto } from "$app/navigation";
  import { SvelteMap } from "svelte/reactivity";
  import { page as route } from "$app/state";
  import { api, icon, toast } from "#helpers/core.js";
  import AmbientStatus from "#components/Shell/AmbientStatus.svelte";
  import PinButton from "#components/Shell/PinButton.svelte";
  import { preferenceDestinations, visiblePreferences } from "#helpers/preferences.js";
  import { profilePath } from "#helpers/paths.js";
  import { reload } from "#state/panelState.js";
  import { pluginUpdates } from "#state/plugins.js";
  import LiteModel from "./LiteModel.svelte";
  import QuasarSubnav from "./QuasarSubnav.svelte";
  import QuasarHome from "./QuasarHome.svelte";
  import QuasarExtensions from "./QuasarExtensions.svelte";
  import QuasarSettings from "./QuasarSettings.svelte";
  import QuasarAmbientCard from "./QuasarAmbientCard.svelte";
  import QuasarPersonaPrivate from "./QuasarPersonaPrivate.svelte";
  import { setUiView } from "./viewMode.js";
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
  let navEl = $state();
  let viewEl = $state();
  const returns = new SvelteMap();
  let returning = false;

  function hrefFor(url) {
    return url.pathname + url.search + url.hash;
  }

  let href = $derived(hrefFor(route.url));
  let pinnable = $derived(visiblePreferences($preferenceDestinations, sidebar?.training)
    .find((entry) => entry[2] === route.url.pathname + route.url.hash));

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
  let aiCategory = $derived(route.url.pathname.startsWith("/connections") ? "providers"
    : route.url.pathname === "/characters" ? "characters"
    : route.url.pathname === "/memory" ? "memory" : "profiles");
  let aiTabs = $derived([
    { id: "profiles", label: "Ассистенты", href: profilePath(activeProfileId) },
    { id: "providers", label: "Провайдеры", href: "/connections" },
    { id: "characters", label: "Характеры", href: "/characters" },
    { id: "memory", label: "Память", href: "/memory" },
  ]);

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
    const saved = returns.get(href);
    if (saved && saved.href !== href) return saved;
    if (activeTab === "ext") return { href: "/plugins", scrollY: 0, label: "Расширения" };
    if (activeTab === "ai") return { href: profilePath(activeProfileId), scrollY: 0, label: "Настройка ИИ" };
    return { href: "/speaker", scrollY: 0, label: "Настройки" };
  });

  async function returnBack(event) {
    if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    event.preventDefault();
    if (returning) return;
    const target = backTarget;
    const source = href;
    returning = true;
    try {
      await goto(target.href, { noScroll: true });
      await tick();
      if (href !== target.href) return;
      returns.delete(source);
      window.scrollTo({ top: target.scrollY, behavior: "instant" });
    } catch (error) {
      if (href !== source) toast(error.message, true);
    } finally {
      returning = false;
    }
  }

  beforeNavigate(({ from, to, type, complete }) => {
    if (returning || type === "popstate" || !from || !to?.route.id || from.url.origin !== to.url.origin) return;
    const origin = hrefFor(from.url), destination = hrefFor(to.url);
    if (origin === destination || tabDefs.some((t) => t.href === to.url.pathname && !to.url.hash)) return;
    const label = $preferenceDestinations.find((entry) => entry[2] === from.url.pathname + from.url.hash)?.[1]
      || tabDefs.find((tab) => tab.id === activeTab)?.label;
    const scrollY = window.scrollY;
    void complete.then(() => {
      if (href !== destination) return;
      // Keep offsets scoped to the exact destination, including query and hash.
      returns.set(destination, { href: origin, label, scrollY });
      if (returns.size > 64) returns.delete(returns.keys().next().value);
    }).catch(() => { /* navigation cancelled */ });
  });

  // SvelteKit's native same-path hash links skip beforeNavigate. Use regular
  // navigation for those links as well, so they respect drafts and undo offsets.
  onMount(() => {
    const container = viewEl;
    function navigateHash(event) {
      if (event.defaultPrevented || event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
      const link = event.target.closest?.("a[href]");
      if (!link || link.hasAttribute("download") || link.target && link.target !== "_self") return;
      const url = new URL(link.href);
      const current = route.url;
      if (url.origin !== current.origin || url.pathname !== current.pathname ||
          url.search !== current.search || !url.hash || url.hash === current.hash) return;
      event.preventDefault();
      void goto(hrefFor(url)).catch(() => { /* draft guard cancelled navigation */ });
    }
    container?.addEventListener("click", navigateHash);
    return () => container?.removeEventListener("click", navigateHash);
  });

  $effect(() => {
    const current = activeTab;
    const nav = navEl;
    const pill = nav?.querySelector(`[data-qtab="${current}"]`);
    if (!pill) return;
    const viewport = nav.getBoundingClientRect();
    const item = pill.getBoundingClientRect();
    if (item.left < viewport.left) nav.scrollLeft += item.left - viewport.left;
    if (item.right > viewport.right) nav.scrollLeft += item.right - viewport.right;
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

</script>

<div class="qview" data-qview="quasar">
  <div class="qview-inner">
    <header class="q-header">
      <a class="q-brand" href="/">
        <span>Яндекс Станция</span>
      </a>
      <div class="q-header-status">
        <AmbientStatus variant="quasar" />
        <div class={["q-status", statusMeta.cls]} role="status" title={orb?.text || statusMeta.text}>{statusMeta.text}</div>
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

    {#snippet subbar()}
      {#if showBackBar || pinnable}
        <div class="q-subbar">
          {#if showBackBar}<a class="q-btn" href={backTarget.href} onclick={returnBack}>← {backTarget.label}</a>{/if}
          {#if pinnable}<PinButton variant="quasar" href={pinnable[2]} label={pinnable[1]} />{/if}
        </div>
      {/if}
    {/snippet}

    <main bind:this={viewEl} class="q-main" id="view" data-route={navKey} tabindex="-1">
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
              <QuasarSubnav tabs={aiTabs} active={aiCategory} label="Настройка ИИ" />
              {#if aiCategory === "profiles"}
                <div class="q-chip-row" aria-label="Ассистенты">
                  {#each profiles as p (p.id)}
                    <a class="q-chip" class:active={route.url.pathname === profilePath(p.id)} href={profilePath(p.id)}>
                      {p.name}{p.active ? " · актив." : ""}
                    </a>
                  {/each}
                  <a class="q-chip" class:active={route.url.pathname === "/profiles/new"} href="/profiles/new">+ Новый</a>
                </div>
              {/if}
              {@render subbar()}
            </section>
            <div class="q-reused q-ai-fields">
              {@render children?.()}
            </div>
            {#if aiCategory === "profiles" || aiCategory === "memory"}
              <QuasarAmbientCard showFacts={aiCategory === "memory"} />
            {/if}
            {#if aiCategory === "profiles" || aiCategory === "characters"}
              <QuasarPersonaPrivate />
            {/if}
            {#if aiCategory === "providers"}
              <p class="q-muted">Свой Silero/Uniproxy TTS, классификатор маршрутов и CRUD OpenAI-совместимых провайдеров — функции старого Go-моста (нет аналога в API YaJarvis).</p>
            {/if}
          </div>
        {:else}
          <div class="q-pane-inner">
            {@render subbar()}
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

<style>
  /* Group only the short fields of the AI profile; use their existing controls
     and keep Stock, full-width prompts, groups and the outer shell unchanged. */
  .q-ai-fields :global(.sec-b > .f > input:not([type=checkbox],[type=radio],[type=range],[type=color],[type=file])),
  .q-ai-fields :global(.sec-b > .f > select) {max-width:min(100%,440px)}
  @media(min-width:861px) {
    .q-ai-fields :global(#profile-basics > .sec-b) {grid-template-columns:repeat(3,minmax(0,1fr));gap:16px}
    .q-ai-fields :global(#profile-basics > .sec-b > .f:has(#p-wake-words)) {grid-column:1/-1}
    .q-ai-fields :global(#profile-basics #p-color) {max-width:100%;flex-wrap:wrap}
  }
  @media(min-width:681px) and (max-width:860px) {
    .q-ai-fields :global(#profile-basics > .sec-b) {grid-template-columns:repeat(2,minmax(0,1fr));gap:16px}
    .q-ai-fields :global(#profile-basics > .sec-b > .f:has(#p-wake-words)),
    .q-ai-fields :global(#profile-basics > .sec-b > .f:has(#p-color)) {grid-column:1/-1}
  }
</style>
