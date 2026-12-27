//! Data-driven per-band saturation shaper, dynamics follower, tone filter,
//! resonant frequency-tuned feedback loop, auto-gain, and latency-aligned mix.
//!
//! Every one of the styles in [`saturation::STYLES`] is evaluated directly
//! from its [`StyleProfile`] numeric parameters — zero per-style enum branches.

use core::f64::consts::{FRAC_1_SQRT_2, PI, TAU};

use eq_dsp::{Filter, FilterProcessor, Steepness};
use saturation::{OversamplingFactor, SideShaper, StyleProfile};

use super::oversampler::{MAX_OVERSAMPLER_LATENCY, StereoOversampler};
use crate::preamp::Shape;

/// Static one-pole parameter smoother for click-free real-time automation.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Smooth {
    current: f64,
    target: f64,
    started: bool,
    coeff: f64,
}

impl Smooth {
    #[must_use]
    pub fn new(initial: f64, time_ms: f64, sample_rate: f64) -> Self {
        let coeff = one_pole_coeff(time_ms, sample_rate);
        Self {
            started: false,
            current: initial,
            target: initial,
            coeff,
        }
    }

    #[inline]
    pub fn set_target(&mut self, target: f64) {
        self.target = target;
    }

    pub fn snap(&mut self, value: f64) {
        self.current = value;
        self.target = value;
    }

    #[inline]
    pub fn next(&mut self) -> f64 {
        // A prepared band may receive saved settings and automation
        // before it processes its first sample.
        if !self.started {
            self.current = self.target;
            self.started = true;
        } else {
            self.current += (self.target - self.current) * self.coeff;
        }
        self.current
    }
}

#[inline]
pub(crate) fn one_pole_coeff(time_ms: f64, sample_rate: f64) -> f64 {
    let samples = (time_ms * 0.001 * sample_rate).max(1.0);
    1.0 - libm::exp(-1.0 / samples)
}

#[inline]
pub(crate) fn db_to_lin(db: f64) -> f64 {
    (db * (core::f64::consts::LOG2_10 * 0.05)).exp2()
}

#[inline]
pub(crate) fn lin_to_db(lin: f64) -> f64 {
    20.0 * lin.max(1e-12).log10()
}

/// First-order DC-blocking high-pass (~10 Hz) per stereo channel.
#[derive(Clone, Copy, Debug)]
struct DcBlocker {
    r: f64,
    x1: [f64; 2],
    y1: [f64; 2],
}

impl DcBlocker {
    fn new(sample_rate: f64) -> Self {
        let r = libm::exp(-TAU * 10.0 / sample_rate.max(1_000.0)).clamp(0.9, 0.9999);
        Self {
            r,
            x1: [0.0; 2],
            y1: [0.0; 2],
        }
    }

    fn reset(&mut self) {
        self.x1 = [0.0; 2];
        self.y1 = [0.0; 2];
    }

    #[inline]
    fn process(&mut self, ch: usize, x: f64) -> f64 {
        let y = x - self.x1[ch] + self.r * self.y1[ch];
        self.x1[ch] = x;
        self.y1[ch] = y;
        y
    }
}

/// First-order pre-emphasis tilt shelf around 700 Hz (zero-allocation, fast).
#[derive(Clone, Copy, Debug)]
struct FastTilt {
    a1: f64,
    b0: f64,
    b1: f64,
    x1: [f64; 2],
    y1: [f64; 2],
    last_db: f64,
}

impl FastTilt {
    fn new() -> Self {
        Self {
            a1: 0.0,
            b0: 1.0,
            b1: 0.0,
            x1: [0.0; 2],
            y1: [0.0; 2],
            last_db: 0.0,
        }
    }

    fn configure(&mut self, tilt_db: f64, sample_rate: f64) {
        if (tilt_db - self.last_db).abs() < 1e-3 {
            return;
        }
        self.last_db = tilt_db;
        if tilt_db.abs() < 1e-3 {
            self.a1 = 0.0;
            self.b0 = 1.0;
            self.b1 = 0.0;
            return;
        }
        // Bilinear 1st-order tilt shelf centered at 700 Hz: +db/2 above, -db/2 below.
        let g = libm::pow(10.0, tilt_db / 40.0);
        let k = libm::tan(PI * (700.0 / sample_rate.max(8_000.0)).clamp(0.001, 0.45));
        let a0 = k * g + 1.0;
        self.b0 = (k + g) / a0;
        self.b1 = (k - g) / a0;
        self.a1 = (k * g - 1.0) / a0;
    }

    fn reset(&mut self) {
        self.x1 = [0.0; 2];
        self.y1 = [0.0; 2];
    }

    #[inline]
    fn process_frame(&mut self, [l, r]: [f64; 2]) -> [f64; 2] {
        if self.last_db.abs() < 1e-3 {
            return [l, r];
        }
        let mut out = [0.0; 2];
        let inp = [l, r];
        for ch in 0..2 {
            let x = inp[ch];
            let y = self.b0 * x + self.b1 * self.x1[ch] - self.a1 * self.y1[ch];
            self.x1[ch] = x;
            self.y1[ch] = y;
            out[ch] = y;
        }
        out
    }
}

/// 4-stage dispersive allpass diffuser for the Smudge style.
#[derive(Clone, Copy, Debug)]
struct SmudgeDiffuser {
    z1: [[f64; 4]; 2],
    fb_state: [f64; 2],
}

impl SmudgeDiffuser {
    const COEFFS: [f64; 4] = [0.42, 0.58, 0.71, 0.82];

    const fn new() -> Self {
        Self {
            z1: [[0.0; 4]; 2],
            fb_state: [0.0; 2],
        }
    }

