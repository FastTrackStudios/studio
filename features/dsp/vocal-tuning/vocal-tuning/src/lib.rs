//! Vocal tuning: the notes sung in a take, and what's asked of each.
//!
//! A take is heard once (`vocal-tuning-dsp`) and its notes are written down
//! here: where each starts and ends, its pitch, and how sure the listener
//! was. An edit never touches the recording: each note holds what it should
//! become ([`NoteEdit`]), and whoever plays the item renders that.
//!
//! The notes live in the audio item's own data, one field a note
//! (`tune:<id>`), as a MIDI item's notes do: undo, saving, copies, splits and
//! two people tuning two notes at once all come with it. Times are seconds of
//! the **recording**, so trimming, splitting or moving the item changes
//! nothing here.
//!
//! Pitches are MIDI note numbers with a fraction: 57.25 is A3, 25 cents
//! sharp.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod action;
mod proposal;
mod scale;
mod service;
mod text;

use alloc::format;
use alloc::string::ToString;
use alloc::vec::Vec;

use item::{KindData, KindValue};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub use self::action::*;
pub use self::proposal::*;
pub use self::scale::*;
pub use self::service::*;

/// The field a note is kept in is this and its id.
const NOTE: &str = "tune:";
/// The flag that plays the take as recorded, its edits kept.
const BYPASS: &str = "tuning_bypass";

/// The furthest a note is moved, either way, in semitones.
pub const MAX_SHIFT: f64 = 24.0;
/// The furthest its formants are moved, either way, in semitones.
pub const MAX_FORMANT: f64 = 12.0;
/// The most drift or vibrato can be: 1 is as sung.
pub const MAX_AMOUNT: f64 = 2.0;
/// The quietest and loudest a note's gain goes, in decibels.
pub const MIN_GAIN: f64 = -60.0;
pub const MAX_GAIN: f64 = 12.0;
/// The shortest a note is, in seconds.
pub const MIN_NOTE: f64 = 0.02;
/// How far a note's start or end moves in time, seconds: what a player keeps
/// of the recording round where it plays. Further, split the item.
pub const MAX_MOVE: f64 = 0.75;

/// A note of a tuned take.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct NoteId(pub u32);

/// What's asked of a note. The default asks for nothing: it plays as sung.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct NoteEdit {
    /// Its pitch moved, in semitones.
    pub shift: f64,
    /// How much of its slow drift is kept: 1 as sung, 0 none.
    pub drift: f64,
    /// How much of its vibrato is kept: 1 as sung, 0 none.
    pub vibrato: f64,
    /// Its formants moved (the size of the voice), in semitones.
    pub formant: f64,
    /// Smoothing on each side of the transition into the next voiced note.
    pub transition_ms: f64,
    /// Its level, in decibels.
    pub gain: f64,
    /// Its start moved, in seconds: later is positive.
    pub start: f64,
    /// Its end moved, in seconds.
    pub end: f64,
}

impl NoteEdit {
    pub const NONE: NoteEdit = NoteEdit {
        shift: 0.0,
        drift: 1.0,
        vibrato: 1.0,
        formant: 0.0,
        transition_ms: 40.0,
        gain: 0.0,
        start: 0.0,
        end: 0.0,
    };

    /// Whether it leaves the note as sung.
    pub fn is_none(&self) -> bool {
        *self == NoteEdit::NONE
    }

    /// Whether it changes the note's pitch in any way.
    pub fn changes_pitch(&self) -> bool {
        (self.shift, self.drift, self.vibrato) != (0.0, 1.0, 1.0)
    }
}

impl Default for NoteEdit {
    fn default() -> Self {
        NoteEdit::NONE
    }
}

/// A sung note: where it is in the recording, and what's asked of it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Note {
    pub id: NoteId,
    /// Where it starts and ends, in seconds of the recording.
    pub start: f64,
    pub end: f64,
    /// The pitch it was sung at: its centre.
    pub sung: f64,
    /// How sure the listener was of it, 0 to 1.
    pub confidence: f64,
    #[serde(default)]
    pub edit: NoteEdit,
}

impl Note {
    /// The pitch it plays at: its centre, moved.
    pub fn pitch(&self) -> f64 {
        self.sung + self.edit.shift
    }

    /// Where it plays, in seconds of the recording's own time.
    pub fn plays(&self) -> (f64, f64) {
        (self.start + self.edit.start, self.end + self.edit.end)
    }

    pub fn seconds(&self) -> f64 {
        self.end - self.start
    }

