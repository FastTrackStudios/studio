//! The EQ's parameters, as `parameters` describes any processor's: what a
//! block of it holds, what a face draws and what automation moves. And the
//! tables they're made from, moved here from `eq-dsp` and the plug-in so
//! that a face needs no DSP: the models a stage runs ([`MODELS`]), the
//! shapes a band takes ([`SHAPES`]), the hardware models' stepped
//! frequencies ([`hardware`]) and the hardware profiles ([`profiles`], whose
//! `Profile` trait the compressor's faces share).
//!
//! The ids, names, ranges, tapers and defaults are the plug-in's
//! (`plugin-core`'s `fx/eq.rs`, which builds its nice-plug tree;
//! `eq-view`'s `tests/parameters.rs` holds the two equal), with one
//! difference, said at [`band_default`]. The EQ is a stack of up to
//! [`MAX_STAGES`] complete EQs: [`parameters`] is one stage's, under stage
//! 1's ids (the stack's own placement, lanes and sum are not a stage's);
//! [`stage_id`] names stage *n*'s (`s2_gain_3`), [`band_id`] a band's
//! (`freq_3`), as nice-plug's derive writes them.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod about;
pub mod hardware;
mod models;
pub mod profiles;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use parameters::{Parameter, ParameterId, Reading, Taper, Unit};

pub use self::models::{MODELS, Model, model_index};

/// How many stages the EQ stack holds.
pub const MAX_STAGES: usize = 4;
/// Parametric bands in a stage (Pro-Q's 24; `eq-dsp`'s engine is built for
/// this many).
pub const BANDS: usize = 24;
/// Parameters per band ([`BAND_IDS`]).
pub const BAND_PARAMETERS: usize = 21;
/// Parameters of a stage before its bands.
pub const STAGE_PARAMETERS: usize = 53;
/// How many parameters one stage has ([`parameters`]' length).
pub const PARAMETER_COUNT: usize = BYPASS_START + BANDS + 4;
/// Where the bands' bypasses start in [`parameters`]: after everything the
/// contract had before them, so no older parameter's number moved.
pub const BYPASS_START: usize = STAGE_PARAMETERS + BANDS * BAND_PARAMETERS + 5;

/// A band's shapes, by the engine's canonical index (`eq-dsp`'s
/// `FilterShape::from_canonical_index`, which its tests hold equal; moved
/// here from `plugin-processors`' `eq::SHAPES`). Not Pro-Q's order: there
/// 2 and 3 are the other way round.
pub const SHAPES: &[&str] = &[
    "Bell",
    "Low Shelf",
    "High Shelf",
    "Low Cut",
    "High Cut",
    "Notch",
    "Band Pass",
    "Tilt Shelf",
    "Flat Tilt",
    "All Pass",
    "Band Shelf",
    "Shelf Alt",
    "Band Pass Alt",
];
/// Which part of the stereo image a band filters, by index (`eq-dsp`'s
/// `Placement::from_index`).
pub const PLACEMENTS: &[&str] = &["Stereo", "Left", "Right", "Mid", "Side"];
/// Pro-Q's output Character: a squarer, not a trim.
pub const CHARACTERS: &[&str] = &["Clean", "Subtle", "Warm"];
/// Phase processing modes (Pro-Q 4).
pub const PHASE_MODES: &[&str] = &["Zero Latency", "Natural Phase", "Linear Phase"];
/// Linear-phase FIR resolutions (Pro-Q 4).
pub const LINEAR_PHASE_RESOLUTIONS: &[&str] = &["Low", "Medium", "High", "Very High", "Maximum"];
/// Gain-dependent Q interaction modes.
pub const PROPORTIONAL_Q_MODES: &[&str] = &["Off", "Gain-Q", "Classic"];
/// The analyser's window in samples (`analyzer_resolution`).
pub const ANALYZER_RESOLUTIONS: &[&str] = &["1024", "2048", "4096", "8192"];
/// How fast the analyser falls (`analyzer_speed`).
pub const ANALYZER_SPEEDS: &[&str] = &["Slow", "Medium", "Fast", "Very Fast"];
/// The graph's dB range (display only).
pub const DB_RANGES: &[&str] = &["3 dB", "6 dB", "12 dB", "18 dB", "24 dB", "30 dB"];
/// The slope's top: Pro-Q's steps, continuous to 6 (36 dB/oct), then 48,
/// 72, 96 dB/oct and the brickwall at 10.
pub const MAX_SLOPE: f64 = 10.0;

