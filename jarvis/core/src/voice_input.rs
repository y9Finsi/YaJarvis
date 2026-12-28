//! Полнодуплексная диагностика речи и детекция перебивания поверх WebRTC AEC3 + NS.
//! Модели активации остаются на своих исходных каналах.

use std::{collections::VecDeque, time::{Duration, Instant}};

use jarvis_dsp::echo::CaptureStats;

use super::RATE;

#[derive(Clone, Copy, Debug)]
pub(super) struct EchoSummary {
    pub avg_erle_db: f64,
    pub avg_in_rms: f64,
    pub avg_out_rms: f64,
    pub delay_ms: i32,
    pub triggers: u32,
    pub echo_vetos: u32,
    pub spectral_vetos: u32,
}

pub(super) fn rms(pcm: &[i16]) -> f64 {
    (pcm.iter().map(|&v| f64::from(v).powi(2)).sum::<f64>() / pcm.len().max(1) as f64).sqrt()
}

// Второй признак тихой речи: повторяющиеся голосовые импульсы (основной тон) в окне 20 мс.
// Отсекает гул, постоянную составляющую, глухой шум и одиночные щелчки.
pub(super) fn voiced(pcm: &[i16]) -> bool {
    if pcm.len() < RATE / 100 {
        return false;
    }
    let level = rms(pcm);
    let peak = super::peak(pcm);
    if level < 40. || peak < 1.62 * level || peak > 7. * level {
        return false;
    }
    let crossings = pcm.windows(2).filter(|p| (p[0] < 0) != (p[1] < 0)).count();
    if crossings < 2 || crossings > pcm.len() / 4 {
        return false;
    }
    for lag in (RATE / 380..=(RATE / 75).min(pcm.len() * 2 / 3)).step_by(2) {
        let (mut ab, mut aa, mut bb) = (0i64, 0i64, 0i64);
        for (&a, &b) in pcm[lag..].iter().zip(pcm).step_by(3) {
            let (a, b) = (i64::from(a), i64::from(b));
            ab += a * b;
            aa += a * a;
            bb += b * b;
        }
        if ab > 0 && (ab as f64).powi(2) > 0.38 * aa as f64 * bb as f64 {
            return true;
        }
    }
    false
}

pub(super) fn bio_stop_confirmed(finalized: bool, since: Duration, quiet: Duration) -> bool {
    // Older Live models may not signal the end of the transcription. A provisional
    // "стоп" must not stop audio or close a turn while the user is still talking.
    finalized || (since >= Duration::from_millis(250) && quiet >= Duration::from_millis(950))
}

/// PCM admission during audible playback. The cloud VAD gets a continuous stream of
/// silence while the local detector decides. On confirmation resend only the bounded
/// prefix (never PCM already sent to the cloud), including the quiet first consonant.
#[derive(Default)]
pub(super) struct PlaybackInputGate {
    held: Vec<i16>,
    open: bool,
    recovery_left: usize,
    reply_started_at: Option<Instant>,
}

pub(super) enum GatedInput<'a> {
    Silence(usize),
    Voice(&'a [i16]),
}

impl PlaybackInputGate {
    pub(super) fn observe_reply(&mut self, started_at: Option<Instant>, detector: &mut DoubleTalkDetector) {
        // An interrupt clears the player's current reply, but its acoustic tail can
        // overlap the rest of the user's utterance. Do not close the gate for None.
        // A new audible reply does require independent double-talk evidence, even
        // when there was no echo-free frame between the two replies.
        if let Some(started_at) = started_at && self.reply_started_at != Some(started_at) {
            self.reply_started_at = Some(started_at);
            self.reset();
            detector.rearm();
        }
    }

    pub(super) fn should_track(&mut self, echo: bool, candidate: bool, samples: usize) -> bool {
        if echo {
            self.recovery_left = RATE / 10;
            return true;
        }
        // A syllable may straddle the playback tail. Give existing evidence at
        // most 100 ms of clean input to confirm without losing its prefix.
        if !self.open && !self.held.is_empty() && candidate && self.recovery_left > 0 {
            self.recovery_left = self.recovery_left.saturating_sub(samples);
            return true;
        }
        self.reset();
        false
    }

