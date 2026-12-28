//! Composable mono compressor components. Levels are dBFS; reduction is positive
//! dB for attenuation and negative dB for upward boost.

use dsp_core::num;

use crate::comp::Glide;
use crate::comp::styles::{PeakResponse, StyleCurveBehavior};

/// A detector owns the history needed to turn audio into a level.
pub trait LevelDetector {
    fn land(&mut self, _sample: f64) {}
    fn level_db(&mut self, sample: f64) -> f64;
    /// [`Self::level_db`], or `None` when the level is surely under
    /// `quiet` (a linear amplitude): the detector's history moves the
    /// same either way, and a quiet level needs no `log10`.
    fn level_db_unless_under(&mut self, sample: f64, quiet: f64) -> Option<f64> {
        let _ = quiet;
        Some(self.level_db(sample))
    }
    fn reset(&mut self);
}

/// A memoryless relationship between input level and requested gain reduction
/// (positive dB attenuates, negative dB boosts).
pub trait GainComputer {
    fn reduction_db(&self, level_db: f64) -> f64;
    /// A level (dB) at and under which the reduction is exactly zero, if
    /// the law has one: a threshold.
    fn quiet_db(&self) -> Option<f64> {
        None
    }
}

/// A gain element's response to requested attenuation/boost, in dB.
pub trait Envelope {
    fn land(&mut self, _target_db: f64) {}
    /// Optional per-sample level observation (dBFS) for program-dependent
    /// auto-release and crest-factor tracking.
    fn observe_level_db(&mut self, _level_db: f64) {}
    fn reduction_db(&mut self, target_db: f64) -> f64;
    fn reset(&mut self);
}

/// A coloration stage; each channel owns its own instance.
pub trait Coloration {
    fn process(&mut self, sample: f64) -> f64;
    fn reset(&mut self);
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Transparent;
impl Coloration for Transparent {
    fn process(&mut self, sample: f64) -> f64 {
        sample
    }
    fn reset(&mut self) {}
}

/// Peak follower with instantaneous rise and exponential decay.
#[derive(Debug, Clone)]
pub struct PeakDetector {
    coefficient: f64,
    peak: f64,
}
impl PeakDetector {
    /// Caller supplies a finite positive rate and decay time.
    #[must_use]
    pub fn new(sample_rate: f64, decay_ms: f64) -> Self {
        Self {
            coefficient: (-1.0 / (decay_ms * 0.001 * sample_rate).max(1.0)).exp(),
            peak: 0.0,
        }
    }
}
impl PeakDetector {
    fn follow(&mut self, sample: f64) -> f64 {
        let rectified = sample.abs();
        self.peak = if rectified > self.peak {
            rectified
        } else {
            (self.peak - rectified).mul_add(self.coefficient, rectified)
        };
        self.peak.max(1e-9)
    }
}
impl LevelDetector for PeakDetector {
    fn level_db(&mut self, sample: f64) -> f64 {
        20.0 * self.follow(sample).log10()
    }
    fn level_db_unless_under(&mut self, sample: f64, quiet: f64) -> Option<f64> {
        let peak = self.follow(sample);
        (peak >= quiet).then(|| 20.0 * peak.log10())
    }
    fn reset(&mut self) {
        self.peak = 0.0;
    }
}

/// A peak in linear amplitude with a variable rate of decay. Coefficients
/// are computed at control changes, so the sample loop only multiplies.
#[derive(Debug, Clone, Default)]
struct PeakBallistics {
    fall: f64,
    max_fall: f64,
    acceleration: f64,
    smoothing: f64,
    smoothed_peak: f64,
}

impl PeakBallistics {
    fn configure(&mut self, shape: PeakResponse, sr: f64, attack_ms: f64, release_ms: f64) {
        let samples_per_ms = sr * 0.001;
        let release = release_ms.max(1.0);
        let (duration, decay_db, ramp, attack) = match shape {
            PeakResponse::Exponential => {
                *self = Self::default();
                return;
            }
            PeakResponse::Accelerating => (0.8 * release + 19.0, 21.5, 0.36, 0.34 * attack_ms),
            PeakResponse::LinearDb => (release, 40.0, 0.0, 0.0),
        };
        let samples = duration * samples_per_ms;
        self.max_fall = 1.0 - db_gain(-decay_db / samples);
        self.acceleration = 1.0 - (-1.0 / (samples * ramp).max(0.01)).exp();
        self.smoothing = (-1.0 / (samples_per_ms * attack).max(0.01)).exp();
    }

    fn advance(&mut self, input: f64, peak: &mut f64) -> f64 {
        self.fall += self.acceleration * (self.max_fall - self.fall);
        *peak *= 1.0 - self.fall;
        if input >= *peak {
            *peak = input;
            self.fall = 0.0;
        }
        self.smoothed_peak = self.smoothing.mul_add(self.smoothed_peak - *peak, *peak);
        self.smoothed_peak
    }
}

/// Unified peak/RMS blend detector shared across all Pro-C 3 styles.
///
/// `rms_mix = 0.0` is pure peak detection; `rms_mix = 1.0` is exponential RMS
/// detection over `rms_window_ms`; intermediate values linearly blend the two
/// in linear amplitude before converting to dBFS.
#[derive(Debug, Clone)]
pub struct PeakRmsDetector {
    sample_rate: f64,
    rms_window_ms: f64,
    peak_decay_ms: f64,
    ballistics: PeakBallistics,
    pub rms_mix: f64,
    pub(crate) suppress_silent_boost: bool,
    silent_samples: usize,
    rms_coeff: f64,
    peak_coeff: f64,
    peak: f64,
    rms_power: f64,
}

impl PeakRmsDetector {
    #[must_use]
    pub fn new(sample_rate: f64, rms_window_ms: f64, peak_decay_ms: f64, rms_mix: f64) -> Self {
        let mut detector = Self {
            sample_rate: sample_rate.max(1.0),
            rms_window_ms: rms_window_ms.max(0.5),
            peak_decay_ms: peak_decay_ms.max(0.0),
            ballistics: PeakBallistics::default(),
            rms_mix: rms_mix.clamp(0.0, 1.0),
            suppress_silent_boost: false,
            silent_samples: 0,
            rms_coeff: 0.0,
            peak_coeff: 0.0,
            peak: 0.0,
            rms_power: 0.0,
        };
        detector.recompute_coefficients();
        detector
    }

