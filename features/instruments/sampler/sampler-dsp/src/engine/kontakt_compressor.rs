//! Kontakt 8.7.1's group compressors: the Compressor in Enhanced mode, and
//! the Solid Bus Comp.
//!
//! Ported from KONTRA (FastTrackStudios/kontra, Apache-2.0, © DerpcatMusic
//! and contributors): `crates/dsp/dynamics/src/compressor.rs`
//! (`Detector::Enhanced`, `Detector::BusComp`, `Detector::BusCompAuto`) and
//! `crates/format/kontakt/src/laws.rs` (`compressor`, `bus_compressor`,
//! `bus_comp_spline`) @ c432e5afd, 06670bcb8, 57032f49e. Changed: one frame
//! at a time, the knob laws folded into each compressor's constructor, no
//! dry mix for Enhanced (Kontakt's has none). The cores and their constants
//! (the Enhanced curve's breaks and lines, its 2513.2 and 1778.3, the Bus
//! Comp's tables and spline knots) were derived by KONTRA's authors from
//! measurement and inspection of Kontakt's binary (addresses below).
//!
//! The fork's null tests vs Kontakt 8.7.1 (seed 777, block 512): Damage Dark
//! Impacts −3.8 → −38.8 dB (compressor with lookahead), Damage Studio Kicks
//! −6.6 → −39.3 → −79.3 dB (Bus Comp, then its spline).
//!
//! Plain arithmetic on inline state: no allocation.

/// Kontakt's Compressor in Enhanced mode (`BEffectCompressor::
/// ProcessIntEnhanced`, 0x617630): per channel the level past the threshold,
/// scaled, drives an eight-segment curve `t`; a two-pole detector
/// `A += k(t − 1.8A − B)`, `B += kA + 1e-12`; a peak hold `H = max(B,
/// fall·H)`; the output `x/(1 + H)`. Linked, the channels' signed mean
/// drives both. No knee, no make-up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Enhanced {
    k: f32,
    fall: f32,
    scale: f32,
    threshold: f32,
    link: bool,
    poles: [[f32; 2]; 2],
    peak: [f32; 2],
}

impl Enhanced {
    /// From the saved settings (`SetCompressor` 0x617c54..0x617d24): the
    /// threshold (saved dB, a level `2^(dB/6)`), the ratio knob `r` (0..=1,
    /// the output slope over the threshold), attack and release ms (held to
    /// ≥ 1 and ≥ 50), and the link byte, at `rate` Hz.
    #[must_use]
    pub fn new(threshold_db: f32, r: f32, attack_ms: f32, release_ms: f32, link: bool, rate: f32) -> Self {
        let attack = attack_ms.max(1.0);
        let release = release_ms.max(50.0);
        let r = r.clamp(0.0, 1.0).max(1e-3);
        let rho = if r < 0.04 { 5.0 } else { 1.0 / (r + 0.13) - 0.884 };
        let threshold = (threshold_db / 6.0).exp2();
        Self {
            k: 2513.2 / (rate * attack),
            fall: 1.0 - 1778.3 / (rate * release),
            scale: rho * (1.0 + 2.0 * attack.ln() / 1000f32.ln()) / threshold.max(0.0004),
            threshold,
            link,
            poles: [[0.0; 2]; 2],
            peak: [0.0; 2],
        }
    }

    /// One frame through it.
    pub fn tick(&mut self, frame: [f32; 2]) -> [f32; 2] {
        let drive = if self.link {
            [(frame[0] + frame[1]) * 0.5; 2]
        } else {
            frame
        };
        let mut out = frame;
        for (((x, d), [a, b]), h) in out.iter_mut().zip(drive).zip(&mut self.poles).zip(&mut self.peak) {
            let over = d.abs() - self.threshold;
            let t = if over < 0.0 { 0.0 } else { enhanced_curve(over * self.scale) };
            *a += self.k * (t - 1.8 * *a - *b);
            *b += self.k * *a + 1e-12;
            *h = b.max(self.fall * *h);
            *x /= 1.0 + *h;
        }
        out
    }

    /// The gain reduction now, dB, per channel.
    #[must_use]
    pub fn reduction_db(&self) -> [f32; 2] {
        self.peak.map(|h| 20.0 * (1.0 + h).max(1e-9).log10())
    }
}

/// The Enhanced curve of the scaled excess `u ≥ 0`: eight straight segments
/// (0x617834..0x6178fc), continuous at every break to 1e-4.
fn enhanced_curve(u: f32) -> f32 {
    const BREAKS: [f32; 7] = [0.5, 1.207, 2.207, 3.621, 5.621, 8.449, 12.449];
    const LINES: [(f32, f32); 8] = [
        (0.46, 0.0),
        (0.381_89, 0.039_05),
        (0.34, 0.089_62),
        (0.297, 0.184_45),
        (0.26, 0.318_54),
        (0.2334, 0.468_17),
        (0.215, 0.623_47),
        (0.198_19, 0.832_67),
    ];
    let i = BREAKS.iter().take_while(|&&b| u > b).count();
    let (slope, at0) = LINES[i];
    slope * u + at0
}