    pub(super) fn feed<'a>(&'a mut self, clean: &'a [i16], confirmed: bool) -> GatedInput<'a> {
        if self.open {
            self.held.clear();
            return GatedInput::Voice(clean);
        }
        let samples = clean.len();
        let keep = DoubleTalkDetector::KEEP;
        let clean = &clean[clean.len().saturating_sub(keep)..];
        let discard = (self.held.len() + clean.len()).saturating_sub(keep);
        self.held.drain(..discard);
        self.held.extend_from_slice(clean);
        if confirmed {
            self.open = true;
            GatedInput::Voice(&self.held)
        } else {
            GatedInput::Silence(samples)
        }
    }

    pub(super) fn reset(&mut self) {
        self.held.clear();
        self.open = false;
        self.recovery_left = 0;
    }
}

/// Детектор встречной речи (double-talk) на очищенном после AEC3+NS сигнале.
pub(super) struct DoubleTalkDetector {
    recent: Vec<i16>,
    frames: VecDeque<(usize, bool, bool)>,
    samples: usize,
    floor: f64,
    triggered: bool,
    frames_seen: u32,
    triggers: u32,
    echo_vetos: u32,
    spectral_vetos: u32,
    in_rms_sum: f64,
    out_rms_sum: f64,
    erle_sum: f64,
    last_delay_ms: i32,
}

impl Default for DoubleTalkDetector {
    fn default() -> Self {
        Self {
            recent: Vec::new(),
            frames: VecDeque::new(),
            samples: 0,
            floor: 35.0,
            triggered: false,
            frames_seen: 0,
            triggers: 0,
            echo_vetos: 0,
            spectral_vetos: 0,
            in_rms_sum: 0.0,
            out_rms_sum: 0.0,
            erle_sum: 0.0,
            last_delay_ms: 0,
        }
    }
}

impl DoubleTalkDetector {
    pub(super) const KEEP: usize = RATE * 240 / 1000;

    #[cfg(test)]
    pub(super) fn is_triggered(&self) -> bool {
        self.triggered
    }

    #[cfg(test)]
    pub(super) fn floor(&self) -> f64 {
        self.floor
    }

    pub(super) fn has_candidate(&self) -> bool {
        self.frames.iter().rev().take(3).any(|&(_, _, voiced)| voiced)
    }

    /// Возвращает `true` один раз на фронте подтверждённой речи пользователя поверх ответа колонки.
    pub(super) fn observe(&mut self, clean: &[i16], human: bool, stats: CaptureStats) -> bool {
        self.observe_inner(clean, human, stats, false)
    }

    pub(super) fn observe_playback(&mut self, clean: &[i16], human: bool, stats: CaptureStats) -> bool {
        self.observe_inner(clean, human, stats, true)
    }

