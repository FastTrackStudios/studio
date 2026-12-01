//! The MIDI editor's edits, and the rule for each.

use alloc::{collections::BTreeSet, vec, vec::Vec};

use item::{ItemAction, ItemId, Items};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tempo_map::TempoMap;
use time::Beats;
use timebase::{Ruler, Timebase};

use spelling::{Interval, Spelling};

use super::{Body, CurveShape, Event, EventId, Lane, MidiItem, Note, NoteId, Notation, TICKS_PER_QUARTER};

/// A note to add, with the id its adder chose.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NewNote {
    pub id: NoteId,
    #[serde(flatten)]
    pub note: Note,
}

/// An event to add, with the id its adder chose.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NewEvent {
    pub id: EventId,
    #[serde(flatten)]
    pub event: Event,
}

/// One point a lane is drawn through.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LanePoint {
    pub id: EventId,
    pub at: i64,
    pub value: i32,
}

/// Everything the MIDI editor does to a MIDI item's content. Positions and
/// lengths are ticks ([`TICKS_PER_QUARTER`] to the quarter note) from the
/// start of the content; a `notes` list names the notes an edit applies to
/// (the editor's selection, sent as ids).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum MidiItemAction {
    /// Add notes to a MIDI item.
    AddNotes { id: ItemId, notes: Vec<NewNote> },
    /// Remove notes, and the expression on them.
    RemoveNotes { id: ItemId, notes: Vec<NoteId> },
    /// Replace one note's fields: place, pitch, velocity, channel, mute, release.
    SetNote { id: ItemId, note: NoteId, value: Note },
    /// Move notes by `ticks` and `semitones` together; a spelt note is
    /// respelt by the interval `semitones` is read as (the `spelling`
    /// crate's `Interval::for_semitones`).
    MoveNotes { id: ItemId, notes: Vec<NoteId>, ticks: i64, semitones: i32 },
    /// Copy notes `ticks` later and `semitones` higher, as new notes with
    /// ids counting up from `first` in the order `notes` names them: the
    /// copies keep everything (velocity, channel, spelling moved by the
    /// interval, notation). The editor's alt-drag and duplicate: one edit,
    /// where adding copies would lose their notation.
    CopyNotes { id: ItemId, notes: Vec<NoteId>, ticks: i64, semitones: i32, first: NoteId },
    /// Move one note's edges: it starts at `start` and lasts `length` ticks.
    ResizeNote { id: ItemId, note: NoteId, start: i64, length: i64 },
    /// Transpose notes by `semitones`; refused if one would leave 0 to 127.
    /// A spelt note is respelt by the interval `semitones` is read as: up
    /// four is a major third, so Db becomes F and C# becomes E#.
    TransposeNotes { id: ItemId, notes: Vec<NoteId>, semitones: i32 },
    /// Transpose notes by an interval named exactly (`steps` letters and
    /// `semitones`: a diminished fourth is 3 and 4), spelt notes respelt by it.
    TransposeNotesByInterval { id: ItemId, notes: Vec<NoteId>, interval: Interval },
    /// Set notes' velocity, 1 to 127.
    SetVelocity { id: ItemId, notes: Vec<NoteId>, velocity: u8 },
    /// Add `by` to notes' velocity, kept inside 1 to 127.
    NudgeVelocity { id: ItemId, notes: Vec<NoteId>, by: i32 },
    /// Ramp notes' velocity, in time order, from `from` to `to` (velocity ramp up or down).
    RampVelocity { id: ItemId, notes: Vec<NoteId>, from: u8, to: u8 },
    /// Scale notes' velocity about `pivot` by `factor` (compress below 1, expand above), kept inside 1 to 127.
    ScaleVelocity { id: ItemId, notes: Vec<NoteId>, pivot: u8, factor: f64 },
    /// Mute or unmute notes.
    SetNotesMuted { id: ItemId, notes: Vec<NoteId>, muted: bool },
    /// Put notes on a channel, 0 to 15.
    SetNotesChannel { id: ItemId, notes: Vec<NoteId>, channel: u8 },
    /// Move every note and channel message on channel `from` to channel `to`.
    RemapChannel { id: ItemId, from: u8, to: u8 },
    /// Pull notes' starts (and ends, with `ends`) towards a grid of `grid` ticks from `offset`, by `strength` (0 to 1).
    Quantize {
        id: ItemId,
        notes: Vec<NoteId>,
        grid: i64,
        #[serde(default)]
        offset: i64,
        strength: f64,
        #[serde(default)]
        ends: bool,
    },
    /// Move notes' starts by up to ±`timing` ticks and their velocity by up to ±`velocity`; one `seed` always gives one result.
    Humanize { id: ItemId, notes: Vec<NoteId>, timing: i64, velocity: u8, seed: u64 },
    /// Lengthen each note to the next note on its pitch and channel, less `gap` ticks.
    Legato { id: ItemId, notes: Vec<NoteId>, gap: i64 },
    /// Cut a note in two at tick `at`; the second part gets `new_id`.
    SplitNote { id: ItemId, note: NoteId, at: i64, new_id: NoteId },
    /// Join a note with a later one on its pitch and channel: the first lasts to the second's end, the second goes.
    JoinNotes { id: ItemId, first: NoteId, second: NoteId },
    /// Add events: channel messages, note expression, sysex, text, key.
    AddEvents { id: ItemId, events: Vec<NewEvent> },
    /// Remove events.
    RemoveEvents { id: ItemId, events: Vec<EventId> },
    /// Replace one event.
    SetEvent { id: ItemId, event: EventId, value: Event },
    /// Move events by `ticks`.
    MoveEvents { id: ItemId, events: Vec<EventId>, ticks: i64 },
    /// Draw a lane freehand: its events on `channel` from `start` to `end` are replaced by `points`.
    DrawLane {
        id: ItemId,
        channel: u8,
        lane: Lane,
        start: i64,
        end: i64,
        points: Vec<LanePoint>,
        #[serde(default)]
        shape: CurveShape,
    },
    /// Draw a straight line in a lane: its events on `channel` from `start` to `end` are replaced by one every `step` ticks going from `from` to `to`, with ids counting up from `first`.
    RampLane { id: ItemId, channel: u8, lane: Lane, start: i64, end: i64, from: i32, to: i32, step: i64, first: EventId },
    /// Scale a lane's values on `channel` from `start` to `end` about `pivot` by `factor`, kept inside its range.
    ScaleLane { id: ItemId, channel: u8, lane: Lane, start: i64, end: i64, pivot: i32, factor: f64 },
    /// Erase a lane's events on `channel` from `start` to `end`.
    EraseLane { id: ItemId, channel: u8, lane: Lane, start: i64, end: i64 },
    /// Say how a note is written (C# or Db): the spelling must name its pitch.
    SetNoteSpelling { id: ItemId, note: NoteId, spelling: Spelling },
    /// Write these notes with sharps (`sharps`) or with flats: a black key
    /// as C# or Db, a white key as its natural. A person's choice, kept
    /// like one set note by note.
    RespellNotes { id: ItemId, notes: Vec<NoteId>, sharps: bool },
    /// Let the `spelling` rule write these notes again.
    ClearNoteSpelling { id: ItemId, notes: Vec<NoteId> },
    /// Replace a note's notation events (articulations, ornaments, dynamics,
    /// text, fingering, custom); an empty list clears them.
    SetNoteNotation { id: ItemId, note: NoteId, notation: Vec<Notation> },
    /// Add one notation event to a note, after its others.
    AddNoteNotation { id: ItemId, note: NoteId, notation: Notation },
    /// Clear these notes' notation events.
    ClearNoteNotation { id: ItemId, notes: Vec<NoteId> },
    /// Set how long the content is, in ticks (0: as long as its last event).
    SetContentLength { id: ItemId, length: i64 },
    /// Join two MIDI items on one track into the first: it lasts to the second's end and takes its notes and events; the second goes.
    JoinItems { first: ItemId, second: ItemId },
}

