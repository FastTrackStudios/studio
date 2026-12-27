//! Linked true-peak limiting. Only the detector is resampled. The programme
//! stays at project rate and below threshold has exactly a delay's transfer.
use dsp_core::audio::biquad::{Biquad, FilterType};
use std::collections::VecDeque;
use std::f64::consts::PI;

use dsp_core::{Glide, audio::loudness::KWeightingFilter};

const TAPS: usize = 48;
const HALF: usize = TAPS / 2;
type Stereo = [f64; 2];

/// Three intermediate phases of a Blackman-windowed sinc, normalized at DC.
fn phase(fraction: f64) -> [f64; TAPS] {
    let taps: [f64; TAPS] = std::array::from_fn(|i| {
        let x = PI * (i as f64 - HALF as f64 + 1.0 - fraction);
        let w = x / HALF as f64;
        x.sin() / x * (0.42 + 0.5 * w.cos() + 0.08 * (2.0 * w).cos())
    });
    let sum = taps.iter().sum::<f64>();
    taps.map(|tap| tap / sum)
}

struct Average {
    line: Vec<f64>,
    at: usize,
    sum: f64,
}

impl Average {
    fn new(n: usize) -> Self {
        Self {
            line: vec![1.0; n],
            at: 0,
            sum: n as f64,
        }
    }

    fn push(&mut self, value: f64) -> f64 {
        self.sum += value - std::mem::replace(&mut self.line[self.at], value);
        self.at = (self.at + 1) % self.line.len();
        self.sum / self.line.len() as f64
    }
}

struct Power {
    filters: [KWeightingFilter; 2],
    mean: f64,
}

impl Power {
    fn new(rate: f64) -> Self {
        let mut filters = [KWeightingFilter::new(), KWeightingFilter::new()];
        for filter in &mut filters {
            filter.update(rate);
        }
        Self { filters, mean: 0.0 }
    }

    fn push(&mut self, frame: Stereo, weight: f64) -> f64 {
        let energy = self
            .filters
            .iter_mut()
            .zip(frame)
            .map(|(filter, x)| filter.tick(x).powi(2))
            .sum::<f64>();
        self.mean += weight * (energy - self.mean);
        self.mean
    }
}

/// A fixed lookahead keeps the graph and the slot's dry line aligned,
/// including when comparing at matched short-term K-weighted power.
pub struct Master {
    rate: f64,
    phases: [[f64; TAPS]; 3],
    history: [Stereo; TAPS * 2],
    delay: Vec<(Stereo, Stereo)>,
    clock: usize,
    minima: VecDeque<(usize, f64)>,
    hold: usize,
    envelope: f64,
    attack: [Average; 2],
    width: Glide,
    cutoff: Glide,
    bass: Glide,
    side: [Biquad; 2],
    drive: Glide,
    dry: Power,
    wet: Power,
    matched: Glide,
    minimum: f64,
}

impl Master {
    /// Forget peak and matching history without resizing either lookahead.
    pub fn reset(&mut self) {
        self.history.fill([0.; 2]);
        self.delay.fill(([0.; 2], [0.; 2]));
        self.clock = 0;
        self.minima.clear();
        self.envelope = 1.;
        self.minimum = 1.;
        for average in &mut self.attack {
            average.line.fill(1.);
            average.sum = average.line.len() as f64;
            average.at = 0;
        }
        for filter in &mut self.side {
            filter.reset();
        }
        self.dry = Power::new(self.rate);
        self.wet = Power::new(self.rate);
        self.matched = Glide::new(self.rate);
    }