    fn reset(&mut self) {
        self.z1 = [[0.0; 4]; 2];
        self.fb_state = [0.0; 2];
    }

    #[inline]
    fn process(&mut self, ch: usize, x: f64, amount: f64, feedback: f64) -> f64 {
        let fb = (feedback * 0.78).clamp(0.0, 0.78);
        let mut y = x + libm::tanh(self.fb_state[ch]) * fb;
        for (stage, &base_a) in Self::COEFFS.iter().enumerate() {
            let a = (base_a * (0.4 + 0.6 * amount)).clamp(0.05, 0.92);
            let w = y - a * self.z1[ch][stage];
            let next = a * w + self.z1[ch][stage];
            self.z1[ch][stage] = w;
            y = next;
        }
        self.fb_state[ch] = y;
        x + (y - x) * amount
    }
}

/// Cytomic ZDF state-variable bandpass resonator with unity peak gain and zero
/// phase shift at `freq_hz`. Runs inside the oversampled loop so resonant
/// feedback has 1-sample oversampled delay and zero comb-filter nulls.
#[derive(Clone, Copy, Debug)]
struct FastSvfBandpass {
    k: f64,
    a1: f64,
    a2: f64,
    a3: f64,
    ic1eq: [f64; 2],
    ic2eq: [f64; 2],
    last_freq: f64,
    last_sr: f64,
}

impl FastSvfBandpass {
    const Q: f64 = 3.5;

    const fn new() -> Self {
        Self {
            k: 1.0 / Self::Q,
            a1: 0.0,
            a2: 0.0,
            a3: 0.0,
            ic1eq: [0.0; 2],
            ic2eq: [0.0; 2],
            last_freq: 0.0,
            last_sr: 0.0,
        }
    }

    fn reset(&mut self) {
        self.ic1eq = [0.0; 2];
        self.ic2eq = [0.0; 2];
    }

    #[inline]
    fn configure(&mut self, freq_hz: f64, sample_rate: f64) {
        if (freq_hz - self.last_freq).abs() < 0.05 && (sample_rate - self.last_sr).abs() < 1.0 {
            return;
        }
        self.last_freq = freq_hz;
        self.last_sr = sample_rate;
        let sr = sample_rate.max(8_000.0);
        let w0 = (TAU * freq_hz / sr).clamp(1e-5, PI * 0.9);
        let g0 = libm::tan(0.5 * w0);
        let k = 1.0 / Self::Q;
        // Compensate the 1-sample oversampled feedback delay phase (-w0) so the
        // closed-loop resonator peaks accurately at `freq_hz` across the audio band.
        let alpha = 0.5 * libm::tan(w0.min(1.2)) * k;
        let g = (g0 * (alpha + libm::sqrt(1.0 + alpha * alpha))).min(libm::tan(PI * 0.45));
        self.k = k;
        self.a1 = 1.0 / (1.0 + g * (g + k));
        self.a2 = g * self.a1;
        self.a3 = g * self.a2;
    }

    #[inline]
    fn process(&mut self, ch: usize, v0: f64) -> f64 {
        let v3 = v0 - self.ic2eq[ch];
        let v1 = self.a1 * self.ic1eq[ch] + self.a2 * v3;
        let v2 = self.ic2eq[ch] + self.a2 * self.ic1eq[ch] + self.a3 * v3;
        self.ic1eq[ch] = 2.0 * v1 - self.ic1eq[ch];
        self.ic2eq[ch] = 2.0 * v2 - self.ic2eq[ch];
        // Multiply by k = 1/Q so peak gain at center frequency is exactly 1.0 (0 dB).
        self.k * v1
    }
}

/// First antiderivative of `clamp(x, -h, h)` for 1st-order ADAA anti-aliasing.
#[inline]
fn clip_antideriv(x: f64, h: f64) -> f64 {
    let ax = x.abs();
    if ax <= h { 0.5 * x * x } else { h * ax - 0.5 * h * h }
}

/// 1st-order Antiderivative Anti-Aliasing (ADAA) hard clipper on `[-h, h]`.
#[inline]
fn adaa_clip(x: f64, x_prev: f64, h: f64) -> f64 {
    let dx = x - x_prev;
    if dx.abs() < 1e-6 {
        (0.5 * (x + x_prev)).clamp(-h, h)
    } else {
        (clip_antideriv(x, h) - clip_antideriv(x_prev, h)) / dx
    }
}

/// Evaluate a single nonlinear waveshaper stage from [`StyleProfile`] (stateless).
#[inline]
fn eval_stage_static(profile: &StyleProfile, v: f64, drive_eff: f64) -> f64 {
    let h = f64::from(profile.headroom).clamp(0.1, 16.0);
    let skew = f64::from(profile.skew).clamp(-0.9, 0.9);
    let deadband = f64::from(profile.crossover_deadband) * 0.16 * drive_eff;

    // Class-B crossover deadband around zero.
    let v_db = if deadband > 1e-6 {
        if v.abs() <= deadband { 0.0 } else { v - v.signum() * deadband }
    } else {
        v
    };

    // Asymmetric operating bias (even harmonics), DC-cancelled around origin.
    let bias = f64::from(profile.asymmetry) * 0.65 * drive_eff;
    let biased = v_db + bias;

    let shape_one = |val: f64| -> f64 {
        let scale = if (val >= 0.0) == (skew >= 0.0) { h * (1.0 - skew.abs()) } else { h }.max(1e-3);
        let side = if val >= 0.0 { profile.positive } else { profile.negative };
        let soft = f64::from(side.shape((val / scale) as f32)) * scale;
        let knee = f64::from(profile.knee_hardness).clamp(0.0, 1.0);
        if knee > 0.0 {
            let hard = (val / h).clamp(-1.0, 1.0) * h;
            soft + (hard - soft) * knee
        } else {
            soft
        }
    };

    shape_one(biased) - shape_one(bias)
}

