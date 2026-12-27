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
  import { HOME_SECTIONS, SETTINGS_SECTIONS, sectionTabs } from "./subcategories.js";
  import {
    aiSectionTabs,
    backLabelForOrigin,
    extensionSectionTabs,
    hrefFor,
    isTabRoot,
    orbStatusMeta,
    resolveBackTarget,
    resolveQuasarRoute,
  } from "./navigation.js";
  import QuasarHome from "./QuasarHome.svelte";
  import QuasarExtensions from "./QuasarExtensions.svelte";
  import QuasarSettings from "./QuasarSettings.svelte";
  import QuasarPinned from "./QuasarPinned.svelte";
  import AmbientStatusLink from "./AmbientStatusLink.svelte";
  import { LITE_COLORS, quasarModel, requestModelReset, setUiView, uiView, updateModelPrefs } from "./viewMode.js";
  import "./quasar.css";

  let { logout, sidebar, orb, navigation, children } = $props();
  let profiles = $derived(sidebar?.profiles || []);
  let navKey = $derived(navigation?.nav || "home");
  let activeProfileId = $derived(
    profiles.find((p) => p.active)?.id || profiles[0]?.id || "new"
  );
  let pluginUpdatesCount = $derived($pluginUpdates.length);
  let hasPluginUpdates = $derived(pluginUpdatesCount > 0);
  let chooser = $state();
  let settingsDialog = $state();
  let settingsBtn = $state();
  let homeEditing = $state(false);
  let switching = $state(false);
  let navEl = $state();
  let viewEl = $state();
  const returns = new SvelteMap();
  let returning = false;

  let href = $derived(hrefFor(route.url));
  let pinnable = $derived(visiblePreferences($preferenceDestinations, sidebar?.training)
    .find((entry) => entry[2] === route.url.pathname + route.url.hash));

  setContext("openAssistantPicker", () => chooser?.showModal());
  setContext("homeEdit", {
    get editing() { return homeEditing; },
    set editing(v) { homeEditing = Boolean(v); },
    toggle() { homeEditing = !homeEditing; },
  });

  function openQuickFind() {
    settingsDialog?.close();
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "k", ctrlKey: true, bubbles: true }));
  }

  function openSettingsDialog() {
    if (!settingsDialog) return;
    if (!settingsDialog.open) settingsDialog.showModal();
  }

  function closeSettingsDialog() {
    settingsDialog?.close();
    settingsBtn?.focus();
  }

  let routeInfo = $derived(resolveQuasarRoute(route.url, activeProfileId));
  let activeTab = $derived(routeInfo.tab);
  let isTabHome = $derived(routeInfo.tab === "home" && routeInfo.isLanding);
  let isTabExtLanding = $derived(routeInfo.tab === "ext" && routeInfo.isLanding);
  let isTabSettingsLanding = $derived(routeInfo.tab === "settings" && routeInfo.isLanding);
  let isAiRoute = $derived(routeInfo.isAiRoute);
  let aiTabs = $derived(aiSectionTabs(activeProfileId));
  let extTabs = $derived(extensionSectionTabs(pluginUpdatesCount));
  let settingsTabs = $derived(sectionTabs("/speaker", SETTINGS_SECTIONS));
  let homeTabs = $derived(sectionTabs("/", HOME_SECTIONS));

  let statusMeta = $derived(orbStatusMeta(orb));

  let tabDefs = $derived([
    { id: "home", label: "Главная", href: "/" },
    { id: "ai", label: "Настройка ИИ", href: profilePath(activeProfileId) },
    { id: "ext", label: "Расширения", href: "/plugins", dot: hasPluginUpdates },
  ]);

  let showBackBar = $derived(routeInfo.showBackBar);
  let backTarget = $derived(resolveBackTarget(returns, href, routeInfo));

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
      const y = Number(target.scrollY) || 0;
      window.scrollTo({ top: y, behavior: "instant" });
      if (y > 0 && window.scrollY < y) {
        requestAnimationFrame(() => {
          if (href === target.href) window.scrollTo({ top: y, behavior: "instant" });
        });
      }
    } catch (error) {
      if (href !== source) toast(error.message, true);
    } finally {
      returning = false;
    }
  }

  beforeNavigate(({ from, to, type, complete }) => {
    if (returning || type === "popstate" || !from || !to?.route.id || from.url.origin !== to.url.origin) return;
    const origin = hrefFor(from.url), destination = hrefFor(to.url);
    if (origin === destination || isTabRoot(to.url, tabDefs)) return;
    const fromRoute = resolveQuasarRoute(from.url, activeProfileId);
    const label = backLabelForOrigin(from.url, fromRoute, $preferenceDestinations);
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
      if (url.origin !== current.origin) return;
      const focus = link.hasAttribute("data-q-focus");
      const samePathHash = url.pathname === current.pathname && url.search === current.search &&
        url.hash && url.hash !== current.hash;
      if (!focus && !samePathHash) return;
      event.preventDefault();
      void goto(hrefFor(url), focus ? { noScroll: true } : {}).then(async () => {
        if (!focus) return;
        await tick();
        if (href !== hrefFor(url)) return;
        const workingArea = viewEl?.querySelector(".q-subnav") || viewEl;
        workingArea?.scrollIntoView({ block: "start", behavior: "instant" });
      }).catch(() => { /* draft guard cancelled navigation */ });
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

<div class="qview" class:is-inner={!isTabHome} data-qview="quasar">
  <div class="qview-inner">
    <header class="q-header">
      <a class="q-brand" href="/">
        <span>Яндекс Станция</span>
      </a>
      <div class="q-header-status">
        <div class={["q-status", statusMeta.cls]} role="status" title={statusMeta.detail}>{statusMeta.text}</div>
        <button
          type="button"
          class="q-icon-btn-sm q-header-gear"
          class:active={activeTab === "settings"}
          bind:this={settingsBtn}
          onclick={openSettingsDialog}
          aria-haspopup="dialog"
          aria-label="Настройки"
          title="Настройки"
        >
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 0 1 0 2.83 2 2 0 0 1-2.83 0l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-2 2 2 2 0 0 1-2-2v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 0 1-2.83 0 2 2 0 0 1 0-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1-2-2 2 2 0 0 1 2-2h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 0 1 0-2.83 2 2 0 0 1 2.83 0l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 2-2 2 2 0 0 1 2 2v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 0 1 2.83 0 2 2 0 0 1 0 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 2 2 2 2 0 0 1-2 2h-.09a1.65 1.65 0 0 0-1.51 1z"/></svg>
          {#if sidebar?.updateAvailable}<span class="q-gear-dot" aria-label="Есть обновления"></span>{/if}
        </button>
      </div>
    </header>

    <section class="q-hero" aria-label="Модель устройства">
      <LiteModel />
    </section>

    <div class="q-nav-bar">
      <div class="q-nav-ambient">
        <AmbientStatus variant="quasar" />
      </div>
      <div class="q-nav-row">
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
        <span class="q-nav-divider" aria-hidden="true"></span>
        <div class="q-nav-tail">
          <QuasarPinned mode="nav" training={sidebar?.training} activeHref={href} />
          {#if isTabHome && routeInfo.section === "overview"}
            <button
              type="button"
              class="q-nav-pill q-nav-edit-btn"
              class:active={homeEditing}
              aria-expanded={homeEditing}
              aria-label={homeEditing ? "Готово" : "Настроить сетку"}
              title={homeEditing ? "Готово" : "Настроить сетку"}
              onclick={() => homeEditing = !homeEditing}
            >
              {@html icon(homeEditing ? "done" : "edit")}
            </button>
          {/if}
        </div>
      </div>
    </div>

    {#snippet subbar()}
      {#if showBackBar || pinnable}
        <div class="q-subbar">
          {#if showBackBar}<a class="q-btn" href={backTarget.href} onclick={returnBack}>← {backTarget.label}</a>{/if}
          {#if pinnable}<PinButton variant="quasar" href={pinnable[2]} label={pinnable[1]} />{/if}
        </div>
      {/if}
    {/snippet}

    <main bind:this={viewEl} class="q-main" class:settings-list={!isTabHome && activeTab !== "home" && !(route.url.pathname === "/speaker" && route.url.hash === "#alice")} id="view" data-route={navKey} tabindex="-1">
      <svelte:boundary>
        {#if isTabHome}
          <QuasarHome training={sidebar?.training} />
        {:else if isTabExtLanding}
          <QuasarExtensions {children} />
        {:else if isTabSettingsLanding}
          <QuasarSettings {sidebar} {logout} />
        {:else if activeTab === "home"}
          <div class="q-pane-inner">
            {@render subbar()}
            <div class="q-reused">
              {@render children?.()}
            </div>
          </div>
        {:else if isAiRoute}
          <div class="q-pane-inner q-inner-columns">
            <QuasarSubnav tabs={aiTabs} active={routeInfo.section} vertical label="Настройка ИИ" />
            <div class="q-inner-content">
              {@render subbar()}
              <div class="q-reused">
                {@render children?.()}
              </div>
              {#if routeInfo.section !== "providers"}<AmbientStatusLink />{/if}
            </div>
          </div>
        {:else}
          <div class="q-pane-inner q-inner-columns">
            {#if activeTab === "settings"}
              <QuasarSubnav tabs={settingsTabs} active={routeInfo.section} vertical label="Настройки: разделы" />
            {:else if activeTab === "ext"}
              <QuasarSubnav tabs={extTabs} active={routeInfo.section} vertical label="Расширения: разделы" />
            {/if}
            <div class="q-inner-content">
              {@render subbar()}
              <div class="q-reused">
                {@render children?.()}
              </div>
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

  <dialog
    class="q-settings-dialog"
    bind:this={settingsDialog}
    aria-labelledby="q-settings-dlg-title"
    onclick={(e) => { if (e.target === settingsDialog) closeSettingsDialog(); }}
    onclose={() => settingsBtn?.focus()}
  >
    <div class="q-sd-inner">
      <div class="q-sd-head">
        <h2 id="q-settings-dlg-title">Настройки панели</h2>
        <button type="button" class="q-icon-btn-sm" aria-label="Закрыть" onclick={closeSettingsDialog}>{@html icon("x")}</button>
      </div>
      <div class="q-sd-body">
        <div class="q-sd-group">
          <span class="q-sd-label">Оформление</span>
          <div class="q-segmented q-sd-seg" role="group" aria-label="Выбор вида панели">
            <button type="button" class:active={$uiView === "stock"} onclick={() => setUiView("stock")}>Штатный вид</button>
            <button type="button" class:active={$uiView === "quasar"} onclick={() => setUiView("quasar")}>Quasar Bridge</button>
          </div>
        </div>
        <div class="q-sd-group">
          <span class="q-sd-label">3D-модель</span>
          <div class="q-chip-row" role="group" aria-label="Цвет корпуса">
            {#each LITE_COLORS as c (c.id)}
              <button
                type="button"
                class="q-chip q-pill-btn"
                class:active={$quasarModel.color === c.id}
                onclick={() => updateModelPrefs({ color: c.id })}
              >
                <span class={"q-swatch q-swatch-" + c.id} aria-hidden="true"></span>
                <span>{c.label}</span>
              </button>
            {/each}
          </div>
          <div class="q-sd-actions">
            <button type="button" class="q-pill-btn" aria-pressed={$quasarModel.autoRotate} onclick={() => updateModelPrefs({ autoRotate: !$quasarModel.autoRotate })}>
              {$quasarModel.autoRotate ? "Стоп вращение" : "Автовращение"}
            </button>
            <button type="button" class="q-pill-btn" aria-pressed={$quasarModel.fallbackOnly} onclick={() => updateModelPrefs({ fallbackOnly: !$quasarModel.fallbackOnly })}>
              {$quasarModel.fallbackOnly ? "Включить 3D" : "Статичная схема"}
            </button>
            <button type="button" class="q-pill-btn" onclick={requestModelReset}>Сбросить ракурс</button>
          </div>
        </div>
        <div class="q-sd-group">
          <div class="q-sd-links">
            <button type="button" class="q-pill-btn" onclick={openQuickFind}>{@html icon("search")} <span>Поиск</span></button>
            <a class="q-pill-btn" href="/speaker" onclick={closeSettingsDialog}>{@html icon("tune")} <span>Все настройки</span>{#if sidebar?.updateAvailable}<span class="q-sd-dot" aria-label="Есть обновления"></span>{/if}</a>
            <button type="button" class="q-pill-btn q-pill-danger" onclick={() => { closeSettingsDialog(); logout?.(); }}>{@html icon("x")} <span>Выйти</span></button>
          </div>
        </div>
      </div>
    </div>
  </dialog>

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
