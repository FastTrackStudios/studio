//! Typed configuration and validation for the multiband saturation engine
//! (`MultibandConfig` → `PreparedMultiband` → `MultibandProcessor`).

use core::fmt;

use saturation::{
    CrossoverMode, CrossoverSlope, DEFAULT_CROSSOVER_HZ, DEFAULT_STYLE_INDEX, MAX_BANDS, MAX_CROSSOVERS, MAX_MOD_SLOTS, MAX_MOD_SOURCES,
    OfflineOversampling, OversamplingFactor, STYLE_COUNT,
};

use super::crossover::CrossoverDesign;
use super::modulation::{ModSlotConfig, ModSourceConfig};
use super::prepared::PreparedMultiband;

/// Validation or processing error returned by the multiband engine.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MultibandError {
    InvalidSampleRate,
    InvalidBlockSize,
    InvalidBandCount,
    InvalidParameter,
    ChannelLengthMismatch,
    FilterDesignFailed,
}

impl fmt::Display for MultibandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSampleRate => write!(f, "sample rate must be finite and in [8000, 768000] Hz"),
            Self::InvalidBlockSize => write!(f, "max block size must be >= 1"),
            Self::InvalidBandCount => write!(f, "band count must be in 1..=6"),
            Self::InvalidParameter => write!(f, "configuration contains a non-finite parameter"),
            Self::ChannelLengthMismatch => write!(f, "left and right channel slice lengths differ"),
            Self::FilterDesignFailed => write!(f, "crossover filter design failed"),
        }
    }
}

impl std::error::Error for MultibandError {}

/// Host audio stream specification passed to [`MultibandConfig::prepare`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProcessSpec {
    pub sample_rate: f64,
    pub max_block_size: usize,
    /// When `true`, [`OfflineOversampling`] can upgrade the oversampling factor
    /// and filter steepness for offline renders / bounces.
    pub offline: bool,
}

impl ProcessSpec {
    /// Validate and construct a realtime processing spec.
    pub fn new(sample_rate: f64, max_block_size: usize) -> Result<Self, MultibandError> {
        if !sample_rate.is_finite() || !(8_000.0..=768_000.0).contains(&sample_rate) {
            return Err(MultibandError::InvalidSampleRate);
        }
        if max_block_size == 0 {
            return Err(MultibandError::InvalidBlockSize);
        }
        Ok(Self {
            sample_rate,
            max_block_size,
            offline: false,
        })
    }

    /// Mark this spec as an offline render / bounce pass.
    #[must_use]
    pub const fn with_offline(mut self, offline: bool) -> Self {
        self.offline = offline;
        self
    }
}

/// Configuration for a single frequency band.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BandConfig {
    /// Index into [`saturation::STYLES`] (in persisted order).
    pub style_index: usize,
    /// Drive `0.0..=1.0`.
    pub drive: f64,
    /// Level-following dynamics `-1.0..=1.0` (negative = downward, positive = upward).
    pub dynamics: f64,
    /// Post-shaper spectral tone tilt `-1.0..=1.0`.
    pub tone: f64,
    pub drive_pan: f64,
    pub pan: f64,
    pub eq_db: [f64; 4],
    /// Resonant feedback amount `0.0..=1.0`.
    pub feedback: f64,
    /// Feedback resonator center frequency in Hz (`10..20000`).
    pub fb_freq_hz: f64,
    /// Per-band dry/wet mix `0.0..=1.0`.
    pub mix: f64,
    /// Band output level in dB (`-96..+36`).
    pub level_db: f64,
    /// Per-band loudness-compensated auto-gain.
    pub auto_gain: bool,
    pub solo: bool,
    pub mute: bool,
    pub bypass: bool,
}

impl Default for BandConfig {
    fn default() -> Self {
        Self {
            style_index: DEFAULT_STYLE_INDEX,
            drive: 0.35,
            dynamics: 0.0,
            tone: 0.0,
            drive_pan: 0.,
            pan: 0.,
            eq_db: [0.; 4],
            feedback: 0.0,
            fb_freq_hz: 1_000.0,
            mix: 1.0,
            level_db: 0.0,
            auto_gain: false,
            solo: false,
            mute: false,
            bypass: false,
        }
    }
}

impl BandConfig {
    /// A completely clean/bypassed band useful for flat crossover tests.
    #[must_use]
    pub const fn clean() -> Self {
        Self {
            style_index: DEFAULT_STYLE_INDEX,
            drive: 0.0,
            dynamics: 0.0,
            tone: 0.0,
            drive_pan: 0.,
            pan: 0.,
            eq_db: [0.; 4],
            feedback: 0.0,
            fb_freq_hz: 1_000.0,
            mix: 0.0,
            level_db: 0.0,
            auto_gain: false,
            solo: false,
            mute: false,
            bypass: true,
        }
    }

    fn validate(&self) -> Result<(), MultibandError> {
        let finite = [
            self.drive,
            self.dynamics,
            self.tone,
            self.drive_pan,
            self.pan,
            self.feedback,
            self.fb_freq_hz,
            self.mix,
            self.level_db,
        ]
        .iter()
        .all(|v| v.is_finite());
        if !finite || !self.eq_db.iter().all(|v| v.is_finite()) {
            return Err(MultibandError::InvalidParameter);
        }
        Ok(())
    }
}

