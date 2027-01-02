//! The unison's parameters, as `parameters` describes any processor's:
//! old Studio's FTS Unison plug-in's (`crates/studio-engine/plugins/fx/unison/src/lib.rs`
//! at `6985ad98f`), its ids, names, ranges and defaults, transcribed once
//! and pinned by this crate's tests. Two to eight pitch-shifted voices,
//! detuned symmetrically across ±Detune cents, spread across the stereo
//! field, each delayed a little more than the last, around the dry centre:
//! two voices at full spread are the studio doubler. The voices shift with
//! one of three of the pitch shifter's engines ([`ENGINES`]).
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod about;

use alloc::vec::Vec;

use parameters::{Parameter, ParameterId, Unit};
use pitch::Algorithm;

/// The parameters' ids, as the plug-in has them (persisted: never change).
pub mod id {
    pub const VOICES: &str = "voices";
    pub const DETUNE: &str = "detune";
    pub const SPREAD: &str = "spread";
    pub const DELAY: &str = "delay";
    pub const DRY: &str = "dry";
    pub const WET: &str = "wet";
    pub const ENGINE: &str = "algo";
    pub const OUTPUT: &str = "output";
}

/// The most voices (`pitch-dsp`'s `unison::MAX_VOICES`; its tests hold them equal).
pub const MAX_VOICES: u32 = 8;
/// The fewest.
pub const MIN_VOICES: u32 = 2;

/// The engines the voices shift with, in the plug-in's order: a position in
/// this list is the `algo` parameter's value (anything else is PSOLA, as
/// the plug-in read it).
pub const ENGINES: [Algorithm; 3] = [Algorithm::Psola, Algorithm::Wsola, Algorithm::Granular];
/// Their names, as the plug-in shows them.
pub const ENGINE_NAMES: [&str; 3] = ["PSOLA", "WSOLA", "Granular"];

/// The engine at `index` of [`ENGINES`]; PSOLA out of range.
#[must_use]
pub fn engine(index: usize) -> Algorithm {
    ENGINES.get(index).copied().unwrap_or(Algorithm::Psola)
}

/// How many parameters there are ([`parameters`]' length).
pub const PARAMETER_COUNT: usize = 8;

/// Where parameter `id` is in [`parameters`]: a slot's number for it.
#[must_use]
pub fn position(id: &str) -> Option<usize> {
    parameters().iter().position(|p| p.id == ParameterId::name(id))
}

/// The parameters, in the plug-in's order: a parameter's place here is its
/// number on an effect slot.
#[must_use]
pub fn parameters() -> Vec<Parameter> {
    ::parameters::described(listed(), about::about)
}

/// [`parameters`], before what each does is said.
fn listed() -> Vec<Parameter> {
    alloc::vec![
        Parameter::new(
            id::VOICES,
            "Voices",
            Unit::Number { decimals: 0 },
            f64::from(MIN_VOICES),
            f64::from(MAX_VOICES),
            2.0
        )
        .with_steps(MAX_VOICES - MIN_VOICES + 1),
        Parameter::new(id::DETUNE, "Detune", Unit::Number { decimals: 0 }, 0.0, 50.0, 12.0),
        Parameter::new(id::SPREAD, "Spread", Unit::Percent, 0.0, 1.0, 1.0),
        Parameter::new(id::DELAY, "Delay", Unit::Milliseconds, 0.0, 40.0, 18.0),
        Parameter::new(id::DRY, "Dry", Unit::Percent, 0.0, 1.0, 1.0),
        Parameter::new(id::WET, "Voices Mix", Unit::Percent, 0.0, 1.0, 0.8),
        Parameter::choice(id::ENGINE, "Engine", &ENGINE_NAMES),
        Parameter::new(id::OUTPUT, "Output", Unit::Decibels, -24.0, 24.0, 0.0),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_parameter_keeps_its_rule_has_a_unique_id_and_is_the_plug_ins() {
        let all = parameters();
        assert_eq!(all.len(), PARAMETER_COUNT);
        for p in &all {
            assert_eq!(p.check(), Ok(()), "{:?}", p.id);
        }
        let mut ids: Vec<&ParameterId> = all.iter().map(|p| &p.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), PARAMETER_COUNT, "an id is repeated");
        // The plug-in's ranges and defaults (`UnisonParams::default`).
        let plug_in: [(&str, f64, f64, f64); 8] = [
            (id::VOICES, 2.0, 8.0, 2.0),
            (id::DETUNE, 0.0, 50.0, 12.0),
            (id::SPREAD, 0.0, 1.0, 1.0),
            (id::DELAY, 0.0, 40.0, 18.0),
            (id::DRY, 0.0, 1.0, 1.0),
            (id::WET, 0.0, 1.0, 0.8),
            (id::ENGINE, 0.0, 2.0, 0.0),
            (id::OUTPUT, -24.0, 24.0, 0.0),
        ];
        for (at, (id, min, max, default)) in plug_in.iter().enumerate() {
            assert_eq!(position(id), Some(at), "{id}");
            assert_eq!((all[at].min, all[at].max, all[at].default), (*min, *max, *default), "{id}");
        }
        assert_eq!(all[0].step_count(), Some(7), "two to eight voices");
        assert_eq!(all[6].text(1.0), "WSOLA");
    }

    #[test]
    fn an_engine_out_of_range_is_psola() {
        assert_eq!(engine(2), Algorithm::Granular);
        assert_eq!(engine(9), Algorithm::Psola);
    }
}
