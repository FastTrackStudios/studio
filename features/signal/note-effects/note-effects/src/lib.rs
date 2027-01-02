//! The MIDI effects: blocks that change the notes on their way to a
//! chain's instrument. Notes in, notes out, no sound.
//!
//! [`NoteEffect`] is the list of them; each has its block's name
//! ([`NoteEffect::name`], persisted: never change one) and its parameters
//! ([`NoteEffect::parameters`]), where a parameter's place is its number on
//! an effect slot. What the choices pick between is here too ([`Rate`],
//! [`ScaleKind`], [`Pattern`], …), so a face and the cores read one list.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod about;

use alloc::{format, vec::Vec};

use parameters::{Parameter, Unit};

/// One of the MIDI effects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NoteEffect {
    /// Every note up or down by semitones.
    Transpose,
    /// How hard each note plays for how hard it was struck.
    Velocity,
    /// Notes outside a scale moved into it, or left out.
    Scale,
    /// Up to five more notes with each, strummed.
    Chord,
    /// Each note as long as it says, however long it was held.
    Length,
    /// The held notes one after another in time.
    Arpeggiator,
    /// The held notes struck again and again in time.
    Repeat,
    /// Each note again after it, softer each time.
    Echo,
    /// Each note a little late, louder or softer, or left out.
    Random,
    /// Only some channels, keys and strengths; the channel changed.
    Filter,
}

/// The most parameters one of them has (the arpeggiator's).
pub const MOST_PARAMETERS: usize = 25;

/// The number a slot turns one of them off (at least 0.5) and on by, beside
/// its parameters' own: off, it ends what it plays and passes notes through.
pub const BYPASS: u32 = u32::MAX;

/// How many notes a chord adds.
pub const CHORD_VOICES: usize = 5;

/// How many steps an arpeggiator's pattern has at most.
pub const STEPS: usize = 16;

impl NoteEffect {
    pub const ALL: [NoteEffect; 10] = [
        NoteEffect::Transpose,
        NoteEffect::Velocity,
        NoteEffect::Scale,
        NoteEffect::Chord,
        NoteEffect::Length,
        NoteEffect::Arpeggiator,
        NoteEffect::Repeat,
        NoteEffect::Echo,
        NoteEffect::Random,
        NoteEffect::Filter,
    ];

