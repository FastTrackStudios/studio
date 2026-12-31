//! What the roll draws: each note as a box, named by the `spelling` crate's
//! one rule, and the keys down the left named the same way.

use std::collections::{BTreeMap, BTreeSet};

use midi_item::{Body, MidiItem, NoteId};
use spelling::{KeySignature, Region, Spelling};

use super::camera::Camera;

/// One note as drawn, in the roll's pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    pub id: NoteId,
    pub pitch: u8,
    pub velocity: u8,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub selected: bool,
    pub muted: bool,
    /// Its name, octave and all ("Db4").
    pub name: String,
    /// Whether a person chose its spelling (else the rule did).
    pub spelt: bool,
    /// The bar it starts in, from 1.
    pub bar: i32,
}

/// Whether `pitch` is a black key.
pub fn is_black(pitch: u8) -> bool {
    matches!(pitch % 12, 1 | 3 | 6 | 8 | 10)
}

/// A spelling with its octave, middle C (60) being C4: the octave is the
/// letter's, so B#3 is 60 and Cb4 is 59.
pub fn name(spelling: Spelling, pitch: u8) -> String {
    let natural = i32::from(pitch) - i32::from(spelling.accidental) - spelling.letter.natural();
    format!("{spelling}{}", natural.div_euclid(12) - 1)
}

/// The key signature in force at tick `at`: the last key event at or
/// before it, or none.
pub fn key_at(content: &MidiItem, at: i64) -> Option<KeySignature> {
    content
        .events
        .values()
        .filter(|event| event.at <= at)
        .filter_map(|event| match event.body {
            Body::Key { sharps, minor } => Some((event.at, KeySignature::from_sharps(i32::from(sharps), minor))),
            _ => None,
        })
        .max_by_key(|(at, _)| *at)
        .map(|(_, key)| key)
}

/// A key on the keyboard, named in the key at tick `at`.
pub fn key_name(pitch: u8, key: Option<KeySignature>) -> String {
    name(key.unwrap_or(KeySignature::C_MAJOR).spell(pitch), pitch)
}

/// How every note is written: the `spelling` rule, note by note in time
/// order, a region for each key: a spelling a person chose wins and is
/// remembered for the rest of its region; the rest follow the key.
pub fn spellings(content: &MidiItem) -> BTreeMap<NoteId, Spelling> {
    let mut keys: Vec<(i64, KeySignature)> = content
        .events
        .values()
        .filter_map(|event| match event.body {
            Body::Key { sharps, minor } => Some((event.at, KeySignature::from_sharps(i32::from(sharps), minor))),
            _ => None,
        })
        .collect();
    keys.sort_by_key(|(at, _)| *at);
    let mut order: Vec<_> = content.notes.iter().collect();
    order.sort_by_key(|(id, note)| (note.start, note.pitch, **id));
    let mut regions: BTreeMap<usize, Region> = BTreeMap::new();
    order
        .into_iter()
        .map(|(id, note)| {
            // The region of the last key at or before the note (index 0: before any).
            let index = keys.iter().take_while(|(at, _)| *at <= note.start).count();
            let key = index.checked_sub(1).map(|at| keys[at].1);
            let region = regions.entry(index).or_insert_with(|| Region::new(key));
            (*id, region.spell(note.pitch, note.spelling, None))
        })
        .collect()
}

/// [`spellings`] of a drag's `preview` of `content`, whose notes `spelt` is
/// for: a note on the pitch it had is written as it was, one on another by
/// the key it's in (what a person chose near it is read again once it's let
/// go). It costs the preview's notes.
pub fn respelt(preview: &MidiItem, content: &MidiItem, spelt: &BTreeMap<NoteId, Spelling>) -> BTreeMap<NoteId, Spelling> {
    let as_it_was = |id: &NoteId, note: &midi_item::Note| {
        let was = content.notes.get(id)?;
        let same = was.pitch == note.pitch && was.spelling == note.spelling;
        same.then(|| spelt.get(id).copied()).flatten()
    };
    let mut keys: BTreeMap<i64, KeySignature> = BTreeMap::new();
    let mut key_of = |at: i64| {
        *keys
            .entry(at)
            .or_insert_with(|| key_at(content, at).unwrap_or(KeySignature::C_MAJOR))
    };
    let by_key = |note: &midi_item::Note, key: &mut dyn FnMut(i64) -> KeySignature| {
        note.spelling.unwrap_or_else(|| key(note.start).spell(note.pitch))
    };
    let write = |(id, note): (&NoteId, &midi_item::Note)| (*id, as_it_was(id, note).unwrap_or_else(|| by_key(note, &mut key_of)));
    preview.notes.iter().map(write).collect()
}