    fn observe_inner(&mut self, clean: &[i16], human: bool, stats: CaptureStats, guard_echo: bool) -> bool {
        if clean.is_empty() {
            return false;
        }
        self.frames_seen += 1;
        self.in_rms_sum += f64::from(stats.in_rms);
        self.out_rms_sum += f64::from(stats.out_rms);
        self.erle_sum += f64::from(stats.erle_db);
        self.last_delay_ms = stats.delay_ms;

        if self.triggered {
            return false;
        }

        // AEC convergence only says the filter found a path, not that playback
        // energy is adequately removed. When ERLE is weak, both the periodicity
        // test and the human VAD may respond to voiced far-end residuals. Require
        // a clearer, sustained onset before exposing microphone PCM or cutting
        // a reply. This does not affect non-playback listening or legacy paths.
        let weak_echo = guard_echo && stats.echo_active
            && (!stats.converged || !stats.erle_db.is_finite() || stats.erle_db < 10.0);
        for chunk in clean.chunks(RATE / 100) {
            let n = chunk.len();
            let expired = (self.recent.len() + n).saturating_sub(RATE / 50);
            self.recent.drain(..expired);
            self.recent.extend_from_slice(chunk);

            let level = rms(chunk);
            let mut threshold = if human {
                (self.floor * 2.5).max(75.0)
            } else {
                (self.floor * 3.2).max(115.0)
            };
            if weak_echo {
                threshold = threshold.max(if human { 220.0 } else { 280.0 });
            }
            if stats.echo_active && !stats.converged {
                threshold = threshold.max(280.0);
            }
            let active = level > threshold;
            let pulse = active && voiced(&self.recent);

            // Пол поднимается только от ровного остаточного фона, но не от голоса пользователя.
            if !pulse && level < self.floor * 2.5 {
                let change = (level - self.floor).clamp(-self.floor, self.floor.max(12.0));
                self.floor += change * if change < 0.0 { 0.12 } else { 0.04 };
            }

            self.frames.push_back((n, active, pulse));
            self.samples += n;
            while self.samples > Self::KEEP {
                self.samples -= self.frames.pop_front().unwrap().0;
            }
        }

        let (mut sound, mut voice) = (0usize, 0usize);
        for &(n, active, pulse) in &self.frames {
            if active {
                sound += n;
            }
            if pulse {
                voice += n;
            }
        }
        let ms = RATE / 1000;
        let clean_rms = rms(clean);
        let strong_unvoiced = (!stats.echo_active || (stats.converged && stats.erle_db >= 10.0))
            && sound >= 100 * ms
            && clean_rms >= (self.floor * 7.0).max(450.0);
        let confirmed = if weak_echo {
            // Low ERLE is also possible during actual double-talk. Do not
            // blanket-disable interruption: allow sustained clear near-end
            // evidence, with the guarded prefix still bounded at 240 ms.
            if human {
                voice >= 70 * ms && sound >= 100 * ms
            } else {
                voice >= 90 * ms && sound >= 120 * ms
            }
        } else if human {
            (voice >= 40 * ms && sound >= 60 * ms)
                || (voice >= 30 * ms && sound >= 80 * ms)
                || strong_unvoiced
        } else {
            (voice >= 60 * ms && sound >= 80 * ms)
                || (sound >= 100 * ms
                    && clean_rms >= (self.floor * 4.5).max(260.0)
                    && (!guard_echo || !stats.echo_active || (stats.converged && stats.erle_db >= 10.0)))
        };
        // Buffered evidence from earlier frames isn't a new onset on a quiet frame.
        if confirmed && (!guard_echo || self.frames.back().is_some_and(|&(_, active, _)| active)) {
            self.triggered = true;
            self.triggers += 1;
            return true;
        }
        false
    }

    /// A locally detected pulse was convincingly correlated with playback.
    /// Re-arm for fresh evidence instead of letting stale voiced frames
    /// immediately retry; keep the noise floor and per-session metrics.
    pub(super) fn reject_coherent_echo(&mut self, spectral: bool) -> u32 {
        if self.triggered {
            self.triggers = self.triggers.saturating_sub(1);
            self.echo_vetos = self.echo_vetos.saturating_add(1);
            if spectral {
                self.spectral_vetos = self.spectral_vetos.saturating_add(1);
            }
        }
        self.rearm();
        self.echo_vetos
    }

    fn rearm(&mut self) {
        self.triggered = false;
        self.recent.clear();
        self.frames.clear();
        self.samples = 0;
    }