    /// Its block's name (`fts:<name>`).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            NoteEffect::Transpose => "note-transpose",
            NoteEffect::Velocity => "note-velocity",
            NoteEffect::Scale => "note-scale",
            NoteEffect::Chord => "note-chord",
            NoteEffect::Length => "note-length",
            NoteEffect::Arpeggiator => "arpeggiator",
            NoteEffect::Repeat => "note-repeat",
            NoteEffect::Echo => "note-echo",
            NoteEffect::Random => "note-random",
            NoteEffect::Filter => "note-filter",
        }
    }

    /// What a person calls it.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            NoteEffect::Transpose => "Transpose",
            NoteEffect::Velocity => "Velocity curve",
            NoteEffect::Scale => "Scale",
            NoteEffect::Chord => "Chord",
            NoteEffect::Length => "Note length",
            NoteEffect::Arpeggiator => "Arpeggiator",
            NoteEffect::Repeat => "Note repeat",
            NoteEffect::Echo => "Note echo",
            NoteEffect::Random => "Note random",
            NoteEffect::Filter => "Note filter",
        }
    }

    /// The effect whose block is called `name`.
    #[must_use]
    pub fn named(name: &str) -> Option<NoteEffect> {
        NoteEffect::ALL.into_iter().find(|effect| effect.name() == name)
    }

    /// Its parameters: one's place here is its number on an effect slot.
    #[must_use]
    pub fn parameters(self) -> Vec<Parameter> {
        ::parameters::described(self.listed(), |id| about::about(self, id))
    }

    /// [`parameters`](Self::parameters), before what each does is said.
    fn listed(self) -> Vec<Parameter> {
        match self {
            NoteEffect::Transpose => alloc::vec![whole("semitones", "Semitones", -48, 48, 0)],
            NoteEffect::Velocity => alloc::vec![
                Parameter::new("bend", "Curve", Unit::Number { decimals: 2 }, -0.9, 0.9, 0.0),
                whole("softest", "Softest", 1, 127, 1),
                whole("hardest", "Hardest", 1, 127, 127),
            ],
            NoteEffect::Scale => alloc::vec![
                Parameter::choice("root", "Root", &ROOTS),
                Parameter::choice("scale", "Scale", &ScaleKind::ALL.map(ScaleKind::name)),
                Parameter::choice("outside", "Other notes", &Outside::ALL.map(Outside::name)),
            ],
            NoteEffect::Chord => {
                let mut all: Vec<Parameter> = (1..=CHORD_VOICES)
                    .map(|n| {
                        // It opens on a major triad.
                        let default = [4, 7].get(n - 1).copied().unwrap_or(0);
                        whole(&format!("voice_{n}"), &format!("Note {n}"), -24, 24, default)
                    })
                    .collect();
                all.push(Parameter::new("strum", "Strum", Unit::Milliseconds, 0.0, 200.0, 0.0));
                all.push(Parameter::new("softer", "Softer", Unit::Percent, 0.0, 1.0, 0.0));
                all
            }
            NoteEffect::Length => alloc::vec![
                Parameter::choice("by", "Length in", &["Milliseconds", "Notes"]),
                Parameter::new("milliseconds", "Length", Unit::Milliseconds, 1.0, 4_000.0, 200.0),
                rate("rate", "Note", Rate::Eighth),
            ],
            NoteEffect::Arpeggiator => {
                let mut all = alloc::vec![
                    Parameter::choice("pattern", "Order", &Pattern::ALL.map(Pattern::name)),
                    rate("rate", "Rate", Rate::Sixteenth),
                    whole("octaves", "Octaves", 1, 4, 1),
                    Parameter::new("gate", "Gate", Unit::Percent, 0.05, 2.0, 0.8),
                    Parameter::new("swing", "Swing", Unit::Percent, 0.0, 1.0, 0.0),
                    Parameter::toggle("latch", "Latch", false),
                    Parameter::choice("start", "Starts", &START),
                    whole("seed", "Seed", 0, 127, 0),
                    whole("steps", "Steps", 1, STEPS as i32, STEPS as i32),
                ];
                all.extend(
                    (1..=STEPS).map(|n| Parameter::new(format!("step_{n}").as_str(), format!("Step {n}"), Unit::Percent, 0.0, 1.0, 1.0)),
                );
                all
            }
            NoteEffect::Repeat => alloc::vec![
                rate("rate", "Rate", Rate::Sixteenth),
                Parameter::new("gate", "Gate", Unit::Percent, 0.05, 1.0, 0.5),
                Parameter::new("swing", "Swing", Unit::Percent, 0.0, 1.0, 0.0),
                Parameter::new("fade", "Fade", Unit::Percent, 0.0, 1.0, 0.0),
            ],
            NoteEffect::Echo => alloc::vec![
                rate("rate", "Delay", Rate::Eighth),
                whole("repeats", "Repeats", 1, 16, 3),
                Parameter::new("fade", "Fade", Unit::Percent, 0.0, 1.0, 0.3),
                whole("pitch", "Pitch", -12, 12, 0),
            ],
            NoteEffect::Random => alloc::vec![
                Parameter::new("late", "Late", Unit::Milliseconds, 0.0, 50.0, 8.0),
                whole("velocity", "Velocity", 0, 64, 10),
                Parameter::new("chance", "Chance", Unit::Percent, 0.0, 1.0, 1.0),
                whole("seed", "Seed", 0, 127, 0),
            ],
            NoteEffect::Filter => alloc::vec![
                whole("low_channel", "Lowest channel", 1, 16, 1),
                whole("high_channel", "Highest channel", 1, 16, 16),
                // 0: as it came.
                whole("to_channel", "To channel", 0, 16, 0),
                whole("low_key", "Lowest key", 0, 127, 0),
                whole("high_key", "Highest key", 0, 127, 127),
                whole("softest", "Softest", 1, 127, 1),
                whole("hardest", "Hardest", 1, 127, 127),
            ],
        }
    }

    /// Where parameter `id` is in [`parameters`](Self::parameters).
    #[must_use]
    pub fn position(self, id: &str) -> Option<usize> {
        self.parameters().iter().position(|p| p.id == id.into())
    }
}

/// A whole number from `low` to `high`.
fn whole(id: &str, name: &str, low: i32, high: i32, default: i32) -> Parameter {
    let steps = high.abs_diff(low) + 1;
    Parameter::new(id, name, Unit::Number { decimals: 0 }, low.into(), high.into(), default.into()).with_steps(steps)
}

fn rate(id: &str, name: &str, default: Rate) -> Parameter {
    Parameter {
        default: default as usize as f64,
        ..Parameter::choice(id, name, &Rate::ALL.map(Rate::name))
    }
}

/// The scales' roots, by their pitch class.
pub const ROOTS: [&str; 12] = ["C", "D♭", "D", "E♭", "E", "F", "F♯", "G", "A♭", "A", "B♭", "B"];

/// Where an arpeggiator's steps fall: on the song's own grid (its pattern
/// too), or counted from the first note.
const START: [&str; 2] = ["On the grid", "On the note"];

