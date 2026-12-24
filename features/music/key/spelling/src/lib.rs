//! How a pitch is written: C# and Db are one key on the piano and two
//! spellings. Every place that names a note or a chord root (the MIDI
//! item's notes, the chart's chords, the engraver, the key track) spells
//! it with this crate's one rule, [`spell`].
//!
//! **The rule** (the owner's: "if we choose Db, it's Db the whole time
//! there, unless music theory means it should be a C#"), in order:
//!
//! 1. **A spelling a person chose wins** and is never rewritten (a chord
//!    root keeps the spelling the chart gave it).
//! 2. **A chord's own tones** follow its root and quality: the third of A
//!    major is C#, not Db; a b9 is a flat, a #11 a sharp ([`chord_tones`]).
//! 3. **What was chosen earlier in the region** (since the last key
//!    change): a pitch class a person spelled Db stays Db ([`Region`]).
//! 4. **The key signature**: a scale tone as the scale spells it; any
//!    other pitch with the fewer accidentals, then (on a tie) raised for
//!    the raised degrees (#4 of a major key; the major third, raised sixth
//!    and seventh of a minor key), else in the signature's direction (C
//!    and A minor count as flat keys) ([`KeySignature::spell`]).
//!
//! **Transposition moves the letter by the interval**, not the pitch
//! class: up a major third from Db is F, from C# is E#. A semitone count
//! alone is read as the interval [`Interval::for_semitones`] names (the
//! tritone as an augmented fourth). A result needing more than a double
//! sharp or flat is written on the next letter instead ([`Spelling::
//! simplified`]): B## up a major third is E#, not D###.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};
use core::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A note's letter, C to B.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Letter {
    C,
    D,
    E,
    F,
    G,
    A,
    B,
}

impl Letter {
    pub const ALL: [Letter; 7] = [Letter::C, Letter::D, Letter::E, Letter::F, Letter::G, Letter::A, Letter::B];

    /// 0 (C) to 6 (B).
    pub fn index(self) -> i32 {
        Letter::ALL.iter().position(|l| *l == self).expect("every letter is listed") as i32
    }

    /// The letter `index` steps above C (any whole number, wrapping).
    pub fn at(index: i32) -> Letter {
        Letter::ALL[index.rem_euclid(7) as usize]
    }

    /// Its pitch class with no accidental.
    pub fn natural(self) -> i32 {
        [0, 2, 4, 5, 7, 9, 11][self.index() as usize]
    }

    /// Where it is on the circle of fifths, F −1 to B 5.
    fn fifths(self) -> i32 {
        [0, 2, 4, -1, 1, 3, 5][self.index() as usize]
    }

    pub fn name(self) -> char {
        ['C', 'D', 'E', 'F', 'G', 'A', 'B'][self.index() as usize]
    }

    pub fn from_char(c: char) -> Option<Letter> {
        Some(match c.to_ascii_uppercase() {
            'C' => Letter::C,
            'D' => Letter::D,
            'E' => Letter::E,
            'F' => Letter::F,
            'G' => Letter::G,
            'A' => Letter::A,
            'B' => Letter::B,
            _ => return None,
        })
    }
}

/// How a pitch is written: a letter and an accidental, −2 (double flat)
/// to 2 (double sharp). Written `C`, `C#`, `Db`, `F##`, `Ebb`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(into = "String", try_from = "String")]
pub struct Spelling {
    pub letter: Letter,
    pub accidental: i8,
}

/// Why a spelling's text isn't one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotASpelling(pub String);

impl fmt::Display for NotASpelling {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?} isn't a note name (a letter A to G, then up to two # or b)", self.0)
    }
}

impl Spelling {
    pub const fn new(letter: Letter, accidental: i8) -> Spelling {
        Spelling { letter, accidental }
    }

    /// Its pitch class, 0 (C) to 11 (B).
    pub fn pitch_class(self) -> u8 {
        (self.letter.natural() + i32::from(self.accidental)).rem_euclid(12) as u8
    }

    /// Whether it writes pitch `pitch` (a MIDI note or a pitch class).
    pub fn names(self, pitch: u8) -> bool {
        self.pitch_class() == pitch % 12
    }

    /// Whether its accidental is one a page can show: −2 to 2.
    pub fn is_valid(self) -> bool {
        (-2..=2).contains(&self.accidental)
    }

    /// Where it is on the circle of fifths: C 0, G 1, F −1, F# 6, Db −5.
    pub fn fifths(self) -> i32 {
        self.letter.fifths() + 7 * i32::from(self.accidental)
    }

    /// The spelling `fifths` steps round the circle from C.
    pub fn from_fifths(fifths: i32) -> Spelling {
        let letter = [Letter::F, Letter::C, Letter::G, Letter::D, Letter::A, Letter::E, Letter::B][(fifths + 1).rem_euclid(7) as usize];
        Spelling::new(letter, (fifths + 1).div_euclid(7) as i8)
    }