/// The side scales and clipping law are constant for a profile. Bias and
/// crossover deadband change at base rate, before the upsampling cascade.
#[derive(Clone, Copy)]
struct Curve {
    h: f64,
    scales: [f64; 2],
    sides: [SideShaper; 2],
    knee: f64,
    hard: bool,
    bias: f64,
    dead: f64,
}
impl Curve {
    fn new(p: &StyleProfile, drive: f64) -> Self {
        let h = f64::from(p.headroom).clamp(0.1, 16.);
        let skew = f64::from(p.skew).clamp(-0.9, 0.9);
        let knee = f64::from(p.knee_hardness).clamp(0., 1.);
        let sides = [p.negative, p.positive];
        Self {
            h,
            scales: [h * (1. + skew.min(0.)), h * (1. - skew.max(0.))],
            sides,
            knee,
            hard: knee > 0. || sides.contains(&SideShaper::Hard),
            bias: f64::from(p.asymmetry) * 0.65 * drive,
            dead: f64::from(p.crossover_deadband) * 0.16 * drive,
        }
    }

    #[inline(always)]
    fn soft(&self, x: f64) -> f64 {
        let i = usize::from(x >= 0.);
        let scale = self.scales[i];
        f64::from(self.sides[i].shape((x / scale) as f32)) * scale
    }

    #[inline]
    fn reference(&self, sag: f64) -> f64 {
        let x = self.bias + if self.dead > 1e-6 { (sag - self.dead).max(0.) } else { sag };
        if x == 0. {
            return 0.;
        }
        let y = self.soft(x);
        y + (x.clamp(-self.h, self.h) - y) * self.knee
    }

    #[inline(always)]
    fn stage(&self, v: f64, prev: &mut f64) -> f64 {
        let x = self.bias
            + if self.dead > 1e-6 {
                (v.abs() - self.dead).max(0.).copysign(v)
            } else {
                v
            };
        let old = core::mem::replace(prev, x);
        if !self.hard {
            return self.soft(x);
        }
        if self.knee >= 0.999 {
            return adaa_clip(x, old, self.h);
        }
        let mid = 0.5 * (x + old);
        let i = usize::from(mid >= 0.);
        let y = if self.sides[i] == SideShaper::Hard {
            adaa_clip(x, old, self.scales[i])
        } else {
            self.soft(mid)
        };
        if self.knee == 0. {
            y
        } else {
            y + (adaa_clip(x, old, self.h) - y) * self.knee
        }
    }
}

#[derive(Default)]
struct Coefficients {
    rate: f64,
    style: Option<&'static StyleProfile>,
    bias: f64,
    sag_rel: f64,
    sag_att: f64,
    hyst: f64,
    miller: f64,
}
impl Coefficients {
    fn follow(&mut self, style: &'static StyleProfile, rate: f64) {
        if self.rate == rate && self.style.is_some_and(|s| core::ptr::eq(s, style)) {
            return;
        }
        self.rate = rate;
        self.style = Some(style);
        self.bias = db_to_lin(f64::from(style.auto_gain_bias_db));
        self.sag_rel = one_pole_coeff(f64::from(style.sag_ms).max(2.), rate);
        self.sag_att = one_pole_coeff(1.5, rate);
        self.hyst = one_pole_coeff(0.25, rate);
        self.miller = (1. - libm::exp(-TAU * 11_000. / rate)).clamp(0.01, 0.99);
    }
}

/// Stereo magnetic saturation. Evaluate the [7/6] Padé approximation
/// to tanh(x/2) on [-4, 4], then use the double-angle identity.
#[inline]
fn flux_target(input: wide::f64x2) -> wide::f64x2 {
    use wide::f64x2;
    let x = (input * 0.5).max(f64x2::splat(-4.)).min(f64x2::splat(4.));
    let u = x * x;
    let a = x * (((u + 378.) * u + 17325.) * u + 135135.);
    let b = ((u * 28. + 3150.) * u + 62370.) * u + 135135.;
    (a * b * 2.) / (a * a + b * b)
}

#[cfg(test)]
#[test]
fn magnetic_curve_tracks_tanh_in_both_channels() {
    for step in -20000..=20000 {
        let x = step as f64 / 1000.;
        let pair = [x, -0.42 * x];
        let y = flux_target(pair.into()).to_array();
        for i in 0..2 {
            assert!((y[i] - pair[i].tanh()).abs() < 3e-7);
        }
    }
}

/// Apply wavefolding (sinusoidal -> sharp triangular) when `profile.fold_amount > 0`.
#[inline]
fn eval_fold(x: f64, fold_amount: f64, sharpness: f64, drive_eff: f64) -> f64 {
    let amt = (fold_amount * (0.25 + 0.75 * drive_eff)).clamp(0.0, 1.0);
    if amt <= 1e-6 {
        return x;
    }
    let scaled = x * (1.0 + 2.5 * drive_eff);
    let sine_fold = libm::sin(scaled * (PI * 0.5));
    // Triangle fold: period 4, amplitude ±1, unity slope at origin.
    let period = 4.0;
    let shifted = scaled + 1.0;
    let wrapped = shifted - period * libm::floor(shifted / period);
    let tri_fold = 1.0 - (wrapped - 2.0).abs();
    let folded = sine_fold + (tri_fold - sine_fold) * sharpness.clamp(0.0, 1.0);
    x + (folded - x) * amt
}

