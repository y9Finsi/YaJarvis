<script>
  import { untrack } from "svelte";
  import { ambientConsentFields, ambientConsentScope } from "./optionalCapabilities.js";
  import ProactiveEvents from "#components/ProactiveEvents.svelte";
  import { toast } from "#helpers/core.js";
  import { ambientStopPending, stopAmbientFromPanel } from "#state/ambientControl.js";
  import { trackDraft } from "#helpers/drafts.js";
  import { acceptAmbientSetupState, reload, speaker } from "#state/panelState.js";
  import {
    AMBIENT_FACT_MAX_LEN,
    AMBIENT_MAX_TTL_MINUTES,
    AMBIENT_MIN_TTL_MINUTES,
    ambientStateLabel,
    ambientSttOptions,
    approvedPublicFacts,
    capabilityReason,
    enableAmbient,
    getAmbientFacts,
    hasAmbientCapability,
    hasVoskLanSetup,
    isAmbientActive,
    isSilentPilot,
    normalizeVoskLanEndpoint,
    pauseReasonLabel,
    revokeAmbientFact,
    saveAmbientFact,
    saveVoskLanEndpoint,
    sendAmbientFeedback,
    tinyAsrSetup, installTinyAsrPackage, testTinyAsrPackage,
    localTtsSetup, installLocalTtsPackage, testLocalTtsPackage,
  } from "./ambientApi.js";

  const dayMs = 86_400_000;
  let { showFacts = false } = $props();
  let state = $derived($speaker);
  let ambientCap = $derived(state?.capabilities?.ambient);
  let ambientContract = $derived(ambientCap?.version === "1.0");
  let supported = $derived(hasAmbientCapability(state));
  let ambient = $derived(state?.ambient);
  let silentPilot = $derived(isSilentPilot(state));
  let audibleAvailable = $derived(ambientCap?.audible === true);
  let audibleBlockers = $derived(Array.isArray(ambientCap?.audible_blockers)
    ? ambientCap.audible_blockers.filter((reason) =>
      ["local_tts_unavailable", "local_stt_unavailable", "local_decision_unavailable"].includes(reason))
    : []);
  const audibleReason = {
    local_stt_unavailable: "Проверенный локальный распознаватель RNNT/TinyASR не доступен на этой колонке.",
    local_tts_unavailable: "Локальный русский голос ещё не установлен или не прошёл офлайн-проверку.",
    local_decision_unavailable: "Локальный выбор реплик в Jarvis Brain Ext выключен или недоступен.",
  };
  let audibleRequested = $state(false);
  let running = $derived(isAmbientActive(state));
  let focused = $derived(state?.manual_focus?.active === true);
  let sttOptions = $derived(ambientSttOptions(state));
  let activeSttLabel = $derived(sttOptions.find((p) => p.id === ambient?.stt_provider)?.name || ambient?.stt_provider || "не указан");
  let explicitPauseReason = $derived(
    ambientContract && ambient?.pause_reason && !["none", "disabled"].includes(ambient.pause_reason) && ["paused", "disabled"].includes(ambient?.state)
      ? pauseReasonLabel(ambient.pause_reason)
      : ""
  );
  let badgeText = $derived(
    !ambientContract ? "не поддерживается" :
      supported || ambient ? ambientStateLabel(ambient, supported) : "не подключено"
  );
  let profileId = $derived(state?.profiles?.find((p) => p.id === state?.active)?.id || "");
  let ttlMinutes = $state(30);
  let consentAck = $state(false);
  let selectedStt = $state("");
  let sttRoute = $derived(sttOptions.find((p) => p.id === selectedStt));
  let busy = $state(false);
  let tiny = $derived(tinyAsrSetup(state));
  let tinyFile = $state(null);
  let tinyConfirm = $state(false);
  let tinyResult = $state(null);
  async function tinyInstall() {
    if (busy || running || !tinyConfirm || !tinyFile) return;
    busy=true;consentAck=false;selectedStt="";tinyResult=null;
    try {const result=await installTinyAsrPackage(state,tinyFile,true,tiny?.state!=="package_missing");
      if(!acceptAmbientSetupState(result)) throw new Error("Не удалось обновить состояние панели.");
      tinyFile=null;toast("TinyASR установлен. Фон не включён; сначала офлайн-проверка.");}
    catch(e){toast(e.message,true);}finally{tinyConfirm=false;busy=false;}
  }
  async function tinyTest() {
    if (busy || running || !tinyConfirm) return;
    busy=true;consentAck=false;selectedStt="";tinyResult=null;
    try {const result=await testTinyAsrPackage(state,true);if(!acceptAmbientSetupState(result)) throw new Error("Не удалось обновить состояние панели.");
      tinyResult=result.test;toast(result.test.pass?"Офлайн-проверка пройдена. Фон остаётся выключенным.":"TinyASR не прошёл пределы времени или памяти.",!result.test.pass);}
    catch(e){toast(e.message,true);}finally{tinyConfirm=false;busy=false;}
  }

  let tts = $derived(localTtsSetup(state));
  let ttsFile = $state(null);
  let ttsConfirm = $state(false);
  let ttsResult = $state(null);
  async function ttsInstall() {
    if (busy || running || !ttsConfirm || !ttsFile) return;
    busy=true;consentAck=false;selectedStt="";ttsResult=null;
    try {const result=await installLocalTtsPackage(state,ttsFile,true,tts?.state!=="package_missing");
      if(!acceptAmbientSetupState(result)) throw new Error("Не удалось обновить состояние панели.");
      ttsFile=null;toast("Локальный голос установлен. Фон не включён; сначала офлайн-проверка.");}
    catch(e){toast(e.message,true);}finally{ttsConfirm=false;busy=false;}
  }
  async function ttsTest() {
    if (busy || running || !ttsConfirm) return;
    busy=true;consentAck=false;selectedStt="";ttsResult=null;
    try {const result=await testLocalTtsPackage(state,true);if(!acceptAmbientSetupState(result)) throw new Error("Не удалось обновить состояние панели.");
      ttsResult=result.test;toast(result.test.pass?"Офлайн-проверка пройдена. Фон остаётся выключенным.":"Локальный голос не прошёл офлайн-проверку.",!result.test.pass);}
    catch(e){toast(e.message,true);}finally{ttsConfirm=false;busy=false;}
  }

  let voskSetup = $derived(hasVoskLanSetup(state));
  let savedVoskEndpoint = $derived(state?.capabilities?.ambient?.vosk_lan_endpoint || "");
  let draftVoskEndpoint = $state(null);
  let normalizedVoskEndpoint = $derived(normalizeVoskLanEndpoint(draftVoskEndpoint ?? savedVoskEndpoint));
  let voskChanged = $derived(draftVoskEndpoint !== null && (normalizedVoskEndpoint ?? "") !== savedVoskEndpoint);
  let voskInvalid = $derived(normalizedVoskEndpoint === undefined);
  let voskSetupError = $state("");
  let feedbackBusy = $state(false);
  let factsSnapshot = $state.raw(null);
  let facts = $derived(approvedPublicFacts(factsSnapshot, profileId, Date.now()));
  let factsError = $state("");
  let factsLoading = $state(false);
  let factLine = $state("");
  let factTopic = $state("");
  let factSource = $state("");
  let factDays = $state(30);
  let factBusy = $state(false);
  let factsRequest = 0;
  let validFactDays = $derived(Number.isInteger(factDays) && factDays >= 1 && factDays <= 365);

  $effect(() => {
    if (showFacts && supported) {
      return trackDraft(() => !!(factLine.trim() || factTopic.trim() || factSource.trim()));
    }
  });

  $effect(() => {
    if (voskSetup) return trackDraft(() => draftVoskEndpoint !== null && (voskChanged || voskInvalid));
  });

  let consentRouteFingerprint;
  let baseConsentScope = $derived(ambientConsentScope(state, sttRoute, savedVoskEndpoint, focused));
  let canSelectAudible = $derived(audibleAvailable && (Array.isArray(ambientCap?.audible_routes) ? ambientCap.audible_routes.includes(selectedStt) : ambientCap?.audible_route === selectedStt));
  let consentScope = $derived(baseConsentScope && `${baseConsentScope}|${audibleRequested ? "audible" : "quiet"}`);
  $effect(() => { if (!canSelectAudible && audibleRequested) audibleRequested = false; });
  let acknowledgedConsentScope = $state("");
  let consentFields = $derived(ambientConsentFields(state, sttRoute));
  let hasCurrentConsent = $derived(!!consentScope && consentAck && acknowledgedConsentScope === consentScope);
  $effect(() => {
    const next = consentScope;
    if (consentRouteFingerprint !== next) {
      consentRouteFingerprint = next;
      consentAck = false;
      acknowledgedConsentScope = "";
    }
  });

  async function refreshVoskSetup() {
    if (busy) return;
    busy = true;
    try {
      await reload();
      draftVoskEndpoint = null;
      voskSetupError = "";
      consentAck = false;
      selectedStt = "";
    } catch (error) {
      voskSetupError = error.message || "Не удалось обновить настройки Vosk.";
    } finally { busy = false; }
  }

  async function configureVosk(value) {
    if (!voskSetup || busy) return;
    busy = true;
    voskSetupError = "";
    // Any destination edit requires a fresh, explicit consent action; never
    // restart ambient or retain the old selected route/consent automatically.
    consentAck = false;
    selectedStt = "";
    try {
      const result = await saveVoskLanEndpoint(state, value);
      if (!acceptAmbientSetupState(result)) throw new Error("Не удалось обновить состояние панели.");
      draftVoskEndpoint = null;
      toast(result.endpoint ? "Адрес Vosk сохранён. Фон автоматически не запускается." : "Адрес Vosk удалён. Фон автоматически не запускается.");
    } catch (error) {
      voskSetupError = error.message || "Не удалось изменить адрес Vosk.";
      // A server-side write error may still have stopped the previous grant.
      // Refresh status instead of guessing that ambient is unchanged.
      try { await reload(); } catch { /* offline banner and error remain */ }
    } finally {
      busy = false;
    }
  }

  // Use the active profile and capability as the only dependencies. Normal
  // journal ticks must not refetch facts or reset the form.
  $effect(() => {
    if (!supported || !showFacts || !profileId) return;
    untrack(() => void loadFacts());
    return () => { factsRequest++; };
  });

  async function loadFacts() {
    if (!supported || !showFacts || !profileId) return;
    const seq = ++factsRequest;
    factsLoading = true;
    factsError = "";
    try {
      const data = await getAmbientFacts(state);
      if (seq === factsRequest) factsSnapshot = data;
    } catch (error) {
      if (seq === factsRequest) {
        factsSnapshot = null;
        factsError = error.message || "Не удалось загрузить одобренные формулировки";
      }
    } finally {
      if (seq === factsRequest) factsLoading = false;
    }
  }

  async function handleEnable() {
    if (!supported || running || busy || focused || !hasCurrentConsent || !consentFields) return;
    busy = true;
    try {
      if (voskChanged || voskInvalid || voskSetupError) throw new Error("Сохраните или отмените настройку Vosk перед выдачей согласия.");
      await enableAmbient(state, {
        ttl_minutes: ttlMinutes,
        consent_ack: hasCurrentConsent,
        stt_provider: selectedStt,
        audible: audibleRequested,
        ...consentFields,
      });
      await reload();
      if (isAmbientActive($speaker)) toast($speaker.ambient?.audible ? "Разрешено временное участие вслух" : "Разрешена временная тихая проверка");
      else toast("Ядро не подтвердило включение фона", true);
    } catch (error) {
      toast(error.message, true);
    } finally {
      consentAck = false;
      busy = false;
    }
  }

  function handleStop() {
    consentAck = false;
    return stopAmbientFromPanel();
  }

  async function sendRating(rating) {
    if (!supported || feedbackBusy) return;
    feedbackBusy = true;
    try {
      await sendAmbientFeedback(state, { rating, ts_ms: Date.now() });
      toast("Оценка сохранена (без текста разговора)");
    } catch (error) {
      toast(error.message, true);
    } finally {
      feedbackBusy = false;
    }
  }

  async function addFact(event) {
    event.preventDefault();
    if (!supported || factBusy || !validFactDays) return;
    factBusy = true;
    try {
      await saveAmbientFact(state, {
        profile: profileId,
        topic: factTopic,
        line: factLine,
        source_ref: factSource,
        audience_scope: "public",
        expires_at_ms: Date.now() + factDays * dayMs,
      });
      factLine = "";
      factTopic = "";
      factSource = "";
      await loadFacts();
      toast("Формулировка одобрена");
    } catch (error) {
      toast(error.message, true);
    } finally {
      factBusy = false;
    }
  }

  async function revokeFact(id) {
    if (!supported || factBusy) return;
    factBusy = true;
    try {
      await revokeAmbientFact(state, id);
      await loadFacts();
      toast("Разрешение отозвано");
    } catch (error) {
      toast(error.message, true);
    } finally {
      factBusy = false;
    }
  }
