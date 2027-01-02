//! The reverb's parameters, as `parameters` describes any processor's: what
//! a block of it holds, what a face draws and what automation moves. And
//! the tables they're made from: the profiles (the spaces a person picks,
//! [`profiles`]) and the engines behind them ([`AlgorithmType`],
//! [`Family`]), moved here from `reverb-dsp` so that a face needs no DSP.
//!
//! The ids, ranges, units, tapers and defaults are the plug-in's
//! (`plugin-core`'s `fx/reverb.rs` at `740348db8`, which builds its
//! nice-plug tree; `reverb-view`'s `tests/parameters.rs` holds the two
//! equal). The reverb is a stack of up to [`MAX_STAGES`] complete
//! reverbs: [`parameters`] is one stage's, under stage 1's ids;
//! [`stage_id`] names stage *n*'s (`s2_decay`), [`band_id`] a band's
//! (`pfreq_3`), as nice-plug's derive writes them.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod about;
mod algorithm;
pub mod live;
mod maths;
pub mod profiles;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use parameters::{Parameter, Taper, Unit};

pub use self::algorithm::{AlgorithmType, Family};

/// How many stages the reverb stack holds.
pub const MAX_STAGES: usize = 8;
/// Bands of the EQ after the tail (moved from `reverb-dsp`'s `chain`).
pub const POST_EQ_BANDS: usize = 6;
/// Bands of the EQ on the decay rate (moved from `reverb-dsp`'s `algorithm`).
pub const DECAY_BANDS: usize = 8;
/// The longest pre-delay, seconds (moved from `reverb-dsp`'s `chain`).
pub const MAX_PREDELAY_S: f64 = 1.5;
/// The shortest and longest decay in the Time mode, seconds.
pub const MIN_DECAY_S: f64 = 0.1;
pub const MAX_DECAY_S: f64 = 120.0;
/// How many note values a synced time picks from (`dsp_core::time::MusicalTime::COUNT`;
/// `reverb-dsp`'s tests hold them equal).
pub const NOTE_VALUES: u32 = 21;
/// The note values the pre-delay and the decay start at, as indices into
/// `dsp_core::time::MusicalTime::ALL` (a sixteenth, a half).
pub const PREDELAY_DEFAULT_NOTE: u32 = 12;
pub const DECAY_DEFAULT_NOTE: u32 = 3;
/// The profile a new reverb opens on.
pub const DEFAULT_PROFILE: &str = "hall_concert";

pub const DECAY_MODE_LABELS: &[&str] = &["%", "Time", "Sync"];
pub const POST_SHAPE_LABELS: &[&str] = &["Bell", "Low Shelf", "High Shelf", "Low Cut", "High Cut"];
pub const DECAY_SHAPE_LABELS: &[&str] = &["Bell", "Low Shelf", "High Shelf"];
/// How steep a post band's low or high cut is, dB an octave, in the order
/// of [`id::POST_SLOPE`]'s choices.
pub const POST_SLOPES_DB: [u32; 9] = [6, 12, 18, 24, 30, 36, 48, 72, 96];
pub const POST_SLOPE_LABELS: &[&str] = &[
    "6 dB/oct",
    "12 dB/oct",
    "18 dB/oct",
    "24 dB/oct",
    "30 dB/oct",
    "36 dB/oct",
    "48 dB/oct",
    "72 dB/oct",
    "96 dB/oct",
];
/// The slope a cut starts at: 12 dB an octave.
pub const POST_DEFAULT_SLOPE: usize = 1;
/// What a post band is on.
pub const POST_PLACE_LABELS: &[&str] = &["Stereo", "Left", "Right", "Mid", "Side"];
/// The decay rate over everything, as a multiple of the decay time.
pub const MIN_DECAY_RATE: f64 = 0.25;
pub const MAX_DECAY_RATE: f64 = 4.0;
/// How long the gate holds after the input stops, ms, and what it starts at.
pub const MIN_GATE_HOLD_MS: f64 = 10.0;
pub const MAX_GATE_HOLD_MS: f64 = 4000.0;
pub const GATE_HOLD_DEFAULT_MS: f64 = 250.0;
/// The most the reverb's own level goes up or down, dB.
pub const MAX_WET_GAIN_DB: f64 = 36.0;
/// The note value the gate's hold starts at (a quarter).
pub const GATE_DEFAULT_NOTE: u32 = 6;

