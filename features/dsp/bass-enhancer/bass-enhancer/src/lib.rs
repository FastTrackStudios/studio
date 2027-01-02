//! Bass Enhancer's slot order and plain parameter values.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;
mod about;

use alloc::{format, vec::Vec};
use parameters::{Parameter, Taper, Unit};

pub const DEFAULTS: [f64; 15] = [80.107506, 0.5, 0.5, 1., 2.5, 1., 0., 0., 0., 0., 15., 0., 0., 1., 0.];

#[must_use]
pub fn parameters() -> Vec<Parameter> {
    ::parameters::described(listed(), about::about)
}

/// [`parameters`], before what each does is said.
fn listed() -> Vec<Parameter> {
    let pitch = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    let notes = (21..=63).map(|m| format!("{}{}", pitch[m % 12], m / 12 - 1)).collect();
    let choice = |names: &[&str]| Unit::Choice(names.iter().map(|s| (*s).into()).collect());
    [
        ("focus", "Focus", Unit::Hertz, 20., 320.),
        ("harmonics", "Harmonics", Unit::Percent, 0., 1.),
        ("boost", "Boost", Unit::Percent, 0., 1.),
        ("mono", "Mono", Unit::Percent, 0., 1.),
        ("range", "Range (oct)", Unit::Number { decimals: 1 }, 1., 3.),
        ("slope", "Slope", choice(&["12 dB", "24 dB", "48 dB"]), 0., 2.),
        ("pre_delay", "Pre-delay", Unit::Milliseconds, 0., 100.),
        ("oversampling", "Oversampling", Unit::Toggle, 0., 1.),
        ("solo", "Solo", Unit::Toggle, 0., 1.),
        ("key", "Key", choice(&["Frequency", "Note", "MIDI"]), 0., 2.),
        ("note", "Note", Unit::Choice(notes), 0., 42.),
        ("input", "Input", Unit::Decibels, -96., 12.),
        ("output", "Output", Unit::Decibels, -96., 12.),
        ("power", "Power", Unit::Toggle, 0., 1.),
        ("bypass", "Host bypass", Unit::Toggle, 0., 1.),
    ]
    .into_iter()
    .zip(DEFAULTS)
    .map(|((id, name, unit, min, max), value)| {
        let p = Parameter::new(id, name, unit, min, max, value);
        if id == "focus" { p.with_taper(Taper::Logarithmic) } else { p }
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bass_enhancer_contract_round_trips_defaults() {
        let all = parameters();
        assert_eq!(all.len(), DEFAULTS.len());
        for (p, v) in all.iter().zip(DEFAULTS) {
            assert!((p.plain(p.normalize(v)) - v).abs() < 1e-6);
        }
    }
}