/// Kontakt's Solid Bus Comp (`NI::DSP::CSL::G_BusComp`, setParameter
/// 0x1723eec, processAudio 0x17248ec): a feedback compressor in f64. Each
/// channel detects its own gained signal one sample late; `L =
/// log2(min(|y|, 1))/32`; `t = clamp((L − thr)·(R − 1), 0, 1)`; the envelope
/// follows `t` by `c = min(e^(ln 0.8/(ms·fs/1000)), 1)` attack or release
/// (step 5 the auto release); the gain is `2^(−32·env)`; linked, both take
/// the smaller; `out = x·g·makeup·mix + x·(1 − mix)`.
// ponytail: the key-detector byte (the two key channels' signed mean) is not
// decoded; the detector reads each channel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BusComp {
    attack: f64,
    release: f64,
    /// Auto release: the fast release (75 ms), the slow state's rise
    /// (attack + 90 ms) and fall (150 ms).
    auto: Option<[f64; 3]>,
    threshold: f64,
    slope: f64,
    makeup: f64,
    mix: f64,
    link: bool,
    /// Per channel: the fed-back detector sample, the envelope, the slow state.
    state: [[f64; 3]; 2],
}

/// The ratio switch's six steps.
const BUS_RATIO: [f32; 6] = [1.5, 2.0, 3.0, 4.0, 5.0, 10.0];
/// The threshold's offset per ratio step, dB.
const BUS_OFFSET_DB: [f32; 6] = [-12.0, -9.0, -5.0, -4.0, -3.3, -0.2];
/// The attack switch, ms.
const BUS_ATTACK_MS: [f32; 6] = [0.1, 0.3, 1.0, 3.0, 10.0, 30.0];
/// The release switch, ms (×62.5 of the table at 0x7d518d0); step 5 is auto
/// on a 75 ms base.
const BUS_RELEASE_MS: [f32; 6] = [12.5, 18.75, 25.0, 50.0, 100.0, 75.0];
/// The threshold knob's spline knots, dB (`s_cfThreshCurve` 0x7d51790).
pub const BUS_THRESHOLD_KNOTS: [f64; 11] = [-18.6, -14.88, -11.16, -7.44, -3.72, 0.0, 3.72, 7.44, 11.16, 14.88, 18.6];
/// The make-up knob's spline knots, dB (`s_cfMakeupCurve` 0x7d517e8).
pub const BUS_MAKEUP_KNOTS: [f64; 11] = [-5.25, -2.625, 0.0, 2.625, 5.25, 7.875, 10.5, 13.125, 15.75, 18.375, 21.0];

/// A Solid Bus Comp's knobs, each 0..=1 as saved.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BusKnobs {
    pub threshold: f32,
    pub makeup: f32,
    pub attack: f32,
    pub release: f32,
    pub ratio: f32,
    pub mix: f32,
}

impl BusKnobs {
    /// The threshold, dB: the spline less 20 dB, plus the ratio's offset.
    #[must_use]
    pub fn threshold_db(&self) -> f64 {
        bus_spline(&BUS_THRESHOLD_KNOTS, self.threshold) - 20.0 + f64::from(BUS_OFFSET_DB[switch(self.ratio)])
    }

    /// The make-up, dB.
    #[must_use]
    pub fn makeup_db(&self) -> f64 {
        bus_spline(&BUS_MAKEUP_KNOTS, self.makeup)
    }
}

/// A six-step switch's step of knob `x`: `floor(5x + 0.5)`.
fn switch(x: f32) -> usize {
    ((x.clamp(0.0, 1.0) * 5.0 + 0.5).floor() as usize).min(5)
}

impl BusComp {
    /// From its saved knobs and link byte, at `rate` Hz.
    #[must_use]
    pub fn new(knobs: BusKnobs, link: bool, rate: f32) -> Self {
        let rate = f64::from(rate);
        let c = |ms: f64| {
            if ms <= 0.0 {
                0.0
            } else {
                (-0.223_143_551_314_209_7 / (ms / 1000.0 * rate)).exp().min(1.0)
            }
        };
        let attack = f64::from(BUS_ATTACK_MS[switch(knobs.attack)]);
        let release_step = switch(knobs.release);
        let threshold = 10f64.powf(knobs.threshold_db() / 20.0) / 128.0;
        Self {
            attack: c(attack),
            release: c(f64::from(BUS_RELEASE_MS[release_step])),
            auto: (release_step == 5).then(|| [c(75.0), c(attack + 90.0), c(150.0)]),
            threshold: threshold.log2() / 32.0,
            slope: f64::from(BUS_RATIO[switch(knobs.ratio)]) - 1.0,
            makeup: 10f64.powf(knobs.makeup_db() / 20.0),
            mix: f64::from(knobs.mix.clamp(0.0, 1.0)),
            link,
            state: [[0.0; 3]; 2],
        }
    }

