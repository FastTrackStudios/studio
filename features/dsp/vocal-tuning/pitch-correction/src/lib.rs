//! Live pitch correction's controls, in slot order: a voice is brought to the
//! notes of a key as it's sung.
//!
//! The note editor (`vocal-tuning`) moves the notes of a recording one by one;
//! this follows whatever comes in. They share their scales.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::vec::Vec;

use parameters::{Parameter, Unit};
use vocal_tuning::ScaleKind;

pub const COUNT: usize = 11;

pub const KEYS: [&str; 12] = ["C", "C♯", "D", "E♭", "E", "F", "F♯", "G", "A♭", "A", "B♭", "B"];

const SCALES: [&str; ScaleKind::ALL.len()] = [
    "Chromatic",
    "Major",
    "Minor",
    "Harmonic minor",
    "Melodic minor",
    "Major pentatonic",
    "Minor pentatonic",
    "Blues",
    "Dorian",
    "Phrygian",
    "Lydian",
    "Mixolydian",
    "Locrian",
];

/// Who sings: the lowest note looked for, in Hz. The higher it is, the
/// shorter the wait and the surer the pitch.
pub const VOICES: [(&str, f64); 4] = [("Soprano", 170.0), ("Alto, tenor", 100.0), ("Low male", 65.0), ("Instrument", 40.0)];

const VOICE_NAMES: [&str; VOICES.len()] = [VOICES[0].0, VOICES[1].0, VOICES[2].0, VOICES[3].0];

/// Plain values are milliseconds, semitones, Hz, dB, 0 to 1 for a percent,
/// and a choice's place.
#[must_use]
pub fn parameters() -> Vec<Parameter> {
    let percent = |id, label, value| Parameter::new(id, label, Unit::Percent, 0.0, 1.0, value);
    alloc::vec![
        Parameter::choice("key", "Key", &KEYS),
        Parameter::choice("scale", "Scale", &SCALES),
        Parameter::new("speed", "Retune speed", Unit::Milliseconds, 0.0, 400.0, 25.0),
        percent("humanise", "Humanise", 0.0),
        percent("amount", "Amount", 1.0),
        Parameter::new("formant", "Formant", Unit::Semitones, -12.0, 12.0, 0.0),
        Parameter::choice("voice", "Voice", &VOICE_NAMES),
        Parameter::choice("latency", "Latency", &["Exact", "Low"]),
        Parameter::new("reference", "Reference", Unit::Hertz, 415.0, 466.0, 440.0),
        percent("mix", "Mix", 1.0),
        Parameter::new("output", "Output", Unit::Decibels, -24.0, 24.0, 0.0),
    ]
}

/// The notes of a key, C first, from its two choices' places.
#[must_use]
pub fn notes(key: usize, scale: usize) -> [bool; 12] {
    let steps = ScaleKind::ALL.get(scale).copied().unwrap_or_default().steps();
    core::array::from_fn(|note| steps.iter().any(|&step| (key + usize::from(step)) % 12 == note))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_control_says_its_default_and_reads_it_back() {
        let all = parameters();
        assert_eq!(all.len(), COUNT);
        for parameter in all {
            assert!(
                (parameter.plain(parameter.default_position()) - parameter.default).abs() < 0.01,
                "{}",
                parameter.id
            );
            assert_eq!(
                parameter.parse(&parameter.text(parameter.default)),
                Ok(parameter.default),
                "{}",
                parameter.id
            );
        }
    }

    #[test]
    fn the_scales_are_the_note_editors_in_its_order() {
        for (name, kind) in SCALES.iter().zip(ScaleKind::ALL) {
            assert_eq!(name.to_lowercase(), kind.name());
        }
    }

    #[test]
    fn a_keys_notes_begin_on_it() {
        let named = |key, scale| {
            KEYS.iter()
                .zip(notes(key, scale))
                .filter(|(_, is)| *is)
                .map(|(name, _)| *name)
                .collect::<Vec<_>>()
        };
        assert_eq!(named(0, 1), ["C", "D", "E", "F", "G", "A", "B"]);
        assert_eq!(named(9, 2), ["C", "D", "E", "F", "G", "A", "B"]);
        assert_eq!(named(2, 1), ["C♯", "D", "E", "F♯", "G", "A", "B"]);
        assert_eq!(named(5, 0).len(), 12);
    }
}
