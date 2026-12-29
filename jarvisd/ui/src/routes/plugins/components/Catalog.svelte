<script module>
  const makeFilters = (status) => ({ query: "", status, source: "all", category: "", sort: "popular" });
  const stockFilters = $state(makeFilters("all"));
  const quasarFiltersBySection = $state({
    installed: makeFilters("installed"),
    catalog: makeFilters("available"),
    updates: makeFilters("updates"),
  });
</script>

<script>
  // Каталог плагинов: всё бесплатно, ставится в одно нажатие.
  import { page } from "$app/state";
  import { EXTENSION_SECTIONS, selectedSection, catalogFilter } from "#components/QuasarView/subcategories.js";
  import { installConnectionPlugin, refreshConnectionCatalog, updateConnectionPlugin, updateConnectionPlugins, uploadConnectionPlugin } from "#state/connections.js";
  import { icon, plural } from "#helpers/core.js";
  import { uiView } from "#components/QuasarView/viewMode.js";
  import { matchesPlugin } from "#helpers/pluginSearch.js";
  import { pluginInventory, plIcon, plLoad, plSize, plSourceUrl } from "#state/plugins.js";
  import PinButton from "#components/Shell/PinButton.svelte";
  import PluginName from "./PluginName.svelte";

  const categories = [
    ["", "Все категории"], ["assistant", "Ассистенты и голоса"], ["home", "Умный дом"], ["media", "Музыка и видео"],
    ["info", "Погода и справки"], ["productivity", "Дела и заметки"], ["dev", "Кодинг и IT"],
    ["fun", "Игры и развлечения"], ["system", "Колонка и система"], ["other", "Другое"],
  ];
  // Что плагин добавляет; список тот же, что в jarvis/core/src/plugins/types.rs.
  const types = [
    ["voice", "Разговор голосом"], ["llm", "Нейросеть"], ["tts", "Озвучка ответов"], ["stt", "Распознавание речи"],
    ["music", "Источник музыки"], ["home", "Управление техникой"], ["tools", "Новые команды"], ["widget", "Виджет на главной"],
    ["network", "VPN и сеть"], ["wake", "Слово активации"], ["other", "Другое"],
  ];
  const typesOf = (x) => x.types || x.inst?.types || ["other"];
  const typeNames = (x) => types.filter(([id]) => id !== "other" && typesOf(x).includes(id)).map(([, name]) => name).join(", ");
  const statuses = [["all", "Все"], ["installed", "Установленные"], ["available", "Доступные"], ["updates", "Обновления"]];
  const sources = [["all", "Все источники"], ["official", "Официальные"], ["community", "От сообщества"]];
  const sorts = [["popular", "Сначала популярные"], ["installed", "Сначала установленные"], ["fresh", "Сначала обновлённые"], ["name", "По названию"]];

  let { catalog } = $props();
  let type = $state("");
  let extensionSection = $derived(selectedSection(page.url, EXTENSION_SECTIONS));
  let filters = $derived($uiView === "quasar" ? (quasarFiltersBySection[extensionSection] || quasarFiltersBySection.installed) : stockFilters);
  let selectedStatus = $derived($uiView === "quasar" ? catalogFilter(extensionSection, filters.status) : filters.status);
  let statusOptions = $derived($uiView === "quasar"
    ? (extensionSection === "catalog" ? statuses.filter(([id]) => id === "all" || id === "available") : [])
    : statuses);
  let busy = $state("");
  let filePicker = $state();
  let filtersOpen = $state(false);
  $effect(() => {
    extensionSection;
    filtersOpen = false;
  });

  function onFilterKey(event) {
    if (event.key !== "Escape" || !filtersOpen) return;
    event.preventDefault();
    filtersOpen = false;
    event.currentTarget.querySelector(".cat-filter-toggle")?.focus();
  }
  let activeFilterCount = $derived(
    (filters.source !== "all" ? 1 : 0) +
    (filters.category ? 1 : 0) +
    (filters.sort !== "popular" ? 1 : 0) +
    ($uiView === "quasar" && extensionSection === "catalog" && filters.status === "all" ? 1 : 0)
  );
  let hasAnyFilter = $derived(Boolean(filters.query.trim()) || activeFilterCount > 0);

  function resetFilters() {
    filters.query = "";
    filters.source = "all";
    filters.category = "";
    filters.sort = "popular";
    if ($uiView === "quasar" && extensionSection === "catalog") filters.status = "available";
  }

  let items = $derived.by(() => {
    const { query, source, category, sort } = filters;
    const status = selectedStatus;
    const words = norm(query).split(/\s+/).filter(Boolean);
    const list = (catalog?.plugins || []).filter((plugin) => {
      const x = plugin.x;
      if (source === "official" && !x.official) return false;
      if (source === "community" && x.official) return false;
      if (status === "installed" && !x.inst) return false;
      if (status === "available" && x.inst) return false;
      if (status === "updates" && !plugin.hasUpdate) return false;
      if (category && (x.category || "other") !== category) return false;
      if (type && !typesOf(x).includes(type)) return false;
      return matchesPlugin(plugin, query);
    });
    const by = {
      popular: (a, b) => (Number(b.x.stars) || 0) - (Number(a.x.stars) || 0),
      installed: (a, b) => Number(Boolean(b.x.inst)) - Number(Boolean(a.x.inst)) || (Number(b.x.stars) || 0) - (Number(a.x.stars) || 0),
      fresh: (a, b) => String(b.x.updated || "").localeCompare(String(a.x.updated || "")),
      name: (a, b) => a.name.localeCompare(b.name, "ru"),
    }[sort];
    return list.sort((a, b) => by(a, b) || a.name.localeCompare(b.name, "ru"));
  });
  // Функции — второй шаг после категории: только те, что в ней есть, и только если есть из чего выбирать.
  let shownTypes = $derived(category ? types.filter(([id]) => id === type || (catalog?.plugins || []).some((plugin) =>
    (plugin.x.category || "other") === category && typesOf(plugin.x).includes(id))) : []);
  let installedCount = $derived((catalog?.plugins || []).filter((plugin) => plugin.x.inst).length);
  let updateTotal = $derived(catalog?.updates?.length || (catalog?.plugins || []).filter((p) => p.hasUpdate).length);
  let updateNames = $derived((catalog?.updates || []).map((u) => u.name).filter(Boolean).join(", "));
  let updateFilteredHint = $derived(
    extensionSection === "updates" && hasAnyFilter && updateTotal > items.length
      ? `Фильтр скрывает часть обновлений: показано ${items.length} из ${updateTotal}. «Обновить все» обновит все ${updateTotal}.`
      : ""
  );
  let loadingCatalog = $derived.by(() => {
    if (!catalog) return true;
    if (filters.source === "community") return !catalog.communityEmpty && !catalog.communityError && !items.length;
    if (filters.source === "official") return !catalog.officialReady && !catalog.officialError;
    return !catalog.officialReady && !catalog.officialError && !catalog.communityEmpty && !catalog.communityError;
  });
  let initialLoading = $derived(!$pluginInventory.hasData && !$pluginInventory.error);
  let emptyMessage = $derived(
    filters.query || filters.category || filters.source !== "all" ? "Ничего не найдено."
    : selectedStatus === "installed" ? "Установленных плагинов пока нет."
    : loadingCatalog ? "Загружаю каталог…"
    : (filters.source === "official" && catalog?.officialError) ? "Официальный каталог недоступен."
    : (filters.source === "community" && catalog?.communityError) ? "Каталог сообщества недоступен."
    : catalog?.officialError || catalog?.communityError ? "Не удалось получить полный каталог."
    : selectedStatus === "updates" ? "Доступных обновлений нет."
    : selectedStatus === "available" ? "Доступных плагинов пока нет."
    : "Каталог пуст."
  );

  async function run(key, action) {
    if (busy) return;
    busy = key;
    try { await action(); }
    finally { busy = ""; }
  }

  function importFile(event) {
    const input = event.currentTarget;
    const file = input.files?.[0];
    input.value = "";
    if (file) void run("file", () => uploadConnectionPlugin(file));
  }

  const ago = (iso) => {
    const days = Math.floor((Date.now() - Date.parse(iso)) / 864e5);
    if (!Number.isFinite(days)) return "";
    if (days < 1) return "обновлён сегодня";
    if (days < 31) return `обновлён ${days} ${plural(days, "день", "дня", "дней")} назад`;
    const months = Math.floor(days / 30);
    return months < 12 ? `обновлён ${months} ${plural(months, "месяц", "месяца", "месяцев")} назад` : "обновлён больше года назад";
  };