/// Apply half-wave or full-wave rectification when `profile.rectify_amount > 0`.
#[inline]
fn eval_rectify(x: f64, rect_amount: f64, rect_full: f64, drive_eff: f64) -> f64 {
    let amt = (rect_amount * (0.2 + 0.8 * drive_eff)).clamp(0.0, 1.0);
    if amt <= 1e-6 {
        return x;
    }
    let half = x.max(0.0);
    let full = x.abs();
    let rect = half + (full - half) * rect_full.clamp(0.0, 1.0);
    // Re-center full-wave subtly to keep symmetry sensible before DC blocker.
    x + (rect - x) * amt
}

/// Pure static transfer curve evaluation `y = f(x)` for a [`StyleProfile`] at
/// `drive` in `0..=1`. Used by the UI curve display and transfer-curve tests.
#[must_use]
pub fn evaluate_style_transfer(profile: &StyleProfile, drive: f32, input: f32) -> f32 {
    if profile.id == "punch_tape" {
        return super::tape::transfer(f64::from(drive.clamp(0., 1.)), f64::from(input)) as f32;
    }
    let d = f64::from(drive.clamp(0.0, 1.0));
    let gain_min = f64::from(profile.drive_gain_min);
    let gain_max = f64::from(profile.drive_gain_max);
    let drive_gain = gain_min + (gain_max - gain_min) * libm::pow(d, 1.35);

    let mut y = f64::from(input) * drive_gain;
    let stages = profile.stages.clamp(1, 3);
    for stage in 0..stages {
        let stage_scale = if stage == 0 { 1.0 } else { 1.35 };
        y = eval_stage_static(profile, y * stage_scale, d);
    }

    if profile.fold_amount > 0.0 {
        y = eval_fold(y, f64::from(profile.fold_amount), f64::from(profile.fold_sharpness), d);
    }
    if profile.rectify_amount > 0.0 {
        y = eval_rectify(y, f64::from(profile.rectify_amount), f64::from(profile.rectify_full), d);
    }
    if profile.bit_depth_min < 23.5 && d > 0.01 {
        let bits = 24.0 + (f64::from(profile.bit_depth_min) - 24.0) * d;
        let levels = libm::pow(2.0, bits.clamp(1.5, 24.0) - 1.0);
        y = libm::round(y * levels) / levels;
    }

    // Nominal loudness-normalized output for curve visualization.
    let norm = 1.0 / libm::sqrt(drive_gain.max(1.0));
    (y * norm).clamp(-2.0, 2.0) as f32
}

/// Real-time per-band controls applied on each block/frame.
#[derive(Clone, Copy, Debug)]
pub struct BandRuntimeParams {
    pub style: &'static StyleProfile,
    pub drive: f64,
    pub dynamics: f64,
    pub tone: f64,
    pub eq_db: [f64; 4],
    pub drive_pan: f64,
    pub pan: f64,
    pub unrestricted: bool,
    pub feedback: f64,
    pub fb_freq_hz: f64,
    pub mix: f64,
    pub level_db: f64,
    pub auto_gain: bool,
    pub audible: bool,
    pub bypass: bool,
    pub band_center_hz: f64,
}

/// Metering snapshot produced by each band during processing.
#[derive(Clone, Copy, Debug, Default)]
pub struct BandMeter {
    pub input_rms: f32,
    pub output_rms: f32,
    pub input_peak: f32,
    pub output_peak: f32,
    pub effective_drive: f32,
    pub auto_gain_db: f32,
}

/// What `dynamics` add at a detector level of `env_db`, dB.
#[inline]
fn dynamics_lift(dynamics: f64, env_db: f64) -> f64 {
    dynamics * (-14.0 - env_db).clamp(0., 34.5)
}

/// Complete real-time stereo saturator for one frequency band.
pub struct BandShaper {
    sample_rate: f64,
    oversampler: StereoOversampler,

    // Smoothers
    drive_s: Smooth,
    dynamics_s: Smooth,
    feedback_s: Smooth,
    mix_s: Smooth,
    level_s: Smooth,
    audible_s: Smooth,
    bypass_s: Smooth,
    auto_gain_blend_s: Smooth,

    // Filters (reusing eq-dsp FilterProcessor)
    pre_tilt: FastTilt,
    tone_filter: FilterProcessor,
    tape: super::tape::Tape,
    color: super::color::Color,
    drive_pan: Smooth,
    pan: Smooth,
    unrestricted: bool,
    last_tone_db: f64,
    last_tone_hz: f64,
    fb_svf: FastSvfBandpass,
    fb_freq_hz: Smooth,
    dc_block: DcBlocker,

    // Dynamic & analog memory states (run at oversampled rate where appropriate)
    dyn_env: f64,
    dyn_att: f64,
    dyn_rel: f64,
    sag_env: f64,
    flux_state: [f64; 2],
    prev_stage_x: [[f64; 3]; 2],
    miller_state: [[f64; 2]; 2],
    smudge: SmudgeDiffuser,
    ring_phase: f64,
    breakdown_phase: f64,
    breakdown_env: f64,
    srr_counter: f64,
    srr_hold: [f64; 2],
    fb_state: [f64; 2],

    // Auto-gain RMS tracker
    ag_in_sq: f64,
    ag_out_sq: f64,
    ag_gain: f64,
    ag_coeff: f64,

    // Dry delay line aligned to oversampler latency
    dry_delay: [[f64; MAX_OVERSAMPLER_LATENCY]; 2],
    dry_pos: usize,

    // Metering accumulators (updated per block)
    coefficients: Coefficients,
    sleeping: bool,
    quiet_frames: usize,
    meter: BandMeter,
}

