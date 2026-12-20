//! Multiband saturation and modulation contract types, ranges, and parameter
//! definitions (Saturn 2 feature parity).
//!
//! All types here are pure data (`#![no_std]`): no DSP state, no UI widgets.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use parameters::{Parameter, ParameterId, Taper, Unit};

use crate::styles::{DEFAULT_STYLE_INDEX, STYLES};

/// Maximum number of frequency bands.
pub const MAX_BANDS: usize = 6;

/// Maximum number of crossover split points (`MAX_BANDS - 1`).
pub const MAX_CROSSOVERS: usize = MAX_BANDS - 1;

/// Default crossover frequencies spanning the full audio spectrum.
pub const DEFAULT_CROSSOVER_HZ: [f64; MAX_CROSSOVERS] = [120.0, 450.0, 1_600.0, 5_000.0, 12_000.0];

/// Minimum and maximum crossover frequency in Hz.
pub const MIN_CROSSOVER_HZ: f64 = 20.0;
pub const MAX_CROSSOVER_HZ: f64 = 20_000.0;

/// Number of configurable modulation sources.
pub const MAX_MOD_SOURCES: usize = 8;

/// Number of modulation routing matrix slots.
pub const MAX_MOD_SLOTS: usize = 50;

/// Number of musical note values (matches `dsp_core::time::MusicalTime::COUNT`).
pub const NOTE_VALUE_COUNT: usize = 21;

/// Default musical note index: `"1/4"` (quarter note).
pub const DEFAULT_NOTE_INDEX: usize = 6;

/// Musical note value labels in `dsp_core::time::MusicalTime::ALL` order.
/// Tempo-synced modulation rates always use these musical values, never ms.
pub const NOTE_VALUE_LABELS: [&str; NOTE_VALUE_COUNT] = [
    "1/1", "1/1D", "1/1T", "1/2", "1/2D", "1/2T", "1/4", "1/4D", "1/4T", "1/8", "1/8D", "1/8T", "1/16", "1/16D", "1/16T", "1/32", "1/32D",
    "1/32T", "1/64", "1/64D", "1/64T",
];

/// Band count choice labels (`1` through `6`).
pub const BAND_COUNT_LABELS: &[&str] = &["1", "2", "3", "4", "5", "6"];

/// Crossover filter phase architecture.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(u8)]
pub enum CrossoverMode {
    /// Zero-latency minimum-phase Linkwitz-Riley / Butterworth crossover with
    /// exact allpass phase alignment across all bands.
    #[default]
    MinimumPhase = 0,
    /// Linear-phase partitioned-FFT FIR crossover with zero phase distortion
    /// and exact machine-precision flat sum.
    LinearPhase = 1,
}

impl CrossoverMode {
    pub const LABELS: &'static [&'static str] = &["Minimum Phase", "Linear Phase"];

    #[must_use]
    pub const fn from_index(index: usize) -> Self {
        match index {
            1 => Self::LinearPhase,
            _ => Self::MinimumPhase,
        }
    }
}

/// Crossover roll-off slope per octave.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(u8)]
pub enum CrossoverSlope {
    Db6 = 0,
    Db12 = 1,
    #[default]
    Db24 = 2,
    Db36 = 3,
    Db48 = 4,
}

impl CrossoverSlope {
    pub const LABELS: &'static [&'static str] = &["6 dB/oct", "12 dB/oct", "24 dB/oct", "36 dB/oct", "48 dB/oct"];

    #[must_use]
    pub const fn from_index(index: usize) -> Self {
        match index {
            0 => Self::Db6,
            1 => Self::Db12,
            3 => Self::Db36,
            4 => Self::Db48,
            _ => Self::Db24,
        }
    }

    /// Filter order per band edge (1, 2, 4, 6, or 8).
    #[must_use]
    pub const fn order(self) -> usize {
        match self {
            Self::Db6 => 1,
            Self::Db12 => 2,
            Self::Db24 => 4,
            Self::Db36 => 6,
            Self::Db48 => 8,
        }
    }

    /// Slope in dB/oct.
    #[must_use]
    pub const fn db_per_oct(self) -> u32 {
        match self {
            Self::Db6 => 6,
            Self::Db12 => 12,
            Self::Db24 => 24,
            Self::Db36 => 36,
            Self::Db48 => 48,
        }
    }
}

/// Realtime oversampling factor.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(u8)]
pub enum OversamplingFactor {
    Off = 0,
    X2 = 1,
    #[default]
    X4 = 2,
    X8 = 3,
    X16 = 4,
    X32 = 5,
}