/// The parameters' ids, as the plug-in has them (persisted: never change).
pub mod id {
    pub const PROFILE: &str = "profile";
    pub const DECAY: &str = "decay";
    pub const SIZE: &str = "size";
    pub const PREDELAY_SYNC: &str = "pre_sync";
    pub const PREDELAY_NOTE: &str = "pre_div";
    pub const PREDELAY: &str = "predelay";
    pub const DAMPING: &str = "damping";
    pub const TONE: &str = "tone";
    pub const WIDTH: &str = "width";
    pub const MIX: &str = "mix";
    pub const DIFFUSION: &str = "diffusion";
    pub const MODULATION: &str = "modulation";
    pub const BASS: &str = "bass";
    pub const CHARACTER_A: &str = "chara";
    pub const CHARACTER_B: &str = "charb";
    pub const SHIMMER_INTERVAL: &str = "shimint";
    pub const SPRINGS: &str = "springs";
    pub const HARMONICS: &str = "harmonics";
    pub const SINGERS: &str = "singers";
    pub const REGEN: &str = "regen";
    pub const CHOP: &str = "chop";
    pub const DECAY_MODE: &str = "decay_mode";
    pub const DECAY_TIME: &str = "decay_time";
    pub const DECAY_NOTE: &str = "decay_div";
    /// Each post-EQ band's, numbered by [`super::band_id`].
    pub const POST_SHAPE: &str = "pshape";
    pub const POST_FREQ: &str = "pfreq";
    pub const POST_GAIN: &str = "pgain";
    pub const POST_Q: &str = "pq";
    /// Each decay-EQ band's.
    pub const DECAY_SHAPE: &str = "dshape";
    pub const DECAY_FREQ: &str = "dfreq";
    pub const DECAY_RATE: &str = "drate";
    pub const DECAY_Q: &str = "dq";

    // Added after the plug-in's own, and appended after them everywhere.
    /// How much longer or shorter everything decays.
    pub const DECAY_RATE_ALL: &str = "decay_rate";
    /// Each decay band's: whether it is on, and whether it is a notch (a
    /// bell at the shortest rate there is, whatever its rate says).
    pub const DECAY_ON: &str = "don";
    pub const DECAY_NOTCH: &str = "dnotch";
    /// Each post-EQ band's: whether it is on, how steep its cut is and what
    /// it is on.
    pub const POST_ON: &str = "pon";
    pub const POST_SLOPE: &str = "pslope";
    pub const POST_PLACE: &str = "pplace";
    /// Hold the tail, and take nothing more in.
    pub const FREEZE: &str = "freeze";
    /// How far the reverb goes down while something plays.
    pub const DUCK: &str = "duck";
    /// The gate after the tail, and how long it holds after the input stops.
    pub const GATE: &str = "gate";
    pub const GATE_HOLD: &str = "gate_hold";
    pub const GATE_SYNC: &str = "gate_sync";
    pub const GATE_NOTE: &str = "gate_div";
    /// How loud the reverb itself is, whatever the mix.
    pub const WET_GAIN: &str = "wet_gain";
}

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

/// Band `i` of `count`'s starting frequency: spread evenly in pitch from
/// 80 Hz to 10 kHz.
#[must_use]
pub fn band_default_hz(i: usize, count: usize) -> f64 {
    const LOW_HZ: f64 = 80.0;
    const HIGH_HZ: f64 = 10_000.0;
    if count <= 1 {
        return LOW_HZ;
    }
    let t = i.min(count - 1) as f64 / (count - 1) as f64;
    LOW_HZ * maths::powf(HIGH_HZ / LOW_HZ, t)
}

/// nice-plug's `skew_factor(x)`, 2^x, for the exponents used here.
const SKEW_MINUS_2: f64 = 0.25;
const SKEW_MINUS_1_5: f64 = 0.353_553_390_593_273_8;
const SKEW_MINUS_1_2: f64 = 0.435_275_281_648_062_06;

fn percent(id: &str, name: &str, default: f64) -> Parameter {
    Parameter::new(id, name, Unit::Percent, 0.0, 1.0, default)
}

