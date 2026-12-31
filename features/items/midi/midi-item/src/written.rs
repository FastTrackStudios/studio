//! How a note is written, apart from how it sounds (#851): its voice and
//! staff, the length and place it's written at, its articulations and its
//! dynamic. All of it is the note's [`Notation`]: read here as what it
//! means, stored as the words it always was (`articulation staccato`,
//! `custom score.voice 2`), and a word nobody here knows is kept as it is.
//!
//! None of it changes what's played.

use alloc::{
    string::{String, ToString},
    vec::Vec,
};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{MidiItem, Notation, NotationKind, Note, NoteId};

/// Which of a staff's voices a note is in: `score.voice 2`.
const VOICE: &str = "score.voice";
/// Which staff of a grand staff: `score.staff 2` is the lower.
const STAFF: &str = "score.staff";
/// Where it's written to start: ticks after where it's played.
const START: &str = "score.start";
/// How long it's written to be, ticks.
const LENGTH: &str = "score.length";

/// The voices a staff has.
pub const VOICES: core::ops::RangeInclusive<u8> = 1..=4;

/// The words the articulations a score draws are stored by; any other is
/// kept and drawn as nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Articulation {
    Staccato,
    Staccatissimo,
    Tenuto,
    Portato,
    Accent,
    Marcato,
    Fermata,
}

impl Articulation {
    pub const ALL: [Articulation; 7] = [
        Articulation::Staccato,
        Articulation::Staccatissimo,
        Articulation::Tenuto,
        Articulation::Portato,
        Articulation::Accent,
        Articulation::Marcato,
        Articulation::Fermata,
    ];

    pub fn word(self) -> &'static str {
        match self {
            Articulation::Staccato => "staccato",
            Articulation::Staccatissimo => "staccatissimo",
            Articulation::Tenuto => "tenuto",
            Articulation::Portato => "portato",
            Articulation::Accent => "accent",
            Articulation::Marcato => "marcato",
            Articulation::Fermata => "fermata",
        }
    }
}

/// How loud a passage is marked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Dynamic {
    Ppp,
    Pp,
    P,
    Mp,
    Mf,
    F,
    Ff,
    Fff,
    Sfz,
    Fp,
}

impl Dynamic {
    pub const ALL: [Dynamic; 10] = [
        Dynamic::Ppp,
        Dynamic::Pp,
        Dynamic::P,
        Dynamic::Mp,
        Dynamic::Mf,
        Dynamic::F,
        Dynamic::Ff,
        Dynamic::Fff,
        Dynamic::Sfz,
        Dynamic::Fp,
    ];

    pub fn word(self) -> &'static str {
        match self {
            Dynamic::Ppp => "ppp",
            Dynamic::Pp => "pp",
            Dynamic::P => "p",
            Dynamic::Mp => "mp",
            Dynamic::Mf => "mf",
            Dynamic::F => "f",
            Dynamic::Ff => "ff",
            Dynamic::Fff => "fff",
            Dynamic::Sfz => "sfz",
            Dynamic::Fp => "fp",
        }
    }
}

/// A mark put on notes or taken off them, by what it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Mark {
    Articulation(Articulation),
    /// One at a time: another takes its place.
    Dynamic(Dynamic),
}

impl Mark {
    /// As the note's notation stores it.
    pub fn notation(self) -> Notation {
        match self {
            Mark::Articulation(which) => Notation::new(NotationKind::Articulation, which.word()),
            Mark::Dynamic(which) => Notation::new(NotationKind::Dynamic, which.word()),
        }
    }

    /// What `notation` is, if it's one of these.
    pub fn of(notation: &Notation) -> Option<Mark> {
        match notation.kind {
            NotationKind::Articulation => {
                let which = Articulation::ALL.into_iter().find(|which| which.word() == notation.name)?;
                Some(Mark::Articulation(which))
            }
            NotationKind::Dynamic => {
                let which = Dynamic::ALL.into_iter().find(|which| which.word() == notation.name)?;
                Some(Mark::Dynamic(which))
            }
            _ => None,
        }
    }
}