/// Every note of `content`, wherever the view is: its name in its spelling,
/// whether it's selected, and the bar it starts in (what a painted roll
/// places for itself as its camera moves).
pub fn named(
    content: &MidiItem,
    spelt: &BTreeMap<NoteId, Spelling>,
    selection: &BTreeSet<NoteId>,
    bar_of: impl Fn(i64) -> i32,
) -> Vec<(NoteId, String, bool, i32)> {
    content
        .notes
        .iter()
        .map(|(id, note)| {
            let spelling = spelt.get(id).copied().unwrap_or_else(|| KeySignature::C_MAJOR.spell(note.pitch));
            (*id, name(spelling, note.pitch), selection.contains(id), bar_of(note.start))
        })
        .collect()
}

/// The notes `ids` names, wherever the view is (what the painted roll
/// places for itself as its camera moves): each as [`named`] says it.
pub fn named_among(
    content: &MidiItem,
    ids: &[NoteId],
    spelt: &BTreeMap<NoteId, Spelling>,
    selection: &BTreeSet<NoteId>,
    bar_of: impl Fn(i64) -> i32,
) -> Vec<(NoteId, String, bool, i32)> {
    ids.iter()
        .filter_map(|id| {
            let note = content.notes.get(id)?;
            let spelling = spelt.get(id).copied().unwrap_or_else(|| KeySignature::C_MAJOR.spell(note.pitch));
            Some((*id, name(spelling, note.pitch), selection.contains(id), bar_of(note.start)))
        })
        .collect()
}

/// The notes inside a roll `width` by `height` seen by `camera`, in the
/// order they're stored (a later one is drawn over an earlier one).
pub fn shown(
    content: &MidiItem,
    spelt: &BTreeMap<NoteId, Spelling>,
    camera: &Camera,
    size: (f64, f64),
    selection: &BTreeSet<NoteId>,
    bar_of: impl Fn(i64) -> i32,
) -> Vec<Shown> {
    let all: Vec<NoteId> = content.notes.keys().copied().collect();
    shown_among(content, &all, spelt, camera, size, selection, bar_of)
}

/// [`shown`], looking only at the notes `ids` names (the index's few near
/// the screen, in id order).
pub fn shown_among(
    content: &MidiItem,
    ids: &[NoteId],
    spelt: &BTreeMap<NoteId, Spelling>,
    camera: &Camera,
    size: (f64, f64),
    selection: &BTreeSet<NoteId>,
    bar_of: impl Fn(i64) -> i32,
) -> Vec<Shown> {
    let (width, height) = size;
    ids.iter()
        .filter_map(|id| content.notes.get(id).map(|note| (id, note)))
        .filter_map(|(id, note)| {
            let (x, end) = (camera.x_of(note.start as f64), camera.x_of(note.end() as f64));
            let y = camera.y_of(note.pitch);
            let inside = end >= 0.0 && x <= width && y + camera.row >= 0.0 && y <= height;
            inside.then(|| {
                let spelling = spelt.get(id).copied().unwrap_or_else(|| KeySignature::C_MAJOR.spell(note.pitch));
                Shown {
                    id: *id,
                    pitch: note.pitch,
                    velocity: note.velocity,
                    x,
                    y,
                    w: (end - x).max(2.0),
                    h: (camera.row - 1.0).max(1.0),
                    selected: selection.contains(id),
                    muted: note.muted,
                    name: name(spelling, note.pitch),
                    spelt: note.spelling.is_some(),
                    bar: bar_of(note.start),
                }
            })
        })
        .collect()
}