    #[must_use]
    pub fn new(rate: f64) -> Self {
        let ramp = (rate * 0.0025).ceil().max(1.0) as usize;
        // A detected maximum covers every contributing input, even the
        // first and last taps. Both moving averages settle before it plays.
        let hold = 2 * ramp + 2 * TAPS;
        Self {
            rate,
            phases: [phase(0.25), phase(0.5), phase(0.75)],
            history: [[0.0; 2]; 2 * TAPS],
            delay: vec![([0.0; 2], [0.0; 2]); 2 * ramp + TAPS],
            clock: 0,
            minima: VecDeque::with_capacity(hold + 1),
            hold,
            envelope: 1.0,
            attack: [Average::new(ramp), Average::new(ramp)],
            width: Glide::new(rate),
            cutoff: Glide::new(rate),
            bass: Glide::new(rate),
            side: [Biquad::new(), Biquad::new()],
            drive: Glide::new(rate),
            dry: Power::new(rate),
            wet: Power::new(rate),
            matched: Glide::new(rate),
            minimum: 1.,
        }
    }

    #[must_use]
    pub fn latency(&self) -> u32 {
        self.delay.len() as u32
    }

    fn peak(&mut self, frame: Stereo) -> f64 {
        let at = self.clock % TAPS;
        self.history[at] = frame;
        self.history[at + TAPS] = frame;
        let window = &self.history[at + 1..=at + TAPS];
        let [l, r] = window[HALF - 1];
        let mut peak = l.abs().max(r.abs());
        for taps in &self.phases {
            let mut sum = [0.0; 2];
            for (pair, tap) in window.iter().zip(taps) {
                sum[0] += pair[0] * tap;
                sum[1] += pair[1] * tap;
            }
            peak = peak.max(sum[0].abs()).max(sum[1].abs());
        }
        peak
    }

    fn reduction(&mut self, target: f64, recovery: f64) -> f64 {
        while self.minima.front().is_some_and(|&(until, _)| until <= self.clock) {
            self.minima.pop_front();
        }
        while self.minima.back().is_some_and(|&(_, value)| value >= target) {
            self.minima.pop_back();
        }
        self.minima.push_back((self.clock + self.hold, target));
        self.envelope = (self.envelope + recovery * (1.0 - self.envelope)).min(self.minima[0].1);
        let first = self.attack[0].push(self.envelope);
        self.attack[1].push(first)
    }

    // Only the difference changes. The mono sum is independent of both
    // controls. Keep the side filters primed while fading to full bandwidth.
    fn image(&mut self, [l, r]: Stereo, width: f64, hz: f64) -> Stereo {
        let side = (l - r) * 0.5;
        let mut high = side;
        let cutoff = self.cutoff.next(hz.max(1.0));
        for (filter, q) in self.side.iter_mut().zip([0.5411961, 1.306563]) {
            filter.set(FilterType::Highpass, cutoff, q, self.rate);
            high = filter.tick(high, 0);
        }
        let amount = self.bass.next(if hz > 0.0 { 1.0 } else { 0.0 });
        let delta = (side + amount * (high - side)) * self.width.next(width) - side;
        [l + delta, r - delta]
    }

    /// Largest linked reduction in the last processed block, in dB.
    pub fn reduction_db(&self) -> f32 {
        (-20. * self.minimum.max(1e-12).log10()) as f32
    }