impl BandShaper {
    #[must_use]
    pub fn new(sample_rate: f64, factor: OversamplingFactor, high_quality: bool) -> Self {
        let sr = sample_rate.max(8_000.0);
        let mut tone_filter = FilterProcessor::default();
        let _ = tone_filter.configure(
            Filter::Tilt {
                frequency_hz: 1_000.0,
                gain_db: 0.0,
                q: FRAC_1_SQRT_2,
                steepness: Steepness::Order2,
            },
            sr,
        );
        let mut fb_svf = FastSvfBandpass::new();
        fb_svf.configure(1_000.0, sr * (factor.factor() as f64));

        Self {
            sample_rate: sr,
            oversampler: StereoOversampler::new(factor, high_quality),
            drive_s: Smooth::new(0.35, 7.0, sr),
            dynamics_s: Smooth::new(0.0, 7.0, sr),
            feedback_s: Smooth::new(0.0, 7.0, sr),
            mix_s: Smooth::new(1.0, 7.0, sr),
            level_s: Smooth::new(1.0, 7.0, sr),
            audible_s: Smooth::new(1.0, 5.0, sr),
            bypass_s: Smooth::new(1.0, 5.0, sr),
            auto_gain_blend_s: Smooth::new(0.0, 15.0, sr),
            pre_tilt: FastTilt::new(),
            tone_filter,
            tape: super::tape::Tape::new(sr * factor.factor() as f64),
            color: Default::default(),
            drive_pan: Smooth::new(0., 7., sr),
            pan: Smooth::new(0., 7., sr),
            unrestricted: false,
            last_tone_db: 0.0,
            last_tone_hz: 1_000.0,
            fb_svf,
            fb_freq_hz: Smooth::new(1000., 7., sr),
            dc_block: DcBlocker::new(sr),
            dyn_env: 0.0,
            dyn_att: one_pole_coeff(8.0, sr),
            dyn_rel: one_pole_coeff(90.0, sr),
            sag_env: 0.0,
            flux_state: [0.0; 2],
            prev_stage_x: [[0.0; 3]; 2],
            miller_state: [[0.0; 2]; 2],
            smudge: SmudgeDiffuser::new(),
            ring_phase: 0.0,
            breakdown_phase: 0.0,
            breakdown_env: 0.0,
            srr_counter: 0.0,
            srr_hold: [0.0; 2],
            fb_state: [0.0; 2],
            ag_in_sq: 1e-4,
            ag_out_sq: 1e-4,
            ag_gain: 1.0,
            ag_coeff: one_pole_coeff(120.0, sr),
            dry_delay: [[0.0; MAX_OVERSAMPLER_LATENCY]; 2],
            dry_pos: 0,
            coefficients: Default::default(),
            sleeping: false,
            quiet_frames: 0,
            meter: BandMeter::default(),
        }
    }

    pub fn reconfigure_oversampling(&mut self, factor: OversamplingFactor, high_quality: bool) {
        let old_lat = self.oversampler.latency();
        if factor.factor() != self.oversampler.factor().factor() {
            self.tape.retune(self.sample_rate * factor.factor() as f64);
        }
        self.oversampler.reconfigure(factor, high_quality);
        if self.oversampler.latency() != old_lat {
            self.dry_delay = [[0.0; MAX_OVERSAMPLER_LATENCY]; 2];
            self.dry_pos = 0;
        }
    }

    #[must_use]
    pub const fn latency(&self) -> usize {
        self.oversampler.latency()
    }

    #[must_use]
    pub fn meter(&self) -> BandMeter {
        BandMeter {
            auto_gain_db: lin_to_db(self.ag_gain) as f32,
            ..self.meter
        }
    }

    /// What the dynamics add to the band's level now, dB. Worked out when a
    /// panel asks, so playing doesn't pay for it.
    #[must_use]
    pub fn dynamics_db(&self) -> f64 {
        dynamics_lift(self.dynamics_s.current, lin_to_db(self.dyn_env))
    }

    fn clear_wet(&mut self) {
        self.oversampler.reset();
        self.pre_tilt.reset();
        self.tone_filter.reset();
        self.tape.reset();
        self.color.reset();
        self.fb_svf.reset();
        self.dc_block.reset();
        self.dyn_env = 0.0;
        self.sag_env = 0.0;
        self.flux_state = [0.0; 2];
        self.prev_stage_x = [[0.0; 3]; 2];
        self.miller_state = [[0.0; 2]; 2];
        self.smudge.reset();
        self.ring_phase = 0.0;
        self.breakdown_phase = 0.0;
        self.breakdown_env = 0.0;
        self.srr_counter = 0.0;
        self.srr_hold = [0.0; 2];
        self.fb_state = [0.0; 2];
        self.ag_in_sq = 1e-4;
        self.ag_out_sq = 1e-4;
        self.ag_gain = 1.0;
    }
    pub fn reset(&mut self) {
        self.clear_wet();
        self.sleeping = false;
        self.dry_delay = [[0.0; MAX_OVERSAMPLER_LATENCY]; 2];
        self.dry_pos = 0;
        self.quiet_frames = 0;
        self.meter = BandMeter::default();
    }

    /// Snap parameter smoothers to initial values (used right after construction).
    pub fn snap_params(&mut self, p: &BandRuntimeParams) {
        self.fb_freq_hz.snap(p.fb_freq_hz);
        self.pan.snap(p.pan);
        self.drive_pan.snap(p.drive_pan);
        self.drive_s.snap(p.drive.clamp(0.0, 1.0));
        self.dynamics_s.snap(p.dynamics.clamp(-1.0, 1.0));
        self.feedback_s.snap(p.feedback.clamp(0.0, 1.0));
        self.mix_s.snap(p.mix.clamp(0.0, 1.0));
        self.level_s.snap(if p.level_db <= -96. {
            0.
        } else {
            db_to_lin(p.level_db.clamp(-96., 36.))
        });
        self.audible_s.snap(if p.audible { 1.0 } else { 0.0 });
        self.bypass_s.snap(if p.bypass { 0.0 } else { 1.0 });
        self.auto_gain_blend_s.snap(if p.auto_gain { 1.0 } else { 0.0 });
        self.update_filters(p);
    }