    pub(super) fn reset(&mut self) -> Option<EchoSummary> {
        let summary = (self.frames_seen >= 100).then(|| {
            let n = f64::from(self.frames_seen);
            EchoSummary {
                avg_erle_db: self.erle_sum / n,
                avg_in_rms: self.in_rms_sum / n,
                avg_out_rms: self.out_rms_sum / n,
                delay_ms: self.last_delay_ms,
                triggers: self.triggers,
                echo_vetos: self.echo_vetos,
                spectral_vetos: self.spectral_vetos,
            }
        });
        self.frames.clear();
        self.recent.clear();
        self.samples = 0;
        self.triggered = false;
        self.frames_seen = 0;
        self.triggers = 0;
        self.echo_vetos = 0;
        self.spectral_vetos = 0;
        self.in_rms_sum = 0.0;
        self.out_rms_sum = 0.0;
        self.erle_sum = 0.0;
        self.last_delay_ms = 0;
        self.floor = self.floor.clamp(15.0, 90.0);
        summary
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn speech(i: usize, amp: f32) -> i16 {
        let t = i as f32 * std::f32::consts::TAU * 135. / RATE as f32;
        (amp * (0.50 * t.sin() + 0.34 * (2. * t).sin() + 0.23 * (3. * t).sin())) as i16
    }

    fn converged_stats(in_rms: f32, out_rms: f32) -> CaptureStats {
        CaptureStats {
            in_rms,
            out_rms,
            render_rms: 900.0,
            erle_db: 22.0,
            delay_ms: 40,
            echo_active: true,
            converged: true,
        }
    }

    #[test]
    fn quiet_human_speech_and_short_stop_trigger_double_talk_fast() {
        for (frame, human, amp) in [(160, true, 320.0), (160, false, 480.0)] {
            let mut det = DoubleTalkDetector::default();
            let mut triggered_ms = None;
            let frames = RATE / 4 / frame;
            for i in 0..frames {
                let pcm: Vec<i16> = (i * frame..(i + 1) * frame).map(|k| speech(k, amp)).collect();
                let stats = converged_stats(600.0, rms(&pcm) as f32);
                if det.observe(&pcm, human, stats) {
                    triggered_ms = Some((i + 1) * frame * 1000 / RATE);
                    assert!(!det.observe(&pcm, human, stats));
                    break;
                }
            }
            let elapsed = triggered_ms.expect("speech should trigger double-talk");
            assert!(elapsed <= 120, "frame={frame} human={human} took {elapsed}ms");
        }
    }

    #[test]
    fn short_syllables_across_unvoiced_gap_still_trigger() {
        let mut det = DoubleTalkDetector::default();
        for i in 0..16 {
            let part: Vec<i16> = (i * 160..(i + 1) * 160)
                .map(|n| {
                    if (4..8).contains(&i) {
                        (n % 9) as i16 - 4
                    } else {
                        speech(n, 360.0)
                    }
                })
                .collect();
            if det.observe(&part, true, converged_stats(500.0, 220.0)) {
                assert!(i >= 4);
                return;
            }
        }
        panic!("did not trigger across short unvoiced gap");
    }

    #[test]
    fn hum_noise_click_and_low_residual_echo_do_not_trigger() {
        let mut det = DoubleTalkDetector::default();
        let mut seed = 53u32;
        for i in 0..200 {
            let mut frame = [0i16; 160];
            for (j, x) in frame.iter_mut().enumerate() {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                *x = if i < 80 {
                    (50. * (j as f32 * 0.03927).sin()) as i16
                } else {
                    ((seed >> 26) as i16 - 32).clamp(-45, 45)
                };
            }
            if i == 42 {
                frame[88] = 27000;
            }
            let stats = converged_stats(800.0, rms(&frame) as f32);
            assert!(!det.observe(&frame, true, stats), "false trigger on frame {i}");
        }
    }

    #[test]
    fn loud_user_speech_does_not_poison_noise_floor() {
        let mut det = DoubleTalkDetector::default();
        let baseline = det.floor();
        for i in 0..30 {
            let loud: Vec<i16> = (i * 160..(i + 1) * 160).map(|k| speech(k, 8000.0)).collect();
            let _ = det.observe(&loud, true, converged_stats(8000.0, 5000.0));
        }
        assert!(det.is_triggered());
        det.reset();
        assert!(
            det.floor() <= baseline + 5.0,
            "floor poisoned by voice: before={baseline}, after={}",
            det.floor()
        );
    }

    #[test]
    fn guarded_input_rejects_loud_unvoiced_residual_echo_at_low_erle() {
        let mut detector = DoubleTalkDetector::default();
        let mut gate = PlaybackInputGate::default();
        let mut seed = 53u32;
        let mut old = DoubleTalkDetector::default();
        let mut old_cut = false;
        for _ in 0..400 {
            let frame = [(); RATE / 100].map(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                (seed >> 20) as i16 - 2048
            });
            let stats = CaptureStats { erle_db: 2., ..converged_stats(6000., rms(&frame) as f32) };
            old_cut |= old.observe(&frame, false, stats);
            let confirm = detector.observe_playback(&frame, false, stats);
            assert!(!confirm);
            assert!(gate.should_track(true, detector.has_candidate(), frame.len()));
            assert!(matches!(gate.feed(&frame, confirm), GatedInput::Silence(160)));
        }
        assert!(old_cut, "the previous RMS-only branch false-triggers");
        assert!(!gate.should_track(false, detector.has_candidate(), 160));
        assert!(gate.held.is_empty(), "old echo was never replayed");
    }

