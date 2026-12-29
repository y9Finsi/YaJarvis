//! W8: bridge the owner-only brain-ext lifecycle to native timers. The
//! scheduler receives deadlines and opaque ids, never the agreed goal.
use crate::{ambient_policy::Audience, engine::Engine, timers};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{sync::Arc, time::{Duration, Instant}};

const PLUGIN: &str = "jarvis-brain-ext";
const PREFIX: &str = "jn-commitment:";

fn valid_id(id: &str, max: usize) -> bool {
    !id.is_empty() && id.len() <= max &&
        id.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
}

fn native_id(profile: &str, id: &str) -> String {
    format!("{PREFIX}{profile}:{id}")
}

pub(crate) fn is_managed(id: &str) -> bool {
    id.starts_with(PREFIX)
}

fn parse_native_id(id: &str) -> Option<(&str, &str)> {
    let (profile, key) = id.strip_prefix(PREFIX)?.split_once(':')?;
    (valid_id(profile, 64) && valid_id(key, 48)).then_some((profile, key))
}

pub(crate) fn available(e: &Engine) -> bool {
    e.host.commitments_readiness(PLUGIN) == "ready"
}

pub(crate) fn capability(e: &Engine) -> Value {
    let readiness = e.host.commitments_readiness(PLUGIN);
    let reason = match readiness {
        "not_installed" => Some("Jarvis Brain Ext не установлен. Для локальных договорённостей нужен этот плагин."),
        "incompatible" => Some("Установленная версия Jarvis Brain Ext не поддерживает локальные договорённости."),
        "runtime_unavailable" => Some("Jarvis Brain Ext не запущен. Проверьте его состояние в расширениях."),
        "opt_in_required" => Some("Договорённости выключены. В настройках Jarvis Brain Ext включите «Подтверждённые договорённости»."),
        _ => None,
    };
    json!({"version":"1.0", "available":readiness == "ready", "readiness":readiness,
        "reason":reason, "panel_only":true, "live_panel_offers":true, "owner_voice_window": true})
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DesiredTimers {
    timers: Vec<TimerPlan>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TimerPlan {
    id: String,
    timer_ref: String,
    due_at_ms: i64,
}

fn native_plans(profile: &str, value: Value) -> Result<Vec<(String, i64)>, &'static str> {
    let desired: DesiredTimers = serde_json::from_value(value).map_err(|_| "invalid_timer_plan")?;
    if desired.timers.len() > 64 || !valid_id(profile, 64) {
        return Err("invalid_timer_plan");
    }
    let mut keys = std::collections::BTreeSet::new();
    desired.timers.into_iter().map(|plan| {
        if !valid_id(&plan.id, 48) || plan.timer_ref != format!("commitment-{}", plan.id)
            || !keys.insert(plan.id.clone()) || plan.due_at_ms <= 0
            || jiff::Timestamp::from_millisecond(plan.due_at_ms).is_err()
        {
            return Err("invalid_timer_plan");
        }
        // Never fire at the second *before* the plugin's millisecond deadline.
        Ok((native_id(profile, &plan.id), plan.due_at_ms.saturating_add(999) / 1000))
    }).collect()
}

async fn reconcile(e: &Engine, profile: &str) -> Result<(), String> {
    let plan = e.host.commitments_rpc(PLUGIN, profile, json!({"action":"timer_snapshot"})).await?;
    let plans = native_plans(profile, plan)?;
    e.timers.sync_commitment_timers(PREFIX, &format!("{PREFIX}{profile}:"), &plans)
}

pub(crate) fn start(e: &Arc<Engine>) {
    let weak = Arc::downgrade(e);
    e.rt.spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(30));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tick.tick().await;
            let Some(e) = weak.upgrade() else { return };
            {
                let mut voice = e.commitment_voice.lock().unwrap();
                if voice.scope.as_ref().is_some_and(|scope| Instant::now() >= scope.expires) {
                    *voice = VoiceWindow::default();
                }
            }
            let _guard = e.commitment_lock.lock().await;
            if !timer_source_allowed(&e) {
                continue;
            }
            let profile = e.store.with(|s| s.active_profile().id);
            if reconcile(&e, &profile).await.is_err() {
                log::debug!("расписание договорённостей: источник недоступен");
            }
        }
    });
}

/// Native deadlines only publish the durable, owner-panel offer via the
/// trusted local plugin. No fallback to generic reminders, shared missed
/// announcements, TTS, or the user's conversational voice.
pub(crate) async fn on_due(e: &Engine, item: &timers::Item) {
    let _guard = e.commitment_lock.lock().await;
    let Some((profile, id)) = parse_native_id(&item.id) else { return };
    if !timer_source_allowed(e) || e.store.with(|s| s.active_profile().id != profile) {
        return;
    }
    // Older plugin versions return the private proposal inside "offer".
    // Its content is deliberately discarded; the owner's list is authoritative.
    let _ = e.host.commitments_rpc(PLUGIN, profile, json!({"action":"timer_due","id":id})).await;
}

fn timer_source_allowed(e: &Engine) -> bool {
    !e.is_private_mode() && !e.manual_focus_active() && available(e)
        && !matches!(e.current_audience(), Audience::Guest | Audience::Household)
}

/// Redacted owner-panel guard for existing authenticated state polling.
/// No commitments, consent flags, or presence/number of due offers are read.
pub(crate) fn panel_access_allowed(e: &Engine) -> bool {
    let (profile, _, _) = e.store.active_route_scope();
    panel_scope_allowed(e.is_private_mode(), e.current_audience(), &profile, None, false)
}