/// The parameters' ids, as the plug-in has them (persisted: never change).
pub mod id {
    pub const MODEL: &str = "model";
    pub const OUTPUT: &str = "output_gain";
    pub const DELTA: &str = "delta";
    pub const DB_RANGE: &str = "db_range";
    pub const GAIN_SCALE: &str = "gain_scale";
    pub const AUTO_GAIN: &str = "auto_gain";
    pub const CHARACTER: &str = "character";
    pub const OUTPUT_PAN: &str = "output_pan";
    pub const OUTPUT_PAN_MID_SIDE: &str = "output_pan_mode";
    pub const TUNE_PEAK_Q: &str = "tune_peak_q_comp";
    pub const NEVE_EQ_IN: &str = "neve_eq_in";
    pub const NEVE_PHASE: &str = "neve_phase";
    pub const NEVE_TRIM: &str = "neve_trim";
    pub const NEVE_DRIVE: &str = "neve_drive";
    pub const NEVE_HPF: &str = "neve_hpf";
    pub const NEVE_LOW_FREQ: &str = "neve_low_freq";
    pub const NEVE_LOW_GAIN: &str = "neve_low_gain";
    pub const NEVE_MID_FREQ: &str = "neve_mid_freq";
    pub const NEVE_MID_GAIN: &str = "neve_mid_gain";
    pub const NEVE_HIGH_GAIN: &str = "neve_high_gain";
    pub const PULTEC_EQ_IN: &str = "pultec_eq_in";
    pub const PULTEC_LOW_FREQ: &str = "pultec_low_freq";
    pub const PULTEC_LOW_BOOST: &str = "pultec_low_boost";
    pub const PULTEC_LOW_ATTEN: &str = "pultec_low_atten";
    pub const PULTEC_HIGH_BOOST_FREQ: &str = "pultec_high_boost_freq";
    pub const PULTEC_HIGH_BOOST: &str = "pultec_high_boost";
    pub const PULTEC_BANDWIDTH: &str = "pultec_bandwidth";
    pub const PULTEC_HIGH_ATTEN_FREQ: &str = "pultec_high_atten_freq";
    pub const PULTEC_HIGH_ATTEN: &str = "pultec_high_atten";
    pub const PULTEC_DRIVE: &str = "pultec_drive";
    pub const PULTEC_TRIM: &str = "pultec_trim";
    pub const API_EQ_IN: &str = "api_eq_in";
    pub const API_LOW_FREQ: &str = "api_low_freq";
    pub const API_LOW_GAIN: &str = "api_low_gain";
    pub const API_MID_FREQ: &str = "api_mid_freq";
    pub const API_MID_GAIN: &str = "api_mid_gain";
    pub const API_HIGH_FREQ: &str = "api_high_freq";
    pub const API_HIGH_GAIN: &str = "api_high_gain";
    pub const API_DRIVE: &str = "api_drive";
    pub const API_TRIM: &str = "api_trim";
    pub const SSL_EQ_IN: &str = "ssl_eq_in";
    pub const SSL_HPF: &str = "ssl_hpf";
    pub const SSL_LPF: &str = "ssl_lpf";
    pub const SSL_LF_FREQ: &str = "ssl_lf_freq";
    pub const SSL_LF_GAIN: &str = "ssl_lf_gain";
    pub const SSL_LMF_FREQ: &str = "ssl_lmf_freq";
    pub const SSL_LMF_GAIN: &str = "ssl_lmf_gain";
    pub const SSL_HMF_FREQ: &str = "ssl_hmf_freq";
    pub const SSL_HMF_GAIN: &str = "ssl_hmf_gain";
    pub const SSL_HF_FREQ: &str = "ssl_hf_freq";
    pub const SSL_HF_GAIN: &str = "ssl_hf_gain";
    pub const SSL_DRIVE: &str = "ssl_drive";
    pub const SSL_TRIM: &str = "ssl_trim";
    /// Each band's, numbered by [`super::band_id`].
    pub const BAND_ON: &str = "on";
    pub const BAND_SHAPE: &str = "type";
    pub const BAND_FREQ: &str = "freq";
    pub const BAND_GAIN: &str = "gain";
    pub const BAND_Q: &str = "q";
    pub const BAND_SLOPE: &str = "slope";
    pub const BAND_FOCUS: &str = "focus";
    pub const BAND_DYN_RANGE: &str = "dynrange";
    pub const BAND_DYN_THRESHOLD: &str = "dynthr";
    pub const BAND_DYN_ATTACK: &str = "dynatk";
    pub const BAND_DYN_RELEASE: &str = "dynrel";
    pub const BAND_DYN_AUTO: &str = "dynauto";
    pub const BAND_SPECTRAL: &str = "spectral";
    pub const BAND_PLACEMENT: &str = "place";
    pub const BAND_SPECTRAL_DENSITY: &str = "specdens";
    pub const BAND_SPECTRAL_TILT: &str = "spectilt";
    pub const BAND_SIDE_FILTERED: &str = "scfilt";
    pub const BAND_SIDE_LOW: &str = "sclo";
    pub const BAND_SIDE_HIGH: &str = "schi";
    pub const BAND_DYN_RELATIVE: &str = "dynrelmode";
    pub const BAND_DYN_KEY: &str = "dynkey";
    /// After the bands (appended in the plug-in: hosts persist by index).
    pub const AUTO_RANGE: &str = "auto_range";
    pub const PHASE_MODE: &str = "phase_mode";
    pub const LINEAR_PHASE_RES: &str = "linear_phase_res";
    pub const PROPORTIONAL_Q: &str = "proportional_q";
    pub const PHASE_INVERT: &str = "phase_invert";
    /// A band kept as it is but not heard (`bypass_3`), apart from its
    /// being in use ([`BAND_ON`]).
    pub const BAND_BYPASS: &str = "bypass";
    pub const ANALYZER_RESOLUTION: &str = "analyzer_resolution";
    pub const ANALYZER_SPEED: &str = "analyzer_speed";
    pub const ANALYZER_TILT: &str = "analyzer_tilt";
    pub const ANALYZER_FREEZE: &str = "analyzer_freeze";
}

