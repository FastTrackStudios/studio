//! Unified typed controls, preparation, and bounded stereo processing for
//! every compressor model (`Generic`, `La2aGray`, and `ProC`).
//!
//! Every model runs on the shared [`crate::comp::components::Compressor`]
//! component pipeline (`LevelDetector`, `GainComputer`, `Envelope`,
//! `Coloration`). All dynamic storage (lookahead delay ring up to 20 ms and
//! oversampling scratch buffers up to 8x) is allocated once at prepare /
//! processor-construction time; parameter changes (`apply`), `reset`, and
//! `process_*` allocate nothing.

mod bands;
mod batch;
pub use batch::CleanLane;
mod key;
mod levels;

pub(super) use key::KeyPath;
pub use levels::{Glide, Pan, Parallel, balance};
use levels::{KeyTap, ParallelMix, Program};

use ::comp::{CompressionStyle, MAX_LOOKAHEAD_MS, SC_EQ_BANDS};
use dsp_core::audio::biquad::{Biquad as EqBiquad, FilterType as EqFilterType};
use dsp_core::num;

use crate::comp::biquad::{design_highpass_biquad, design_lowpass_biquad};
use crate::comp::components::{
    AdaptiveEnvelope, AttackRelease, CharacterMode, CharacterStage, Compressor, DynamicsCurve, DynamicsMode, GainComputer as _, HardKnee,
    LevelDetector as _, PeakDetector, PeakRmsDetector, Transparent, db_gain,
};
use crate::comp::oversample::{OversampleFactor, StereoOversampler};
use crate::comp::styles::{StyleSpec, style_spec};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    InvalidSampleRate,
    InvalidBlockSize,
    InvalidControls,
    ChannelLengthMismatch,
    BlockTooLarge,
    IncompatiblePreparation,
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::InvalidSampleRate => "sample rate must be finite and positive",
            Self::InvalidBlockSize => "maximum block size must be nonzero",
            Self::InvalidControls => "model controls are outside their supported range",
            Self::ChannelLengthMismatch => "stereo channels must have equal lengths",
            Self::IncompatiblePreparation => "model or processing specification changed",
            Self::BlockTooLarge => "block exceeds prepared capacity",
        })
    }
}

impl core::error::Error for Error {}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProcessSpec {
    sample_rate: f64,
    max_block_size: usize,
}

impl ProcessSpec {
    /// Validate and construct a processing specification.
    ///
    /// # Errors
    /// Returns an error if sample rate is non-positive/non-finite or block size is zero.
    pub fn new(sample_rate: f64, max_block_size: usize) -> Result<Self, Error> {
        if !sample_rate.is_finite() || sample_rate <= 0.0 {
            return Err(Error::InvalidSampleRate);
        }
        if max_block_size == 0 {
            return Err(Error::InvalidBlockSize);
        }
        Ok(Self {
            sample_rate,
            max_block_size,
        })
    }

    #[must_use]
    pub const fn sample_rate(self) -> f64 {
        self.sample_rate
    }

    #[must_use]
    pub const fn max_block_size(self) -> usize {
        self.max_block_size
    }
}

/// Stereo link detection mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum StereoLinkMode {
    /// Standard stereo link (`0%` = independent channels, `100%` = linked peak).
    #[default]
    Stereo = 0,
    /// Compress Mid only (Side passes through uncompressed).
    MidOnly = 1,
    /// Compress Side only (Mid passes through uncompressed).
    SideOnly = 2,
}

impl StereoLinkMode {
    #[must_use]
    pub const fn from_id(id: i32) -> Self {
        match id {
            1 => Self::MidOnly,
            2 => Self::SideOnly,
            _ => Self::Stereo,
        }
    }

    #[must_use]
    pub const fn id(self) -> i32 {
        match self {
            Self::Stereo => 0,
            Self::MidOnly => 1,
            Self::SideOnly => 2,
        }
    }
}

/// Sidechain detector input source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SidechainSource {
    /// Detect from the main input signal.
    #[default]
    Internal = 0,
    /// Detect from the external sidechain key input.
    External = 1,
}

impl SidechainSource {
    #[must_use]
    pub const fn from_id(id: i32) -> Self {
        match id {
            1 => Self::External,
            _ => Self::Internal,
        }
    }

    #[must_use]
    pub const fn id(self) -> i32 {
        match self {
            Self::Internal => 0,
            Self::External => 1,
        }
    }
}

/// One sidechain EQ band shaping the detector key signal before rectification.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SidechainBand {
    /// `0` = Bell, `1` = Low Shelf, `2` = High Shelf, `3` = Low Cut, `4` = High Cut.
    pub shape: u32,
    pub freq_hz: f64,
    /// Gain in dB (ignored by Low Cut and High Cut).
    pub gain_db: f64,
    pub q: f64,
    /// Off: not heard, everything else kept.
    pub on: bool,
    /// A cut's slope, by its place in [`::comp::SC_SLOPES`] (`0` = 12 dB/oct).
    pub slope: u32,
}

impl Default for SidechainBand {
    fn default() -> Self {
        Self {
            shape: 0,
            freq_hz: 1000.0,
            gain_db: 0.0,
            q: 0.707,
            on: true,
            slope: 0,
        }
    }
}

impl SidechainBand {
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.on
            && match self.shape {
                3 => self.freq_hz > 21.0,
                4 => self.freq_hz < 19_500.0,
                _ => self.gain_db.abs() > 0.01,
            }
    }
}

/// Metering snapshot captured from the most recent processed block/frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeterSnapshot {
    /// Input peak level per channel (dBFS, floored at `-120.0`).
    pub input_db: [f64; 2],
    /// Output peak level per channel (dBFS, floored at `-120.0`).
    pub output_db: [f64; 2],
    /// Current gain reduction per channel (positive dB = attenuation, negative = boost).
    pub reduction_db: [f64; 2],
}

impl Default for MeterSnapshot {
    fn default() -> Self {
        Self {
            input_db: [-120.0; 2],
            output_db: [-120.0; 2],
            reduction_db: [0.0; 2],
        }
    }
}

