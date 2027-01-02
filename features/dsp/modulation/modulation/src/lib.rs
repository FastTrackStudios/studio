//! The modulation effects' parameters (chorus, flanger, phaser, vibrato,
//! tremolo, wah: one effect, six families of circuits), as `parameters` describes any
//! processor's, and the tables they're made from: the profiles (the
//! circuits a person picks, [`profiles`]) and the enums naming the modes
//! behind them ([`EngineType`], [`EffectType`], [`TremMode`],
//! [`AnalogStyle`], [`WahSource`], [`WahMode`]), moved here from
//! `modulation-dsp` so that a face needs no DSP.
//!
//! The ids, names, ranges and defaults are the plug-in's (`plugin-core`'s
//! `fx/modulation.rs`, which builds its nice-plug tree; `modulation-view`'s
//! `tests/parameters.rs` holds the two equal). Rate, depth and mix are
//! absolute; the four circuit knobs are trims where 0.5 is the circuit as
//! designed (`modulation-dsp`'s `profiles::apply` says what each does).
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod about;
mod kinds;
pub mod profiles;

use alloc::vec::Vec;

use parameters::{Parameter, Reading, Unit};

pub use self::kinds::{AnalogStyle, EffectType, EngineType, TremMode, WahMode, WahSource};

/// How many note values a synced rate picks from (`dsp_core::time::MusicalTime::COUNT`;
/// `modulation-engine`'s tests hold them equal).
pub const NOTE_VALUES: u32 = 21;
/// The note value one synced cycle starts at: a quarter, as an index into
/// `dsp_core::time::MusicalTime::ALL`.
pub const DEFAULT_NOTE: u32 = 6;
/// What the rate knob's two ends are, Hz (`modulation-dsp`'s
/// `profiles::rate_hz_from`; `modulation-engine`'s tests hold them equal).
pub const SLOWEST_HZ: f64 = 0.05;
pub const FASTEST_HZ: f64 = 20.0;
/// The profile a new modulator opens on.
pub const DEFAULT_PROFILE: &str = "juno";
/// The output trim's range, dB.
pub const MIN_OUTPUT_DB: f64 = -24.0;
pub const MAX_OUTPUT_DB: f64 = 12.0;

/// The parameters' ids, as the plug-in has them (persisted: never change).
pub mod id {
    pub const PROFILE: &str = "profile";
    /// Normalized: `modulation-dsp`'s `profiles::rate_hz_from` reads it in
    /// Hz (0.05 to 20, exponential), as the plug-in shows it.
    pub const RATE: &str = "rate";
    pub const DEPTH: &str = "depth";
    pub const MIX: &str = "mix";
    pub const OUTPUT: &str = "output";
    /// The circuit's own four knobs; a profile's [`crate::profiles::Voicing::knobs`]
    /// says what each does.
    pub const KNOB_A: &str = "knoba";
    pub const KNOB_B: &str = "knobb";
    pub const KNOB_C: &str = "knobc";
    pub const KNOB_D: &str = "knobd";
    pub const RATE_SYNC: &str = "rate_sync";
    pub const RATE_NOTE: &str = "rate_div";
    /// Which of the circuits added since ([`crate::profiles::ADDED`], from 1)
    /// plays instead of [`PROFILE`]'s; 0 on the ones it lists. A choice is
    /// saved as its share of the list, so a longer list would open old songs
    /// on other circuits.
    pub const ADDED: &str = "circuit_added";
}

/// How many parameters there are ([`parameters`]' length).
pub const PARAMETER_COUNT: usize = 12;

/// Where parameter `id` is in [`parameters`]: a slot's number for it.
#[must_use]
pub fn position(id: &str) -> Option<usize> {
    parameters().iter().position(|p| p.id == parameters::ParameterId::name(id))
}

fn percent(id: &str, name: &str, default: f64) -> Parameter {
    Parameter::new(id, name, Unit::Percent, 0.0, 1.0, default)
}

/// The parameters, in the plug-in's order: a parameter's place here is its
/// number on an effect slot.
#[must_use]
pub fn parameters() -> Vec<Parameter> {
    ::parameters::described(listed(), about::about)
}

/// [`parameters`], before what each does is said.
fn listed() -> Vec<Parameter> {
    let names: Vec<&str> = profiles::PROFILES.iter().map(|p| p.name).collect();
    let default_profile = profiles::profile_index(DEFAULT_PROFILE).unwrap_or(0);
    alloc::vec![
        Parameter {
            default: default_profile as f64,
            ..Parameter::choice(id::PROFILE, "Circuit", &names)
        },
        // Held as a place, read in Hz: the same curve the circuits play.
        Parameter::new(id::RATE, "Rate", Unit::Hertz, 0.0, 1.0, 0.5).with_reading(Reading::Between {
            low: SLOWEST_HZ,
            high: FASTEST_HZ,
        }),
        percent(id::DEPTH, "Depth", 0.5),
        percent(id::MIX, "Mix", 0.5),
        Parameter::new(id::OUTPUT, "Output", Unit::Decibels, MIN_OUTPUT_DB, MAX_OUTPUT_DB, 0.0),
        percent(id::KNOB_A, "Knob A", 0.5),
        percent(id::KNOB_B, "Knob B", 0.5),
        percent(id::KNOB_C, "Knob C", 0.5),
        percent(id::KNOB_D, "Knob D", 0.5),
        Parameter::toggle(id::RATE_SYNC, "Rate Sync", false),
        Parameter {
            default: f64::from(DEFAULT_NOTE),
            ..Parameter::choice(id::RATE_NOTE, "Rate Div", &::parameters::NOTE_VALUES)
        },
        // Its steps are fixed too, with places left for more circuits.
        Parameter::new(
            id::ADDED,
            "Added Circuit",
            Unit::Number { decimals: 0 },
            0.0,
            f64::from(profiles::ADDED_PLACES - 1),
            0.0
        )
        .with_steps(profiles::ADDED_PLACES),
    ]
}

#[cfg(test)]
mod tests;