/// Why a MIDI edit was refused.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum MidiItemError {
    #[error("there's no item {}", id.0)]
    NoSuchItem { id: ItemId },
    #[error("item {} isn't a MIDI item", id.0)]
    NotMidi { id: ItemId },
    #[error("there's no note {}", note.0)]
    NoSuchNote { note: NoteId },
    #[error("note {} already exists", note.0)]
    NoteExists { note: NoteId },
    #[error("there's no event {}", event.0)]
    NoSuchEvent { event: EventId },
    #[error("event {} already exists", event.0)]
    EventExists { event: EventId },
    #[error("it would start before the content does")]
    BeforeTheContent,
    #[error("a note must last at least one tick")]
    TooShort,
    #[error("a pitch must be 0 to 127")]
    PitchOutOfRange,
    #[error("a velocity must be 1 to 127 (a release 0 to 127)")]
    VelocityOutOfRange,
    #[error("a channel must be 0 to 15")]
    ChannelOutOfRange,
    #[error("a value of {value} is outside what its lane holds")]
    ValueOutOfRange { value: i32 },
    #[error("an expression value is outside its dimension's range, or its note isn't in the item")]
    BadExpression,
    #[error("sysex must start with F0, end with F7, and hold 7-bit bytes between")]
    BadSysex,
    #[error("a key signature is -7 to 7 sharps")]
    BadKey,
    #[error("a grid or step must be at least a tick, a strength 0 to 1, a factor a number, a point inside its range")]
    BadAmount,
    #[error("tick {at} isn't inside note {}", note.0)]
    NotInsideNote { note: NoteId, at: i64 },
    #[error("notes {} and {} aren't one after the other on one pitch and channel", first.0, second.0)]
    CantJoinNotes { first: NoteId, second: NoteId },
    #[error("items {} and {} aren't MIDI items one after the other on one track", first.0, second.0)]
    CantJoinItems { first: ItemId, second: ItemId },
    #[error("a spelling must name its note's pitch, with at most a double sharp or flat")]
    WrongSpelling,
    #[error("a notation event needs a name")]
    EmptyNotation,
}

