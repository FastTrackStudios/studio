//! The NAM's parameters, as `parameters` describes any processor's: what a
//! slot holding `fts:nam` numbers, what a face draws and what automation
//! moves.
//!
//! A Neural Amp Modeler capture is selected by data, not a parameter: the
//! slot's state names the `.nam` file, as the sampler's names its library.
//! A capture has no knobs of its own (its gain, tone and voicing are baked
//! into the model when it's trained), so its parameters are the trims
//! around it: the input, driving the capture harder or softer, and the
//! output, levelling it. Ids, names, ranges and defaults are old Studio's
//! FTS NAM plug-in's (`plugins/signal/nam/src/lib.rs` at `6985ad98f`, its
//! `NamParams`); `amp-sim-dsp`'s `NamProcessor` holds them as
//! `input_gain_db` and `output_gain_db`.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod about;

use alloc::vec::Vec;

use parameters::{Parameter, Unit};

/// The trims' range, dB.
pub const MIN_TRIM_DB: f64 = -24.0;
pub const MAX_TRIM_DB: f64 = 24.0;

/// The parameters' ids, as the plug-in has them (persisted: never change).
pub mod id {
    pub const INPUT: &str = "input_db";
    pub const OUTPUT: &str = "output_db";
}

/// Each parameter's number: its place in [`parameters`].
pub mod number {
    pub const INPUT: u32 = 0;
    pub const OUTPUT: u32 = 1;
}

/// How many parameters the NAM has ([`parameters`]' length).
pub const PARAMETER_COUNT: usize = 2;

/// Where parameter `id` is in [`parameters`]: a slot's number for it.
#[must_use]
pub fn position(id: &str) -> Option<usize> {
    parameters().iter().position(|p| p.id == parameters::ParameterId::name(id))
}

/// The NAM's parameters, in the plug-in's order: a parameter's place here
/// is its number on an effect slot.
#[must_use]
pub fn parameters() -> Vec<Parameter> {
    ::parameters::described(listed(), about::about)
}

/// [`parameters`], before what each does is said.
fn listed() -> Vec<Parameter> {
    alloc::vec![
        Parameter::new(id::INPUT, "Input Gain", Unit::Decibels, MIN_TRIM_DB, MAX_TRIM_DB, 0.0),
        Parameter::new(id::OUTPUT, "Output Gain", Unit::Decibels, MIN_TRIM_DB, MAX_TRIM_DB, 0.0),
    ]
}

#[cfg(test)]
mod tests {
    use parameters::{Normalized, ParameterId};

    use super::*;

    #[test]
    fn every_parameter_keeps_its_rule_and_has_a_unique_id() {
        let all = parameters();
        for p in &all {
            assert_eq!(p.check(), Ok(()), "{:?}", p.id);
        }
        assert_eq!(all.len(), PARAMETER_COUNT);
        assert_ne!(all[0].id, all[1].id);
        assert_eq!(position(id::INPUT), Some(number::INPUT as usize));
        assert_eq!(position(id::OUTPUT), Some(number::OUTPUT as usize));
        assert_eq!(position("capture"), None, "the capture is data, not a parameter");
    }

    #[test]
    fn the_trims_are_the_plugins_linear_24_db_either_way_from_unity() {
        for p in parameters() {
            assert_eq!((p.min, p.max, p.default), (-24.0, 24.0, 0.0), "{:?}", p.id);
            assert_eq!(p.plain(Normalized::new(0.5)), 0.0);
            assert_eq!(p.plain(Normalized::new(0.75)), 12.0);
            assert_eq!(p.text(-6.0), "-6.0 dB");
        }
        assert_eq!(parameters()[0].id, ParameterId::name("input_db"));
    }
}