    pub fn configure(&mut self, sample_rate: f64, rms_window_ms: f64, peak_decay_ms: f64, rms_mix: f64) {
        let sr = sample_rate.max(1.0);
        let win = rms_window_ms.max(0.5);
        let decay = peak_decay_ms.max(0.0);
        let changed =
            (self.sample_rate - sr).abs() > 1e-6 || (self.rms_window_ms - win).abs() > 1e-6 || (self.peak_decay_ms - decay).abs() > 1e-6;
        self.sample_rate = sr;
        self.rms_window_ms = win;
        self.peak_decay_ms = decay;
        self.rms_mix = rms_mix.clamp(0.0, 1.0);
        if changed {
            self.recompute_coefficients();
        }
    }

    pub(crate) fn set_peak_response(&mut self, shape: PeakResponse, attack_ms: f64, release_ms: f64) {
        self.ballistics.configure(shape, self.sample_rate, attack_ms, release_ms);
    }

    fn recompute_coefficients(&mut self) {
        let rms_samples = (self.sample_rate * self.rms_window_ms * 0.001).max(1.0);
        self.rms_coeff = (-1.0 / rms_samples).exp();
        self.peak_coeff = if self.peak_decay_ms <= 1e-6 {
            0.0
        } else {
            (-1.0 / (self.sample_rate * self.peak_decay_ms * 0.001).max(1.0)).exp()
        };
    }

    #[inline]
    fn track_amplitude(&mut self, sample: f64) -> f64 {
        let abs = sample.abs();
        let peak = if self.ballistics.max_fall > 0.0 {
            self.ballistics.advance(abs, &mut self.peak)
        } else {
            self.peak = if self.peak_coeff == 0.0 || abs >= self.peak {
                abs
            } else {
                (self.peak - abs).mul_add(self.peak_coeff, abs)
            };
            self.peak
        };
        let power = abs * abs;
        self.rms_power = self.rms_coeff.mul_add(self.rms_power, (1.0 - self.rms_coeff) * power);
        let mix = self.rms_mix;
        if mix <= 1e-9 {
            peak
        } else if mix >= 1.0 - 1e-9 {
            self.rms_power.sqrt()
        } else {
            let rms = self.rms_power.sqrt();
            peak.mul_add(1.0 - mix, rms * mix)
        }
    }
}

impl LevelDetector for PeakRmsDetector {
    fn land(&mut self, sample: f64) {
        self.peak = sample.abs();
        self.ballistics.smoothed_peak = self.peak;
        self.rms_power = sample * sample;
    }

    #[inline]
    fn level_db(&mut self, sample: f64) -> f64 {
        let amp = self.track_amplitude(sample);
        if amp <= 1e-6 { -120.0 } else { (20.0 * amp.log10()).max(-120.0) }
    }

    #[inline]
    fn level_db_unless_under(&mut self, sample: f64, quiet: f64) -> Option<f64> {
        let amp = self.track_amplitude(sample);
        // RMS memory can take hundreds of milliseconds to drain. Stop
        // requesting upward gain after 5 ms of silence at the detector input,
        // without treating individual zero crossings as gaps.
        if self.suppress_silent_boost {
            self.silent_samples = if sample.abs() < 1e-5 {
                self.silent_samples.saturating_add(1)
            } else {
                0
            };
            if self.silent_samples as f64 >= self.sample_rate * 0.005 {
                return None;
            }
        }
        if amp < quiet {
            None
        } else if amp <= 1e-6 {
            Some(-120.0)
        } else {
            Some((20.0 * amp.log10()).max(-120.0))
        }
    }

    fn reset(&mut self) {
        self.peak = 0.0;
        self.rms_power = 0.0;
        self.silent_samples = 0;
        self.ballistics.fall = 0.0;
        self.ballistics.smoothed_peak = 0.0;
    }
}

/// Hard-knee downward compression. Use a different gain computer for a measured law.
#[derive(Debug, Clone, Copy)]
pub struct HardKnee {
    pub threshold_db: f64,
    pub ratio: f64,
}
impl GainComputer for HardKnee {
    fn reduction_db(&self, level_db: f64) -> f64 {
        (level_db - self.threshold_db).max(0.0) * (1.0 - self.ratio.recip())
    }
    fn quiet_db(&self) -> Option<f64> {
        Some(self.threshold_db)
    }
}

/// Dynamics transfer curve mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DynamicsMode {
    /// Downward compression: attenuates signals above threshold.
    #[default]
    DownwardComp = 0,
    /// Upward compression: boosts signals below threshold.
    UpwardComp = 1,
    /// Downward expansion: attenuates signals below threshold.
    DownwardExp = 2,
    /// Upward expansion: boosts signals above threshold.
    UpwardExp = 3,
}

impl DynamicsMode {
    pub const ALL: [Self; 4] = [Self::DownwardComp, Self::UpwardComp, Self::DownwardExp, Self::UpwardExp];

    #[must_use]
    pub const fn from_id(id: i32) -> Self {
        match id {
            1 => Self::UpwardComp,
            2 => Self::DownwardExp,
            3 => Self::UpwardExp,
            _ => Self::DownwardComp,
        }
    }

    #[must_use]
    pub const fn id(self) -> i32 {
        match self {
            Self::DownwardComp => 0,
            Self::UpwardComp => 1,
            Self::DownwardExp => 2,
            Self::UpwardExp => 3,
        }
    }
}

/// Unified Pro-C 3 gain computer supporting all 4 dynamics modes, adjustable
/// soft knee, ratio up to infinity, range limiting, style curve behaviors
/// (`Standard`, `Upward`, `DualTtm`), and optional auxiliary expander/upward
/// stages for legacy profiles and presets.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DynamicsCurve {
    pub mode: DynamicsMode,
    pub curve_behavior: StyleCurveBehavior,
    pub threshold_db: f64,
    /// Compression/expansion ratio (`>= 1.0`, may be `f64::INFINITY`).
    pub ratio: f64,
    /// Effective knee width in dB (`>= 0.0`).
    pub knee_db: f64,
    /// Maximum attenuation or boost magnitude in dB (`>= 0.0`).
    pub range_db: f64,
    /// Optional auxiliary downward expander threshold/ratio (idle when ratio <= 1.0).
    pub aux_expander_threshold_db: f64,
    pub aux_expander_ratio: f64,
    /// Optional auxiliary upward compressor threshold/ratio (idle when ratio <= 1.0).
    pub aux_upward_threshold_db: f64,
    pub aux_upward_ratio: f64,
}

