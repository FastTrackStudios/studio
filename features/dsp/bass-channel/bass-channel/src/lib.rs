//! Stable slot order and plain controls of the three parallel bass paths.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;
mod about;

use alloc::vec::Vec;
use parameters::{Parameter, ParameterId, Unit};

pub const MICS: [&str; 7] = ["Dynamic A", "Dynamic B", "Dynamic C", "Condenser", "Ribbon A", "Ribbon B", "Custom"];
pub const PARAMETER_COUNT: usize = 43;
pub type Values = [f64; PARAMETER_COUNT];
pub const DEFAULTS: Values = [
    0., 0., 1., -80., 0., 1., 1., 0.5, 200., -12., 1., 0.5, -12., 1., 0.5, 800., -12., 1., 0., 0., 0., 0., 0., 0., 1., 1., 0., 0.5, 0., 0.,
    0., 0., 1., 4., 0.5, 0., 0., 0., 0., 0., 0., 0., 0.,
];
pub fn position(id: &str) -> Option<usize> {
    parameters().iter().position(|p| p.id == ParameterId::name(id))
}
pub fn parameters() -> Vec<Parameter> {
    ::parameters::described(listed(), about::about)
}

/// [`parameters`], before what each does is said.
fn listed() -> Vec<Parameter> {
    use Unit::{Decibels as Db, Hertz as Hz, Percent};
    let db = |id, name| Parameter::new(id, name, Db, -48., 0., -12.);
    let on = |id, name| Parameter::toggle(id, name, true);
    let eq = |id, name| Parameter::new(id, name, Db, -12., 12., 0.);
    let mut p = alloc::vec![
        Parameter::new("input", "Input", Db, -24., 24., 0.),
        Parameter::new("output", "Output", Db, -24., 24., 0.),
        on("gate", "Gate"),
        Parameter::new("threshold", "Threshold", Db, -96., 0., -80.),
        Parameter::new("transpose", "Transpose", Unit::Semitones, -12., 12., 0.).with_steps(25),
        on("strip", "Channel"),
        on("low", "Low"),
        Parameter::new("compression", "Compression", Percent, 0., 1., 0.5),
        Parameter::new("low_pass", "Low pass", Hz, 70., 400., 200.),
        db("low_level", "Low level"),
        on("mid", "Mid"),
        Parameter::new("mid_drive", "Mid drive", Percent, 0., 1., 0.5),
        db("mid_level", "Mid level"),
        on("high", "High"),
        Parameter::new("high_drive", "High drive", Percent, 0., 1., 0.5),
        Parameter::new("high_pass", "High pass", Hz, 100., 2000., 800.),
        db("high_level", "High level"),
        on("eq", "EQ"),
        eq("shelf_low", "100 Hz"),
        eq("eq_250", "250 Hz"),
        eq("eq_500", "500 Hz"),
        eq("eq_1000", "1 kHz"),
        eq("eq_1500", "1.5 kHz"),
        eq("shelf_high", "5 kHz"),
        on("cab", "Cabinet"),
    ];
    for [enabled, mic, position, distance, level, pan, phase] in [
        ["a", "a_mic", "a_position", "a_distance", "a_level", "a_pan", "a_phase"],
        ["b", "b_mic", "b_position", "b_distance", "b_level", "b_pan", "b_phase"],
    ] {
        p.extend([
            on(enabled, if enabled == "a" { "Mic A" } else { "Mic B" }),
            Parameter::choice(mic, "Microphone", &MICS),
            Parameter::new(position, "Position", Percent, 0., 1., 0.5),
            Parameter::new(distance, "Distance", Percent, 0., 1., 0.),
            Parameter::new(level, "Level", Db, -40., 6., 0.),
            Parameter::new(pan, "Pan", Unit::Number { decimals: 2 }, -1., 1., 0.),
            Parameter::toggle(phase, "Invert", false),
        ]);
    }
    p[33].default = 4.;
    p.push(Parameter::toggle("stereo", "Stereo", false));
    p.push(Parameter::toggle("splice", "Fast pitch", false));
    p.push(Parameter::toggle("dynamic_drive", "Dynamic drive", false));
    p.push(Parameter::toggle("link_cab", "Link low to microphones", false));
    p
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_slot_has_one_id_and_its_reset_value() {
        let p = parameters();
        assert_eq!(p.len(), PARAMETER_COUNT);
        for (i, control) in p.iter().enumerate() {
            control.check().unwrap();
            assert_eq!(control.default, DEFAULTS[i]);
            let ParameterId::Name(id) = &control.id else {
                panic!("named controls")
            };
            assert_eq!(position(id), Some(i));
        }
        assert_eq!(position("unknown"), None);
    }
}
