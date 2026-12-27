//! Current foreground session only. No PCM, timestamps, transcript, identity
//! or per-frame history is retained. The API publishes numeric aggregates only.

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Key {
    pub epoch: u64,
    pub session: usize, // process-local identity; never serialized
    pub gain_db: i64,
    pub boost_db: i64,
}

#[derive(Clone, Copy)]
pub(crate) enum Probe {
    Inactive,
    Busy, // lock contention: don't treat this as session termination
    Active { key: Key, sampling: bool },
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

#[derive(Clone, Copy)]
pub(crate) struct Snapshot {
    pub gain_db: i64,
    pub boost_db: i64,
    pub sampling: bool,
    pub stages: Stages,
    pub advice: Advice,
}

#[derive(Default)]
pub(crate) struct Tracker {
    key: Option<Key>,
    stages: Stages,
}

impl Tracker {
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    fn sync(&mut self, probe: Probe) -> Option<(Key, bool)> {
        match probe {
            Probe::Inactive => {
                self.clear();
                None
            }
            Probe::Busy => None,
            Probe::Active { key, sampling } => {
                if self.key != Some(key) {
                    self.clear();
                    self.key = Some(key);
                }
                Some((key, sampling))
            }
        }
    }

    pub(crate) fn ticket(&mut self, probe: Probe) -> Option<Key> {
        self.sync(probe)
            .and_then(|(key, sampling)| sampling.then_some(key))
    }

    pub(crate) fn record_gain(
        &mut self,
        probe: Probe,
        expected: Key,
        gain: i64,
        before: Levels,
        after: Levels,
    ) {
        if self.ticket(probe) == Some(expected) && expected.gain_db == gain {
            self.stages.vqe_input.merge(before);
            self.stages.global_gain_output.merge(after);
        }
    }

    pub(crate) fn record_boost(
        &mut self,
        probe: Probe,
        expected: Key,
        boost: i64,
        before: Levels,
        after: Levels,
    ) {
        if self.ticket(probe) == Some(expected) && expected.boost_db == boost {
            self.stages.aec_output.merge(before);
            self.stages.provider_input.merge(after);
        }
    }

    pub(crate) fn snapshot(&mut self, probe: Probe) -> Option<Snapshot> {
        let (key, sampling) = self.sync(probe)?;
        Some(Snapshot {
            gain_db: key.gain_db,
            boost_db: key.boost_db,
            sampling,
            stages: self.stages,
            advice: self.advice(key),
        })
    }

    fn advice(&self, key: Key) -> Advice {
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
    fn active(epoch: u64, gain_db: i64, boost_db: i64, sampling: bool) -> Probe {
        Probe::Active {
            key: Key {
                epoch,
                session: 8,
                gain_db,
                boost_db,
            },
            sampling,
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

    #[test]
    fn clears_when_inactive_and_does_not_admit_late_samples_or_new_gain() {
        let mut t = Tracker::default();
        assert!(t.ticket(Probe::Inactive).is_none());
        let p = active(1, 12, 10, true);
        let k = t.ticket(p).unwrap();
        t.record_gain(p, k, 12, levels(100, 160), levels(398, 160));
        assert_eq!(t.snapshot(p).unwrap().stages.vqe_input.samples, 160);
        assert!(t.snapshot(Probe::Busy).is_none());
        assert_eq!(t.snapshot(p).unwrap().stages.vqe_input.samples, 160);
        assert!(t.snapshot(Probe::Inactive).is_none());
        assert!(t.key.is_none());
        t.record_gain(Probe::Inactive, k, 12, levels(123, 160), levels(398, 160));
        assert!(t.key.is_none());
        let p2 = active(2, 12, 10, true);
        t.record_gain(p2, k, 12, levels(123, 160), levels(398, 160));
        assert_eq!(t.snapshot(p2).unwrap().stages.vqe_input.samples, 0);
        let k2 = t.ticket(p2).unwrap();
        let p3 = active(2, 15, 10, true);
        t.record_gain(p3, k2, 15, levels(123, 160), levels(692, 160));
        assert_eq!(t.snapshot(p3).unwrap().stages.vqe_input.samples, 0);
    }

    #[test]
    fn playback_is_not_sampled_but_snapshot_remains_while_this_session_is_active() {
        let mut t = Tracker::default();
        let p = active(1, 12, 10, true);
        let paused = active(1, 12, 10, false);
        let k = t.ticket(p).unwrap();
        t.record_gain(p, k, 12, levels(300, 160), levels(1000, 160));
        assert!(t.ticket(paused).is_none());
        t.record_gain(paused, k, 12, levels(32000, 160), levels(32745, 160));
        let before = t.snapshot(paused).unwrap();
        assert!(!before.sampling);
        assert_eq!(before.stages.global_gain_output.peak, 1000);
        assert_eq!(before.stages.global_gain_output.samples, 160);
    }

    fn measured(
        raw: i16,
        gain: i16,
        clean: i16,
        boost: i16,
        gain_db: i64,
        boost_db: i64,
    ) -> Snapshot {
        let mut t = Tracker::default();
        let p = active(9, gain_db, boost_db, true);
        let key = t.ticket(p).unwrap();
        t.record_gain(p, key, gain_db, levels(raw, 32000), levels(gain, 32000));
        t.record_boost(p, key, boost_db, levels(clean, 32000), levels(boost, 32000));
        t.snapshot(p).unwrap()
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
