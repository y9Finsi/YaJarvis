//! Owner-selected, bounded local privacy pause. A focus grant is RAM-only,
//! tied to the active route, and never enables or resumes a speech path.

use serde::Serialize;
use std::time::{Duration, Instant};

pub(crate) const MAX_MINUTES: u32 = 480;

#[derive(Clone, Debug)]
struct Grant {
    profile: String,
    engine: String,
    route_generation: u64,
    expires: Instant,
    expires_at_ms: u64,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ManualFocus {
    grant: Option<Grant>,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct Snapshot {
    pub active: bool,
    pub expires_at_ms: Option<u64>,
    pub profile: String,
    pub engine: String,
    pub route_generation: u64,
}

impl ManualFocus {
    pub fn clear(&mut self) { self.grant = None; }

    pub fn active_at(&self, now: Instant) -> bool {
        self.grant.as_ref().is_some_and(|grant| now < grant.expires)
    }

    pub fn synchronize(&mut self, route: &(String, String, u64), now: Instant) {
        if self.grant.as_ref().is_some_and(|g| now >= g.expires
            || g.profile != route.0 || g.engine != route.1 || g.route_generation != route.2)
        {
            self.clear();
        }
    }

    pub fn activate(
        &mut self,
        route: &(String, String, u64),
        expected_profile: Option<&str>,
        expected_engine: Option<&str>,
        expected_generation: Option<u64>,
        acknowledge: bool,
        minutes: u32,
        now: Instant,
        wall_ms: u64,
    ) -> Result<(), &'static str> {
        self.synchronize(route, now);
        if !acknowledge || !(1..=MAX_MINUTES).contains(&minutes) {
            return Err("Подтвердите паузу с ограниченным сроком до 8 часов.");
        }
        // An unconfigured (empty) engine is a valid route for a restriction;
        // it must still match exactly, not act as a wildcard.
        if route.0.is_empty() ||
            expected_profile != Some(route.0.as_str()) || expected_engine != Some(route.1.as_str())
            || expected_generation != Some(route.2)
        {
            return Err("Профиль или голосовой движок изменился. Обновите панель.");
        }
        if self.grant.is_some() {
            return Err("Фокус уже включён. Сначала завершите действующую паузу.");
        }
        let duration = Duration::from_secs(u64::from(minutes) * 60);
        self.grant = Some(Grant {
            profile: route.0.clone(),
            engine: route.1.clone(),
            route_generation: route.2,
            expires: now + duration,
            expires_at_ms: wall_ms.saturating_add(duration.as_millis() as u64),
        });
        Ok(())
    }

    pub fn snapshot(&mut self, route: &(String, String, u64), now: Instant) -> Snapshot {
        self.synchronize(route, now);
        Snapshot {
            active: self.grant.is_some(),
            expires_at_ms: self.grant.as_ref().map(|g| g.expires_at_ms),
            profile: route.0.clone(),
            engine: route.1.clone(),
            route_generation: route.2,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_route_ack_finite_ttl_and_monotonic_expiry() {
        let now = Instant::now();
        let route = ("owner".into(), "fixture".into(), 7);
        let mut focus = ManualFocus::default();
        for (profile, engine, revision, ack, minutes) in [
            ("owner", "fixture", 7, false, 1),
            ("owner", "fixture", 7, true, 0),
            ("owner", "fixture", 7, true, MAX_MINUTES + 1),
            ("different", "fixture", 7, true, 1),
            ("owner", "different", 7, true, 1),
            ("owner", "fixture", 6, true, 1),
        ] {
            assert!(focus.activate(&route, Some(profile), Some(engine), Some(revision), ack, minutes, now, 0).is_err());
            assert!(!focus.snapshot(&route, now).active);
        }
        focus.activate(&route, Some("owner"), Some("fixture"), Some(7), true, 1, now, 500).unwrap();
        assert_eq!(focus.snapshot(&route, now).expires_at_ms, Some(60_500));
        assert!(focus.activate(&route, Some("owner"), Some("fixture"), Some(7), true, 2, now, 500).is_err());
        assert!(focus.active_at(now + Duration::from_secs(59)));
        assert!(!focus.snapshot(&route, now + Duration::from_secs(60)).active);
        assert!(focus.snapshot(&route, now + Duration::from_secs(60)).expires_at_ms.is_none());
    }

    #[test]
    fn unconfigured_engine_is_a_valid_but_exact_restrictive_scope() {
        let now = Instant::now();
        let route = ("owner".into(), "".into(), 3);
        let mut focus = ManualFocus::default();
        assert!(focus.activate(&route, Some("owner"), None, Some(3), true, 30, now, 0).is_err());
        assert!(focus.activate(&route, Some("owner"), Some("other"), Some(3), true, 30, now, 0).is_err());
        focus.activate(&route, Some("owner"), Some(""), Some(3), true, 30, now, 0).unwrap();
        assert!(focus.snapshot(&route, now).active);
        assert!(!focus.snapshot(&("owner".into(), "configured".into(), 4), now).active);
    }

    #[test]
    fn no_profile_generation_reuse_or_restart_and_stop_clears_only_this_grant() {
        let now = Instant::now();
        let route = ("owner".into(), "fixture".into(), 7);
        let mut focus = ManualFocus::default();
        focus.activate(&route, Some("owner"), Some("fixture"), Some(7), true, 30, now, 0).unwrap();
        // A -> B -> A cannot restore the first scope.
        assert!(!focus.snapshot(&("owner".into(), "fixture".into(), 9), now).active);
        assert!(!focus.snapshot(&route, now).active);
        focus.activate(&route, Some("owner"), Some("fixture"), Some(7), true, 30, now, 0).unwrap();
        focus.clear();
        assert!(!focus.snapshot(&route, now).active);
        assert!(!ManualFocus::default().snapshot(&route, now).active);
    }
}