    /// `pitch` written on `letter`, whatever accidental that takes (the
    /// nearer way round: −6 to 5).
    pub fn on_letter(letter: Letter, pitch: u8) -> Spelling {
        let accidental = (i32::from(pitch % 12) - letter.natural() + 6).rem_euclid(12) - 6;
        Spelling::new(letter, accidental as i8)
    }

    /// The plain name of a pitch: with a sharp, or a flat.
    pub fn plain(pitch: u8, sharps: bool) -> Spelling {
        let pc = pitch % 12;
        let letter = Letter::ALL.into_iter().find(|l| l.natural() == i32::from(pc)).or_else(|| {
            Letter::ALL
                .into_iter()
                .find(|l| l.natural() == i32::from(pc) + if sharps { -1 } else { 1 })
        });
        Spelling::on_letter(letter.unwrap_or(Letter::C), pc)
    }

    /// Written with at most a double accidental: one needing more is put on
    /// the next letter in its direction until it fits (C### is D#, Fbbb
    /// is Ebb).
    pub fn simplified(self) -> Spelling {
        let mut spelling = self;
        while spelling.accidental > 2 {
            spelling = Spelling::on_letter(Letter::at(spelling.letter.index() + 1), spelling.pitch_class());
        }
        while spelling.accidental < -2 {
            spelling = Spelling::on_letter(Letter::at(spelling.letter.index() - 1), spelling.pitch_class());
        }
        spelling
    }

    /// Moved by `interval`: the letter by its steps, the accidental
    /// whatever its semitones take, then [`simplified`](Self::simplified).
    pub fn transposed(self, interval: Interval) -> Spelling {
        self.moved(interval).simplified()
    }

    /// Moved by `interval`, not simplified (a chord tone keeps its letter).
    fn moved(self, interval: Interval) -> Spelling {
        let letter = Letter::at(self.letter.index() + interval.steps);
        let pitch = (i32::from(self.pitch_class()) + interval.semitones).rem_euclid(12) as u8;
        Spelling::on_letter(letter, pitch)
    }

    /// Read `C`, `c#`, `Db`, `F##`, `Fx`, `Ebb`, `F♯`, `B♭`.
    pub fn parse(text: &str) -> Option<Spelling> {
        let mut chars = text.trim().chars();
        let letter = Letter::from_char(chars.next()?)?;
        let mut accidental: i8 = 0;
        for c in chars {
            accidental += match c {
                '#' | '♯' => 1,
                'x' | '𝄪' => 2,
                'b' | '♭' => -1,
                '𝄫' => -2,
                _ => return None,
            };
            if accidental.abs() > 2 {
                return None;
            }
        }
        Some(Spelling::new(letter, accidental))
    }
}

impl fmt::Display for Spelling {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let marks = match self.accidental {
            a if a > 0 => "#".repeat(a as usize),
            a if a < 0 => "b".repeat((-a) as usize),
            _ => String::new(),
        };
        write!(f, "{}{marks}", self.letter.name())
    }
}

impl Spelling {
    /// Every spelling a page can show: seven letters, each with a double
    /// flat to a double sharp.
    pub fn all() -> impl Iterator<Item = Spelling> {
        Letter::ALL
            .into_iter()
            .flat_map(|letter| (-2..=2).map(move |a| Spelling::new(letter, a)))
    }
}

/// A spelling is one of [`Spelling::all`]'s 35 names.
impl JsonSchema for Spelling {
    fn schema_name() -> alloc::borrow::Cow<'static, str> {
        "Spelling".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        let names: Vec<String> = Spelling::all().map(|s| s.to_string()).collect();
        schemars::json_schema!({
            "type": "string",
            "description": "How a pitch is written: a letter, then up to two # or b (`C#`, `Db`, `F##`).",
            "enum": names
        })
    }
}

impl From<Spelling> for String {
    fn from(spelling: Spelling) -> String {
        spelling.to_string()
    }
}

impl TryFrom<String> for Spelling {
    type Error = NotASpelling;
    fn try_from(text: String) -> Result<Spelling, NotASpelling> {
        Spelling::parse(&text).ok_or(NotASpelling(text))
    }
}

/// An interval: how many letters it moves (`steps`: a third is 2) and how
/// many semitones (a major third is 4). Down is negative.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Interval {
    pub steps: i32,
    pub semitones: i32,
}

impl Interval {
    pub const UNISON: Interval = Interval { steps: 0, semitones: 0 };
    pub const MINOR_THIRD: Interval = Interval { steps: 2, semitones: 3 };
    pub const MAJOR_THIRD: Interval = Interval { steps: 2, semitones: 4 };
    pub const FIFTH: Interval = Interval { steps: 4, semitones: 7 };