    /// Update target parameters and filter designs without allocating.
    pub fn update_targets(&mut self, p: &BandRuntimeParams) {
        self.pan.set_target(p.pan);
        self.drive_pan.set_target(p.drive_pan);
        self.drive_s.set_target(p.drive.clamp(0.0, 1.0));
        self.dynamics_s.set_target(p.dynamics.clamp(-1.0, 1.0));
        self.feedback_s.set_target(p.feedback.clamp(0.0, 1.0));
        self.mix_s.set_target(p.mix.clamp(0.0, 1.0));
        self.level_s.set_target(if p.level_db <= -96. {
            0.
        } else {
            db_to_lin(p.level_db.clamp(-96., 36.))
        });
        self.audible_s.set_target(if p.audible { 1.0 } else { 0.0 });
        self.bypass_s.set_target(if p.bypass { 0.0 } else { 1.0 });
        self.auto_gain_blend_s.set_target(if p.auto_gain { 1.0 } else { 0.0 });
        self.update_filters(p);
    }

    fn update_filters(&mut self, p: &BandRuntimeParams) {
        self.color.configure(p.eq_db, self.sample_rate);
        self.unrestricted = p.unrestricted;
        let drive = p.drive.clamp(0.0, 1.0);
        let pre_db = f64::from(p.style.pre_tilt_db) * drive;
        self.pre_tilt.configure(pre_db, self.sample_rate);

        let tone_db = (p.tone.clamp(-1.0, 1.0) * 9.0) + f64::from(p.style.post_tilt_db) * drive;
        let tone_hz = p.band_center_hz.clamp(60.0, (self.sample_rate * 0.4).max(200.0));
        if (tone_db - self.last_tone_db).abs() > 0.02 || (tone_hz - self.last_tone_hz).abs() / self.last_tone_hz.max(1.0) > 0.02 {
            self.last_tone_db = tone_db;
            self.last_tone_hz = tone_hz;
            let _ = self.tone_filter.configure(
                Filter::Tilt {
                    frequency_hz: tone_hz,
                    gain_db: tone_db,
                    q: FRAC_1_SQRT_2,
                    steepness: Steepness::Order2,
                },
                self.sample_rate,
            );
        }

        self.fb_freq_hz
            .set_target(p.fb_freq_hz.clamp(10.0, (self.sample_rate * 0.44).max(200.0)));
    }