/// How a note is written: what [`MidiItem::written`] reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    /// Where, ticks from the item's start, and how long: as it's played
    /// unless its notation says.
    pub start: i64,
    pub length: i64,
    /// 1 to 4.
    pub voice: u8,
    /// 1 or 2 of a grand staff; none: by its pitch.
    pub staff: Option<u8>,
    pub marks: Vec<Mark>,
}

fn value<T: core::str::FromStr>(list: &[Notation], name: &str) -> Option<T> {
    let of = |notation: &&Notation| notation.kind == NotationKind::Custom && notation.name == name;
    list.iter().find(of)?.values.first()?.parse().ok()
}

impl Written {
    /// `note`, as its notation says it's written.
    pub fn of(note: &Note, notation: &[Notation]) -> Written {
        let later: i64 = value(notation, START).unwrap_or(0);
        Written {
            start: note.start.saturating_add(later).max(0),
            length: value(notation, LENGTH).filter(|length| *length > 0).unwrap_or(note.length),
            voice: value(notation, VOICE).filter(|voice| VOICES.contains(voice)).unwrap_or(1),
            staff: value(notation, STAFF).filter(|staff| matches!(staff, 1 | 2)),
            marks: notation.iter().filter_map(Mark::of).collect(),
        }
    }
}

impl MidiItem {
    /// How `note` is written; none when it isn't there.
    pub fn written(&self, note: NoteId) -> Option<Written> {
        let notation = self.notation.get(&note).map_or(&[][..], Vec::as_slice);
        Some(Written::of(self.notes.get(&note)?, notation))
    }

    /// `change` made to `note`'s notation; a note with none left has none.
    fn renotate(&mut self, note: NoteId, change: impl FnOnce(&mut Vec<Notation>)) {
        let mut list = self.notation.remove(&note).unwrap_or_default();
        change(&mut list);
        if !list.is_empty() {
            self.notation.insert(note, list);
        }
    }

    fn set_value(&mut self, note: NoteId, name: &str, to: Option<String>) {
        self.renotate(note, |list| {
            list.retain(|event| !(event.kind == NotationKind::Custom && event.name == name));
            list.extend(to.map(|to| Notation::custom(name, [to])));
        });
    }

    pub(crate) fn set_voice(&mut self, note: NoteId, voice: u8) {
        self.set_value(note, VOICE, (voice != 1).then(|| voice.to_string()));
    }

    pub(crate) fn set_staff(&mut self, note: NoteId, staff: Option<u8>) {
        self.set_value(note, STAFF, staff.map(|staff| staff.to_string()));
    }

    /// `note` written `later` ticks after it's played, `length` long; as
    /// it's played with none.
    pub(crate) fn set_written(&mut self, note: NoteId, (later, length): (i64, Option<i64>)) {
        self.set_value(note, START, (later != 0).then(|| later.to_string()));
        self.set_value(note, LENGTH, length.map(|length| length.to_string()));
    }

    /// `mark` on `note`, or off it.
    pub(crate) fn mark(&mut self, note: NoteId, mark: Mark, on: bool) {
        self.renotate(note, |list| {
            let is_dynamic = matches!(mark, Mark::Dynamic(_));
            list.retain(|event| match Mark::of(event) {
                Some(had) => had != mark && !(on && is_dynamic && matches!(had, Mark::Dynamic(_))),
                None => true,
            });
            if on {
                list.push(mark.notation());
            }
        });
    }

    /// Whether every one of `notes` has `mark`.
    pub fn all_marked<'n>(&self, notes: impl IntoIterator<Item = &'n NoteId>, mark: Mark) -> bool {
        notes.into_iter().all(|note| {
            self.notation
                .get(note)
                .is_some_and(|list| list.iter().any(|event| Mark::of(event) == Some(mark)))
        })
    }
}