    #[test]
    fn weak_echo_suppression_rejects_voiced_residual_then_accepts_clear_near_end() {
        // Live report: ERLE 4.2 dB and a residual RMS of 133, with no
        // independent human-VAD assertion. A voiced far-end residual is not
        // proof of a new near-end speaker even after AEC reports convergence.
        for human in [false, true] {
            let mut d=DoubleTalkDetector::default();
            let mut gate=PlaybackInputGate::default();
            let mut quiet_cut=false;
            for i in 0..80 {
                let residual=(i*160..(i+1)*160).map(|k|speech(k,290.)).collect::<Vec<_>>();
                let metrics=CaptureStats { erle_db: 4.2, delay_ms:144, ..converged_stats(262.,rms(&residual) as f32) };
                let confirmed=d.observe_playback(&residual,human,metrics);
                quiet_cut |= confirmed;
                assert!(gate.should_track(true,d.has_candidate(),residual.len()));
                assert!(matches!(gate.feed(&residual,confirmed), GatedInput::Silence(160)));
            }
            assert!(!quiet_cut,"voiced residual at poor ERLE triggered with human={human}");
            // Loud near-end speech can cause ERLE to stay low as well;
            // preserve that intentional interruption with bounded confirmation.
            let mut trigger_ms=None;
            for i in 0..24 {
                let speech=(i*160..(i+1)*160).map(|k|speech(k,1050.)).collect::<Vec<_>>();
                let metrics=CaptureStats { erle_db:4.2,delay_ms:144,..converged_stats(800.,rms(&speech) as f32) };
                let confirmed=d.observe_playback(&speech,human,metrics);
                assert!(gate.should_track(true,d.has_candidate(),speech.len()));
                if matches!(gate.feed(&speech,confirmed),GatedInput::Voice(_)) {
                    trigger_ms=Some((i+1)*10);
                    break;
                }
            }
            assert!(trigger_ms.is_some_and(|ms|ms<=160),"clear near-end voice was lost: human={human}, trigger={trigger_ms:?}");
        }
    }

    #[test]
    fn guarded_playback_matrix_preserves_intended_speech_under_distinct_echo_conditions() {
        let measure = |amp:f32, quality:f32, converged:bool, echo:bool, human:bool| {
            let mut d=DoubleTalkDetector::default();
            (0..30).find_map(|i| {
                let frame=(i*160..(i+1)*160).map(|k|speech(k,amp)).collect::<Vec<_>>();
                let stats=CaptureStats{erle_db:quality,converged,echo_active:echo,delay_ms:144,..converged_stats(900.,rms(&frame) as f32)};
                d.observe_playback(&frame,human,stats).then_some((i+1)*10)
            })
        };
        for quality in [0.,4.2,9.9] {
            for amp in [50.,180.,290.,400.] {
                for human in [true,false] {
                    assert_eq!(measure(amp,quality,true,true,human),None,"weak-ERLE residual amp={amp}, quality={quality}, human={human}");
                }
            }
            // Deliberate, independent near-end sound can reduce ERLE. A quiet
            // (relative to 900 RMS render) but clearly voiced utterance remains
            // eligible, not a blanket 10 dB gate.
            assert!(measure(600.,quality,true,true,true).is_some_and(|ms|ms<=160));
            assert!(measure(800.,quality,true,true,false).is_some_and(|ms|ms<=160));
            for human in [true,false] {
                assert!(measure(1100.,quality,false,true,human).is_some_and(|ms|ms<=160));
            }
        }
        // Quiet normal conversation: no active echo OR good current suppression
        // must retain the existing fast onset path.
        for (echo,quality) in [(false,0.),(true,10.),(true,22.)] {
            assert!(measure(320.,quality,true,echo,true).is_some_and(|ms|ms<=120));
            assert!(measure(480.,quality,true,echo,false).is_some_and(|ms|ms<=120));
        }
    }