type Refused = MidiItemError;

/// A note as the rule allows: inside the content, a tick or longer, every
/// number in range.
pub(crate) fn check_note(note: &Note) -> Result<(), Refused> {
    if note.start < 0 {
        return Err(Refused::BeforeTheContent);
    }
    if note.length < 1 {
        return Err(Refused::TooShort);
    }
    if note.pitch > 127 {
        return Err(Refused::PitchOutOfRange);
    }
    if !(1..=127).contains(&note.velocity) || note.release > 127 {
        return Err(Refused::VelocityOutOfRange);
    }
    if note.channel > 15 {
        return Err(Refused::ChannelOutOfRange);
    }
    if note.spelling.is_some_and(|s| !s.is_valid() || !s.names(note.pitch)) {
        return Err(Refused::WrongSpelling);
    }
    Ok(())
}

/// A notation event as the rule allows.
pub(crate) fn check_notation(notation: &Notation) -> Result<(), Refused> {
    if notation.is_valid() { Ok(()) } else { Err(Refused::EmptyNotation) }
}

/// A spelling moved with its note by `interval`.
fn respelt(spelling: Option<Spelling>, interval: Interval) -> Option<Spelling> {
    spelling.map(|s| s.transposed(interval))
}

/// An event as the rule allows. That an expression's note is in the item
/// is [`MidiItem::check`]'s.
pub(crate) fn check_event(event: &Event) -> Result<(), Refused> {
    if event.at < 0 {
        return Err(Refused::BeforeTheContent);
    }
    match &event.body {
        Body::Channel { channel, message, .. } => {
            if *channel > 15 {
                return Err(Refused::ChannelOutOfRange);
            }
            if !message.is_valid() {
                return Err(Refused::ValueOutOfRange { value: message.value() });
            }
        }
        Body::Expression { dimension, value, .. } => {
            if !dimension.range().contains(value) {
                return Err(Refused::BadExpression);
            }
        }
        Body::Sysex { bytes } => {
            let framed = bytes.len() >= 2 && bytes.first() == Some(&0xf0) && bytes.last() == Some(&0xf7);
            if !framed || bytes[1..bytes.len() - 1].iter().any(|byte| *byte > 0x7f) {
                return Err(Refused::BadSysex);
            }
        }
        Body::Text { .. } => {}
        Body::Key { sharps, .. } => {
            if !(-7..=7).contains(sharps) {
                return Err(Refused::BadKey);
            }
        }
        Body::Notation { notation } => check_notation(notation)?,
    }
    Ok(())
}