impl OversamplingFactor {
    pub const LABELS: &'static [&'static str] = &["Off (1x)", "2x", "4x", "8x", "16x", "32x"];

    #[must_use]
    pub const fn from_index(index: usize) -> Self {
        match index {
            0 => Self::Off,
            1 => Self::X2,
            3 => Self::X8,
            4 => Self::X16,
            5 => Self::X32,
            _ => Self::X4,
        }
    }

    /// Integer oversampling multiplier (1, 2, 4, 8, 16, or 32).
    #[must_use]
    pub const fn factor(self) -> usize {
        match self {
            Self::Off => 1,
            Self::X2 => 2,
            Self::X4 => 4,
            Self::X8 => 8,
            Self::X16 => 16,
            Self::X32 => 32,
        }
    }

    /// Number of cascaded 2× halfband stages (0..=5).
    #[must_use]
    pub const fn stages(self) -> usize {
        match self {
            Self::Off => 0,
            Self::X2 => 1,
            Self::X4 => 2,
            Self::X8 => 3,
            Self::X16 => 4,
            Self::X32 => 5,
        }
    }
}

/// Optional higher-quality oversampling override used exclusively during
/// offline rendering / bounce.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(u8)]
pub enum OfflineOversampling {
    /// Use the same oversampling factor and filter quality as realtime playback.
    #[default]
    MatchRealtime = 0,
    /// Minimum 4× oversampling with high-rejection steep FIR halfband filters.
    X4Hq = 1,
    /// Minimum 8× oversampling with high-rejection steep FIR halfband filters.
    X8Hq = 2,
    /// 16× oversampling with high-rejection steep FIR halfband filters.
    X16Hq = 3,
    X32Hq = 4,
}

impl OfflineOversampling {
    pub const LABELS: &'static [&'static str] = &["Match Realtime", "4x HQ", "8x HQ", "16x HQ", "32x HQ"];

    #[must_use]
    pub const fn from_index(index: usize) -> Self {
        match index {
            1 => Self::X4Hq,
            2 => Self::X8Hq,
            3 => Self::X16Hq,
            4 => Self::X32Hq,
            _ => Self::MatchRealtime,
        }
    }

    /// Resolve effective `(factor, high_quality)` for a render pass.
    #[must_use]
    pub const fn resolve(self, realtime: OversamplingFactor, is_offline: bool) -> (OversamplingFactor, bool) {
        if !is_offline {
            return (realtime, false);
        }
        match self {
            Self::MatchRealtime => (realtime, false),
            Self::X4Hq => {
                let f = if realtime.factor() > 4 { realtime } else { OversamplingFactor::X4 };
                (f, true)
            }
            Self::X8Hq => {
                let f = if realtime.factor() > 8 { realtime } else { OversamplingFactor::X8 };
                (f, true)
            }
            Self::X16Hq => (
                if realtime.factor() > 16 {
                    realtime
                } else {
                    OversamplingFactor::X16
                },
                true,
            ),
            Self::X32Hq => (OversamplingFactor::X32, true),
        }
    }
}

/// Kind of modulation source occupying one of the [`MAX_MOD_SOURCES`] slots.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(u8)]
pub enum ModSourceKind {
    #[default]
    Xlfo = 0,
    EnvelopeGenerator = 1,
    EnvelopeFollower = 2,
    Midi = 3,
}

impl ModSourceKind {
    pub const LABELS: &'static [&'static str] = &["XLFO", "Env Gen", "Env Follower", "MIDI"];

    #[must_use]
    pub const fn from_index(index: usize) -> Self {
        match index {
            1 => Self::EnvelopeGenerator,
            2 => Self::EnvelopeFollower,
            3 => Self::Midi,
            _ => Self::Xlfo,
        }
    }

    /// Default source kind for slot `index` (`0..MAX_MOD_SOURCES`).
    #[must_use]
    pub const fn default_for_slot(index: usize) -> Self {
        match index {
            0 | 1 => Self::Xlfo,
            2 => Self::EnvelopeGenerator,
            3 => Self::EnvelopeFollower,
            _ => Self::Midi,
        }
    }
}

/// XLFO waveform / step-pattern shape.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(u8)]
pub enum XlfoWave {
    #[default]
    Sine = 0,
    Triangle = 1,
    SawUp = 2,
    SawDown = 3,
    Square = 4,
    SampleHold = 5,
    Step16 = 6,
}

