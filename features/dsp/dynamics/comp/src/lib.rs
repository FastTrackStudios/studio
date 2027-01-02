//! The compressor's parameters, as `parameters` describes any processor's:
//! what a block of it holds, what a face draws and what automation moves.
//! And the tables they're made from: the profiles a person picks
//! ([`profiles`]), the detector models ([`CompressionStyle`]) and the
//! factory presets ([`presets`]), moved here from `dynamics-dsp` so that a
//! face needs no DSP.
//!
//! The ids, ranges, units, tapers and defaults are the plug-in's
//! (`plugin-core`'s `fx/comp.rs`, which builds its nice-plug tree;
//! `dynamics-view`'s `tests/parameters.rs` holds the two equal). The
//! compressor is a stack of up to [`MAX_STAGES`] complete compressors:
//! [`parameters`] is one stage's, under stage 1's ids, without the stack's
//! placement (`use`, `on`, `lane`) or its lanes; [`stage_id`] names stage
//! *n*'s, [`band_id`] a side-chain EQ band's (`scfreq_3`).
//!
//! The gate and the limiter are their own contracts (`gate`, `limiter`):
//! three plug-ins, three trees, no parameter in common.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod about;
pub mod presets;
pub mod profiles;
mod style;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use parameters::{Parameter, ParameterId, Taper, Unit};

pub use self::style::CompressionStyle;

/// One sample in the scrolling GR / input / output history trace.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TracePoint {
    pub input_db: f32,
    pub output_db: f32,
    /// Signed gain change in dB (positive = reduction, negative = upward boost).
    pub gr_db: f32,
}

/// Live meter snapshot & rolling trace fed into the compressor panel.
#[derive(Debug, Clone, PartialEq)]
pub struct MeterReadings {
    pub input_peak_db: [f32; 2],
    pub output_peak_db: [f32; 2],
    /// Current signed gain reduction in dB (positive = reduction, negative = boost).
    pub gr_db: f32,
    pub history: Vec<TracePoint>,
    pub band_gr_db: [f32; 6],
    pub spectrum_db: Vec<f32>,
}

/// How many stages the compressor stack holds.
pub const MAX_STAGES: usize = 8;
/// Bands of the EQ on the detector's key (moved from `dynamics-dsp`'s `comp::chain`).
pub const SC_EQ_BANDS: usize = 6;
/// The side-chain bands' starting frequencies: a useful spread, idle at 0 dB.
pub const SC_DEFAULT_FREQS: [f64; SC_EQ_BANDS] = [80.0, 250.0, 700.0, 1_800.0, 4_500.0, 10_000.0];
/// What the timing controls can reach, ms: a synced time is clamped to them.
pub const MIN_ATTACK_MS: f64 = 0.005;
pub const MAX_ATTACK_MS: f64 = 300.0;
pub const MIN_RELEASE_MS: f64 = 10.0;
pub const MAX_RELEASE_MS: f64 = 3000.0;
/// The longest lookahead the engine reserves, ms (Pro-C 3 parity: 0–20 ms).
pub const MAX_LOOKAHEAD_MS: f64 = 20.0;
/// Top of the `ratio` parameter range, representing brickwall ∞:1 limiting.
pub const RATIO_INFINITY_SENTINEL: f64 = 100.0;
/// How many note values a synced time picks from (`dsp_core::time::MusicalTime::COUNT`;
/// `comp-engine`'s tests hold them equal).
pub const NOTE_VALUES: u32 = 21;
/// The note values attack, release, and hold lock to until someone picks
/// another, as indices into `dsp_core::time::MusicalTime::ALL`: a 1/32, an
/// eighth, a 1/16.
pub const ATTACK_DEFAULT_NOTE: u32 = 15;
pub const RELEASE_DEFAULT_NOTE: u32 = 9;
pub const HOLD_DEFAULT_NOTE: u32 = 12;

