// UI-2/3 contract adapter. Use the same authenticated transport as the stock panel.
import { api, upload } from "#helpers/core.js";
import { ambientConsentFields } from "./optionalCapabilities.js";

export const AMBIENT_MIN_TTL_MINUTES = 1;
export const AMBIENT_MAX_TTL_MINUTES = 480;
export const AMBIENT_FACT_MAX_LEN = 240;

const VALID_RATINGS = new Set(["good", "bad", "interrupted"]);
const NEUTRAL_STATUSES = new Set(["info", "pending", "completed", "failed", "cancelled"]);
const AMBIENT_VERSION = "1.0";

const PAUSE_LABELS = {
  none: "без паузы",
  disabled: "выключен",
  grant_expired: "истёк срок разрешения",
  mic_muted: "микрофон выключен",
  dnd: "не беспокоить",
  night_mode: "ночной режим",
  focus: "фокус",
  call_active: "идёт звонок",
  private_mode: "приватный режим",
  dialog_active: "идёт диалог",
  media_playing: "играет медиа",
  alarm_ringing: "будильник",
  rate_limited: "пауза между комментариями",
  budget_exhausted: "исчерпан лимит",
  stt_unavailable: "STT недоступен",
  decision_unavailable: "плагин решения недоступен",
  waiting_for_context: "Ожидается допустимый контекст",
  network_route_unselected: "не выбран сетевой маршрут",
};

export function hasCapability(state, name) {
  return state?.capabilities?.[name]?.available === true;
}

export function capabilityReason(state, name, fallback) {
  const reason = state?.capabilities?.[name]?.reason;
  return typeof reason === "string" && reason.trim() ? reason : fallback;
}

function hasAmbientContract(state) {
  return state?.capabilities?.ambient?.version === AMBIENT_VERSION;
}

export function hasAmbientCapability(state) {
  return hasAmbientContract(state) && hasCapability(state, "ambient");
}

// Setup capability is independent of working recognition. In particular a
// previously unconfigured speaker may advertise setup with available:false.
export function hasVoskLanSetup(state) {
  const cap = state?.capabilities?.ambient;
  return cap?.version === AMBIENT_VERSION && cap.vosk_lan_setup === true;
}

export function normalizeVoskLanEndpoint(value) {
  if (value === null || (typeof value === "string" && !value.trim())) return null;
  if (typeof value !== "string") return undefined;
  const endpoint = value.trim();
  const match = /^(0|[1-9]\d{0,2})\.(0|[1-9]\d{0,2})\.(0|[1-9]\d{0,2})\.(0|[1-9]\d{0,2}):2700$/.exec(endpoint);
  if (!match) return undefined;
  const [a, b, c, d] = match.slice(1).map(Number);
  if ([a, b, c, d].some(n => n > 255)) return undefined;
  if (a !== 10 && a !== 127 && !(a === 172 && b >= 16 && b <= 31) && !(a === 192 && b === 168)) return undefined;
  return endpoint;
}

export async function saveVoskLanEndpoint(state, value, req = api) {
  if (!hasVoskLanSetup(state)) throw new Error("Настройка домашнего Vosk недоступна.");
  const endpoint = normalizeVoskLanEndpoint(value);
  if (endpoint === undefined) throw new Error("Укажите домашний IPv4-адрес с портом 2700, без URL или имени хоста.");
  const result = await req("PUT", "/api/ambient/vosk-lan", { endpoint });
  if (result?.ok !== true || result.endpoint !== endpoint ||
      result.capability?.version !== AMBIENT_VERSION || result.capability?.vosk_lan_setup !== true ||
      result.capability.vosk_lan_endpoint !== endpoint || !result.ambient) {
    throw new Error("Ядро не подтвердило адрес и обновлённый статус.");
  }
  return result;
}