    /// One frame through it.
    pub fn tick(&mut self, frame: [f32; 2]) -> [f32; 2] {
        let mut g = [1.0f64; 2];
        for ((d, [fb, env, slow]), gain) in frame.iter().zip(&mut self.state).zip(&mut g) {
            let a = fb.abs().min(1.0);
            let level = if a < 1.0 / 16_777_216.0 { -0.75 } else { a.log2() / 32.0 };
            let t = ((level - self.threshold) * self.slope).clamp(0.0, 1.0);
            match self.auto {
                Some([fast, rise, fall]) => {
                    let c = if t > *slow { rise } else { fall };
                    *slow = *slow * c + t * (1.0 - c);
                    if t > *env {
                        *env = *env * self.attack + t * (1.0 - self.attack);
                    } else {
                        *env = *env * fast + t.max(*slow) * (1.0 - fast);
                    }
                }
                None => {
                    let c = if t > *env { self.attack } else { self.release };
                    *env = *env * c + t * (1.0 - c);
                }
            }
            *gain = (-32.0 * *env).clamp(-32.0, 0.0).exp2();
            *fb = f64::from(*d) / 128.0 * *gain;
        }
        let applied = if self.link { [g[0].min(g[1]); 2] } else { g };
        let mut out = frame;
        for (x, g) in out.iter_mut().zip(applied) {
            let v = f64::from(*x);
            *x = (v * g * self.makeup * self.mix + v * (1.0 - self.mix)) as f32;
        }
        out
    }
}

/// A Solid Bus Comp knob through its 11-knot spline, in f64 as `G_BusComp`
/// evaluates it (`Spline<11>::init` 0x178da60, read by
/// `FXParameter<11>::getCurrentActualValue` 0x171b600): knots at `f32(k/10)`
/// and 1.0 (`s_fNormValues` 0x7cc9670); Numerical Recipes `spline` with the
/// start clamped to a zero slope term and a natural end, read by `splint`.
#[must_use]
pub fn bus_spline(y: &[f64; 11], u: f32) -> f64 {
    let x: [f64; 11] = std::array::from_fn(|k| if k == 10 { 1.0 } else { f64::from(k as f32 / 10.0) });
    let mut y2 = [0.0f64; 11];
    let mut w = [0.0f64; 11];
    let h0 = x[1] - x[0];
    y2[0] = -0.5;
    w[0] = (3.0 / h0) * ((y[1] - y[0]) / h0);
    for i in 1..10 {
        let sig = (x[i] - x[i - 1]) / (x[i + 1] - x[i - 1]);
        let p = sig * y2[i - 1] + 2.0;
        y2[i] = (sig - 1.0) / p;
        let d = (y[i + 1] - y[i]) / (x[i + 1] - x[i]) - (y[i] - y[i - 1]) / (x[i] - x[i - 1]);
        w[i] = (6.0 * d / (x[i + 1] - x[i - 1]) - sig * w[i - 1]) / p;
    }
    y2[10] = 0.0;
    for k in (0..10).rev() {
        y2[k] = y2[k] * y2[k + 1] + w[k];
    }
    let u = f64::from(u.clamp(0.0, 1.0));
    let (mut lo, mut hi) = (0usize, 10usize);
    while hi - lo > 1 {
        let k = (hi + lo) / 2;
        if x[k] > u {
            hi = k;
        } else {
            lo = k;
        }
    }
    let h = x[hi] - x[lo];
    let a = (x[hi] - u) / h;
    let b = (u - x[lo]) / h;
    a * y[lo] + b * y[hi] + ((a * a * a - a) * y2[lo] + (b * b * b - b) * y2[hi]) * (h * h) / 6.0
}

/// A group compressor of either kind.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum KontaktCompressor {
    Enhanced(Enhanced),
    BusComp(BusComp),
}