    #[test]
    fn observed_loud_low_erle_candidate_is_vetoed_without_disabling_real_near_end() {
        let mut d=DoubleTalkDetector::default();
        let mut gate=PlaybackInputGate::default();
        // Reproduces .18 numeric candidate (ERLE 0.5dB, delay 164ms,
        // microphone 562 RMS; postfilter ~322 RMS) with generated samples.
        // Its magnitude is indistinguishable from deliberate speech, so the
        // gate must rely on the DSP's positive echo match, not raise a threshold.
        for i in 0..110 {
            let mut residual=(i*160..(i+1)*160).map(|k|speech(k,730.)).collect::<Vec<_>>();
            let scale=322./rms(&residual);
            for x in &mut residual {*x=(f64::from(*x)*scale).round() as i16;}
            assert!(gate.should_track(true,d.has_candidate(),residual.len()));
            let stats=CaptureStats{erle_db:0.5,delay_ms:164,..converged_stats(562.,rms(&residual) as f32)};
            if d.observe_playback(&residual,false,stats) {
                // The separate DSP test establishes positive spectral
                // evidence for varying, phase-distorted, delayed render.
                d.reject_coherent_echo(true);
                gate.reset();
            } else {
                assert!(matches!(gate.feed(&residual,false),GatedInput::Silence(160)));
            }
        }
        let summary=d.reset().unwrap();
        assert_eq!(summary.triggers,0);
        assert!(summary.spectral_vetos>=5&&summary.echo_vetos==summary.spectral_vetos,
                "expected .18-style candidate(s), not blanket RMS suppression");
        gate.reset();
        // A quieter independent human utterance during poor ERLE, noisy
        // frames, and positive local VAD is still accepted promptly if the
        // reference classifier finds no echo match. Also retain unassisted
        // deliberate voice detection and ordinary clean listening elsewhere.
        for (human,amp) in [(true,600.),(false,800.)] {
            let mut got=None;
            for i in 0..24 {
                let frame=(i*160..(i+1)*160).map(|k|speech(k,amp)+((k*17%27) as i16-13)).collect::<Vec<_>>();
                let stats=CaptureStats{erle_db:0.5,delay_ms:164,..converged_stats(562.,rms(&frame) as f32)};
                assert!(gate.should_track(true,d.has_candidate(),frame.len()));
                let confirmed=d.observe_playback(&frame,human,stats);
                if matches!(gate.feed(&frame,confirmed),GatedInput::Voice(_)) {got=Some((i+1)*10);break;}
            }
            assert!(got.is_some_and(|ms|ms<=160),"human={human} independent utterance not accepted");
            d.reset();gate.reset();
        }
    }

    #[test]
    fn guarded_input_replays_quiet_prefix_on_confirmation_exactly_once() {
        let mut detector = DoubleTalkDetector::default();
        let mut gate = PlaybackInputGate::default();
        let mut blocked_pcm = Vec::new();
        let mut resumed = false;
        for i in 0..16 {
            // The first consonant falls below VAD; speech starts in the speaker tail.
            let frame: Vec<i16> = (i * 160..(i + 1) * 160)
                .map(|n| if i < 3 { (n % 39) as i16 - 19 } else { speech(n, 440.0) })
                .collect();
            let echo = i < 7;
            let track = gate.should_track(echo, detector.has_candidate(), frame.len());
            if !resumed {
                assert!(track);
                blocked_pcm.extend_from_slice(&frame);
            }
            if !track {
                continue;
            }
            let stats = CaptureStats { echo_active: echo, ..converged_stats(650.0, rms(&frame) as f32) };
            let confirm = detector.observe_playback(&frame, true, stats);
            match gate.feed(&frame, confirm) {
                GatedInput::Silence(n) => assert_eq!(n, frame.len()),
                GatedInput::Voice(pcm) if !resumed => {
                    assert!(confirm);
                    assert_eq!(pcm, blocked_pcm);
                    resumed = true;
                }
                GatedInput::Voice(pcm) => assert_eq!(pcm, frame),
            }
        }
        assert!(resumed);
        assert!(gate.held.is_empty());
    }

