<script>
  import { beforeNavigate, goto } from "$app/navigation";
  import { page as route } from "$app/state";

  import { scrollThumb } from "#helpers/scrollThumb.js";
  import AmbientStatus from "./AmbientStatus.svelte";
  import PinButton from "./PinButton.svelte";
  import HouseCall from "./HouseCall.svelte";
  import QuickFind from "./QuickFind.svelte";
  import { onMount, setContext, tick, untrack } from "svelte";
  import { act, api, icon, observePills, tip, toast } from "#helpers/core.js";
  import { reload } from "#state/panelState.js";
  import { subscribeMusic } from "#state/player.js";
  import { closeWizard, wizardRequest } from "#state/wizard.js";
  import { openProfileBeforeActivation, profilePath } from "#helpers/paths.js";
  import Gate from "#components/Shell/Gate/Gate.svelte";
  import { hrefFor, hrefForPanelView, isQuasarSettingsOverlayUrl } from "#components/QuasarView/navigation.js";
  import { applyInitialViewFromUrl, setUiView, uiView } from "#components/QuasarView/viewMode.js";
  import MenuEditor from "./MenuEditor.svelte";

  let { access, login, logout, sidebar, orb, navigation, children } = $props();
  let active = $derived(access.status === "active");
  let QuasarShell = $state.raw(null);
  let quasarError = $state("");
  let useQuasar = $derived(active && $uiView === "quasar");

  $effect(() => {
    if (!useQuasar || QuasarShell) return;
    let cancelled = false;
    quasarError = "";
    void import("#components/QuasarView/QuasarShell.svelte").then(({ default: component }) => {
      if (!cancelled) QuasarShell = component;
    }).catch((error) => {
      if (!cancelled) {
        quasarError = error?.message || "Не удалось загрузить вид Quasar";
        toast("Ошибка загрузки Quasar — возвращаю штатный вид", true);
        setUiView("stock", { force: true });
      }
    });
    return () => { cancelled = true; };
  });
  let profiles = $derived(sidebar?.profiles || []);
  let page = $derived(navigation?.nav || "home");
  import { matches, preferenceDestinations, settingFor, visiblePreferences } from "#helpers/preferences.js";
  import { reveal } from "#helpers/reveal.js";
  import { findSettings } from "#helpers/settingsIndex.js";
  import { pinnedSections, pinnedStockHref, loadPinnedSections } from "#state/pinnedSections.js";
  import { arrangeMenu } from "#helpers/settingsMenu.js";
  import { plCatalog, plLoad, pluginUpdates, resetPluginInventory } from "#state/plugins.js";
  let destinations = $derived(visiblePreferences($preferenceDestinations, sidebar?.training));
  let hasPluginUpdates = $derived($pluginUpdates.length > 0);
  let pluginsLoaded = false;
  $effect(() => {
    if (active && !pluginsLoaded) {
      pluginsLoaded = true;
      void plLoad().then((data) => {
        if (!pluginsLoaded) return;
        void plCatalog(false);
        if ((data?.installed || []).some((p) => !p.official)) {
          void plCatalog(false, "community");
        }
      });
    } else if (!active && pluginsLoaded) {
      pluginsLoaded = false;
      resetPluginInventory();
    }
  });

  let desktop=$state(false), filter=$state(""), filterInput=$state(null), previous=$state("/"), backdrop=$state(), panel=$state();
  let current=$derived(settingFor(route.url));
  let index=$derived(active && !desktop && route.url.pathname==="/speaker" && !route.url.hash);
  let selected=$derived(index ? "" : current?.[2]);
  const pinKey="yajarvis.nav.pinned";
  const pinPosKey="yajarvis.nav.pinPos";
  let pins=$state([]);
  let pinPos=$state("top");
  function togglePin(url){
    pins=pins.includes(url)?pins.filter(p=>p!==url):[...pins,url];
    try {localStorage.setItem(pinKey,JSON.stringify(pins))}
    catch {toast("Браузер не сохранил меню",true)}
  }
  function setPinPos(next){
    pinPos=next==="bottom"?"bottom":"top";
    try {localStorage.setItem(pinPosKey,pinPos)}
    catch {toast("Браузер не сохранил меню",true)}
  }
  const pinHref=url=>pinnedStockHref(url);
  let pinnedView=$derived(desktop && route.url.searchParams.has("pin"));
  let pinnedHere=$derived(pinnedView ? current?.[2] : "");
  let quasarOverlayFamily = $derived(useQuasar && isQuasarSettingsOverlayUrl(route.url));
  let viewportReady = $state(false);
  let quasarOverlayMode = $state(null);
  let quasarSettingsFrame = $state();
  let mobileSections = $state(false);
  let mobileSectionsButton = $state();
  let quasarBackScroll = 0;
  let quasarBackLink = "";
  let isQuasarSettingsOverlay = $derived(quasarOverlayFamily && quasarOverlayMode === true);
  // Moving the {children} snippet from the inline frame to the dialog remounts
  // form controls. Pick a presentation on entry; resize changes CSS, not owner.
  $effect.pre(() => {
    if (!viewportReady || !quasarOverlayFamily) {
      quasarOverlayMode = null;
    } else if (untrack(() => quasarOverlayMode) === null) {
      quasarOverlayMode = untrack(() => desktop);
    }
  });
  let modal=$derived((!useQuasar && active && desktop && !!current && !pinnedView) || isQuasarSettingsOverlay);
  let fadedPage=$derived(!desktop || modal || page==="home" || page==="player" ? "" : pinnedHere || page);
  let editingMenu=$state(false);
  let menuEntries=$derived(destinations.filter(d=>sidebar?.training||d[2]!=="/training"));
  let menu=$derived(arrangeMenu(menuEntries,sidebar?.menu));
  let groups=$derived(menu.map(({key,title,items})=>({key,title,
    links:items.filter(({entry:[group,label,,,keys],hidden})=>filter.trim()?matches(filter,group,title,label,keys):!hidden).map(item=>item.entry)}))
    .filter(group=>group.links.length));
  let hiddenCount=$derived(menu.reduce((sum,group)=>sum+group.items.filter(item=>item.hidden).length,0));
  let links=$derived(destinations.filter(([group,label,,,keys]) => matches(filter,group,label,keys)));
  let showQuasarSettingsLink = $derived(useQuasar && matches(filter, "Настройки Quasar", "вид оформление 3D фон приватность"));
  let lastEdited=$state("");
  $effect(()=>{if(page.startsWith("p:")&&page!=="p:new")lastEdited=page.slice(2)});
  let assistant=$derived(profiles.find(p=>p.id===lastEdited)||profiles.find(p=>p.active)||profiles[0]);
  let found=$derived(findSettings(filter,assistant&&profilePath(assistant.id)));
  onMount(()=>{
    applyInitialViewFromUrl();
    loadPinnedSections();
    try {
      const saved=JSON.parse(localStorage.getItem(pinKey)||"[]");
      if(Array.isArray(saved))pins=[...new Set(saved.filter(p=>typeof p==="string"))];
      if(localStorage.getItem(pinPosKey)==="bottom")pinPos="bottom";
    }catch{}
    const mq=matchMedia("(min-width:861px)");
    const refresh=()=>desktop=mq.matches;
    refresh();viewportReady=true;mq.addEventListener("change",refresh);
    return ()=>mq.removeEventListener("change",refresh);
  });
  let previousUiMode;
  $effect(() => {
    // On initial load applyInitialViewFromUrl runs before viewportReady.
    if (!viewportReady) return;
    const mode = $uiView;
    const switching = previousUiMode !== undefined && previousUiMode !== mode;
    previousUiMode = mode;
    const currentHref = hrefFor(route.url);
    const canonical = hrefForPanelView(route.url, mode, switching);
    if (canonical === currentHref) return;
    void tick().then(() => {
      if ($uiView !== mode || hrefFor(route.url) !== currentHref) return;
      return goto(canonical, { replaceState: true });
    }).catch(() => { /* preserve a draft if the navigation guard cancels */ });
  });
  beforeNavigate(({from,to})=>{
    if(!to||!from)return;
    if(useQuasar) {
      if(isQuasarSettingsOverlayUrl(from.url)||!isQuasarSettingsOverlayUrl(to.url))return;
      previous=from.url.pathname+from.url.search+from.url.hash;
      quasarBackScroll=window.scrollY;
      quasarBackLink=to.url.pathname+to.url.search+to.url.hash;
      return;
    }
    if(!desktop)return;
    if(settingFor(from.url)&&!from.url.searchParams.has("pin")||!settingFor(to.url)||to.url.searchParams.has("pin"))return;
    previous=from.url.pathname+from.url.search+from.url.hash;
    // Keep an inert visual copy of the page under the modal. Never clone form values.
    const view=document.getElementById("view");
    if(view && backdrop){
      const copy=document.createElement("div");
      copy.className=view.className;
      copy.dataset.route=view.dataset.route;
      for(const node of view.children)copy.append(node.cloneNode(true));
      copy.querySelectorAll("input,textarea,select,dialog,script,iframe").forEach(el=>el.remove());
      copy.querySelectorAll("[id]").forEach(el=>el.removeAttribute("id"));
      copy.removeAttribute("id");copy.style.marginTop=(-scrollY)+"px";
      backdrop.replaceChildren(copy);
    }
  });
  let prevSelected = "";
  $effect(()=>{
    const nextSelected = selected || "";
    if(!modal) backdrop?.replaceChildren();
    if(!current) {filter="";editingMenu=false}
    if(nextSelected && nextSelected !== prevSelected){
      if(!useQuasar && (modal || pinnedView) && panel) panel.scrollTop=0;
      if(!useQuasar && modal && panel){
        panel.focus({preventScroll:true});
        document.querySelector(".preferences .chosen")?.scrollIntoView({block:"nearest"});
      }
    }
    prevSelected = nextSelected;
  });
  $effect(() => {
    // Includes hash-only destinations and directly opened dialogs. A resize is
    // deliberately not a dependency, so text selection/caret are left alone.
    route.url;
    const target = isQuasarSettingsOverlay && panel;
    mobileSections = false;
    if (!target) return;
    target.scrollTop = 0;
    target.focus({preventScroll:true});
  });
  async function closeSettings(){
    if (!isQuasarSettingsOverlay) {
      void goto(previous,{replaceState:true,keepFocus:false});
      return;
    }
    const target=previous, trigger=quasarBackLink, offset=quasarBackScroll;
    try {
      await goto(target,{replaceState:true,keepFocus:false,noScroll:true});
      await tick();
      if (isQuasarSettingsOverlay) return;
      window.scrollTo({top:offset,behavior:"instant"});
      const view=document.getElementById("view");
      const source=Array.from(document.querySelectorAll(".qview a[href]")).find((a)=>
        a.getAttribute("href")===trigger && a.getClientRects().length);
      (source || view)?.focus({preventScroll:true});
    } catch { /* an unsaved-draft guard can cancel the close */ }
  }
  function keydown(event){
    if(document.querySelector("dialog[open]")||event.defaultPrevented)return;
    if(event.key==="Tab" && isQuasarSettingsOverlay && quasarSettingsFrame){
      const controls=Array.from(quasarSettingsFrame.querySelectorAll(
        'a[href],button,input:not([type="hidden"]),select,textarea,[tabindex]'
      )).filter((el)=>el.tabIndex>=0 && !el.matches(":disabled") && el.getClientRects().length);
      if(!controls.length)return;
      const current=document.activeElement, first=controls[0], last=controls.at(-1);
      const outside=!quasarSettingsFrame.contains(current);
      if(outside||(event.shiftKey ? current===first : current===last)){
        event.preventDefault();
        (event.shiftKey ? last : first).focus();
      }
      return;
    }
    if(event.key!=="Escape")return;
    if($wizardRequest){event.preventDefault();closeWizard();return;}
    if(isQuasarSettingsOverlay && !desktop && mobileSections){
      event.preventDefault();
      mobileSections=false;
      mobileSectionsButton?.focus();
      return;
    }
    if(modal)void closeSettings();
  }
  let dockHidden = $state(false);
  let dragged = $state("");
  let playing = $state(false);
  let chooser = $state();
  let switching = $state(false);
  setContext("openAssistantPicker", () => chooser.showModal());

  $effect(() => {
    void page;
    void route.url.pathname;
    void route.url.hash;
    dockHidden = false;
  });

  onMount(() => {
    const sc = { target: null, last: 0, anchor: 0, dir: 0 };
    const handleScroll = (target, rawPos, maxScroll) => {
      if (desktop) { dockHidden = false; return; }
      if (maxScroll < 120) return;
      const pos = Math.max(0, Math.min(rawPos, maxScroll));
      if (sc.target !== target) {
        sc.target = target;
        sc.last = pos;
        sc.anchor = pos;
        sc.dir = 0;
        return;
      }
      const step = pos - sc.last;
      if (Math.abs(step) < 1) return;
      const dir = step > 0 ? 1 : -1;
      if (dir !== sc.dir) {
        sc.dir = dir;
        sc.anchor = sc.last;
      }
      sc.last = pos;
      const travel = pos - sc.anchor;
      if (pos <= 36) dockHidden = false;
      else if (travel >= 48 && pos > 72) dockHidden = true;
      else if (travel <= -20) dockHidden = false;
    };
    const onWinScroll = () => {
      const doc = document.documentElement;
      handleScroll(window, scrollY, doc.scrollHeight - innerHeight);
    };
    const onAnyScroll = (event) => {
      const el = event.target;
      if (el === document || el === document.documentElement) {
        onWinScroll();
        return;
      }
      if (!(el instanceof HTMLElement)) return;
      const max = el.scrollHeight - el.clientHeight;
      if (el !== panel && (el.clientHeight < innerHeight * 0.4 || max < 120)) return;
      handleScroll(el, el.scrollTop, max);
    };
    addEventListener("scroll", onWinScroll, { passive: true });
    document.addEventListener("scroll", onAnyScroll, { passive: true, capture: true });
    return () => {
      removeEventListener("scroll", onWinScroll);
      document.removeEventListener("scroll", onAnyScroll, { capture: true });
    };
  });

  async function activate(id) {
    if (switching) return;
    switching = true;
    try {
      if (!await openProfileBeforeActivation(id, () => page.startsWith("p:") ? route.params.id : undefined, goto)) return;
      await api("POST", "/api/active", { id });
      await reload();
      lastEdited=id;
      chooser.close();
      toast("Ассистент по умолчанию — «" + profiles.find(p=>p.id === id)?.name + "»");
    } catch (e) { toast(e.message, true); }
    finally { switching = false; }
  }

  onMount(() => subscribeMusic((state) => { playing = !!state?.playing && !state.paused; }));

  function startDrag(event, id) {
    dragged = id;
    event.dataTransfer.setData("text/plain", id);
  }

  async function reorder(event, to) {
    event.preventDefault();
    const from = event.dataTransfer.getData("text/plain");
    const ids = profiles.map((profile) => profile.id);
    if (!ids.includes(from) || from === to) return;
    ids.splice(ids.indexOf(from), 1);
    ids.splice(ids.indexOf(to), 0, from);
    await act(null, async () => {
      await api("POST", "/api/profiles/order", { ids });
      await reload();
    });
  }
