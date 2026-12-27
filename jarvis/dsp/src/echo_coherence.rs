//! Conservative residual-echo evidence on local voice-interrupt candidates.
//! Only transient 20–40 ms capture and up to 250 ms render history are kept.
//! Four-sample average (4k), last 40ms clean, at most 250ms render lag.
//! Called only on a candidate barge; no new buffering latency.
use std::collections::VecDeque;
const WINDOW: usize = 160;
const MAX_LAG: usize = 250 * 4;
const CAP: usize = WINDOW + MAX_LAG;
const THRESHOLD: f32 = 0.72;

// Use the strongest coherent peak, and only veto if it falls in a plausible
// acoustic-path interval relative to the AEC delay estimate. A distant peak
// can be coincidental periodic similarity (two people with similar pitch).
fn plausible_peak(score: f32, lag_ms: f32, aec_delay_ms: i32, dsp_delay_ms: f32) -> bool {
    if aec_delay_ms < 0 || aec_delay_ms > 250 {
        return false;
    }
    let modeled = aec_delay_ms as f32 + dsp_delay_ms;
    score >= THRESHOLD && lag_ms >= modeled - 20.0 && lag_ms <= modeled + 100.0
}

pub(crate) struct RenderCoherence {
    capture: VecDeque<f32>,
    render: VecDeque<f32>,
}
impl Default for RenderCoherence {
    fn default() -> Self {
        Self {
            capture: VecDeque::with_capacity(WINDOW),
            render: VecDeque::with_capacity(CAP),
        }
    }
}
impl RenderCoherence {
    pub(crate) fn clear(&mut self) {
        self.capture.clear();
        self.render.clear();
    }
    pub(crate) fn push(&mut self, render: &[f32], clean: &[f32]) {
        for x in clean.chunks_exact(4) {
            if self.capture.len() == WINDOW {
                self.capture.pop_front();
            }
            self.capture.push_back(x.iter().sum::<f32>() * 0.25);
        }
        for x in render.chunks_exact(4) {
            if self.render.len() == CAP {
                self.render.pop_front();
            }
            self.render.push_back(x.iter().sum::<f32>() * 0.25);
        }
    }
    pub(crate) fn likely_echo(&mut self, aec_delay_ms: i32, dsp_delay_ms: f32) -> bool {
        self.score().is_some_and(|(score, lag_4k)| {
            plausible_peak(score, lag_4k as f32 / 4.0, aec_delay_ms, dsp_delay_ms)
        })
    }

    fn score(&mut self) -> Option<(f32, usize)> {
        if self.capture.len() != WINDOW || self.render.len() < WINDOW {
            return None;
        }
        let mut capture = [0.; WINDOW];
        for (x, y) in capture.iter_mut().zip(&self.capture) {
            *x = *y;
        }
        let render = self.render.make_contiguous();
        let mut overall = (0.0f32, 0usize);
        // Score the 20, 30 and 40ms trailing windows. A vowel crossing a brief
        // transition can change the best multipath lag inside 40ms.
        for n in [80, 120, 160] {
            let mut c = [0.; WINDOW];
            c[..n].copy_from_slice(&capture[WINDOW - n..]);
            let mean = c[..n].iter().sum::<f32>() / n as f32;
            for x in &mut c[..n] {
                *x -= mean;
            }
            let cp = c[..n].iter().map(|x| x * x).sum::<f32>();
            if cp < 1. {
                continue;
            }
            let max_start = render.len() - n;
            let min_start = max_start.saturating_sub(MAX_LAG);
            let corr = |start: usize| {
                let rr = &render[start..start + n];
                let (mut sum, mut sq, mut dot) = (0., 0., 0.);
                for (&a, &b) in c[..n].iter().zip(rr) {
                    sum += b;
                    sq += b * b;
                    dot += a * b;
                }
                let rp = (sq - sum * sum / n as f32).max(0.);
                if rp < 35. * 35. * n as f32 {
                    0.
                } else {
                    (dot.abs() / (cp * rp).sqrt()).min(1.)
                }
            };
            let mut best = (0., max_start);
            for start in (min_start..=max_start)
                .step_by(4)
                .chain(std::iter::once(max_start))
            {
                let v = corr(start);
                if v > best.0 {
                    best = (v, start);
                }
            }
            for start in best.1.saturating_sub(3).max(min_start)..=(best.1 + 3).min(max_start) {
                let v = corr(start);
                if v > best.0 {
                    best = (v, start);
                }
            }
            if best.0 > overall.0 {
                overall = (best.0, max_start - best.1);
            }
        }
        Some(overall)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shifted_echo_vs_independent_near() {
        let mut r = vec![0f32; 8000];
        let mut seed = 12u32;
        for x in &mut r {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            *x = (seed >> 16) as i16 as f32 / 4.0;
        }
        let mut echo = vec![0f32; r.len()];
        for i in 752..r.len() {
            echo[i] = r[i - 752] * 0.22;
        }
        let mut co = RenderCoherence::default();
        for (a, b) in r.chunks(160).zip(echo.chunks(160)) {
            co.push(a, b);
        }
        assert!(co.score().unwrap().0 >= 0.95);
        co.clear();
        for (i, x) in echo.iter_mut().enumerate() {
            *x = 400. * (i as f32 * std::f32::consts::TAU * 135. / 16000.).sin();
        }
        for (a, b) in r.chunks(160).zip(echo.chunks(160)) {
            co.push(a, b);
        }
        assert!(co.score().unwrap().0 < 0.5);
    }

    #[test]
    fn distant_periodic_similarity_is_not_evidence_of_echo() {
        // Observed synthetic echo events: AEC delay 24, coherent peaks 47 and 131 ms.
        assert!(plausible_peak(0.858, 47., 24, 14.));
        assert!(plausible_peak(0.815, 131., 24, 14.));
        // Independent same-pitch talker: high correlation only at distant lag.
        assert!(!plausible_peak(0.839, 163., 28, 14.));
        assert!(!plausible_peak(0.830, 169.75, 28, 14.));
        assert!(!plausible_peak(0.47, 47., 24, 14.));
        assert!(!plausible_peak(0.9, 47., -1, 14.));
        let mut no_reference = RenderCoherence::default();
        assert!(!no_reference.likely_echo(24, 14.));
    }
}