/// A band's parameters' ids, in their order within the band.
pub const BAND_IDS: [&str; BAND_PARAMETERS] = [
    id::BAND_ON,
    id::BAND_SHAPE,
    id::BAND_FREQ,
    id::BAND_GAIN,
    id::BAND_Q,
    id::BAND_SLOPE,
    id::BAND_FOCUS,
    id::BAND_DYN_RANGE,
    id::BAND_DYN_THRESHOLD,
    id::BAND_DYN_ATTACK,
    id::BAND_DYN_RELEASE,
    id::BAND_DYN_AUTO,
    id::BAND_SPECTRAL,
    id::BAND_PLACEMENT,
    id::BAND_SPECTRAL_DENSITY,
    id::BAND_SPECTRAL_TILT,
    id::BAND_SIDE_FILTERED,
    id::BAND_SIDE_LOW,
    id::BAND_SIDE_HIGH,
    id::BAND_DYN_RELATIVE,
    id::BAND_DYN_KEY,
];

/// Stage `stage`'s (0 is the first) id for parameter `id`: the first's are
/// bare, so an old session loads into it unchanged.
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

/// Where band `band`'s bypass is in [`parameters`].
#[must_use]
pub const fn bypass_position(band: usize) -> usize {
    BYPASS_START + band
}

