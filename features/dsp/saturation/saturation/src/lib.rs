//! The saturator's parameters, as `parameters` describes any processor's:
//! what a block of it holds, what a face draws and what automation moves.
//! And the tables they're made from: the profiles (the circuits a person
//! picks, [`profiles`]) and the curves and switches a profile is made of
//! ([`SaturationCurve`], [`SideShaper`], [`SatFreq`]), moved here from
//! `saturation-dsp` so that a face needs no DSP to list them.
//!
//! The ids, ranges, units, tapers and defaults are the plug-in's
//! (`plugin-core`'s `fx/saturate.rs`, which builds its nice-plug tree;
//! `saturation-view`'s `tests/parameters.rs` holds the two equal). The
//! saturator is a stack of up to [`MAX_STAGES`] complete saturators:
//! [`parameters`] is one stage's, under stage 1's ids; [`stage_id`] names
//! stage *n*'s (`s2_drive`), [`band_id`] an emphasis band's (`efreq_3`), as
//! nice-plug's derive writes them.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod about;
mod curves;
pub mod multiband;
pub mod profiles;
pub mod styles;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use parameters::{Parameter, Taper, Unit};

pub use self::curves::{SatFreq, SaturationCurve, SideShaper};
pub use self::multiband::{
    BandModParam, CrossoverMode, CrossoverSlope, DEFAULT_CROSSOVER_HZ, DEFAULT_NOTE_INDEX, MAX_BANDS, MAX_CROSSOVERS, MAX_MOD_SLOTS,
    MAX_MOD_SOURCES, MidiSourceKind, ModSourceKind, ModTarget, NOTE_VALUE_COUNT, NOTE_VALUE_LABELS, OfflineOversampling,
    OversamplingFactor, XlfoWave,
};
pub use self::styles::{DEFAULT_STYLE_ID, DEFAULT_STYLE_INDEX, STYLE_COUNT, STYLE_FAMILIES, STYLES, StyleFamily, StyleProfile};

/// How many stages the saturator stack holds.
pub const MAX_STAGES: usize = 8;
/// Bands of the emphasis / de-emphasis EQ around the stage
/// (`saturation-dsp`'s `emphasis::BANDS` is this).
pub const EMPHASIS_BANDS: usize = 6;
/// Each emphasis band's starting frequency: a useful spread, all at 0 dB
/// (idle) until moved.
pub const EMPHASIS_DEFAULT_HZ: [f64; EMPHASIS_BANDS] = [80.0, 250.0, 700.0, 1_800.0, 4_500.0, 10_000.0];
/// An emphasis band's shapes, in its shape parameter's order
/// (`saturation-dsp`'s `emphasis::EmphShape`). Only shapes with an inverse:
/// the de-emphasis undoes the emphasis exactly.
pub const EMPHASIS_SHAPE_LABELS: &[&str] = &["Bell", "Low Shelf", "High Shelf"];
/// The profile a new saturator opens on.
pub const DEFAULT_PROFILE: &str = "triode";