impl Default for DynamicsCurve {
    fn default() -> Self {
        Self {
            mode: DynamicsMode::DownwardComp,
            curve_behavior: StyleCurveBehavior::Standard,
            threshold_db: -20.0,
            ratio: 4.0,
            knee_db: 6.0,
            range_db: 60.0,
            aux_expander_threshold_db: -80.0,
            aux_expander_ratio: 1.0,
            aux_upward_threshold_db: -60.0,
            aux_upward_ratio: 1.0,
        }
    }
}

impl DynamicsCurve {
    pub(crate) fn lifts_quiet_audio(&self) -> bool {
        self.mode == DynamicsMode::UpwardComp
            || (self.mode == DynamicsMode::DownwardComp && self.curve_behavior != StyleCurveBehavior::Standard)
    }

    /// Exact analytical reduction (positive = attenuate, negative = boost) in dB
    /// for a single [`DynamicsMode`] with threshold, ratio (including `∞`),
    /// quadratic soft knee width, and range limit.
    #[must_use]
    pub fn evaluate_mode_reduction_db(
        mode: DynamicsMode,
        level_db: f64,
        threshold_db: f64,
        ratio: f64,
        knee_db: f64,
        range_db: f64,
    ) -> f64 {
        let ratio = ratio.max(1.0);
        let knee = knee_db.max(0.0);
        let half_knee = knee * 0.5;
        let range = range_db.max(0.0);

        match mode {
            DynamicsMode::DownwardComp => {
                let slope = if ratio.is_infinite() { 1.0 } else { 1.0 - ratio.recip() };
                let over = level_db - threshold_db;
                let red = if over <= -half_knee {
                    0.0
                } else if knee <= 1e-12 || over >= half_knee {
                    over.max(0.0) * slope
                } else {
                    (over + half_knee).powi(2) * slope / (2.0 * knee)
                };
                red.min(range)
            }
            DynamicsMode::UpwardComp => {
                let slope = if ratio.is_infinite() { 1.0 } else { 1.0 - ratio.recip() };
                let below = threshold_db - level_db;
                let boost = if below <= -half_knee {
                    0.0
                } else if knee <= 1e-12 || below >= half_knee {
                    below.max(0.0) * slope
                } else {
                    (below + half_knee).powi(2) * slope / (2.0 * knee)
                };
                -boost.min(range)
            }
            DynamicsMode::DownwardExp => {
                let below = threshold_db - level_db;
                let red = if below <= -half_knee {
                    0.0
                } else if ratio.is_infinite() {
                    if knee <= 1e-12 {
                        if below > 0.0 { range } else { 0.0 }
                    } else if below >= half_knee {
                        range
                    } else {
                        ((below + half_knee) / knee) * range
                    }
                } else {
                    let slope = ratio - 1.0;
                    if knee <= 1e-12 || below >= half_knee {
                        below.max(0.0) * slope
                    } else {
                        (below + half_knee).powi(2) * slope / (2.0 * knee)
                    }
                };
                red.min(range)
            }
            DynamicsMode::UpwardExp => {
                let over = level_db - threshold_db;
                let boost = if over <= -half_knee {
                    0.0
                } else if ratio.is_infinite() {
                    if knee <= 1e-12 {
                        if over > 0.0 { range } else { 0.0 }
                    } else if over >= half_knee {
                        range
                    } else {
                        ((over + half_knee) / knee) * range
                    }
                } else {
                    let slope = ratio - 1.0;
                    if knee <= 1e-12 || over >= half_knee {
                        over.max(0.0) * slope
                    } else {
                        (over + half_knee).powi(2) * slope / (2.0 * knee)
                    }
                };
                -boost.min(range)
            }
        }
    }

    /// Output level (dBFS) for a steady input level (dBFS), excluding makeup.
    #[must_use]
    pub fn static_output_db(&self, input_db: f64) -> f64 {
        input_db - self.reduction_db(input_db)
    }

    /// Pro-C-style analytical auto-gain estimate (dB) from the current static
    /// transfer curve across nominal program operating levels (`-18`, `-12`,
    /// `-6` dBFS), bounded to `[-24, +24]` dB.
    #[must_use]
    pub fn auto_gain_db(&self) -> f64 {
        let weighted = 0.50 * self.reduction_db(-18.0) + 0.35 * self.reduction_db(-12.0) + 0.15 * self.reduction_db(-6.0);
        weighted.clamp(-24.0, 24.0)
    }
}

impl DynamicsCurve {
    /// Low and middle bands ease into downward compression. The treble
    /// starts earlier and uses the full ratio. All bands share the lower
    /// knee so a quiet high harmonic still gets lifted. The display shows
    /// the middle band's curve.
    pub(crate) fn band_reduction_db(&self, level_db: f64, band: usize) -> f64 {
        let ratio = self.ratio.max(1.0);
        let down_ratio = if band == 2 {
            ratio
        } else if ratio < 2.0 {
            (1.0 - 0.25 * (ratio - 1.0)).recip()
        } else {
            ratio / 1.5
        };
        let down = Self::evaluate_mode_reduction_db(
            DynamicsMode::DownwardComp,
            level_db,
            self.threshold_db + [1.8, 4.0, -0.8][band],
            down_ratio,
            self.knee_db,
            self.range_db,
        );
        let up = Self::evaluate_mode_reduction_db(
            DynamicsMode::UpwardComp,
            level_db,
            self.threshold_db - 5.8,
            ratio,
            self.knee_db,
            f64::INFINITY,
        );
        self.with_auxiliary_gain(level_db, down + (0.46 * up).max(-0.6 * self.range_db))
    }

    fn with_auxiliary_gain(&self, level_db: f64, mut total: f64) -> f64 {
        // Auxiliary downward expander (used by legacy profiles/presets; zero cost when ratio <= 1.0).
        if self.aux_expander_ratio > 1.0001 && level_db < self.aux_expander_threshold_db {
            let below = self.aux_expander_threshold_db - level_db;
            total += (below * (self.aux_expander_ratio - 1.0)).min(self.range_db.max(120.0));
        }

        // Auxiliary upward compressor (used by legacy profiles/presets; zero cost when ratio <= 1.0).
        if self.aux_upward_ratio > 1.0001 && level_db < self.aux_upward_threshold_db {
            let below = self.aux_upward_threshold_db - level_db;
            total -= (below * (1.0 - self.aux_upward_ratio.recip())).min(36.0);
        }

        total
    }
}