    fn is_valid(&self) -> bool {
        let NoteEdit {
            shift,
            drift,
            vibrato,
            formant,
            transition_ms,
            gain,
            start,
            end,
        } = self.edit;
        let (plays_from, plays_to) = self.plays();
        self.start >= 0.0
            && self.end > self.start
            && (0.0..=127.0).contains(&self.sung)
            && (0.0..=1.0).contains(&self.confidence)
            && shift.abs() <= MAX_SHIFT
            && (0.0..=MAX_AMOUNT).contains(&drift)
            && (0.0..=MAX_AMOUNT).contains(&vibrato)
            && (0.0..=200.0).contains(&transition_ms)
            && formant.abs() <= MAX_FORMANT
            && (MIN_GAIN..=MAX_GAIN).contains(&gain)
            && start.is_finite()
            && end.is_finite()
            && plays_to > plays_from
    }
}

/// A take's notes in time order, none overlapping another.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Tuning {
    pub notes: Vec<Note>,
    /// Play the take as recorded, keeping the edits: the "before".
    #[serde(default)]
    pub bypass: bool,
}

impl Tuning {
    /// The tuning in an item's data; none when the take has never been
    /// heard. A note that can't be read, or that overlaps the one before
    /// it (two people split one note at once), is left out; notes whose
    /// edits play them over each other are played one after the other.
    pub fn from_data(data: &KindData) -> Option<Tuning> {
        let mut notes: Vec<Note> = data
            .range(NOTE.to_string()..)
            .take_while(|(name, _)| name.starts_with(NOTE))
            .filter_map(|(name, value)| {
                let KindValue::Text(text) = value else { return None };
                text::decode(NoteId(name[NOTE.len()..].parse().ok()?), text)
            })
            .filter(Note::is_valid)
            .collect();
        if notes.is_empty() {
            return None;
        }
        notes.sort_by(|a, b| a.start.total_cmp(&b.start));
        let mut end = f64::MIN;
        notes.retain(|note| {
            let fits = note.start >= end - 1e-6;
            if fits {
                end = note.end;
            }
            fits
        });
        one_at_a_time(&mut notes);
        Some(Tuning {
            notes,
            bypass: data.get(BYPASS) == Some(&KindValue::Flag(true)),
        })
    }

    /// `data` with this tuning in place of the one it had, its other
    /// fields as they were.
    #[must_use]
    pub fn write_into(&self, data: &KindData) -> KindData {
        let mut data = clear(data);
        for note in &self.notes {
            data.insert(format!("{NOTE}{}", note.id.0), KindValue::Text(text::encode(note)));
        }
        if self.bypass {
            data.insert(BYPASS.to_string(), KindValue::Flag(true));
        }
        data
    }

    pub fn note(&self, id: NoteId) -> Option<&Note> {
        self.notes.iter().find(|note| note.id == id)
    }

    /// Whether it plays any differently from the recording.
    pub fn is_heard(&self) -> bool {
        !self.bypass && self.notes.iter().any(|note| !note.edit.is_none())
    }

    /// The number of what's split off the note `of`: a note's own, so two
    /// people who each split a note at once make two notes, not two with one
    /// number, of which only one would be kept.
    fn split_off(&self, of: NoteId) -> NoteId {
        // Six digits; the step has no divisor in common with how many there
        // are, so no two notes come to the same.
        (0..)
            .map(|n: u64| NoteId(100_000 + ((u64::from(of.0) * 7_919 + n) % 900_000) as u32))
            .find(|id| self.note(*id).is_none())
            .expect("an item has fewer notes")
    }
}

/// [`MIN_NOTE`] as two times taken from each other come to it: a hair less.
const SHORTEST: f64 = MIN_NOTE - 1e-6;

/// `notes`, in the order they're sung, each played after the one before it.
/// One put back to where it was sung, or two people stretching facing edges
/// at once, can leave a note starting before the last has ended. An edge
/// nobody moved gives way to one that was; two that were meet halfway. Where
/// that leaves no room for either note, both play where they were sung.
fn one_at_a_time(notes: &mut [Note]) {
    let over = |pair: &[Note]| (pair[0].edit.end, pair[1].edit.start) != (0.0, 0.0) && pair[1].plays().0 < pair[0].plays().1 - 1e-6;
    while let Some(at) = notes.windows(2).position(over) {
        let (before, after) = (notes[at], notes[at + 1]);
        let ((from, ends), (starts, to)) = (before.plays(), after.plays());
        let meet = if before.edit.end == 0.0 {
            starts
        } else if after.edit.start == 0.0 {
            ends
        } else {
            (ends + starts) / 2.0
        };
        if meet - from >= SHORTEST && to - meet >= SHORTEST {
            notes[at].edit.end = meet - before.end;
            notes[at + 1].edit.start = meet - after.start;
        } else {
            for note in &mut notes[at..=at + 1] {
                (note.edit.start, note.edit.end) = (0.0, 0.0);
            }
        }
    }
}

/// `data` with no tuning in it.
fn clear(data: &KindData) -> KindData {
    data.iter()
        .filter(|(name, _)| !name.starts_with(NOTE) && *name != BYPASS)
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect()
}

#[cfg(test)]
mod tests;
