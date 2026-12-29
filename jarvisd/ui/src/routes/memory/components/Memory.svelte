<script>
  import SettingSelect from "#components/SettingSelect.svelte";
  import { onMount } from "svelte";
  import { ask } from "#helpers/ask.js";
  import { api, icon, plural, toast } from "#helpers/core.js";
  import { QUESTION, trackDraft } from "#helpers/drafts.js";
  import { reload, speaker } from "#state/panelState.js";
  import { memoryDraftChanged, memoryScope, scopedMemoryBody, scopedMemoryQuery } from "./memoryScope.js";
  import Archive from "./Archive/Archive.svelte";
  import ContextEditor from "./ContextEditor.svelte";
  import styles from "./Memory.module.css";

  const providers = [
    ["chatgpt", "Подписка ChatGPT"],
    ["gemini", "Google Gemini — ключ"],
    ["openai", "OpenAI — ключ, платно"],
  ];
  const dateFormat = new Intl.DateTimeFormat("ru-RU", { day: "numeric", month: "long", year: "numeric" });
  const summaryFormat = new Intl.DateTimeFormat("ru-RU", {
    day: "numeric", month: "long", hour: "2-digit", minute: "2-digit",
  });
  const controller = new AbortController();
  const { signal } = controller;

  let data = $state.raw(null);
  let loadError = $state("");
  let working = $state(false);
  let profileScope = $state(null);
  let scopeConflict = $state(false);
  let archiveView = $state();
  let editor = $state.raw(null);
  let draft = $state("");
  let newFact = $state("");
  let memory = $derived(data?.memory || {});
  let settings = $derived(data?.settings || {});
  let context = $derived(data?.context || {});
  let facts = $derived((memory.profile || "").split("\n").map((line) => line.trim())
    .filter(Boolean).map((line) => line.replace(/^[-•*]\s*/, "")));
  let chronicle = $derived((memory.chronicle || []).slice().reverse());
  let archiveCount = $derived(memory.archive || 0);
  let provider = $derived(settings.provider || "");
  let available = $derived(settings.has || {});
  let modelProvider = $derived(available[provider] ? provider : settings.active);
  let currentSeparate = $derived($speaker?.chatgpt?.memory?.separate ?? settings.separate);
  let scopeChanged = $derived(!!data && (scopeConflict || (currentSeparate ? (!profileScope || profileScope !== $speaker?.active) : profileScope !== "")));
  let busy = $derived(working || scopeChanged);
  let profileName = $derived($speaker?.profiles?.find((profile) => profile.id === profileScope)?.name || profileScope);
  const hasMemoryDraft = () => memoryDraftChanged(newFact, editor, draft);

  onMount(() => {
    const stopTracking = trackDraft(hasMemoryDraft);
    loadMemory().catch((error) => {
      if (!signal.aborted) loadError = error.message;
    });
    return () => { stopTracking(); controller.abort(); };
  });

  async function loadMemory(discardDraft = false) {
    const activeAtRequest = $speaker?.active;
    const next = await api("GET", "/api/memory", undefined, { signal });
    const nextScope = memoryScope(next, activeAtRequest);
    const differentScope = data && nextScope !== profileScope;
    if (differentScope && !discardDraft && hasMemoryDraft()) {
      throw new Error("Ассистент сменился. Сохраните черновик отдельно или обновите память для текущего ассистента.");
    }
    if (differentScope || discardDraft) {
      editor = null;
      draft = "";
      newFact = "";
    }
    profileScope = nextScope;
    scopeConflict = false;
    data = next;
  }

  async function refreshScope() {
    if (working || hasMemoryDraft() && !confirm(QUESTION)) return;
    working = true;
    const before = profileScope;
    try {
      await loadMemory(true);
      if (before === profileScope) await archiveView?.refresh(true);
    } catch (error) {
      if (!signal.aborted) toast(error.message, true);
    } finally {
      working = false;
    }
  }

  async function run(action) {
    if (busy) return;
    working = true;
    try {
      await action();
    } catch (error) {
      if (!signal.aborted) {
        if (error.status === 409) scopeConflict = true;
        toast(error.message, true);
      }
    } finally {
      working = false;
    }
  }

  function edit(kind, text, key) {
    if (editor && memoryDraftChanged("", editor, draft) && !confirm(QUESTION)) return;
    editor = { kind, key, original: text };
    draft = text;
  }

  function focus(input) {
    input.focus();
  }

  function cancelEdit() {
    if (!working) editor = null;
  }

  function editorKeys(form) {
    form.addEventListener("keydown", editorKeydown);
    return { destroy: () => form.removeEventListener("keydown", editorKeydown) };
  }

  function editorKeydown(event) {
    // Listen only on the active editor's own form, never on a global window:
    // Escape in the pins/search dialog must not close an editor behind it.
    if (event.key !== "Escape" || event.defaultPrevented || document.querySelector("dialog[open]")) return;
    event.preventDefault();
    if (!editor || working) return;
    if (memoryDraftChanged("", editor, draft) && !confirm(QUESTION)) return;
    cancelEdit();
  }

  function save(path, body, message, afterSave) {
    void run(async () => {
      const next = await api("PUT", path, scopedMemoryBody(profileScope, body), { signal });
      if (signal.aborted) return;
      data = next;
      editor = null;
      afterSave?.();
      toast(message);
    });
  }

  function saveFacts(list, message, afterSave) {
    const profile = list.map((fact) => fact.trim()).filter(Boolean).map((fact) => "- " + fact).join("\n");
    save("/api/memory", { profile, base_profile: memory.profile || "" }, message, afterSave);
  }

  function addFact(event) {
    event.preventDefault();
    if (editor) return;
    if (!newFact.trim()) return toast("Напишите, что Джарвису стоит знать", true);
    saveFacts([...facts, newFact], "Запомнил", () => newFact = "");
  }

  function saveFact(event, index) {
    event.preventDefault();
    if (busy || draft.trim() === editor.original.trim()) return;
    const next = facts.slice();
    if (draft.trim()) next[index] = draft;
    else next.splice(index, 1);
    saveFacts(next, "Сохранено");
  }

  function saveSummary(event) {
    event.preventDefault();
    if (busy || draft === editor.original) return;
    save("/api/memory", { summary: draft }, "Конспект сохранён");
  }

  function saveFamily(event) {
    event.preventDefault();
    if (busy || draft === editor.original) return;
    save("/api/memory", { family: draft }, draft.trim() ? "Семейная память сохранена" : "Семейная память очищена");
  }

  async function clearFamily() {
    if (busy || !await ask("Очистить семейную память? Она общая для всех ассистентов.")) return;
    save("/api/memory", { family: "" }, "Семейная память очищена");
  }

  function saveMonth(event, month) {
    event.preventDefault();
    if (busy || draft.trim() === editor.original.trim()) return;
    if (!draft.trim()) return toast("Пустой месяц — удалите его кнопкой с корзиной", true);
    save("/api/memory/month", { month, text: draft.trim() }, "Летопись сохранена");
  }

  async function deleteMonth(event, month) {
    event.preventDefault();
    if (!await ask("Удалить этот месяц из летописи? Джарвис забудет, о чём тогда говорили.")) return;
    save("/api/memory/month", { month, text: "" }, "Месяц удалён");
  }

  function changeSettings(changes, message = "Сохранено") {
    if (changes.separate !== undefined && changes.separate !== !!settings.separate && hasMemoryDraft()) return;
    if (changes.people !== undefined && changes.people !== !!settings.people && hasMemoryDraft()) return;
    void run(async () => {
      await api("PUT", "/api/settings", { memory: changes });
      if (signal.aborted) return;
      await reload();
      await loadMemory();
      toast(message);
    });
  }

  function saveContext(next, message = "Настройки контекста сохранены") {
    void run(async () => {
      await api("PUT", "/api/settings", { context: next });
      if (signal.aborted) return;
      await reload();
      await loadMemory();
      toast(message);
    });
  }

  function changeProvider(event) {
    const input = event.currentTarget;
    const value = input.value;
    input.value = provider;
    changeSettings({ provider: value, model: "" });
  }

  function changeVersion(event) {
    const input = event.currentTarget;
    const model = input.value;
    input.value = settings.active_model ?? "";
    changeSettings({ model });
  }

  function providerName(id) {
    return providers.find(([key]) => key === id)?.[1] || id;
  }

  function versionName(version) {
    return version || "по очереди: кончился лимит — следующая";
  }

  function compact() {
    void run(async () => {
      const result = await api("POST", "/api/memory/compact?" + scopedMemoryQuery(profileScope), undefined, { signal });
      if (signal.aborted) return;
      await loadMemory();
      await archiveView.refresh();
      if (!signal.aborted) toast(result.turns ? "Досье и конспект обновлены" : "Сжимать пока нечего");
    });
  }

  async function resetChat(all) {
    const query = scopedMemoryQuery(profileScope, all ? { all: "1" } : {});
    const prompt = all
      ? "Стереть всю память Джарвиса — досье о вас, конспект, летопись и архив разговоров? Это не отменить."
      : "Начать новый чат? Джарвис забудет конспект и недавние реплики. Досье о вас, летопись и архив останутся.";
    if (!await ask(hasMemoryDraft() ? prompt + " Несохранённые правки будут отброшены." : prompt)) return;
    void run(async () => {
      await api("POST", "/api/chatgpt/newchat?" + query, undefined, { signal });
      if (signal.aborted) return;
      editor = null;
      draft = "";
      newFact = "";
      await loadMemory(true);
      await archiveView?.refresh(all);
      if (!signal.aborted) toast(all ? "Память стёрта" : "Новый чат начат");
    });
  }