</script>

<header class="ph"><h1>{$uiView === "quasar" ? (extensionSection === "catalog" ? "Каталог" : extensionSection === "updates" ? "Обновления" : "Установленные плагины") : "Каталог"}</h1>{#if $uiView !== "quasar" || extensionSection === "catalog"}<p class="sub">Бесплатные плагины для Джарвиса. Ставятся в одно нажатие.</p>{/if}</header>

<div class="cat-bar">
  {#if $uiView === "quasar"}
    <!-- svelte-ignore a11y_no_noninteractive_element_interactions (Escape only closes the referenced filter group and restores focus) -->
    <div class="cat-tools-q" role="group" aria-label="Поиск и фильтры" onkeydown={onFilterKey}>
      <div class="cat-search-row">
        <label class="cat-search">{@html icon("search")}<input type="search" placeholder="Найти плагин" aria-label="Найти плагин" bind:value={filters.query}></label>
        <button class="btn cat-filter-toggle" type="button" aria-expanded={filtersOpen} aria-controls="cat-filter-fields" onclick={() => filtersOpen = !filtersOpen}>
          <span>Фильтры</span>{#if activeFilterCount}<span class="cat-filter-count" aria-label={`Активных фильтров: ${activeFilterCount}`}>{activeFilterCount}</span>{/if}
        </button>
      </div>
      <div id="cat-filter-fields" class="cat-filter-fields" class:open={filtersOpen}>
        {#if statusOptions.length}
          <select aria-label="Наличие" bind:value={filters.status}>
            {#each statusOptions as [id, name] (id)}<option value={id}>{name === "Все" ? "Все плагины" : "Не установлены"}</option>{/each}
          </select>
        {/if}
        <select aria-label="Источник" bind:value={filters.source}>
          {#each sources as [id, name] (id)}<option value={id}>{name}</option>{/each}
        </select>
        <select aria-label="Категория" bind:value={filters.category}>
          {#each categories as [id, name] (id)}<option value={id}>{name}</option>{/each}
        </select>
        <select aria-label="Сортировка" bind:value={filters.sort}>
          {#each sorts as [id, name] (id)}<option value={id}>{name}</option>{/each}
        </select>
        {#if hasAnyFilter}
          <button class="btn cat-filter-reset" type="button" onclick={resetFilters}>Сбросить</button>
        {/if}
      </div>
    </div>
    <div class="row cat-context">
      <button id="cat-refresh" class="btn" type="button" disabled={!!busy} onclick={() => run("refresh", refreshConnectionCatalog)}>{busy === "refresh" ? "Обновляю…" : "Обновить список"}</button>
      {#if extensionSection === "updates" && catalog?.canUpdate}
        <button id="cat-update" class="btn primary" type="button" disabled={!!busy}
          title={updateNames ? `Обновятся: ${updateNames}` : undefined}
          onclick={() => run("update", updateConnectionPlugins)}>
          {busy === "update" ? "Обновляю…" : updateTotal ? `Обновить все (${updateTotal})` : "Обновить все"}
        </button>
      {:else if extensionSection === "catalog"}
        <input type="file" bind:this={filePicker} accept=".zip,application/zip" hidden onchange={importFile}>
        <button id="cat-file" class="btn" type="button" disabled={!!busy} onclick={() => filePicker.click()}>{busy === "file" ? "Устанавливаю…" : "Выбрать .zip"}</button>
      {/if}
    </div>
    {#if updateFilteredHint}<small class="muted cat-third-party" role="status">{updateFilteredHint}</small>{/if}
    {#if extensionSection === "catalog"}<small class="muted cat-third-party">Сторонние плагины автор YaJarvis не проверяет — ставьте то, чему доверяете. <a href="https://docs.neewfpv.com/yajarvis/dev/plugins-manifest/" target="_blank" rel="noopener">Как сделать свой</a>{#if catalog?.freeSpace} · Свободно {catalog.freeSpace} МБ.{/if}</small>{/if}
  {:else}
    <div class="cat-tools">
      <label class="cat-search">{@html icon("search")}<input type="search" placeholder="Найти плагин" aria-label="Найти плагин" bind:value={filters.query}></label>
      <select aria-label="Источник" bind:value={filters.source}>
        {#each sources as [id, name] (id)}<option value={id}>{name}</option>{/each}
      </select>
      <select aria-label="Категория" bind:value={filters.category}>
        {#each categories as [id, name] (id)}<option value={id}>{name}</option>{/each}
      </select>
      <select aria-label="Сортировка" bind:value={filters.sort}>
        {#each sorts as [id, name] (id)}<option value={id}>{name}</option>{/each}
      </select>
    </div>
  {/if}
  {#if $uiView !== "quasar" && statusOptions.length}
  <div class="seg cat-sources" role="group" aria-label="Статус плагинов">
    {#each statusOptions as [id, name] (id)}
      <button type="button" aria-pressed={selectedStatus === id} class:on={selectedStatus === id} onclick={() => filters.status = id}>
        {name}{#if id === "installed" && installedCount}<small>{installedCount}</small>{/if}
      </button>
    {/each}
  </div>
  {/if}
</div>

{#if $pluginInventory.error}
  <div class="cat-read-error" role="alert">
    <p>Не удалось загрузить список плагинов: {$pluginInventory.error}{#if $pluginInventory.hasData}. Показаны последние загруженные данные.{/if}</p>
    <button class="btn" type="button" disabled={!!busy} onclick={() => run("retry", () => plLoad())}>Повторить</button>
  </div>
{/if}

{#if initialLoading}
  <p class="muted" role="status">Загружаю список плагинов…</p>
{:else if $pluginInventory.hasData}
<section class="sec cat-sec" aria-label="Список плагинов" aria-busy={$pluginInventory.loading}>
  <div class="sec-h">{#if $uiView !== "quasar"}<h2>{selectedStatus === "all" ? "Плагины" : statuses.find(([id]) => id === selectedStatus)[1]}</h2>{/if}{#if items.length}<p>Показано: {items.length}</p>{/if}</div>
  <div class="sec-b cat-list">
    {#each items as plugin (plugin.key)}
      {@const x = plugin.x}
      <div class="cat-row">
        <span class="cat-ic" class:installed={!!x.inst}>{@html plIcon(plugin.icon, x.inst ? x.id : "")}</span>
        <div class="cat-t">
          <b>{#if $uiView === "quasar" && x.inst}<a href={"/plugins/" + encodeURIComponent(x.inst.id)}>{plugin.name}</a><PinButton href={"/plugins/" + encodeURIComponent(x.inst.id)} label={plugin.name}/>{:else}<PluginName plugin={x} />{/if}<span class="cat-badge">{x.official ? "официальный" : "сообщество"}</span>{#if plugin.hasUpdate}<span class="cat-badge cat-upd">{x.inst?.version ? `${x.inst.version} → ${plugin.nextVersion}` : `доступно ${plugin.nextVersion}`}</span>{/if}</b>
          {#if x.inst}<small class="cat-status" data-status={plugin.status.cls}>{x.inst.version ? `v${x.inst.version} · ` : ""}{plugin.status.text}</small>{/if}
          <small>{plugin.about || "Без описания"}</small>
          <small class="cat-meta">{#if $uiView === "quasar" && x.inst && plSourceUrl(x)}<a href={plSourceUrl(x)} target="_blank" rel="noopener noreferrer">Репозиторий</a> · {/if}{[x.author, typeof x.stars === "number" ? `★ ${x.stars}` : "", (x.inst?.size || x.size) ? plSize(x.inst?.size || x.size) : "", x.updated ? ago(x.updated) : ""].filter(Boolean).join(" · ")}</small>
        </div>
        {#if x.inst && plugin.hasUpdate}
          <div class="cat-actions">
            <button class="btn primary" type="button" disabled={!!busy} onclick={() => run("upd:" + x.inst.id, () => updateConnectionPlugin(x.inst.id))}>
              {busy === "upd:" + x.inst.id ? "Обновляю…" : "Обновить"}
            </button>
            <a class="btn" href={"/plugins/" + encodeURIComponent(x.inst.id)}>Открыть</a>
          </div>
        {:else if x.inst}
          <a class="btn" href={"/plugins/" + encodeURIComponent(x.inst.id)}>Открыть</a>
        {:else}
          <button class="btn cat-install" type="button" disabled={!!busy} onclick={() => run(plugin.key, () => installConnectionPlugin(x))}>
            {busy === plugin.key ? "Ставлю…" : "Установить"}
          </button>
        {/if}
      </div>
    {:else}
      <p class="muted" role="status">{emptyMessage}</p>
    {/each}
  </div>
</section>
{/if}

{#if catalog?.officialError || catalog?.communityError}
  <p class="note bad" role="status">
    {#if catalog.officialError && catalog.communityError}
      Каталоги обновились не полностью: официальный ({catalog.officialError}) и сообщества ({catalog.communityError}).
    {:else if catalog.officialError}
      Официальный каталог недоступен: {catalog.officialError}.
    {:else}
      Каталог сообщества недоступен: {catalog.communityError}.
    {/if}
  </p>
{/if}

{#if $uiView !== "quasar"}
<section class="sec">
  <div class="sec-h"><h2>Управление</h2></div>
  <div class="sec-b">
    {#if catalog?.canUpdate}
      <div class="f">
        <label for="cat-update">Обновления</label>
        <button id="cat-update" class="btn primary" type="button" disabled={!!busy} onclick={() => run("update", updateConnectionPlugins)}>{busy === "update" ? "Обновляю…" : "Обновить все"}</button>
        <small>{#if catalog?.updates?.length}Обновятся: {catalog.updates.map((u) => u.to ? `${u.name} (${u.from} → ${u.to})` : u.name).join(", ")}.{:else}Для установленных плагинов вышли новые версии.{/if}</small>
      </div>
    {/if}
    <div class="f">
      <label for="cat-refresh">Каталог</label>
      <button id="cat-refresh" class="btn" type="button" disabled={!!busy} onclick={() => run("refresh", refreshConnectionCatalog)}>{busy === "refresh" ? "Обновляю…" : "Обновить"}</button>
      <small>{catalog?.freeSpace ? `Свободно на колонке ${catalog.freeSpace} МБ.` : "Список плагинов с GitHub."}</small>
    </div>
    <div class="f">
      <label for="cat-file">Плагин из файла</label>
      <input type="file" bind:this={filePicker} accept=".zip,application/zip" hidden onchange={importFile}>
      <button id="cat-file" class="btn" type="button" disabled={!!busy} onclick={() => filePicker.click()}>{busy === "file" ? "Устанавливаю…" : "Выбрать .zip"}</button>
      <small>Сторонние плагины автор YaJarvis не проверяет — ставьте то, чему доверяете.
        <a href="https://docs.neewfpv.com/yajarvis/dev/plugins-manifest/" target="_blank" rel="noopener">Как сделать свой</a></small>
    </div>
  </div>
</section>
{/if}

{#if catalog?.officialError || catalog?.communityError}
  <p class="note bad" role="status">Каталог обновился не полностью: {catalog.officialError || catalog.communityError}</p>
{/if}

<section class="sec cat-sec">
  <div class="sec-h"><h2>{source === "installed" ? "Установленные" : "Плагины"}</h2><p>{items.length ? `Показано: ${items.length}` : "Пусто"}</p></div>
  <div class="sec-b cat-list">
    {#each items as plugin (plugin.key)}
      {@const x = plugin.x}
      <div class="cat-row">
        <span class="cat-ic" class:installed={!!x.inst}>{@html plIcon(plugin.icon, x.inst ? x.id : "")}</span>
        <div class="cat-t">
          <b><PluginName plugin={x} /><span class="cat-badge">{x.official ? "официальный" : "сообщество"}</span>{#if plugin.hasUpdate}<span class="cat-badge cat-upd">{x.inst?.version ? `${x.inst.version} → ${plugin.nextVersion}` : `доступно ${plugin.nextVersion}`}</span>{/if}</b>
          <small>{plugin.about || "Без описания"}</small>
          <small class="cat-meta">{[typeNames(x), x.author, typeof x.stars === "number" ? `★ ${x.stars}` : "", (x.inst?.size || x.size) ? plSize(x.inst?.size || x.size) : "", x.updated ? ago(x.updated) : ""].filter(Boolean).join(" · ")}</small>
        </div>
        {#if x.inst && plugin.hasUpdate}
          <div class="cat-actions">
            <button class="btn primary" type="button" disabled={!!busy} onclick={() => run("upd:" + x.inst.id, () => updateConnectionPlugin(x.inst.id))}>
              {busy === "upd:" + x.inst.id ? "Обновляю…" : "Обновить"}
            </button>
            <a class="btn" href={"/plugins/" + encodeURIComponent(x.inst.id)}>Открыть</a>
          </div>
        {:else if x.inst}
          <a class="btn" href={"/plugins/" + encodeURIComponent(x.inst.id)}>Открыть</a>
        {:else}
          <button class="btn cat-install" type="button" disabled={!!busy} onclick={() => run(plugin.key, () => installConnectionPlugin(x))}>
            {busy === plugin.key ? "Ставлю…" : "Установить"}
          </button>
        {/if}
      </div>
    {:else}
      <p class="muted">{loading ? "Загружаю каталог…" : query || category || type || source !== "all" ? "Ничего не найдено." : "Каталог пуст."}</p>
    {/each}
  </div>
</section>

<style>
  .cat-context {flex-wrap:wrap}
  .cat-tools-q {display:grid;gap:8px;min-width:0}
  .cat-search-row {display:flex;align-items:center;gap:8px;flex:1 1 240px;min-width:0}
  .cat-search-row .cat-search {flex:1 1 auto}
  .cat-filter-toggle {display:none;flex:none;align-items:center;gap:6px;white-space:nowrap}
  :global(.qview #view .q-reused .btn).cat-filter-toggle {display:none}
  .cat-filter-count {display:inline-flex;align-items:center;justify-content:center;min-width:18px;height:18px;padding:0 5px;border-radius:999px;background:var(--q-accent-soft,var(--acc-soft));color:var(--q-accent,var(--acc-ink));font:600 11px/1 var(--q-mono,var(--mono))}
  .cat-filter-fields {display:grid;grid-template-columns:repeat(auto-fit,minmax(min(100%,145px),1fr));align-items:center;gap:8px;min-width:0}
  .cat-filter-fields select {width:100%;min-width:0}
  .cat-filter-reset {flex:none}
  .cat-third-party {line-height:1.45;overflow-wrap:anywhere}
  :global(.qview) .cat-ic {background:transparent;border:1px solid var(--q-border-strong);border-radius:var(--q-radius-inner);color:var(--q-text-2)}
  :global(.qview) .cat-ic.installed {color:var(--q-accent);background:transparent;border-color:rgba(106,169,255,0.45)}
  :global(.qview) .cat-t b {min-width:0;font-weight:500;overflow-wrap:anywhere}
  :global(.qview) .cat-t b a {min-width:0;overflow-wrap:anywhere}
  :global(.qview) .cat-badge {max-width:100%;overflow-wrap:anywhere;background:transparent;border-color:var(--q-border-strong);color:var(--q-text-2);font-weight:500;font-family:var(--q-mono)}
  :global(.qview) .cat-upd {background:transparent;border-color:rgba(106,169,255,0.55);color:var(--q-accent)}
  :global(.qview) .cat-list {background:var(--q-card);border:1px solid var(--q-border);border-radius:var(--q-radius-card);padding:0 16px}
  .cat-bar {display:grid;gap:10px;margin:0 0 22px}
  .cat-tools {display:grid;grid-template-columns:minmax(0,1fr) auto auto auto;gap:8px}
  .cat-search {display:flex;align-items:center;gap:8px;min-width:0;padding:0 10px;border:1px solid var(--soft-line);border-radius:8px;background:var(--raise);color:var(--fg2)}
  .cat-search:focus-within {border-color:var(--acc)}
  .cat-search :global(.ic) {width:15px;height:15px;flex:none}
  .cat-search input {width:100%;min-width:0;padding:0;border:0;background:transparent;box-shadow:none;font-size:13.5px}
  .cat-tools select {padding:0 32px 0 12px;text-align:left;text-align-last:left;width:auto;min-width:0;height:var(--pref-h,34px);min-height:var(--pref-h,34px);border-radius:var(--pref-r,8px);font-size:13.5px}
  .cat-sources {margin:0;width:fit-content;max-width:100%;flex-wrap:wrap;border-radius:var(--pref-r,8px)}
  .cat-sources button {height:calc(var(--pref-h,34px) - 6px);min-height:0;padding:0 12px;border-radius:calc(var(--pref-r,8px) - 2px);font-size:13px}
  .cat-read-error {display:flex;align-items:center;gap:8px 16px;flex-wrap:wrap;margin-bottom:16px;color:var(--q-bad,#ff8c90)}
  .cat-read-error p {margin:0}
  .cat-status[data-status=ok] {color:var(--q-ok,#69d69b)}
  .cat-status[data-status=warn] {color:var(--q-warn,#efba61)}
  .cat-status[data-status=bad] {color:var(--q-bad,#ff8c90)}
  .cat-sources small {margin-left:6px;color:var(--fg2)}
  .cat-row {display:grid;grid-template-columns:36px minmax(0,1fr) auto;align-items:center;gap:14px;padding:13px 0;border-top:1px solid var(--soft-line);border-radius:0;box-shadow:none}
  .cat-row:first-child {border-top:0}
  .cat-ic {display:grid;place-items:center;width:36px;height:36px;border-radius:10px;background:var(--raise);color:var(--fg2)}
  .cat-ic.installed {color:var(--acc-ink);background:var(--acc-soft)}
  .cat-ic :global(.ic) {width:18px;height:18px}
  .cat-t {display:grid;gap:2px;min-width:0}
  .cat-t b {font-size:14px;font-weight:620;display:flex;align-items:center;gap:8px;flex-wrap:wrap}
  .cat-t small {font-size:12.5px;line-height:1.45;color:var(--fg2)}
  .cat-t .cat-meta {font-size:12px;color:var(--fg3)}
  .cat-badge {font-size:11px;font-weight:550;color:var(--fg3);border:1px solid var(--line2);border-radius:999px;padding:0 7px}
  .cat-upd {color:var(--acc-ink);border-color:var(--acc);background:var(--acc-soft)}
  .cat-actions {display:flex;gap:8px;flex-wrap:wrap;justify-content:flex-end}
  .cat-row .btn {min-width:112px;min-height:var(--pref-h,34px);border-radius:var(--pref-r,8px);font-size:13.5px;justify-content:center}
  .cat-install:hover:not(:disabled) {border-color:var(--acc);color:var(--acc-ink)}
  @media (min-width:861px) {
    :global(#view.pinned-page) .cat-bar {display:flex;align-items:center;justify-content:space-between;flex-wrap:wrap;gap:12px;margin-bottom:24px}
    :global(#view.pinned-page) .cat-tools {flex:1 1 400px;max-width:660px}
    :global(#view.pinned-page) .cat-row {padding:15px 0}
  }
  @container (max-width: 680px) {
    :global(.qview #view .q-reused .btn).cat-filter-toggle {display:inline-flex}
    .cat-filter-fields {display:none}
    .cat-filter-fields.open {display:grid}
  }
  @container (max-width: 520px) {
    :global(.qview) .cat-row {grid-template-columns:36px minmax(0,1fr)}
    :global(.qview) .cat-row .btn,:global(.qview) .cat-actions {grid-column:2;justify-self:start;justify-content:flex-start}
  }
  @media (max-width:650px) {
    .cat-tools {grid-template-columns:repeat(2,minmax(0,1fr))}
    .cat-search {min-width:0}
    .cat-tools select {width:100%}
    .cat-row {grid-template-columns:36px minmax(0,1fr)}
    .cat-row .btn,.cat-actions {grid-column:2;justify-self:start;justify-content:flex-start}
  }
</style>