/// Musical note value labels, in `dsp_core::time::MusicalTime::ALL` order.
/// Synced timing controls always display musical note values, never ms.
pub const NOTE_LABELS: &[&str] = &[
    "1/1", "1/1D", "1/1T", "1/2", "1/2D", "1/2T", "1/4", "1/4D", "1/4T", "1/8", "1/8D", "1/8T", "1/16", "1/16D", "1/16T", "1/32", "1/32D",
    "1/32T", "1/64", "1/64D", "1/64T",
];

/// Compression styles, in the `style` parameter's order (12 Pro-C 3 parity styles).
pub const STYLE_LABELS: &[&str] = &[
    "Clean",
    "Classic",
    "Opto",
    "Vocal",
    "Mastering",
    "Bus",
    "Punch",
    "Pumping",
    "Versatile",
    "Smash",
    "Upward",
    "TTM",
];
/// Dynamics transfer modes, in `mode`'s order.
pub const MODE_LABELS: &[&str] = &["Down Comp", "Up Comp", "Down Exp", "Up Exp"];
/// Stereo link modes, in `linkmode`'s order.
pub const LINK_MODE_LABELS: &[&str] = &["Stereo", "Mid Only", "Side Only"];
/// Sidechain input sources, in `scsrc`'s order.
pub const SC_SOURCE_LABELS: &[&str] = &["Internal", "External"];
/// Oversampling rates, in `oversample`'s order.
pub const OVERSAMPLING_LABELS: &[&str] = &["Off", "2x", "4x", "8x"];
/// The drive stage's waveshapers, in `charmode`'s order.
pub const CHARACTER_LABELS: &[&str] = &["Tape", "Tube", "Trans", "Bright", "Cubic", "Clip", "Asym"];
/// A side-chain band's shapes, in `scshape`'s order.
pub const SC_SHAPE_LABELS: &[&str] = &["Bell", "Low Shelf", "High Shelf", "Low Cut", "High Cut"];

/// Whether a plain `ratio` parameter value represents ∞:1 limiting.
#[must_use]
pub fn is_infinite_ratio(plain: f64) -> bool {
    plain.is_infinite() || plain >= RATIO_INFINITY_SENTINEL - 0.05
}

/// Format a ratio plain value for display (`∞:1` at the top end).
#[must_use]
pub fn format_ratio(plain: f64) -> String {
    if is_infinite_ratio(plain) {
        String::from("∞:1")
    } else {
        format!("{plain:.1}:1")
    }
}

