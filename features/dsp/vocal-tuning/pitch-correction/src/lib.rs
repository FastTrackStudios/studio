//! Live pitch correction's controls, in slot order: a voice is brought to the
//! notes of a key as it's sung.
//!
//! The note editor (`vocal-tuning`) moves the notes of a recording one by one;
//! this follows whatever comes in. They share their scales. Which notes it
//! goes to is the key's, each note's own switch over it, and, when asked,
//! the notes held on MIDI or the chord the song is on ([`Notes`]).
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod about;

use alloc::vec::Vec;

use parameters::{Parameter, Unit};
use vocal_tuning::ScaleKind;

pub const COUNT: usize = 25;
/// Where the notes' own switches begin, C first.
pub const SWITCHES: usize = 13;

pub const KEYS: [&str; 12] = ["C", "C#", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B"];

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
pub const VOICES: [(&str, f64); 4] = [("Alto, tenor", 100.0), ("Soprano", 170.0), ("Low male", 65.0), ("Instrument", 40.0)];

const VOICE_NAMES: [&str; VOICES.len()] = [VOICES[0].0, VOICES[1].0, VOICES[2].0, VOICES[3].0];

/// The notes' own switches, C first.
pub const SWITCH_IDS: [&str; 12] = [
    "note-c", "note-cs", "note-d", "note-ds", "note-e", "note-f", "note-fs", "note-g", "note-gs", "note-a", "note-as", "note-b",
];

/// Plain values are milliseconds, semitones, Hz, dB, 0 to 1 for a percent,
/// and a choice's place.
#[must_use]
pub fn parameters() -> Vec<Parameter> {
    ::parameters::described(listed(), about::about)
}

/// [`parameters`], before what each does is said.
fn listed() -> Vec<Parameter> {
    let percent = |id, label, value| Parameter::new(id, label, Unit::Percent, 0.0, 1.0, value);
    let mut all = alloc::vec![
        Parameter::choice("key", "Key", &KEYS),
        Parameter::choice("scale", "Scale", &SCALES),
        Parameter::choice("target", "Notes from", &["Key", "MIDI", "Chords"]),
        Parameter::new("speed", "Retune speed", Unit::Milliseconds, 0.0, 400.0, 25.0),
        percent("humanise", "Humanise", 0.0),
        percent("vibrato", "Keep vibrato", 1.0),
        percent("amount", "Amount", 1.0),
        Parameter::new("formant", "Formant", Unit::Semitones, -12.0, 12.0, 0.0),
        Parameter::choice("voice", "Voice", &VOICE_NAMES),
        // Playback: exact, late by a period of the lowest note. Live: half a
        // millisecond late, the correction a period behind the voice.
        Parameter::choice("latency", "Mode", &["Playback", "Live"]),
        Parameter::new("reference", "Reference", Unit::Hertz, 415.0, 466.0, 440.0),
        percent("mix", "Mix", 1.0),
        Parameter::new("output", "Output", Unit::Decibels, -24.0, 24.0, 0.0),
    ];
    all.extend(
        SWITCH_IDS
            .iter()
            .zip(KEYS)
            .map(|(id, name)| Parameter::choice(*id, name, &["Key", "On", "Off"])),
    );
    all
}

/// Where the notes come from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Target {
    #[default]
    Key,
    /// The notes held, in any octave; the key's while none is.
    Midi,
    /// The key as the song's chord bends it; the key's where there's none.
    Chords,
}

impl Target {
    #[must_use]
    pub fn at(place: usize) -> Target {
        [Target::Key, Target::Midi, Target::Chords].get(place).copied().unwrap_or_default()
    }
}

/// A set of the twelve notes, C the lowest bit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Notes(pub u16);

impl Notes {
    /// The notes of a key, from its two choices' places.
    #[must_use]
    pub fn of_key(key: usize, scale: usize) -> Notes {
        let steps = ScaleKind::ALL.get(scale).copied().unwrap_or_default().steps();
        Notes(steps.iter().fold(0, |set, &step| set | 1 << ((key + usize::from(step)) % 12)))
    }

    /// Each note's switch over these: 1 is on, 2 off, anything else as it is.
    #[must_use]
    pub fn switched(self, switches: [usize; 12]) -> Notes {
        Notes(switches.iter().enumerate().fold(self.0, |set, (note, switch)| match switch {
            1 => set | 1 << note,
            2 => set & !(1 << note),
            _ => set,
        }))
    }