    /// Process one stereo frame of this band.
    #[inline]
    pub fn process_frame(&mut self, input: [f64; 2], style: &'static StyleProfile) -> [f64; 2] {
        let pan = self.pan.next();
        let drive_pan = self.drive_pan.next();
        let drive_base = self.drive_s.next();
        let dynamics = self.dynamics_s.next();
        let feedback = self.feedback_s.next();
        let mix = self.mix_s.next();
        let level_gain = self.level_s.next();
        let audible = self.audible_s.next();
        let active = self.bypass_s.next();
        let ag_blend = self.auto_gain_blend_s.next();

        // 1. Latency-aligned dry signal for band mix & bypass.
        let os_lat = self.oversampler.latency();
        let delayed_dry = if os_lat == 0 {
            input
        } else {
            let read_idx = (self.dry_pos + MAX_OVERSAMPLER_LATENCY - os_lat) % MAX_OVERSAMPLER_LATENCY;
            let d = [self.dry_delay[0][read_idx], self.dry_delay[1][read_idx]];
            self.dry_delay[0][self.dry_pos] = input[0];
            self.dry_delay[1][self.dry_pos] = input[1];
            self.dry_pos += 1;
            if self.dry_pos >= MAX_OVERSAMPLER_LATENCY {
                self.dry_pos = 0;
            }
            d
        };

        // 2. Band level detector for Dynamics & metering.
        let in_level = input[0].abs().max(input[1].abs());
        let env_c = if in_level > self.dyn_env { self.dyn_att } else { self.dyn_rel };
        self.dyn_env += (in_level - self.dyn_env) * env_c;
        // Let delay, filter and nonlinear tails drain before sleeping. A live
        // feedback loop can sustain itself indefinitely without input.
        if in_level < 1e-14 && feedback < 1e-6 {
            self.quiet_frames = self.quiet_frames.saturating_add(1);
        } else {
            self.quiet_frames = 0;
        }
        if active < 1e-6 || audible < 1e-6 || self.quiet_frames > self.sample_rate as usize {
            if !self.sleeping {
                self.clear_wet();
                self.sleeping = true;
            }
            let out = if active < 1e-6 { delayed_dry.map(|x| x * audible) } else { [0.; 2] };
            self.update_meter(input, out, drive_base);
            return out;
        }
        self.sleeping = false;
        let env_db = if dynamics.abs() < 1e-8 { 0. } else { lin_to_db(self.dyn_env) };

        // Dynamics modulates drive relative to -18 dBFS nominal level:
        // positive dynamics = upward (loud hits get harder drive),
        // negative dynamics = downward (loud peaks back off drive / compress).
        let level_rel = ((env_db + 18.0) / 24.0).clamp(-1.0, 1.5);
        let eff_drive = (drive_base + dynamics * level_rel * drive_base * 0.9).clamp(0.0, 1.0);
        // Quiet material is lifted on the positive side and expanded on
        // the negative side. The gain plateaus below the detector floor.
        let dyn_trim = if dynamics.abs() > 1e-5 {
            db_to_lin(dynamics_lift(dynamics, env_db))
        } else {
            1.
        };

        // 3. Pre-tilt emphasis before oversampled nonlinearity.
        let pre = self.pre_tilt.process_frame(input);

        // 4. Oversampled data-driven StyleProfile nonlinearity + zero-comb resonant feedback.
        let os_factor = self.oversampler.factor().factor() as f64;
        let os_sr = self.sample_rate * os_factor;
        let gain_min = f64::from(style.drive_gain_min);
        let gain_max = f64::from(style.drive_gain_max);
        let drives = super::color::balance([eff_drive; 2], drive_pan);
        self.coefficients.follow(style, os_sr);
        let c = &self.coefficients;
        let gain = |d: f64| gain_min + (gain_max - gain_min) * d.powf(1.35);
        let left = gain(drives[0]);
        let centered = drives[0] == drives[1];
        let gains = [left, if centered { left } else { gain(drives[1]) }];
        let compensation = gains.map(|g| c.bias / g.max(1.).sqrt());
        let curves = drives.map(|d| Curve::new(style, d));
        let feedback_limit = if self.unrestricted { 2.5 } else { 1.15 };

        let frequency = self.fb_freq_hz.next();
        if feedback > 1e-5 {
            self.fb_svf.configure(frequency, os_sr);
        }

        let sag_amt = f64::from(style.sag_amount) * eff_drive;
        let (sag_rel, sag_att, hyst_coeff, miller_coeff) = (c.sag_rel, c.sag_att, c.hyst, c.miller);
        let hyst = f64::from(style.hysteresis) * eff_drive;
        let ring_hz = f64::from(style.ring_mod_hz) * (1.0 + 2.2 * eff_drive);
        let ring_inc = ring_hz / os_sr;
        let ring_mix = f64::from(style.ring_mod_mix) * eff_drive;
        let smudge_amt = f64::from(style.smudge_amount) * eff_drive;
        let smudge_fb = f64::from(style.smudge_feedback) * eff_drive;
        let brk_amt = f64::from(style.breakdown_amount) * eff_drive;
        let brk_inc = (14.0 + 95.0 * eff_drive) / os_sr;

        let do_crush = style.bit_depth_min < 23.5 && eff_drive > 0.01;
        let crush_levels = if do_crush {
            let bits = 24.0 + (f64::from(style.bit_depth_min) - 24.0) * eff_drive;
            libm::pow(2.0, bits.clamp(1.5, 24.0) - 1.0)
        } else {
            1.0
        };
        let do_srr = style.sr_div_max > 1.05 && eff_drive > 0.01;
        // Scale SRR period by oversampling factor so the audible decimation rate
        // matches the base sample rate regardless of oversampling factor.
        let srr_period = if do_srr {
            (1.0 + (f64::from(style.sr_div_max) - 1.0) * eff_drive) * os_factor
        } else {
            1.0
        };

        // Borrow split so closure can mutate analog/FX states cleanly.
        let sag_env = &mut self.sag_env;
        let flux_state = &mut self.flux_state;
        let prev_stage_x = &mut self.prev_stage_x;
        let miller_state = &mut self.miller_state;
        let smudge = &mut self.smudge;
        let fb_svf = &mut self.fb_svf;
        let fb_state = &mut self.fb_state;
        let ring_phase = &mut self.ring_phase;
        let breakdown_phase = &mut self.breakdown_phase;
        let breakdown_env = &mut self.breakdown_env;
        let srr_counter = &mut self.srr_counter;
        let srr_hold = &mut self.srr_hold;

        let tape = &mut self.tape;
        let punch = style.id == "punch_tape";
        let shaped = self.oversampler.process_frame(pre, |frame| {
            // Optional sample-rate reduction (sample & hold).
            let mut x = if do_srr {
                *srr_counter += 1.0;
                if *srr_counter >= srr_period {
                    *srr_counter -= srr_period;
                    *srr_hold = frame;
                }
                *srr_hold
            } else {
                frame
            };

            // Frequency-tuned resonant feedback inside oversampled loop (1-sample delay).
            if feedback > 1e-5 {
                let fb_gain = feedback * feedback_limit;
                let bp0 = fb_svf.process(0, fb_state[0]);
                let bp1 = fb_svf.process(1, fb_state[1]);
                x[0] += libm::tanh(bp0 * fb_gain);
                x[1] += libm::tanh(bp1 * fb_gain);
            }

            if punch {
                let y = tape.process(x, drives);
                *fb_state = y.map(|v| v.clamp(-4., 4.));
                return y;
            }

            // Optional Smudge dispersive allpass smear before nonlinear core.
            if smudge_amt > 1e-5 {
                x[0] = smudge.process(0, x[0], smudge_amt, smudge_fb);
                x[1] = smudge.process(1, x[1], smudge_amt, smudge_fb);
            }

            // Supply sag envelope (stereo-linked).
            let peak = x[0].abs().max(x[1].abs());
            let sc = if peak > *sag_env { sag_att } else { sag_rel };
            *sag_env += (peak - *sag_env) * sc;
            let sag_gain = 1.0 / (1.0 + sag_amt * 1.4 * (*sag_env));
            let sag_droop = sag_amt * 0.25 * (*sag_env);

            // Optional Breakdown voltage-starved sputter modulation.
            let brk_gate = if brk_amt > 1e-5 {
                *breakdown_phase += brk_inc;
                if *breakdown_phase >= 1.0 {
                    *breakdown_phase -= 1.0;
                }
                *breakdown_env += (peak - *breakdown_env) * sag_att;
                let sputter = libm::sin(*breakdown_phase * TAU * (1.0 + 3.0 * (*breakdown_env)));
                let starve_thresh = brk_amt * 0.14 * (0.5 + 0.5 * sputter);
                if peak < starve_thresh {
                    0.15
                } else {
                    1.0 + 0.45 * brk_amt * sputter
                }
            } else {
                1.0
            };

            // Optional Destroy ring-modulation carrier.
            let ring_val = if ring_mix > 1e-5 {
                *ring_phase += ring_inc;
                if *ring_phase >= 1.0 {
                    *ring_phase -= 1.0;
                }
                libm::sin(*ring_phase * TAU)
            } else {
                0.0
            };

            let stages = style.stages.clamp(1, 3) as usize;
            let mut y = [0.0; 2];
            let reference = curves[0].reference(sag_droop);

            let mut driven = wide::f64x2::from(x) * wide::f64x2::from(gains) * (sag_gain * brk_gate);
            if hyst > 1e-5 {
                let flux = wide::f64x2::from(*flux_state);
                let next = flux + (flux_target(driven * 0.85) - flux) * hyst_coeff;
                *flux_state = next.to_array();
                driven += next * (hyst * 0.55);
            }
            let driven = driven.to_array();
            for ch in 0..2 {
                let eff_drive = drives[ch];
                let offset = if centered || ch == 0 {
                    reference
                } else {
                    curves[1].reference(sag_droop)
                };
                let mut v = driven[ch];

                // Multi-stage asymmetric/symmetric waveshaper core with 1st-order ADAA
                // and inter-stage Miller capacitance lowpass.
                for st in 0..stages {
                    if st > 0 {
                        let m = &mut miller_state[ch][st - 1];
                        *m += (v - *m) * miller_coeff;
                        v = *m;
                    }
                    let stage_gain = if st == 0 { 1.0 } else { 1.35 };
                    v = curves[ch].stage(v * stage_gain + sag_droop, &mut prev_stage_x[ch][st]) - offset;
                }

                // Wavefolding.
                if style.fold_amount > 0.0 {
                    v = eval_fold(v, f64::from(style.fold_amount), f64::from(style.fold_sharpness), eff_drive);
                }

                // Half / Full rectification.
                if style.rectify_amount > 0.0 {
                    v = eval_rectify(v, f64::from(style.rectify_amount), f64::from(style.rectify_full), eff_drive);
                }

                // Bit quantization.
                if do_crush {
                    v = libm::round(v * crush_levels) / crush_levels;
                }

                // Destructive ring-modulator FX blend.
                if ring_mix > 1e-5 {
                    let rm = libm::tanh(v * (1.0 + 1.5 * eff_drive)) * ring_val;
                    v = v + (rm - v) * ring_mix;
                }

                fb_state[ch] = (v * compensation[ch]).clamp(-4.0, 4.0);
                y[ch] = v;
            }
            y
        });

        // 5. DC block & nominal drive compensation.
        let dc_clean = if punch {
            shaped
        } else {
            [
                self.dc_block.process(0, shaped[0]) * compensation[0],
                self.dc_block.process(1, shaped[1]) * compensation[1],
            ]
        };

        // 6. Post-shaper Tone filter (eq-dsp Tilt).
        let mut wet = if self.last_tone_db.abs() > 0.02 {
            self.tone_filter.process_frame(dc_clean)
        } else {
            dc_clean
        };
        wet = self.color.process(wet);
        wet[0] *= dyn_trim;
        wet[1] *= dyn_trim;

        // 8. Loudness-compensated Auto-Gain (RMS ratio tracker, frozen during silence).
        let in_sq = 0.5 * (delayed_dry[0] * delayed_dry[0] + delayed_dry[1] * delayed_dry[1]);
        let out_sq = 0.5 * (wet[0] * wet[0] + wet[1] * wet[1]);
        self.ag_in_sq += (in_sq - self.ag_in_sq) * self.ag_coeff;
        self.ag_out_sq += (out_sq - self.ag_out_sq) * self.ag_coeff;
        // Only adapt when input is above -55 dBFS (~3.16e-6 power).
        let target_ag = if self.ag_in_sq > 3.2e-6 && self.ag_out_sq > 1e-9 {
            libm::sqrt(self.ag_in_sq / self.ag_out_sq).clamp(0.125, 8.0)
        } else {
            self.ag_gain
        };
        self.ag_gain += (target_ag - self.ag_gain) * self.ag_coeff;
        let applied_ag = 1.0 + (self.ag_gain - 1.0) * ag_blend;
        wet[0] *= applied_ag;
        wet[1] *= applied_ag;

        // 9. Phase-coherent dry/wet mix, bypass crossfade, level, and solo/mute gain.
        let eff_mix = mix * active;
        let mixed = [
            delayed_dry[0] + (wet[0] - delayed_dry[0]) * eff_mix,
            delayed_dry[1] + (wet[1] - delayed_dry[1]) * eff_mix,
        ];
        let total_gain = (1. + (level_gain - 1.) * active) * audible;
        let out = super::color::balance([mixed[0] * total_gain, mixed[1] * total_gain], pan * active);

        self.update_meter(delayed_dry, out, eff_drive);
        out
    }

    #[inline]
    fn update_meter(&mut self, inp: [f64; 2], out: [f64; 2], eff_drive: f64) {
        let in_p = inp[0].abs().max(inp[1].abs()) as f32;
        let out_p = out[0].abs().max(out[1].abs()) as f32;
        let decay = 0.996_f32;
        self.meter.input_peak = (self.meter.input_peak * decay).max(in_p);
        self.meter.output_peak = (self.meter.output_peak * decay).max(out_p);
        self.meter.input_rms = self.ag_in_sq.max(0.).sqrt() as f32;
        self.meter.output_rms = ((out[0] * out[0] + out[1] * out[1]) * 0.5).sqrt() as f32;
        self.meter.effective_drive = eff_drive as f32;
    }
}