fn panel_scope_allowed(private: bool, audience: Audience, profile: &str, expected: Option<&str>, mutate: bool) -> bool {
    !private && !matches!(audience, Audience::Guest | Audience::Household)
        && valid_id(profile, 64)
        && expected.map_or(!mutate, |id| id == profile)
}

fn panel_still_scoped(e: &Engine, profile: &str, generation: u64) -> bool {
    let (current, _, current_generation) = e.store.active_route_scope();
    generation == current_generation &&
        panel_scope_allowed(e.is_private_mode(), e.current_audience(), &current, Some(profile), false)
}

const MAX_DEADLINE_MS: i64 = 366 * 24 * 60 * 60 * 1000;

/// Resolve an explicit owner-panel civil deadline in the station's chosen zone.
/// Reject ambiguous/repeated or nonexistent clock hours instead of choosing one.
fn local_deadline(local: &str, timezone: &str, now_ms: i64) -> Result<i64, &'static str> {
    if local.len() != 16 || local.bytes().enumerate().any(|(i, b)| match i {
        4 | 7 => b != b'-', 10 => b != b'T', 13 => b != b':', _ => !b.is_ascii_digit(),
    }) {
        return Err("Укажите дату и время срока.");
    }
    let civil: jiff::civil::DateTime = format!("{local}:00").parse().map_err(|_| "Некорректная дата срока.")?;
    let zone = jiff::tz::TimeZone::get(timezone).map_err(|_| "Неизвестный часовой пояс срока.")?;
    let ms = zone.to_ambiguous_zoned(civil).unambiguous().map_err(|_| "Это время неоднозначно или отсутствует из-за перевода часов. Выберите другое время.")?
        .timestamp().as_millisecond();
    if ms <= now_ms || ms.saturating_sub(now_ms) > MAX_DEADLINE_MS {
        return Err("Срок должен быть в будущем, не более чем через год.");
    }
    Ok(ms)
}

fn normalize_panel_proposal(body: &mut Value, station_zone: &str, now_ms: i64) -> Result<(), &'static str> {
    let fields = body.as_object_mut().ok_or("Некорректный черновик.")?;
    if let Some(local) = fields.remove("due_local") {
        // New native panel uses a civil time, not the browser's own time zone.
        if fields.contains_key("due_at_ms") || fields.get("timezone").and_then(Value::as_str) != Some(station_zone) {
            return Err("Часовой пояс изменился. Обновите панель и проверьте срок.");
        }
        let local = local.as_str().ok_or("Укажите дату и время срока.")?;
        let ms = local_deadline(local, station_zone, now_ms)?;
        fields.insert("due_at_ms".into(), json!(ms));
    }
    // Legacy absolute-time panel clients keep their contract. Reject invalid
    // zones at core as well, so displayed deadlines cannot disagree with them.
    let tz = fields.get("timezone").and_then(Value::as_str).ok_or("Укажите часовой пояс.")?;
    jiff::tz::TimeZone::get(tz).map_err(|_| "Неизвестный часовой пояс срока.")?;
    Ok(())
}

#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
struct ReviewedDraft { goal: String, due_at_ms: i64, timezone: String }

fn exact_reviewed_item<'a>(profile: &str, id: &str, reviewed: &ReviewedDraft, list: &'a Value) -> Option<&'a Value> {
    list["commitments"].as_array()?.iter().find(|item|
        item["profile"].as_str() == Some(profile) && item["id"].as_str() == Some(id)
        && item["goal"].as_str() == Some(reviewed.goal.as_str())
        && item["due_at_ms"].as_i64() == Some(reviewed.due_at_ms)
        && item["timezone"].as_str() == Some(reviewed.timezone.as_str()))
}

fn reviewed_draft_matches(profile: &str, id: &str, reviewed: &ReviewedDraft, list: &Value) -> bool {
    exact_reviewed_item(profile, id, reviewed, list).is_some_and(|item|
        item["status"].as_str() == Some("pending") && item["reminder_consent"].as_bool() == Some(false)
            && item.get("timer_ref").is_some_and(Value::is_null))
}

/// The exact reviewed draft may already have been confirmed before a lost HTTP
/// acknowledgement. Return its existing status without replaying a mutation.
fn confirmed_review<'a>(profile: &str, id: &str, reviewed: &ReviewedDraft, list: &'a Value) -> Option<&'a Value> {
    exact_reviewed_item(profile, id, reviewed, list).filter(|item|
        item["status"].as_str() == Some("active") && item["reminder_consent"].as_bool() == Some(true)
            && item["timer_ref"].as_str() == Some(format!("commitment-{id}").as_str()))
}

fn expected_generation_matches(expected: Option<&Value>, current: u64) -> bool {
    expected.is_none_or(|value| value.as_u64() == Some(current))
}

fn mutation_needs_timer_sync(proposal: bool, cancellation: bool, response: &Value) -> bool {
    !proposal && !(cancellation && response.get("timer_ref").is_some_and(Value::is_null))
}

// A short panel-authorized window is a separate capability, not a conclusion
// drawn from a voiceprint (or an indefinite permission). It can never place an
// instruction/banner in a shared room or send stored goals to a provider.
const VOICE_WINDOW: Duration = Duration::from_secs(90);

#[derive(Clone, Debug)]
struct VoiceScope {
    profile: String,
    generation: u64,
    epoch: u64,
    token: String,
    expires: Instant,
}

impl VoiceScope {
    fn current(&self, route: (&str, u64), epoch: u64, now: Instant) -> bool {
        now < self.expires && route == (self.profile.as_str(), self.generation) && self.epoch == epoch
    }
}