</script>

<ProactiveEvents />
<section class="q-section" aria-label="Участие в разговоре">
  <div class="q-section-head">
    <h2 class="q-section-title">Участие в разговоре</h2>
    <span class="q-badge" class:ok={supported && ambient?.state === "active"} class:warn={ambientContract && ((!supported && running) || ambient?.state === "paused")}>
      {badgeText}
    </span>
  </div>

  {#if ambientContract && ambientCap.mode === "silent_pilot" && !audibleAvailable}
    <p class="q-muted">Участие вслух сейчас недоступно. Тихая проверка никогда не озвучивает реплики.</p>
    {#each audibleBlockers as reason (reason)}
      <p class="q-small">{audibleReason[reason]}</p>
    {/each}
    <p class="q-muted">Для фоновых голосовых уведомлений используйте «События без фонового микрофона» выше.</p>
  {/if}

  {#if tiny}
    <div class="q-panel" aria-label="Локальное распознавание TinyASR">
      <h3>TinyASR · русский язык</h3>
      <p class="q-small">{tiny.state === "ready" ? "Офлайн-проверка пройдена" : tiny.state === "selftest_required" ? "Пакет установлен, ожидается офлайн-проверка" : "Пакет не установлен"}. Проверка распознаёт только встроенную синтетическую фразу, без микрофона и без отправки звука или текста.</p>
      <label class="q-field-row">Пакет TinyASR ({Math.round(tiny.bytes / 1024 / 1024)} МиБ)
        <input type="file" accept=".tinyasr" disabled={busy || running || tiny.maintenance_busy} onchange={(e)=>{tinyFile=e.currentTarget.files?.[0] || null;tinyConfirm=false;}} />
      </label>
      <label class="q-check"><input type="checkbox" bind:checked={tinyConfirm} disabled={busy || running || tiny.maintenance_busy} />
        <span>Подтверждаю {tinyFile ? (tiny.state==="package_missing" ? "установку пакета" : "замену пакета с сохранением прежней копии") : "офлайн-проверку синтетической фразы"}. Фоновый режим не включается.</span></label>
      <div class="q-section-actions">
        {#if tinyFile}<button type="button" class="q-btn" disabled={busy || running || tiny.maintenance_busy || !tinyConfirm || tinyFile.size!==tiny.bytes} onclick={tinyInstall}>Установить пакет</button>
        {:else if tiny.state!=="package_missing"}<button type="button" class="q-btn" disabled={busy || running || tiny.maintenance_busy || !tinyConfirm} onclick={tinyTest}>Проверить офлайн</button>{/if}
      </div>
      {#if tiny.memory_headroom === false}<p class="q-small">Сейчас недостаточно свободной оперативной памяти для TinyASR.</p>{/if}
      {#if tinyResult || tiny.metrics}<p class="q-small" role="status">Проверка: {(tinyResult || tiny.metrics).wall_ms} мс; память: {(tinyResult || tiny.metrics).rss_kib ?? "—"} КиБ.</p>{/if}
    </div>
  {/if}
  {#if tts}
    <div class="q-panel" aria-label="Локальное распознавание eSpeak NG (русский)">
      <h3>eSpeak NG (русский) · русский язык</h3>
      <p class="q-small">{tts.state === "ready" ? "Офлайн-проверка пройдена" : tts.state === "selftest_required" ? "Пакет установлен, ожидается офлайн-проверка" : "Пакет не установлен"}. Проверка синтезирует только встроенное уведомление в оперативную память, без воспроизведения и без микрофона.</p>
      <label class="q-field-row">Пакет eSpeak NG (русский) ({Math.round(tts.bytes / 1024 / 1024)} МиБ)
        <input type="file" accept=".ttsasr" disabled={busy || running || tts.maintenance_busy} onchange={(e)=>{ttsFile=e.currentTarget.files?.[0] || null;ttsConfirm=false;}} />
      </label>
      <label class="q-check"><input type="checkbox" bind:checked={ttsConfirm} disabled={busy || running || tts.maintenance_busy} />
        <span>Подтверждаю {ttsFile ? (tts.state==="package_missing" ? "установку пакета" : "замену пакета с сохранением прежней копии") : "офлайн-проверку синтеза без воспроизведения"}. Фоновый режим не включается.</span></label>
      <div class="q-section-actions">
        {#if ttsFile}<button type="button" class="q-btn" disabled={busy || running || tts.maintenance_busy || !ttsConfirm || ttsFile.size!==tts.bytes} onclick={ttsInstall}>Установить пакет</button>
        {:else if tts.state!=="package_missing"}<button type="button" class="q-btn" disabled={busy || running || tts.maintenance_busy || !ttsConfirm} onclick={ttsTest}>Проверить офлайн</button>{/if}
      </div>
      {#if tts.memory_headroom === false}<p class="q-small">Сейчас недостаточно свободной оперативной памяти для eSpeak NG (русский).</p>{/if}
      {#if ttsResult || tts.metrics}<p class="q-small" role="status">Проверка: {(ttsResult || tts.metrics).wall_ms} мс; образцы: {(ttsResult || tts.metrics).samples ?? "—"}, частота: {(ttsResult || tts.metrics).rate ?? "—"} Гц.</p>{/if}
    </div>
  {/if}

  {#if !supported}
    <div class="q-panel">
      <p class="q-muted">
        {#if !ambientContract}
          Фоновый режим не поддерживается в этой версии ядра.
        {:else}
          {capabilityReason(state, "ambient", "Фоновый режим пока не подключён.")}
        {/if}
      </p>
      {#if ambientContract && ambientCap.local_decision_ready === false}
        <p class="q-small">Для тихой проверки также нужен локальный выбор реплик. <a href="/plugins/jarvis-brain-ext">Настройки Jarvis Brain Ext</a></p>
      {/if}
      {#if ambientContract && ambient?.error}
        <p class="q-small q-err-text" role="alert">{ambient.error}</p>
      {/if}
      {#if explicitPauseReason}
        <p class="q-small">Причина: {explicitPauseReason}.</p>
      {/if}
      {#if running}
        <p class="q-small">
          Маршрут STT: {activeSttLabel}.
          {#if ambient?.grant_expires_at_ms}
            Согласие действует до {new Date(ambient.grant_expires_at_ms).toLocaleString("ru-RU")}.
          {/if}
        </p>
        <p class="q-small">Разрешение можно отозвать даже при недоступном провайдере.</p>
        <div class="q-section-actions">
          <button type="button" class="q-btn danger" disabled={$ambientStopPending} onclick={handleStop}>Остановить</button>
        </div>
      {/if}
    </div>
  {:else}
    <div class="q-panel">
      {#if ambient?.audible}
        <p class="q-small" role="status">Участие вслух разрешено: новая речь обрабатывается локально, без записи. При новых участниках остановите режим и подтвердите согласие заново.</p>
      {:else if silentPilot}
        <p class="q-small">Тихая проверка не озвучивает реплики. Участие вслух требует отдельного согласия и обеих локальных моделей.</p>
      {/if}
      {#if ambientContract && ambient?.error}
        <p class="q-small q-err-text" role="alert">{ambient.error}</p>
      {/if}
      {#if explicitPauseReason}
        <p class="q-small">Причина: {explicitPauseReason}.</p>
      {/if}
      {#if running}
        <p class="q-small">
          Маршрут STT: {activeSttLabel}.
          {#if ambient?.grant_expires_at_ms}
            Согласие действует до {new Date(ambient.grant_expires_at_ms).toLocaleString("ru-RU")}.
          {/if}
        </p>
        <div class="q-section-actions">
          <button type="button" class="q-btn danger" disabled={busy || $ambientStopPending} onclick={handleStop}>Остановить</button>
        </div>
      {:else if focused}
        <p class="q-small">Фокус активен. Завершите паузу и заново подтвердите согласие для включения фонового режима.</p>
      {:else if sttOptions.length > 0}
        <div class="q-field-row">
          <label for="q-amb-stt">Куда передаётся речь (STT)</label>
          <select id="q-amb-stt" class="q-input" bind:value={selectedStt} disabled={busy} onchange={() => { consentAck = false; }}>
            <option value="">Выберите маршрут</option>
            {#each sttOptions as opt (opt.id)}
              <option value={opt.id}>{opt.name}{opt.destination ? ` · ${opt.destination}` : ""}</option>
            {/each}
          </select>
        </div>
        <div class="q-field-row">
          <label for="q-amb-ttl">Срок согласия, мин</label>
          <input id="q-amb-ttl" class="q-input" type="number" min={AMBIENT_MIN_TTL_MINUTES} max={AMBIENT_MAX_TTL_MINUTES}
            bind:value={ttlMinutes} disabled={busy} oninput={() => { consentAck = false; }} />
        </div>
        {#if canSelectAudible}
          <label class="q-check">
            <input type="checkbox" bind:checked={audibleRequested} disabled={busy} />
            <span>Разрешить публичные комментарии вслух локальным голосом</span>
          </label>
        {/if}
        <label class="q-check">
          <input type="checkbox" bind:checked={consentAck} disabled={busy || !consentFields || voskChanged || voskInvalid || !!voskSetupError}
            onchange={(event) => { acknowledgedConsentScope = event.currentTarget.checked ? consentScope : ""; }} />
          <span>Все присутствующие уведомлены и согласны на временное распознавание новой речи выбранным STT{audibleRequested ? " и комментарии вслух" : ""}.</span>
        </label>
        {#if sttRoute && !consentFields}
          <p class="q-small">Не удалось подтвердить текущий профиль и маршрут согласия. Обновите состояние панели; фон пока включить нельзя.</p>
        {/if}
        {#if silentPilot}
          <p class="q-muted">Для локального решения используется недавний распознанный текст только в оперативной памяти (до 60 с). Он не записывается и не отправляется по сети.</p>
        {/if}
        <p class="q-muted">Используется один маршрут, без перебора провайдеров. При обнаруженной смене аудитории потребуется новое согласие. После перезагрузки фон выключен.</p>
        <div class="q-section-actions">
          <button type="button" class="q-btn primary"
            disabled={busy || voskChanged || voskInvalid || !!voskSetupError || !hasCurrentConsent || !sttRoute || !Number.isInteger(ttlMinutes) || ttlMinutes < AMBIENT_MIN_TTL_MINUTES || ttlMinutes > AMBIENT_MAX_TTL_MINUTES}
            onclick={handleEnable}>{audibleRequested ? "Включить участие вслух" : "Начать тихую проверку"}</button>
        </div>
      {:else}
        <p class="q-muted">Нет доступного маршрута распознавания. Фон включить нельзя.</p>
      {/if}
      {#if ambient?.limits}
        <p class="q-muted">
          Пауза: {ambient.limits.pause_trigger_ms ?? "—"} мс · окно речи: {ambient.limits.window_seconds ?? "—"} с.
          {#if !silentPilot} Не более {ambient.limits.max_comments_per_hour ?? "—"} комментариев в час.{/if}
        </p>
      {/if}
    </div>

    {#if !silentPilot || ambient?.audible}
    <div class="q-panel">
      <h3 class="q-section-title">Оценить комментарий</h3>
      <p class="q-muted">Оценка и время, без текста или аудио.</p>
      <div class="q-section-actions">
        <button type="button" class="q-btn" disabled={feedbackBusy} onclick={() => sendRating("good")}>К месту</button>
        <button type="button" class="q-btn" disabled={feedbackBusy} onclick={() => sendRating("bad")}>Не туда</button>
        <button type="button" class="q-btn" disabled={feedbackBusy} onclick={() => sendRating("interrupted")}>Перебил</button>
      </div>
    </div>

    {/if}

    {#if showFacts && profileId}
      <div class="q-panel">
        <div class="q-section-head">
          <h3 class="q-section-title">Одобренные формулировки памяти</h3>
          <button type="button" class="q-btn" onclick={loadFacts} disabled={factBusy || factsLoading}>Обновить</button>
        </div>
        <p class="q-muted">Короткие фразы для активного ассистента, которые можно произносить при гостях. Не добавляйте личное. Список хранится до перезапуска, если ядро не настроено на его сохранение.</p>
        {#if factsLoading}
          <p class="q-muted" role="status">Загрузка…</p>
        {:else if factsError}
          <p class="q-small q-err-text" role="alert">Ошибка загрузки: {factsError}</p>
          <div class="q-section-actions">
            <button type="button" class="q-btn" onclick={loadFacts} disabled={factBusy || factsLoading}>Повторить</button>
          </div>
        {:else if facts.length}
          <div class="q-fact-list">
            {#each facts as f (f.id)}
              <div class="q-fact-row">
                <div class="q-fact-body">
                  <span>{f.line}</span>
                  <small class="q-muted">{f.topic} · до {new Date(f.expires_at_ms).toLocaleString("ru-RU")}</small>
                </div>
                <button type="button" class="q-btn danger" disabled={factBusy} onclick={() => revokeFact(f.id)}>Отозвать</button>
              </div>
            {/each}
          </div>
        {:else}
          <p class="q-muted">Нет одобренных публичных формулировок.</p>
        {/if}
        <form class="q-fact-form" onsubmit={addFact}>
          <div class="q-field-row">
            <label for="q-fact-line">Публичная формулировка</label>
            <input id="q-fact-line" class="q-input" type="text" maxlength={AMBIENT_FACT_MAX_LEN} required bind:value={factLine} disabled={factBusy} />
          </div>
          <div class="q-field-row">
            <label for="q-fact-topic">Тема</label>
            <input id="q-fact-topic" class="q-input" type="text" maxlength="128" required bind:value={factTopic} disabled={factBusy} />
          </div>
          <div class="q-field-row">
            <label for="q-fact-source">Источник (короткая метка, а не стенограмма)</label>
            <input id="q-fact-source" class="q-input" type="text" maxlength="128" required bind:value={factSource} disabled={factBusy} />
          </div>
          <div class="q-field-row">
            <label for="q-fact-expiry">Срок действия, дней</label>
            <input id="q-fact-expiry" class="q-input" type="number" min="1" max="365" required bind:value={factDays} disabled={factBusy} />
          </div>
          <div class="q-section-actions">
            <button type="submit" class="q-btn" disabled={factBusy || !factLine.trim() || !factTopic.trim() || !factSource.trim() || !validFactDays}>Одобрить для всех</button>
          </div>
        </form>
      </div>
    {/if}
  {/if}

  {#if voskSetup}
    <details class="q-panel q-vosk-details" open={draftVoskEndpoint !== null || voskInvalid || !!voskSetupError}>
      <summary class="q-vosk-summary">Домашний Vosk (необязательно)</summary>
      <form class="q-vosk-form" onsubmit={(e) => { e.preventDefault(); if (!voskInvalid && voskChanged) void configureVosk(normalizedVoskEndpoint); }}>
        <p class="q-small">Адрес вашего сервера распознавания в домашней сети. При отдельном включении пилота звук (PCM) передаётся по LAN без шифрования и TLS. Убедитесь, что сервер принадлежит вам и вы согласны с такой передачей.</p>
        <div class="q-field-row">
          <label for="q-vosklocal">Локальный IPv4 и порт 2700</label>
          <input id="q-vosklocal" class="q-input" type="text" maxlength="21"
            placeholder="IPv4:2700" autocomplete="off" spellcheck="false"
            value={draftVoskEndpoint ?? savedVoskEndpoint} disabled={busy}
            oninput={(e) => { draftVoskEndpoint = e.currentTarget.value; consentAck = false; selectedStt = ""; }} />
        </div>
        {#if voskInvalid}<p class="q-err-text" role="status">Введите локальный IPv4:2700, без URL или имени хоста.</p>{/if}
        {#if voskSetupError}<p class="q-err-text" role="alert">{voskSetupError}</p>{/if}
        <p class="q-muted">Сохранение меняет только настройку, без проверки соединения, записи или передачи звука. Изменение адреса отзывает прежнее разрешение на фон. Пилот запускается только отдельным действием после согласия.</p>
        <div class="q-section-actions">
          <button type="submit" class="q-btn" disabled={busy || voskInvalid || !voskChanged}>Сохранить адрес</button>
          <button type="button" class="q-btn danger" disabled={busy || !savedVoskEndpoint} onclick={() => configureVosk(null)}>Удалить адрес</button>
          {#if voskSetupError}
            <button type="button" class="q-btn" disabled={busy} onclick={refreshVoskSetup}>Перечитать настройки</button>
          {:else if draftVoskEndpoint !== null}
            <button type="button" class="q-btn" disabled={busy} onclick={() => { draftVoskEndpoint = null; }}>Отменить правку</button>
          {/if}
        </div>
      </form>
    </details>
  {/if}
</section>

<style>
  .q-vosk-details { gap: 12px; }
  .q-vosk-summary { cursor: pointer; font-size: 14px; font-weight: 500; color: var(--q-text); min-height: 28px; display: flex; align-items: center; }
  .q-vosk-form { display: flex; flex-direction: column; gap: 12px; padding-top: 8px; border-top: 1px solid var(--q-border); }
  .q-muted, .q-small { font-size: 13px; line-height: 19px; overflow-wrap: anywhere; }
  .q-badge { flex: none; white-space: nowrap; }
</style>