    #[test]
    fn new_reply_rearms_gate_even_when_the_previous_echo_tail_overlaps() {
        let mut detector = DoubleTalkDetector::default();
        let mut gate = PlaybackInputGate::default();
        let first = Instant::now();
        gate.observe_reply(Some(first), &mut detector);
        let voice = (0..160).map(|k| speech(k, 550.0)).collect::<Vec<_>>();
        let stats = converged_stats(900.0, rms(&voice) as f32);
        for _ in 0..15 {
            gate.observe_reply(Some(first), &mut detector);
            assert!(gate.should_track(true, detector.has_candidate(), voice.len()));
            let confirmed = detector.observe_playback(&voice, true, stats);
            if matches!(gate.feed(&voice, confirmed), GatedInput::Voice(_)) {
                break;
            }
        }
        assert!(detector.is_triggered(), "real speech must still interrupt");

        // Local output is cut, not the user. The remaining speech still gets through.
        gate.observe_reply(None, &mut detector);
        assert!(gate.should_track(true, detector.has_candidate(), voice.len()));
        assert!(matches!(gate.feed(&voice, false), GatedInput::Voice(pcm) if pcm == voice));

        // The next audible reply starts before echo ever became false. Its first
        // residual voiced frames must not inherit the previous open gate.
        let second = first + Duration::from_millis(100);
        gate.observe_reply(Some(second), &mut detector);
        let echo = (0..160).map(|k| speech(k, 180.0)).collect::<Vec<_>>();
        for _ in 0..10 {
            assert!(gate.should_track(true, detector.has_candidate(), echo.len()));
            let confirmed = detector.observe_playback(&echo, true, converged_stats(900.0, rms(&echo) as f32));
            assert!(matches!(gate.feed(&echo, confirmed), GatedInput::Silence(160)));
        }
        assert!(!detector.is_triggered());
        assert!((0..15).any(|_| {
            gate.observe_reply(Some(second), &mut detector);
            assert!(gate.should_track(true, detector.has_candidate(), voice.len()));
            let confirmed = detector.observe_playback(&voice, true, stats);
            matches!(gate.feed(&voice, confirmed), GatedInput::Voice(_))
        }), "a fresh speaker must still interrupt the replacement reply");
    }

    #[test]
    fn playback_gate_caps_lookback_and_discards_it_on_new_session_or_mute() {
        let mut gate = PlaybackInputGate::default();
        let long = (0..4000).map(|i| i as i16).collect::<Vec<_>>();
        assert!(gate.should_track(true, false, long.len()));
        assert!(matches!(gate.feed(&long, false), GatedInput::Silence(4000)));
        assert_eq!(gate.held, long[160..]);
        gate.reset();
        assert!(matches!(gate.feed(&[100, 101], true), GatedInput::Voice([100, 101])));
        assert!(matches!(gate.feed(&[102, 103], false), GatedInput::Voice([102, 103])));
    }

    #[test]
    fn provisional_stop_does_not_interrupt_active_speech() {
        let ms = Duration::from_millis;
        assert!(!bio_stop_confirmed(false, ms(249), ms(1500)));
        assert!(!bio_stop_confirmed(false, ms(300), ms(949)));
        assert!(bio_stop_confirmed(false, ms(300), ms(950)));
        assert!(bio_stop_confirmed(true, ms(0), ms(0)));
    }


    #[test]
    fn coherent_echo_rejection_rearms_for_a_fresh_quiet_utterance() {
        let mut d=DoubleTalkDetector::default();
        let frame:Vec<i16>=(0..160).map(|k|speech(k,440.)).collect();
        let stats=converged_stats(600.,rms(&frame) as f32);
        for _ in 0..15 {
            if d.observe_playback(&frame,true,stats) {break;}
        }
        assert!(d.is_triggered());
        d.reject_coherent_echo(false);
        assert!(!d.is_triggered());
        assert!(!d.observe_playback(&frame,true,stats),"old coherent evidence was reused");
        assert!((0..15).any(|_|d.observe_playback(&frame,true,stats)), "fresh voice should rearm");
    }

}