/// The parameters' ids, as the plug-in has them (persisted: never change).
pub mod id {
    pub const THRESHOLD: &str = "threshold";
    pub const RATIO: &str = "ratio";
    pub const ATTACK: &str = "attack";
    pub const RELEASE: &str = "release";
    pub const KNEE: &str = "knee";
    pub const MAKEUP: &str = "makeup";
    pub const MIX: &str = "mix";
    pub const LINK: &str = "link";
    pub const ATTACK_SYNC: &str = "atk_sync";
    pub const ATTACK_NOTE: &str = "atk_div";
    pub const RELEASE_SYNC: &str = "rel_sync";
    pub const RELEASE_NOTE: &str = "rel_div";
    pub const STYLE: &str = "style";
    pub const CHARACTER: &str = "charmode";
    pub const DRIVE: &str = "drive";
    pub const INPUT: &str = "ingain";
    pub const AUTO_MAKEUP: &str = "automake";
    pub const RMS_MIX: &str = "rmsmix";
    pub const FEEDBACK: &str = "feedback";
    pub const HOLD: &str = "hold";
    pub const LOOKAHEAD: &str = "lookahead";
    pub const INERTIA: &str = "inertia";
    pub const INERTIA_DECAY: &str = "inertiadecay";
    pub const SIDECHAIN_HIGH_PASS: &str = "schp";
    pub const SIDECHAIN_LOW_PASS: &str = "sclp";
    pub const RANGE: &str = "range";
    pub const EXPANDER_THRESHOLD: &str = "expthresh";
    pub const EXPANDER_RATIO: &str = "expratio";
    pub const UPWARD_THRESHOLD: &str = "upthresh";
    pub const UPWARD_RATIO: &str = "upratio";
    pub const CEILING: &str = "ceiling";
    pub const LA2A_PEAK_REDUCTION: &str = "la2a_peak_reduction";
    pub const LA2A_GAIN: &str = "la2a_gain";
    pub const PROFILE: &str = "profile";
    /// The active profile's compound ("macro") controls' positions: what the
    /// face shows and automation moves; the profile's mapping writes the
    /// parameters above, so the engine reads none of these.
    pub const MACRO_1: &str = "macro1";
    pub const MACRO_2: &str = "macro2";
    /// Each side-chain EQ band's, numbered by [`super::band_id`].
    pub const SC_SHAPE: &str = "scshape";
    pub const SC_FREQ: &str = "scfreq";
    pub const SC_GAIN: &str = "scgain";
    pub const SC_Q: &str = "scq";
    // Pro-C 3 parity surface, appended after the existing 60 parameters.
    pub const MODE: &str = "mode";
    pub const AUTO_RELEASE: &str = "autorel";
    pub const LINK_MODE: &str = "linkmode";
    pub const MS_MODE: &str = "msmode";
    pub const SC_SOURCE: &str = "scsrc";
    pub const SC_AUDITION: &str = "scaudit";
    pub const OVERSAMPLING: &str = "oversample";
    pub const DUCKING: &str = "ducking";
    pub const HOLD_SYNC: &str = "hold_sync";
    pub const HOLD_NOTE: &str = "hold_div";
    /// The threshold follows the program's own level.
    pub const AUTO_THRESHOLD: &str = "autothr";
    /// Gain on the detector's key, before its EQ.
    pub const SC_LEVEL: &str = "sclevel";
    /// Drive after the gain stage (0) or before it (1).
    pub const CHARACTER_PLACE: &str = "charplace";
    pub const WET_PAN: &str = "wetpan";
    /// The uncompressed signal added beside the wet ([`super::DRY_OFF_DB`]: none).
    pub const DRY_GAIN: &str = "drygain";
    pub const DRY_PAN: &str = "drypan";
    /// What every pan here balances: left and right, or mid and side.
    pub const PAN_MODE: &str = "panmode";
    pub const INPUT_PAN: &str = "inpan";
    /// Level after the mix.
    pub const OUTPUT_LEVEL: &str = "outlevel";
    pub const OUTPUT_PAN: &str = "outpan";
    /// The mix past 100 %: the wet share is `mix * (1 + this)`.
    pub const MIX_OVER: &str = "mixover";
    /// Side-chain band on (its [`SC_SHAPE`] and the rest kept while off).
    pub const SC_ON: &str = "scon";
    /// A side-chain cut's slope, by its place in [`super::SC_SLOPES`].
    pub const SC_SLOPE: &str = "scslope";
}

/// Stage `stage`'s (0 is the first) id for parameter `id`: the first's are
/// bare, so a single-stage session loads into it unchanged.
#[must_use]
pub fn stage_id(stage: usize, id: &str) -> String {
    if stage == 0 {
        String::from(id)
    } else {
        format!("s{}_{id}", stage + 1)
    }
}

/// Band `band`'s (0 is the first) id for band parameter `id`: nice-plug
/// numbers an array's from 1.
#[must_use]
pub fn band_id(id: &str, band: usize) -> String {
    format!("{id}_{}", band + 1)
}

/// nice-plug's `skew_factor(x)`, 2^x, for the exponents used here.
const SKEW_MINUS_2: f64 = 0.25;
const SKEW_MINUS_1_5: f64 = 0.353_553_390_593_273_8;

fn percent(id: &str, name: &str, default: f64) -> Parameter {
    Parameter::new(id, name, Unit::Percent, 0.0, 1.0, default)
}

