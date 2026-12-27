<script>
  import { untrack, getContext } from "svelte";
  const choose = getContext("openAssistantPicker");
  import { uiView } from "#components/QuasarView/viewMode.js";
  import { api, icon, tip } from "#helpers/core.js";
  import { avatar, profileWakeWords } from "#state/panelState.js";
  import styles from "./ProfileBasics.module.css";

  // Цвет ассистента: значок в списке и кольцо колонки, когда он слушает и отвечает.
  const colors = [[1, "#4fd1c5"], [2, "#3ddc84"], [3, "#ffb020"], [4, "#ff4d8d"], [5, "#00b4ff"], [6, "#b04dff"]];
  let {
    tabs,
    visible,
    initial,
    prompts,
    dot = false,
    wakeProfiles = [],
    allProfiles = [],
    profileId = "",
    standalone = {},
    wakeTraining = false,
    isNew,
    active,
    onedit,
    ring = "",
    previewAvailable = false,
    onlight = () => {},
  } = $props();
  let ringColor = $state(untrack(() => ring || ""));

  function chooseRing(next, show) {
    if (next !== ringColor) {
      ringColor = next;
      onlight({ listening: next, thinking: next, speaking: next });
    }
    if (show && previewAvailable) {
      void api("POST", "/api/leds/preview", { mode: "listening", color: next }).catch(() => {});
    }
  }

  function chooseColor(index, hex) {
    edit("color", index);
    chooseRing(hex, true);
  }
  let draft = $state({
    ...untrack(() => initial),
    wake_words: [...untrack(() => initial.wake_words || [])],
  });
  let savedName = $state(untrack(() => initial.name));

  function edit(field, value) {
    if (draft[field] === value) return;
    draft[field] = value;
    onedit({ [field]: value });
  }

  function wakeOwner(value) {
    if (!value) return null;
    return (allProfiles || []).find((p) => p.id !== profileId && profileWakeWords(p).includes(value)) || null;
  }

  function toggleWakeWord(value, checked) {
    const current = Array.isArray(draft.wake_words) ? draft.wake_words : [];
    const next = checked
      ? (current.includes(value) ? current : [...current, value])
      : current.filter((item) => item !== value);
    draft.wake_words = next;
    onedit({ wake_words: next });
  }

  let wakeOptions = $derived.by(() => {
    const selected = new Set(draft.wake_words || []);
    const customList = (wakeProfiles || []).filter((w) => w.id);
    const knownCustom = new Set(customList.map((w) => "profile:" + w.id));
    const options = [
      { value: "jarvis", label: "Джарвис", tag: "", available: true, needStandalone: false },
      {
        value: "alice",
        label: "Алиса",
        tag: "",
        available: Boolean(standalone?.alice_wake_available),
        needStandalone: !standalone?.vqe_socket,
      },
      {
        value: "yandex",
        label: "Яндекс",
        tag: "",
        available: Boolean(standalone?.yandex_wake_available),
        needStandalone: !standalone?.vqe_socket,
      },
      ...customList.map((wp) => ({
        value: "profile:" + wp.id,
        label: wp.phrase,
        tag: "своё слово",
        available: true,
        needStandalone: false,
      })),
    ];
    for (const val of draft.wake_words || []) {
      if (val.startsWith("profile:") && !knownCustom.has(val)) {
        options.push({
          value: val,
          label: val,
          tag: "модель не найдена",
          available: false,
          needStandalone: false,
        });
      }
    }
    return options.map((opt) => {
      const checked = selected.has(opt.value);
      const owner = wakeOwner(opt.value);
      const disabled = Boolean(owner) || (!checked && !opt.available);
      return { ...opt, checked, owner, disabled };
    });
  });

  export function updateSavedName(name, updateDraft) {
    savedName = name;
    if (updateDraft) draft.name = name;
  }

  export function updateSavedWakeWords(wakeWords) {
    draft.wake_words = Array.isArray(wakeWords) ? [...wakeWords] : [];
  }
</script>