export function tinyAsrSetup(state) {
  const info=state?.capabilities?.ambient?.tinyasr;
  return hasAmbientContract(state) && typeof info?.package === "string" && ["package_missing","selftest_required","ready"].includes(info.state) && Number.isInteger(info.bytes) && info.bytes>0 ? info : null;
}
export async function installTinyAsrPackage(state, file, confirmed, replace=false, req=upload){
  const info=tinyAsrSetup(state);
  if(!info || info.maintenance_busy || isAmbientActive(state) || confirmed!==true || !file || file.size!==info.bytes || (info.state!=="package_missing" && replace!==true)) throw new Error("Выберите точный пакет TinyASR и отдельно подтвердите установку при выключенном фоне.");
  const result=await req("POST","/api/ambient/tinyasr/package",file,{contentType:"application/vnd.jarvis.tinyasr-v1",extraHeaders:{"X-Jarvis-Tinyasr-Package":replace===true?"replace-v1":"install-v1"}});
  if(result?.ok!==true || result.capability?.tinyasr?.state!=="selftest_required" || result.ambient?.grant_active===true) throw new Error("Ядро не подтвердило установку без запуска фона.");
  return result;
}
export async function testTinyAsrPackage(state,confirmed,req=api){
  const info=tinyAsrSetup(state);
  if(!info || info.state==="package_missing" || info.maintenance_busy || isAmbientActive(state) || confirmed!==true) throw new Error("Подтвердите проверку на встроенной синтетической фразе при выключенном фоне.");
  const result=await req("POST","/api/ambient/tinyasr/selftest",{confirm_offline_test:true});
  if(result?.ok!==true || typeof result.test?.pass!=="boolean" || result.ambient?.grant_active===true || result.test.pass!==(result.capability?.tinyasr?.state==="ready")) throw new Error("Ядро не подтвердило результат офлайн-проверки.");
  return result;
}

export function localTtsSetup(state) {
  const info=state?.capabilities?.ambient?.tts;
  return hasAmbientContract(state) && typeof info?.package === "string" && ["package_missing","selftest_required","ready"].includes(info.state) && Number.isInteger(info.bytes) && info.bytes>0 ? info : null;
}
export async function installLocalTtsPackage(state, file, confirmed, replace=false, req=upload){
  const info=localTtsSetup(state);
  if(!info || info.maintenance_busy || isAmbientActive(state) || confirmed!==true || !file || file.size!==info.bytes || (info.state!=="package_missing" && replace!==true)) throw new Error("Выберите точный пакет локального голоса и отдельно подтвердите установку при выключенном фоне.");
  const result=await req("POST","/api/ambient/tts/package",file,{contentType:"application/vnd.jarvis.ambient-tts-v1",extraHeaders:{"X-Jarvis-Ambient-Tts-Package":replace===true?"replace-v1":"install-v1"}});
  if(result?.ok!==true || result.capability?.tts?.state!=="selftest_required" || result.ambient?.grant_active===true) throw new Error("Ядро не подтвердило установку без запуска фона.");
  return result;
}
export async function testLocalTtsPackage(state,confirmed,req=api){
  const info=localTtsSetup(state);
  if(!info || info.state==="package_missing" || info.maintenance_busy || isAmbientActive(state) || confirmed!==true) throw new Error("Подтвердите проверку на встроенном уведомлении без воспроизведения при выключенном фоне.");
  const result=await req("POST","/api/ambient/tts/selftest",{confirm_offline_test:true});
  if(result?.ok!==true || typeof result.test?.pass!=="boolean" || result.ambient?.grant_active===true || result.test.pass!==(result.capability?.tts?.state==="ready")) throw new Error("Ядро не подтвердило результат офлайн-проверки.");
  return result;
}

export function isSilentPilot(state) {
  return hasAmbientCapability(state) && state.capabilities.ambient.mode === "silent_pilot";
}

export function ambientSttOptions(state) {
  if (!hasAmbientCapability(state)) return [];
  const declared = state.capabilities.ambient.stt_providers;
  const routes = Array.isArray(declared) ? declared : isSilentPilot(state) ? [] : state.stt_plugins;
  if (!Array.isArray(routes)) return [];
  return Array.from(new Map(routes
    .filter((p) => typeof p?.id === "string" && p.id && p.ready !== false)
    .map((p) => [p.id, { id: p.id, name: p.name || p.id, destination: p.destination || "" }])).values());
}

function hasRevocableGrant(ambient) {
  // A grant can remain live even when capture is paused or presently disabled.
  // Older compatible snapshots lack grant_active; retain their enabled status.
  return ambient?.grant_active === true ||
    (ambient?.enabled === true && ["active", "paused"].includes(ambient.state));
}

export function isAmbientActive(state) {
  return hasAmbientContract(state) && hasRevocableGrant(state.ambient);
}

export function pauseReasonLabel(reason) {
  return Object.hasOwn(PAUSE_LABELS, reason) ? PAUSE_LABELS[reason] : "причина не указана";
}