fn decibels(id: &str, name: &str, min: f64, max: f64, default: f64) -> Parameter {
    Parameter::new(id, name, Unit::Decibels, min, max, default)
}

fn ratio(id: &str, name: &str, max: f64, default: f64) -> Parameter {
    Parameter::new(id, name, Unit::Ratio, 1.0, max, default).with_taper(Taper::Skewed { factor: SKEW_MINUS_1_5 })
}

fn choice(id: &str, name: &str, names: &[&str], default: usize) -> Parameter {
    Parameter {
        default: default as f64,
        ..Parameter::choice(id, name, names)
    }
}

fn note(id: &str, name: &str, default: u32) -> Parameter {
    choice(id, name, NOTE_LABELS, default as usize)
}

fn band(id_base: &str, band: usize, parameter: Parameter) -> Parameter {
    Parameter {
        id: ParameterId::Name(band_id(id_base, band)),
        ..parameter
    }
}

/// How many parameters one stage has ([`parameters`]' length).
pub const WIDEBAND: usize = 36 + 4 * SC_EQ_BANDS + 10;
pub const CROSSOVERS: [f64; 5] = [120., 500., 1800., 5000., 11000.];
pub const BAND_PARAMS: [&str; 15] = [
    "threshold",
    "ratio",
    "attack",
    "release",
    "knee",
    "range",
    "style",
    "mode",
    "mix",
    "scsrc",
    "schp",
    "sclp",
    "solo",
    "mute",
    "bypass",
];
pub const BAND_START: usize = WIDEBAND + 7;

/// The parameters added after the bands start here: [`EXTRAS`] of the whole
/// stage, then on/off and slope for each side-chain band.
pub const EXTRAS_START: usize = BAND_START + 6 * BAND_PARAMS.len();
/// How many of the added ones are the whole stage's.
pub const EXTRAS: usize = 11;
pub const PARAMETER_COUNT: usize = EXTRAS_START + EXTRAS + 2 * SC_EQ_BANDS;

/// The dry gain's bottom, dB: no dry signal is added there.
pub const DRY_OFF_DB: f64 = -60.0;
/// What a side-chain cut can fall at, dB/oct (`scslope_n`).
pub const SC_SLOPES: &[&str] = &["12", "24", "36", "48", "72", "96"];

/// Where parameter `id` (stage 1's) is in [`parameters`]: a slot's number for it.
#[must_use]
pub fn position(id: &str) -> Option<usize> {
    parameters().iter().position(|p| p.id == ParameterId::name(id))
}

/// One stage's parameters, under stage 1's ids, in the plug-in's order: a
/// parameter's place here is its number on an effect slot.
#[must_use]
pub fn parameters() -> Vec<Parameter> {
    ::parameters::described(listed(), about::about)
}

