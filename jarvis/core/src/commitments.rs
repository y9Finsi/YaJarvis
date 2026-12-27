//! W8: bridge the owner-only brain-ext lifecycle to native timers. The
//! scheduler receives deadlines and opaque ids, never the agreed goal.
use crate::{ambient_policy::Audience, engine::Engine, timers};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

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
    e.host.commitments_available(PLUGIN)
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
            let _guard = e.commitment_lock.lock().await;
            if !available(&e) || e.is_private_mode() || e.manual_focus_active() {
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
    if e.is_private_mode() || e.manual_focus_active() || !available(e) || e.store.with(|s| s.active_profile().id != profile) {
        return;
    }
    // Older plugin versions return the private proposal inside "offer".
    // Its content is deliberately discarded; the owner's list is authoritative.
    let _ = e.host.commitments_rpc(PLUGIN, profile, json!({"action":"timer_due","id":id})).await;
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

#[derive(Deserialize)]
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

pub(crate) async fn panel(e: &Engine, mut body: Value, mutate: bool) -> Result<Value, String> {
    let _guard = e.commitment_lock.lock().await;
    let (profile, _, generation) = e.store.active_route_scope();
    let expected = body.as_object_mut().and_then(|b| b.remove("expected_profile"));
    let expected_generation = body.as_object_mut().and_then(|b| b.remove("expected_route_generation"));
    let reviewed = body.as_object_mut().and_then(|b| b.remove("expected_draft"));
    if !expected_generation_matches(expected_generation.as_ref(), generation) || !available(e) || !panel_scope_allowed(
        e.is_private_mode(), e.current_audience(), &profile, expected.as_ref().and_then(Value::as_str), mutate,
    ) {
        return Err("Договорённости сейчас недоступны. После смены профиля обновите список.".into());
    }
    let Some(action) = body["action"].as_str() else { return Err("Укажите действие.".into()) };
    let allowed = !mutate && action == "list"
        || mutate && matches!(action, "propose" | "confirm" | "reschedule" | "cancel" | "complete" | "delete");
    if !allowed || body.get("profile").is_some() || body.get("audience").is_some() {
        return Err("Неподдерживаемое действие.".into());
    }
    if action == "confirm" && body["consent"].as_bool() != Some(true) {
        return Err("Подтвердите создание напоминания.".into());
    }
    let proposal = action == "propose";
    let cancellation = action == "cancel";
    if let Some(reviewed) = reviewed {
        // New owner UI confirms/cancels the exact draft shown. Old API clients
        // without this optional optimistic guard remain supported.
        if !matches!(action, "confirm" | "cancel") { return Err("Проверьте выбранный черновик.".into()); }
        let reviewed: ReviewedDraft = serde_json::from_value(reviewed).map_err(|_| "Проверьте выбранный черновик.")?;
        let id = body["id"].as_str().filter(|id| valid_id(id, 48)).ok_or("Проверьте выбранный черновик.")?;
        let list = e.host.commitments_rpc(PLUGIN, &profile, json!({"action":"list"})).await
            .map_err(|_| "Не удалось проверить черновик.")?;
        if !panel_still_scoped(e, &profile, generation) {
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
    if proposal {
        let station_zone = e.store.with(|s| s.timezone.clone());
        normalize_panel_proposal(&mut body, &station_zone, jiff::Timestamp::now().as_millisecond())?;
    }
    let response = e.host.commitments_rpc(PLUGIN, &profile, body).await
        .map_err(|_| "Не удалось выполнить действие с договорённостью.")?;
    // A profile/privacy change while the RPC was in flight may happen after a
    // mutation already persisted. Do not send its personal response to the
    // newly active profile, including when reconciliation fails.
    if !panel_still_scoped(e, &profile, generation) {
        return Err("Доступ к этому списку изменился. Обновите панель.".into());
    }
    if !mutate {
        let mut response = response;
        let fields = response.as_object_mut().ok_or("Не удалось прочитать договорённости.")?;
        fields.insert("server_now_ms".into(), json!(jiff::Timestamp::now().as_millisecond()));
        fields.insert("route_generation".into(), json!(generation));
        return Ok(response);
    }
    // A draft is RAM-only in the local plugin, with no reminder consent or
    // timer_ref. Never touch the native timer scheduler merely for proposing it.
    // Cancelling a pending draft has no timer reference either.
    if !mutation_needs_timer_sync(proposal, cancellation, &response) {
        return Ok(json!({"ok":true, "result":response, "timers_synced":false, "draft_only":true}));
    }
    let timers_synced = reconcile(e, &profile).await.is_ok();
    if !panel_still_scoped(e, &profile, generation) {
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