export function ambientStateLabel(ambient, available = true) {
  if (!available) return hasRevocableGrant(ambient)
    ? "фон недоступен · отзовите разрешение" : "фон недоступен";
  if (!ambient) return "статус недоступен";
  if (ambient.state === "disabled") {
    const reason = ambient.pause_reason;
    return !reason || ["none", "disabled"].includes(reason) ? "выключен" : `выключен: ${pauseReasonLabel(reason)}`;
  }
  if (ambient.enabled !== true) return "статус недоступен";
  if (ambient.state === "paused") return `пауза: ${pauseReasonLabel(ambient.pause_reason)}`;
  if (ambient.state === "active") return "фон активен";
  return "статус недоступен";
}

export function privateModeLabel(mode) {
  if (mode?.active === true) return "активен";
  if (mode?.pending_panel_confirm === true) return "ожидает подтверждения";
  if (mode?.active === false) return "выключен";
  return "статус недоступен";
}

function assertAmbientCapability(state) {
  if (!hasAmbientCapability(state)) {
    throw new Error("Функция участия в разговоре не поддерживается этой версией ядра.");
  }
}

export async function getAmbientStatus(state, req = api) {
  assertAmbientCapability(state);
  return req("GET", "/api/ambient/status");
}

export async function enableAmbient(state, input = {}, req = api) {
  assertAmbientCapability(state);
  if (input.consent_ack !== true) {
    throw new Error("Требуется явное подтверждение согласия присутствующих.");
  }
  const ttl = Number(input.ttl_minutes);
  if (!Number.isInteger(ttl) || ttl < AMBIENT_MIN_TTL_MINUTES || ttl > AMBIENT_MAX_TTL_MINUTES) {
    throw new Error(`Срок действия должен быть от ${AMBIENT_MIN_TTL_MINUTES} до ${AMBIENT_MAX_TTL_MINUTES} минут.`);
  }
  const stt = typeof input.stt_provider === "string" ? input.stt_provider.trim() : "";
  const route = ambientSttOptions(state).find(route => route.id === stt);
  if (!route) {
    throw new Error("Выберите одного поставщика STT для фонового режима.");
  }
  const fields = ambientConsentFields(state, route);
  if (!fields || Object.entries(fields).some(([key, value]) => input[key] !== value)) {
    throw new Error("Профиль или маршрут согласия изменился. Подтвердите согласие заново.");
  }
  const cap = state.capabilities.ambient;
  if (input.audible === true && (cap.audible !== true || !(Array.isArray(cap.audible_routes) ? cap.audible_routes.includes(stt) : cap.audible_route === stt) || cap.audible_tts !== "local_espeak")) {
    throw new Error("Участие вслух требует доступного локального распознавания и голоса.");
  }
  const mode = input.audible === true ? { silent_pilot: false, audible_tts: cap.audible_tts }
    : isSilentPilot(state) ? { silent_pilot: true } : {};
  return req("POST", "/api/ambient/enable", { ttl_minutes: ttl, consent_ack: true, stt_provider: stt, ...fields, ...mode });
}

export async function stopAmbient(state, req = api) {
  // Availability is a prerequisite for enabling capture, not for revoking
  // an existing grant. The recognized v1 stop endpoint remains usable.
  if (!hasAmbientCapability(state) && !isAmbientActive(state)) {
    assertAmbientCapability(state);
  }
  return req("POST", "/api/ambient/stop", { revoke_grant: true });
}

export async function getAmbientFacts(state, req = api) {
  assertAmbientCapability(state);
  return req("GET", "/api/ambient/facts");
}

function stringField(value, label) {
  const text = typeof value === "string" ? value.trim() : "";
  if (!text) throw new Error(`Укажите ${label}.`);
  return text;
}

// The speaker panel may be served over normal HTTP. getRandomValues is
// available there; crypto.randomUUID is limited to secure contexts.
export function newAmbientFactId() {
  const bytes = globalThis.crypto.getRandomValues(new Uint8Array(16));
  return "fact-" + Array.from(bytes, (n) => n.toString(16).padStart(2, "0")).join("");
}