/// How far apart things are, in note values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rate {
    Whole,
    Half,
    HalfTriplet,
    DottedQuarter,
    Quarter,
    QuarterTriplet,
    DottedEighth,
    Eighth,
    EighthTriplet,
    Sixteenth,
    SixteenthTriplet,
    ThirtySecond,
    SixtyFourth,
}

impl Rate {
    pub const ALL: [Rate; 13] = [
        Rate::Whole,
        Rate::Half,
        Rate::HalfTriplet,
        Rate::DottedQuarter,
        Rate::Quarter,
        Rate::QuarterTriplet,
        Rate::DottedEighth,
        Rate::Eighth,
        Rate::EighthTriplet,
        Rate::Sixteenth,
        Rate::SixteenthTriplet,
        Rate::ThirtySecond,
        Rate::SixtyFourth,
    ];

    /// The one at a choice's index (past the last: the last).
    #[must_use]
    pub fn from_index(index: usize) -> Rate {
        Rate::ALL[index.min(Rate::ALL.len() - 1)]
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Rate::Whole => "1/1",
            Rate::Half => "1/2",
            Rate::HalfTriplet => "1/2T",
            Rate::DottedQuarter => "1/4.",
            Rate::Quarter => "1/4",
            Rate::QuarterTriplet => "1/4T",
            Rate::DottedEighth => "1/8.",
            Rate::Eighth => "1/8",
            Rate::EighthTriplet => "1/8T",
            Rate::Sixteenth => "1/16",
            Rate::SixteenthTriplet => "1/16T",
            Rate::ThirtySecond => "1/32",
            Rate::SixtyFourth => "1/64",
        }
    }

    /// In quarter notes.
    #[must_use]
    pub const fn quarters(self) -> f64 {
        match self {
            Rate::Whole => 4.0,
            Rate::Half => 2.0,
            Rate::HalfTriplet => 4.0 / 3.0,
            Rate::DottedQuarter => 1.5,
            Rate::Quarter => 1.0,
            Rate::QuarterTriplet => 2.0 / 3.0,
            Rate::DottedEighth => 0.75,
            Rate::Eighth => 0.5,
            Rate::EighthTriplet => 1.0 / 3.0,
            Rate::Sixteenth => 0.25,
            Rate::SixteenthTriplet => 1.0 / 6.0,
            Rate::ThirtySecond => 0.125,
            Rate::SixtyFourth => 0.0625,
        }
    }
}

/// A scale's steps above its root.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScaleKind {
    Major,
    Minor,
    Dorian,
    Phrygian,
    Lydian,
    Mixolydian,
    Locrian,
    HarmonicMinor,
    MelodicMinor,
    MajorPentatonic,
    MinorPentatonic,
    Blues,
    WholeTone,
}

impl ScaleKind {
    pub const ALL: [ScaleKind; 13] = [
        ScaleKind::Major,
        ScaleKind::Minor,
        ScaleKind::Dorian,
        ScaleKind::Phrygian,
        ScaleKind::Lydian,
        ScaleKind::Mixolydian,
        ScaleKind::Locrian,
        ScaleKind::HarmonicMinor,
        ScaleKind::MelodicMinor,
        ScaleKind::MajorPentatonic,
        ScaleKind::MinorPentatonic,
        ScaleKind::Blues,
        ScaleKind::WholeTone,
    ];

    /// The one at a choice's index (past the last: the last).
    #[must_use]
    pub fn from_index(index: usize) -> ScaleKind {
        ScaleKind::ALL[index.min(ScaleKind::ALL.len() - 1)]
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            ScaleKind::Major => "Major",
            ScaleKind::Minor => "Minor",
            ScaleKind::Dorian => "Dorian",
            ScaleKind::Phrygian => "Phrygian",
            ScaleKind::Lydian => "Lydian",
            ScaleKind::Mixolydian => "Mixolydian",
            ScaleKind::Locrian => "Locrian",
            ScaleKind::HarmonicMinor => "Harmonic minor",
            ScaleKind::MelodicMinor => "Melodic minor",
            ScaleKind::MajorPentatonic => "Major pentatonic",
            ScaleKind::MinorPentatonic => "Minor pentatonic",
            ScaleKind::Blues => "Blues",
            ScaleKind::WholeTone => "Whole tone",
        }
    }

    /// Semitones above the root, rising from 0.
    #[must_use]
    pub const fn steps(self) -> &'static [u8] {
        match self {
            ScaleKind::Major => &[0, 2, 4, 5, 7, 9, 11],
            ScaleKind::Minor => &[0, 2, 3, 5, 7, 8, 10],
            ScaleKind::Dorian => &[0, 2, 3, 5, 7, 9, 10],
            ScaleKind::Phrygian => &[0, 1, 3, 5, 7, 8, 10],
            ScaleKind::Lydian => &[0, 2, 4, 6, 7, 9, 11],
            ScaleKind::Mixolydian => &[0, 2, 4, 5, 7, 9, 10],
            ScaleKind::Locrian => &[0, 1, 3, 5, 6, 8, 10],
            ScaleKind::HarmonicMinor => &[0, 2, 3, 5, 7, 8, 11],
            ScaleKind::MelodicMinor => &[0, 2, 3, 5, 7, 9, 11],
            ScaleKind::MajorPentatonic => &[0, 2, 4, 7, 9],
            ScaleKind::MinorPentatonic => &[0, 3, 5, 7, 10],
            ScaleKind::Blues => &[0, 3, 5, 6, 7, 10],
            ScaleKind::WholeTone => &[0, 2, 4, 6, 8, 10],
        }
    }

    /// Whether `key` is in this scale on `root` (a pitch class).
    #[must_use]
    pub fn holds(self, root: u8, key: u8) -> bool {
        let above = (key % 12 + 12 - root % 12) % 12;
        self.steps().contains(&above)
    }
}

