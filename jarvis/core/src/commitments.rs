//! W8: bridge the owner-only brain-ext lifecycle to native timers. The
//! scheduler receives deadlines and opaque ids, never the agreed goal.
use crate::{engine::Engine, timers};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

const PLUGIN: &str = "jarvis-brain-ext";
const PREFIX: &str = "jn-commitment:";
const NOTICE: &str = "Пришло время договорённости. Откройте её в панели, если нужна помощь.";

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

/// Called by the existing native scheduler. The plugin commits its one-time
/// offer before responding, so a replay/reboot cannot cause another notice.
/// Personal text is never forwarded to the speaker or journal.
pub(crate) async fn on_due(e: &Engine, item: &timers::Item) -> bool {
    let _guard = e.commitment_lock.lock().await;
    let Some((profile, id)) = parse_native_id(&item.id) else { return false };
    if e.is_private_mode() || !available(e) || e.store.with(|s| s.active_profile().id != profile) {
        return false;
    }
    let Ok(result) = e.host.commitments_rpc(PLUGIN, profile, json!({"action":"timer_due","id":id})).await else {
        return false;
    };
    result["offer"].as_str().is_some_and(|offer| !offer.is_empty())
}

pub(crate) fn deliver_neutral(e: &Engine) {
    if e.is_private_mode() {
        return;
    }
    if !e.scenario_output_allowed() || e.store.with(|s| s.ambient.night_paused_at(Engine::now_ms())) {
        e.timers.add_missed(true, NOTICE, e.store.now().timestamp().as_second());
        return;
    }
    if e.say_scenario_checked(NOTICE).is_err() && !e.is_private_mode() {
        e.timers.add_missed(true, NOTICE, e.store.now().timestamp().as_second());
    }
}

pub(crate) async fn panel(e: &Engine, body: Value, mutate: bool) -> Result<Value, String> {
    let _guard = e.commitment_lock.lock().await;
    if e.is_private_mode() || !available(e) {
        return Err("Договорённости сейчас недоступны.".into());
    }
    let profile = e.store.with(|s| s.active_profile().id);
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
    if mutate && reconcile(e, &profile).await.is_err() {
        // RPC may have persisted successfully: never claim it was rejected.
        // Next periodic reconciliation or an idempotent retry repairs the timer.
        return Ok(json!({"ok":true, "result":response, "timers_synced":false}));
    }
    if e.store.with(|s| s.active_profile().id != profile) {
        return Err("Профиль сменился. Обновите список в панели.".into());
    }
    if mutate {
        Ok(json!({"ok":true, "result":response, "timers_synced":true}))
    } else {
        Ok(response)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