impl XlfoWave {
    pub const LABELS: &'static [&'static str] = &["Sine", "Triangle", "Saw Up", "Saw Down", "Square", "Random S&H", "16-Step"];

    #[must_use]
    pub const fn from_index(index: usize) -> Self {
        match index {
            1 => Self::Triangle,
            2 => Self::SawUp,
            3 => Self::SawDown,
            4 => Self::Square,
            5 => Self::SampleHold,
            6 => Self::Step16,
            _ => Self::Sine,
        }
    }
}

/// MIDI modulation source type when a modulation slot uses [`ModSourceKind::Midi`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(u8)]
pub enum MidiSourceKind {
    #[default]
    Velocity = 0,
    Pitch = 1,
    ModWheel = 2,
    Aftertouch = 3,
    PitchBend = 4,
    Controller = 5,
}

impl MidiSourceKind {
    pub const LABELS: &'static [&'static str] = &["Velocity", "Pitch", "Mod Wheel", "Aftertouch", "Pitch Bend", "Control change"];

    #[must_use]
    pub const fn from_index(index: usize) -> Self {
        match index {
            1 => Self::Pitch,
            2 => Self::ModWheel,
            3 => Self::Aftertouch,
            4 => Self::PitchBend,
            5 => Self::Controller,
            _ => Self::Velocity,
        }
    }

    /// Default MIDI sub-source for slot `index`.
    #[must_use]
    pub const fn default_for_slot(index: usize) -> usize {
        match index {
            4 => Self::Velocity as usize,
            5 => Self::ModWheel as usize,
            6 => Self::Pitch as usize,
            7 => Self::Aftertouch as usize,
            _ => 0,
        }
    }
}

/// Per-band modulatable parameter kind.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum BandModParam {
    Drive = 0,
    Dynamics = 1,
    Tone = 2,
    Feedback = 3,
    FeedbackFreq = 4,
    Mix = 5,
    Level = 6,
}

impl BandModParam {
    pub const COUNT: usize = 7;
    pub const ALL: [Self; Self::COUNT] = [
        Self::Drive,
        Self::Dynamics,
        Self::Tone,
        Self::Feedback,
        Self::FeedbackFreq,
        Self::Mix,
        Self::Level,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Drive => "Drive",
            Self::Dynamics => "Dynamics",
            Self::Tone => "Tone",
            Self::Feedback => "Feedback",
            Self::FeedbackFreq => "FB Freq",
            Self::Mix => "Mix",
            Self::Level => "Level",
        }
    }
}

/// Modulation destination target: any global, crossover, or per-band parameter.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ModTarget {
    #[default]
    None,
    SourceControl {
        source: usize,
        control: usize,
    },
    PadAxis(usize),
    InputPan,
    OutputPan,
    Color {
        band: usize,
        control: usize,
    },
    GlobalMix,
    GlobalInput,
    GlobalOutput,
    CrossoverFreq(usize),
    SourceRate(usize),
    SourceAttack(usize),
    SourceRelease(usize),
    RouteDepth(usize),
    Band {
        band: usize,
        param: BandModParam,
    },
}

impl ModTarget {
    /// Total number of selectable modulation targets.
    const SOURCES: usize = 1 + 3 + MAX_CROSSOVERS + MAX_BANDS * BandModParam::COUNT;
    const DEPTHS: usize = Self::SOURCES + 3 * MAX_MOD_SOURCES;
    const COLORS: usize = Self::DEPTHS + MAX_MOD_SLOTS;
    const OPTIONS: usize = Self::COLORS + 6 * MAX_BANDS + 2;
    pub const SOURCE_CONTROLS: [&str; 11] = [
        "Delay",
        "Hold",
        "Decay",
        "Sustain",
        "Threshold",
        "Randomness",
        "Rate offset",
        "Balance",
        "Attack slope",
        "Decay slope",
        "Release slope",
    ];
    const AXES: usize = Self::OPTIONS + MAX_MOD_SOURCES * 6;
    const SHAPES: usize = Self::AXES + 2 * PADS;
    pub const COUNT: usize = Self::SHAPES + 5 * MAX_MOD_SOURCES;

