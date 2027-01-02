//! The transient designer's parameters, as `parameters` describes any
//! processor's: what a block of it holds and what automation moves.
//!
//! The numbers are the table `plugin-processors` had in `transient.rs`
//! (`PARAMS`, a `ParamSpec` list), moved here: [`TABLE`] is the one copy,
//! [`parameters`] reads it, and `plugin-processors` builds its `ParamSpec`
//! list from it at compile time. There's no plug-in tree for the transient,
//! so nothing is transcribed.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod about;

use alloc::vec::Vec;

use parameters::{Parameter, Taper, Unit};

/// The parameters' ids (persisted: never change).
pub mod id {
    /// Gain on the attack, dB.
    pub const ATTACK: &str = "attack";
    /// Gain on the sustain, dB.
    pub const SUSTAIN: &str = "sustain";
    /// How long a hit's attack counts, ms.
    pub const ATTACK_TIME: &str = "attack_time";
    /// How long a hit's sustain counts, ms.
    pub const SUSTAIN_TIME: &str = "sustain_time";
    /// Keyed: how long after each hit it shapes, ms.
    pub const KEY_WINDOW: &str = "key_window";
    /// Gain after the shaping, dB.
    pub const OUTPUT: &str = "output";
}

/// One parameter as plain data: what [`TABLE`] holds, readable at compile
/// time (a [`Parameter`] owns its strings, so it can't be).
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: &'static str,
    pub name: &'static str,
    pub unit: Unit,
    pub min: f64,
    pub max: f64,
    pub default: f64,
    pub taper: Taper,
}

/// How many parameters it has.
pub const PARAMETER_COUNT: usize = 6;

/// Gains either side of nothing: even (a skew of 1) about 0 dB.
const AROUND_ZERO: Taper = Taper::SymmetricalSkewed { factor: 1.0, center: 0.0 };
/// The times: nice-plug's `skew_factor(-1)`, more travel at the short end.
const TIME: Taper = Taper::Skewed { factor: 0.5 };

/// Every parameter, in order: a parameter's place here is its number on an
/// effect slot.
pub static TABLE: [Row; PARAMETER_COUNT] = [
    Row {
        id: id::ATTACK,
        name: "Attack",
        unit: Unit::Decibels,
        min: -24.0,
        max: 24.0,
        default: 0.0,
        taper: AROUND_ZERO,
    },
    Row {
        id: id::SUSTAIN,
        name: "Sustain",
        unit: Unit::Decibels,
        min: -24.0,
        max: 24.0,
        default: 0.0,
        taper: AROUND_ZERO,
    },
    Row {
        id: id::ATTACK_TIME,
        name: "Attack Time",
        unit: Unit::Milliseconds,
        min: 1.0,
        max: 50.0,
        default: 10.0,
        taper: TIME,
    },
    Row {
        id: id::SUSTAIN_TIME,
        name: "Sustain Time",
        unit: Unit::Milliseconds,
        min: 20.0,
        max: 1000.0,
        default: 150.0,
        taper: TIME,
    },
    Row {
        id: id::KEY_WINDOW,
        name: "Key Window",
        unit: Unit::Milliseconds,
        min: 10.0,
        max: 2000.0,
        default: 250.0,
        taper: TIME,
    },
    Row {
        id: id::OUTPUT,
        name: "Output",
        unit: Unit::Decibels,
        min: -24.0,
        max: 24.0,
        default: 0.0,
        taper: Taper::Linear,
    },
];

/// Every parameter, described, in [`TABLE`]'s order.
#[must_use]
pub fn parameters() -> Vec<Parameter> {
    ::parameters::described(listed(), about::about)
}

/// [`parameters`], before what each does is said.
fn listed() -> Vec<Parameter> {
    TABLE
        .iter()
        .map(|row| Parameter::new(row.id, row.name, row.unit.clone(), row.min, row.max, row.default).with_taper(row.taper))
        .collect()
}

/// Where parameter `id` is in [`parameters`]: a slot's number for it.
#[must_use]
pub fn position(id: &str) -> Option<usize> {
    TABLE.iter().position(|row| row.id == id)
}

/// Parameter `id`'s default.
#[must_use]
pub fn default(id: &str) -> Option<f64> {
    TABLE.iter().find(|row| row.id == id).map(|row| row.default)
}

#[cfg(test)]
mod tests {
    use parameters::{Normalized, ParameterId};

    use super::*;

    #[test]
    fn every_parameter_keeps_its_rule_and_has_a_unique_id() {
        let all = parameters();
        assert_eq!(all.len(), PARAMETER_COUNT);
        for p in &all {
            assert_eq!(p.check(), Ok(()), "{:?}", p.id);
        }
        let mut ids: Vec<&ParameterId> = all.iter().map(|p| &p.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), PARAMETER_COUNT, "an id is repeated");
    }

    #[test]
    fn each_has_its_place() {
        assert_eq!(position(id::ATTACK), Some(0));
        assert_eq!(position(id::SUSTAIN), Some(1));
        assert_eq!(position(id::ATTACK_TIME), Some(2));
        assert_eq!(position(id::SUSTAIN_TIME), Some(3));
        assert_eq!(position(id::KEY_WINDOW), Some(4));
        assert_eq!(position(id::OUTPUT), Some(5));
        assert_eq!(position("release"), None);
        assert_eq!(default(id::SUSTAIN_TIME), Some(150.0));
        assert_eq!(default("release"), None);
    }

    #[test]
    fn the_gains_rest_at_nothing_in_the_middle_of_their_travel() {
        let all = parameters();
        for at in [0, 1] {
            assert_eq!(all[at].default_position().get(), 0.5);
            assert_eq!(all[at].plain(Normalized::new(0.75)), 12.0);
        }
    }

    #[test]
    fn a_time_knob_travels_as_nice_plugs_skew_of_minus_one_does() {
        // normalized = proportion ^ 0.5: a quarter of the way along the range sits at the middle.
        let sustain = &parameters()[3];
        let quarter = 20.0 + (1000.0 - 20.0) * 0.25;
        assert!((sustain.normalize(quarter).get() - 0.5).abs() < 1e-12);
        assert!((sustain.plain(Normalized::new(0.5)) - quarter).abs() < 1e-9);
    }
}