impl MeterSnapshot {
    /// This and `other` as one block's: the louder levels, the larger gain
    /// change.
    pub fn raise(&mut self, other: &Self) {
        for ch in 0..2 {
            self.input_db[ch] = self.input_db[ch].max(other.input_db[ch]);
            self.output_db[ch] = self.output_db[ch].max(other.output_db[ch]);
            if other.reduction_db[ch].abs() >= self.reduction_db[ch].abs() {
                self.reduction_db[ch] = other.reduction_db[ch];
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GenericControls {
    pub threshold_db: f64,
    pub ratio: f64,
    pub attack_ms: f64,
    pub release_ms: f64,
    pub makeup_db: f64,
}

impl Default for GenericControls {
    fn default() -> Self {
        Self {
            threshold_db: -18.0,
            ratio: 4.0,
            attack_ms: 10.0,
            release_ms: 100.0,
            makeup_db: 0.0,
        }
    }
}

/// Native normalized panel positions for the measured Gray model, in Compress mode.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct La2aControls {
    pub peak_reduction: f64,
    pub gain: f64,
}

impl Default for La2aControls {
    fn default() -> Self {
        Self {
            peak_reduction: 0.232,
            gain: 0.286,
        }
    }
}

/// Full FabFilter Pro-C 3 parity control surface driving the shared components.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProCControls {
    pub style: CompressionStyle,
    pub mode: DynamicsMode,
    pub threshold_db: f64,
    /// Compression/expansion ratio (`1.0..=1000.0` or `f64::INFINITY`).
    pub ratio: f64,
    pub knee_db: f64,
    pub range_db: f64,
    pub attack_ms: f64,
    pub release_ms: f64,
    pub hold_ms: f64,
    pub auto_release: bool,
    pub inertia: f64,
    pub inertia_decay: f64,
    pub input_gain_db: f64,
    pub output_gain_db: f64,
    pub auto_makeup: bool,
    pub rms_mix: f64,
    pub feedback: f64,
    pub drive: f64,
    pub character_mode: CharacterMode,
    pub ceiling: f64,
    pub lookahead_ms: f64,
    pub stereo_link_mode: StereoLinkMode,
    pub ms_mode: bool,
    pub sc_source: SidechainSource,
    pub sc_audition: bool,
    /// Sidechain high-pass cutoff Hz (`<= 20.0` bypasses).
    pub sidechain_hp_hz: f64,
    /// Sidechain low-pass cutoff Hz (`<= 20.0` or `>= 19_950.0` bypasses).
    pub sidechain_lp_hz: f64,
    pub sc_eq: [SidechainBand; SC_EQ_BANDS],
    pub oversampling: OversampleFactor,
    pub ducking: bool,
    /// Auxiliary downward expander stage (idle when `aux_expander_ratio <= 1.0`).
    pub aux_expander_threshold_db: f64,
    pub aux_expander_ratio: f64,
    /// Auxiliary upward compression stage (idle when `aux_upward_ratio <= 1.0`).
    pub aux_upward_threshold_db: f64,
    pub aux_upward_ratio: f64,
    /// The threshold follows the program: it lies as far from the program's
    /// own long-term level as [`threshold_db`](Self::threshold_db) lies from
    /// [`levels::PROGRAM_DB`].
    pub auto_threshold: bool,
    /// Gain on the detector's key, before its EQ.
    pub sc_level_db: f64,
    /// Drive before the gain cell instead of after it.
    pub drive_first: bool,
}

impl Default for ProCControls {
    fn default() -> Self {
        Self {
            style: CompressionStyle::Clean,
            mode: DynamicsMode::DownwardComp,
            threshold_db: -20.0,
            ratio: 4.0,
            knee_db: 6.0,
            range_db: 60.0,
            attack_ms: 3.0,
            release_ms: 100.0,
            hold_ms: 0.0,
            auto_release: false,
            inertia: 0.0,
            inertia_decay: 0.0,
            input_gain_db: 0.0,
            output_gain_db: 0.0,
            auto_makeup: false,
            rms_mix: 0.0,
            feedback: 0.0,
            drive: 0.0,
            character_mode: CharacterMode::Tape,
            ceiling: 0.0,
            lookahead_ms: 0.0,
            stereo_link_mode: StereoLinkMode::Stereo,
            ms_mode: false,
            sc_source: SidechainSource::Internal,
            sc_audition: false,
            sidechain_hp_hz: 20.0,
            sidechain_lp_hz: 20.0,
            sc_eq: core::array::from_fn(|i| SidechainBand {
                freq_hz: ::comp::SC_DEFAULT_FREQS[i],
                ..SidechainBand::default()
            }),
            oversampling: OversampleFactor::Off,
            ducking: false,
            aux_expander_threshold_db: -80.0,
            aux_expander_ratio: 1.0,
            aux_upward_threshold_db: -60.0,
            aux_upward_ratio: 1.0,
            auto_threshold: false,
            sc_level_db: 0.0,
            drive_first: false,
        }
    }
}

impl ProCControls {
    fn uses_three_bands(&self) -> bool {
        !self.ducking
            && self.mode == DynamicsMode::DownwardComp
            && style_spec(self.style).curve_behavior == super::styles::StyleCurveBehavior::DualTtm
    }

    // The crossover sum is the parallel reference. Fade out the entire
    // crossover at the dry endpoint to retain an exact unfiltered bypass.
    fn outer_mix(&self, mix: f64) -> f64 {
        if self.uses_three_bands() { (mix * 100.0).min(1.0) } else { mix }
    }

    /// Effective [`DynamicsCurve`] resulting from these controls and their
    /// style's data-driven [`StyleSpec`].
    #[must_use]
    pub fn effective_curve(&self) -> DynamicsCurve {
        let spec = style_spec(self.style);
        let mode = if self.ducking { DynamicsMode::DownwardComp } else { self.mode };
        let behavior = if self.ducking {
            crate::comp::styles::StyleCurveBehavior::Standard
        } else {
            spec.curve_behavior
        };
        // Classic limits the excursion into the knee before the ratio is
        // applied. The feedback cell reaches about 92% of that excursion.
        // Keep the displayed curve, makeup estimate and audio in agreement.
        let mut range_db = self.range_db.clamp(0.0, 120.0);
        if self.style == CompressionStyle::Classic && !self.ducking && mode == DynamicsMode::DownwardComp {
            range_db *= 0.92 * (1.0 - self.ratio.max(1.0).recip());
        }
        DynamicsCurve {
            mode,
            curve_behavior: behavior,
            threshold_db: self.threshold_db,
            ratio: self.ratio.max(1.0),
            knee_db: (self.knee_db + spec.knee_offset_db).clamp(0.0, 72.0),
            range_db,
            aux_expander_threshold_db: self.aux_expander_threshold_db,
            aux_expander_ratio: self.aux_expander_ratio,
            aux_upward_threshold_db: self.aux_upward_threshold_db,
            aux_upward_ratio: self.aux_upward_ratio,
        }
    }
}

#[allow(clippy::large_enum_variant)] // Model is Copy so prepare() stays allocation-free.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Model {
    Generic(GenericControls),
    La2aGray(La2aControls),
    ProC(ProCControls),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompressorConfig {
    pub model: Model,
    /// `0.0` uses independent detectors, `1.0` feeds the stereo peak to both detectors.
    pub stereo_link: f64,
    /// Linear wet fraction in `0.0..=2.0`: past 1 the difference the
    /// compressor makes is made that much larger.
    pub mix: f64,
    /// How much further the mix goes, a share of itself in `0.0..=1.0`.
    pub mix_over: f64,
    /// Where the wet signal sits, and a dry one beside it.
    pub parallel: Parallel,
}

impl CompressorConfig {
    #[must_use]
    pub const fn new(model: Model) -> Self {
        Self {
            model,
            stereo_link: 1.0,
            mix: 1.0,
            mix_over: 0.0,
            parallel: Parallel::NONE,
        }
    }

    /// The wet share altogether.
    fn share(&self) -> f64 {
        self.mix * (1.0 + self.mix_over)
    }

    /// Gain on the detector's key, dB.
    fn key_level_db(&self) -> f64 {
        match self.model {
            Model::ProC(c) => c.sc_level_db,
            Model::Generic(_) | Model::La2aGray(_) => 0.0,
        }
    }

    /// Validate and prepare controls for bounded stereo processing at `spec`.
    ///
    /// # Errors
    /// Returns [`Error::InvalidControls`] if any control is out of range or non-finite.
    pub fn prepare(self, spec: ProcessSpec) -> Result<PreparedCompressor, Error> {
        let range = |x: f64, lo: f64, hi: f64| x.is_finite() && (lo..=hi).contains(&x);
        let ratio_ok = |r: f64| (r.is_finite() && (1.0..=1000.0).contains(&r)) || (r.is_infinite() && r.is_sign_positive());
        let valid = range(self.stereo_link, 0.0, 1.0)
            && range(self.mix, 0.0, 2.0)
            && range(self.mix_over, 0.0, 1.0)
            && self.parallel.is_valid()
            && match self.model {
                Model::Generic(c) => {
                    range(c.threshold_db, -120.0, 24.0)
                        && ratio_ok(c.ratio)
                        && range(c.attack_ms, 0.0, 10_000.0)
                        && range(c.release_ms, 0.0, 60_000.0)
                        && range(c.makeup_db, -120.0, 40.0)
                }
                Model::La2aGray(c) => range(c.peak_reduction, 0.0, 1.0) && range(c.gain, 0.0, 1.0),
                Model::ProC(c) => {
                    range(c.threshold_db, -120.0, 24.0)
                        && ratio_ok(c.ratio)
                        && range(c.knee_db, 0.0, 72.0)
                        && range(c.range_db, 0.0, 120.0)
                        && range(c.attack_ms, 0.0, 60_000.0)
                        && range(c.release_ms, 0.0, 60_000.0)
                        && range(c.hold_ms, 0.0, 60_000.0)
                        && range(c.inertia, 0.0, 1.0)
                        && range(c.inertia_decay, 0.0, 0.999)
                        && range(c.input_gain_db, -60.0, 60.0)
                        && range(c.sc_level_db, -60.0, 60.0)
                        && range(c.output_gain_db, -60.0, 60.0)
                        && range(c.rms_mix, 0.0, 1.0)
                        && range(c.feedback, 0.0, 1.0)
                        && range(c.drive, 0.0, 1.0)
                        && range(c.ceiling, 0.0, 1.0)
                        && range(c.lookahead_ms, 0.0, MAX_LOOKAHEAD_MS)
                        && range(c.sidechain_hp_hz, 0.0, 20_000.0)
                        && range(c.sidechain_lp_hz, 0.0, 20_000.0)
                        && range(c.aux_expander_threshold_db, -120.0, 24.0)
                        && ratio_ok(c.aux_expander_ratio)
                        && range(c.aux_upward_threshold_db, -120.0, 24.0)
                        && ratio_ok(c.aux_upward_ratio)
                        && c.sc_eq
                            .iter()
                            .all(|b| range(b.freq_hz, 10.0, 24_000.0) && range(b.gain_db, -36.0, 36.0) && range(b.q, 0.05, 30.0))
                }
            };
        if !valid {
            return Err(Error::InvalidControls);
        }

        let (lookahead_samples, oversample_factor) = match self.model {
            Model::ProC(c) => {
                let la = num::f64_to_index((c.lookahead_ms.clamp(0.0, MAX_LOOKAHEAD_MS) * spec.sample_rate * 0.001).round());
                (la, c.oversampling)
            }
            Model::Generic(_) | Model::La2aGray(_) => (0, OversampleFactor::Off),
        };
        let effective_sr = spec.sample_rate * oversample_factor.ratio() as f64;
        let sc_filters = match self.model {
            Model::ProC(c) => SidechainFilterBank::from_controls(&c, effective_sr),
            Model::Generic(_) | Model::La2aGray(_) => SidechainFilterBank::bypassed(),
        };

        Ok(PreparedCompressor {
            config: self,
            spec,
            channel: ChannelModel::new(self.model, effective_sr),
            lookahead_samples,
            oversample_factor,
            sc_filters,
        })
    }
}

#[derive(Debug, Clone)]
pub struct PreparedCompressor {
    channel: ChannelModel,
    config: CompressorConfig,
    spec: ProcessSpec,
    lookahead_samples: usize,
    oversample_factor: OversampleFactor,
    sc_filters: SidechainFilterBank,
}

impl PreparedCompressor {
    /// The rate the gain cell runs at.
    fn effective_rate(&self) -> f64 {
        self.spec.sample_rate * self.oversample_factor.ratio() as f64
    }

    #[must_use]
    pub fn processor(&self) -> CompressorProcessor {
        CompressorProcessor::new(self)
    }

    #[must_use]
    pub const fn config(&self) -> CompressorConfig {
        self.config
    }

    #[must_use]
    pub const fn spec(&self) -> ProcessSpec {
        self.spec
    }

    /// Exact total latency in base-rate samples (lookahead + oversampling).
    #[must_use]
    pub const fn latency_samples(&self) -> usize {
        self.lookahead_samples + self.oversample_factor.latency_samples()
    }

    /// Lookahead portion of the latency in base-rate samples.
    #[must_use]
    pub const fn lookahead_samples(&self) -> usize {
        self.lookahead_samples
    }

    /// Oversampling portion of the latency in base-rate samples.
    #[must_use]
    pub const fn oversampling_latency_samples(&self) -> usize {
        self.oversample_factor.latency_samples()
    }

    /// Static output level (dBFS) for a steady input `input_db` (dBFS) under
    /// the prepared model's gain law (including manual makeup, excluding drive).
    #[must_use]
    pub fn static_output_db(&self, input_db: f64) -> f64 {
        match self.config.model {
            Model::Generic(c) => {
                let red = HardKnee {
                    threshold_db: c.threshold_db,
                    ratio: c.ratio,
                }
                .reduction_db(input_db);
                input_db - red + c.makeup_db
            }
            Model::La2aGray(_) => input_db,
            Model::ProC(c) => {
                let curve = c.effective_curve();
                let auto = if c.auto_makeup && !c.ducking { curve.auto_gain_db() } else { 0.0 };
                curve.static_output_db(input_db + c.input_gain_db) + c.output_gain_db + auto
            }
        }
    }

    /// Combined sidechain EQ magnitude response (dB) at `freq_hz`.
    #[must_use]
    pub fn sidechain_magnitude_db(&self, freq_hz: f64) -> f64 {
        let effective_sr = self.spec.sample_rate * self.oversample_factor.ratio() as f64;
        self.sc_filters.magnitude_db(freq_hz, effective_sr)
    }
}

/// Stereo lookahead ring buffer with pre-allocated capacity and dynamic active delay.
#[derive(Debug, Clone, Default)]
struct LookaheadRing {
    buf: Vec<[f64; 2]>,
    delay: usize,
    pos: usize,
}

impl LookaheadRing {
    fn with_capacity(max_delay: usize, initial_delay: usize) -> Self {
        let cap = max_delay.max(initial_delay).max(1);
        Self {
            buf: vec![[0.0; 2]; cap],
            delay: initial_delay.min(cap),
            pos: 0,
        }
    }

    fn set_delay(&mut self, delay: usize) {
        let clamped = delay.min(self.buf.len());
        if clamped != self.delay {
            self.delay = clamped;
            self.clear();
        }
    }

    fn clear(&mut self) {
        self.buf.fill([0.0; 2]);
        self.pos = 0;
    }

    #[inline]
    fn exchange(&mut self, input: [f64; 2]) -> [f64; 2] {
        if self.delay == 0 || self.buf.is_empty() {
            return input;
        }
        let slot = &mut self.buf[self.pos];
        let delayed = *slot;
        *slot = input;
        self.pos += 1;
        if self.pos >= self.delay {
            self.pos = 0;
        }
        delayed
    }
}

/// Second-order sections at each of [`::comp::SC_SLOPES`].
const SLOPE_SECTIONS: [usize; ::comp::SC_SLOPES.len()] = [1, 2, 3, 4, 6, 8];
/// Sections past the first that the steepest cut takes.
const STEEP: usize = 7;

/// Sidechain EQ filter bank (6 parametric bands + Butterworth HPF + LPF).
#[derive(Debug, Clone)]
pub(super) struct SidechainFilterBank {
    hp_hz: f64,
    lp_hz: f64,
    hp_active: bool,
    lp_active: bool,
    hp: EqBiquad,
    lp: EqBiquad,
    bands: [SidechainBand; SC_EQ_BANDS],
    band_active: [bool; SC_EQ_BANDS],
    band_filters: [EqBiquad; SC_EQ_BANDS],
    /// A cut's sections past its first, and how many of them it takes.
    steep: [[EqBiquad; STEEP]; SC_EQ_BANDS],
    steep_count: [usize; SC_EQ_BANDS],
    any_band_active: bool,
    sample_rate: f64,
}

impl SidechainFilterBank {
    pub(super) fn bypassed() -> Self {
        Self {
            hp_hz: 20.0,
            lp_hz: 20.0,
            hp_active: false,
            lp_active: false,
            hp: EqBiquad::new(),
            lp: EqBiquad::new(),
            bands: [SidechainBand::default(); SC_EQ_BANDS],
            band_active: [false; SC_EQ_BANDS],
            band_filters: core::array::from_fn(|_| EqBiquad::new()),
            steep: core::array::from_fn(|_| core::array::from_fn(|_| EqBiquad::new())),
            steep_count: [0; SC_EQ_BANDS],
            any_band_active: false,
            sample_rate: 48_000.0,
        }
    }

    fn from_controls(c: &ProCControls, sample_rate: f64) -> Self {
        let mut bank = Self::bypassed();
        bank.sample_rate = sample_rate.max(1.0);
        bank.update_from_controls(c, sample_rate, true);
        bank
    }

    fn update_from_controls(&mut self, c: &ProCControls, sample_rate: f64, reset_states: bool) {
        let sr = sample_rate.max(1.0);
        let rate_changed = (self.sample_rate - sr).abs() > 0.01;
        self.sample_rate = sr;

        let hp_hz = c.sidechain_hp_hz.clamp(0.0, sr * 0.45);
        let hp_active = hp_hz > 20.0;
        if rate_changed || reset_states || (self.hp_hz - hp_hz).abs() > 0.01 || self.hp_active != hp_active {
            self.hp_hz = hp_hz;
            self.hp_active = hp_active;
            if hp_active {
                let norm = (hp_hz / (sr * 0.5)).clamp(1e-6, 0.999);
                let designed = design_highpass_biquad(norm);
                self.hp.b0 = designed.b0;
                self.hp.b1 = designed.b1;
                self.hp.b2 = designed.b2;
                self.hp.a1 = designed.a1;
                self.hp.a2 = designed.a2;
                if reset_states || rate_changed {
                    self.hp.reset();
                }
            } else {
                self.hp = EqBiquad::new();
            }
        }

        let lp_hz = c.sidechain_lp_hz.clamp(0.0, sr * 0.45);
        let lp_active = lp_hz > 20.0 && c.sidechain_lp_hz < 19_950.0;
        if rate_changed || reset_states || (self.lp_hz - lp_hz).abs() > 0.01 || self.lp_active != lp_active {
            self.lp_hz = lp_hz;
            self.lp_active = lp_active;
            if lp_active {
                let norm = (lp_hz / (sr * 0.5)).clamp(1e-6, 0.999);
                let designed = design_lowpass_biquad(norm);
                self.lp.b0 = designed.b0;
                self.lp.b1 = designed.b1;
                self.lp.b2 = designed.b2;
                self.lp.a1 = designed.a1;
                self.lp.a2 = designed.a2;
                if reset_states || rate_changed {
                    self.lp.reset();
                }
            } else {
                self.lp = EqBiquad::new();
            }
        }

        self.set_bands(&c.sc_eq, rate_changed || reset_states);
    }

    /// The parametric bands alone, every one from nothing with `restart_all`.
    fn set_bands(&mut self, bands: &[SidechainBand; SC_EQ_BANDS], restart_all: bool) {
        let sr = self.sample_rate;
        if restart_all || self.bands != *bands {
            let old = self.bands;
            self.bands = *bands;
            self.any_band_active = false;
            for (i, prev) in old.iter().enumerate() {
                let band = bands[i];
                let active = band.is_active();
                self.band_active[i] = active;
                if !active {
                    // Not to come back with what it held when it left.
                    self.band_filters[i].reset();
                    self.steep_count[i] = 0;
                    continue;
                }
                self.any_band_active = true;
                let f = band.freq_hz.clamp(20.0, sr * 0.45);
                let q = band.q.clamp(0.1, 18.0);
                let gain_db = band.gain_db.clamp(-24.0, 24.0);
                let ftype = match band.shape {
                    1 => EqFilterType::LowShelf { gain_db },
                    2 => EqFilterType::HighShelf { gain_db },
                    3 => EqFilterType::Highpass,
                    4 => EqFilterType::Lowpass,
                    _ => EqFilterType::Peak { gain_db },
                };
                let sections = if matches!(band.shape, 3 | 4) {
                    SLOPE_SECTIONS.get(band.slope as usize).copied().unwrap_or(1)
                } else {
                    1
                };
                // A Butterworth cut of that order, its Q on the section that
                // rings: at 12 dB/oct, the Q as set.
                let order_q = |section: usize| {
                    let angle = (2 * section + 1) as f64 * core::f64::consts::PI / (4 * sections) as f64;
                    0.5 / angle.cos()
                };
                let first_q = if sections == 1 {
                    q
                } else {
                    (q * order_q(sections - 1) * core::f64::consts::SQRT_2).min(40.0)
                };
                let restart = restart_all || prev.shape != band.shape;
                let had = self.steep_count[i];
                self.steep_count[i] = sections - 1;
                for (at, filter) in self.steep[i][..sections - 1].iter_mut().enumerate() {
                    let cut = if band.shape == 3 {
                        EqFilterType::Highpass
                    } else {
                        EqFilterType::Lowpass
                    };
                    filter.set(cut, f, order_q(at), sr);
                    if restart || at >= had {
                        filter.reset();
                    }
                }
                self.band_filters[i].set(ftype, f, first_q, sr);
                if restart {
                    self.band_filters[i].reset();
                }
            }
        }
    }

    fn reset(&mut self) {
        self.hp.reset();
        self.lp.reset();
        for f in self.band_filters.iter_mut().chain(self.steep.iter_mut().flatten()) {
            f.reset();
        }
    }

    #[inline]
    fn tick(&mut self, mut left: f64, mut right: f64) -> [f64; 2] {
        if self.any_band_active {
            let steep = self.steep.iter_mut().zip(&self.steep_count);
            for ((active, filter), (steep, count)) in self.band_active.iter().zip(&mut self.band_filters).zip(steep) {
                if *active {
                    left = filter.tick(left, 0);
                    right = filter.tick(right, 1);
                    if *count > 0 {
                        for filter in steep.iter_mut().take(*count) {
                            left = filter.tick(left, 0);
                            right = filter.tick(right, 1);
                        }
                    }
                }
            }
        }
        if self.hp_active {
            left = self.hp.tick(left, 0);
            right = self.hp.tick(right, 1);
        }
        if self.lp_active {
            left = self.lp.tick(left, 0);
            right = self.lp.tick(right, 1);
        }
        [left, right]
    }

    /// Exact combined magnitude response of the active sidechain filters at `freq_hz` (dB).
    #[must_use]
    fn magnitude_db(&self, freq_hz: f64, sample_rate: f64) -> f64 {
        let mut total_db = 0.0;
        if self.any_band_active {
            for (i, active) in self.band_active.iter().enumerate() {
                if *active {
                    total_db += biquad_magnitude_db(&self.band_filters[i], freq_hz, sample_rate);
                    for filter in &self.steep[i][..self.steep_count[i]] {
                        total_db += biquad_magnitude_db(filter, freq_hz, sample_rate);
                    }
                }
            }
        }
        if self.hp_active {
            total_db += biquad_magnitude_db(&self.hp, freq_hz, sample_rate);
        }
        if self.lp_active {
            total_db += biquad_magnitude_db(&self.lp, freq_hz, sample_rate);
        }
        total_db
    }
}

/// Evaluate exact digital biquad transfer magnitude `20 * log10(|H(e^{jw})|)` at `freq_hz`.
#[must_use]
pub fn biquad_magnitude_db(f: &EqBiquad, freq_hz: f64, sample_rate: f64) -> f64 {
    let w = 2.0 * core::f64::consts::PI * (freq_hz / sample_rate.max(1.0));
    let cos_w = w.cos();
    let sin_w = w.sin();
    let cos_2w = (2.0 * w).cos();
    let sin_2w = (2.0 * w).sin();
    let num_re = f.b0 + f.b1 * cos_w + f.b2 * cos_2w;
    let num_im = -(f.b1 * sin_w + f.b2 * sin_2w);
    let den_re = 1.0 + f.a1 * cos_w + f.a2 * cos_2w;
    let den_im = -(f.a1 * sin_w + f.a2 * sin_2w);
    let mag_sq = (num_re * num_re + num_im * num_im) / (den_re * den_re + den_im * den_im).max(1e-30);
    10.0 * mag_sq.max(1e-30).log10()
}

type Generic = Compressor<PeakDetector, HardKnee, AttackRelease, Transparent>;
type ProC = Compressor<PeakRmsDetector, DynamicsCurve, AdaptiveEnvelope, CharacterStage>;

#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone)]
enum ChannelModel {
    Generic(Generic),
    La2a(crate::comp::la2a::La2a),
    ProC(ProC),
}

impl ChannelModel {
    fn new(model: Model, effective_sr: f64) -> Self {
        match model {
            Model::Generic(c) => {
                let mut core = Compressor::new(
                    PeakDetector::new(effective_sr, 2.0),
                    HardKnee {
                        threshold_db: c.threshold_db,
                        ratio: c.ratio,
                    },
                    AttackRelease::new(effective_sr, c.attack_ms, c.release_ms),
                    Transparent,
                );
                core.makeup_db = c.makeup_db;
                Self::Generic(core)
            }
            Model::La2aGray(c) => {
                let mut core = crate::comp::la2a::La2a::new(effective_sr);
                core.set_peak_reduction(c.peak_reduction);
                core.set_gain(c.gain);
                Self::La2a(core)
            }
            Model::ProC(c) => {
                let spec = style_spec(c.style);
                let mut detector = PeakRmsDetector::new(
                    effective_sr,
                    spec.rms_window_ms,
                    spec.peak_decay_ms,
                    (c.rms_mix + spec.detector_rms_bias).clamp(0.0, 1.0),
                );
                detector.set_peak_response(spec.peak_response, c.attack_ms, c.release_ms);
                detector.reset();
                let curve = c.effective_curve();
                detector.suppress_silent_boost = curve.lifts_quiet_audio();
                let mut envelope = AdaptiveEnvelope::new(effective_sr, c.attack_ms * spec.attack_scale, c.release_ms * spec.release_scale);
                configure_envelope(&mut envelope, &c, spec, effective_sr);
                let mut coloration = CharacterStage::new(effective_sr);
                coloration.configure(effective_sr, c.character_mode, c.drive, c.ceiling);
                coloration.snap();
                let mut core = Compressor::new(detector, curve, envelope, coloration);
                core.makeup_db = c.output_gain_db;
                core.place_colour(c.drive_first, effective_sr);
                core.snap_colour();
                Self::ProC(core)
            }
        }
    }

    fn process(&mut self, input: f64, detector: f64) -> f64 {
        match self {
            Self::Generic(c) => c.process_with_sidechain(input, detector),
            Self::La2a(c) => c.process_with_sidechain(input, detector),
            Self::ProC(c) => c.process_with_sidechain(input, detector),
        }
    }

    fn reset(&mut self) {
        match self {
            Self::Generic(c) => c.reset(),
            Self::La2a(c) => c.reset(),
            Self::ProC(c) => c.reset(),
        }
    }

    /// The makeup, dB, in force.
    const fn makeup_db(&self) -> f64 {
        match self {
            Self::Generic(c) => c.makeup_db,
            Self::La2a(c) => c.makeup_db(),
            Self::ProC(c) => c.makeup_db,
        }
    }

    fn set_makeup_db(&mut self, db: f64) {
        match self {
            Self::Generic(c) => c.makeup_db = db,
            Self::La2a(c) => c.set_makeup_db(db),
            Self::ProC(c) => c.makeup_db = db,
        }
    }

    fn reduction(&self) -> f64 {
        match self {
            Self::Generic(c) => c.gain_reduction_db(),
            Self::La2a(c) => c.gain_reduction_db(),
            Self::ProC(c) => c.gain_reduction_db(),
        }
    }
}

fn configure_envelope(env: &mut AdaptiveEnvelope, c: &ProCControls, spec: &StyleSpec, effective_sr: f64) {
    env.attack_on_rising_level = c.effective_curve().lifts_quiet_audio();
    env.configure(
        effective_sr,
        c.attack_ms * spec.attack_scale,
        c.release_ms * spec.release_scale,
        c.hold_ms,
        c.auto_release,
        c.inertia,
        c.inertia_decay,
        spec.auto_release_transient_mult,
        spec.auto_release_sustained_mult,
        spec.opto_release_blend,
        spec.depth_release_scale,
    );
}

/// Smoothed scalar state for click-free real-time automation of Pro-C controls.
#[derive(Debug, Clone, Copy, PartialEq)]
struct ProCSmoothState {
    coeff: f64,
    input_gain_db: f64,
    output_gain_db: f64,
    auto_gain_db: f64,
    mix: f64,
    threshold_db: f64,
    /// Smoothed compression slope (`1 - 1/ratio`, in `0..=1`, finite even at ∞:1).
    comp_slope: f64,
    /// Smoothed finite ratio for expansion modes.
    exp_ratio: f64,
    knee_db: f64,
    range_db: f64,
    stereo_link: f64,
    rms_mix: f64,
    feedback: f64,
}

impl ProCSmoothState {
    fn from_config(config: &CompressorConfig, c: &ProCControls, effective_sr: f64) -> Self {
        let curve = c.effective_curve();
        let spec = style_spec(c.style);
        let samples = (effective_sr * 0.01).max(1.0);
        let coeff = 1.0 - (-1.0 / samples).exp();
        let auto = if c.auto_makeup && !c.ducking { curve.auto_gain_db() } else { 0.0 };
        let slope = if c.ratio.is_infinite() {
            1.0
        } else {
            1.0 - c.ratio.max(1.0).recip()
        };
        Self {
            coeff,
            input_gain_db: c.input_gain_db,
            output_gain_db: c.output_gain_db,
            auto_gain_db: auto,
            mix: config.share(),
            threshold_db: c.threshold_db,
            comp_slope: slope,
            exp_ratio: c.ratio.min(1000.0),
            knee_db: curve.knee_db,
            range_db: curve.range_db,
            stereo_link: config.stereo_link,
            rms_mix: (c.rms_mix + spec.detector_rms_bias).clamp(0.0, 1.0),
            feedback: (c.feedback + spec.feedback_bias).clamp(0.0, 1.0),
        }
    }

    fn update_rate(&mut self, effective_sr: f64) {
        let samples = (effective_sr * 0.01).max(1.0);
        self.coeff = 1.0 - (-1.0 / samples).exp();
    }

    #[inline]
    fn step(cur: &mut f64, target: f64, coeff: f64) -> f64 {
        if (*cur - target).abs() <= 1e-12 {
            *cur = target;
        } else {
            *cur = (target - *cur).mul_add(coeff, *cur);
        }
        *cur
    }

    #[inline]
    fn advance(&mut self, config: &CompressorConfig, c: &ProCControls) -> [f64; 11] {
        let spec = style_spec(c.style);
        let curve = c.effective_curve();
        let coeff = self.coeff;

        let target_auto = if c.auto_makeup && !c.ducking { curve.auto_gain_db() } else { 0.0 };
        let target_slope = if c.ratio.is_infinite() {
            1.0
        } else {
            1.0 - c.ratio.max(1.0).recip()
        };
        let target_rms = (c.rms_mix + spec.detector_rms_bias).clamp(0.0, 1.0);
        let target_fb = (c.feedback + spec.feedback_bias).clamp(0.0, 1.0);

        let in_db = Self::step(&mut self.input_gain_db, c.input_gain_db, coeff);
        let out_db = Self::step(&mut self.output_gain_db, c.output_gain_db, coeff);
        let auto_db = Self::step(&mut self.auto_gain_db, target_auto, coeff * 0.5);
        let mix = Self::step(&mut self.mix, config.share(), coeff);
        let thresh = Self::step(&mut self.threshold_db, c.threshold_db, coeff);
        let slope = Self::step(&mut self.comp_slope, target_slope, coeff);
        let exp_ratio = if c.ratio.is_infinite() {
            f64::INFINITY
        } else {
            Self::step(&mut self.exp_ratio, c.ratio, coeff)
        };
        let knee = Self::step(&mut self.knee_db, curve.knee_db, coeff);
        let range = Self::step(&mut self.range_db, curve.range_db, coeff);
        let link = Self::step(&mut self.stereo_link, config.stereo_link, coeff);
        let rms = Self::step(&mut self.rms_mix, target_rms, coeff);
        let fb = Self::step(&mut self.feedback, target_fb, coeff);

        let effective_ratio = match curve.mode {
            DynamicsMode::DownwardComp | DynamicsMode::UpwardComp => {
                if (1.0 - slope) <= 1e-9 {
                    f64::INFINITY
                } else {
                    (1.0 - slope).recip()
                }
            }
            DynamicsMode::DownwardExp | DynamicsMode::UpwardExp => exp_ratio,
        };

        [in_db, out_db, auto_db, mix, thresh, effective_ratio, knee, range, link, rms, fb]
    }
}

/// Unified stereo compressor processor owning two channel component pipelines
/// plus pre-allocated lookahead, oversampling, sidechain EQ, M/S, and metering.
pub struct CompressorProcessor {
    channels: [ChannelModel; 2],
    bands: Option<Box<bands::ThreeBands>>,
    config: CompressorConfig,
    spec: ProcessSpec,
    lookahead: LookaheadRing,
    dry_alignment: LookaheadRing,
    oversampler: StereoOversampler,
    key: KeyPath,
    smooth: Option<ProCSmoothState>,
    settled: Option<[f64; 11]>,
    feedback: [f64; 2],
    meter: MeterSnapshot,
    in_gain_memo: (f64, f64),
    out_gain_memo: (f64, f64),
    parallel: ParallelMix,
    /// How far the mix comes after the dry signal beside it, instead of
    /// inside a style that has its own: 0 to 1.
    mix_last: Glide,
    /// The simple models' mix, and their makeup, dB.
    simple_mix: Glide,
    simple_makeup: Glide,
    /// The simple models' [`CompressorConfig::mix_over`].
    mix_over: Glide,
    program: Program,
    tap: KeyTap,
}

impl CompressorProcessor {
    /// Construct a processor from a [`PreparedCompressor`].
    ///
    /// For [`Model::Generic`] and [`Model::La2aGray`], allocates nothing.
    /// For [`Model::ProC`], pre-allocates the 20 ms lookahead ring and 8x
    /// oversampler scratch buffers once here so `apply`, `reset`, and
    /// `process_*` allocate nothing.
    #[must_use]
    pub fn new(prepared: &PreparedCompressor) -> Self {
        let (lookahead, oversampler, smooth) = match prepared.config.model {
            Model::ProC(c) => {
                let max_la = num::f64_to_index((MAX_LOOKAHEAD_MS * prepared.spec.sample_rate * 0.001).ceil());
                let effective_sr = prepared.spec.sample_rate * prepared.oversample_factor.ratio() as f64;
                (
                    LookaheadRing::with_capacity(max_la, prepared.lookahead_samples),
                    StereoOversampler::new(prepared.spec.max_block_size, prepared.oversample_factor),
                    Some(ProCSmoothState::from_config(&prepared.config, &c, effective_sr)),
                )
            }
            Model::Generic(_) | Model::La2aGray(_) => (LookaheadRing::default(), StereoOversampler::empty(), None),
        };
        Self {
            channels: core::array::from_fn(|_| prepared.channel.clone()),
            bands: match prepared.config.model {
                Model::ProC(c) => {
                    let rate = prepared.spec.sample_rate * prepared.oversample_factor.ratio() as f64;
                    Some(Box::new(bands::ThreeBands::new(rate, &c)))
                }
                _ => None,
            },
            config: prepared.config,
            spec: prepared.spec,
            lookahead,
            dry_alignment: if smooth.is_some() {
                LookaheadRing::with_capacity(OversampleFactor::X8.latency_samples(), prepared.oversampling_latency_samples())
            } else {
                LookaheadRing::default()
            },
            oversampler,
            key: KeyPath::new(prepared.sc_filters.clone(), prepared.config.key_level_db()),
            smooth,
            settled: None,
            feedback: [0.0; 2],
            meter: MeterSnapshot::default(),
            in_gain_memo: (0.0, 1.0),
            out_gain_memo: (0.0, 1.0),
            parallel: ParallelMix::new(prepared.config.parallel, prepared.effective_rate()),
            mix_last: Glide::at(
                if prepared.config.parallel.is_none() { 0.0 } else { 1.0 },
                prepared.effective_rate(),
            ),
            simple_mix: Glide::at(prepared.config.mix, prepared.effective_rate()),
            simple_makeup: Glide::at(prepared.channel.makeup_db(), prepared.effective_rate()),
            mix_over: Glide::at(prepared.config.mix_over, prepared.effective_rate()),
            program: Program::new(prepared.effective_rate()),
            // The simple models are made on the audio thread, and the chain
            // that mounts one keeps its key itself.
            tap: KeyTap::new(if matches!(prepared.config.model, Model::ProC(_)) {
                prepared.spec.max_block_size
            } else {
                0
            }),
        }
    }

    /// Install prepared controls for the current model, preserving detector,
    /// envelope, and filter history. Allocates nothing.
    ///
    /// # Errors
    /// A different model variant or processing specification requires a new processor.
    pub fn apply(&mut self, prepared: &PreparedCompressor) -> Result<(), Error> {
        if self.spec != prepared.spec || core::mem::discriminant(&self.config.model) != core::mem::discriminant(&prepared.config.model) {
            return Err(Error::IncompatiblePreparation);
        }

        let rate = prepared.effective_rate();
        self.parallel.aim(prepared.config.parallel, rate);
        self.aim_mix(rate);
        self.mix_over.aim(prepared.config.mix_over, rate);
        self.simple_mix.aim(prepared.config.mix, rate);
        self.simple_makeup.aim(prepared.channel.makeup_db(), rate);
        self.program.set_rate(rate);
        match prepared.config.model {
            Model::Generic(_) | Model::La2aGray(_) => {
                for channel in &mut self.channels {
                    match (channel, &prepared.channel) {
                        (ChannelModel::Generic(current), ChannelModel::Generic(next)) => {
                            current.gain_computer = next.gain_computer;
                            current.makeup_db = next.makeup_db;
                            current.envelope.apply_coefficients(&next.envelope);
                        }
                        (ChannelModel::La2a(current), ChannelModel::La2a(next)) => {
                            current.apply_controls(next);
                        }
                        _ => {}
                    }
                }
            }
            Model::ProC(c) => {
                let effective_sr = self.spec.sample_rate * prepared.oversample_factor.ratio() as f64;
                let spec = style_spec(c.style);
                let curve = c.effective_curve();
                if c.uses_three_bands()
                    && let Some(bands) = &mut self.bands
                {
                    if !matches!(self.config.model, Model::ProC(previous) if previous.uses_three_bands()) {
                        bands.reset();
                    }
                    bands.configure(effective_sr, &c);
                }
                self.oversampler.set_factor(prepared.oversample_factor);
                self.dry_alignment.set_delay(prepared.oversampling_latency_samples());
                self.lookahead.set_delay(prepared.lookahead_samples);
                self.key.configure(&c, effective_sr);
                if let Some(sm) = &mut self.smooth {
                    sm.update_rate(effective_sr);
                }
                for channel in &mut self.channels {
                    if let ChannelModel::ProC(core) = channel {
                        core.detector.configure(
                            effective_sr,
                            spec.rms_window_ms,
                            spec.peak_decay_ms,
                            (c.rms_mix + spec.detector_rms_bias).clamp(0.0, 1.0),
                        );
                        core.detector.set_peak_response(spec.peak_response, c.attack_ms, c.release_ms);
                        core.detector.suppress_silent_boost = curve.lifts_quiet_audio();
                        core.gain_computer.mode = curve.mode;
                        core.gain_computer.curve_behavior = curve.curve_behavior;
                        core.gain_computer.aux_expander_threshold_db = curve.aux_expander_threshold_db;
                        core.gain_computer.aux_expander_ratio = curve.aux_expander_ratio;
                        core.gain_computer.aux_upward_threshold_db = curve.aux_upward_threshold_db;
                        core.gain_computer.aux_upward_ratio = curve.aux_upward_ratio;
                        configure_envelope(&mut core.envelope, &c, spec, effective_sr);
                        core.coloration.configure(effective_sr, c.character_mode, c.drive, c.ceiling);
                        core.place_colour(c.drive_first, effective_sr);
                    }
                }
            }
        }
        self.settled = None;
        self.config = prepared.config;
        Ok(())
    }

    pub(super) fn use_sustained_recovery(&mut self, enabled: bool) {
        for channel in &mut self.channels {
            if let ChannelModel::ProC(core) = channel {
                core.envelope.use_sustained_recovery(enabled);
            }
        }
    }

    /// Update the active lookahead delay in samples inside the pre-allocated ring.
    /// Allocates nothing. Used by hosts syncing latency changes to graph grants.
    pub fn set_lookahead_samples(&mut self, samples: usize) {
        self.lookahead.set_delay(samples);
    }

    /// Active lookahead delay in base-rate samples.
    #[must_use]
    pub const fn lookahead_samples(&self) -> usize {
        self.lookahead.delay
    }

    /// Active total latency in base-rate samples (lookahead + oversampling).
    #[must_use]
    pub const fn latency_samples(&self) -> usize {
        self.lookahead.delay + self.oversampler.latency_samples()
    }

    /// Combined sidechain EQ magnitude response (dB) at `freq_hz`.
    #[must_use]
    pub fn sidechain_magnitude_db(&self, freq_hz: f64) -> f64 {
        let effective_sr = self.spec.sample_rate * self.oversampler.factor().ratio() as f64;
        self.key.magnitude_db(freq_hz, effective_sr)
    }

    pub fn reset(&mut self) {
        for channel in &mut self.channels {
            channel.reset();
        }
        if let Some(bands) = &mut self.bands {
            bands.reset();
        }
        self.lookahead.clear();
        self.dry_alignment.clear();
        self.oversampler.reset();
        self.key.reset();
        self.feedback = [0.0; 2];
        self.parallel.snap();
        self.aim_mix(self.spec.sample_rate * self.oversampler.factor().ratio() as f64);
        self.mix_last.snap();
        self.mix_over.snap();
        self.simple_mix.snap();
        self.simple_makeup.snap();
        self.program.reset();
        self.meter = MeterSnapshot::default();
        if let Model::ProC(c) = self.config.model {
            let effective_sr = self.spec.sample_rate * self.oversampler.factor().ratio() as f64;
            self.settled = None;
            self.smooth = Some(ProCSmoothState::from_config(&self.config, &c, effective_sr));
            for channel in &mut self.channels {
                if let ChannelModel::ProC(core) = channel {
                    core.coloration.snap();
                    core.snap_colour();
                }
            }
        }
    }

    pub(super) fn land(&mut self) {
        if let Some(bands) = &mut self.bands {
            bands.land();
        }
        for channel in &mut self.channels {
            match channel {
                ChannelModel::Generic(core) => core.land(),
                ChannelModel::La2a(core) => core.land(),
                ChannelModel::ProC(core) => core.land(),
            }
        }
    }

    /// Per-channel gain reduction in dB (positive = attenuation, negative = boost).
    #[must_use]
    pub fn gain_reduction_db(&self) -> [f64; 2] {
        match self.config.model {
            Model::ProC(_) => self.meter.reduction_db,
            Model::Generic(_) | Model::La2aGray(_) => self.channels.each_ref().map(ChannelModel::reduction),
        }
    }

    /// Latest metering snapshot (input, output, gain reduction per channel, in dB).
    #[must_use]
    pub const fn meter(&self) -> MeterSnapshot {
        self.meter
    }

    /// Say `meter` until the next frame: a block played frame by frame has
    /// its peaks gathered by whoever plays it.
    pub(super) const fn set_meter(&mut self, meter: MeterSnapshot) {
        self.meter = meter;
    }

    /// Process one stereo frame using internal sidechain.
    pub fn process_frame(&mut self, input: [f64; 2]) -> [f64; 2] {
        let [mut left, mut right] = input;
        self.process_stereo_internal(core::slice::from_mut(&mut left), core::slice::from_mut(&mut right), None);
        [left, right]
    }

    /// Process one frame through the same delay, filters and detectors as a block.
    pub fn process_frame_with_sidechain(&mut self, input: [f64; 2], sidechain: [f64; 2]) -> [f64; 2] {
        let [mut left, mut right] = input;
        let [key_l, key_r] = sidechain;
        self.process_stereo_internal(
            core::slice::from_mut(&mut left),
            core::slice::from_mut(&mut right),
            Some((core::slice::from_ref(&key_l), core::slice::from_ref(&key_r))),
        );
        [left, right]
    }

    /// The mix comes last from here on, or inside again.
    fn aim_mix(&mut self, rate: f64) {
        self.mix_last.aim(if self.parallel.is_idle() { 0.0 } else { 1.0 }, rate);
    }

    #[cold]
    #[inline(never)]
    fn move_mix(&mut self, c: &ProCControls) {
        self.aim_mix(self.spec.sample_rate * c.oversampling.ratio() as f64);
        self.mix_last.step();
    }

    /// How much of the wet signal a style with its own crossovers takes
    /// against them, and how much the last blend takes of that: `mix` in
    /// all, whichever does it, and on its way from one to the other.
    #[inline]
    fn mixes(&self, c: &ProCControls, mix: f64) -> (f64, f64) {
        let last = self.mix_last.now();
        if last == 0.0 {
            return (mix, c.outer_mix(mix));
        }
        Self::mixes_apart(c, mix, last)
    }

    #[cold]
    #[inline(never)]
    fn mixes_apart(c: &ProCControls, mix: f64, last: f64) -> (f64, f64) {
        if last == 1.0 || !c.uses_three_bands() {
            return (1.0, mix);
        }
        let inside = (1.0 - last) * c.outer_mix(mix);
        let wet = mix * (inside + last);
        let outer = wet + inside * (1.0 - mix);
        (if outer > 0.0 { wet / outer } else { 1.0 }, outer)
    }

    /// Keep what the detector hears (its key behind the level and the EQ)
    /// from now on, or stop. Allocates nothing.
    pub fn listen_to_key(&mut self, on: bool) {
        self.tap.listen(on, self.oversampler.factor().ratio());
    }

    /// The key kept since the last [`listen_to_key`](Self::listen_to_key),
    /// both channels' middle, at the base rate.
    #[must_use]
    pub fn key_heard(&self) -> &[f32] {
        self.tap.heard()
    }

    /// Keep a key another processor filtered.
    pub(super) fn hear_key(&mut self, key: [f64; 2]) {
        self.tap.hear(key);
    }

    /// It plays again after a while: an automatic threshold learns the
    /// program anew, and the key's level and EQ are where they were set.
    pub fn come_back(&mut self) {
        self.program.reset();
        self.key.settle();
    }

    /// The threshold in force, dB: as set, or where the program has put it.
    #[must_use]
    pub fn threshold_db(&self) -> f64 {
        match self.config.model {
            Model::ProC(c) => c.threshold_db + self.program.current_db(),
            Model::Generic(c) => c.threshold_db,
            Model::La2aGray(_) => 0.0,
        }
    }

    fn process_simple_frame(&mut self, input: [f64; 2], sidechain: [f64; 2]) -> [f64; 2] {
        let peak = sidechain[0].abs().max(sidechain[1].abs());
        let mix = self.simple_mix.step() * (1.0 + self.mix_over.step());
        let makeup_db = self.simple_makeup.step();
        let mut output = input;
        for ((sample, detector_sample), channel) in output.iter_mut().zip(sidechain).zip(&mut self.channels) {
            let detector = self.config.stereo_link.mul_add(peak - detector_sample.abs(), detector_sample.abs());
            channel.set_makeup_db(makeup_db);
            let wet = channel.process(*sample, detector);
            *sample = if self.parallel.is_idle() {
                mix.mul_add(wet - *sample, *sample)
            } else {
                wet
            };
        }
        if !self.parallel.is_idle() {
            let wet = self.parallel.mix(output, input);
            output = core::array::from_fn(|ch| mix.mul_add(wet[ch] - input[ch], input[ch]));
        }
        self.meter.input_db = [amp_to_db(input[0].abs()), amp_to_db(input[1].abs())];
        self.meter.output_db = [amp_to_db(output[0].abs()), amp_to_db(output[1].abs())];
        self.meter.reduction_db = self.channels.each_ref().map(ChannelModel::reduction);
        output
    }

    #[inline]
    fn cached_in_gain(&mut self, db: f64) -> f64 {
        if self.in_gain_memo.0.to_bits() != db.to_bits() {
            self.in_gain_memo = (db, db_gain(db));
        }
        self.in_gain_memo.1
    }

    #[inline]
    fn cached_out_gain(&mut self, db: f64) -> f64 {
        if self.out_gain_memo.0.to_bits() != db.to_bits() {
            self.out_gain_memo = (db, db_gain(db));
        }
        self.out_gain_memo.1
    }

    #[inline(always)]
    fn process_linked<const SHARE_LEVEL: bool>(
        &mut self,
        proc_audio: [f64; 2],
        key_mag: [f64; 2],
        link: f64,
        mode: StereoLinkMode,
        out_gain_only: f64,
    ) -> ([f64; 2], [f64; 2]) {
        match mode {
            StereoLinkMode::Stereo => {
                let linked = key_mag[0].max(key_mag[1]);
                let det0 = link.mul_add(linked - key_mag[0], key_mag[0]);
                let det1 = link.mul_add(linked - key_mag[1], key_mag[1]);
                if SHARE_LEVEL
                    && det0 == det1
                    && let [ChannelModel::ProC(l), ChannelModel::ProC(r)] = &mut self.channels
                    && let Some(pair) = ProC::linked_level(l, r, proc_audio, det0)
                {
                    return pair;
                }
                let w0 = self.channels[0].process(proc_audio[0], det0);
                let w1 = self.channels[1].process(proc_audio[1], det1);
                ([w0, w1], [self.channels[0].reduction(), self.channels[1].reduction()])
            }
            StereoLinkMode::MidOnly => {
                // Compress Mid only; Side passes through uncompressed (with manual output gain).
                let w0 = self.channels[0].process(proc_audio[0], key_mag[0]);
                let w1 = proc_audio[1] * out_gain_only;
                ([w0, w1], [self.channels[0].reduction(), 0.0])
            }
            StereoLinkMode::SideOnly => {
                // Compress Side only; Mid passes through uncompressed (with manual output gain).
                let w0 = proc_audio[0] * out_gain_only;
                let w1 = self.channels[1].process(proc_audio[1], key_mag[1]);
                ([w0, w1], [0.0, self.channels[1].reduction()])
            }
        }
    }

    // Both block paths accumulate input and output peaks in amplitude and
    // convert once at the end. Only reduction is read between frames.
    #[inline(always)]
    fn process_proc_core_frame<const SHARE_LEVEL: bool>(
        &mut self,
        audio_in: [f64; 2],
        key_in: [f64; 2],
        c: &ProCControls,
        external_key: bool,
    ) -> [f64; 2] {
        // With fixed controls, a step that no longer changes the state
        // will repeat exactly until apply or reset. Keep running the key,
        // detector, gain cell and meters, including through silence.
        let moving = self.settled.is_none();
        let [in_db, out_db, auto_db, mix, thresh, ratio, knee, range, link, rms_mix, feedback] = if let Some(values) = self.settled {
            values
        } else {
            let Some(sm) = &mut self.smooth else { return audio_in };
            let previous = *sm;
            let values = sm.advance(&self.config, c);
            if previous == *sm {
                self.settled = Some(values);
            }
            values
        };

        let in_gain = self.cached_in_gain(in_db);
        let dry_lr = [audio_in[0] * in_gain, audio_in[1] * in_gain];
        let raw_key = if external_key {
            key_in
        } else {
            [key_in[0] * in_gain, key_in[1] * in_gain]
        };

        // Sidechain EQ acts on signed audio before rectification.
        let sc_lr = self.key.tick(raw_key);
        self.tap.hear(sc_lr);

        if c.sc_audition {
            let audited = match c.stereo_link_mode {
                StereoLinkMode::Stereo => sc_lr,
                StereoLinkMode::MidOnly => {
                    let m = 0.5 * (sc_lr[0] + sc_lr[1]);
                    [m, m]
                }
                StereoLinkMode::SideOnly => {
                    let s = 0.5 * (sc_lr[0] - sc_lr[1]);
                    [s, -s]
                }
            };
            self.meter.reduction_db = [0.0; 2];
            return audited;
        }

        let use_ms = c.ms_mode || c.stereo_link_mode != StereoLinkMode::Stereo;
        let (proc_audio, proc_sc, proc_fb) = if use_ms {
            (
                [0.5 * (dry_lr[0] + dry_lr[1]), 0.5 * (dry_lr[0] - dry_lr[1])],
                [0.5 * (sc_lr[0] + sc_lr[1]), 0.5 * (sc_lr[0] - sc_lr[1])],
                [
                    0.5 * (self.feedback[0] + self.feedback[1]),
                    0.5 * (self.feedback[0] - self.feedback[1]),
                ],
            )
        } else {
            (dry_lr, sc_lr, self.feedback)
        };

        // An external key must remain independent of the program level, even
        // when the selected style normally listens to its own output.
        let feedback = if external_key { 0.0 } else { feedback };
        let key_mag = [
            proc_sc[0].abs().mul_add(1.0 - feedback, proc_fb[0].abs() * feedback),
            proc_sc[1].abs().mul_add(1.0 - feedback, proc_fb[1].abs() * feedback),
        ];

        let thresh = thresh + self.program.offset_db(c.auto_threshold, proc_sc[0].abs().max(proc_sc[1].abs()));

        // Update smoothed curve/detector/makeup on the two shared channel pipelines.
        let total_makeup_db = out_db + auto_db;
        for channel in &mut self.channels {
            if let ChannelModel::ProC(core) = channel {
                // Automatic threshold can move after all the knobs have settled.
                core.gain_computer.threshold_db = thresh;
                if moving {
                    core.detector.rms_mix = rms_mix;
                    core.gain_computer.ratio = ratio;
                    core.gain_computer.knee_db = knee;
                    core.gain_computer.range_db = range;
                    core.makeup_db = total_makeup_db;
                }
            }
        }

        let out_gain_only = self.cached_out_gain(out_db);
        // With a dry signal beside it, the mix has to come last.
        if self.mix_last.now() != if self.parallel.is_idle() { 0.0 } else { 1.0 } {
            self.move_mix(c);
        }
        let (inner_mix, outer_mix) = self.mixes(c, mix);
        let (wet_proc, gr_db) = if c.uses_three_bands()
            && let Some(bands) = &mut self.bands
        {
            let settings = bands::BandMix {
                mode: c.stereo_link_mode,
                link: if c.stereo_link_mode == StereoLinkMode::Stereo { link } else { 0.0 },
                feedback,
                trim: out_gain_only,
                colour_first: c.drive_first,
                mix: inner_mix,
            };
            bands.process(proc_audio, proc_sc, &mut self.channels, settings)
        } else {
            self.process_linked::<SHARE_LEVEL>(proc_audio, key_mag, link, c.stereo_link_mode, out_gain_only)
        };

        let wet_lr = if use_ms {
            [wet_proc[0] + wet_proc[1], wet_proc[0] - wet_proc[1]]
        } else {
            wet_proc
        };

        let wet_lr = self.parallel.mix(wet_lr, dry_lr);

        // At higher rates the dry signal stays outside the FIR filters.
        // Blend after decimation so that 0% wet nulls with delayed dry.
        let mix = if c.oversampling == OversampleFactor::Off { outer_mix } else { 1.0 };
        let output = [
            mix.mul_add(wet_lr[0] - dry_lr[0], dry_lr[0]),
            mix.mul_add(wet_lr[1] - dry_lr[1], dry_lr[1]),
        ];

        // Tap the gain cell before makeup, colour and parallel blending. This
        // keeps the detector independent of the output fader at every rate.
        if feedback > 0.0 {
            let a = proc_audio[0] * db_gain(-gr_db[0]);
            let b = proc_audio[1] * db_gain(-gr_db[1]);
            self.feedback = if use_ms { [a + b, a - b] } else { [a, b] };
        } else {
            self.feedback = [0.0; 2];
        }
        self.meter.reduction_db = gr_db;
        output
    }

    /// Process stereo buffers in-place using internal sidechain.
    ///
    /// # Errors
    /// Returns an error on channel length mismatch or block exceeding prepared `max_block_size`.
    pub fn process_stereo(&mut self, left: &mut [f64], right: &mut [f64]) -> Result<(), Error> {
        if left.len() != right.len() {
            return Err(Error::ChannelLengthMismatch);
        }
        if left.len() > self.spec.max_block_size {
            return Err(Error::BlockTooLarge);
        }
        self.process_stereo_internal(left, right, None);
        Ok(())
    }

    /// Process stereo buffers in-place with explicit external sidechain key buffers.
    ///
    /// # Errors
    /// Returns an error on channel/key length mismatch or block exceeding prepared `max_block_size`.
    pub fn process_stereo_with_sidechain(
        &mut self,
        left: &mut [f64],
        right: &mut [f64],
        key_l: &[f64],
        key_r: &[f64],
    ) -> Result<(), Error> {
        if left.len() != right.len() || left.len() != key_l.len() || left.len() != key_r.len() {
            return Err(Error::ChannelLengthMismatch);
        }
        if left.len() > self.spec.max_block_size {
            return Err(Error::BlockTooLarge);
        }
        self.process_stereo_internal(left, right, Some((key_l, key_r)));
        Ok(())
    }

    #[inline]
    fn one_x<const SHARE_LEVEL: bool>(
        &mut self,
        left: &mut f64,
        right: &mut f64,
        ext_key: Option<[f64; 2]>,
        c: &ProCControls,
        use_external: bool,
        peaks: &mut Peaks,
    ) {
        let Peaks {
            in_peak,
            out_peak,
            gr_extreme,
        } = peaks;
        let raw_in = [*left, *right];
        let delayed = self.lookahead.exchange(raw_in);
        let key = if use_external { ext_key.unwrap_or([0.0; 2]) } else { raw_in };
        let out = self.process_proc_core_frame::<SHARE_LEVEL>(delayed, key, c, use_external);
        *left = out[0];
        *right = out[1];
        in_peak[0] = in_peak[0].max(delayed[0].abs());
        in_peak[1] = in_peak[1].max(delayed[1].abs());
        out_peak[0] = out_peak[0].max(out[0].abs());
        out_peak[1] = out_peak[1].max(out[1].abs());
        for (ext, &red) in gr_extreme.iter_mut().zip(&self.meter.reduction_db) {
            if red.abs() >= ext.abs() {
                *ext = red;
            }
        }
    }
    fn finish_one_x(&mut self, c: &ProCControls, peaks: Peaks) {
        let Peaks {
            in_peak,
            out_peak,
            gr_extreme,
        } = peaks;
        let in_gain = self.cached_in_gain(self.smooth.map_or(c.input_gain_db, |s| s.input_gain_db));
        self.meter.input_db = [amp_to_db(in_peak[0] * in_gain), amp_to_db(in_peak[1] * in_gain)];
        self.meter.output_db = [amp_to_db(out_peak[0]), amp_to_db(out_peak[1])];
        self.meter.reduction_db = gr_extreme;
    }

    fn process_stereo_internal(&mut self, left: &mut [f64], right: &mut [f64], ext_key: Option<(&[f64], &[f64])>) {
        match self.config.model {
            Model::Generic(_) | Model::La2aGray(_) => {
                let mut heard = MeterSnapshot::default();
                for i in 0..left.len() {
                    let key = ext_key.map_or([left[i], right[i]], |(kl, kr)| [kl[i], kr[i]]);
                    [left[i], right[i]] = self.process_simple_frame([left[i], right[i]], key);
                    heard.raise(&self.meter);
                }
                if !left.is_empty() {
                    self.meter = heard;
                }
            }
            Model::ProC(c) => {
                let use_external = c.ducking || c.sc_source == SidechainSource::External;
                if self.oversampler.factor() == OversampleFactor::Off {
                    let mut peaks = Peaks::default();
                    for i in 0..left.len() {
                        self.one_x::<true>(
                            &mut left[i],
                            &mut right[i],
                            ext_key.map(|(l, r)| [l[i], r[i]]),
                            &c,
                            use_external,
                            &mut peaks,
                        );
                    }
                    if !left.is_empty() {
                        self.finish_one_x(&c, peaks);
                    }
                } else {
                    // Oversampled 2x/4x/8x path:
                    // 1. Capture undelayed sidechain key & apply base-rate lookahead to main audio.
                    // 2. Upsample BOTH delayed audio and undelayed key so lookahead lead is exact.
                    // 3. Process at effective_sr, then downsample back to base rate.
                    let n = left.len();
                    // Reuse oversampler's scratch buffers without allocating:
                    // When internal key + lookahead > 0, we need the undelayed input as key!
                    // Temporarily swap out oversampler via `core::mem::replace` (zero alloc) so
                    // the closure can mutably borrow `self`.
                    let mut os = core::mem::replace(&mut self.oversampler, StereoOversampler::empty());
                    // Bound stack space independently of the host block size.
                    const CHUNK: usize = 128;
                    let mut dry = [[0.0; 2]; CHUNK];
                    let mut blend = [1.0; CHUNK];
                    let factor = os.factor().ratio();
                    let mut undelayed_l = [0.0f64; CHUNK];
                    let mut undelayed_r = [0.0f64; CHUNK];
                    let mut in_peak = [0.0f64; 2];
                    let mut out_peak = [0.0f64; 2];
                    let mut gr_extreme = [0.0f64; 2];

                    let mut offset = 0;
                    while offset < n {
                        let len = (n - offset).min(CHUNK);
                        let l_chunk = &mut left[offset..offset + len];
                        let r_chunk = &mut right[offset..offset + len];
                        let need_internal_key = !use_external && self.lookahead.delay > 0;
                        if self.lookahead.delay > 0 {
                            for i in 0..len {
                                let raw = [l_chunk[i], r_chunk[i]];
                                undelayed_l[i] = raw[0];
                                undelayed_r[i] = raw[1];
                                let del = self.lookahead.exchange(raw);
                                l_chunk[i] = del[0];
                                r_chunk[i] = del[1];
                            }
                        }
                        for i in 0..len {
                            dry[i] = self.dry_alignment.exchange([l_chunk[i], r_chunk[i]]);
                            in_peak[0] = in_peak[0].max(l_chunk[i].abs());
                            in_peak[1] = in_peak[1].max(r_chunk[i].abs());
                        }
                        let chunk_key: Option<(&[f64], &[f64])> = if use_external {
                            ext_key.map(|(kl, kr)| (&kl[offset..offset + len], &kr[offset..offset + len]))
                        } else if need_internal_key {
                            Some((&undelayed_l[..len], &undelayed_r[..len]))
                        } else {
                            None
                        };
                        os.process_block(l_chunk, r_chunk, chunk_key, |os_l, os_r, os_key| {
                            for i in 0..os_l.len() {
                                let audio = [os_l[i], os_r[i]];
                                let key = match (use_external, os_key) {
                                    (true, Some((kl, kr))) => [kl[i], kr[i]],
                                    (true, None) => [0.0, 0.0],
                                    (false, Some((kl, kr))) => [kl[i], kr[i]],
                                    (false, None) => audio,
                                };
                                let out = self.process_proc_core_frame::<false>(audio, key, &c, use_external);
                                if i % factor == factor - 1
                                    && !c.sc_audition
                                    && let Some(sm) = self.smooth
                                {
                                    blend[i / factor] = self.mixes(&c, sm.mix).1;
                                    let gain = self.cached_in_gain(sm.input_gain_db);
                                    dry[i / factor][0] *= gain;
                                    dry[i / factor][1] *= gain;
                                }
                                os_l[i] = out[0];
                                os_r[i] = out[1];
                                for (ext, &red) in gr_extreme.iter_mut().zip(&self.meter.reduction_db) {
                                    if red.abs() >= ext.abs() {
                                        *ext = red;
                                    }
                                }
                            }
                        });
                        for i in 0..len {
                            if blend[i] != 1.0 {
                                l_chunk[i] = blend[i].mul_add(l_chunk[i] - dry[i][0], dry[i][0]);
                                r_chunk[i] = blend[i].mul_add(r_chunk[i] - dry[i][1], dry[i][1]);
                            }
                            out_peak[0] = out_peak[0].max(l_chunk[i].abs());
                            out_peak[1] = out_peak[1].max(r_chunk[i].abs());
                        }
                        offset += len;
                    }
                    self.oversampler = os;
                    if n > 0 {
                        let in_gain = self.cached_in_gain(self.smooth.map_or(c.input_gain_db, |s| s.input_gain_db));
                        self.meter.input_db = [amp_to_db(in_peak[0] * in_gain), amp_to_db(in_peak[1] * in_gain)];
                        self.meter.output_db = [amp_to_db(out_peak[0]), amp_to_db(out_peak[1])];
                        self.meter.reduction_db = gr_extreme;
                    }
                }
            }
        }
    }

    /// Process a mono buffer in-place.
    ///
    /// # Errors
    /// Returns [`Error::BlockTooLarge`] if `audio.len() > max_block_size`.
    pub fn process_mono(&mut self, audio: &mut [f64]) -> Result<(), Error> {
        if audio.len() > self.spec.max_block_size {
            return Err(Error::BlockTooLarge);
        }
        if matches!(self.config.model, Model::ProC(_)) && self.oversampler.factor() != OversampleFactor::Off {
            const CHUNK: usize = 128;
            let mut right_buf = [0.0f64; CHUNK];
            let mut offset = 0;
            while offset < audio.len() {
                let len = (audio.len() - offset).min(CHUNK);
                right_buf[..len].copy_from_slice(&audio[offset..offset + len]);
                self.process_stereo_internal(&mut audio[offset..offset + len], &mut right_buf[..len], None);
                offset += len;
            }
            return Ok(());
        }
        for sample in audio {
            *sample = self.process_frame([*sample, *sample])[0];
        }
        Ok(())
    }
}

#[inline]
fn amp_to_db(amp: f64) -> f64 {
    if amp <= 1e-6 { -120.0 } else { (20.0 * amp.log10()).max(-120.0) }
}

#[test]
fn settled_controls_follow_every_sample_across_automation_and_reset() {
    let spec = ProcessSpec::new(48000.0, 256).unwrap();
    let prepare = |threshold_db, ratio| {
        CompressorConfig::new(Model::ProC(ProCControls {
            threshold_db,
            ratio,
            auto_makeup: true,
            ..Default::default()
        }))
        .prepare(spec)
        .unwrap()
    };
    let mut cached = prepare(-12., 4.).processor();
    let mut direct = prepare(-12., 4.).processor();
    for settings in [None, Some(prepare(-23., f64::INFINITY)), Some(prepare(-8., 2.))] {
        if let Some(next) = settings {
            for processor in [&mut cached, &mut direct] {
                processor.apply(&next).unwrap();
            }
        }
        for i in 0..36000 {
            let x = (i % 31) as f64 / 32.;
            direct.settled = None;
            assert_eq!(cached.process_frame([x, -x]), direct.process_frame([x, -x]));
        }
        assert!(cached.settled.is_some());
    }
    cached.reset();
    assert!(cached.settled.is_none());
}

#[derive(Default)]
struct Peaks {
    in_peak: [f64; 2],
    out_peak: [f64; 2],
    gr_extreme: [f64; 2],
}

#[cfg(test)]
mod stereo_level_tests {
    use super::*;

    #[test]
    fn linked_vocal_matches_two_detectors_after_unlinking_and_relinking() {
        let spec = ProcessSpec::new(48_000., 256).unwrap();
        let mut config = CompressorConfig::new(Model::ProC(ProCControls {
            style: CompressionStyle::Vocal,
            ..Default::default()
        }));
        let make = || config.prepare(spec).unwrap().processor();
        let (mut a, mut b) = (make(), make());
        for link in [1., 0., 1., 0.25, 1.] {
            config.stereo_link = link;
            let next = config.prepare(spec).unwrap();
            a.apply(&next).unwrap();
            b.apply(&next).unwrap();
            let Model::ProC(c) = config.model else { unreachable!() };
            for n in 0..12_000 {
                let x = f64::from(n) * 0.07;
                let input = [x.sin() * 0.83, (x * 0.59).cos() * 0.12];
                let l = a.process_proc_core_frame::<true>(input, input, &c, false);
                let r = b.process_proc_core_frame::<false>(input, input, &c, false);
                assert_eq!(l.map(f64::to_bits), r.map(f64::to_bits));
                assert_eq!(a.meter(), b.meter());
            }
        }
    }
}