    /// Convert a flat target index (`0..ModTarget::COUNT`) into a [`ModTarget`].
    #[must_use]
    pub const fn from_index(index: usize) -> Self {
        match index {
            0 => Self::None,
            1 => Self::GlobalMix,
            2 => Self::GlobalInput,
            3 => Self::GlobalOutput,
            4..=8 => Self::CrossoverFreq(index - 4),
            i if i < Self::SOURCES => {
                let rel = i - 9;
                let band = rel / BandModParam::COUNT;
                let param = BandModParam::ALL[rel % BandModParam::COUNT];
                Self::Band { band, param }
            }
            i if i < Self::DEPTHS => {
                let n = (i - Self::SOURCES) / 3;
                match (i - Self::SOURCES) % 3 {
                    0 => Self::SourceRate(n),
                    1 => Self::SourceAttack(n),
                    _ => Self::SourceRelease(n),
                }
            }
            i if i < Self::COLORS => Self::RouteDepth(i - Self::DEPTHS),
            i if i < Self::OPTIONS - 2 => Self::Color {
                band: (i - Self::COLORS) / 6,
                control: (i - Self::COLORS) % 6,
            },
            i if i == Self::OPTIONS - 2 => Self::InputPan,
            i if i == Self::OPTIONS - 1 => Self::OutputPan,
            i if i < Self::AXES => Self::SourceControl {
                source: (i - Self::OPTIONS) / 6,
                control: (i - Self::OPTIONS) % 6,
            },
            i if i < Self::SHAPES => Self::PadAxis(i - Self::AXES),
            i if i < Self::COUNT => Self::SourceControl {
                source: (i - Self::SHAPES) / 5,
                control: 6 + (i - Self::SHAPES) % 5,
            },
            _ => Self::None,
        }
    }

    /// Convert a [`ModTarget`] back to its flat index.
    #[must_use]
    pub const fn to_index(self) -> usize {
        match self {
            Self::None => 0,
            Self::SourceControl { source, control } if control >= 6 => Self::SHAPES + source * 5 + control - 6,
            Self::SourceControl { source, control } => Self::OPTIONS + 6 * source + control,
            Self::PadAxis(i) => Self::AXES + i,
            Self::InputPan => Self::OPTIONS - 2,
            Self::OutputPan => Self::OPTIONS - 1,
            Self::Color { band, control } => Self::COLORS + band * 6 + control,
            Self::GlobalMix => 1,
            Self::GlobalInput => 2,
            Self::GlobalOutput => 3,
            Self::CrossoverFreq(c) => 4 + c,
            Self::SourceRate(i) => Self::SOURCES + 3 * i,
            Self::SourceAttack(i) => Self::SOURCES + 3 * i + 1,
            Self::SourceRelease(i) => Self::SOURCES + 3 * i + 2,
            Self::RouteDepth(i) => Self::DEPTHS + i,
            Self::Band { band, param } => 9 + band * BandModParam::COUNT + param as usize,
        }
    }

    /// Human-readable label for UI pickers and parameter text.
    #[must_use]
    pub fn label(self) -> String {
        match self {
            Self::None => String::from("Off"),
            Self::SourceControl { source, control } => format!("Source {} {}", source + 1, Self::SOURCE_CONTROLS[control]),
            Self::PadAxis(i) => format!("Pad {} {}", 1 + i / 2, if i % 2 == 0 { "X" } else { "Y" }),
            Self::InputPan => String::from("Input balance"),
            Self::OutputPan => String::from("Output balance"),
            Self::Color { band, control } => format!("Band {} {}", band + 1, COLOR_LABELS[control]),
            Self::GlobalMix => String::from("Global Mix"),
            Self::SourceRate(i) => format!("Source {} Free Rate", i + 1),
            Self::SourceAttack(i) => format!("Source {} Attack / Phase", i + 1),
            Self::SourceRelease(i) => format!("Source {} Release / Glide", i + 1),
            Self::RouteDepth(i) => format!("Slot {} Depth", i + 1),
            Self::GlobalInput => String::from("Global Input"),
            Self::GlobalOutput => String::from("Global Output"),
            Self::CrossoverFreq(c) => format!("Crossover {} Freq", c + 1),
            Self::Band { band, param } => format!("Band {} {}", band + 1, param.label()),
        }
    }

    /// All target labels in index order.
    #[must_use]
    pub fn all_labels() -> Vec<String> {
        (0..Self::COUNT).map(|i| Self::from_index(i).label()).collect()
    }
}

/// Parameter ID bases for multiband and modulation controls.
pub mod id {
    // Global multiband controls (10 + 5 crossovers = 15)
    pub const MB_ENABLED: &str = "mb_enabled";
    pub const MB_BAND_COUNT: &str = "mb_band_count";
    pub const MB_XOVER_MODE: &str = "mb_xover_mode";
    pub const MB_XOVER_SLOPE: &str = "mb_xover_slope";
    pub const MB_OVERSAMPLE: &str = "mb_oversample";
    pub const MB_OFFLINE_OS: &str = "mb_offline_os";
    pub const MB_INPUT: &str = "mb_input";
    pub const MB_OUTPUT: &str = "mb_output";
    pub const MB_MIX: &str = "mb_mix";
    pub const MB_AUTO_GAIN: &str = "mb_auto_gain";
    pub const MB_XOVER_FREQ: &str = "mb_xover";