</script>

<header class="ph"><h1>Память</h1>
  <p class="sub">{settings.people ? "Общие настройки и семейная память." : settings.separate ? (profileName ? `Память ассистента «${profileName}» и общая семейная.` : "Память выбранного ассистента и общая семейная.") : "Общая память ассистентов и семейная."} Любую запись можно исправить или удалить.</p>
</header>

{#if scopeChanged}
  <p class="err" role="alert">Активный ассистент сменился. Сначала откройте его память, чтобы не записать правки не туда.</p>
  <button class="btn" type="button" disabled={working} onclick={refreshScope}>Открыть память активного ассистента</button>
{/if}

{#snippet editorActions(small = false)}
  <div class="row">
    <span class="spacer"></span>
    <button class={["btn ghost", { sm: small }]} type="button" disabled={working} onclick={cancelEdit}>Отмена</button>
    <button class={["btn primary save", { sm: small }]} type="submit"
      disabled={busy || (small ? !draft.trim() || draft.trim() === editor.original.trim() : draft === editor.original)}>Сохранить</button>
  </div>
{/snippet}

{#if loadError}
  <p class="err" role="alert">{loadError}</p>
{:else if !data}
  <p class="muted" role="status"><span class="spin"></span> Загружаю память…</p>
{:else}
  <section class="sec">
    <div class="sec-h"><h2>Настройки</h2></div>
    <div class="sec-b">
      <div class="f">
        <label for="mem-mode">Запоминать разговоры</label>
        <SettingSelect id="mem-mode" label="Запоминать разговоры"
          value={settings.off ? "off" : settings.people ? "people" : settings.separate ? "separate" : "shared"}
          options={[["shared", "Общая для всех ассистентов"], ["separate", "Своя у каждого ассистента"], ["people", "Своя у каждого человека (по голосу)"], ["off", "Не запоминать"]]}
          disabled={busy || !!editor || !!newFact.trim()} onchange={(mode) => changeSettings({
            off: mode === "off",
            separate: mode === "separate" || (mode === "off" ? !!settings.separate : false),
            people: mode === "people" || (mode === "off" ? !!settings.people : false)
          })} />
        <small>
          {#if settings.off}Каждый разговор начинается с чистого листа, фоновое сжатие остановлено. Старый архив остался на колонке — удалить его можно кнопкой «Стереть» в разделе «Начать заново» ниже.
          {:else if settings.people}Гости не запоминаются.
          {:else}{facts.length} {plural(facts.length, "факт", "факта", "фактов")} · {archiveCount} {plural(archiveCount, "реплика", "реплики", "реплик")} в архиве{memory.archive_since ? " с " + dateFormat.format(memory.archive_since * 1000) : ""} · {memory.turns || 0} в текущем чате{/if}
        </small>
      </div>
      {#if !settings.off}
        <div class="f">
          <label for="mem-prov">Кто сжимает разговоры</label>
          <select id="mem-prov" value={provider} disabled={busy} onchange={changeProvider}>
            <option value="">Сам выбирает</option>
            {#each providers as [id, name] (id)}
              <option value={id} disabled={!available[id]}>{name}{available[id] ? "" : " — не подключено"}</option>
            {/each}
            <option value="none">Не сжимать</option>
          </select>
          {#if provider === "none"}
            <small>Джарвис видит только последние реплики, старое ищет в архиве.</small>
          {:else if provider && !available[provider]}
            <small class="err">Выбранный сервис ({providerName(provider)}) сейчас недоступен: сжатие отложено, другим сервисам история не отправляется.</small>
          {:else if settings.active}
            <small>Сейчас: {providerName(settings.active)} · {versionName(settings.active_model)}.{#if !provider && (settings.candidates?.length || 0) > 1} При сбое могут использоваться: {settings.candidates.slice(1).map(providerName).join(", ")}. Чтобы ограничить обработку одним сервисом, выберите его выше.{/if} Раз в несколько десятков реплик старое уходит в досье и конспект.</small>
          {:else}
            <small class="err">Нужна текстовая модель: подписка ChatGPT, ключ Gemini или OpenAI — в разделе <a href="/connections">Голос и ИИ</a>. Пока её нет, архив пишется, но не сжимается.</small>
          {/if}
        </div>
        {#if modelProvider && provider !== "none"}
          <div class="f">
            <label for="mem-model">Версия модели</label>
            <select id="mem-model" value={settings.active_model ?? ""} disabled={busy} onchange={changeVersion}>
              {#each settings.models?.[modelProvider] || [] as model (model)}
                <option value={model}>{versionName(model)}</option>
              {/each}
            </select>
          </div>
        {/if}
      {/if}
    </div>
  </section>

  <ContextEditor {context} {busy} onsave={saveContext} />

  {#if !settings.people}
  <section class="sec">
    <div class="sec-h"><h2>Что Джарвис знает о вас</h2><p>Он видит это в начале каждого разговора. Пополняется само, когда разговор сжимается.</p></div>
    <div class="sec-b">
      {#each facts as fact, index}
        {#if editor?.kind === "fact" && editor.key === index}
          <form class={["f", styles.fact]} onsubmit={(event) => saveFact(event, index)} use:editorKeys>
            <input type="text" aria-label="Факт" bind:value={draft} use:focus disabled={working} readonly={scopeChanged}>
            <span class="ctl">
              <button class="btn ghost" type="button" onclick={cancelEdit} disabled={working}>Отмена</button>
              <button class="btn primary save" type="submit" disabled={busy || draft.trim() === editor.original.trim()}>Сохранить</button>
            </span>
          </form>
        {:else}
          <div class={["f", styles.fact]}>
            <span>{fact}</span>
            <span class="ctl">
              <button class="ib" type="button" aria-label="Изменить" onclick={() => edit("fact", fact, index)} disabled={busy}>{@html icon("edit")}</button>
              <button class="ib danger" type="button" aria-label="Удалить" disabled={busy || !!editor}
                onclick={() => saveFacts(facts.filter((_, item) => item !== index), "Факт удалён")}>{@html icon("trash")}</button>
            </span>
          </div>
        {/if}
      {:else}
        <p class="muted">Пока пусто. {archiveCount ? "Заполнится, когда разговор сожмётся, — или добавьте сами." : "Расскажите Джарвису о себе или добавьте сами."}</p>
      {/each}
      <form class={["f", styles.fact]} onsubmit={addFact}>
        <input type="text" aria-label="Новый факт" placeholder="Например, «не ем мясо» или «дочь зовут Аня»"
          maxlength="300" bind:value={newFact} disabled={working} readonly={scopeChanged}>
        <span class="ctl"><button class="btn" type="submit" disabled={busy || !!editor}>Добавить</button></span>
      </form>
    </div>
  </section>
  {/if}

  <section class="sec">
    <div class="sec-h"><h2>Семейная память</h2><p>Общая для всех ассистентов и людей дома: связи, общие события и договорённости. Пополняется при сжатии разговоров; личные факты остаются в досье {settings.separate ? "выбранного ассистента" : "ассистентов"}.</p></div>
    <div class="sec-b">
      {#if editor?.kind === "family"}
        <form class={styles.editText} onsubmit={saveFamily}>
          <textarea rows="8" aria-label="Семейная память" bind:value={draft} use:focus disabled={busy}></textarea>
          {@render editorActions()}
        </form>
      {:else if memory.family}
        <div class={styles.text}>{memory.family}</div>
        <div class="f">
          <span class="ctl">
            <button class="btn" type="button" disabled={busy} onclick={() => edit("family", memory.family)}>Изменить</button>
            <button class="btn ghost danger" type="button" disabled={busy} onclick={clearFamily}>Очистить</button>
          </span>
        </div>
      {:else}
        <p class="muted">Пока пусто: общие факты о семье и связях появятся после сжатия разговоров — или добавьте сами.</p>
        <div class="f">
          <span class="ctl">
            <button class="btn" type="button" disabled={busy} onclick={() => edit("family", "")}>Добавить</button>
          </span>
        </div>
      {/if}
    </div>
  </section>

  {#if !settings.people}
  <section class="sec">
    <div class="sec-h"><h2>Конспект недавних разговоров</h2><p>{memory.summary_at ? "Обновлён " + summaryFormat.format(memory.summary_at * 1000) + "." : "Кто что сказал и когда — сжато."}</p></div>
    <div class="sec-b">
      {#if editor?.kind === "summary"}
        <form class={styles.editText} onsubmit={saveSummary} use:editorKeys>
          <textarea rows="10" aria-label="Конспект" bind:value={draft} use:focus disabled={working} readonly={scopeChanged}></textarea>
          {@render editorActions()}
        </form>
      {:else if memory.summary}
        <div class={styles.text}>{memory.summary}</div>
      {:else}
        <p class="muted">Пока пусто: появится после первого длинного разговора.</p>
      {/if}
      {#if editor?.kind !== "summary" && ((!settings.off && settings.active && archiveCount) || memory.summary)}
        <div class="f">
          <label for="mem-compact">Конспект</label>
          <span class="ctl">
            {#if memory.summary}
              <button class="btn" type="button" disabled={busy} onclick={() => edit("summary", memory.summary)}>Изменить</button>
            {/if}
            {#if !settings.off && settings.active && archiveCount}
              <button id="mem-compact" class="btn" type="button" disabled={busy || hasMemoryDraft()} onclick={compact}>Обновить сейчас</button>
            {/if}
          </span>
        </div>
      {/if}
    </div>
  </section>
  {/if}

  {#if !settings.people && chronicle.length}
    <section class="sec">
      <div class="sec-h"><h2>Летопись</h2><p>Разговоры старше архива, сжатые по месяцам.</p></div>
      <div class="sec-b">
        {#each chronicle as item (item.month)}
          {#if editor?.kind === "month" && editor.key === item.month}
            <form class={styles.month} onsubmit={(event) => saveMonth(event, item.month)} use:editorKeys>
              <div class={styles.monthHeading}><b>{item.label}</b></div>
              <div class={styles.editText}>
                <textarea rows="8" aria-label="Текст летописи" bind:value={draft} use:focus disabled={working} readonly={scopeChanged}></textarea>
                {@render editorActions(true)}
              </div>
            </form>
          {:else}
            <div class={styles.month}>
              <div class={styles.monthHeading}>
                <b>{item.label}</b><small>{item.turns} {plural(item.turns, "реплика", "реплики", "реплик")}</small>
                <button class={["ib", styles.push]} type="button" aria-label="Изменить" disabled={busy}
                  onclick={(event) => { event.preventDefault(); edit("month", item.text, item.month); }}>{@html icon("edit")}</button>
                <button class="ib danger" type="button" aria-label="Удалить" disabled={busy || !!editor}
                  onclick={(event) => deleteMonth(event, item.month)}>{@html icon("trash")}</button>
              </div>
              <div class={styles.text}>{item.text}</div>
            </div>
          {/if}
        {/each}
      </div>
    </section>
  {/if}

  {#if !settings.people}
  {#key profileScope}
    <Archive bind:this={archiveView} {busy} {run} {profileScope} {scopeChanged} onscopeconflict={() => { scopeConflict = true; }} onforget={loadMemory} />
  {/key}
  {/if}

  {#if !settings.people}
  <section class="sec">
    <div class="sec-h"><h2>Начать заново</h2></div>
    <div class="sec-b">
      <div class="f">
        <label for="mem-new">Новый чат</label>
        <button id="mem-new" class="btn" type="button" disabled={busy || !(memory.turns || memory.summary)}
          onclick={() => resetChat(false)}>Начать</button>
        <small>Джарвис забудет конспект и недавние реплики. Досье и архив останутся.</small>
      </div>
      <div class="f">
        <label for="mem-wipe">Стереть всю память</label>
        <button id="mem-wipe" class="btn ghost danger" type="button" disabled={busy || !(archiveCount || facts.length || memory.summary)}
          onclick={() => resetChat(true)}>Стереть</button>
        <small>Удалит досье, конспект, летопись и архив без возврата.</small>
      </div>
    </div>
  </section>
  {/if}
{/if}