    pub const fn new(steps: i32, semitones: i32) -> Interval {
        Interval { steps, semitones }
    }

    /// The interval a semitone count alone is read as, up (negative: the
    /// same down): unison, minor second, major second, minor third, major
    /// third, fourth, augmented fourth, fifth, minor sixth, major sixth,
    /// minor seventh, major seventh, then the same an octave up.
    pub fn for_semitones(semitones: i32) -> Interval {
        const STEPS: [i32; 12] = [0, 1, 1, 2, 2, 3, 3, 4, 5, 5, 6, 6];
        let up = semitones.abs();
        let steps = STEPS[(up % 12) as usize] + 7 * (up / 12);
        if semitones < 0 {
            Interval::new(-steps, semitones)
        } else {
            Interval::new(steps, semitones)
        }
    }

    /// From `from` up to `to`, within an octave.
    pub fn between(from: Spelling, to: Spelling) -> Interval {
        Interval::new(
            (to.letter.index() - from.letter.index()).rem_euclid(7),
            (i32::from(to.pitch_class()) - i32::from(from.pitch_class())).rem_euclid(12),
        )
    }

    /// The same interval down.
    pub fn inverse(self) -> Interval {
        Interval::new(-self.steps, -self.semitones)
    }
}

/// The intervals of a chord's tones above its root, given their semitones:
/// which letter each is on (the theory of rule 2). A 3 beside a 4 is a #9;
/// a 6 is a b5 unless the chord has a fifth (then a #11); an 8 is a #5
/// unless it has a fifth (then a b13); a 9 in a chord of a minor third and
/// a b5 with no other seventh is a bb7 (the diminished seventh); 1 a b9,
/// 2 a 9, 5 an 11, 10 a b7, 11 a major seventh.
pub fn chord_tones(semitones: &[u8]) -> Vec<Interval> {
    let has = |s: u8| semitones.iter().any(|x| x % 12 == s);
    semitones
        .iter()
        .map(|s| {
            let s = s % 12;
            let steps = match s {
                0 => 0,
                1 | 2 => 1,
                3 if has(4) => 1,
                3 | 4 => 2,
                5 => 3,
                6 if has(7) => 3,
                6 => 4,
                7 => 4,
                8 if has(7) => 5,
                8 => 4,
                9 if has(3) && has(6) && !has(10) && !has(11) => 6,
                9 => 5,
                _ => 6,
            };
            Interval::new(steps, i32::from(s))
        })
        .collect()
}

/// A key signature: its tonic as written, and its mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct KeySignature {
    pub tonic: Spelling,
    #[serde(default)]
    pub minor: bool,
}

impl KeySignature {
    pub const C_MAJOR: KeySignature = KeySignature {
        tonic: Spelling::new(Letter::C, 0),
        minor: false,
    };

    pub const fn new(tonic: Spelling, minor: bool) -> KeySignature {
        KeySignature { tonic, minor }
    }

    /// Sharps (positive) or flats in its signature: G major 1, F major −1.
    /// A key past seven (D# major) says so: 9.
    pub fn sharps(self) -> i32 {
        self.tonic.fifths() - if self.minor { 3 } else { 0 }
    }

    /// The key a signature of `sharps` names in `minor` or major.
    pub fn from_sharps(sharps: i32, minor: bool) -> KeySignature {
        KeySignature::new(Spelling::from_fifths(sharps + if minor { 3 } else { 0 }), minor)
    }

    /// The accidental its signature puts on `letter`.
    pub fn accidental_on(self, letter: Letter) -> i8 {
        (self.sharps() + 5 - letter.fifths()).div_euclid(7) as i8
    }

    /// Its seven scale tones, from the tonic (natural minor for a minor key).
    pub fn scale(self) -> [Spelling; 7] {
        let mut scale = [self.tonic; 7];
        for (n, tone) in scale.iter_mut().enumerate() {
            let letter = Letter::at(self.tonic.letter.index() + n as i32);
            *tone = Spelling::new(letter, self.accidental_on(letter));
        }
        scale
    }