/// The parameters' ids, as the plug-in has them (persisted: never change).
pub mod id {
    pub const PROFILE: &str = "profile";
    pub const DRIVE: &str = "drive";
    /// The operating point: shown as "Bias".
    pub const BIAS: &str = "q_point";
    pub const SAG: &str = "sag";
    pub const TILT: &str = "tilt";
    pub const MIX: &str = "mix";
    pub const OUTPUT: &str = "output";
    pub const CHARACTER_A: &str = "chara";
    pub const CHARACTER_B: &str = "charb";
    /// Each emphasis band's, numbered by [`super::band_id`].
    pub const EMPHASIS_SHAPE: &str = "eshape";
    pub const EMPHASIS_FREQ: &str = "efreq";
    pub const EMPHASIS_GAIN: &str = "egain";
    pub const EMPHASIS_Q: &str = "eq";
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

/// nice-plug's `skew_factor(x)`, 2^x, for the exponents used here.
const SKEW_MINUS_2: f64 = 0.25;
const SKEW_MINUS_1_5: f64 = 0.353_553_390_593_273_8;

/// A knob from 0 to 1, shown as a percentage.
fn percent(id: &str, name: &str, default: f64) -> Parameter {
    Parameter::new(id, name, Unit::Percent, 0.0, 1.0, default)
}

fn band(id_base: &str, band: usize, parameter: Parameter) -> Parameter {
    Parameter {
        id: parameters::ParameterId::Name(band_id(id_base, band)),
        ..parameter
    }
}

/// How many parameters one legacy hardware stage has (indices `0..33`).
pub const LEGACY_PARAMETER_COUNT: usize = 9 + 4 * EMPHASIS_BANDS;

/// Total number of parameters ([`parameters`]' length): legacy hardware stage
/// plus the multiband Saturn-class engine and modulation matrix.
pub const PARAMETER_COUNT: usize = LEGACY_PARAMETER_COUNT + multiband::MULTIBAND_PARAMETER_COUNT;

/// Where parameter `id` (stage 1's) is in [`parameters`]: a slot's number for it.
#[must_use]
pub fn position(id: &str) -> Option<usize> {
    parameters().iter().position(|p| p.id == parameters::ParameterId::name(id))
}

/// All saturator parameters in canonical slot order:
/// - `0..LEGACY_PARAMETER_COUNT`: legacy single-stage hardware model & 6-band emphasis EQ
/// - `LEGACY_PARAMETER_COUNT..PARAMETER_COUNT`: multiband engine, per-band controls, and modulation system
///
/// Every legacy trim but drive, mix and output is centred at 0.5 (**noon is the
/// circuit as designed**, `profiles::Controls`).
#[must_use]
pub fn parameters() -> Vec<Parameter> {
    ::parameters::described(listed(), about::about)
}

/// [`parameters`], before what each does is said.
fn listed() -> Vec<Parameter> {
    let names: Vec<&str> = profiles::PROFILES.iter().map(|p| p.name).collect();
    let default_profile = profiles::profile_index(DEFAULT_PROFILE).unwrap_or(0);
    let mut all = alloc::vec![
        Parameter {
            default: default_profile as f64,
            ..Parameter::choice(id::PROFILE, "Space", &names)
        },
        percent(id::DRIVE, "Drive", 0.25),
        percent(id::BIAS, "Bias", 0.5),
        percent(id::SAG, "Sag", 0.5),
        percent(id::TILT, "Tilt", 0.5),
        percent(id::MIX, "Mix", 1.0),
        Parameter::new(id::OUTPUT, "Output", Unit::Decibels, -24.0, 12.0, 0.0),
        percent(id::CHARACTER_A, "Character A", 0.5),
        percent(id::CHARACTER_B, "Character B", 0.5),
    ];
    for (i, default_hz) in EMPHASIS_DEFAULT_HZ.into_iter().enumerate() {
        all.push(band(
            id::EMPHASIS_SHAPE,
            i,
            Parameter::choice(id::EMPHASIS_SHAPE, "Emph Shape", EMPHASIS_SHAPE_LABELS),
        ));
        all.push(band(
            id::EMPHASIS_FREQ,
            i,
            Parameter::new(id::EMPHASIS_FREQ, "Emph Freq", Unit::Hertz, 20.0, 20_000.0, default_hz)
                .with_taper(Taper::Skewed { factor: SKEW_MINUS_2 }),
        ));
        all.push(band(
            id::EMPHASIS_GAIN,
            i,
            Parameter::new(id::EMPHASIS_GAIN, "Emph Gain", Unit::Decibels, -12.0, 12.0, 0.0),
        ));
        all.push(band(
            id::EMPHASIS_Q,
            i,
            Parameter::new(id::EMPHASIS_Q, "Emph Q", Unit::Number { decimals: 2 }, 0.1, 18.0, 0.707)
                .with_taper(Taper::Skewed { factor: SKEW_MINUS_1_5 }),
        ));
    }
    all.extend(multiband::multiband_parameters());
    all
}

#[cfg(test)]
mod tests;