/// Complete typed configuration for the multiband Saturn-class saturator.
#[derive(Clone, Debug, PartialEq)]
pub struct MultibandConfig {
    /// Active band count in `1..=6`.
    pub band_count: usize,
    pub crossover_mode: CrossoverMode,
    pub crossover_slope: CrossoverSlope,
    /// Up to 5 crossover split points in Hz (first `band_count - 1` are active).
    pub split_slopes: [Option<CrossoverSlope>; MAX_CROSSOVERS],
    pub crossovers_hz: [f64; MAX_CROSSOVERS],
    pub oversampling: OversamplingFactor,
    pub offline_oversampling: OfflineOversampling,
    /// Global input gain in dB (`-36..+36`).
    pub input_db: f64,
    /// Global output gain in dB (`-36..+36`).
    pub output_db: f64,
    /// Global dry/wet mix `0.0..=1.0`.
    pub global_mix: f64,
    /// Global loudness-compensated auto-gain across the summed bands.
    pub global_auto_gain: bool,
    pub stereo: StereoConfig,
    pub bands: [BandConfig; MAX_BANDS],
    pub pads: [f64; 2 * saturation::multiband::PADS],
    pub mod_sources: [ModSourceConfig; MAX_MOD_SOURCES],
    pub mod_slots: [ModSlotConfig; MAX_MOD_SLOTS],
}

impl Default for MultibandConfig {
    fn default() -> Self {
        Self {
            band_count: 1,
            crossover_mode: CrossoverMode::MinimumPhase,
            crossover_slope: CrossoverSlope::Db24,
            split_slopes: [None; MAX_CROSSOVERS],
            crossovers_hz: DEFAULT_CROSSOVER_HZ,
            oversampling: OversamplingFactor::X4,
            offline_oversampling: OfflineOversampling::MatchRealtime,
            input_db: 0.0,
            output_db: 0.0,
            global_mix: 1.0,
            global_auto_gain: false,
            stereo: StereoConfig::default(),
            bands: [BandConfig::default(); MAX_BANDS],
            pads: [0.; 2 * saturation::multiband::PADS],
            mod_sources: core::array::from_fn(ModSourceConfig::default_for_slot),
            mod_slots: [ModSlotConfig::default(); MAX_MOD_SLOTS],
        }
    }
}

impl MultibandConfig {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn with_band_count(mut self, count: usize) -> Self {
        self.band_count = count.clamp(1, MAX_BANDS);
        self
    }

    /// Validate all fields and build an immutable [`PreparedMultiband`] ready
    /// to hand to the audio thread. All expensive filter/FFT design happens here.
    pub fn prepare(&self, spec: ProcessSpec) -> Result<PreparedMultiband, MultibandError> {
        ProcessSpec::new(spec.sample_rate, spec.max_block_size)?;
        if self
            .mod_sources
            .iter()
            .any(|s| !s.options.finite() || !s.rate_hz.is_finite() || !s.attack.is_finite() || !s.release.is_finite())
            || !self.pads.iter().all(|x| x.is_finite())
            || self.mod_slots.iter().any(|s| !s.depth.is_finite())
        {
            return Err(MultibandError::InvalidParameter);
        }
        if !(1..=MAX_BANDS).contains(&self.band_count) {
            return Err(MultibandError::InvalidBandCount);
        }
        if !self.stereo.input_pan.is_finite()
            || !self.stereo.output_pan.is_finite()
            || !self.input_db.is_finite()
            || !self.output_db.is_finite()
            || !self.global_mix.is_finite()
            || !self.crossovers_hz.iter().all(|v| v.is_finite())
        {
            return Err(MultibandError::InvalidParameter);
        }
        for band in &self.bands {
            band.validate()?;
        }

        let (effective_os, high_quality) = self.offline_oversampling.resolve(self.oversampling, spec.offline);
        let crossover = CrossoverDesign::with_slopes(
            spec.sample_rate,
            self.band_count,
            self.crossover_mode,
            self.split_slopes.map(|s| s.unwrap_or(self.crossover_slope)),
            self.crossovers_hz,
        )
        .map_err(|_| MultibandError::FilterDesignFailed)?;

        let mut bands = self.bands;
        for b in &mut bands {
            b.style_index = b.style_index.min(STYLE_COUNT - 1);
            b.drive = b.drive.clamp(0.0, 1.0);
            b.dynamics = b.dynamics.clamp(-1.0, 1.0);
            b.tone = b.tone.clamp(-1.0, 1.0);
            b.feedback = b.feedback.clamp(0.0, 1.0);
            b.fb_freq_hz = b.fb_freq_hz.clamp(10.0, (spec.sample_rate * 0.45).max(200.0));
            b.mix = b.mix.clamp(0.0, 1.0);
            b.level_db = b.level_db.clamp(-96.0, 36.0);
        }

        Ok(PreparedMultiband {
            spec,
            band_count: self.band_count,
            crossover,
            effective_os,
            high_quality,
            input_db: self.input_db.clamp(-36.0, 36.0),
            output_db: self.output_db.clamp(-36.0, 36.0),
            global_mix: self.global_mix.clamp(0.0, 1.0),
            global_auto_gain: self.global_auto_gain,
            stereo: self.stereo,
            bands,
            pads: self.pads,
            mod_sources: self.mod_sources,
            mod_slots: self.mod_slots,
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StereoConfig {
    pub mid_side: bool,
    pub input_pan: f64,
    pub output_pan: f64,
    pub unrestricted: bool,
    pub bypass: bool,
}