/// [`parameters`], before what each does is said.
fn listed() -> Vec<Parameter> {
    let profile_labels: Vec<&str> = profiles::PROFILES.iter().map(|p| p.label).collect();
    let mut all = alloc::vec![
        // The classic eight: their ids and order are the pre-stack plug-in's.
        decibels(id::THRESHOLD, "Threshold", -60.0, 0.0, -20.0),
        // Reaches ∞:1 at the top detent (`RATIO_INFINITY_SENTINEL`).
        ratio(id::RATIO, "Ratio", RATIO_INFINITY_SENTINEL, 4.0),
        Parameter::new(id::ATTACK, "Attack", Unit::Milliseconds, MIN_ATTACK_MS, MAX_ATTACK_MS, 3.0)
            .with_taper(Taper::Skewed { factor: SKEW_MINUS_2 }),
        Parameter::new(id::RELEASE, "Release", Unit::Milliseconds, MIN_RELEASE_MS, MAX_RELEASE_MS, 100.0)
            .with_taper(Taper::Skewed { factor: SKEW_MINUS_2 }),
        decibels(id::KNEE, "Knee", 0.0, 72.0, 6.0),
        decibels(id::MAKEUP, "Makeup", -36.0, 36.0, 0.0),
        percent(id::MIX, "Mix", 1.0),
        percent(id::LINK, "Stereo Link", 1.0),
        Parameter::toggle(id::ATTACK_SYNC, "Attack Sync", false),
        note(id::ATTACK_NOTE, "Attack Div", ATTACK_DEFAULT_NOTE),
        Parameter::toggle(id::RELEASE_SYNC, "Release Sync", false),
        note(id::RELEASE_NOTE, "Release Div", RELEASE_DEFAULT_NOTE),
        // The extended surface, appended.
        choice(id::STYLE, "Style", STYLE_LABELS, 0),
        choice(id::CHARACTER, "Character", CHARACTER_LABELS, 0),
        percent(id::DRIVE, "Drive", 0.0),
        decibels(id::INPUT, "Input", -36.0, 36.0, 0.0),
        Parameter::toggle(id::AUTO_MAKEUP, "Auto Gain", false),
        percent(id::RMS_MIX, "Peak / RMS", 0.0),
        percent(id::FEEDBACK, "Feedback", 0.0),
        Parameter::new(id::HOLD, "Hold", Unit::Milliseconds, 0.0, 500.0, 0.0).with_taper(Taper::Skewed { factor: SKEW_MINUS_2 }),
        Parameter::new(id::LOOKAHEAD, "Lookahead", Unit::Milliseconds, 0.0, MAX_LOOKAHEAD_MS, 0.0)
            .with_taper(Taper::Skewed { factor: SKEW_MINUS_1_5 }),
        percent(id::INERTIA, "Inertia", 0.0),
        Parameter::new(id::INERTIA_DECAY, "Inertia Decay", Unit::Percent, 0.0, 0.999, 0.0),
        // 20 Hz is the engine's bypass floor for both, so the defaults sit on "off".
        Parameter::new(id::SIDECHAIN_HIGH_PASS, "SC High-Pass", Unit::Hertz, 20.0, 2000.0, 20.0)
            .with_taper(Taper::Skewed { factor: SKEW_MINUS_2 }),
        Parameter::new(id::SIDECHAIN_LOW_PASS, "SC Low-Pass", Unit::Hertz, 20.0, 20_000.0, 20.0)
            .with_taper(Taper::Skewed { factor: SKEW_MINUS_2 }),
        decibels(id::RANGE, "Range", 0.0, 60.0, 60.0),
        decibels(id::EXPANDER_THRESHOLD, "Exp Threshold", -80.0, 0.0, -80.0),
        ratio(id::EXPANDER_RATIO, "Exp Ratio", 8.0, 1.0),
        decibels(id::UPWARD_THRESHOLD, "Up Threshold", -60.0, 0.0, -60.0),
        ratio(id::UPWARD_RATIO, "Up Ratio", 4.0, 1.0),
        percent(id::CEILING, "Ceiling", 0.0),
        percent(id::LA2A_PEAK_REDUCTION, "Peak Reduction", 0.232),
        percent(id::LA2A_GAIN, "LA-2A Gain", 0.286),
        choice(id::PROFILE, "Profile", &profile_labels, 0),
        percent(id::MACRO_1, "Macro 1", 0.5),
        percent(id::MACRO_2, "Macro 2", 0.5),
    ];
    for (i, freq) in SC_DEFAULT_FREQS.iter().enumerate() {
        all.push(band(id::SC_SHAPE, i, choice(id::SC_SHAPE, "SC Shape", SC_SHAPE_LABELS, 0)));
        all.push(band(
            id::SC_FREQ,
            i,
            Parameter::new(id::SC_FREQ, "SC Freq", Unit::Hertz, 20.0, 20_000.0, *freq).with_taper(Taper::Skewed { factor: SKEW_MINUS_2 }),
        ));
        all.push(band(id::SC_GAIN, i, decibels(id::SC_GAIN, "SC Gain", -24.0, 24.0, 0.0)));
        all.push(band(
            id::SC_Q,
            i,
            Parameter::new(id::SC_Q, "SC Q", Unit::Number { decimals: 2 }, 0.1, 18.0, 0.707)
                .with_taper(Taper::Skewed { factor: SKEW_MINUS_1_5 }),
        ));
    }
    // Pro-C 3 parity controls, appended in order (indices 60..70).
    all.push(choice(id::MODE, "Mode", MODE_LABELS, 0));
    all.push(Parameter::toggle(id::AUTO_RELEASE, "Auto Release", false));
    all.push(choice(id::LINK_MODE, "Link Mode", LINK_MODE_LABELS, 0));
    all.push(Parameter::toggle(id::MS_MODE, "Mid / Side", false));
    all.push(choice(id::SC_SOURCE, "SC Source", SC_SOURCE_LABELS, 0));
    all.push(Parameter::toggle(id::SC_AUDITION, "SC Audition", false));
    all.push(choice(id::OVERSAMPLING, "Oversampling", OVERSAMPLING_LABELS, 0));
    all.push(Parameter::toggle(id::DUCKING, "Ducking", false));
    all.push(Parameter::toggle(id::HOLD_SYNC, "Hold Sync", false));
    all.push(note(id::HOLD_NOTE, "Hold Div", HOLD_DEFAULT_NOTE));
    all.push(choice("bands", "Bands", &["Wide", "2", "3", "4", "5", "6"], 0));
    all.push(choice("phase", "Phase", &["Minimum", "Dynamic", "Linear"], 1));
    for (i, hz) in CROSSOVERS.into_iter().enumerate() {
        all.push(band(
            "split",
            i,
            Parameter::new("split", "Crossover", Unit::Hertz, 20., 20000., hz).with_taper(Taper::Skewed { factor: SKEW_MINUS_2 }),
        ));
    }
    for i in 0..6 {
        for name in BAND_PARAMS {
            let mut param = all
                .iter()
                .find(|p| p.id == ParameterId::name(name))
                .cloned()
                .unwrap_or_else(|| Parameter::toggle(name, name, false));
            if name == "threshold" {
                param.min = -90.;
            }
            if name == "schp" {
                param.max = 20_000.;
            }
            all.push(band(&format!("mb_{name}"), i, param));
        }
    }
    extras(&mut all);
    all
}