    /// These with a chord over them: its notes are in, and one that isn't in
    /// the key takes the place of the key's own note of that degree (over A
    /// major in C, C♯ for C), so nobody is brought to the wrong third.
    #[must_use]
    pub fn over(self, chord: Chord) -> Notes {
        let root = chord.root % 12;
        let has = |interval: u8| chord.notes.has((root + interval) % 12);
        let fifth = has(7);
        (0..12).filter(|&interval| has(interval) && !self.has((root + interval) % 12)).fold(
            Notes(self.0 | chord.notes.0),
            |set, interval| {
                let instead = match interval {
                    // A diminished chord's root is a raised note, another's a lowered one.
                    0 if has(6) && !fifth => 11,
                    0 => 1,
                    1 => 2,
                    2 => 1,
                    3 => 4,
                    4 => 3,
                    5 => 6,
                    6 if fifth => 5,
                    6 => 7,
                    7 => 6,
                    8 if fifth => 9,
                    8 => 7,
                    9 => 8,
                    10 => 11,
                    _ => 10,
                };
                if has(instead) {
                    set
                } else {
                    Notes(set.0 & !(1 << ((root + instead) % 12)))
                }
            },
        )
    }

    #[must_use]
    pub const fn has(self, note: u8) -> bool {
        self.0 >> (note % 12) & 1 == 1
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    #[must_use]
    pub fn each(self) -> [bool; 12] {
        core::array::from_fn(|note| self.has(note as u8))
    }
}

/// A chord by its notes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chord {
    /// 0 is C.
    pub root: u8,
    pub notes: Notes,
}

/// A chord of the song, `start` to `end` seconds on its timeline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChordSpan {
    pub start: f64,
    pub end: f64,
    pub chord: Chord,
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
                parameter.name
            );
            assert_eq!(
                parameter.parse(&parameter.text(parameter.default)),
                Ok(parameter.default),
                "{}",
                parameter.name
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
                .zip(Notes::of_key(key, scale).each())
                .filter(|(_, is)| *is)
                .map(|(name, _)| *name)
                .collect::<Vec<_>>()
        };
        assert_eq!(named(0, 1), ["C", "D", "E", "F", "G", "A", "B"]);
        assert_eq!(named(9, 2), ["C", "D", "E", "F", "G", "A", "B"]);
        assert_eq!(named(2, 1), ["C#", "D", "E", "F#", "G", "A", "B"]);
        assert_eq!(named(5, 0).len(), 12);
    }

    fn set(notes: &[u8]) -> Notes {
        Notes(notes.iter().fold(0, |set, note| set | 1 << (note % 12)))
    }

    #[test]
    fn a_notes_switch_wins_over_the_key() {
        let mut switches = [0; 12];
        (switches[1], switches[0]) = (1, 2);
        assert_eq!(Notes::of_key(0, 1).switched(switches), set(&[1, 2, 4, 5, 7, 9, 11]));
    }

    #[test]
    fn a_chord_bends_the_key_only_where_it_leaves_it() {
        let c = Notes::of_key(0, 1);
        let over = |root: u8, intervals: &[u8]| {
            let notes: Vec<u8> = intervals.iter().map(|interval| root + interval).collect();
            c.over(Chord { root, notes: set(&notes) })
        };
        assert_eq!(over(7, &[0, 4, 7, 10]), c, "G7 is in the key");
        assert_eq!(over(9, &[0, 4, 7]), set(&[1, 2, 4, 5, 7, 9, 11]), "A: C sharp for C");
        assert_eq!(over(4, &[0, 4, 7, 10]), set(&[0, 2, 4, 5, 8, 9, 11]), "E7: G sharp for G");
        assert_eq!(over(5, &[0, 3, 7]), set(&[0, 2, 4, 5, 7, 8, 11]), "Fm: A flat for A");
        assert_eq!(over(10, &[0, 4, 7]), set(&[0, 2, 4, 5, 7, 9, 10]), "B flat for B");
        assert_eq!(over(6, &[0, 3, 6]), set(&[0, 2, 4, 6, 7, 9, 11]), "F sharp dim: F sharp for F");
    }
}