/// Where band `band`'s parameter `id` (a [`BAND_IDS`] one) is in
/// [`parameters`].
#[must_use]
pub fn band_position(band: usize, id: &str) -> Option<usize> {
    let field = BAND_IDS.iter().position(|known| *known == id)?;
    (band < BANDS).then_some(STAGE_PARAMETERS + band * BAND_PARAMETERS + field)
}

/// A band's starting state: `(on, shape, frequency, its name)`.
///
/// Gregory Scott's baseline, as the plug-in has it: band 1 a low shelf at
/// 400 Hz and band 2 a high shelf at 2.5 kHz, both on and flat, the rest
/// off (a bell at 1 kHz). **One difference from the plug-in**: its band 2
/// starts on shape 3, which its own comment calls "High Shelf" but which
/// is a Low Cut in the canonical order its labels follow (fixed there in
/// the same change that fixed the labels), so a new plug-in cuts
/// everything under 2.5 kHz. Here band 2 starts as the high shelf it's
/// named. `eq-view`'s `tests/parameters.rs` names this one difference.
#[must_use]
pub const fn band_default(band: usize) -> (bool, usize, f64, &'static str) {
    match band {
        0 => (true, 1, 400.0, "Low Shelf"),
        1 => (true, 2, 2_500.0, "High Shelf"),
        _ => (false, 0, 1_000.0, ""),
    }
}

/// nice-plug's `skew_factor(x)`, 2^x, for the exponents used here.
const SKEW_MINUS_2: f64 = 0.25;
const SKEW_MINUS_0_6: f64 = 0.659_753_955_386_447_1;
/// The plug-in's Q carries √2 times the Q its editor shows, so the ends are
/// Pro-Q's 0.025 and 40, scaled.
pub const Q_SCALE: f64 = core::f64::consts::SQRT_2;

/// Where parameter `id` (stage 1's) is in [`parameters`]: a slot's number for it.
#[must_use]
pub fn position(id: &str) -> Option<usize> {
    let wanted = ParameterId::name(id);
    parameters().iter().position(|p| p.id == wanted)
}

fn choice(id: &str, name: &str, names: &[&str], default: usize) -> Parameter {
    Parameter {
        default: default as f64,
        ..Parameter::choice(id, name, names)
    }
}

/// A 0 to 100 percentage, as the plug-in holds it (not 0 to 1).
fn percent_of_100(id: &str, name: &str, default: f64) -> Parameter {
    Parameter::new(id, name, Unit::Other(String::from("%")), 0.0, 100.0, default)
}

fn decibels(id: &str, name: &str, min: f64, max: f64) -> Parameter {
    Parameter::new(id, name, Unit::Decibels, min, max, 0.0)
}

fn hertz(id: &str, name: &str, default: f64, min: f64, max: f64) -> Parameter {
    Parameter::new(id, name, Unit::Hertz, min, max, default)
}

fn stepped(id: &str, name: &str, labels: &[&str], default: usize) -> Parameter {
    choice(id, name, labels, default)
}

fn skewed_hertz(id: &str, name: &str, default: f64, min: f64, max: f64) -> Parameter {
    hertz(id, name, default, min, max).with_taper(Taper::Skewed { factor: SKEW_MINUS_2 })
}