    // Per-band controls (12 per band × 6 = 72)
    pub const BAND_STYLE: &str = "mb_style";
    pub const BAND_DRIVE: &str = "mb_drive";
    pub const BAND_DYNAMICS: &str = "mb_dynamics";
    pub const BAND_TONE: &str = "mb_tone";
    pub const BAND_FEEDBACK: &str = "mb_feedback";
    pub const BAND_FB_FREQ: &str = "mb_fb_freq";
    pub const BAND_MIX: &str = "mb_mix";
    pub const BAND_LEVEL: &str = "mb_level";
    pub const BAND_AUTO_GAIN: &str = "mb_auto_gain";
    pub const BAND_SOLO: &str = "mb_solo";
    pub const BAND_MUTE: &str = "mb_mute";
    pub const BAND_BYPASS: &str = "mb_bypass";

    // Modulation sources (7 per source × 8 = 56)
    pub const MOD_KIND: &str = "mod_kind";
    pub const MOD_SYNC: &str = "mod_sync";
    pub const MOD_NOTE: &str = "mod_note";
    pub const MOD_RATE: &str = "mod_rate";
    pub const MOD_MODE: &str = "mod_mode";
    pub const MOD_ATTACK: &str = "mod_attack";
    pub const MOD_RELEASE: &str = "mod_release";

    // Modulation routing matrix (3 per slot × 16 = 48)
    pub const MOD_SRC: &str = "mod_src";
    pub const MOD_TARGET: &str = "mod_target";
    pub const MOD_DEPTH: &str = "mod_depth";
}

/// Counts for computing stable parameter indices.
pub const MB_GLOBAL_PARAMETERS: usize = 10 + MAX_CROSSOVERS;
pub const MB_BAND_PARAMETERS: usize = 12;
pub const MOD_SOURCE_PARAMETERS: usize = 7;
pub const MOD_SLOT_PARAMETERS: usize = 3;

/// Total number of multiband + modulation parameters appended after the legacy stage.
pub const MASTER: usize =
    MB_GLOBAL_PARAMETERS + MAX_BANDS * MB_BAND_PARAMETERS + MAX_MOD_SOURCES * MOD_SOURCE_PARAMETERS + MAX_MOD_SLOTS * MOD_SLOT_PARAMETERS;

pub const SPLIT_SLOPES: usize = MASTER + 5;
pub const COLOR: usize = SPLIT_SLOPES + MAX_CROSSOVERS;
pub const COLOR_LABELS: [&str; 6] = ["Drive pan", "Level pan", "Bass", "Mid", "Treble", "Presence"];
pub const SLOT_FLAGS: usize = COLOR + MAX_BANDS * 6;
pub const SOURCE_OPTIONS: usize = SLOT_FLAGS + 2 * MAX_MOD_SLOTS;
pub const STEP_DEFAULTS: [f64; 16] = [
    1.0, -0.4, 0.2, -0.6, 0.8, -0.2, 0.5, -0.8, 0.9, -0.3, 0.4, -0.5, 0.7, 0.1, -0.7, 0.3,
];
pub const SOURCE_STRIDE: usize = 28;
pub const XY: usize = SOURCE_OPTIONS + SOURCE_STRIDE * MAX_MOD_SOURCES;
pub const PADS: usize = 6;
pub const STEP_OPTIONS: usize = XY + 3 * PADS;
pub const SOURCE_SHAPE: usize = STEP_OPTIONS + MAX_MOD_SOURCES * 48;
pub const SHAPE_STRIDE: usize = 7;
pub const MULTIBAND_PARAMETER_COUNT: usize = SOURCE_SHAPE + MAX_MOD_SOURCES * SHAPE_STRIDE;

/// Build a 1-indexed multiband band / crossover / mod parameter id (e.g. `mb_drive_1`).
#[must_use]
pub fn indexed_id(base: &str, index: usize) -> String {
    format!("{base}_{}", index + 1)
}

/// Skew factor matching logarithmic frequency feel (same as `eq`/`saturation` emphasis).
const FREQ_SKEW: f64 = 0.25;
/// Skew factor for LFO free rate (0.02..40 Hz).
const RATE_SKEW: f64 = 0.30;

fn pid(base: &str, index: usize) -> ParameterId {
    ParameterId::Name(indexed_id(base, index))
}