fn choice(id: &str, name: &str, names: &[&str], default: usize) -> Parameter {
    Parameter {
        default: default as f64,
        ..Parameter::choice(id, name, names)
    }
}

fn note(id: &str, name: &str, default: u32) -> Parameter {
    Parameter {
        default: f64::from(default),
        ..Parameter::choice(id, name, &::parameters::NOTE_VALUES)
    }
}

fn band(id_base: &str, band: usize, parameter: Parameter) -> Parameter {
    Parameter {
        id: parameters::ParameterId::Name(band_id(id_base, band)),
        ..parameter
    }
}

fn band_freq(id_base: &str, name: &str, i: usize, count: usize) -> Parameter {
    let default = band_default_hz(i, count);
    band(
        id_base,
        i,
        Parameter::new(id_base, name, Unit::Hertz, 20.0, 20_000.0, default).with_taper(Taper::Skewed { factor: SKEW_MINUS_2 }),
    )
}

fn band_q(id_base: &str, name: &str, i: usize) -> Parameter {
    band(
        id_base,
        i,
        Parameter::new(id_base, name, Unit::Number { decimals: 2 }, 0.1, 18.0, 0.707).with_taper(Taper::Skewed { factor: SKEW_MINUS_1_5 }),
    )
}

/// How many of a stage's parameters come first, as the plug-in had them
/// before [`id::DECAY_RATE_ALL`] and what follows it.
pub const FIRST_PARAMETER_COUNT: usize = 21 + 4 * POST_EQ_BANDS + 4 * DECAY_BANDS + 3;
/// How many parameters one stage has ([`parameters`]' length).
pub const PARAMETER_COUNT: usize = FIRST_PARAMETER_COUNT + 1 + 2 * DECAY_BANDS + 3 * POST_EQ_BANDS + 7;

/// Where parameter `id` (stage 1's) is in [`parameters`]: a slot's number for it.
#[must_use]
pub fn position(id: &str) -> Option<usize> {
    parameters().iter().position(|p| p.id == parameters::ParameterId::name(id))
}

/// One stage's parameters, under stage 1's ids, in the plug-in's order: a
/// parameter's place here is its number on an effect slot.
#[must_use]
pub fn parameters() -> Vec<Parameter> {
    ::parameters::described(listed(), about::about)
}

/// [`parameters`], before what each does is said.
fn listed() -> Vec<Parameter> {
    let names: Vec<&str> = profiles::PROFILES.iter().map(|p| p.name).collect();
    let default_profile = profiles::profile_index(DEFAULT_PROFILE).unwrap_or(0);
    let mut all = alloc::vec![
        choice(id::PROFILE, "Space", &names, default_profile),
        percent(id::DECAY, "Decay", 0.5),
        percent(id::SIZE, "Size", 0.5),
        Parameter::toggle(id::PREDELAY_SYNC, "Pre-Delay Sync", false),
        note(id::PREDELAY_NOTE, "Pre-Delay Div", PREDELAY_DEFAULT_NOTE),
        Parameter::new(id::PREDELAY, "Pre-Delay", Unit::Milliseconds, 0.0, MAX_PREDELAY_S * 1000.0, 20.0)
            .with_taper(Taper::Skewed { factor: SKEW_MINUS_2 }),
        percent(id::DAMPING, "Damping", 0.3),
        percent(id::TONE, "Tone", 0.5),
        Parameter::new(id::WIDTH, "Width", Unit::Percent, 0.0, 2.0, 1.0),
        percent(id::MIX, "Mix", 0.5),
        percent(id::DIFFUSION, "Diffusion", 0.7),
        percent(id::MODULATION, "Modulation", 0.2),
        Parameter::new(id::BASS, "Bass", Unit::Number { decimals: 2 }, 0.0, 2.0, 1.0),
        percent(id::CHARACTER_A, "Character A", 0.5),
        percent(id::CHARACTER_B, "Character B", 0.5),
        Parameter::new(id::SHIMMER_INTERVAL, "Interval", Unit::Semitones, -12.0, 12.0, 12.0),
        Parameter::new(id::SPRINGS, "Springs", Unit::Number { decimals: 0 }, 1.0, 3.0, 2.0).with_steps(3),
        percent(id::HARMONICS, "Harmonics", 0.0),
        percent(id::SINGERS, "Singers", 0.3),
        percent(id::REGEN, "Regen", 0.35),
        percent(id::CHOP, "Chop", 0.0),
    ];
    for i in 0..POST_EQ_BANDS {
        all.push(band(id::POST_SHAPE, i, choice(id::POST_SHAPE, "Post Shape", POST_SHAPE_LABELS, 0)));
        all.push(band_freq(id::POST_FREQ, "Post Freq", i, POST_EQ_BANDS));
        all.push(band(
            id::POST_GAIN,
            i,
            Parameter::new(id::POST_GAIN, "Post Gain", Unit::Decibels, -24.0, 24.0, 0.0),
        ));
        all.push(band_q(id::POST_Q, "Post Q", i));
    }
    for i in 0..DECAY_BANDS {
        all.push(band(
            id::DECAY_SHAPE,
            i,
            choice(id::DECAY_SHAPE, "Decay Shape", DECAY_SHAPE_LABELS, 0),
        ));
        all.push(band_freq(id::DECAY_FREQ, "Decay Freq", i, DECAY_BANDS));
        all.push(band(
            id::DECAY_RATE,
            i,
            Parameter::new(id::DECAY_RATE, "Decay Rate", Unit::Decibels, -12.0, 12.0, 0.0),
        ));
        all.push(band_q(id::DECAY_Q, "Decay Q", i));
    }
    all.push(choice(id::DECAY_MODE, "Decay Mode", DECAY_MODE_LABELS, 0));
    all.push(
        Parameter::new(id::DECAY_TIME, "Decay Time", Unit::Seconds, MIN_DECAY_S, MAX_DECAY_S, 2.0)
            .with_taper(Taper::Skewed { factor: SKEW_MINUS_2 }),
    );
    all.push(note(id::DECAY_NOTE, "Decay Div", DECAY_DEFAULT_NOTE));
    all.extend(more_parameters());
    all
}