#[derive(Clone, Debug)]
struct VoiceReview {
    id: String,
    reviewed: ReviewedDraft,
    kind: VoiceConfirmation,
    reviewed_by_panel: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum VoiceConfirmation { Reminder, Complete }

impl VoiceConfirmation {
    fn name(self) -> &'static str { match self { Self::Reminder => "reminder", Self::Complete => "complete" } }
}

#[derive(Default)]
pub(crate) struct VoiceWindow {
    scope: Option<VoiceScope>,
    pending: Option<VoiceReview>,
}

pub(crate) fn revoke_voice(e: &Engine) {
    *e.commitment_voice.lock().unwrap() = VoiceWindow::default();
}

fn voice_environment(e: &Engine) -> bool {
    available(e) && !e.mic.is_muted() && panel_access_allowed(e)
}

fn arm_voice(e: &Engine, profile: String, generation: u64, body: &Value) -> Result<Value, String> {
    if body["alone"].as_bool() != Some(true) || e.talking() || !voice_environment(e) {
        return Err("Голосовые договорённости можно открыть из личной панели только в тишине и наедине.".into());
    }
    let next = e.speech_generation().wrapping_add(1);
    let token = crate::settings::rand_hex(16);
    *e.commitment_voice.lock().unwrap() = VoiceWindow { scope: Some(VoiceScope {
        profile, generation, epoch: next, token: token.clone(), expires: Instant::now() + VOICE_WINDOW,
    }), pending: None };
    Ok(json!({"ok":true, "window_id":token, "seconds":VOICE_WINDOW.as_secs()}))
}

fn voice_current(e: &Engine, scope: &VoiceScope) -> bool {
    let (active, _, generation) = e.store.active_route_scope();
    voice_environment(e) && e.store.dialog_profile_id().as_deref() == Some(scope.profile.as_str())
        && scope.current((&active, generation), e.speech_generation(), Instant::now())
        && e.commitment_voice.lock().unwrap().scope.as_ref().is_some_and(|s|
            s.token == scope.token)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VoiceIntent<'a> {
    Propose(&'a str),
    Confirm(VoiceConfirmation),
    List,
    Complete(&'a str),
}

fn voice_intent<'a>(raw: &str, phrase: &'a str) -> Option<VoiceIntent<'a>> {
    if raw.len() > 900 || raw.chars().any(|c| matches!(c, '«' | '»' | '"' | '“' | '”' | '„' | '‘' | '’' | '\'')) {
        return None;
    }
    let phrase = phrase.trim();
    let phrase = phrase.strip_prefix("пожалуйста ").unwrap_or(phrase);
    let phrase = phrase.strip_suffix(" пожалуйста").unwrap_or(phrase);
    // Questions are only actionable for read-only listing, never for a change.
    if matches!(phrase, "что осталось" | "какие у меня договоренности" | "покажи договоренности" | "что осталось сделать") {
        return Some(VoiceIntent::List);
    }
    if raw.contains(['?', '？']) { return None; }
    match phrase {
        "подтверждаю напоминание" => return Some(VoiceIntent::Confirm(VoiceConfirmation::Reminder)),
        "подтверждаю завершение" => return Some(VoiceIntent::Confirm(VoiceConfirmation::Complete)),
        "уже закончил" | "уже закончила" | "я уже закончил" | "я уже закончила" => return Some(VoiceIntent::Complete("")),
        _ => {},
    }
    for prefix in ["заверши договоренность ", "завершил договоренность ", "завершила договоренность ", "закончил ", "закончила "] {
        if let Some(goal) = phrase.strip_prefix(prefix).filter(|s| !s.is_empty()) {
            return Some(VoiceIntent::Complete(goal));
        }
    }
    for prefix in ["создай договоренность ", "договоренность ", "мне нужно ", "мне надо ", "нужно ", "надо "] {
        if let Some(body) = phrase.strip_prefix(prefix).filter(|s| !s.is_empty() && !s.starts_with("не ")) {
            return Some(VoiceIntent::Propose(body));
        }
    }
    None
}

fn set_voice_review(e: &Engine, scope: &VoiceScope, review: VoiceReview) -> bool {
    if !voice_current(e, scope) { return false; }
    let mut window = e.commitment_voice.lock().unwrap();
    if window.scope.as_ref().is_none_or(|current| current.token != scope.token) { return false; }
    window.pending = Some(review);
    true
}

fn find_voice_review(list: &Value, profile: &str, goal: &str) -> Option<VoiceReview> {
    let mut found = list["commitments"].as_array()?.iter().filter_map(|row| {
        let title = row["goal"].as_str()?;
        let id = row["id"].as_str().filter(|s| valid_id(s, 48))?;
        if !goal.is_empty() && crate::fastcmd::norm_text(title) != goal { return None; }
        let reviewed = ReviewedDraft { goal: title.to_owned(), due_at_ms: row["due_at_ms"].as_i64()?,
            timezone: row["timezone"].as_str()?.to_owned() };
        confirmed_review(profile, id, &reviewed, list)?;
        Some(VoiceReview { id: id.into(), reviewed, kind: VoiceConfirmation::Complete, reviewed_by_panel: false })
    });
    let single = found.next()?;
    found.next().is_none().then_some(single)
}

pub(crate) struct VoiceReply {
    pub(crate) text: &'static str,
    pub(crate) waiting: bool,
}

fn voice_words(command: &str) -> String {
    let normal = crate::fastcmd::norm_text(command);
    crate::fastcmd::strip_lead(normal.strip_prefix("яндекс ").unwrap_or(&normal))
}

pub(crate) fn voice_matches(e: &Engine, raw: &str, command: &str) -> bool {
    if voice_intent(raw, &voice_words(command)).is_none() { return false; }
    let scope = e.commitment_voice.lock().unwrap().scope.clone();
    scope.is_some_and(|scope| voice_current(e, &scope))
}

pub(crate) async fn voice(e: &Engine, raw: &str, command: &str) -> Option<VoiceReply> {
    let words = voice_words(command);
    let intent = voice_intent(raw, &words)?;
    let scope = e.commitment_voice.lock().unwrap().scope.clone()?;
    if !voice_current(e, &scope) { return None; }
    let reply = |text, waiting| Some(VoiceReply { text, waiting });
    let event = || format!("voice-{}", crate::settings::rand_hex(16));
    let mut body = match intent {
        VoiceIntent::Propose(body) => {
            let (now, timezone) = e.store.with(|s| (s.now(), s.timezone.clone()));
            let args = format!("напомни {body}");
            let Some(timers::TimerCmd::SetReminder { schedule, label }) = timers::parse_voice_command(&args, &now) else {
                return reply("Назови задачу и срок. Например: надо закончить презентацию завтра в восемнадцать часов.", true);
            };
            let fire_at = schedule.fire_at;
            if label.is_empty() || label.chars().count() > 200 {
                return reply("Не расслышала цель договорённости. Повтори цель и время.", true);
            }
            let id = event();
            let review = VoiceReview { id: id.clone(), kind: VoiceConfirmation::Reminder, reviewed_by_panel: false,
                reviewed: ReviewedDraft { goal: label, due_at_ms: fire_at.saturating_mul(1000), timezone } };
            let args = json!({"action":"propose", "event_id":event(), "id":id,
                "goal":review.reviewed.goal, "due_at_ms":review.reviewed.due_at_ms, "timezone":review.reviewed.timezone,
                "expected_profile":scope.profile, "expected_route_generation":scope.generation});
            // Draft creation never changes native timers. Return no personal goal to Live.
            if panel_scoped(e, args, true, Some(&scope)).await.is_err() {
                return reply("Не удалось подготовить черновик договорённости.", false);
            }
            if !set_voice_review(e, &scope, review) { return None; }
            return reply("Проверь цель и срок. Разреши голосовое подтверждение рядом с черновиком в панели.", true);
        }
        VoiceIntent::List | VoiceIntent::Complete(_) => {
            let list = panel_scoped(e, json!({"action":"list", "expected_profile":scope.profile,
                "expected_route_generation":scope.generation}), false, Some(&scope)).await;
            let Ok(list) = list else { return reply("Не удалось открыть список договорённостей.", false); };
            if !voice_current(e, &scope) { return None; }
            if let VoiceIntent::Complete(goal) = intent {
                let Some(review) = find_voice_review(&list, &scope.profile, goal) else {
                    return reply("Не нашла одну точную договорённость. Назови её целиком или выбери в панели.", true);
                };
                if !set_voice_review(e, &scope, review) { return None; }
                return reply("Для завершения проверь строку и разреши голосовое подтверждение в панели.", true);
            }
            // Don't expose goals, deadlines, identities or even counts in a
            // room/third-party voice session. Exact values stay in owner UI.
            return reply("Список доступен в твоей панели в разделе «Договорённости».", false);
        }
        VoiceIntent::Confirm(kind) => {
            let pending = {
                let mut window = e.commitment_voice.lock().unwrap();
                if window.scope.as_ref().is_none_or(|current| current.token != scope.token) {
                    return None;
                }
                if window.pending.as_ref().is_some_and(|p| p.kind == kind && !p.reviewed_by_panel) {
                    return reply("Сначала проверь точную строку в панели и нажми «Разрешить голосовое подтверждение».", true);
                }
                window.pending.take()
            };
            let Some(p) = pending.filter(|p| p.kind == kind) else {
                return reply("Нет подготовленного действия. Сначала назови договорённость.", true);
            };
            let mut args = json!({"id":p.id, "event_id":event()});
            match kind {
                VoiceConfirmation::Reminder => { args["action"] = json!("confirm"); args["consent"] = json!(true); args["expected_draft"] = json!(p.reviewed); }
                VoiceConfirmation::Complete => { args["action"] = json!("complete"); args["expected_active"] = json!(p.reviewed); }
            }
            args
        }
    };
    body["expected_profile"] = json!(scope.profile);
    body["expected_route_generation"] = json!(scope.generation);
    let result = panel_scoped(e, body, true, Some(&scope)).await;
    if !voice_current(e, &scope) { return None; }
    revoke_voice(e);
    match (intent, result) {
        (VoiceIntent::Confirm(VoiceConfirmation::Reminder), Ok(v)) if v["timers_synced"] == true => reply("Напоминание поставлено.", false),
        (VoiceIntent::Confirm(VoiceConfirmation::Complete), Ok(v)) if v["timers_synced"] == true => reply("Отметила выполненной и сняла напоминание.", false),
        (_, Ok(_)) => reply("Изменение принято. Синхронизацию таймера проверь в панели.", false),
        (_, Err(_)) => reply("Не могу подтвердить изменение. Проверь договорённость в панели.", false),
    }
}

async fn review_voice_in_panel(e: &Engine, profile: &str, generation: u64, body: &Value) -> Result<Value, String> {
    let (scope, pending) = {
        let window = e.commitment_voice.lock().unwrap();
        let scope = window.scope.as_ref().filter(|s| body["window_id"].as_str() == Some(s.token.as_str())
            && s.current((profile, generation), e.speech_generation(), Instant::now()))
            .ok_or("Голосовое окно уже закрылось; откройте новое.")?;
        let pending = window.pending.as_ref().filter(|p| body["id"].as_str() == Some(p.id.as_str())
            && body["kind"].as_str() == Some(p.kind.name())).ok_or("Голосовая просьба уже изменилась.")?;
        (scope.clone(), pending.clone())
    };
    let exact: ReviewedDraft = serde_json::from_value(body["reviewed"].clone())
        .map_err(|_| "Проверьте цель и срок в строке.")?;
    if body["consent"] != true || exact != pending.reviewed { return Err("Проверьте цель и срок в строке.".into()); }
    let list = e.host.commitments_rpc(PLUGIN, profile, json!({"action":"list"})).await
        .map_err(|_| "Не удалось сверить договорённость.")?;
    let valid = match pending.kind {
        VoiceConfirmation::Reminder => reviewed_draft_matches(profile, &pending.id, &exact, &list)
            && exact.due_at_ms > jiff::Timestamp::now().as_millisecond(),
        VoiceConfirmation::Complete => confirmed_review(profile, &pending.id, &exact, &list).is_some(),
    };
    if !valid || !voice_environment(e) || !panel_still_scoped(e, profile, generation)
        || !scope.current((profile, generation), e.speech_generation(), Instant::now()) {
        return Err("Договорённость или доступ изменились; обновите панель.".into());
    }
    let next = if e.talking() { scope.epoch } else { scope.epoch.wrapping_add(1) };
    let mut window = e.commitment_voice.lock().unwrap();
    if window.scope.as_ref().is_none_or(|s| s.token != scope.token) { return Err("Окно изменилось.".into()); }
    let Some(review) = window.pending.as_mut().filter(|p| p.id == pending.id && p.kind == pending.kind && p.reviewed == exact) else {
        return Err("Голосовая просьба изменилась.".into());
    };
    review.reviewed_by_panel = true;
    if let Some(scope) = &mut window.scope { scope.epoch = next; }
    Ok(json!({"ok":true}))
}

pub(crate) async fn panel(e: &Engine, body: Value, mutate: bool) -> Result<Value, String> {
    panel_scoped(e, body, mutate, None).await
}

async fn panel_scoped(e: &Engine, mut body: Value, mutate: bool, voice: Option<&VoiceScope>) -> Result<Value, String> {
    // Already-authorized revocation can never open access and still works
    // if the runtime/profile/audience changed. A stale page cannot revoke
    // the newer one-shot permission issued from another tab.
    if mutate && voice.is_none() && body["action"] == "voice_revoke" {
        let mut window = e.commitment_voice.lock().unwrap();
        if window.scope.as_ref().is_some_and(|s| body["window_id"].as_str() == Some(s.token.as_str())) {
            *window = VoiceWindow::default();
        }
        return Ok(json!({"ok":true}));
    }
    let _guard = e.commitment_lock.lock().await;
    let (profile, _, generation) = e.store.active_route_scope();
    let expected = body.as_object_mut().and_then(|b| b.remove("expected_profile"));
    let expected_generation = body.as_object_mut().and_then(|b| b.remove("expected_route_generation"));
    let reviewed = body.as_object_mut().and_then(|b| b.remove("expected_draft"));
    let reviewed_active = body.as_object_mut().and_then(|b| b.remove("expected_active"));
    if voice.is_some_and(|scope| !voice_current(e, scope))
        || !expected_generation_matches(expected_generation.as_ref(), generation) || !available(e) || !panel_scope_allowed(
        e.is_private_mode(), e.current_audience(), &profile, expected.as_ref().and_then(Value::as_str), mutate,
    ) {
        return Err("Договорённости сейчас недоступны. После смены профиля обновите список.".into());
    }
    let Some(action) = body["action"].as_str() else { return Err("Укажите действие.".into()) };
    if mutate && voice.is_none() {
        match action {
            "voice_arm" => return arm_voice(e, profile, generation, &body),
            "voice_review" => return review_voice_in_panel(e, &profile, generation, &body).await,
            _ => {},
        }
    }
    let allowed = !mutate && action == "list"
        || mutate && matches!(action, "propose" | "confirm" | "reschedule" | "cancel" | "complete" | "delete");
    if !allowed || body.get("profile").is_some() || body.get("audience").is_some() {
        return Err("Неподдерживаемое действие.".into());
    }
    let scope_current = || panel_still_scoped(e, &profile, generation)
        && voice.is_none_or(|scope| voice_current(e, scope));
    if action == "confirm" && body["consent"].as_bool() != Some(true) {
        return Err("Подтвердите создание напоминания.".into());
    }
    let proposal = action == "propose";
    let reschedule = action == "reschedule";
    let cancellation = action == "cancel";
    if reviewed.is_some() && reviewed_active.is_some() { return Err("Проверьте выбранную договорённость.".into()); }
    if let Some(reviewed) = reviewed {
        // New owner UI confirms/cancels the exact draft shown. Old API clients
        // without this optional optimistic guard remain supported.
        if !matches!(action, "confirm" | "cancel") { return Err("Проверьте выбранный черновик.".into()); }
        let reviewed: ReviewedDraft = serde_json::from_value(reviewed).map_err(|_| "Проверьте выбранный черновик.")?;
        let id = body["id"].as_str().filter(|id| valid_id(id, 48)).ok_or("Проверьте выбранный черновик.")?;
        let list = e.host.commitments_rpc(PLUGIN, &profile, json!({"action":"list"})).await
            .map_err(|_| "Не удалось проверить черновик.")?;
        if !scope_current() {
            return Err("Доступ к этому списку изменился. Обновите панель.".into());
        }
        if action == "confirm" && let Some(confirmed) = confirmed_review(&profile, id, &reviewed, &list) {
            // No second confirmation, no new receipt or timer. If a previous
            // acknowledgement was lost before reconciliation, periodic sync
            // processes the existing authorised timer plan.
            return Ok(json!({"ok":true, "result":{"commitment":confirmed, "changed":false},
                "timers_synced":false, "already_confirmed":true}));
        }
        if !reviewed_draft_matches(&profile, id, &reviewed, &list) {
            return Err("Черновик изменился. Обновите список и подтвердите его снова.".into());
        }
        if action == "confirm" && reviewed.due_at_ms <= jiff::Timestamp::now().as_millisecond() {
            return Err("Срок черновика уже истёк. Отмените его и выберите новый срок.".into());
        }
    }
    if let Some(reviewed) = reviewed_active {
        // Existing authenticated legacy clients remain supported; the new owner
        // panel binds each active mutation to the exact row the user reviewed.
        if !matches!(action, "reschedule" | "cancel" | "delete" | "complete") {
            return Err("Проверьте выбранную договорённость.".into());
        }
        let reviewed: ReviewedDraft = serde_json::from_value(reviewed).map_err(|_| "Проверьте выбранную договорённость.")?;
        let id = body["id"].as_str().filter(|id| valid_id(id, 48)).ok_or("Проверьте выбранную договорённость.")?;
        let list = e.host.commitments_rpc(PLUGIN, &profile, json!({"action":"list"})).await
            .map_err(|_| "Не удалось проверить договорённость.")?;
        if !scope_current() {
            return Err("Доступ к этому списку изменился. Обновите панель.".into());
        }
        if confirmed_review(&profile, id, &reviewed, &list).is_none() {
            return Err("Договорённость изменилась. Обновите список перед действием.".into());
        }
    }
    if proposal || reschedule {
        let station_zone = e.store.with(|s| s.timezone.clone());
        normalize_panel_proposal(&mut body, &station_zone, jiff::Timestamp::now().as_millisecond())?;
    }
    if !scope_current() { return Err("Доступ к договорённостям изменился.".into()); }
    let response = e.host.commitments_rpc(PLUGIN, &profile, body).await
        .map_err(|_| "Не удалось выполнить действие с договорённостью.")?;
    // A profile/privacy change while the RPC was in flight may happen after a
    // mutation already persisted. Do not send its personal response to the
    // newly active profile, including when reconciliation fails.
    if !scope_current() {
        return Err("Доступ к этому списку изменился. Обновите панель.".into());
    }
    if !mutate {
        let mut response = response;
        let fields = response.as_object_mut().ok_or("Не удалось прочитать договорённости.")?;
        fields.insert("server_now_ms".into(), json!(jiff::Timestamp::now().as_millisecond()));
        fields.insert("route_generation".into(), json!(generation));
        if voice.is_none() {
            let window = e.commitment_voice.lock().unwrap();
            if let (Some(scope), Some(p)) = (&window.scope, &window.pending)
                && scope.profile == profile && scope.generation == generation && Instant::now() < scope.expires
            {
                fields.insert("voice_review".into(), json!({"id":p.id, "kind":p.kind.name(),
                    "window_id":scope.token, "acknowledged":p.reviewed_by_panel}));
            }
        }
        return Ok(response);
    }
    // A draft is RAM-only in the local plugin, with no reminder consent or
    // timer_ref. Never touch the native timer scheduler merely for proposing it.
    // Cancelling a pending draft has no timer reference either.
    if !mutation_needs_timer_sync(proposal, cancellation, &response) {
        return Ok(json!({"ok":true, "result":response, "timers_synced":false, "draft_only":true}));
    }
    let timers_synced = reconcile(e, &profile).await.is_ok();
    if !scope_current() {
        return Err("Доступ к этому списку изменился. Обновите панель.".into());
    }
    // A completed mutation stays completed if timer reconciliation failed;
    // scheduler retries reconciliation, but the plugin will not offer it again.
    Ok(json!({"ok":true, "result":response, "timers_synced":timers_synced}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn voice_grant_is_one_dialog_profile_bound_and_expires() {
        let now = Instant::now();
        let scope = VoiceScope { profile: "owner".into(), generation: 7, epoch: 11, token: "fixture".into(), expires: now + VOICE_WINDOW };
        assert!(scope.current(("owner", 7), 11, now));
        assert!(!scope.current(("owner", 7), 10, now));
        assert!(!scope.current(("owner", 7), 12, now));
        assert!(!scope.current(("owner", 9), 11, now));
        assert!(!scope.current(("guest", 7), 11, now));
        assert!(!scope.current(("owner", 7), 11, now + VOICE_WINDOW));
    }

    #[test]
    fn natural_voice_draft_parses_native_deadline_and_only_exact_confirmation() {
        let raw = "Джарвис, надо закончить презентацию завтра в восемнадцать часов";
        let cmd = voice_words(raw);
        let Some(VoiceIntent::Propose(words)) = voice_intent(raw, &cmd) else { panic!("missing intention"); };
        let now: jiff::Zoned = "2026-12-27T15:00:00+03:00[Europe/Moscow]".parse().unwrap();
        let due: jiff::Timestamp = "2026-12-28T15:00:00Z".parse().unwrap();
        assert_eq!(timers::parse_voice_command(&format!("напомни {words}"), &now),
            Some(timers::TimerCmd::SetReminder { fire_at: due.as_second(), label: "закончить презентацию".into() }));
        assert_eq!(voice_intent("Алиса, что осталось?", &voice_words("Алиса, что осталось?")), Some(VoiceIntent::List));
        assert_eq!(voice_intent("Подтверждаю напоминание!", &voice_words("Подтверждаю напоминание!")), Some(VoiceIntent::Confirm(VoiceConfirmation::Reminder)));
        for raw in ["да", "подтверждаю напоминание?", "не подтверждаю напоминание", "«подтверждаю напоминание»", "просто скажи подтверждаю напоминание"] {
            assert_eq!(voice_intent(raw, &voice_words(raw)), None, "{raw}");
        }
    }

    #[test]
    fn voice_completion_requires_a_unique_owned_active_row() {
        let active = json!({"profile":"owner", "id":"slides", "goal":"Презентация", "due_at_ms":123,
            "timezone":"UTC", "status":"active", "reminder_consent":true, "timer_ref":"commitment-slides"});
        let mut another = active.clone(); another["id"] = json!("meeting"); another["goal"] = json!("Встреча");
        another["timer_ref"] = json!("commitment-meeting");
        let list = json!({"commitments":[active, another]});
        assert!(find_voice_review(&list, "owner", "").is_none());
        assert!(find_voice_review(&list, "guest", "презентация").is_none());
        assert!(find_voice_review(&list, "owner", "презен").is_none());
        let review = find_voice_review(&list, "owner", "презентация").unwrap();
        assert_eq!(review.id, "slides");
        assert!(!review.reviewed_by_panel);
    }

    #[test]
    fn typed_deadline_resolves_station_zone_not_browser_and_rejects_dst_gaps_and_folds() {
        let now: jiff::Timestamp = "2026-01-01T00:00:00Z".parse().unwrap();
        let expected: jiff::Timestamp = "2026-12-27T15:00:00Z".parse().unwrap();
        assert_eq!(local_deadline("2026-12-27T18:00", "Europe/Moscow", now.as_millisecond()).unwrap(), expected.as_millisecond());
        for (local, zone) in [("2026-03-29T02:30", "Europe/Berlin"), ("2026-10-25T02:30", "Europe/Berlin"),
            ("2026-01-01T00:00", "UTC"), ("2027-01-03T00:00", "UTC"), ("2026-02-30T12:00", "UTC"),
            ("2026-03-01T12:00:00", "UTC"), ("2026-03-01T12:00", "Fixture/Unknown")] {
            assert!(local_deadline(local, zone, now.as_millisecond()).is_err(), "{local} {zone}");
        }
        let mut body = json!({"action":"propose", "due_local":"2026-12-27T18:00", "timezone":"Europe/Moscow", "goal":"synthetic goal"});
        normalize_panel_proposal(&mut body, "Europe/Moscow", now.as_millisecond()).unwrap();
        assert!(body.get("due_local").is_none());
        assert_eq!(body["due_at_ms"], expected.as_millisecond());
        let mut moved = json!({"action":"reschedule", "id":"fixture", "due_local":"2026-12-27T18:00", "timezone":"Europe/Moscow"});
        normalize_panel_proposal(&mut moved, "Europe/Moscow", now.as_millisecond()).unwrap();
        assert_eq!(moved["due_at_ms"], expected.as_millisecond());
        let mut stale = json!({"due_local":"2026-12-27T18:00", "timezone":"Europe/Moscow"});
        assert!(normalize_panel_proposal(&mut stale, "UTC", now.as_millisecond()).is_err());
        let mut ambiguous = json!({"due_local":"2026-12-27T18:00", "due_at_ms":1, "timezone":"UTC"});
        assert!(normalize_panel_proposal(&mut ambiguous, "UTC", now.as_millisecond()).is_err());
    }

    #[test]
    fn reviewed_draft_requires_exact_goal_deadline_and_pending_status() {
        let reviewed = ReviewedDraft { goal: "synthetic goal".into(), due_at_ms: 123, timezone: "UTC".into() };
        let pending = json!({"profile":"p1", "id":"draft", "goal":"synthetic goal", "due_at_ms":123,
            "timezone":"UTC", "status":"pending", "reminder_consent":false, "timer_ref":null});
        let list = json!({"commitments":[pending.clone()]});
        assert!(reviewed_draft_matches("p1", "draft", &reviewed, &list));
        assert!(!reviewed_draft_matches("p2", "draft", &reviewed, &list));
        for (field, value) in [("goal",json!("changed")),("due_at_ms",json!(124)),("timezone",json!("Europe/Moscow")),
            ("status",json!("active")),("reminder_consent",json!(true)),("timer_ref",json!("timer"))] {
            let mut item = pending.clone(); item[field] = value;
            assert!(!reviewed_draft_matches("p1", "draft", &reviewed, &json!({"commitments":[item]})), "{field}");
        }
    }

    #[test]
    fn retry_recovers_only_exact_already_confirmed_row_and_rejects_stale_route() {
        let reviewed = ReviewedDraft { goal: "synthetic goal".into(), due_at_ms: 123, timezone: "UTC".into() };
        let active = json!({"profile":"p1", "id":"draft", "goal":"synthetic goal", "due_at_ms":123,
            "timezone":"UTC", "status":"active", "reminder_consent":true, "timer_ref":"commitment-draft"});
        let list = json!({"commitments":[active.clone()]});
        assert_eq!(confirmed_review("p1", "draft", &reviewed, &list), Some(&active));
        assert!(!reviewed_draft_matches("p1", "draft", &reviewed, &list), "active must never be treated as pending");
        for (field, val) in [("goal",json!("changed")),("due_at_ms",json!(124)),("timezone",json!("Europe/Moscow")),
            ("profile",json!("p2")),("status",json!("cancelled")),("reminder_consent",json!(false)),("timer_ref",json!("foreign"))] {
            let mut item = active.clone(); item[field] = val;
            assert!(confirmed_review("p1", "draft", &reviewed, &json!({"commitments":[item]})).is_none(), "{field}");
        }
        assert!(expected_generation_matches(None, 7), "old clients still read/write within profile");
        assert!(expected_generation_matches(Some(&json!(7)), 7));
        assert!(!expected_generation_matches(Some(&json!(7)), 9), "A→B→A generation is not original A");
        assert!(!expected_generation_matches(Some(&json!("7")), 7));
    }

    #[test]
    fn draft_mutations_do_not_reconcile_existing_native_timers() {
        assert!(!mutation_needs_timer_sync(true, false, &json!({"commitment":{"status":"pending"}})));
        assert!(!mutation_needs_timer_sync(false, true, &json!({"timer_ref":null})));
        assert!(mutation_needs_timer_sync(false, false, &json!({"commitment":{"status":"active"}})));
        assert!(mutation_needs_timer_sync(false, true, &json!({"timer_ref":"existing"})));
        assert!(mutation_needs_timer_sync(false, true, &json!({})));
    }

    #[test]
    fn owner_panel_mutations_require_exact_profile_and_guest_state_is_locked() {
        assert!(panel_scope_allowed(false, Audience::Unknown, "owner", None, false));
        assert!(panel_scope_allowed(false, Audience::OwnerOnly, "owner", Some("owner"), true));
        assert!(!panel_scope_allowed(false, Audience::OwnerOnly, "owner", None, true));
        assert!(!panel_scope_allowed(false, Audience::OwnerOnly, "owner", Some("other"), true));
        assert!(!panel_scope_allowed(false, Audience::OwnerOnly, "other", Some("owner"), false));
        assert!(!panel_scope_allowed(true, Audience::OwnerOnly, "owner", Some("owner"), false));
        for audience in [Audience::Guest, Audience::Household] {
            assert!(!panel_scope_allowed(false, audience, "owner", Some("owner"), false));
        }
    }

    #[test]
    fn native_scheduler_survives_restart_without_duplicate_or_generic_ringing() {
        let path = std::env::temp_dir().join(format!("jarvis-w8-{}.json", crate::settings::rand_hex(8)));
        let tz: jiff::Zoned = "2026-12-27T18:00:00[UTC]".parse().unwrap();
        let now = tz.timestamp().as_second();
        let id = native_id("owner", "slides");
        let normal_id;
        {
            let timers = timers::Timers::open(&path);
            normal_id = timers.try_add(timers::Kind::Reminder, now + 60, 0,
                "ordinary".into(), vec![]).unwrap().id;
            let plan = [(id.clone(), now)];
            timers.sync_commitment_timers(PREFIX, &format!("{PREFIX}owner:"), &plan).unwrap();
            timers.sync_commitment_timers(PREFIX, &format!("{PREFIX}owner:"), &plan).unwrap();
            assert_eq!(timers.list().len(), 1);
            assert!(timers.get(&id).is_none());
        }
        let timers = timers::Timers::open(&path);
        let fired = timers.check_due(now, &tz).unwrap();
        assert_eq!(fired.id, id);
        assert!(fired.label.is_empty());
        assert!(!timers.is_ringing());
        assert!(timers.check_due(now, &tz).is_none());
        assert_eq!(timers.list()[0].id, normal_id);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn deferred_due_item_can_be_reconciled_without_duplicate_or_generic_ringing() {
        let path = std::env::temp_dir().join(format!("jarvis-w8-focus-retry-{}.json", crate::settings::rand_hex(8)));
        let tz: jiff::Zoned = "2026-12-27T18:00:00[UTC]".parse().unwrap();
        let now = tz.timestamp().as_second();
        let id = native_id("owner", "deferred");
        let plans = [(id.clone(), now)];
        let timers = timers::Timers::open(&path);
        timers.sync_commitment_timers(PREFIX, &format!("{PREFIX}owner:"), &plans).unwrap();
        assert_eq!(timers.check_due(now, &tz).unwrap().id, id);
        // Model Focus/provider refusal: the plugin still has the original
        // pending offer in its timer snapshot; no ordinary reminder rang.
        assert!(!timers.is_ringing());
        assert!(timers.check_due(now, &tz).is_none());
        timers.sync_commitment_timers(PREFIX, &format!("{PREFIX}owner:"), &plans).unwrap();
        timers.sync_commitment_timers(PREFIX, &format!("{PREFIX}owner:"), &plans).unwrap();
        assert_eq!(timers.check_due(now + 30, &tz).unwrap().id, id);
        assert!(!timers.is_ringing());
        // Model the durable plugin offer now committed: empty desired plan
        // cannot re-arm a duplicate on following reconciliation.
        timers.sync_commitment_timers(PREFIX, &format!("{PREFIX}owner:"), &[]).unwrap();
        assert!(timers.check_due(now + 60, &tz).is_none());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn native_plans_are_scoped_stable_exact_and_rounded_up() {
        let e = json!({"id":"slides","timer_ref":"commitment-slides","due_at_ms":1_798_350_000_123i64});
        let expected = vec![("jn-commitment:owner:slides".to_owned(), 1_798_350_001)];
        assert_eq!(native_plans("owner", json!({"timers":[e.clone()]})).unwrap(), expected);
        assert!(native_plans("owner", json!({"timers":[e.clone(), e.clone()]})).is_err());
        assert!(native_plans("wrong:scope", json!({"timers":[e.clone()]})).is_err());
        let mut foreign = e;
        foreign["timer_ref"] = json!("commitment-other");
        assert!(native_plans("owner",json!({"timers":[foreign]})).is_err());
    }
}
