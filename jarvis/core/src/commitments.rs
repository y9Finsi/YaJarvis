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
            if !available(&e) || e.is_private_mode() {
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
    if e.is_private_mode() || !available(e) || e.store.with(|s| s.active_profile().id != profile) {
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

pub(crate) async fn panel(e: &Engine, mut body: Value, mutate: bool) -> Result<Value, String> {
    let _guard = e.commitment_lock.lock().await;
    let (profile, _, generation) = e.store.active_route_scope();
    let expected = body.as_object_mut().and_then(|b| b.remove("expected_profile"));
    if !available(e) || !panel_scope_allowed(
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
    let response = e.host.commitments_rpc(PLUGIN, &profile, body).await
        .map_err(|_| "Не удалось выполнить действие с договорённостью.")?;
    // A profile/privacy change while the RPC was in flight may happen after a
    // mutation already persisted. Do not send its personal response to the
    // newly active profile, including when reconciliation fails.
    if !panel_still_scoped(e, &profile, generation) {
        return Err("Доступ к этому списку изменился. Обновите панель.".into());
    }
    if !mutate {
        return Ok(response);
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