{#snippet colorField()}
    <div class="f">
      <label for="p-color">Цвет {@html tip("Цвет значка в списке и кольца колонки, когда этот ассистент слушает и отвечает. Нажмите цвет — колонка покажет его на 3 секунды.")}</label>
      <div class="ctl colors" id="p-color" role="group" aria-label="Цвет ассистента">
        {#each colors as [color, hex] (color)}
          <button class={"av c" + color} class:on={draft.color === color && (!ringColor || ringColor === hex)} data-c={color} type="button"
            aria-label={"Цвет " + color} aria-pressed={draft.color === color} onclick={() => chooseColor(color, hex)}></button>
        {/each}
        <label class="swatch custom" class:on={!!ringColor && !colors.some(([, hex]) => hex === ringColor)} style:--c={ringColor || "#ffffff"}
          title="Свой цвет кольца">
          <input type="color" aria-label="Свой цвет кольца" value={ringColor || "#ffffff"}
            oninput={(event) => chooseRing(event.currentTarget.value, false)}
            onchange={(event) => chooseRing(event.currentTarget.value, true)}>
        </label>
      </div>
    </div>
{/snippet}

<header class="ph who" class:selectable={!isNew} class:quasar-profile={$uiView === "quasar" && !isNew}>
  {#if !isNew}<button class="profile-picker" type="button" aria-label="Выбрать ассистента" title={savedName} aria-haspopup="dialog" onclick={choose}></button>{/if}
  <span id="pav" class="ringbox">{@html avatar(draft, true)}</span>
  <div class="profile-title">
    <h1><span>{isNew ? "Новый ассистент" : savedName}</span></h1>
    <p class="sub">{isNew ? "Свой голос, модель и характер" : "Отзывается на свои слова активации"}</p>
  </div>
  {#if $uiView === "quasar" && !isNew}
    <a class="btn ghost quasar-create" href="/profiles/new">{@html icon("plus")} Новый</a>
  {/if}
</header>

{@render tabs()}
<section class="sec" id="profile-basics" class:hidden={!visible}>
  <div class="sec-h">
    <h2>Основное</h2>
    <p>Имя, характер и слова активации</p>
  </div>
  <div class="sec-b">
    <div class="f">
      <label for="p-name">Имя {@html tip("Как ассистент называется в списке слева. На слово активации не влияет.")}</label>
      <input id="p-name" type="text" maxlength="40" value={draft.name} placeholder="Например, Джарвис"
        oninput={(event) => edit("name", event.currentTarget.value)}>
    </div>
    {@render colorField()}
    <div class="f">
      <label for="p-prompt">Характер {@html tip("Системный промпт: кто такой Джарвис и как он общается. Характеры редактируются в разделе «Характеры».")}</label>
      <select id="p-prompt" disabled={dot} aria-describedby={dot ? "dot-prompt-note" : undefined} value={draft.prompt} onchange={(event) => edit("prompt", event.currentTarget.value)}>
        <option value="">Стандартный стиль</option>
        {#if draft.prompt && !prompts.some((prompt) => prompt.id === draft.prompt)}
          <option value={draft.prompt} disabled>Характер недоступен · стандартный стиль</option>
        {/if}
        {#each prompts as prompt (prompt.id)}
          <option value={prompt.id}>{prompt.name}</option>
        {/each}
      </select>
      {#if dot}
        <p id="dot-prompt-note" class="muted">У Dot свой характер в ChatGPT. Чтобы использовать выбранный здесь характер, откройте вкладку «Модель» и выберите GPT-Live.</p>
      {/if}
    </div>
    <div class="f">
      <span class="lbl">Слова активации {@html tip("Отметьте одно или несколько слов для этого ассистента. Одно слово нельзя назначить сразу двум ассистентам.")}</span>
      <div class={styles.wakeList} id="p-wake-words" role="group" aria-label="Слова активации">
        {#each wakeOptions as opt (opt.value)}
          <label class={[styles.wakeItem, opt.checked && styles.checked, opt.disabled && styles.disabled]}>
            <span class={styles.wakeMeta}>
              <span class={styles.wakeTitleRow}>
                <span class={styles.wakeTitle}>{opt.label}</span>
                {#if opt.tag}<span class={styles.wakeTag}>{opt.tag}</span>{/if}
              </span>
              {#if opt.owner}
                <span class={styles.wakeNote}>Занято: {opt.owner.name}</span>
              {:else if !opt.available}
                <span class={styles.wakeNote}>Модель не найдена на этой прошивке</span>
              {:else if opt.needStandalone}
                <span class={styles.wakeNote}>Нужен «Режим без Алисы» в разделе «Алиса и Джарвис»</span>
              {:else if opt.value.startsWith("profile:") && !wakeTraining}
                <span class={styles.wakeNote}>Включите плагин «Обучение слова», чтобы фраза работала</span>
              {/if}
            </span>
            <span class="sw">
              <input type="checkbox" checked={opt.checked} disabled={opt.disabled}
                onchange={(event) => toggleWakeWord(opt.value, event.currentTarget.checked)}>
              <span class="tr"></span>
            </span>
          </label>
        {/each}
      </div>
      {#if wakeOptions.some((opt) => opt.checked && opt.needStandalone)}
        <small class="muted">Включите «Режим без Алисы» в разделе «Алиса и Джарвис» и перезагрузите станцию, чтобы слово запускало выбранного ассистента.</small>
      {:else if wakeTraining}
        <small class="muted">Свои слова можно записать и обучить в разделе <a href="/plugins/training">Обучение слова</a>.</small>
      {:else}
        <small class="muted">Чтобы добавить своё слово активации, включите плагин «Обучение слова» в разделе «Подключения».</small>
      {/if}
    </div>
  </div>
</section>

<style>
  .quasar-create {position:relative;z-index:3;flex:none;margin-left:8px}
  @media (max-width:480px) {
    header.quasar-profile {width:100%;gap:10px}
    .quasar-profile .profile-title {flex:1;min-width:0}
    .quasar-profile .profile-title h1 {display:flex;align-items:center;gap:6px;min-width:0}
    .quasar-profile .profile-title h1 span {
      min-width:0;display:-webkit-box;-webkit-box-orient:vertical;-webkit-line-clamp:2;
      overflow:hidden;overflow-wrap:anywhere;
    }
    .quasar-profile .profile-title h1::after {flex:none;margin:0 2px 4px 0}
    .quasar-profile .quasar-create {margin-left:0;padding-inline:8px}
  }
</style>