    /// Rule 4: a scale tone as the scale has it, else the pitch on the
    /// scale letter below raised or the one above lowered, whichever has
    /// the fewer accidentals; on a tie, raised for a raised degree (#4 in
    /// major; 3, 6, 7 in minor), else as the signature goes (C/Am: flat).
    pub fn spell(self, pitch: u8) -> Spelling {
        let pc = pitch % 12;
        let scale = self.scale();
        if let Some(tone) = scale.iter().find(|tone| tone.pitch_class() == pc) {
            return *tone;
        }
        let tone_at = |pc: u8| scale.iter().copied().find(|tone| tone.pitch_class() == pc % 12);
        let raised = tone_at((pc + 11) % 12).map(|below| Spelling::new(below.letter, below.accidental + 1));
        let lowered = tone_at((pc + 1) % 12).map(|above| Spelling::new(above.letter, above.accidental - 1));
        let degree = (i32::from(pc) - i32::from(self.tonic.pitch_class())).rem_euclid(12);
        let raised_degree = if self.minor { matches!(degree, 4 | 9 | 11) } else { degree == 6 };
        let spelt = match (raised, lowered) {
            (Some(up), Some(down)) => {
                let (u, d) = (up.accidental.abs(), down.accidental.abs());
                if u < d || (u == d && (raised_degree || self.sharps() > 0)) {
                    up
                } else {
                    down
                }
            }
            (Some(one), None) | (None, Some(one)) => one,
            (None, None) => Spelling::plain(pc, self.sharps() > 0),
        };
        spelt.simplified()
    }

    /// The same key moved by `interval`: its tonic transposed.
    pub fn transposed(self, interval: Interval) -> KeySignature {
        KeySignature::new(self.tonic.transposed(interval), self.minor)
    }

    /// The key on `tonic` (a pitch class) in `minor` or major with the
    /// fewest accidentals in its signature; on a tie (F# or Gb, D#m or
    /// Ebm), the sharp one.
    pub fn fewest(tonic: u8, minor: bool) -> KeySignature {
        let flats = KeySignature::new(Spelling::plain(tonic, false), minor);
        let sharps = KeySignature::new(Spelling::plain(tonic, true), minor);
        if flats.sharps().abs() < sharps.sharps().abs() {
            flats
        } else {
            sharps
        }
    }

    /// Its name as a chart writes it: `Eb`, `C#m`.
    pub fn name(self) -> String {
        format!("{}{}", self.tonic, if self.minor { "m" } else { "" })
    }
}

/// A chord, for spelling its tones: its root as written and its tones'
/// intervals above it ([`chord_tones`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Chord<'a> {
    pub root: Spelling,
    pub tones: &'a [Interval],
}

impl Chord<'_> {
    /// Rule 2: `pitch` as this chord's tone, if it is one.
    pub fn spell(&self, pitch: u8) -> Option<Spelling> {
        if self.root.names(pitch) {
            return Some(self.root);
        }
        self.tones
            .iter()
            .find(|tone| (i32::from(self.root.pitch_class()) + tone.semitones).rem_euclid(12) == i32::from(pitch % 12))
            .map(|tone| self.root.moved(*tone))
    }
}

/// Where a note is: the key there, the chord sounding, and the choices
/// made earlier in the region.
#[derive(Debug, Clone, Copy, Default)]
pub struct Context<'a> {
    pub key: Option<KeySignature>,
    pub chord: Option<Chord<'a>>,
    pub chosen: &'a [Spelling],
}

/// The one rule: how `pitch` is written, given a spelling a person chose
/// (`explicit`, used only if it names `pitch`) and where it is.
pub fn spell(pitch: u8, explicit: Option<Spelling>, context: &Context<'_>) -> Spelling {
    explicit
        .filter(|s| s.names(pitch))
        .or_else(|| context.chord.and_then(|chord| chord.spell(pitch)))
        .or_else(|| context.chosen.iter().copied().find(|s| s.names(pitch)))
        .unwrap_or_else(|| context.key.unwrap_or(KeySignature::C_MAJOR).spell(pitch))
}

/// A stretch of music in one key: it remembers each pitch class a person
/// spelled, so the rest of the region writes it the same way (rule 3).
/// Start a new one at each key change.
#[derive(Debug, Clone, Default)]
pub struct Region {
    pub key: Option<KeySignature>,
    chosen: Vec<Spelling>,
}

impl Region {
    pub fn new(key: Option<KeySignature>) -> Region {
        Region { key, chosen: Vec::new() }
    }

    /// The choices made so far, one per pitch class.
    pub fn chosen(&self) -> &[Spelling] {
        &self.chosen
    }

    /// Note a person's choice for its pitch class from here on.
    pub fn choose(&mut self, spelling: Spelling) {
        self.chosen.retain(|s| s.pitch_class() != spelling.pitch_class());
        self.chosen.push(spelling);
    }

    /// [`spell`] here; an explicit spelling is remembered for the region.
    pub fn spell(&mut self, pitch: u8, explicit: Option<Spelling>, chord: Option<Chord<'_>>) -> Spelling {
        let explicit = explicit.filter(|s| s.names(pitch));
        if let Some(chosen) = explicit {
            self.choose(chosen);
        }
        spell(
            pitch,
            explicit,
            &Context {
                key: self.key,
                chord,
                chosen: &self.chosen,
            },
        )
    }
}

#[cfg(test)]
mod tests;