/// The parameters after the first [`FIRST_PARAMETER_COUNT`]. A new one goes
/// after them: a slot keeps a parameter by its place. Each starts at what
/// the reverb did without it.
fn more_parameters() -> Vec<Parameter> {
    let mut all = alloc::vec![
        Parameter::new(
            id::DECAY_RATE_ALL,
            "Decay Rate All",
            Unit::Percent,
            MIN_DECAY_RATE,
            MAX_DECAY_RATE,
            1.0
        )
        .with_taper(Taper::Skewed { factor: SKEW_MINUS_1_2 }),
    ];
    for i in 0..DECAY_BANDS {
        all.push(band(id::DECAY_ON, i, Parameter::toggle(id::DECAY_ON, "Decay On", true)));
        all.push(band(id::DECAY_NOTCH, i, Parameter::toggle(id::DECAY_NOTCH, "Decay Notch", false)));
    }
    for i in 0..POST_EQ_BANDS {
        all.push(band(id::POST_ON, i, Parameter::toggle(id::POST_ON, "Post On", true)));
        all.push(band(
            id::POST_SLOPE,
            i,
            choice(id::POST_SLOPE, "Post Slope", POST_SLOPE_LABELS, POST_DEFAULT_SLOPE),
        ));
        all.push(band(id::POST_PLACE, i, choice(id::POST_PLACE, "Post Place", POST_PLACE_LABELS, 0)));
    }
    all.extend([
        Parameter::toggle(id::FREEZE, "Freeze", false),
        percent(id::DUCK, "Ducking", 0.0),
        Parameter::toggle(id::GATE, "Gate", false),
        Parameter::new(
            id::GATE_HOLD,
            "Gate Hold",
            Unit::Milliseconds,
            MIN_GATE_HOLD_MS,
            MAX_GATE_HOLD_MS,
            GATE_HOLD_DEFAULT_MS,
        )
        .with_taper(Taper::Skewed { factor: SKEW_MINUS_2 }),
        Parameter::toggle(id::GATE_SYNC, "Gate Sync", false),
        note(id::GATE_NOTE, "Gate Div", GATE_DEFAULT_NOTE),
        Parameter::new(id::WET_GAIN, "Wet Level", Unit::Decibels, -MAX_WET_GAIN_DB, MAX_WET_GAIN_DB, 0.0),
    ]);
    all
}

#[cfg(test)]
mod tests;