/// What becomes of a note outside the scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outside {
    /// To the nearest note of the scale, the lower of two as near.
    Nearest,
    Down,
    Up,
    /// It isn't played.
    LeftOut,
}

impl Outside {
    pub const ALL: [Outside; 4] = [Outside::Nearest, Outside::Down, Outside::Up, Outside::LeftOut];

    /// The one at a choice's index (past the last: the last).
    #[must_use]
    pub fn from_index(index: usize) -> Outside {
        Outside::ALL[index.min(Outside::ALL.len() - 1)]
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Outside::Nearest => "Nearest",
            Outside::Down => "Down",
            Outside::Up => "Up",
            Outside::LeftOut => "Left out",
        }
    }
}

/// The order an arpeggiator plays the held notes in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pattern {
    Up,
    Down,
    /// Up and down again, neither end twice.
    UpDown,
    AsPlayed,
    /// The same notes each time it plays the same bars.
    Random,
    /// All of them on every step.
    Chord,
}

impl Pattern {
    pub const ALL: [Pattern; 6] = [
        Pattern::Up,
        Pattern::Down,
        Pattern::UpDown,
        Pattern::AsPlayed,
        Pattern::Random,
        Pattern::Chord,
    ];

    /// The one at a choice's index (past the last: the last).
    #[must_use]
    pub fn from_index(index: usize) -> Pattern {
        Pattern::ALL[index.min(Pattern::ALL.len() - 1)]
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Pattern::Up => "Up",
            Pattern::Down => "Down",
            Pattern::UpDown => "Up and down",
            Pattern::AsPlayed => "As played",
            Pattern::Random => "Random",
            Pattern::Chord => "Chord",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_parameter_keeps_its_rule_and_has_an_id_of_its_own() {
        for effect in NoteEffect::ALL {
            let all = effect.parameters();
            assert!(!all.is_empty() && all.len() <= MOST_PARAMETERS, "{effect:?} has {}", all.len());
            for (n, p) in all.iter().enumerate() {
                assert_eq!(p.check(), Ok(()), "{effect:?} {:?}", p.id);
                assert!(!all[..n].iter().any(|before| before.id == p.id), "{effect:?} {:?} twice", p.id);
            }
        }
    }

    #[test]
    fn each_is_found_by_its_name_and_no_other_is() {
        for effect in NoteEffect::ALL {
            assert_eq!(NoteEffect::named(effect.name()), Some(effect));
        }
        assert_eq!(NoteEffect::named("delay"), None);
    }

    #[test]
    fn the_arpeggiator_opens_on_sixteenths_and_the_echo_on_eighths() {
        let default = |effect: NoteEffect| {
            let at = effect.position("rate").unwrap();
            let p = &effect.parameters()[at];
            p.text(p.default)
        };
        assert_eq!(default(NoteEffect::Arpeggiator), "1/16");
        assert_eq!(default(NoteEffect::Echo), "1/8");
    }

    #[test]
    fn a_scale_holds_its_steps_on_any_root() {
        // D major: F♯ and C♯, not F and C.
        assert!(ScaleKind::Major.holds(2, 66) && ScaleKind::Major.holds(2, 61));
        assert!(!ScaleKind::Major.holds(2, 65) && !ScaleKind::Major.holds(2, 60));
        for scale in ScaleKind::ALL {
            assert_eq!(scale.steps()[0], 0);
            assert!(scale.steps().windows(2).all(|w| w[0] < w[1]) && scale.steps().iter().all(|s| *s < 12));
        }
    }
}