    /// Match attenuates the wet side for audition. Never boost
    /// it past the ceiling. Ordinary slot bypass supplies aligned dry audio.
    pub fn process(&mut self, left: &mut [f64], right: &mut [f64], [input_db, ceiling_db, release_ms, matched, width, hz]: [f64; 6]) {
        self.minimum = 1.;
        let drive = super::gain(input_db);
        // Reserve margin for differences between reconstruction filters.
        let ceiling = super::gain(ceiling_db - 0.35);
        let recovery = 1.0 - (-1000.0 / (release_ms * self.rate)).exp();
        let weight = 1.0 / (self.rate * 0.4);
        for (l, r) in left.iter_mut().zip(right) {
            // Keep a broken sample out of the delay, filters and level histories.
            let input = [*l, *r].map(|sample| if sample.is_finite() { sample } else { 0.0 });
            let gain = self.drive.next(drive);
            let driven = self.image(input, width, hz).map(|x| x * gain);
            let peak = self.peak(driven);
            let limit = self.reduction(ceiling / peak.max(ceiling), recovery);
            let index = self.clock % self.delay.len();
            let (dry, delayed) = std::mem::replace(&mut self.delay[index], (input, driven));
            self.clock += 1;
            self.minimum = self.minimum.min(limit);
            let wet = delayed.map(|x| x * limit);
            let before = self.dry.push(dry, weight);
            let after = self.wet.push(wet, weight);
            let trim = if matched >= 0.5 && after > before {
                (before / after).sqrt()
            } else {
                1.0
            };
            let scale = self.matched.next(trim);
            [*l, *r] = wet.map(|x| x * scale);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_broken_sample_is_silence_only_on_its_channel_and_frame() {
        let run = |bad: [f64; 3]| {
            let mut engine = Master::new(48000.0);
            let mut left = [0.25; 1024];
            let mut right = [-0.125; 1024];
            left[1..4].copy_from_slice(&bad);
            engine.process(&mut left, &mut right, [6.0, -1.0, 100.0, 1.0, 1.2, 80.0]);
            (left, right)
        };
        let clean = run([0.0; 3]);
        assert_ne!(clean.1[300], 0.0);
        assert_ne!(clean.0[1023], 0.0);
        assert_eq!(run([f64::NAN, f64::INFINITY, f64::NEG_INFINITY]), clean);
    }

    #[test]
    fn intersample_crests_are_linked_across_irregular_blocks() {
        for rate in [44100.0, 48000.0, 96000.0] {
            let mut engine = Master::new(rate);
            // Every sample fits, yet the reconstructed sine peaks at +1.6 dB.
            let mut l: Vec<_> = (0..8192).map(|i| if i % 4 < 2 { 0.85 } else { -0.85 }).collect();
            let mut r = l.iter().map(|x| x * -0.25).collect::<Vec<_>>();
            for (a, b) in l.chunks_mut(71).zip(r.chunks_mut(71)) {
                engine.process(a, b, [0.0, -1.0, 100.0, 0.0, 1.0, 0.0]);
            }
            assert!((2.0..3.5).contains(&engine.reduction_db()));
            for (&a, &b) in l[4096..].iter().zip(&r[4096..]) {
                let crest = a.abs() * std::f64::consts::SQRT_2;
                assert!((0.84..=super::super::gain(-1.0)).contains(&crest), "{crest}");
                assert_eq!(b, -0.25 * a);
            }
        }
    }

    #[test]
    fn matched_audition_removes_drive_without_changing_latency() {
        let mut engine = Master::new(48000.0);
        let mut l: Vec<_> = (0..24000).map(|i| 0.05 * (i as f64 * 0.2).sin()).collect();
        let dry = l.clone();
        let mut r = l.clone();
        engine.process(&mut l, &mut r, [12.0, -1.0, 100.0, 1.0, 1.0, 0.0]);
        for i in 12000..l.len() {
            assert!((l[i] - dry[i - engine.latency() as usize]).abs() < 1e-9);
        }
    }

    #[test]
    fn stereo_keeps_the_sum_and_centres_only_the_low_end() {
        for tone in [30.0, 3000.0] {
            let mut engine = Master::new(48000.0);
            let mut peak = 0.0_f64;
            for i in 0..12000 {
                let x = 0.1 * (2.0 * PI * tone * i as f64 / 48000.0).sin();
                let [l, r] = engine.image([0.25 + x, 0.25 - x], 1.5, 120.0);
                assert!((l + r - 0.5).abs() < 1e-12);
                if i >= 6000 {
                    peak = peak.max((l - r).abs() * 0.5);
                }
            }
            if tone < 120.0 {
                assert!(peak < 0.0006, "{peak}");
            } else {
                assert!((0.147..=0.151).contains(&peak), "{peak}");
            }
        }
    }
}