/// The next number of a SplitMix64 stream: old Studio's humanise
/// (`standalone/src/midi.rs:1158`), so one seed always gives one result.
fn split_mix(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// A whole number from −`range` to `range`.
fn spread(state: &mut u64, range: i64) -> i64 {
    if range <= 0 {
        return 0;
    }
    (split_mix(state) % (2 * range as u64 + 1)) as i64 - range
}

/// `x` to the nearest whole number (`f64::round` isn't in `core`).
pub(crate) fn round(x: f64) -> i64 {
    if x >= 0.0 { (x + 0.5) as i64 } else { -((-x + 0.5) as i64) }
}

/// The nearest point of a grid of `grid` ticks from `offset`.
fn nearest(at: i64, grid: i64, offset: i64) -> i64 {
    (at - offset + grid / 2).div_euclid(grid) * grid + offset
}

fn velocity(value: i64) -> u8 {
    value.clamp(1, 127) as u8
}

/// A pitch moved by `semitones`; out of range comes out as 128, which the
/// note check refuses.
fn shifted(pitch: u8, semitones: i32) -> u8 {
    u8::try_from(i32::from(pitch) + semitones).ok().filter(|pitch| *pitch <= 127).unwrap_or(128)
}

/// The lowest and highest value a lane holds.
fn lane_range(lane: Lane) -> (i64, i64) {
    match lane {
        Lane::PitchBend => (-8192, 8191),
        Lane::Controller(_) | Lane::Program | Lane::ChannelPressure | Lane::PolyPressure(_) => (0, 127),
    }
}

impl MidiItem {
    fn note_mut(&mut self, id: NoteId) -> Result<&mut Note, Refused> {
        self.notes.get_mut(&id).ok_or(Refused::NoSuchNote { note: id })
    }

    /// Change each of `notes` by `change`, then check it.
    fn each(&mut self, notes: &[NoteId], mut change: impl FnMut(&mut Note)) -> Result<(), Refused> {
        for id in notes {
            let note = self.note_mut(*id)?;
            change(note);
            check_note(note)?;
        }
        Ok(())
    }

    /// Every note and event valid, and every expression on a note that's here.
    pub fn check(&self) -> Result<(), MidiItemError> {
        self.notes.values().try_for_each(check_note)?;
        for event in self.events.values() {
            check_event(event)?;
            if let Body::Expression { note, .. } = &event.body
                && !self.notes.contains_key(note)
            {
                return Err(Refused::BadExpression);
            }
        }
        for (note, list) in &self.notation {
            if !self.notes.contains_key(note) {
                return Err(Refused::NoSuchNote { note: *note });
            }
            list.iter().try_for_each(check_notation)?;
        }
        if self.length < 0 { Err(Refused::BeforeTheContent) } else { Ok(()) }
    }

    /// The events on `channel` in `lane` from `start` to `end`.
    fn lane_events(&self, channel: u8, lane: Lane, start: i64, end: i64) -> Vec<EventId> {
        self.events
            .iter()
            .filter(|(_, event)| {
                (start..=end).contains(&event.at)
                    && matches!(&event.body, Body::Channel { channel: c, message, .. } if *c == channel && message.lane() == lane)
            })
            .map(|(id, _)| *id)
            .collect()
    }

    fn erase(&mut self, channel: u8, lane: Lane, start: i64, end: i64) {
        for gone in self.lane_events(channel, lane, start, end) {
            self.events.remove(&gone);
        }
    }

    fn add_event(&mut self, id: EventId, event: Event) -> Result<(), Refused> {
        if self.events.contains_key(&id) {
            return Err(Refused::EventExists { event: id });
        }
        check_event(&event)?;
        self.events.insert(id, event);
        Ok(())
    }

    fn lane_point(&mut self, id: EventId, channel: u8, lane: Lane, at: i64, value: i32, shape: CurveShape) -> Result<(), Refused> {
        let message = lane.message(value).ok_or(Refused::ValueOutOfRange { value })?;
        self.add_event(
            id,
            Event {
                at,
                body: Body::Channel { channel, message, shape },
            },
        )
    }

    /// The content after `action`, or why it's refused. A join changes
    /// two items, so it's [`MidiItemAction::to_item_actions`]'s alone; here
    /// it changes nothing.
    pub fn apply(&self, action: &MidiItemAction) -> Result<MidiItem, MidiItemError> {
        use MidiItemAction as A;
        let mut next = self.clone();
        match action {
            A::AddNotes { notes, .. } => {
                for new in notes {
                    if next.notes.contains_key(&new.id) {
                        return Err(Refused::NoteExists { note: new.id });
                    }
                    check_note(&new.note)?;
                    next.notes.insert(new.id, new.note);
                }
            }
            A::RemoveNotes { notes, .. } => {
                for id in notes {
                    next.notes.remove(id).ok_or(Refused::NoSuchNote { note: *id })?;
                }
                next.events
                    .retain(|_, event| !matches!(&event.body, Body::Expression { note, .. } if notes.contains(note)));
                next.notation.retain(|note, _| !notes.contains(note));
            }
            A::SetNote { note, value, .. } => *next.note_mut(*note)? = *value,
            A::MoveNotes { notes, ticks, semitones, .. } => next.each(notes, |note| {
                note.start += ticks;
                note.pitch = shifted(note.pitch, *semitones);
                note.spelling = respelt(note.spelling, Interval::for_semitones(*semitones));
            })?,
            A::CopyNotes {
                notes, ticks, semitones, first, ..
            } => {
                let interval = Interval::for_semitones(*semitones);
                for (n, from) in notes.iter().enumerate() {
                    let id = NoteId(first.0 + n as u64);
                    let original = *next.note_mut(*from)?;
                    if next.notes.contains_key(&id) {
                        return Err(Refused::NoteExists { note: id });
                    }
                    let copy = Note {
                        start: original.start + ticks,
                        pitch: shifted(original.pitch, *semitones),
                        spelling: respelt(original.spelling, interval),
                        ..original
                    };
                    check_note(&copy)?;
                    next.notes.insert(id, copy);
                    if let Some(list) = next.notation.get(from).cloned() {
                        next.notation.insert(id, list);
                    }
                }
            }
            A::ResizeNote { note, start, length, .. } => {
                let note = next.note_mut(*note)?;
                (note.start, note.length) = (*start, *length);
            }
            A::TransposeNotes { notes, semitones, .. } => next.each(notes, |note| {
                note.pitch = shifted(note.pitch, *semitones);
                note.spelling = respelt(note.spelling, Interval::for_semitones(*semitones));
            })?,
            A::TransposeNotesByInterval { notes, interval, .. } => next.each(notes, |note| {
                note.pitch = shifted(note.pitch, interval.semitones);
                note.spelling = respelt(note.spelling, *interval);
            })?,
            A::SetVelocity { notes, velocity, .. } => next.each(notes, |note| note.velocity = *velocity)?,
            A::NudgeVelocity { notes, by, .. } => {
                next.each(notes, |note| note.velocity = velocity(i64::from(note.velocity) + i64::from(*by)))?;
            }
            A::RampVelocity { notes, from, to, .. } => {
                let mut order: Vec<(i64, NoteId)> = Vec::new();
                for id in notes {
                    order.push((next.note_mut(*id)?.start, *id));
                }
                order.sort();
                let (first, last) = (order.first().map_or(0, |n| n.0), order.last().map_or(0, |n| n.0));
                for (start, id) in order {
                    let along = if last > first { (start - first) as f64 / (last - first) as f64 } else { 0.0 };
                    let ramped = round(f64::from(*from) + (f64::from(*to) - f64::from(*from)) * along);
                    next.note_mut(id)?.velocity = ramped as u8;
                }
            }
            A::ScaleVelocity { notes, pivot, factor, .. } => {
                if !(factor.is_finite() && *factor >= 0.0) {
                    return Err(Refused::BadAmount);
                }
                let pivot = f64::from(*pivot);
                next.each(notes, |note| note.velocity = velocity(round(pivot + (f64::from(note.velocity) - pivot) * factor)))?;
            }
            A::SetNotesMuted { notes, muted, .. } => next.each(notes, |note| note.muted = *muted)?,
            A::SetNotesChannel { notes, channel, .. } => next.each(notes, |note| note.channel = *channel)?,
            A::RemapChannel { from, to, .. } => {
                if *from > 15 || *to > 15 {
                    return Err(Refused::ChannelOutOfRange);
                }
                for note in next.notes.values_mut().filter(|note| note.channel == *from) {
                    note.channel = *to;
                }
                for event in next.events.values_mut() {
                    if let Body::Channel { channel, .. } = &mut event.body
                        && *channel == *from
                    {
                        *channel = *to;
                    }
                }
            }
            A::Quantize {
                notes,
                grid,
                offset,
                strength,
                ends,
                ..
            } => {
                if *grid <= 0 || !(0.0..=1.0).contains(strength) {
                    return Err(Refused::BadAmount);
                }
                let pull = |at: i64| at + round((nearest(at, *grid, *offset) - at) as f64 * strength);
                next.each(notes, |note| {
                    let end = if *ends { pull(note.end()) } else { note.end() };
                    note.start = pull(note.start);
                    note.length = (end - note.start).max(1);
                })?;
            }
            A::Humanize {
                notes,
                timing,
                velocity: range,
                seed,
                ..
            } => {
                let mut state = *seed;
                for id in notes {
                    let note = next.note_mut(*id)?;
                    note.start = (note.start + spread(&mut state, *timing)).max(0);
                    note.velocity = velocity(i64::from(note.velocity) + spread(&mut state, i64::from(*range)));
                }
            }
            A::Legato { notes, gap, .. } => {
                if *gap < 0 {
                    return Err(Refused::BadAmount);
                }
                // Old Studio's editor: to the next note on the same row (`model/edit.rs:753`).
                let all = next.notes.clone();
                next.each(notes, |note| {
                    let following = all
                        .values()
                        .filter(|other| other.pitch == note.pitch && other.channel == note.channel && other.start > note.start)
                        .map(|other| other.start)
                        .min();
                    if let Some(following) = following {
                        note.length = (following - gap - note.start).max(1);
                    }
                })?;
            }
            A::SplitNote { note, at, new_id, .. } => {
                if next.notes.contains_key(new_id) {
                    return Err(Refused::NoteExists { note: *new_id });
                }
                let first = next.note_mut(*note)?;
                if !(first.start < *at && *at < first.end()) {
                    return Err(Refused::NotInsideNote { note: *note, at: *at });
                }
                let second = Note {
                    start: *at,
                    length: first.end() - at,
                    ..*first
                };
                first.length = at - first.start;
                next.notes.insert(*new_id, second);
            }
            A::JoinNotes { first, second, .. } => {
                let (a, b) = (*next.note_mut(*first)?, *next.note_mut(*second)?);
                if first == second || a.pitch != b.pitch || a.channel != b.channel || b.start < a.start {
                    return Err(Refused::CantJoinNotes {
                        first: *first,
                        second: *second,
                    });
                }
                next.note_mut(*first)?.length = b.end().max(a.end()) - a.start;
                next.notes.remove(second);
                // The second's notation goes on with the first, after its own.
                if let Some(theirs) = next.notation.remove(second) {
                    let list = next.notation.entry(*first).or_default();
                    for event in theirs {
                        if !list.contains(&event) {
                            list.push(event);
                        }
                    }
                }
                for event in next.events.values_mut() {
                    if let Body::Expression { note, .. } = &mut event.body
                        && note == second
                    {
                        *note = *first;
                    }
                }
            }
            A::AddEvents { events, .. } => {
                for new in events {
                    next.add_event(new.id, new.event.clone())?;
                }
            }
            A::RemoveEvents { events, .. } => {
                for id in events {
                    next.events.remove(id).ok_or(Refused::NoSuchEvent { event: *id })?;
                }
            }
            A::SetEvent { event, value, .. } => {
                *next.events.get_mut(event).ok_or(Refused::NoSuchEvent { event: *event })? = value.clone();
            }
            A::MoveEvents { events, ticks, .. } => {
                for id in events {
                    next.events.get_mut(id).ok_or(Refused::NoSuchEvent { event: *id })?.at += ticks;
                }
            }
            A::DrawLane {
                channel,
                lane,
                start,
                end,
                points,
                shape,
                ..
            } => {
                next.erase(*channel, *lane, *start, *end);
                for point in points {
                    if !(*start..=*end).contains(&point.at) {
                        return Err(Refused::BadAmount);
                    }
                    next.lane_point(point.id, *channel, *lane, point.at, point.value, *shape)?;
                }
            }
            A::RampLane {
                channel,
                lane,
                start,
                end,
                from,
                to,
                step,
                first,
                ..
            } => {
                if *step <= 0 || end < start {
                    return Err(Refused::BadAmount);
                }
                next.erase(*channel, *lane, *start, *end);
                let span = (end - start).max(1) as f64;
                for (n, at) in (*start..=*end).step_by(*step as usize).enumerate() {
                    let value = from + round(f64::from(to - from) * (at - start) as f64 / span) as i32;
                    next.lane_point(EventId(first.0 + n as u64), *channel, *lane, at, value, CurveShape::Linear)?;
                }
            }
            A::ScaleLane {
                channel,
                lane,
                start,
                end,
                pivot,
                factor,
                ..
            } => {
                if !factor.is_finite() {
                    return Err(Refused::BadAmount);
                }
                let (low, high) = lane_range(*lane);
                for id in next.lane_events(*channel, *lane, *start, *end) {
                    let event = next.events.get_mut(&id).expect("a lane event just found");
                    if let Body::Channel { message, .. } = &mut event.body {
                        let value = round(f64::from(*pivot) + f64::from(message.value() - pivot) * factor).clamp(low, high);
                        *message = message.with_value(value as i32).expect("clamped into the lane's range");
                    }
                }
            }
            A::EraseLane {
                channel, lane, start, end, ..
            } => next.erase(*channel, *lane, *start, *end),
            A::SetNoteSpelling { note, spelling, .. } => next.note_mut(*note)?.spelling = Some(*spelling),
            A::RespellNotes { notes, sharps, .. } => next.each(notes, |note| note.spelling = Some(Spelling::plain(note.pitch, *sharps)))?,
            A::ClearNoteSpelling { notes, .. } => next.each(notes, |note| note.spelling = None)?,
            A::SetNoteNotation { note, notation, .. } => {
                next.note_mut(*note)?;
                if notation.is_empty() {
                    next.notation.remove(note);
                } else {
                    next.notation.insert(*note, notation.clone());
                }
            }
            A::AddNoteNotation { note, notation, .. } => {
                next.note_mut(*note)?;
                next.notation.entry(*note).or_default().push(notation.clone());
            }
            A::ClearNoteNotation { notes, .. } => {
                for id in notes {
                    next.note_mut(*id)?;
                    next.notation.remove(id);
                }
            }
            A::SetContentLength { length, .. } => next.length = *length,
            A::JoinItems { .. } => {}
        }
        next.check()?;
        Ok(next)
    }
}

impl MidiItemAction {
    /// The item it edits (the first, for a join).
    pub fn item(&self) -> ItemId {
        use MidiItemAction as A;
        match self {
            A::AddNotes { id, .. }
            | A::RemoveNotes { id, .. }
            | A::SetNote { id, .. }
            | A::MoveNotes { id, .. }
            | A::CopyNotes { id, .. }
            | A::ResizeNote { id, .. }
            | A::TransposeNotes { id, .. }
            | A::TransposeNotesByInterval { id, .. }
            | A::SetVelocity { id, .. }
            | A::NudgeVelocity { id, .. }
            | A::RampVelocity { id, .. }
            | A::ScaleVelocity { id, .. }
            | A::SetNotesMuted { id, .. }
            | A::SetNotesChannel { id, .. }
            | A::RemapChannel { id, .. }
            | A::Quantize { id, .. }
            | A::Humanize { id, .. }
            | A::Legato { id, .. }
            | A::SplitNote { id, .. }
            | A::JoinNotes { id, .. }
            | A::AddEvents { id, .. }
            | A::RemoveEvents { id, .. }
            | A::SetEvent { id, .. }
            | A::MoveEvents { id, .. }
            | A::DrawLane { id, .. }
            | A::RampLane { id, .. }
            | A::ScaleLane { id, .. }
            | A::EraseLane { id, .. }
            | A::SetNoteSpelling { id, .. }
            | A::RespellNotes { id, .. }
            | A::ClearNoteSpelling { id, .. }
            | A::SetNoteNotation { id, .. }
            | A::AddNoteNotation { id, .. }
            | A::ClearNoteNotation { id, .. }
            | A::SetContentLength { id, .. } => *id,
            A::JoinItems { first, .. } => *first,
        }
    }

    /// What this comes to as actions on items, to run as one step, or why
    /// it's refused. `tempo` is the project's: a join places the second
    /// item's notes on the first's ruler through it.
    pub fn to_item_actions(&self, items: &Items, tempo: &TempoMap) -> Result<Vec<ItemAction>, MidiItemError> {
        let midi = |id: ItemId| -> Result<(&item::Item, MidiItem), Refused> {
            let item = items.get(id).ok_or(Refused::NoSuchItem { id })?;
            Ok((item, MidiItem::of(item).ok_or(Refused::NotMidi { id })?))
        };
        if let MidiItemAction::JoinItems { first, second } = *self {
            let ((a, content), (b, theirs)) = (midi(first)?, midi(second)?);
            let joinable = first != second && a.track == b.track && b.position >= a.position;
            if !joinable || a.ruler == Ruler::Time || b.ruler == Ruler::Time {
                return Err(Refused::CantJoinItems { first, second });
            }
            let joined = join(&content, a, &theirs, b, tempo)?;
            return Ok(vec![
                ItemAction::SetItemData {
                    id: first,
                    data: joined.write_into(&a.data),
                },
                ItemAction::RemoveItem { id: second },
                ItemAction::TrimItem {
                    id: first,
                    start: a.position,
                    end: b.end().max(a.end()),
                },
            ]);
        }
        let id = self.item();
        let (item, content) = midi(id)?;
        Ok(vec![ItemAction::SetItemData {
            id,
            data: content.apply(self)?.write_into(&item.data),
        }])
    }
}

/// The first item's content with the second's notes and events added, each
/// at the tick of the first's content where it plays now. Their ids are
/// kept where free and counted up from where not.
fn join(content: &MidiItem, a: &item::Item, theirs: &MidiItem, b: &item::Item, tempo: &TempoMap) -> Result<MidiItem, Refused> {
    let (from, to) = (b.placed(Timebase::Time), a.placed(Timebase::Time));
    let quarter = TICKS_PER_QUARTER as f64;
    let onto = |tick: i64| -> i64 {
        let at = from
            .time_of_content_beats(tempo, Beats(tick as f64 / quarter))
            .expect("a MIDI item's ruler has beats");
        round(to.content_beats_at(tempo, at).expect("a MIDI item's ruler has beats").0 * quarter)
    };
    let fresh = |taken: &mut BTreeSet<u64>, mut n: u64| {
        while !taken.insert(n) {
            n += 1;
        }
        n
    };
    let mut joined = content.clone();
    let mut taken: BTreeSet<u64> = joined.notes.keys().map(|id| id.0).collect();
    let mut renamed = alloc::collections::BTreeMap::new();
    for (id, note) in &theirs.notes {
        let new = NoteId(fresh(&mut taken, id.0));
        renamed.insert(*id, new);
        let start = onto(note.start);
        let length = (onto(note.end()) - start).max(1);
        joined.notes.insert(new, Note { start, length, ..*note });
    }
    let mut taken: BTreeSet<u64> = joined.events.keys().map(|id| id.0).collect();
    for (id, event) in &theirs.events {
        let mut event = Event {
            at: onto(event.at),
            ..event.clone()
        };
        if let Body::Expression { note, .. } = &mut event.body {
            *note = renamed[note];
        }
        joined.events.insert(EventId(fresh(&mut taken, id.0)), event);
    }
    for (id, list) in &theirs.notation {
        joined.notation.insert(renamed[id], list.clone());
    }
    joined.length = 0;
    joined.check()?;
    Ok(joined)
}

/// The JSON Schema of [`MidiItemAction`], for the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(MidiItemAction)
}