impl GainComputer for DynamicsCurve {
    fn reduction_db(&self, level_db: f64) -> f64 {
        let total = match (self.mode, self.curve_behavior) {
            (DynamicsMode::DownwardComp, StyleCurveBehavior::Upward) => {
                // Leave headroom around the threshold before lifting detail.
                Self::evaluate_mode_reduction_db(
                    DynamicsMode::UpwardComp,
                    level_db,
                    self.threshold_db - 3.0,
                    self.ratio,
                    self.knee_db,
                    self.range_db,
                )
            }
            (DynamicsMode::DownwardComp, StyleCurveBehavior::DualTtm) => {
                return self.band_reduction_db(level_db, 1);
            }
            (mode, _) => Self::evaluate_mode_reduction_db(mode, level_db, self.threshold_db, self.ratio, self.knee_db, self.range_db),
        };

        self.with_auxiliary_gain(level_db, total)
    }

    fn quiet_db(&self) -> Option<f64> {
        if self.aux_expander_ratio > 1.0001 || self.aux_upward_ratio > 1.0001 {
            return None;
        }
        match (self.mode, self.curve_behavior) {
            (DynamicsMode::DownwardComp, StyleCurveBehavior::Standard) | (DynamicsMode::UpwardExp, _) => {
                Some(self.threshold_db - self.knee_db.max(0.0) * 0.5)
            }
            // A silent detector must not store a range-sized boost for the
            // first note after a rest. Expansion still closes below this floor.
            (DynamicsMode::UpwardComp, _) | (DynamicsMode::DownwardComp, _) => Some(-100.0),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct AttackRelease {
    attack: f64,
    release: f64,
    reduction: f64,
}
impl AttackRelease {
    #[must_use]
    pub fn new(sample_rate: f64, attack_ms: f64, release_ms: f64) -> Self {
        let coefficient = |ms: f64| {
            if ms == 0.0 { 0.0 } else { (-1000.0 / (ms * sample_rate)).exp() }
        };
        Self {
            attack: coefficient(attack_ms),
            release: coefficient(release_ms),
            reduction: 0.0,
        }
    }
}
impl AttackRelease {
    pub(crate) const fn apply_coefficients(&mut self, prepared: &Self) {
        self.attack = prepared.attack;
        self.release = prepared.release;
    }
}
impl Envelope for AttackRelease {
    fn land(&mut self, target_db: f64) {
        self.reduction = target_db;
    }
    fn reduction_db(&mut self, target_db: f64) -> f64 {
        let coefficient = if target_db > self.reduction { self.attack } else { self.release };
        self.reduction = coefficient.mul_add(self.reduction, (1.0 - coefficient) * target_db);
        self.reduction
    }
    fn reset(&mut self) {
        self.reduction = 0.0;
    }
}
impl Envelope for crate::comp::opto::OptoCell {
    fn land(&mut self, target_db: f64) {
        Self::land(self, target_db);
    }
    fn reduction_db(&mut self, target_db: f64) -> f64 {
        self.process(target_db)
    }
    fn reset(&mut self) {
        Self::reset(self);
    }
}

/// A second follower of the fast gain cell, in dB. A short transient
/// barely charges it. A sustained key leaves a longer recovery floor.
#[derive(Debug, Clone, Copy)]
struct SustainedReduction {
    charge: f64,
    decay: f64,
    db: f64,
}

impl SustainedReduction {
    fn follow(&mut self, fast: f64) -> f64 {
        let weight = if fast > self.db { self.charge } else { self.decay };
        self.db += weight * (fast - self.db);
        fast.max(self.db)
    }
}

/// Unified Pro-C 3 envelope component with attack, hold, release,
/// program-dependent auto-release (crest-factor & modulation depth), style
/// scaling, and optional optical two-stage release tail.
///
/// Upward compression removes boost on attack and restores it on release.
/// Expansion instead attacks as the magnitude of the gain change increases.
#[derive(Debug, Clone)]
pub struct AdaptiveEnvelope {
    sample_rate: f64,
    attack_ms: f64,
    release_ms: f64,
    hold_samples: usize,
    auto_release: bool,
    inertia: f64,
    inertia_decay: f64,
    auto_transient_mult: f64,
    auto_sustained_mult: f64,
    opto_release_blend: f64,
    depth_release_scale: f64,

    // Cached coefficients for the nominal manual time constants.
    base_attack_coeff: f64,
    base_release_coeff: f64,
    slow_tail_coeff: f64,
    sustained: Option<SustainedReduction>,
    crest_coeff: f64,

    // The fast pole and optical memory evolve independently.
    pub(crate) attack_on_rising_level: bool,
    reduction_db: f64,
    slow_tail_db: f64,
    hold_remaining: usize,
    crest_peak_power: f64,
    crest_rms_power: f64,
    transient_amount: f64,
    adaptive_attack_ms: f64,
    adaptive_release_ms: f64,
}

impl AdaptiveEnvelope {
    #[must_use]
    pub fn new(sample_rate: f64, attack_ms: f64, release_ms: f64) -> Self {
        let mut env = Self {
            sample_rate: sample_rate.max(1.0),
            attack_ms: attack_ms.max(0.0),
            release_ms: release_ms.max(0.0),
            hold_samples: 0,
            auto_release: false,
            inertia: 0.0,
            inertia_decay: 0.0,
            auto_transient_mult: 0.65,
            auto_sustained_mult: 1.45,
            opto_release_blend: 0.0,
            depth_release_scale: 0.0,
            base_attack_coeff: 0.0,
            base_release_coeff: 0.0,
            slow_tail_coeff: 0.0,
            sustained: None,
            crest_coeff: 0.0,
            reduction_db: 0.0,
            attack_on_rising_level: false,
            slow_tail_db: 0.0,
            hold_remaining: 0,
            crest_peak_power: 0.0,
            crest_rms_power: 0.0,
            transient_amount: 0.0,
            adaptive_attack_ms: attack_ms.max(0.005),
            adaptive_release_ms: release_ms.max(1.0),
        };
        env.recompute_coefficients();
        env
    }

    #[allow(clippy::too_many_arguments)]
    pub fn configure(
        &mut self,
        sample_rate: f64,
        attack_ms: f64,
        release_ms: f64,
        hold_ms: f64,
        auto_release: bool,
        inertia: f64,
        inertia_decay: f64,
        auto_transient_mult: f64,
        auto_sustained_mult: f64,
        opto_release_blend: f64,
        depth_release_scale: f64,
    ) {
        let sr = sample_rate.max(1.0);
        let atk = attack_ms.max(0.0);
        let rel = release_ms.max(0.0);
        let coeffs_dirty =
            (self.sample_rate - sr).abs() > 1e-6 || (self.attack_ms - atk).abs() > 1e-9 || (self.release_ms - rel).abs() > 1e-9;

        self.sample_rate = sr;
        self.attack_ms = atk;
        self.release_ms = rel;
        self.hold_samples = num::f64_to_index((hold_ms.max(0.0) * sr * 0.001).round());
        self.auto_release = auto_release;
        self.inertia = inertia.clamp(0.0, 1.0);
        self.inertia_decay = inertia_decay.clamp(0.0, 0.999);
        self.auto_transient_mult = auto_transient_mult.clamp(0.1, 4.0);
        self.auto_sustained_mult = auto_sustained_mult.clamp(0.25, 6.0);
        self.opto_release_blend = opto_release_blend.clamp(0.0, 1.0);
        self.depth_release_scale = depth_release_scale.clamp(0.0, 1.0);
        if coeffs_dirty {
            self.adaptive_attack_ms = atk.max(0.005);
            self.adaptive_release_ms = rel.max(1.0);
            self.recompute_coefficients();
        }
    }

    pub(super) fn use_sustained_recovery(&mut self, enabled: bool) {
        // A full low-frequency burst takes several fast time constants
        // to build up. Preserve the follower through parameter changes.
        self.sustained = enabled.then(|| SustainedReduction {
            charge: 1.0 - self.coeff_ms(self.release_ms * 6.0),
            decay: 1.0 - self.coeff_ms(self.release_ms * (10.0 / 3.0)),
            db: self.sustained.map_or(0.0, |tail| tail.db),
        });
    }

    fn blended_reduction(&mut self) -> f64 {
        if let Some(tail) = &mut self.sustained {
            return tail.follow(self.reduction_db);
        }
        let weight = self.opto_release_blend * 0.35;
        weight.mul_add(self.slow_tail_db - self.reduction_db, self.reduction_db)
    }

    fn recompute_coefficients(&mut self) {
        let coeff = |ms: f64, sr: f64| {
            if ms <= 0.0 { 0.0 } else { (-1000.0 / (ms * sr)).exp() }
        };
        self.base_attack_coeff = coeff(self.attack_ms, self.sample_rate);
        self.base_release_coeff = coeff(self.release_ms, self.sample_rate);
        // Secondary optical tail runs ~5x slower than nominal release.
        self.slow_tail_coeff = coeff((self.release_ms * 5.0).max(150.0), self.sample_rate);
        self.crest_coeff = (-1.0 / (self.sample_rate * 0.2)).exp();
    }

    #[inline]
    fn coeff_ms(&self, ms: f64) -> f64 {
        if ms <= 0.0 {
            0.0
        } else {
            (-1000.0 / (ms * self.sample_rate)).exp()
        }
    }

    #[must_use]
    pub const fn attack_coeff(&self) -> f64 {
        self.base_attack_coeff
    }

    #[must_use]
    pub const fn release_coeff(&self) -> f64 {
        self.base_release_coeff
    }
}

impl Envelope for AdaptiveEnvelope {
    fn land(&mut self, target_db: f64) {
        self.reduction_db = target_db;
        self.slow_tail_db = target_db;
        if let Some(tail) = &mut self.sustained {
            tail.db = target_db;
        }
    }

    #[inline]
    fn observe_level_db(&mut self, level_db: f64) {
        if !self.auto_release && self.inertia <= 1e-6 {
            return;
        }
        let amp = db_gain(level_db).clamp(0.0, 16.0);
        let power = amp * amp;
        let c = self.crest_coeff;
        self.crest_peak_power = power.max(c.mul_add(self.crest_peak_power, (1.0 - c) * power));
        self.crest_rms_power = c.mul_add(self.crest_rms_power, (1.0 - c) * power);
        let crest = (self.crest_peak_power / self.crest_rms_power.max(1e-12)).clamp(1.0, 64.0);
        let transient = ((crest.sqrt() - 1.0) / 7.0).clamp(0.0, 1.0);
        self.transient_amount = transient;

        let inertia_amt = self.inertia;
        if inertia_amt > 1e-6 {
            let target_atk = self.attack_ms * (inertia_amt * 0.85).mul_add(-transient, 1.0).clamp(0.05, 2.0);
            let rel_shape = (1.0 + inertia_amt * 1.5f64.mul_add(transient, -0.4)).clamp(0.25, 4.0);
            let target_rel = self.release_ms * rel_shape;
            let sm = self.inertia_decay;
            self.adaptive_attack_ms = sm.mul_add(self.adaptive_attack_ms, (1.0 - sm) * target_atk);
            self.adaptive_release_ms = sm.mul_add(self.adaptive_release_ms, (1.0 - sm) * target_rel);
        }
    }

    #[inline]
    fn reduction_db(&mut self, target_db: f64) -> f64 {
        let current = self.reduction_db;
        let abs_current = current.abs();
        let is_attack = if self.attack_on_rising_level {
            target_db > current
        } else {
            target_db.abs() > abs_current && (target_db * current >= 0.0 || abs_current < 1e-12)
        };
        if is_attack {
            self.hold_remaining = self.hold_samples;
        } else if self.hold_remaining > 0 {
            self.hold_remaining -= 1;
            return self.blended_reduction();
        }

        let coeff = if is_attack {
            if self.inertia > 1e-6 {
                self.coeff_ms(self.adaptive_attack_ms)
            } else {
                self.base_attack_coeff
            }
        } else if self.auto_release || self.inertia > 1e-6 || self.depth_release_scale > 1e-6 {
            let base_rel = if self.inertia > 1e-6 {
                self.adaptive_release_ms
            } else {
                self.release_ms
            };
            let auto_mult = if self.auto_release {
                let t = self.transient_amount;
                self.auto_sustained_mult.mul_add(1.0 - t, self.auto_transient_mult * t)
            } else {
                1.0
            };
            // Deeper reduction releases faster initially (classic analog/opto/pumping feel).
            let depth_factor = if self.depth_release_scale > 1e-6 {
                let norm_depth = (abs_current / 24.0).clamp(0.0, 1.0);
                (1.0 - self.depth_release_scale * 0.65 * norm_depth).clamp(0.25, 1.0)
            } else {
                1.0
            };
            self.coeff_ms((base_rel * auto_mult * depth_factor).max(0.5))
        } else {
            self.base_release_coeff
        };

        self.reduction_db = coeff.mul_add(current, (1.0 - coeff) * target_db);
        // Mixing the slow tail back into the fast pole each sample would
        // eventually make even a tiny optical blend dominate the release.
        let slow_coeff = if is_attack { coeff } else { self.slow_tail_coeff };
        self.slow_tail_db = slow_coeff.mul_add(self.slow_tail_db, (1.0 - slow_coeff) * target_db);
        self.blended_reduction()
    }

    fn reset(&mut self) {
        self.reduction_db = 0.0;
        self.slow_tail_db = 0.0;
        if let Some(tail) = &mut self.sustained {
            tail.db = 0.0;
        }
        self.hold_remaining = 0;
        self.crest_peak_power = 0.0;
        self.crest_rms_power = 0.0;
        self.transient_amount = 0.0;
        self.adaptive_attack_ms = self.attack_ms.max(0.005);
        self.adaptive_release_ms = self.release_ms.max(1.0);
    }
}

/// Waveshaper character mode for [`CharacterStage`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CharacterMode {
    #[default]
    Tape = 0,
    Tube = 1,
    Trans = 2,
    Bright = 3,
    Cubic = 4,
    Clip = 5,
    Asym = 6,
}

impl CharacterMode {
    pub const ALL: [Self; 7] = [
        Self::Tape,
        Self::Tube,
        Self::Trans,
        Self::Bright,
        Self::Cubic,
        Self::Clip,
        Self::Asym,
    ];

    #[must_use]
    pub const fn from_id(id: i32) -> Self {
        match id {
            1 => Self::Tube,
            2 => Self::Trans,
            3 => Self::Bright,
            4 => Self::Cubic,
            5 => Self::Clip,
            6 => Self::Asym,
            _ => Self::Tape,
        }
    }

    #[must_use]
    pub const fn id(self) -> i32 {
        match self {
            Self::Tape => 0,
            Self::Tube => 1,
            Self::Trans => 2,
            Self::Bright => 3,
            Self::Cubic => 4,
            Self::Clip => 5,
            Self::Asym => 6,
        }
    }
}

/// First-order ADAA coloration stage (7 character modes + optional soft ceiling).
#[derive(Debug, Clone)]
pub struct CharacterStage {
    sample_rate: f64,
    pub mode: CharacterMode,
    pub drive: f64,
    pub ceiling: f64,
    smoothed_drive: f64,
    smoothed_ceiling: f64,
    param_coeff: f64,
    bright_coeff: f64,
    previous_input: f64,
    bright_lowpass: f64,
}

impl CharacterStage {
    #[must_use]
    pub fn new(sample_rate: f64) -> Self {
        let mut stage = Self {
            sample_rate: sample_rate.max(1.0),
            mode: CharacterMode::Tape,
            drive: 0.0,
            ceiling: 0.0,
            smoothed_drive: 0.0,
            smoothed_ceiling: 0.0,
            param_coeff: 0.0,
            bright_coeff: 0.0,
            previous_input: 0.0,
            bright_lowpass: 0.0,
        };
        stage.recompute_coefficients();
        stage
    }

    pub fn configure(&mut self, sample_rate: f64, mode: CharacterMode, drive: f64, ceiling: f64) {
        let sr = sample_rate.max(1.0);
        if (self.sample_rate - sr).abs() > 1e-6 {
            self.sample_rate = sr;
            self.recompute_coefficients();
        }
        self.mode = mode;
        self.drive = drive.clamp(0.0, 1.0);
        self.ceiling = ceiling.clamp(0.0, 1.0);
    }

    /// Snap smoothed state immediately to targets (used on reset / construction).
    pub fn snap(&mut self) {
        self.smoothed_drive = self.drive;
        self.smoothed_ceiling = self.ceiling;
    }

    fn recompute_coefficients(&mut self) {
        let samples = (self.sample_rate * 0.01).max(1.0);
        self.param_coeff = 1.0 - (-1.0 / samples).exp();
        self.bright_coeff = 1.0 - (-2.0 * core::f64::consts::PI * 8_000.0 / self.sample_rate).exp();
    }

    #[inline]
    fn smooth(current: f64, target: f64, coeff: f64) -> f64 {
        if (current - target).abs() <= 1e-12 {
            target
        } else {
            (target - current).mul_add(coeff, current)
        }
    }

    #[inline]
    fn smooth_ceiling(current: f64, target: f64, coeff: f64) -> f64 {
        if target <= 1e-6 {
            0.0
        } else if current <= 1e-6 {
            target
        } else {
            Self::smooth(current, target, coeff)
        }
    }

    #[inline]
    fn transfer_raw(x: f64, mode: CharacterMode) -> f64 {
        match mode {
            CharacterMode::Tube => x.atan(),
            CharacterMode::Trans => x / (1.0 + x.abs()),
            CharacterMode::Cubic => cubic_drive_raw(x),
            CharacterMode::Clip => x.clamp(-1.0, 1.0),
            CharacterMode::Asym if x < 0.0 => 0.75 * x.tanh(),
            CharacterMode::Tape | CharacterMode::Bright | CharacterMode::Asym => x.tanh(),
        }
    }

    #[inline]
    fn antiderivative(sample: f64, pre_gain: f64, normalization: f64, mode: CharacterMode) -> f64 {
        let x = sample * pre_gain;
        let integral = match mode {
            CharacterMode::Tube => x.mul_add(x.atan(), -(0.5 * (x * x).ln_1p())),
            CharacterMode::Trans if x >= 0.0 => x - x.ln_1p(),
            CharacterMode::Trans => -x - (1.0 - x).ln(),
            CharacterMode::Cubic => cubic_drive_antiderivative_raw(x),
            CharacterMode::Clip => hard_clip_antiderivative_raw(x),
            CharacterMode::Asym if x < 0.0 => 0.75 * stable_log_cosh(x),
            CharacterMode::Tape | CharacterMode::Bright | CharacterMode::Asym => stable_log_cosh(x),
        };
        integral / (pre_gain * normalization)
    }

    #[inline]
    fn apply_adaa(sample: f64, previous: f64, pre_gain: f64, mode: CharacterMode) -> f64 {
        let normalization = Self::transfer_raw(pre_gain, mode).abs().max(1e-9);
        let delta = sample - previous;
        if delta.abs() <= 1e-8 {
            Self::transfer_raw(sample * pre_gain, mode) / normalization
        } else {
            (Self::antiderivative(sample, pre_gain, normalization, mode) - Self::antiderivative(previous, pre_gain, normalization, mode))
                / delta
        }
    }
}

impl Coloration for CharacterStage {
    #[inline]
    fn process(&mut self, sample: f64) -> f64 {
        self.smoothed_drive = Self::smooth(self.smoothed_drive, self.drive, self.param_coeff);
        self.smoothed_ceiling = Self::smooth_ceiling(self.smoothed_ceiling, self.ceiling, self.param_coeff);

        let mut out = if self.smoothed_drive <= 1e-6 {
            self.previous_input = sample;
            sample
        } else {
            let pre_gain = 1.0 + self.smoothed_drive * 11.0;
            if self.mode == CharacterMode::Bright {
                self.bright_lowpass += (sample - self.bright_lowpass) * self.bright_coeff;
                let low = self.bright_lowpass;
                let high = sample - low;
                let prev = self.previous_input;
                self.previous_input = high;
                low + Self::apply_adaa(high, prev, pre_gain, CharacterMode::Tape)
            } else {
                let prev = self.previous_input;
                self.previous_input = sample;
                Self::apply_adaa(sample, prev, pre_gain, self.mode)
            }
        };

        if self.smoothed_ceiling > 1e-6 {
            out = (out / self.smoothed_ceiling).tanh() * self.smoothed_ceiling;
        }
        out
    }

    fn reset(&mut self) {
        self.previous_input = 0.0;
        self.bright_lowpass = 0.0;
        self.snap();
    }
}

#[inline]
fn stable_log_cosh(x: f64) -> f64 {
    let abs_x = x.abs();
    abs_x + (-2.0 * abs_x).exp().ln_1p() - core::f64::consts::LN_2
}

#[inline]
fn cubic_drive_raw(x: f64) -> f64 {
    if x <= -1.5 {
        -1.0
    } else if x >= 1.5 {
        1.0
    } else {
        x - (4.0 / 27.0) * x * x * x
    }
}

#[inline]
fn cubic_drive_antiderivative_raw(x: f64) -> f64 {
    const EDGE_VALUE: f64 = 0.5 * 1.5 * 1.5 - (1.0 / 27.0) * 1.5 * 1.5 * 1.5 * 1.5;
    if x <= -1.5 {
        EDGE_VALUE - (x + 1.5)
    } else if x >= 1.5 {
        EDGE_VALUE + (x - 1.5)
    } else {
        let x2 = x * x;
        0.5 * x2 - (1.0 / 27.0) * x2 * x2
    }
}

#[inline]
fn hard_clip_antiderivative_raw(x: f64) -> f64 {
    if x <= -1.0 {
        -x - 0.5
    } else if x >= 1.0 {
        x - 0.5
    } else {
        0.5 * x * x
    }
}

/// Feed-forward compressor topology with independently replaceable components.
/// A model with feedback or a different stage order can implement its own topology.
#[derive(Debug, Clone)]
pub struct Compressor<D, G, E, C = Transparent> {
    landing: u8,
    landing_peak: f64,
    pub detector: D,
    pub gain_computer: G,
    pub envelope: E,
    pub coloration: C,
    /// How much of the gain comes before the colour: all of it, unless the
    /// colour is placed first.
    gain_first: Glide,
    pub makeup_db: f64,
    reduction_db: f64,
    /// The gain computer's quiet level, and the linear amplitude surely
    /// under it (`NEG_INFINITY`: none), worked out when it moves.
    quiet: (f64, f64),
}

/// How far under a quiet level, relatively, an amplitude must be to skip
/// its `log10`: a billionth (9e-9 dB), a million times the error of a
/// `log10` and a `powf`, so a skipped level is one whose reduction would
/// have been exactly zero.
const QUIET_MARGIN: f64 = 1.0 - 1e-9;

impl<D: LevelDetector, G: GainComputer, E: Envelope, C: Coloration> Compressor<D, G, E, C> {
    pub const fn new(detector: D, gain_computer: G, envelope: E, coloration: C) -> Self {
        Self {
            landing: 0,
            landing_peak: 0.,
            detector,
            gain_computer,
            envelope,
            coloration,
            gain_first: Glide::resting_at(1.0),
            makeup_db: 0.0,
            reduction_db: 0.0,
            quiet: (f64::NAN, f64::NEG_INFINITY),
        }
    }
    /// Colour the input before the gain cell instead of its output. The
    /// gain moves over to the other side of the colour, so nothing jumps.
    pub fn place_colour(&mut self, first: bool, rate: f64) {
        self.gain_first.aim(if first { 0.0 } else { 1.0 }, rate);
    }
    /// The colour is where it was placed at once.
    pub fn snap_colour(&mut self) {
        self.gain_first.snap();
    }
    pub fn process(&mut self, input: f64) -> f64 {
        self.process_with_sidechain(input, input)
    }
    #[inline]
    fn update_quiet(&mut self) {
        let quiet_db = self.gain_computer.quiet_db().unwrap_or(f64::NAN);
        if quiet_db.to_bits() != self.quiet.0.to_bits() {
            let linear = if quiet_db.is_nan() {
                f64::NEG_INFINITY
            } else {
                10.0f64.powf(quiet_db / 20.0) * QUIET_MARGIN
            };
            self.quiet = (quiet_db, linear);
        }
    }
    pub(super) fn land(&mut self) {
        // A seek can land at a zero crossing. Follow rising peaks for
        // the first 32 keyed samples, independent of callback size.
        self.landing = 32;
        self.landing_peak = 0.;
    }

    pub fn process_with_sidechain(&mut self, input: f64, sidechain: f64) -> f64 {
        // Use the key after sidechain filtering and channel linking.
        let landing = self.landing > 0 && sidechain.abs() > self.landing_peak;
        self.landing = self.landing.saturating_sub(1);
        if landing {
            self.landing_peak = sidechain.abs();
            self.detector.land(sidechain);
        }
        self.update_quiet();
        // Under the threshold the law asks for nothing: what it would
        // have said, without the `log10`.
        let target = match self.detector.level_db_unless_under(sidechain, self.quiet.1) {
            Some(level) => {
                self.envelope.observe_level_db(level);
                self.gain_computer.reduction_db(level)
            }
            None => 0.0,
        };
        if landing {
            self.envelope.land(target);
        }
        self.reduction_db = self.envelope.reduction_db(target);
        let gain_db = self.makeup_db - self.reduction_db;
        let (before, after) = if self.gain_first.rests_at(1.0) {
            (db_gain(gain_db), 1.0)
        } else {
            self.gains_apart(gain_db)
        };
        self.coloration.process(input * before) * after
    }
    /// The gain before the colour and the one after it, with the colour
    /// first or on its way.
    #[cold]
    #[inline(never)]
    fn gains_apart(&mut self, gain_db: f64) -> (f64, f64) {
        if self.gain_first.rests_at(0.0) {
            return (1.0, db_gain(gain_db));
        }
        let before = self.gain_first.step();
        (db_gain(gain_db * before), db_gain(gain_db * (1.0 - before)))
    }
    pub const fn gain_reduction_db(&self) -> f64 {
        self.reduction_db
    }
    pub fn reset(&mut self) {
        self.landing = 0;
        self.detector.reset();
        self.envelope.reset();
        self.coloration.reset();
        self.reduction_db = 0.0;
    }
}

/// dB to linear gain: `10^(db/20)` as `exp(db · ln 10 / 20)`, twice as fast
/// as `powf` and within an ulp or two of it; 0 dB is exactly unity.
#[inline]
pub(crate) fn db_gain(db: f64) -> f64 {
    if db == 0.0 {
        1.0
    } else {
        (db * (core::f64::consts::LN_10 / 20.0)).exp()
    }
}

impl Compressor<PeakRmsDetector, DynamicsCurve, AdaptiveEnvelope, CharacterStage> {
    /// Share the level and gain law when both channels hear the same
    /// key. A detector with memory must also have identical history.
    /// The envelopes and colour stages always run independently.
    #[inline]
    pub(super) fn linked_level(left: &mut Self, right: &mut Self, input: [f64; 2], key: f64) -> Option<([f64; 2], [f64; 2])> {
        let (a, b) = (&left.detector, &right.detector);
        if left.landing > 0
            || right.landing > 0
            || a.ballistics.max_fall > 0.
            || b.ballistics.max_fall > 0.
            || a.suppress_silent_boost
            || b.suppress_silent_boost
            || !left.gain_first.rests_at(1.)
            || !right.gain_first.rests_at(1.)
            || a.peak_coeff != b.peak_coeff
            || a.rms_mix != b.rms_mix
            || (a.peak_coeff != 0. && a.peak.to_bits() != b.peak.to_bits())
            || (a.rms_mix > 1e-9 && (a.rms_coeff != b.rms_coeff || a.rms_power.to_bits() != b.rms_power.to_bits()))
        {
            return None;
        }
        // Both curves are configured together by the stereo model.
        debug_assert_eq!(left.gain_computer, right.gain_computer);
        left.update_quiet();
        right.detector.track_amplitude(key);
        let target = if let Some(level) = left.detector.level_db_unless_under(key, left.quiet.1) {
            left.envelope.observe_level_db(level);
            right.envelope.observe_level_db(level);
            left.gain_computer.reduction_db(level)
        } else {
            0.
        };
        left.reduction_db = left.envelope.reduction_db(target);
        right.reduction_db = right.envelope.reduction_db(target);
        let a = left.makeup_db - left.reduction_db;
        let b = right.makeup_db - right.reduction_db;
        let gain = db_gain(a);
        let other = if a == b { gain } else { db_gain(b) };
        Some((
            [left.coloration.process(input[0] * gain), right.coloration.process(input[1] * other)],
            [left.reduction_db, right.reduction_db],
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn generic(threshold_db: f64) -> Compressor<PeakDetector, HardKnee, AttackRelease> {
        Compressor::new(
            PeakDetector::new(48_000.0, 2.0),
            HardKnee { threshold_db, ratio: 4.0 },
            AttackRelease::new(48_000.0, 10.0, 100.0),
            Transparent,
        )
    }

    /// The compressor as it was: every level in dB, the gain by `powf`.
    fn as_it_was(c: &mut Compressor<PeakDetector, HardKnee, AttackRelease>, x: f64) -> f64 {
        let target = c.gain_computer.reduction_db(c.detector.level_db(x));
        c.reduction_db = c.envelope.reduction_db(target);
        x * 10.0f64.powf((c.makeup_db - c.reduction_db) / 20.0)
    }

    /// Skipping the quiet levels' `log10` and taking the gain by `exp`
    /// changes nothing a listener or a meter could find: the reduction
    /// bit for bit, the audio within 1e-15 of it, over hits, decays and
    /// silence, a threshold move and make-up.
    #[test]
    fn the_quiet_shortcut_compresses_as_it_did() {
        let (mut ours, mut theirs) = (generic(-24.0), generic(-24.0));
        let mut seed = 0x2545_f491_u32;
        for i in 0..96_000_u32 {
            if i == 48_000 {
                for c in [&mut ours, &mut theirs] {
                    c.gain_computer.threshold_db = -12.0;
                    c.makeup_db = 3.0;
                }
            }
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let noise = f64::from(seed) / f64::from(u32::MAX) * 2.0 - 1.0;
            let env = if i % 12_000 < 3_000 {
                (-f64::from(i % 12_000) / 600.0).exp()
            } else {
                0.0
            };
            let x = noise * env;
            let (a, b) = (ours.process(x), as_it_was(&mut theirs, x));
            assert_eq!(ours.reduction_db.to_bits(), theirs.reduction_db.to_bits(), "sample {i}");
            assert!((a - b).abs() <= 1e-15 * b.abs().max(1e-300), "sample {i}: {a} vs {b}");
        }
    }
}