/// Band `band`'s parameters, under its ids, in [`BAND_IDS`]' order.
fn band(band: usize) -> [Parameter; BAND_PARAMETERS] {
    let (on, shape, freq, _) = band_default(band);
    let n = band + 1;
    let at = |id: &str, parameter: Parameter| Parameter {
        id: ParameterId::Name(band_id(id, band)),
        ..parameter
    };
    let name = |what: &str| format!("B{n} {what}");
    [
        at(id::BAND_ON, Parameter::toggle(id::BAND_ON, name("On"), on)),
        at(id::BAND_SHAPE, choice(id::BAND_SHAPE, &name("Type"), SHAPES, shape)),
        at(id::BAND_FREQ, skewed_hertz(id::BAND_FREQ, &name("Freq"), freq, 20.0, 24_000.0)),
        at(
            id::BAND_GAIN,
            decibels(id::BAND_GAIN, &name("Gain"), -30.0, 30.0).with_taper(Taper::SymmetricalSkewed {
                factor: SKEW_MINUS_0_6,
                center: 0.0,
            }),
        ),
        at(
            id::BAND_Q,
            Parameter::new(
                id::BAND_Q,
                name("Q"),
                Unit::Number { decimals: 2 },
                0.025 * Q_SCALE,
                40.0 * Q_SCALE,
                1.0,
            )
            .with_taper(Taper::Skewed { factor: SKEW_MINUS_2 })
            // Read as the Q it is, held as songs always held it.
            .with_reading(Reading::Times(1.0 / Q_SCALE)),
        ),
        at(
            id::BAND_SLOPE,
            Parameter::new(id::BAND_SLOPE, name("Slope"), Unit::Number { decimals: 2 }, 0.0, MAX_SLOPE, 2.0),
        ),
        at(id::BAND_FOCUS, Parameter::toggle(id::BAND_FOCUS, name("Focus"), false)),
        at(id::BAND_DYN_RANGE, decibels(id::BAND_DYN_RANGE, &name("Dyn Range"), -30.0, 30.0)),
        at(
            id::BAND_DYN_THRESHOLD,
            Parameter::new(id::BAND_DYN_THRESHOLD, name("Dyn Threshold"), Unit::Decibels, -90.0, 0.0, -18.0),
        ),
        at(id::BAND_DYN_ATTACK, percent_of_100(id::BAND_DYN_ATTACK, &name("Dyn Attack"), 50.0)),
        at(
            id::BAND_DYN_RELEASE,
            percent_of_100(id::BAND_DYN_RELEASE, &name("Dyn Release"), 50.0),
        ),
        at(id::BAND_DYN_AUTO, Parameter::toggle(id::BAND_DYN_AUTO, name("Dyn Auto"), true)),
        at(id::BAND_SPECTRAL, Parameter::toggle(id::BAND_SPECTRAL, name("Spectral"), false)),
        at(id::BAND_PLACEMENT, choice(id::BAND_PLACEMENT, &name("Placement"), PLACEMENTS, 0)),
        at(
            id::BAND_SPECTRAL_DENSITY,
            percent_of_100(id::BAND_SPECTRAL_DENSITY, &name("Spectral Density"), 50.0),
        ),
        at(
            id::BAND_SPECTRAL_TILT,
            Parameter::toggle(id::BAND_SPECTRAL_TILT, name("Spectral Tilt"), false),
        ),
        at(
            id::BAND_SIDE_FILTERED,
            Parameter::toggle(id::BAND_SIDE_FILTERED, name("SC Filter"), false),
        ),
        at(
            id::BAND_SIDE_LOW,
            skewed_hertz(id::BAND_SIDE_LOW, &name("SC Low"), 20.0, 20.0, 20_000.0),
        ),
        at(
            id::BAND_SIDE_HIGH,
            skewed_hertz(id::BAND_SIDE_HIGH, &name("SC High"), 20_000.0, 20.0, 20_000.0),
        ),
        at(
            id::BAND_DYN_RELATIVE,
            Parameter::toggle(id::BAND_DYN_RELATIVE, name("Dyn Relative"), false),
        ),
        at(id::BAND_DYN_KEY, Parameter::toggle(id::BAND_DYN_KEY, name("Dyn Ext SC"), false)),
    ]
}

/// One stage's parameters, under stage 1's ids, in the plug-in's order: a
/// parameter's place here is its number on an effect slot. The plug-in's
/// on/off switches (0 to 1 floats there) are toggles here.
#[must_use]
pub fn parameters() -> Vec<Parameter> {
    ::parameters::described(listed(), about::about)
}