</script>

<svelte:window onkeydown={keydown} />

{#snippet preferences(quasarOverlay = false)}
    <nav id={quasarOverlay ? "q-overlay-sections" : undefined} class="preferences" aria-label="Разделы настроек">
      <label class="pref-search">{@html icon("search")}<input type="search" placeholder="Найти настройку" aria-label="Поиск раздела" bind:value={filter}/></label>
      {#if showQuasarSettingsLink}
        <div class="pref-row"><a href="/speaker">{@html icon("tune")}<span class="pref-t">Вид Quasar и приватность</span></a></div>
      {/if}
      {#each links as [group,title,url,glyph,,hasUpdate],i}
        {#if !i || group!==links[i-1][0]}<h3>{group}</h3>{/if}
        <div class="pref-row" class:chosen={selected===url}>
          <a href={url} class:on={selected===url} aria-current={selected===url?"page":undefined} title={title}>{@html icon(glyph)}<span class="pref-t">{title}</span>{#if (url === "/plugins" && hasPluginUpdates) || (url === "/security#updates" && sidebar?.updateAvailable) || hasUpdate}<span class="dot"></span>{/if}</a>
          {#if desktop}
            <PinButton href={url} label={title} />
          {:else}{@html icon("right")}{/if}
        </div>
      {:else}{#if !found.length && !showQuasarSettingsLink}<p>Ничего не найдено</p>{/if}{/each}
      {#if found.length}
        <h3>Отдельные настройки</h3>
        {#each found as item (item.url + item.label)}
          <div class="pref-row"><a href={item.url} title={item.label+" — "+item.section} onclick={()=>reveal(item.url,item.label,item.tab)}>{@html icon("tune")}<span class="pref-t">{item.label}</span></a></div>
        {/each}
      {/if}
      {#if useQuasar}
        <div class="pref-quasar-foot">
          <button type="button" class="btn sm" onclick={() => setUiView("stock")}>Штатный вид</button>
          <button type="button" class="btn sm" onclick={() => { closeSettings(); logout?.(); }}>Выйти</button>
        </div>
      {/if}
    </nav>
{/snippet}
<Gate {access} {login} />
{#if useQuasar && QuasarShell}
  <div inert={isQuasarSettingsOverlay} class:q-bg-inert={isQuasarSettingsOverlay}>
    <QuasarShell {logout} {sidebar} {orb} {navigation} {children} suppressContent={isQuasarSettingsOverlay} />
  </div>
  {#if isQuasarSettingsOverlay}
    <button class="dim-settings q-dim-settings" tabindex="-1" aria-label="Закрыть настройки" onclick={closeSettings}></button>
    <div class="settings-frame overlay q-settings-overlay" class:mobile-sections-open={mobileSections}
      bind:this={quasarSettingsFrame} role="dialog" aria-modal="true" aria-label="Настройки">
      {@render preferences(true)}
      <header class="preferences-head"><span>Настройки</span>{@html icon("right")}<b>{current?.[0] || "Система"}</b>
        <button type="button" class="q-btn q-overlay-sections-toggle" aria-expanded={mobileSections}
          aria-controls="q-overlay-sections" bind:this={mobileSectionsButton}
          onclick={() => mobileSections=!mobileSections}>Разделы</button>
        <button type="button" class="ib" aria-label="Закрыть" onclick={closeSettings}>{@html icon("x")}</button>
      </header>
      <main class="view settings-list" data-route={page} id="view" tabindex="-1" use:observePills bind:this={panel}>
        {#if active}<AmbientStatus variant="quasar" />{/if}
        {@render children?.()}
      </main>
    </div>
  {/if}
  {#if active}<QuickFind {profiles} training={sidebar?.training}/>{/if}
  {#if active}<HouseCall />{/if}
{:else}
{#if quasarError}
  <div class="offline" role="alert">
    {quasarError}
    <button type="button" class="btn sm" onclick={() => { quasarError = ""; setUiView("stock", { force: true }); }}>Штатный вид</button>
  </div>
{/if}
<div id="app" class="app" class:hidden={!active}>
  <aside inert={modal} class="side" id="side">
    <a class="brand" href="/"><span class="orb" id="orb" data-s={orb.state} role="img" aria-label={orb.text} title={orb.text}><i></i></span><span class="brand-t"><b>YaJarvis</b><small id="ver">v{sidebar?.version ?? "…"}</small></span></a>
    {#snippet pinnedLinks()}
      {#each pins as url (url)}
        {@const entry=destinations.find(d=>d[2]===url)}
        {#if entry && (url!=="/training"||sidebar?.training)}
          <a href={pinHref(url)} class="pinned-setting" class:on={pinnedHere===url} aria-current={pinnedHere===url?"page":undefined}>{@html icon(entry[3])}{entry[1]}{#if (url === "/plugins" && hasPluginUpdates) || (url === "/security#updates" && sidebar?.updateAvailable) || Boolean(entry[5])}<span class="dot"></span>{/if}</a>
        {/if}
      {/each}
    {/snippet}
    <nav class="nav" id="nav">
      <a href="/" data-page="home" class:on={page === "home"}>{@html icon("grid")}Главная</a>
      <a href="/player" data-page="player" class:on={page === "player"}>{@html icon("music")}Плеер<span class="nav-eq" class:hidden={!playing} id="nav-eq"><i></i><i></i><i></i></span></a>
      <a href="/home-assistant" data-page="home-assistant" class:on={page === "home-assistant"}>{@html icon("home")}Умный дом</a>
      {#if desktop && pinPos !== "bottom"}{@render pinnedLinks()}{/if}
      <div class="nav-group">Ассистенты {@html tip("По умолчанию ассистент отвечает в чате и по кнопке «Поговорить». У каждого профиля могут быть свои слова активации.")}</div>
      <div id="profiles" class="profiles">
        {#each profiles as profile (profile.id)}
          <a href={profilePath(profile.id)} class="prof" class:on={page === "p:" + profile.id} class:drag={dragged === profile.id}
            draggable="true" data-id={profile.id}
            ondragstart={(event) => startDrag(event, profile.id)} ondragend={() => { dragged = ""; }}
            ondragover={(event) => event.preventDefault()} ondrop={(event) => reorder(event, profile.id)}>
            <span class={"av c" + profile.color}>{profile.initial}</span>
            <div class="meta"><div class="n">{profile.name}</div><div class="s">{profile.detail}</div></div>
          </a>
        {/each}
      </div>
      <a href={profilePath("new")} class="navbtn" id="add-profile">{@html icon("plus")}Новый ассистент</a>
      {#if desktop && pinPos === "bottom"}{@render pinnedLinks()}{/if}
      <div class="nav-sep"></div>
      <a class="open-preferences" href="/speaker#audio" class:on={modal} data-page="settings">{@html icon("tune")}Настройки{#if sidebar?.updateAvailable || hasPluginUpdates}<span class="dot"></span>{/if}</a>

    </nav>
    <div class="spacer"></div>
    <button class="navbtn" id="logout" type="button" onclick={logout}>{@html icon("logout")}Выйти</button>
  </aside>
  {#if active}<QuickFind {profiles} training={sidebar?.training}/>{/if}
  <nav class={["phone-dock", { "dock-hidden": dockHidden }]} aria-label="Быстрый доступ">
    <a href="/" class:on={page==="home"}>{@html icon("grid")}Главная</a>
    <a href="/player" class:on={page==="player"}>{@html icon("music")}Плеер</a>
    <a href="/home-assistant" aria-label="Умный дом" class:on={page==="home-assistant"}>{@html icon("home")}Дом</a>
    <a href="/speaker" class:on={!!current}>{@html icon("tune")}Настройки{#if sidebar?.updateAvailable || hasPluginUpdates}<span class="dot" role="img" aria-label="Есть обновление"></span>{/if}</a>
    <a id="assistant-picker" href={profilePath(assistant?.id||"new")} class:on={page.startsWith("p:")}>{@html icon("mic")}Ассистент</a>
  </nav>
  <dialog class="assistant-sheet" bind:this={chooser} aria-labelledby="who-title">
    <div class="sheet-head"><h2 id="who-title">Ассистент по умолчанию</h2>
      <button aria-label="Закрыть" onclick={()=>chooser.close()}>{@html icon("x")}</button>
    </div>
    {#each profiles as p (p.id)}
      <div class="sheet-profile">
        <button class="choose" aria-pressed={p.active} disabled={switching} onclick={()=>{if(!p.active)return activate(p.id);chooser.close();if(page.startsWith("p:"))void goto(profilePath(p.id))}}>
          <span class={"av c"+p.color}>{p.initial}</span>
          <span><b>{p.name}</b><small>{p.detail}</small></span>
          {#if p.active}<span class="selected">✓</span>{/if}
        </button>
        <a aria-label={"Настроить "+p.name} href={profilePath(p.id)} onclick={()=>chooser.close()}>{@html icon("tune")}</a>
      </div>
    {/each}
    <a class="create" href={profilePath("new")} onclick={()=>chooser.close()}>{@html icon("plus")}Новый ассистент</a>
  </dialog>
  <div class="underlay" bind:this={backdrop} hidden={!modal} inert></div>
  {#if modal}
    <button class="dim-settings" tabindex="-1" aria-label="Закрыть настройки" onclick={closeSettings}></button>
  {/if}
  {#snippet preferences()}
      <nav class="preferences" aria-label="Разделы настроек">
        {#if editingMenu}
          <MenuEditor entries={menuEntries} menu={sidebar?.menu} {desktop} {pinPos} onPinPos={setPinPos} onDone={()=>editingMenu=false}/>
        {:else}
        <label class="pref-search">{@html icon("search")}<input type="search" placeholder="Найти настройку" aria-label="Поиск раздела" bind:value={filter} bind:this={filterInput}/>{#if filter}<button type="button" class="pref-clear" aria-label="Очистить поиск" title="Очистить поиск" onclick={()=>{filter="";filterInput?.focus()}}>{@html icon("x")}</button>{/if}</label>
        {#each groups as group (group.key)}
          <h3>{group.title}</h3>
          {#each group.links as [,title,url,glyph,,hasUpdate] (url)}
          <div class="pref-row" class:chosen={selected===url}>
            <a href={url} class:on={selected===url} aria-current={selected===url?"page":undefined} title={title}>{@html icon(glyph)}<span class="pref-t">{title}</span>{#if (url === "/plugins" && hasPluginUpdates) || (url === "/security#updates" && sidebar?.updateAvailable) || hasUpdate}<span class="dot"></span>{/if}</a>
            {#if desktop}
            <button type="button" class="pin-section" aria-pressed={pins.includes(url)}
              aria-label={(pins.includes(url)?"Убрать из меню — ":"Добавить в меню — ")+title}
              title={pins.includes(url)?"Убрать из левого меню":"Добавить в левое меню"} onclick={()=>togglePin(url)}>
              {@html icon("pin")}
            </button>
            {:else}{@html icon("right")}{/if}
          </div>
          {/each}
        {:else}{#if !found.length}<p>Ничего не найдено</p>{/if}{/each}
        {#if found.length}
          <h3>Отдельные настройки</h3>
          {#each found as item (item.url + item.label)}
            <div class="pref-row"><a href={item.url} title={item.label+" — "+item.section} onclick={()=>reveal(item.url,item.label,item.tab)}>{@html icon("tune")}<span class="pref-t">{item.label}</span></a></div>
          {/each}
        {/if}
        {#if !filter.trim()}
          {#if desktop && pins.length}
            <div class="pin-pos">
              <span>Закреплённые в меню</span>
              <div class="seg" role="group" aria-label="Место закреплённых разделов в левом меню">
                <button type="button" class:on={pinPos!=="bottom"} aria-pressed={pinPos!=="bottom"} onclick={()=>setPinPos("top")}>Под «Умным домом»</button>
                <button type="button" class:on={pinPos==="bottom"} aria-pressed={pinPos==="bottom"} onclick={()=>setPinPos("bottom")}>Под «Ассистентами»</button>
              </div>
            </div>
          {/if}
          <button type="button" class="menu-edit" onclick={()=>editingMenu=true}>{@html icon("edit")}Настроить меню{#if hiddenCount}<small>скрыто {hiddenCount}</small>{/if}</button>
        {/if}
        {/if}
      </nav>
  {/snippet}
  <div class="settings-frame" class:overlay={modal} role={modal?"dialog":undefined} aria-modal={modal||undefined} aria-label={modal?"Настройки":undefined}>
    {#if modal}
      {@render preferences()}
      <header class="preferences-head"><span>Настройки</span>{@html icon("right")}<b>{current[0]}</b>
        <button type="button" class="ib" aria-label="Закрыть" onclick={closeSettings}>{@html icon("x")}</button>
      </header>
    {/if}
    <main class:settings-list={!!current || page.startsWith("p:")} class:pinned-page={pinnedView && !!current} data-route={page.startsWith("people:") ? "people" : page} id="view" tabindex="-1" class="view"
      aria-label={pinnedHere ? current[1] : undefined}
      use:scrollThumb={fadedPage}
      use:observePills bind:this={panel}>
      {#if active}<AmbientStatus />{/if}
      {#if index}
        <header class="ph"><h1>Настройки</h1></header>
        {@render preferences()}
        <footer class="phone-foot">
          <button class="btn ghost" id="phone-logout" type="button" onclick={logout}>Выйти из панели</button>
          <small>YaJarvis v{sidebar?.version ?? "…"}</small>
        </footer>
      {:else}
        {#if current && !desktop}<a class="pref-back" href="/speaker">{@html icon("right")}Все настройки</a>{/if}
        {@render children?.()}
      {/if}
    </main>
  </div>
  {#if active}<HouseCall />{/if}
</div>
{/if}
<div id="toast" class="toast" role="status" popover="manual"></div>

<style>
  .phone-dock, .q-settings-overlay .q-overlay-sections-toggle {display:none}
  @media(max-width:860px) {
    :global(body:has(.q-settings-overlay)) {overflow:hidden}
    .q-dim-settings {position:fixed;inset:0;border:0}
    .settings-frame.overlay.q-settings-overlay {
      position:fixed;inset:8px;
      display:grid;grid-template-columns:minmax(0,1fr);grid-template-rows:auto auto minmax(0,1fr);
      overflow:hidden;border:1px solid var(--q-border-strong);
    }
    .q-settings-overlay .preferences-head {
      grid-column:1;grid-row:1;min-width:0;min-height:56px;padding:4px 8px;gap:8px;
    }
    .q-settings-overlay .preferences-head > span,
    .q-settings-overlay .preferences-head > :global(.ic) {display:none}
    .q-settings-overlay .preferences-head b {flex:1;min-width:0;overflow-wrap:anywhere}
    .q-settings-overlay .preferences-head .ib {margin:0;flex:none;min-width:44px;min-height:44px}
    .q-settings-overlay .q-overlay-sections-toggle {
      display:inline-flex;align-items:center;justify-content:center;flex:none;
      min-height:44px;padding:6px var(--q-ctl-pad,12px);
      border:1px solid var(--q-border-strong);border-radius:var(--q-radius-ctl);
      background:var(--q-btn-bg);color:var(--q-text);
      font:500 var(--q-control-font,14px)/20px var(--q-sans);cursor:pointer;
    }
    .q-settings-overlay .q-overlay-sections-toggle:hover {background:var(--q-btn-hover)}
    .q-settings-overlay .q-overlay-sections-toggle[aria-expanded=true] {
      background:var(--q-selected-bg);color:var(--q-selected-fg);
    }
    .q-settings-overlay :global(.preferences) {
      display:none;grid-column:1;grid-row:2;max-height:min(38dvh,320px);
      border-right:0;border-bottom:1px solid var(--q-border);
    }
    .q-settings-overlay.mobile-sections-open :global(.preferences) {display:block}
    .q-settings-overlay > .view {
      grid-column:1;grid-row:3;min-width:0;min-height:0;
      max-height:none;width:100%;margin:0;padding:12px 14px max(16px,env(safe-area-inset-bottom));
      overflow:auto;overscroll-behavior:contain;
    }
  }
  .pref-quasar-foot {display:flex;gap:6px;padding:12px 6px 4px;margin-top:12px;border-top:1px solid var(--soft-line)}
  .pref-quasar-foot .btn {flex:1;justify-content:center;font-size:12px;min-height:32px;border-radius:999px}
  .phone-foot {display:flex;align-items:center;justify-content:space-between;gap:12px;margin-top:28px;color:var(--fg3);font-size:13px}
  .phone-foot .btn {min-height:44px;margin-left:-12px}
  :global(.preferences .pref-row .dot) {width:7px;height:7px;border-radius:50%;background:var(--acc);margin-left:auto;box-shadow:0 0 0 3px var(--acc-soft);flex:none}
  .pin-pos {display:grid;gap:6px;margin:14px 10px 0;padding-top:12px;border-top:1px solid var(--soft-line)}
  .pin-pos > span {font-size:12px;font-weight:600;color:var(--fg2)}
  .pin-pos .seg {display:grid;grid-template-columns:1fr;gap:2px;width:100%;padding:3px}
  .pin-pos .seg button {width:100%;min-height:28px;padding:4px 8px;font-size:12px;text-align:left;justify-content:flex-start}
  @media(max-width:860px) {
    .phone-dock {position:fixed;z-index:45;bottom:max(10px,env(safe-area-inset-bottom));left:max(10px,env(safe-area-inset-left));right:max(10px,env(safe-area-inset-right));max-width:510px;margin:auto;border-radius:21px;display:grid;grid-auto-flow:column;grid-auto-columns:minmax(0,1fr);background:color-mix(in srgb,var(--card) 82%,transparent);-webkit-backdrop-filter:blur(22px) saturate(165%);backdrop-filter:blur(22px) saturate(165%);border:1px solid var(--soft-line);box-shadow:0 8px 26px #0003;padding:4px;transition:transform .22s ease,opacity .2s ease}
    .phone-dock.dock-hidden {transform:translateY(calc(100% + 28px));opacity:0;pointer-events:none}
    .phone-dock a,.phone-dock button {min-width:0;display:flex;flex-direction:column;gap:4px;justify-content:center;align-items:center;border-radius:16px;min-height:54px;background:transparent;border:none;text-decoration:none;color:var(--fg2);font:650 clamp(9px,2.7vw,12px)/1.3 var(--sans);padding:0}
    .phone-dock :global(.ic) {width:22px;height:22px}
    .phone-dock a {position:relative}
    .phone-dock .dot {position:absolute;top:7px;left:calc(50% + 9px);width:7px;height:7px;border-radius:50%;background:var(--acc)}
    .phone-dock .on {color:var(--acc-ink);background:var(--acc-soft)}
    .phone-dock :is(a,button):active {background:var(--raise);border-radius:14px}
  }
  @supports not ((backdrop-filter:blur(1px)) or (-webkit-backdrop-filter:blur(1px))) {
    .phone-dock {background:var(--card)}
  }
  .assistant-sheet {width:min(460px,calc(100% - 20px));max-width:none;max-height:80dvh;margin:auto auto max(10px,env(safe-area-inset-bottom));padding:12px 16px;border:1px solid var(--soft-line);border-radius:26px;background:var(--card);color:var(--fg);box-shadow:0 12px 80px #0006}
  .assistant-sheet::backdrop {background:#08080b99;backdrop-filter:blur(6px)}
  .sheet-head,.sheet-profile,.assistant-sheet a,.assistant-sheet button {display:flex;align-items:center;gap:12px;min-height:46px}
  .sheet-head {justify-content:space-between}
  .sheet-head h2 {margin:0;font-size:20px}
  .assistant-sheet button,.assistant-sheet a {border:0;background:transparent;color:inherit;font:inherit;min-width:44px;text-decoration:none;padding:0;justify-content:center}
  .sheet-profile {border-bottom:1px solid var(--soft-line)}
  .sheet-profile .choose {flex:1;min-width:0;padding:14px 0;text-align:left;justify-content:start}
  .choose span:nth-child(2) {min-width:0;display:grid;gap:4px;overflow-wrap:anywhere}
  .choose small {color:var(--fg2)}
  .choose[aria-pressed=true] small,.selected,.assistant-sheet .create {color:var(--acc-ink)}
  .selected {margin-left:auto}
  .choose .av {background:var(--raise2);width:38px;height:38px;display:grid;place-items:center;flex:none;border-radius:50%}
  .assistant-sheet .create {font-weight:600;justify-content:start;padding-left:8px;margin-top:8px}
  @media(min-width:861px) {
    .assistant-sheet {margin:auto}
  }
</style>