export async function saveAmbientFact(state, input = {}, req = api) {
  assertAmbientCapability(state);
  const line = stringField(input.line, "формулировку");
  if (Array.from(line).length > AMBIENT_FACT_MAX_LEN) {
    throw new Error(`Формулировка должна быть не длиннее ${AMBIENT_FACT_MAX_LEN} символов.`);
  }
  const profile = stringField(input.profile, "профиль");
  if (!state?.profiles?.some((p) => p.id === profile)) {
    throw new Error("Профиль больше недоступен.");
  }
  // Approval in this panel is deliberately for a single public phrase.
  if (input.audience_scope !== "public") {
    throw new Error("В этой форме можно одобрять только публичную формулировку.");
  }
  const expiresAt = input.expires_at_ms;
  if (!Number.isSafeInteger(expiresAt) || expiresAt <= Date.now()) {
    throw new Error("Укажите будущий срок действия формулировки.");
  }
  return req("POST", "/api/ambient/facts", {
    id: newAmbientFactId(),
    profile,
    topic: stringField(input.topic, "тему"),
    line,
    source_ref: stringField(input.source_ref, "источник"),
    audience_scope: "public",
    approved: true,
    expires_at_ms: expiresAt,
    revoked: false,
  });
}

export function approvedPublicFacts(snapshot, profile, nowMs = Date.now()) {
  if (snapshot?.schema_version !== AMBIENT_VERSION || !Array.isArray(snapshot.facts)) return [];
  const unique = new Map();
  for (const f of snapshot.facts) {
    if (f?.profile !== profile || f?.audience_scope !== "public" ||
        f?.approved !== true || f?.revoked !== false || !Number.isSafeInteger(f?.expires_at_ms) ||
        f.expires_at_ms <= nowMs || typeof f.id !== "string" || !f.id || typeof f.line !== "string") continue;
    unique.set(f.id, { id: f.id, line: f.line, topic: f.topic, expires_at_ms: f.expires_at_ms });
  }
  return [...unique.values()];
}

export async function revokeAmbientFact(state, id, req = api) {
  assertAmbientCapability(state);
  const cleanId = typeof id === "string" ? id.trim() : "";
  if (!cleanId) throw new Error("Не указан ID формулировки.");
  const result = await req("DELETE", `/api/ambient/facts/${encodeURIComponent(cleanId)}`);
  if (result?.removed !== true) throw new Error("Формулировка не найдена или уже отозвана.");
  return result;
}

// Strictly strips any extra fields (transcript, text, query, answer, etc.) — saves rating + timestamp only.
export async function sendAmbientFeedback(state, input = {}, req = api) {
  assertAmbientCapability(state);
  const rating = input?.rating;
  if (!VALID_RATINGS.has(rating)) {
    throw new Error("Недопустимая оценка обратной связи.");
  }
  const rawTs = input?.ts_ms;
  const tsMs = Number.isSafeInteger(rawTs) && rawTs > 0 ? rawTs : Date.now();
  return req("POST", "/api/ambient/feedback", { rating, ts_ms: tsMs });
}

// Neutral events summary filter for Home (UI-3): strips private records & raw output in guest/unknown mode.
export function filterNeutralEvents(events, audience = "unknown") {
  if (!Array.isArray(events)) return [];
  const trusted = audience === "owner" || audience === "owner_only";
  const out = [];
  const seen = new Set();
  for (const ev of events) {
    if (!ev || typeof ev !== "object") continue;
    if (!trusted && (ev.private === true || (ev.audience_scope !== "public" && !(ev.audience_scope === undefined && ev.private === false)))) continue;
    const title = typeof ev.neutral_summary === "string" ? ev.neutral_summary.trim() : "";
    const id = String(ev.event_id || ev.id || out.length);
    if (!title || seen.has(id)) continue;
    seen.add(id);
    out.push({
      id,
      title: title.slice(0, 160),
      status: NEUTRAL_STATUSES.has(ev.status) ? ev.status : "info",
      ts_ms: Number.isSafeInteger(ev.ts_ms) ? ev.ts_ms : null,
    });
  }
  return out;
}

export function summarizeAggregates(ambient) {
  const agg = ambient?.aggregates || {};
  const lim = ambient?.limits || {};
  const number = (v) => typeof v === "number" && Number.isFinite(v) ? v : null;
  return {
    sttUsed: number(agg.stt_minutes_used_today),
    sttCap: number(lim.stt_minutes_cap_today),
    costUsed: number(agg.cost_usd_today),
    costCap: number(lim.cost_usd_cap_today),
    decisionCalls: number(agg.decision_calls_today),
    completed: number(agg.comments_completed_today),
    skipped: number(agg.skipped_today),
    interrupted: number(agg.interrupted_today),
    errors: number(agg.errors_today),
    latencyP50Ms: number(agg.latency_p50_ms),
    latencyP95Ms: number(agg.latency_p95_ms),
  };
}