/// [`parameters`], before what each does is said.
fn listed() -> Vec<Parameter> {
    use hardware::{
        API_HIGH_LABELS, API_LOW_LABELS, API_MID_LABELS, NEVE_HPF_LABELS, NEVE_LOW_LABELS, NEVE_MID_LABELS, PULTEC_HIGH_ATTEN_LABELS,
        PULTEC_HIGH_BOOST_LABELS, PULTEC_LOW_LABELS,
    };
    let models: Vec<&str> = MODELS.iter().map(|model| model.name).collect();
    let mut all = alloc::vec![
        choice(id::MODEL, "Model", &models, 0),
        decibels(id::OUTPUT, "Output", -36.0, 36.0),
        Parameter::toggle(id::DELTA, "Delta", false),
        choice(id::DB_RANGE, "dB Range", DB_RANGES, 1),
        Parameter::new(id::GAIN_SCALE, "Scale", Unit::Other(String::from("%")), 0.0, 200.0, 100.0),
        Parameter::toggle(id::AUTO_GAIN, "Auto Gain", false),
        choice(id::CHARACTER, "Character", CHARACTERS, 0),
        Parameter::new(id::OUTPUT_PAN, "Output Pan", Unit::Number { decimals: 2 }, -1.0, 1.0, 0.0),
        choice(id::OUTPUT_PAN_MID_SIDE, "Pan Mode", &["Left/Right", "Mid/Side"], 0),
        Parameter::new(id::TUNE_PEAK_Q, "Tune: Peak Q Comp", Unit::Number { decimals: 4 }, 0.0, 1.0, 0.105),
        // Neve 1073.
        Parameter::toggle(id::NEVE_EQ_IN, "Neve EQ In", true),
        Parameter::toggle(id::NEVE_PHASE, "Neve Phase", false),
        decibels(id::NEVE_TRIM, "Neve Trim", -24.0, 24.0),
        percent_of_100(id::NEVE_DRIVE, "Neve Drive", 0.0),
        stepped(id::NEVE_HPF, "Neve HPF", NEVE_HPF_LABELS, 0),
        stepped(id::NEVE_LOW_FREQ, "Neve Low Freq", NEVE_LOW_LABELS, 0),
        decibels(id::NEVE_LOW_GAIN, "Neve Low Gain", -16.0, 16.0),
        stepped(id::NEVE_MID_FREQ, "Neve Mid Freq", NEVE_MID_LABELS, 0),
        decibels(id::NEVE_MID_GAIN, "Neve Mid Gain", -18.0, 18.0),
        decibels(id::NEVE_HIGH_GAIN, "Neve High Gain", -16.0, 16.0),
        // Pultec EQP-1A.
        Parameter::toggle(id::PULTEC_EQ_IN, "Pultec EQ In", true),
        stepped(id::PULTEC_LOW_FREQ, "Pultec Low Freq", PULTEC_LOW_LABELS, 1),
        decibels(id::PULTEC_LOW_BOOST, "Pultec Low Boost", 0.0, 13.0),
        decibels(id::PULTEC_LOW_ATTEN, "Pultec Low Atten", 0.0, 13.0),
        stepped(id::PULTEC_HIGH_BOOST_FREQ, "Pultec High Boost Freq", PULTEC_HIGH_BOOST_LABELS, 3),
        decibels(id::PULTEC_HIGH_BOOST, "Pultec High Boost", 0.0, 16.0),
        Parameter::new(
            id::PULTEC_BANDWIDTH,
            "Pultec Bandwidth",
            Unit::Number { decimals: 1 },
            0.0,
            10.0,
            5.0
        ),
        stepped(id::PULTEC_HIGH_ATTEN_FREQ, "Pultec High Atten Freq", PULTEC_HIGH_ATTEN_LABELS, 1),
        decibels(id::PULTEC_HIGH_ATTEN, "Pultec High Atten", 0.0, 16.0),
        percent_of_100(id::PULTEC_DRIVE, "Pultec Drive", 0.0),
        decibels(id::PULTEC_TRIM, "Pultec Trim", -24.0, 24.0),
        // API 550A.
        Parameter::toggle(id::API_EQ_IN, "API EQ In", true),
        stepped(id::API_LOW_FREQ, "API Low Freq", API_LOW_LABELS, 1),
        decibels(id::API_LOW_GAIN, "API Low Gain", -12.0, 12.0),
        stepped(id::API_MID_FREQ, "API Mid Freq", API_MID_LABELS, 2),
        decibels(id::API_MID_GAIN, "API Mid Gain", -12.0, 12.0),
        stepped(id::API_HIGH_FREQ, "API High Freq", API_HIGH_LABELS, 2),
        decibels(id::API_HIGH_GAIN, "API High Gain", -12.0, 12.0),
        percent_of_100(id::API_DRIVE, "API Drive", 0.0),
        decibels(id::API_TRIM, "API Trim", -24.0, 24.0),
        // SSL E and G.
        Parameter::toggle(id::SSL_EQ_IN, "SSL EQ In", true),
        hertz(id::SSL_HPF, "SSL HPF", 20.0, 16.0, 350.0),
        hertz(id::SSL_LPF, "SSL LPF", 22_000.0, 3_000.0, 22_000.0),
        hertz(id::SSL_LF_FREQ, "SSL LF Freq", 100.0, 30.0, 450.0),
        decibels(id::SSL_LF_GAIN, "SSL LF Gain", -15.0, 15.0),
        hertz(id::SSL_LMF_FREQ, "SSL LMF Freq", 800.0, 200.0, 2_500.0),
        decibels(id::SSL_LMF_GAIN, "SSL LMF Gain", -15.0, 15.0),
        hertz(id::SSL_HMF_FREQ, "SSL HMF Freq", 3_000.0, 600.0, 7_000.0),
        decibels(id::SSL_HMF_GAIN, "SSL HMF Gain", -15.0, 15.0),
        hertz(id::SSL_HF_FREQ, "SSL HF Freq", 8_000.0, 1_500.0, 16_000.0),
        decibels(id::SSL_HF_GAIN, "SSL HF Gain", -15.0, 15.0),
        percent_of_100(id::SSL_DRIVE, "SSL Drive", 0.0),
        decibels(id::SSL_TRIM, "SSL Trim", -24.0, 24.0),
    ];
    for b in 0..BANDS {
        all.extend(band(b));
    }
    all.push(Parameter::toggle(id::AUTO_RANGE, "Auto Range", true));
    all.push(choice(id::PHASE_MODE, "Phase Mode", PHASE_MODES, 0));
    all.push(choice(id::LINEAR_PHASE_RES, "Linear Phase Resolution", LINEAR_PHASE_RESOLUTIONS, 1));
    all.push(choice(id::PROPORTIONAL_Q, "Proportional Q", PROPORTIONAL_Q_MODES, 0));
    all.push(Parameter::toggle(id::PHASE_INVERT, "Phase Invert", false));
    for b in 0..BANDS {
        all.push(Parameter::toggle(
            &*band_id(id::BAND_BYPASS, b),
            format!("B{} Bypass", b + 1),
            false,
        ));
    }
    // How the analyser reads: nothing here changes the sound.
    all.push(choice(id::ANALYZER_RESOLUTION, "Analyzer Resolution", ANALYZER_RESOLUTIONS, 2));
    all.push(choice(id::ANALYZER_SPEED, "Analyzer Speed", ANALYZER_SPEEDS, 1));
    all.push(Parameter::new(
        id::ANALYZER_TILT,
        "Analyzer Tilt",
        Unit::Other(String::from("dB/oct")),
        0.0,
        6.0,
        4.5,
    ));
    all.push(Parameter::toggle(id::ANALYZER_FREEZE, "Analyzer Freeze", false));
    all
}

#[cfg(test)]
mod tests;