/// What came after the bands, each opening on what the compressor did
/// before it had them.
fn extras(all: &mut Vec<Parameter>) {
    let pan = |id: &str, name: &str| Parameter::new(id, name, Unit::Number { decimals: 2 }, -1.0, 1.0, 0.0);
    all.extend([
        Parameter::toggle(id::AUTO_THRESHOLD, "Auto Threshold", false),
        decibels(id::SC_LEVEL, "SC Level", -36.0, 36.0, 0.0),
        choice(id::CHARACTER_PLACE, "Drive Place", &["Post", "Pre"], 0),
        pan(id::WET_PAN, "Wet Pan"),
        decibels(id::DRY_GAIN, "Dry Gain", DRY_OFF_DB, 36.0, DRY_OFF_DB),
        pan(id::DRY_PAN, "Dry Pan"),
        choice(id::PAN_MODE, "Pan Mode", &["Left / Right", "Mid / Side"], 0),
        pan(id::INPUT_PAN, "Input Pan"),
        decibels(id::OUTPUT_LEVEL, "Output Level", -36.0, 36.0, 0.0),
        pan(id::OUTPUT_PAN, "Output Pan"),
        percent(id::MIX_OVER, "Mix Over", 0.0),
    ]);
    for i in 0..SC_EQ_BANDS {
        all.push(band(id::SC_ON, i, Parameter::toggle(id::SC_ON, "SC On", true)));
        all.push(band(id::SC_SLOPE, i, choice(id::SC_SLOPE, "SC Slope", SC_SLOPES, 0)));
    }
}

#[cfg(test)]
mod tests;