/// Build all multiband + modulation parameter descriptors in canonical order.
#[must_use]
pub fn multiband_parameters() -> Vec<Parameter> {
    let style_names: Vec<&str> = STYLES.iter().map(|s| s.name).collect();
    let target_strings = ModTarget::all_labels();
    let target_refs: Vec<&str> = target_strings.iter().map(String::as_str).collect();
    let source_labels: [&str; MAX_MOD_SOURCES + PADS * 2] = [
        "Source 1", "Source 2", "Source 3", "Source 4", "Source 5", "Source 6", "Source 7", "Source 8", "Pad 1 X", "Pad 1 Y", "Pad 2 X",
        "Pad 2 Y", "Pad 3 X", "Pad 3 Y", "Pad 4 X", "Pad 4 Y", "Pad 5 X", "Pad 5 Y", "Pad 6 X", "Pad 6 Y",
    ];
    let mut mode_labels = XlfoWave::LABELS.to_vec();
    mode_labels.extend(["Input", "Side chain"]);

    let mut out = Vec::with_capacity(MULTIBAND_PARAMETER_COUNT);

    // ── Global Multiband Controls ────────────────────────────────────────
    out.push(Parameter::toggle(id::MB_ENABLED, "Multiband Mode", false));
    out.push(Parameter {
        default: 0.0,
        ..Parameter::choice(id::MB_BAND_COUNT, "Band Count", BAND_COUNT_LABELS)
    });
    out.push(Parameter {
        default: CrossoverMode::MinimumPhase as u8 as f64,
        ..Parameter::choice(id::MB_XOVER_MODE, "Crossover Mode", CrossoverMode::LABELS)
    });
    out.push(Parameter {
        default: CrossoverSlope::Db24 as u8 as f64,
        ..Parameter::choice(id::MB_XOVER_SLOPE, "Crossover Slope", CrossoverSlope::LABELS)
    });
    out.push(Parameter {
        default: OversamplingFactor::X4 as u8 as f64,
        ..Parameter::choice(id::MB_OVERSAMPLE, "Oversampling", OversamplingFactor::LABELS)
    });
    out.push(Parameter {
        default: OfflineOversampling::MatchRealtime as u8 as f64,
        ..Parameter::choice(id::MB_OFFLINE_OS, "Offline Quality", OfflineOversampling::LABELS)
    });
    out.push(Parameter::new(id::MB_INPUT, "MB Input", Unit::Decibels, -36.0, 36.0, 0.0));
    out.push(Parameter::new(id::MB_OUTPUT, "MB Output", Unit::Decibels, -36.0, 36.0, 0.0));
    out.push(Parameter::new(id::MB_MIX, "Global Mix", Unit::Percent, 0.0, 1.0, 1.0));
    out.push(Parameter::toggle(id::MB_AUTO_GAIN, "Global Auto-Gain", false));

    for (i, default_hz) in DEFAULT_CROSSOVER_HZ.into_iter().enumerate() {
        out.push(
            Parameter::new(
                pid(id::MB_XOVER_FREQ, i),
                format!("Crossover {} Freq", i + 1),
                Unit::Hertz,
                MIN_CROSSOVER_HZ,
                MAX_CROSSOVER_HZ,
                default_hz,
            )
            .with_taper(Taper::Skewed { factor: FREQ_SKEW }),
        );
    }

    // ── Per-Band Controls (6 bands × 12 params) ──────────────────────────
    for b in 0..MAX_BANDS {
        let n = b + 1;
        out.push(Parameter {
            default: DEFAULT_STYLE_INDEX as f64,
            ..Parameter::choice(pid(id::BAND_STYLE, b), format!("Band {n} Style"), &style_names)
        });
        out.push(Parameter::new(
            pid(id::BAND_DRIVE, b),
            format!("Band {n} Drive"),
            Unit::Percent,
            0.0,
            1.0,
            0.35,
        ));
        out.push(Parameter::new(
            pid(id::BAND_DYNAMICS, b),
            format!("Band {n} Dynamics"),
            Unit::Percent,
            -1.0,
            1.0,
            0.0,
        ));
        out.push(Parameter::new(
            pid(id::BAND_TONE, b),
            format!("Band {n} Tone"),
            Unit::Percent,
            -1.0,
            1.0,
            0.0,
        ));
        out.push(Parameter::new(
            pid(id::BAND_FEEDBACK, b),
            format!("Band {n} Feedback"),
            Unit::Percent,
            0.0,
            1.0,
            0.0,
        ));
        out.push(
            Parameter::new(
                pid(id::BAND_FB_FREQ, b),
                format!("Band {n} FB Freq"),
                Unit::Hertz,
                10.0,
                MAX_CROSSOVER_HZ,
                250.0,
            )
            .with_taper(Taper::Skewed { factor: FREQ_SKEW }),
        );
        out.push(Parameter::new(
            pid(id::BAND_MIX, b),
            format!("Band {n} Mix"),
            Unit::Percent,
            0.0,
            1.0,
            1.0,
        ));
        out.push(Parameter::new(
            pid(id::BAND_LEVEL, b),
            format!("Band {n} Level"),
            Unit::Decibels,
            -96.0,
            36.0,
            0.0,
        ));
        out.push(Parameter::toggle(pid(id::BAND_AUTO_GAIN, b), format!("Band {n} Auto-Gain"), false));
        out.push(Parameter::toggle(pid(id::BAND_SOLO, b), format!("Band {n} Solo"), false));
        out.push(Parameter::toggle(pid(id::BAND_MUTE, b), format!("Band {n} Mute"), false));
        out.push(Parameter::toggle(pid(id::BAND_BYPASS, b), format!("Band {n} Bypass"), false));
    }

    // ── Modulation Sources (8 sources × 7 params) ────────────────────────
    for s in 0..MAX_MOD_SOURCES {
        let n = s + 1;
        let default_kind = ModSourceKind::default_for_slot(s);
        let default_mode = match default_kind {
            ModSourceKind::Midi => MidiSourceKind::default_for_slot(s) as f64,
            _ => 0.0,
        };
        out.push(Parameter {
            default: default_kind as u8 as f64,
            ..Parameter::choice(pid(id::MOD_KIND, s), format!("Mod {n} Source"), ModSourceKind::LABELS)
        });
        out.push(Parameter::toggle(pid(id::MOD_SYNC, s), format!("Mod {n} Sync"), true));
        out.push(Parameter {
            default: DEFAULT_NOTE_INDEX as f64,
            ..Parameter::choice(pid(id::MOD_NOTE, s), format!("Mod {n} Note"), &NOTE_VALUE_LABELS)
        });
        out.push(
            Parameter::new(pid(id::MOD_RATE, s), format!("Mod {n} Rate"), Unit::Hertz, 0.02, 40.0, 1.0)
                .with_taper(Taper::Skewed { factor: RATE_SKEW }),
        );
        out.push(Parameter {
            default: default_mode,
            ..Parameter::choice(pid(id::MOD_MODE, s), format!("Mod {n} Mode"), &mode_labels)
        });
        out.push(Parameter::new(
            pid(id::MOD_ATTACK, s),
            format!("Mod {n} Attack / Phase"),
            Unit::Percent,
            0.0,
            1.0,
            0.15,
        ));
        out.push(Parameter::new(
            pid(id::MOD_RELEASE, s),
            format!("Mod {n} Release / Glide"),
            Unit::Percent,
            0.0,
            1.0,
            0.35,
        ));
    }

    // ── Modulation Routing Matrix (50 slots × 3 params) ──────────────────
    for r in 0..MAX_MOD_SLOTS {
        let n = r + 1;
        out.push(Parameter {
            default: (r % MAX_MOD_SOURCES) as f64,
            ..Parameter::choice(pid(id::MOD_SRC, r), format!("Slot {n} Source"), &source_labels)
        });
        out.push(Parameter {
            default: 0.0,
            ..Parameter::choice(pid(id::MOD_TARGET, r), format!("Slot {n} Target"), &target_refs)
        });
        out.push(Parameter::new(
            pid(id::MOD_DEPTH, r),
            format!("Slot {n} Depth"),
            Unit::Percent,
            -1.0,
            1.0,
            0.0,
        ));
    }

    out.push(Parameter::choice("mb_channels", "Channels", &["Left / Right", "Mid / Side"]));
    out.push(Parameter::new("mb_input_pan", "Input balance", Unit::Percent, -1., 1., 0.));
    out.push(Parameter::new("mb_output_pan", "Output balance", Unit::Percent, -1., 1., 0.));
    out.push(Parameter::toggle("mb_unrestricted", "Unrestricted feedback", false));
    out.push(Parameter::toggle("mb_bypass", "Bypass all", false));
    for i in 0..MAX_CROSSOVERS {
        out.push(Parameter::choice(
            pid("mb_slope", i),
            format!("Split {} slope", i + 1),
            &["Global", "6 dB/oct", "12 dB/oct", "24 dB/oct", "36 dB/oct", "48 dB/oct"],
        ));
    }
    for b in 0..MAX_BANDS {
        for (i, name) in ["drive_pan", "level_pan", "bass", "mid", "treble", "presence"].iter().enumerate() {
            let (unit, limit) = if i < 2 { (Unit::Percent, 1.) } else { (Unit::Decibels, 24.) };
            out.push(Parameter::new(
                pid(&format!("mb_{name}"), b),
                format!("Band {} {}", b + 1, COLOR_LABELS[i]),
                unit,
                -limit,
                limit,
                0.,
            ));
        }
    }
    for i in 0..MAX_MOD_SLOTS {
        out.push(Parameter::toggle(pid("mod_bypass", i), format!("Slot {} Bypass", i + 1), false));
        out.push(Parameter::toggle(pid("mod_invert", i), format!("Slot {} Invert", i + 1), false));
    }
    for i in 0..MAX_MOD_SOURCES {
        let n = i + 1;
        let mut add = |key: &str, label: &str, unit, min, max, default| {
            out.push(Parameter::new(pid(key, i), format!("Mod {n} {label}"), unit, min, max, default))
        };
        for (j, v) in STEP_DEFAULTS.into_iter().enumerate() {
            add(
                &format!("mod_step_{}", j + 1),
                &format!("Step {}", j + 1),
                Unit::Percent,
                -1.,
                1.,
                v,
            );
        }
        add("mod_length", "Steps", Unit::Number { decimals: 0 }, 1., 16., 16.);
        add("mod_cc", "Controller", Unit::Number { decimals: 0 }, 0., 127., 1.);
        add("mod_delay", "Delay", Unit::Milliseconds, 0., 2000., 0.);
        add("mod_hold", "Hold", Unit::Milliseconds, 0., 2000., 0.);
        add("mod_decay", "Decay", Unit::Milliseconds, 0., 2000., 120.);
        add("mod_sustain", "Sustain", Unit::Percent, 0., 1., 1.);
        add("mod_threshold", "Threshold", Unit::Decibels, -72., 0., -18.);
        out.push(Parameter::toggle(pid("mod_transients", i), format!("Mod {n} Transients"), false));
        out.push(Parameter::choice(
            pid("mod_trigger", i),
            format!("Mod {n} MIDI trigger"),
            &["Off", "Retrigger", "Legato"],
        ));
        out.push(Parameter::choice(
            pid("mod_curve", i),
            format!("Mod {n} Response"),
            &["Linear", "Square", "Square root", "S curve", "Inverse", "Switch"],
        ));
        out.push(Parameter::toggle(pid("mod_neutral", i), format!("Mod {n} Neutral sustain"), false));
        out.push(Parameter::new(
            pid("mod_random", i),
            format!("Mod {n} Randomness"),
            Unit::Percent,
            0.,
            1.,
            0.,
        ));
    }
    for i in 0..PADS {
        for axis in ["X", "Y"] {
            out.push(Parameter::new(
                pid(&format!("pad_{axis}"), i),
                format!("Pad {} {axis}", i + 1),
                Unit::Percent,
                0.,
                1.,
                0.5,
            ));
        }
        out.push(Parameter::toggle(pid("pad_bipolar", i), format!("Pad {} Bipolar", i + 1), true));
    }
    for i in 0..MAX_MOD_SOURCES {
        for j in 0..16 {
            let name = format!("Mod {} Step {}", i + 1, j + 1);
            let id = |base: &str| pid(&format!("mod_{base}_{}", j + 1), i);
            out.push(Parameter::new(id("glide"), format!("{name} Glide"), Unit::Percent, 0., 1., 0.));
            out.push(Parameter::choice(
                id("shape"),
                format!("{name} Shape"),
                &["Linear", "Square", "Square root", "Sine"],
            ));
            out.push(Parameter::new(
                id("variation"),
                format!("{name} Variation"),
                Unit::Percent,
                0.,
                1.,
                0.,
            ));
        }
    }
    for i in 0..MAX_MOD_SOURCES {
        for (j, id) in ["offset", "balance", "attack_shape", "decay_shape", "release_shape"]
            .iter()
            .enumerate()
        {
            let label = ModTarget::SOURCE_CONTROLS[6 + j];
            let (low, default) = if j == 0 { (-1., 0.) } else { (0., 0.5) };
            out.push(Parameter::new(
                pid(&format!("mod_{id}"), i),
                format!("Mod {} {label}", i + 1),
                Unit::Percent,
                low,
                1.,
                default,
            ));
        }
        out.push(Parameter::choice(
            pid("mod_period", i),
            format!("Mod {} Period", i + 1),
            &["×1", "×2", "×4", "×8", "×16"],
        ));
        out.push(Parameter::toggle(pid("mod_snap", i), format!("Mod {} Snap", i + 1), false));
    }
    out
}
