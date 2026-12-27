//! Current foreground session only. No PCM, timestamps, transcript, identity
//! or per-frame history is retained. The API publishes numeric aggregates only.

use std::time::{Duration, Instant};

pub(crate) const TTL: Duration = Duration::from_secs(90);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Setup {
    pub route_generation: u64,
    // Settings changed even if the gain values were restored before the next probe.
    // Internal only; the offered consent epoch binds this revision.
    pub calibration_revision: u64,
    pub gain_db: i64,
    pub boost_db: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ConsentScope {
    pub route_generation: u64,
    pub gain_db: i64,
    pub boost_db: i64,
    pub consent_epoch: u64,
}

impl ConsentScope {
    fn new(setup: Setup, consent_epoch: u64) -> Self {
        Self { route_generation: setup.route_generation, gain_db: setup.gain_db,
            boost_db: setup.boost_db, consent_epoch }
    }
}

#[derive(Clone, Copy)]
struct Offer {
    setup: Setup,
    scope: ConsentScope,
    expires: Instant,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Key {
    pub epoch: u64,
    pub session: usize, // process-local identity; never serialized
    pub route_generation: u64,
    pub calibration_revision: u64,
    pub gain_db: i64,
    pub boost_db: i64,
}

impl Key {
    fn setup(self) -> Setup {
        Setup {
            route_generation: self.route_generation,
            calibration_revision: self.calibration_revision,
            gain_db: self.gain_db,
            boost_db: self.boost_db,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Probe {
    Inactive, // explicit stop, mute, private mode, another profile
    Busy,     // lock contention: don't treat this as session termination
    Idle(Setup),
    Waiting(Setup), // ordinary dialogue opening; must not arm mid-opening
    Active {
        key: Key,
        sampling: bool,
        turn_done: bool,
    },
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(crate) struct Levels {
    pub samples: u64,
    pub peak: u16,
    pub knee_samples: u64,
    pub near_clip_samples: u64,
    pub rail_samples: u64,
    pub energetic_samples: u64,
    squares: u128,
}

impl Levels {
    pub(crate) fn from(samples: &[i16]) -> Self {
        let mut out = Self::default();
        for &s in samples {
            let a = s.unsigned_abs();
            out.samples += 1;
            out.peak = out.peak.max(a);
            out.knee_samples += u64::from(a >= 29000);
            // Global gain's soft-clipped plateau is ~32745, not 32767.
            out.near_clip_samples += u64::from(a >= 32700);
            out.rail_samples += u64::from(a >= 32767);
            out.energetic_samples += u64::from(a >= 100);
            out.squares += u128::from(a) * u128::from(a);
        }
        out
    }

    fn merge(&mut self, next: Self) {
        self.samples = self.samples.saturating_add(next.samples);
        self.peak = self.peak.max(next.peak);
        self.knee_samples = self.knee_samples.saturating_add(next.knee_samples);
        self.near_clip_samples = self
            .near_clip_samples
            .saturating_add(next.near_clip_samples);
        self.rail_samples = self.rail_samples.saturating_add(next.rail_samples);
        self.energetic_samples = self
            .energetic_samples
            .saturating_add(next.energetic_samples);
        self.squares = self.squares.saturating_add(next.squares);
    }

    pub(crate) fn rms(self) -> Option<f64> {
        (self.samples != 0).then(|| (self.squares as f64 / self.samples as f64).sqrt())
    }

    fn high(self) -> bool {
        // Deliberately conservative: meaningful compression evidence, not a
        // single click and not an ASR or speech detector.
        self.knee_samples >= 32 && self.knee_samples.saturating_mul(200) >= self.samples
            || self.near_clip_samples >= 16
                && self.near_clip_samples.saturating_mul(1000) >= self.samples
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Stages {
    pub vqe_input: Levels,
    pub global_gain_output: Levels,
    pub aec_output: Levels,
    pub provider_input: Levels,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Advice {
    Insufficient,
    AlreadyHighAtVqe,
    LowerGlobal(i64),
    LowerBoost(i64),
    BoostAtMinimum,
    AecOutputHigh,
    NoCompressionEvidence,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum State {
    Armed,
    Sampling,
    Ready,
}

#[derive(Clone, Copy)]
pub(crate) struct Snapshot {
    pub state: State,
    pub remaining_ms: u64,
    pub gain_db: i64,
    pub boost_db: i64,
    pub sampling: bool,
    pub stages: Stages,
    pub advice: Advice,
}

/// One explicit consent, next ordinary selected session, no renewal. Only a
/// bounded aggregate is held; the time field is a single expiry, not a history.
#[derive(Default)]
pub(crate) struct Tracker {
    last_consent_epoch: u64,
    offered: Option<Offer>,
    setup: Option<Setup>,
    deadline: Option<Instant>,
    key: Option<Key>,
    ready: bool,
    stages: Stages,
}

impl Tracker {
    pub(crate) fn clear(&mut self) {
        // Never reuse a ticket after explicit revocation, completion or expiry.
        let last_consent_epoch = self.last_consent_epoch;
        *self = Self::default();
        self.last_consent_epoch = last_consent_epoch;
    }

    pub(crate) fn engaged(&mut self, now: Instant) -> bool {
        if self.deadline.is_some_and(|deadline| now >= deadline) {
            self.clear();
        }
        self.deadline.is_some()
    }

    /// Bounded one-use offer. Repeated eligible GETs share the same ticket
    /// until consumed, revoked, expired or the exact setup changes.
    pub(crate) fn offer(&mut self, probe: Probe, now: Instant) -> Option<ConsentScope> {
        if self.engaged(now) { return None; }
        let Probe::Idle(setup) = probe else {
            // Contention is not an observed state change; don't rotate on a
            // harmless busy-lock poll. Explicit ineligibility does revoke.
            if !matches!(probe, Probe::Busy) { self.offered = None; }
            return None;
        };
        if let Some(offer) = self.offered.filter(|o| o.setup == setup && now < o.expires) {
            return Some(offer.scope);
        }
        self.offered = None;
        let epoch = self.last_consent_epoch.checked_add(1).filter(|n| *n < (1u64 << 52))?;
        self.last_consent_epoch = epoch;
        let scope = ConsentScope::new(setup, epoch);
        self.offered = Some(Offer { setup, scope, expires: now + TTL });
        Some(scope)
    }

    /// The exact outstanding offer and live setup must both match: neither a
    /// delayed POST nor a previously consumed/revoked ticket can arm a turn.
    pub(crate) fn arm(&mut self, probe: Probe, expected: ConsentScope, now: Instant) -> Result<(), &'static str> {
        if self.engaged(now) {
            return Err("Сначала завершите предыдущее измерение.");
        }
        let Probe::Idle(setup) = probe else {
            if !matches!(probe, Probe::Busy) { self.offered = None; }
            return Err(
                "Измерение можно включить только до нового разговора Gemini Live + Bio, с включенным микрофоном и вне приватного режима.",
            );
        };
        let stale = "Разрешение измерения устарело. Обновите статус и подтвердите измерение заново.";
        let Some(offer) = self.offered else { return Err(stale); };
        if offer.setup != setup || now >= offer.expires {
            self.offered = None;
            return Err(stale);
        }
        if offer.scope != expected {
            // A stale request cannot consume a different valid tab's ticket.
            return Err(stale);
        }
        self.offered = None; // consume before arming
        self.setup = Some(setup);
        self.deadline = Some(now + TTL);
        Ok(())
    }

    fn sync(&mut self, probe: Probe, now: Instant) -> Option<(Setup, bool)> {
        if !self.engaged(now) {
            return None;
        }
        let setup = self.setup?;
        match probe {
            Probe::Inactive => {
                self.clear();
                None
            }
            Probe::Busy => None,
            Probe::Idle(current) | Probe::Waiting(current) => {
                if current != setup {
                    self.clear();
                    return None;
                }
                // Natural end of the claimed dialogue may precede the panel's
                // read. Preserve only its aggregates, never resume sampling.
                if self.key.is_some() {
                    self.ready = true;
                }
                Some((setup, false))
            }
            Probe::Active {
                key,
                sampling,
                turn_done,
            } => {
                if key.setup() != setup || self.key.is_some_and(|old| old != key) {
                    self.clear(); // profile/route/gain/session changed
                    return None;
                }
                self.key = Some(key);
                if turn_done {
                    self.ready = true;
                }
                Some((setup, sampling && !self.ready))
            }
        }
    }

    pub(crate) fn ticket(&mut self, probe: Probe, now: Instant) -> Option<Key> {
        self.sync(probe, now)
            .and_then(|(_, sampling)| if sampling { self.key } else { None })
    }

    pub(crate) fn record_gain(
        &mut self,
        probe: Probe,
        now: Instant,
        expected: Key,
        gain: i64,
        before: Levels,
        after: Levels,
    ) {
        if self.ticket(probe, now) == Some(expected) && expected.gain_db == gain {
            self.stages.vqe_input.merge(before);
            self.stages.global_gain_output.merge(after);
        }
    }

    pub(crate) fn record_boost(
        &mut self,
        probe: Probe,
        now: Instant,
        expected: Key,
        boost: i64,
        before: Levels,
        after: Levels,
    ) {
        if self.ticket(probe, now) == Some(expected) && expected.boost_db == boost {
            self.stages.aec_output.merge(before);
            self.stages.provider_input.merge(after);
        }
    }

    pub(crate) fn snapshot(&mut self, probe: Probe, now: Instant) -> Option<Snapshot> {
        let (setup, sampling) = self.sync(probe, now)?;
        Some(Snapshot {
            state: if self.ready {
                State::Ready
            } else if self.key.is_some() {
                State::Sampling
            } else {
                State::Armed
            },
            remaining_ms: self.deadline?.saturating_duration_since(now).as_millis() as u64,
            gain_db: setup.gain_db,
            boost_db: setup.boost_db,
            sampling,
            stages: self.stages,
            advice: self.advice(setup),
        })
    }

    fn advice(&self, key: Setup) -> Advice {
        let s = self.stages;
        // Need listening-time PCM and adequate signal evidence at both ends.
        // Energy is NOT proof a human spoke; recommendations need a deliberate
        // manual speech test, and are never applied automatically.
        if s.vqe_input.samples < 32000
            || s.provider_input.samples < 32000
            || s.vqe_input.energetic_samples < 8000
            || s.aec_output.energetic_samples < 8000
        {
            Advice::Insufficient
        } else if s.vqe_input.high() {
            Advice::AlreadyHighAtVqe
        } else if s.global_gain_output.high() && key.gain_db > 0 {
            Advice::LowerGlobal((key.gain_db - 3).max(0))
        } else if s.aec_output.high() {
            Advice::AecOutputHigh
        } else if s.provider_input.high() {
            if key.boost_db > 5 {
                Advice::LowerBoost((key.boost_db - 3).max(5))
            } else {
                Advice::BoostAtMinimum
            }
        } else {
            Advice::NoCompressionEvidence
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn setup(route_generation: u64, gain_db: i64, boost_db: i64) -> Setup {
        Setup {
            route_generation,
            calibration_revision: route_generation,
            gain_db,
            boost_db,
        }
    }
    fn active(epoch: u64, setup: Setup, sampling: bool, turn_done: bool) -> Probe {
        Probe::Active {
            key: Key {
                epoch,
                session: 8,
                route_generation: setup.route_generation,
                calibration_revision: setup.calibration_revision,
                gain_db: setup.gain_db,
                boost_db: setup.boost_db,
            },
            sampling,
            turn_done,
        }
    }
    fn levels(sample: i16, count: usize) -> Levels {
        Levels::from(&vec![sample; count])
    }

    #[test]
    fn exact_positive_negative_and_global_gain_plateau_counters() {
        let stats = Levels::from(&[0, 100, -29000, 32745, -32768]);
        assert_eq!(stats.samples, 5);
        assert_eq!(stats.peak, 32768);
        assert_eq!(stats.knee_samples, 3);
        assert_eq!(stats.near_clip_samples, 2);
        assert_eq!(stats.rail_samples, 1);
        assert_eq!(stats.energetic_samples, 4);
        let expected =
            ((100f64.powi(2) + 29000f64.powi(2) + 32745f64.powi(2) + 32768f64.powi(2)) / 5.).sqrt();
        assert!((stats.rms().unwrap() - expected).abs() < 1e-8);
        assert!(Levels::default().rms().is_none());
    }

    fn arm(tracker: &mut Tracker, setup: Setup, now: Instant) -> ConsentScope {
        let consent = tracker.offer(Probe::Idle(setup), now).unwrap();
        tracker.arm(Probe::Idle(setup), consent, now).unwrap();
        consent
    }

    #[test]
    fn no_opt_in_no_capture_and_no_mid_conversation_consent() {
        let now = Instant::now();
        let s = setup(1, 12, 10);
        let p = active(1, s, true, false);
        let mut t = Tracker::default();
        assert!(t.ticket(p, now).is_none());
        assert!(t.snapshot(p, now).is_none());
        let unissued = ConsentScope::new(s, 1);
        assert!(t.arm(p, unissued, now).is_err());
        assert!(t.arm(Probe::Waiting(s), unissued, now).is_err());
        assert!(t.arm(Probe::Inactive, unissued, now).is_err());
        let consent = arm(&mut t, s, now);
        let snap = t.snapshot(Probe::Idle(s), now).unwrap();
        assert_eq!(snap.state, State::Armed);
        assert_eq!(snap.remaining_ms, 90000);
        assert_eq!(snap.stages.vqe_input.samples, 0);
        assert!(t.arm(Probe::Idle(s), consent, now).is_err());
        assert!(t.ticket(Probe::Idle(s), now).is_none());
    }

    #[test]
    fn delayed_consent_cannot_arm_new_or_restored_route_or_changed_gain() {
        let now = Instant::now();
        let original = setup(100, 12, 10);
        let mut tracker = Tracker::default();
        let stale = tracker.offer(Probe::Idle(original), now).unwrap();
        for current in [
            Probe::Idle(setup(101, 12, 10)), // A -> B
            Probe::Idle(setup(102, 12, 10)), // A -> B -> A, same gains but new generation
            Probe::Idle(setup(100, 9, 10)),
            Probe::Idle(setup(100, 12, 7)),
            Probe::Inactive,
            Probe::Busy,
            Probe::Waiting(original),
            active(1, original, true, false),
        ] {
            assert!(tracker.arm(current, stale, now).is_err());
            assert!(!tracker.engaged(now));
            assert!(tracker.snapshot(current, now).is_none());
        }
        let restored = setup(102, 12, 10);
        let current = arm(&mut tracker, restored, now);
        assert_eq!(tracker.snapshot(Probe::Idle(restored), now).unwrap().remaining_ms, TTL.as_millis() as u64);
        assert!(tracker.arm(Probe::Idle(restored), current, now + Duration::from_secs(1)).is_err());
        assert_eq!(tracker.snapshot(Probe::Idle(restored), now + Duration::from_secs(1)).unwrap().remaining_ms, 89000);
        assert!(!tracker.engaged(now + TTL));
    }

    #[test]
    fn consent_ticket_is_stable_one_use_and_revoked_on_clear_expiry_or_setup_revision() {
        let now = Instant::now();
        let s = setup(10, 12, 10);
        let mut tracker = Tracker::default();
        let old = tracker.offer(Probe::Idle(s), now).unwrap();
        assert_eq!(tracker.offer(Probe::Idle(s), now + Duration::from_secs(1)), Some(old));
        assert_eq!(tracker.offer(Probe::Busy, now), None);
        assert_eq!(tracker.offer(Probe::Idle(s), now), Some(old));
        tracker.clear(); // DELETE or mute, even before POST arrives
        assert!(tracker.arm(Probe::Idle(s), old, now).is_err());
        let next = tracker.offer(Probe::Idle(s), now).unwrap();
        assert!(next.consent_epoch > old.consent_epoch);
        assert!(tracker.arm(Probe::Idle(s), old, now).is_err());
        tracker.arm(Probe::Idle(s), next, now).unwrap();
        assert!(tracker.arm(Probe::Idle(s), next, now).is_err());
        assert!(!tracker.engaged(now + TTL));
        assert!(tracker.arm(Probe::Idle(s), next, now + TTL).is_err());

        let offered = tracker.offer(Probe::Idle(s), now + TTL).unwrap();
        assert!(tracker.arm(Probe::Idle(s), offered, now + TTL + TTL).is_err());
        let recent = tracker.offer(Probe::Idle(s), now + TTL + TTL).unwrap();
        // Gain A -> B -> A yields the same displayed values but a new settings revision.
        let restored = Setup { calibration_revision: s.calibration_revision + 2, ..s };
        assert!(tracker.arm(Probe::Idle(restored), recent, now + TTL + TTL).is_err());
        let fresh = tracker.offer(Probe::Idle(restored), now + TTL + TTL).unwrap();
        assert!(fresh.consent_epoch > recent.consent_epoch);
        tracker.arm(Probe::Idle(restored), fresh, now + TTL + TTL).unwrap();
        assert_eq!(tracker.snapshot(Probe::Idle(restored), now + TTL + TTL).unwrap().remaining_ms, 90_000);
    }

    #[test]
    fn one_turn_ready_does_not_resume_and_natural_end_retains_aggregate_until_ack() {
        let now = Instant::now();
        let s = setup(1, 12, 10);
        let p = active(1, s, true, false);
        let mut t = Tracker::default();
        arm(&mut t, s, now);
        let k = t.ticket(p, now).unwrap();
        t.record_gain(p, now, k, 12, levels(100, 160), levels(398, 160));
        assert_eq!(t.snapshot(p, now).unwrap().state, State::Sampling);
        let reply = active(1, s, false, true);
        assert!(t.ticket(reply, now).is_none());
        assert_eq!(t.snapshot(reply, now).unwrap().state, State::Ready);
        t.record_gain(p, now, k, 12, levels(30000, 160), levels(32745, 160));
        let snap = t.snapshot(Probe::Idle(s), now).unwrap();
        assert_eq!(snap.stages.vqe_input.samples, 160);
        assert_eq!(snap.stages.global_gain_output.peak, 398);
        assert_eq!(snap.state, State::Ready);
        t.clear(); // explicit user acknowledgement
        assert!(t.snapshot(Probe::Idle(s), now).is_none());
    }

    #[test]
    fn expiry_profile_switch_gain_change_stop_mute_and_new_session_clear() {
        let now = Instant::now();
        let s = setup(1, 12, 10);
        let p = active(1, s, true, false);
        for invalid in [
            Probe::Inactive,
            Probe::Idle(setup(2, 12, 10)),
            Probe::Idle(setup(1, 9, 10)),
            active(2, s, true, false),
        ] {
            let mut t = Tracker::default();
            arm(&mut t, s, now);
            let k = t.ticket(p, now).unwrap();
            t.record_gain(p, now, k, 12, levels(100, 160), levels(398, 160));
            assert!(t.snapshot(invalid, now).is_none());
            assert!(t.snapshot(p, now).is_none());
        }
        let mut t = Tracker::default();
        arm(&mut t, s, now);
        assert!(t.engaged(now + TTL - Duration::from_millis(1)));
        assert_eq!(
            t.snapshot(Probe::Idle(s), now + TTL - Duration::from_millis(1))
                .unwrap()
                .remaining_ms,
            1
        );
        assert!(!t.engaged(now + TTL));
        assert!(t.snapshot(p, now + TTL).is_none());
    }

    #[test]
    fn stale_samples_contended_and_playback_do_not_create_new_measurement() {
        let now = Instant::now();
        let s = setup(1, 12, 10);
        let p = active(1, s, true, false);
        let paused = active(1, s, false, false);
        let mut t = Tracker::default();
        arm(&mut t, s, now);
        let k = t.ticket(p, now).unwrap();
        t.record_gain(p, now, k, 12, levels(300, 160), levels(1000, 160));
        assert!(t.snapshot(Probe::Busy, now).is_none());
        assert!(t.ticket(paused, now).is_none());
        t.record_gain(paused, now, k, 12, levels(32000, 160), levels(32745, 160));
        assert_eq!(
            t.snapshot(p, now).unwrap().stages.global_gain_output.peak,
            1000
        );
        t.clear();
        t.record_gain(p, now, k, 12, levels(123, 160), levels(398, 160));
        assert!(t.snapshot(p, now).is_none());
    }

    fn measured(
        raw: i16,
        gain: i16,
        clean: i16,
        boost: i16,
        gain_db: i64,
        boost_db: i64,
    ) -> Snapshot {
        let now = Instant::now();
        let s = setup(1, gain_db, boost_db);
        let mut t = Tracker::default();
        arm(&mut t, s, now);
        let p = active(1, s, true, false);
        let k = t.ticket(p, now).unwrap();
        t.record_gain(p, now, k, gain_db, levels(raw, 32000), levels(gain, 32000));
        t.record_boost(
            p,
            now,
            k,
            boost_db,
            levels(clean, 32000),
            levels(boost, 32000),
        );
        t.snapshot(active(1, s, false, true), now).unwrap()
    }

    #[test]
    fn calibration_never_suggests_gain_increase_from_silence_and_attributes_compression() {
        assert_eq!(measured(0, 0, 0, 0, 12, 10).advice, Advice::Insufficient);
        assert_eq!(
            measured(500, 2000, 1800, 5700, 12, 10).advice,
            Advice::NoCompressionEvidence
        );
        assert_eq!(
            measured(32745, 32745, 1400, 4500, 12, 10).advice,
            Advice::AlreadyHighAtVqe
        );
        assert_eq!(
            measured(8000, 32745, 2000, 6320, 12, 10).advice,
            Advice::LowerGlobal(9)
        );
        assert_eq!(
            measured(2000, 8000, 11500, 32760, 12, 10).advice,
            Advice::LowerBoost(7)
        );
        assert_eq!(
            measured(2000, 8000, 11500, 32760, 12, 5).advice,
            Advice::BoostAtMinimum
        );
        assert_eq!(
            measured(2000, 8000, 32745, 32767, 12, 10).advice,
            Advice::AecOutputHigh
        );
    }
}