impl KontaktCompressor {
    /// One frame through it.
    pub fn tick(&mut self, frame: [f32; 2]) -> [f32; 2] {
        match self {
            Self::Enhanced(c) => c.tick(frame),
            Self::BusComp(c) => c.tick(frame),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The curve is continuous at every break, the property that fixed the
    /// order of its 5th and 6th segments (the largest jump, at 3.621, is
    /// 1.2e-4: the binary's rounded constants).
    #[test]
    fn the_enhanced_curve_is_continuous() {
        for b in [0.5f32, 1.207, 2.207, 3.621, 5.621, 8.449, 12.449] {
            let (lo, hi) = (enhanced_curve(b), enhanced_curve(b + 1e-5));
            assert!((lo - hi).abs() < 2e-4, "{b}: {lo} {hi}");
        }
        assert_eq!(enhanced_curve(0.0), 0.0);
    }

    /// Under the threshold nothing changes; a loud tone is pulled down and
    /// settles; a longer release recovers more slowly.
    #[test]
    fn the_enhanced_compressor_holds_and_releases() {
        let rate = 48_000.0;
        let mut c = Enhanced::new(-12.0, 0.25, 10.0, 100.0, false, rate);
        // −12 saved dB is a level of 2^(−2) = 0.25
        assert!((c.threshold - 0.25).abs() < 1e-6);
        let quiet = c.tick([0.1, -0.1]);
        assert!((quiet[0] - 0.1).abs() < 1e-6 && (quiet[1] + 0.1).abs() < 1e-6, "{quiet:?}");
        let mut last = 0.0;
        for i in 0..48_000 {
            let x = (i as f32 * 0.06).sin() * 0.9;
            last = c.tick([x, x])[0];
        }
        let _ = last; // settled
        let reduced = c.reduction_db()[0];
        assert!(reduced > 1.0, "{reduced}");
        let mut slow = c;
        slow.fall = 1.0 - 1778.3 / (rate * 1000.0);
        for _ in 0..4800 {
            c.tick([0.0; 2]);
            slow.tick([0.0; 2]);
        }
        assert!(slow.reduction_db()[0] > c.reduction_db()[0]);
    }

    /// Linked, the channels' signed mean drives both: opposite channels
    /// cancel and leave the signal alone.
    #[test]
    fn a_linked_enhanced_compressor_reads_the_signed_mean() {
        let mut c = Enhanced::new(-30.0, 0.1, 1.0, 50.0, true, 48_000.0);
        for _ in 0..1000 {
            let out = c.tick([0.9, -0.9]);
            assert!((out[0] - 0.9).abs() < 1e-6, "{out:?}");
        }
    }

    /// KONTRA 57032f49e: the knobs through Kontakt's spline (decoded
    /// vectors): make-up 0.3852 is 4.863896 dB, not the straight line's
    /// 4.8615; the thresholds −21.820428 and −30.190324 dB.
    #[test]
    fn the_solid_bus_comp_knobs_follow_kontakts_spline() {
        let a = BusKnobs {
            threshold: 0.693,
            makeup: 0.3852,
            attack: 0.833_333_3,
            release: 0.0,
            ratio: 0.166_666_66,
            mix: 1.0,
        };
        let b = BusKnobs {
            threshold: 0.548_625,
            makeup: 0.2984,
            attack: 0.833_333_3,
            release: 0.833_333_3,
            ratio: 0.0,
            mix: 1.0,
        };
        assert!((a.makeup_db() - 4.863_896).abs() < 2e-6, "{}", a.makeup_db());
        assert!((b.makeup_db() - 2.582_170).abs() < 2e-6, "{}", b.makeup_db());
        assert!((a.threshold_db() + 21.820_428).abs() < 2e-5, "{}", a.threshold_db());
        assert!((b.threshold_db() + 30.190_324).abs() < 2e-5, "{}", b.threshold_db());
        // the knots are met exactly
        for (k, y) in BUS_MAKEUP_KNOTS.iter().enumerate() {
            let u = if k == 10 { 1.0 } else { k as f32 / 10.0 };
            assert!((bus_spline(&BUS_MAKEUP_KNOTS, u) - y).abs() < 1e-9);
        }
    }

    /// The Bus Comp's gain falls with a level over its threshold, applies at
    /// unity below it (make-up 0 dB, mix 1), and its auto release (step 5)
    /// recovers.
    #[test]
    fn the_solid_bus_comp_compresses_over_its_threshold() {
        let knobs = BusKnobs {
            threshold: 0.0,
            makeup: 0.2,
            attack: 0.0,
            release: 1.0,
            ratio: 1.0,
            mix: 1.0,
        };
        assert!(knobs.makeup_db().abs() < 1e-9);
        let mut c = BusComp::new(knobs, true, 48_000.0);
        assert!(c.auto.is_some());
        let quiet = c.tick([1e-4, 1e-4]);
        assert!((quiet[0] - 1e-4).abs() < 1e-9);
        let mut out = [0.0; 2];
        for i in 0..48_000 {
            let x = (i as f32 * 0.05).sin() * 0.8;
            out = c.tick([x, x]);
        }
        let _ = out;
        let env = c.state[0][1];
        assert!(env > 0.0, "{env}");
        // the auto release's slow state falls by 0.8 every 150 ms
        for _ in 0..4 * 48_000 {
            c.tick([0.0; 2]);
        }
        assert!(c.state[0][1] < env * 0.01, "{}", c.state[0][1]);
    }
}
