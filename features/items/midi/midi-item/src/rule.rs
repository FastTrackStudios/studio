//! The MIDI editor's edits, and the rule for each.

use alloc::{boxed::Box, collections::BTreeSet, vec, vec::Vec};

use item::{ItemAction, ItemId, Items};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tempo_map::TempoMap;
use time::Beats;
use timebase::{Ruler, Timebase};

use spelling::{Interval, Spelling};

use super::written::{Mark, VOICES};
use super::{Body, CurveShape, Dimension, Event, EventId, Lane, MidiItem, Notation, Note, NoteId, TICKS_PER_QUARTER};
use crate::filter::Target;
use crate::together;
use crate::tools::{self, Axis, BadScale, Direction, Grid, Groove, QuantizeWhat, Scale, StrumShape, Toward};

/// The most points one [`MidiItemAction::RampLane`] writes: a point a tick
/// for a hundred quarter notes and more. A longer ramp takes a bigger step.
pub const MOST_RAMP_POINTS: i64 = 100_000;

/// Where a note goes, by its id: a pitch, and a channel when that changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NotePitch {
    pub note: NoteId,
    pub pitch: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<u8>,
}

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

/// One point a note's expression is drawn through.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ExpressionPoint {
    pub id: EventId,
    pub at: i64,
    pub value: f64,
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
    RemoveNotes { id: ItemId, notes: Target },
    /// Replace one note's fields: place, pitch, velocity, channel, mute, release.
    SetNote { id: ItemId, note: NoteId, value: Note },
    /// Move notes by `ticks` and `semitones` together; a spelt note is
    /// respelt by the interval `semitones` is read as (the `spelling`
    /// crate's `Interval::for_semitones`).
    MoveNotes {
        id: ItemId,
        notes: Target,
        ticks: i64,
        semitones: i32,
    },
    /// Copy notes `ticks` later and `semitones` higher, as new notes with
    /// ids counting up from `first` in the order `notes` names them: the
    /// copies keep everything (velocity, channel, spelling moved by the
    /// interval, notation). The editor's alt-drag and duplicate: one edit,
    /// where adding copies would lose their notation.
    CopyNotes {
        id: ItemId,
        notes: Target,
        ticks: i64,
        semitones: i32,
        first: NoteId,
    },
    /// Move one note's edges: it starts at `start` and lasts `length` ticks.
    ResizeNote { id: ItemId, note: NoteId, start: i64, length: i64 },
    /// Transpose notes by `semitones`; refused if one would leave 0 to 127.
    /// A spelt note is respelt by the interval `semitones` is read as: up
    /// four is a major third, so Db becomes F and C# becomes E#.
    TransposeNotes { id: ItemId, notes: Target, semitones: i32 },
    /// Put notes on the rows of a layout (a map of named notes, a scale's
    /// rows): `notes` each to a pitch of its own and `ticks` later (with
    /// `copies`, copies of them, their ids counting up from it), `new`
    /// ones added, and the controller events that say which row it is where
    /// one pitch is several: `remove_events` gone, then `add_events` put
    /// in. A note whose pitch changes loses its spelling.
    PlaceNotes {
        id: ItemId,
        #[serde(default)]
        notes: Vec<NotePitch>,
        #[serde(default)]
        ticks: i64,
        #[serde(default)]
        copies: Option<NoteId>,
        #[serde(default)]
        new: Vec<NewNote>,
        #[serde(default)]
        remove_events: Vec<EventId>,
        #[serde(default)]
        add_events: Vec<NewEvent>,
    },
    /// Transpose notes by an interval named exactly (`steps` letters and
    /// `semitones`: a diminished fourth is 3 and 4), spelt notes respelt by it.
    TransposeNotesByInterval { id: ItemId, notes: Target, interval: Interval },
    /// Set notes' velocity, 1 to 127.
    SetVelocity { id: ItemId, notes: Target, velocity: u8 },
    /// Add `by` to notes' velocity, kept inside 1 to 127.
    NudgeVelocity { id: ItemId, notes: Target, by: i32 },
    /// Ramp notes' velocity, in time order, from `from` to `to` (velocity ramp up or down).
    RampVelocity { id: ItemId, notes: Target, from: u8, to: u8 },
    /// Scale notes' velocity about `pivot` by `factor` (compress below 1, expand above), kept inside 1 to 127.
    ScaleVelocity { id: ItemId, notes: Target, pivot: u8, factor: f64 },
    /// Mute or unmute notes.
    SetNotesMuted { id: ItemId, notes: Target, muted: bool },
    /// Put notes on a channel, 0 to 15.
    SetNotesChannel { id: ItemId, notes: Target, channel: u8 },
    /// Move every note and channel message on channel `from` to channel `to`.
    RemapChannel { id: ItemId, from: u8, to: u8 },
    /// Pull notes' starts (and ends, with `ends`) towards a grid of `grid` ticks from `offset`, by `strength` (0 to 1).
    Quantize {
        id: ItemId,
        notes: Target,
        grid: i64,
        #[serde(default)]
        offset: i64,
        strength: f64,
        #[serde(default)]
        ends: bool,
    },
    /// Move notes' starts by up to ±`timing` ticks and their velocity by up to ±`velocity`; one `seed` always gives one result.
    Humanize {
        id: ItemId,
        notes: Target,
        timing: i64,
        velocity: u8,
        seed: u64,
    },
    /// Lengthen each note to the next note on its pitch and channel, less `gap` ticks.
    Legato { id: ItemId, notes: Target, gap: i64 },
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
    /// Move events by `ticks`, and their values by `by` (in what they
    /// hold: a controller's steps, an expression's units); sysex, text and
    /// the like have none.
    MoveEvents {
        id: ItemId,
        events: Vec<EventId>,
        ticks: i64,
        #[serde(default)]
        by: f64,
    },
    /// Draw one dimension of a note's own expression: its events from
    /// `start` to `end` are replaced by `points`, each held to the next.
    DrawExpression {
        id: ItemId,
        note: NoteId,
        dimension: Dimension,
        start: i64,
        end: i64,
        points: Vec<ExpressionPoint>,
    },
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
    RampLane {
        id: ItemId,
        channel: u8,
        lane: Lane,
        start: i64,
        end: i64,
        from: i32,
        to: i32,
        step: i64,
        first: EventId,
    },
    /// Scale a lane's values on `channel` from `start` to `end` about `pivot` by `factor`, kept inside its range.
    ScaleLane {
        id: ItemId,
        channel: u8,
        lane: Lane,
        start: i64,
        end: i64,
        pivot: i32,
        factor: f64,
    },
    /// Erase a lane's events on `channel` from `start` to `end`.
    EraseLane {
        id: ItemId,
        channel: u8,
        lane: Lane,
        start: i64,
        end: i64,
    },
    /// Say how a note is written (C# or Db): the spelling must name its pitch.
    SetNoteSpelling { id: ItemId, note: NoteId, spelling: Spelling },
    /// Write these notes with sharps (`sharps`) or with flats: a black key
    /// as C# or Db, a white key as its natural. A person's choice, kept
    /// like one set note by note.
    RespellNotes { id: ItemId, notes: Target, sharps: bool },
    /// Let the `spelling` rule write these notes again.
    ClearNoteSpelling { id: ItemId, notes: Target },
    /// Replace a note's notation events (articulations, ornaments, dynamics,
    /// text, fingering, custom); an empty list clears them.
    SetNoteNotation { id: ItemId, note: NoteId, notation: Vec<Notation> },
    /// Add one notation event to a note, after its others.
    AddNoteNotation { id: ItemId, note: NoteId, notation: Notation },
    /// Clear these notes' notation events.
    ClearNoteNotation { id: ItemId, notes: Target },
    /// Set how long the content is, in ticks (0: as long as its last event).
    SetContentLength { id: ItemId, length: i64 },
    /// Join two MIDI items on one track into the first: it lasts to the second's end and takes its notes and events; the second goes.
    JoinItems { first: ItemId, second: ItemId },
    // ── the editing tools (#835) ─────────────────────────────────────────
    /// Quantise to a grid with swing: starts (and ends, or lengths to
    /// whole divisions) pulled toward it by `strength` (0 to 1; half twice
    /// is three quarters once: iterative quantise is a strength), only
    /// those within `within` ticks of a point (0: any) and not those
    /// within `leave` (0: none). Undo, not an action, unquantises.
    QuantizeTo {
        id: ItemId,
        notes: Target,
        grid: Grid,
        strength: f64,
        #[serde(default)]
        what: QuantizeWhat,
        #[serde(default)]
        within: i64,
        #[serde(default)]
        leave: i64,
    },
    /// Quantise to a groove: starts toward its nearest step by `timing`,
    /// velocity and length scaled as the step says by `velocity` and
    /// `length` (each 0 to 1).
    QuantizeToGroove {
        id: ItemId,
        notes: Target,
        groove: Groove,
        timing: f64,
        velocity: f64,
        length: f64,
    },
    /// Time-stretch notes about tick `anchor` by `factor` (above 0): starts and ends both.
    StretchNotes {
        id: ItemId,
        notes: Target,
        anchor: i64,
        factor: f64,
    },
    /// Give notes one length, ticks.
    SetNoteLength { id: ItemId, notes: Target, length: i64 },
    /// Add `by` ticks to notes' lengths; shortened, none goes under `least`
    /// (a shorter one stays as it is).
    NudgeNoteLength { id: ItemId, notes: Target, by: i64, least: i64 },
    /// Scale notes' lengths by `factor` (above 0), starts kept.
    ScaleNoteLength { id: ItemId, notes: Target, factor: f64 },
    /// End each note where the next note on its pitch and channel starts, if it overlaps it.
    TrimOverlaps { id: ItemId, notes: Target },
    /// Round notes' lengths to whole `grid`s (at least one).
    FixLengthsToGrid { id: ItemId, notes: Target, grid: i64 },
    /// Strum the chords among the notes (notes starting on one tick): each
    /// chord's starts spread by the shape, ends kept; `seed` for its jitter.
    StrumChords {
        id: ItemId,
        notes: Target,
        shape: StrumShape,
        seed: u64,
    },
    /// Mirror the notes' pitches about an axis (a pitch, or a scale's
    /// degrees). Twice is the identity.
    InvertNotes { id: ItemId, notes: Target, axis: Axis },
    /// Play the pitches back to front, rhythm kept.
    ReversePitches { id: ItemId, notes: Target },
    /// Play the notes back to front in time, within the span they fill,
    /// pitches kept. Twice is the identity.
    RetrogradeNotes { id: ItemId, notes: Target },
    /// Transpose by `steps` of a scale: a note off it keeps its distance
    /// above the degree below it. A spelt note in a seven-note scale is
    /// written on its degree's letter.
    TransposeInKey {
        id: ItemId,
        notes: Target,
        scale: Scale,
        steps: i32,
    },
    /// Move each note off the scale onto it, `toward` up, down or the nearer.
    SnapToScale {
        id: ItemId,
        notes: Target,
        scale: Scale,
        toward: Toward,
    },
    /// Stack a chord on each note, in the scale: a note `degrees` above it
    /// for each (2 and 4 a triad), with ids counting up from `first`.
    AddChordTones {
        id: ItemId,
        notes: Target,
        scale: Scale,
        degrees: Vec<i32>,
        first: NoteId,
    },
    /// Invert each chord among the notes: its lowest note an octave up
    /// (`up`), or its highest an octave down.
    InvertChords { id: ItemId, notes: Target, up: bool },
    /// Drop a voicing: in each chord of `drop` notes or more, the `drop`th
    /// highest goes an octave down (drop 2, drop 3).
    SpreadVoicing { id: ItemId, notes: Target, drop: u8 },
    /// Keep notes' velocity inside `low` to `high`.
    LimitVelocity { id: ItemId, notes: Target, low: u8, high: u8 },
    /// Ramp notes' velocity in time order from `from` to `to` along a curve.
    CurveVelocity {
        id: ItemId,
        notes: Target,
        from: u8,
        to: u8,
        shape: CurveShape,
    },
    /// Add `amount` to the velocity of notes starting on every `every`th
    /// point of the grid (the first, the fifth, …), kept inside 1 to 127.
    AccentGrid {
        id: ItemId,
        notes: Target,
        grid: Grid,
        every: u32,
        amount: i32,
    },
    /// Cut notes at each tick of `at` inside them; new parts get ids
    /// counting up from `first`, and no notation (the attack keeps it).
    SplitNotesAt {
        id: ItemId,
        notes: Target,
        at: Vec<i64>,
        first: NoteId,
    },
    /// Cut notes at every grid point inside them.
    SplitNotesAtGrid {
        id: ItemId,
        notes: Target,
        grid: Grid,
        first: NoteId,
    },
    /// Join notes on one pitch and channel that follow each other with at
    /// most `max_gap` ticks between (overlapping ones too) into the first.
    GlueNotes { id: ItemId, notes: Target, max_gap: i64 },
    /// Remove notes on the pitch and channel of an earlier one starting
    /// within `tolerance` ticks of it (de-flam, doubled notes).
    RemoveDuplicateNotes { id: ItemId, notes: Target, tolerance: i64 },
    /// Put notes that were moved to the grid as they were recorded back
    /// where they were played ([`MidiItem::played`]); those of `notes`
    /// that weren't are left as they are.
    RestorePlayed { id: ItemId, notes: Target },
    /// Let go of when notes were played: where they are now is where they
    /// stay ([`MidiItemAction::RestorePlayed`] has nothing to go back to).
    ForgetPlayed { id: ItemId, notes: Target },
    /// Put notes in one of a staff's voices, 1 to 4: how they're written,
    /// never how they sound.
    SetNotesVoice { id: ItemId, notes: Target, voice: u8 },
    /// Put notes on a grand staff's upper (1) or lower (2) staff; none: by
    /// their pitch.
    SetNotesStaff {
        id: ItemId,
        notes: Target,
        #[serde(default)]
        staff: Option<u8>,
    },
    /// Write notes at a length and place other than what's played, ticks:
    /// `length` long (none: as played), `later` than they're played (less
    /// than 0: before). They sound as they did.
    SetNotesWritten {
        id: ItemId,
        notes: Target,
        #[serde(default)]
        length: Option<i64>,
        #[serde(default)]
        later: i64,
    },
    /// Put an articulation or a dynamic on notes, or take it off; with no
    /// `on`, off when all of them have it.
    MarkNotes {
        id: ItemId,
        notes: Target,
        mark: Mark,
        #[serde(default)]
        on: Option<bool>,
    },
    /// The logical editor's "do" (#836): `steps` run in order on the notes
    /// `target` names (resolved once, before the first; a note a step
    /// removed is left out of the steps after), as one edit and one undo
    /// step. Each step's own `id` and `notes` are replaced by these. The
    /// first step refused refuses the whole; a transform or a join can't
    /// be a step.
    Transform {
        id: ItemId,
        target: Target,
        steps: Vec<MidiItemAction>,
    },
    /// One edit made over several MIDI items as if they were one, and one
    /// undo step: `edit` sees `first`'s content and the notes sounding in
    /// `others`, each at the tick of `first` where it plays (all of them as
    /// many whole notes later as it takes for none to be before 0; see
    /// [`crate::together`] for the ids the others' notes go by). A note it
    /// draws is `first`'s; one it makes from another is that one's item's.
    /// With `extend`, an item whose notes now end after it lasts until they
    /// do. A join, a move to another item or another of these can't be
    /// `edit`.
    EditItems {
        first: ItemId,
        #[serde(default)]
        others: Vec<ItemId>,
        edit: Box<MidiItemAction>,
        #[serde(default)]
        extend: bool,
    },
    /// Notes moved to another MIDI item, playing when they did: `first` is
    /// the id the first has there, the rest counting up from it. With
    /// `copy`, they stay here too.
    MoveNotesToItem {
        id: ItemId,
        notes: Target,
        to: ItemId,
        first: NoteId,
        #[serde(default)]
        copy: bool,
    },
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
    #[error("a scale needs at least one step")]
    EmptyScale,
    #[error("a groove needs at least one step")]
    EmptyGroove,
    #[error("pitch {pitch} isn't in the scale")]
    OffScale { pitch: u8 },
    #[error("a transform needs at least one step")]
    EmptyTransform,
    #[error("item {} is measured in seconds, not beats", id.0)]
    NoBeats { id: ItemId },
    #[error("that can't be done between these items")]
    NotTogether,
    #[error("none of these notes was moved to the grid as it was recorded")]
    NothingPlayed,
    #[error("a staff has voices 1 to 4")]
    NoSuchVoice,
    #[error("a grand staff has staves 1 and 2")]
    NoSuchStaff,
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
    u8::try_from(i32::from(pitch) + semitones)
        .ok()
        .filter(|pitch| *pitch <= 127)
        .unwrap_or(128)
}

/// The lowest and highest value a lane holds.
fn lane_range(lane: Lane) -> (i64, i64) {
    match lane {
        Lane::PitchBend => (-8192, 8191),
        Lane::Controller(_) | Lane::Program | Lane::ChannelPressure | Lane::PolyPressure(_) => (0, 127),
    }
}

/// A scale as the rule allows.
fn check_scale(scale: &Scale) -> Result<(), Refused> {
    scale.check().map_err(|bad| match bad {
        BadScale::Empty => Refused::EmptyScale,
        BadScale::Malformed => Refused::BadAmount,
    })
}

/// A pitch from a tool's arithmetic: out of range comes out as 128, which
/// the note check refuses (the whole edit, never clamped).
fn pitch(value: i32) -> u8 {
    u8::try_from(value).ok().filter(|p| *p <= 127).unwrap_or(128)
}

impl MidiItem {
    /// The notes `ids` names, each checked to be here.
    fn named(&self, ids: &[NoteId]) -> Result<Vec<(NoteId, Note)>, Refused> {
        ids.iter()
            .map(|id| self.notes.get(id).map(|note| (*id, *note)).ok_or(Refused::NoSuchNote { note: *id }))
            .collect()
    }

    /// The chords among `ids`: notes starting on one tick, lowest first,
    /// chords in time order.
    fn chords(&self, ids: &[NoteId]) -> Result<Vec<Vec<(NoteId, Note)>>, Refused> {
        let mut notes = self.named(ids)?;
        notes.sort_by_key(|(id, note)| (note.start, note.pitch, *id));
        let mut out: Vec<Vec<(NoteId, Note)>> = Vec::new();
        for (id, note) in notes {
            match out.last_mut() {
                Some(chord) if chord[0].1.start == note.start => chord.push((id, note)),
                _ => out.push(vec![(id, note)]),
            }
        }
        Ok(out)
    }

    /// A note moved to `to`, a spelt one respelt: by `spelt` when it says,
    /// else by the interval its semitones are read as.
    fn repitch(&mut self, id: NoteId, to: u8, spelt: Option<Spelling>) -> Result<(), Refused> {
        let note = self.note_mut(id)?;
        let by = i32::from(to) - i32::from(note.pitch);
        note.spelling = match note.spelling {
            Some(_) if to > 127 => None,
            Some(_) if spelt.is_some() => spelt,
            other => respelt(other, tools::by_semitones(by)),
        };
        note.pitch = to;
        Ok(())
    }

    /// Remove a note, its expression and its notation.
    fn remove_note(&mut self, id: NoteId) -> Result<(), Refused> {
        self.notes.remove(&id).ok_or(Refused::NoSuchNote { note: id })?;
        self.events
            .retain(|_, event| !matches!(&event.body, Body::Expression { note, .. } if *note == id));
        self.notation.remove(&id);
        Ok(())
    }

    /// `second` joined into `first`: `first` lasts to the later end, takes
    /// its notation (after its own) and its expression.
    fn join_into(&mut self, first: NoteId, second: NoteId) -> Result<(), Refused> {
        let (a, b) = (*self.note_mut(first)?, *self.note_mut(second)?);
        self.note_mut(first)?.length = b.end().max(a.end()) - a.start;
        self.notes.remove(&second);
        if let Some(theirs) = self.notation.remove(&second) {
            let list = self.notation.entry(first).or_default();
            for event in theirs {
                if !list.contains(&event) {
                    list.push(event);
                }
            }
        }
        for event in self.events.values_mut() {
            if let Body::Expression { note, .. } = &mut event.body
                && *note == second
            {
                *note = first;
            }
        }
        Ok(())
    }

    /// Cut `id` at each of `at` strictly inside it, new parts numbered
    /// from `next` up; returns the next free number.
    fn split_at(&mut self, id: NoteId, at: &[i64], mut next: u64) -> Result<u64, Refused> {
        let note = *self.note_mut(id)?;
        let mut cuts: Vec<i64> = at.iter().copied().filter(|t| note.start < *t && *t < note.end()).collect();
        cuts.sort_unstable();
        cuts.dedup();
        let mut ends = cuts.clone();
        ends.push(note.end());
        self.note_mut(id)?.length = ends[0] - note.start;
        for (from, to) in cuts.iter().zip(ends.iter().skip(1)) {
            let new = NoteId(next);
            if self.notes.contains_key(&new) {
                return Err(Refused::NoteExists { note: new });
            }
            self.notes.insert(
                new,
                Note {
                    start: *from,
                    length: to - from,
                    ..note
                },
            );
            next += 1;
        }
        Ok(next)
    }

    /// Those of `notes` that say when they were played, and by how much.
    fn marked(&self, notes: &[NoteId]) -> Result<Vec<(NoteId, (i64, i64))>, Refused> {
        let marked: Vec<_> = notes.iter().filter_map(|id| Some((*id, self.played(*id)?))).collect();
        if marked.is_empty() {
            Err(Refused::NothingPlayed)
        } else {
            Ok(marked)
        }
    }

    /// Every note that says when it was played says the same time as in
    /// `was`, wherever its start and end have gone since.
    fn keep_played(&mut self, was: &MidiItem) {
        let marked: Vec<_> = self.notation.keys().filter_map(|id| Some((*id, self.played(*id)?))).collect();
        for (id, (start, end)) in marked {
            if let (Some(before), Some(now)) = (was.notes.get(&id), self.notes.get(&id)) {
                let moved = (start + before.start - now.start, end + before.end() - now.end());
                self.mark_played(id, Some(moved));
            }
        }
    }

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

    /// The content after `action`, or why it's refused. An edit of
    /// more than one item (a join, `EditItems`, `MoveNotesToItem`) is
    /// [`MidiItemAction::to_item_actions`]'s alone; here it changes nothing.
    pub fn apply(&self, action: &MidiItemAction) -> Result<MidiItem, MidiItemError> {
        use MidiItemAction as A;
        // A filter whose grid or scale isn't one is refused before anything.
        let target = match action {
            A::Transform { target, .. } => Some(target),
            other => other.notes(),
        };
        if let Some(Target::Where { filter }) = target
            && !filter.is_valid()
        {
            return Err(Refused::BadAmount);
        }
        // Someone took a note of it away meanwhile: the rest of them.
        let still = self.still(action);
        let action = still.as_ref().unwrap_or(action);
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
                for id in &self.resolve(notes) {
                    next.remove_note(*id)?;
                }
            }
            A::SetNote { note, value, .. } => *next.note_mut(*note)? = *value,
            A::MoveNotes {
                notes, ticks, semitones, ..
            } => next.each(&self.resolve(notes), |note| {
                note.start += ticks;
                note.pitch = shifted(note.pitch, *semitones);
                note.spelling = respelt(note.spelling, Interval::for_semitones(*semitones));
            })?,
            A::CopyNotes {
                notes,
                ticks,
                semitones,
                first,
                ..
            } => {
                let interval = Interval::for_semitones(*semitones);
                for (n, from) in self.resolve(notes).iter().enumerate() {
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
            A::TransposeNotes { notes, semitones, .. } => next.each(&self.resolve(notes), |note| {
                note.pitch = shifted(note.pitch, *semitones);
                note.spelling = respelt(note.spelling, Interval::for_semitones(*semitones));
            })?,
            A::PlaceNotes {
                notes,
                ticks,
                copies,
                new,
                remove_events,
                add_events,
                ..
            } => {
                for (n, to) in notes.iter().enumerate() {
                    let mut note = *next.note_mut(to.note)?;
                    note.start += ticks;
                    note.channel = to.channel.unwrap_or(note.channel);
                    if note.pitch != to.pitch {
                        (note.pitch, note.spelling) = (to.pitch, None);
                    }
                    check_note(&note)?;
                    let Some(first) = copies else {
                        next.notes.insert(to.note, note);
                        continue;
                    };
                    let id = NoteId(first.0 + n as u64);
                    if next.notes.contains_key(&id) {
                        return Err(Refused::NoteExists { note: id });
                    }
                    next.notes.insert(id, note);
                    if let Some(list) = next.notation.get(&to.note).cloned() {
                        next.notation.insert(id, list);
                    }
                }
                for made in new {
                    if next.notes.contains_key(&made.id) {
                        return Err(Refused::NoteExists { note: made.id });
                    }
                    check_note(&made.note)?;
                    next.notes.insert(made.id, made.note);
                }
                for id in remove_events {
                    next.events.remove(id).ok_or(Refused::NoSuchEvent { event: *id })?;
                }
                for event in add_events {
                    next.add_event(event.id, event.event.clone())?;
                }
            }
            A::TransposeNotesByInterval { notes, interval, .. } => next.each(&self.resolve(notes), |note| {
                note.pitch = shifted(note.pitch, interval.semitones);
                note.spelling = respelt(note.spelling, *interval);
            })?,
            A::SetVelocity { notes, velocity, .. } => next.each(&self.resolve(notes), |note| note.velocity = *velocity)?,
            A::NudgeVelocity { notes, by, .. } => {
                next.each(&self.resolve(notes), |note| {
                    note.velocity = velocity(i64::from(note.velocity) + i64::from(*by))
                })?;
            }
            A::RampVelocity { notes, from, to, .. } => {
                let mut order: Vec<(i64, NoteId)> = Vec::new();
                for id in &self.resolve(notes) {
                    order.push((next.note_mut(*id)?.start, *id));
                }
                order.sort();
                let (first, last) = (order.first().map_or(0, |n| n.0), order.last().map_or(0, |n| n.0));
                for (start, id) in order {
                    let along = if last > first {
                        (start - first) as f64 / (last - first) as f64
                    } else {
                        0.0
                    };
                    let ramped = round(f64::from(*from) + (f64::from(*to) - f64::from(*from)) * along);
                    next.note_mut(id)?.velocity = ramped as u8;
                }
            }
            A::ScaleVelocity { notes, pivot, factor, .. } => {
                if !(factor.is_finite() && *factor >= 0.0) {
                    return Err(Refused::BadAmount);
                }
                let pivot = f64::from(*pivot);
                next.each(&self.resolve(notes), |note| {
                    note.velocity = velocity(round(pivot + (f64::from(note.velocity) - pivot) * factor))
                })?;
            }
            A::SetNotesMuted { notes, muted, .. } => next.each(&self.resolve(notes), |note| note.muted = *muted)?,
            A::SetNotesChannel { notes, channel, .. } => next.each(&self.resolve(notes), |note| note.channel = *channel)?,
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
                next.each(&self.resolve(notes), |note| {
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
                for id in &self.resolve(notes) {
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
                next.each(&self.resolve(notes), |note| {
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
                // The second's notation goes on with the first, after its own.
                next.join_into(*first, *second)?;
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
            A::MoveEvents { events, ticks, by, .. } => {
                if !by.is_finite() {
                    return Err(Refused::BadAmount);
                }
                for id in events {
                    let event = next.events.get_mut(id).ok_or(Refused::NoSuchEvent { event: *id })?;
                    event.at += ticks;
                    match &mut event.body {
                        Body::Channel { message, .. } => {
                            let value = message.value().saturating_add(round(*by) as i32);
                            *message = message.with_value(value).ok_or(Refused::ValueOutOfRange { value })?;
                        }
                        Body::Expression { value, .. } => *value += by,
                        Body::Sysex { .. } | Body::Text { .. } | Body::Key { .. } | Body::Notation { .. } => {}
                    }
                }
            }
            A::DrawExpression {
                note,
                dimension,
                start,
                end,
                points,
                ..
            } => {
                if !next.notes.contains_key(note) {
                    return Err(Refused::NoSuchNote { note: *note });
                }
                next.events.retain(|_, event| {
                    !((*start..=*end).contains(&event.at)
                        && matches!(event.body, Body::Expression { note: of, dimension: what, .. } if (of, what) == (*note, *dimension)))
                });
                for point in points {
                    if !(*start..=*end).contains(&point.at) {
                        return Err(Refused::BadAmount);
                    }
                    let body = Body::Expression {
                        note: *note,
                        dimension: *dimension,
                        value: point.value,
                    };
                    next.add_event(point.id, Event { at: point.at, body })?;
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
                let every = usize::try_from(*step).ok().filter(|every| *every > 0).ok_or(Refused::BadAmount)?;
                let length = end.checked_sub(*start).filter(|length| *length >= 0).ok_or(Refused::BadAmount)?;
                if length / step > MOST_RAMP_POINTS {
                    return Err(Refused::BadAmount);
                }
                next.erase(*channel, *lane, *start, *end);
                let rise = f64::from(*to) - f64::from(*from);
                for (n, at) in (*start..=*end).step_by(every).enumerate() {
                    let value = i64::from(*from) + round(rise * (at - start) as f64 / length.max(1) as f64);
                    let id = first.0.checked_add(n as u64).ok_or(Refused::BadAmount)?;
                    next.lane_point(EventId(id), *channel, *lane, at, value as i32, CurveShape::Linear)?;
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
            A::RespellNotes { notes, sharps, .. } => next.each(&self.resolve(notes), |note| {
                note.spelling = Some(Spelling::plain(note.pitch, *sharps))
            })?,
            A::ClearNoteSpelling { notes, .. } => next.each(&self.resolve(notes), |note| note.spelling = None)?,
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
                for id in &self.resolve(notes) {
                    next.note_mut(*id)?;
                    next.notation.remove(id);
                }
            }
            A::SetContentLength { length, .. } => next.length = *length,
            A::JoinItems { .. } | A::EditItems { .. } | A::MoveNotesToItem { .. } => {}
            A::Transform { target, steps, .. } => {
                if steps.is_empty() {
                    return Err(Refused::EmptyTransform);
                }
                let mut ids = self.resolve(target);
                for step in steps {
                    if matches!(
                        step,
                        A::Transform { .. } | A::JoinItems { .. } | A::EditItems { .. } | A::MoveNotesToItem { .. }
                    ) {
                        return Err(Refused::BadAmount);
                    }
                    // A note set on its own needs no copy of the content: a
                    // step for each of a thousand notes is one frame's work.
                    if let A::SetNote { note, value, .. } = step {
                        *next.note_mut(*note)? = *value;
                        continue;
                    }
                    ids.retain(|id| next.notes.contains_key(id));
                    let mut step = step.clone();
                    step.set_item(action.item());
                    if let Some(notes) = step.notes_mut() {
                        *notes = Target::Notes(ids.clone());
                    }
                    next = next.apply(&step)?;
                }
            }
            A::QuantizeTo {
                notes,
                grid,
                strength,
                what,
                within,
                leave,
                ..
            } => {
                if !grid.is_valid() || !(0.0..=1.0).contains(strength) || (what.ends && what.lengths) || *within < 0 || *leave < 0 {
                    return Err(Refused::BadAmount);
                }
                next.each(&self.resolve(notes), |note| {
                    (note.start, note.length, _) =
                        tools::quantized((note.start, note.length, note.velocity), grid, *what, *strength, (*within, *leave));
                })?;
            }
            A::QuantizeToGroove {
                notes,
                groove,
                timing,
                velocity,
                length,
                ..
            } => {
                if groove.steps.is_empty() {
                    return Err(Refused::EmptyGroove);
                }
                let strengths = [*timing, *velocity, *length];
                if !groove.is_valid() || strengths.iter().any(|s| !(0.0..=1.0).contains(s)) {
                    return Err(Refused::BadAmount);
                }
                next.each(&self.resolve(notes), |note| {
                    (note.start, note.length, note.velocity) =
                        tools::grooved((note.start, note.length, note.velocity), groove, (*timing, *velocity, *length));
                })?;
            }
            A::StretchNotes { notes, anchor, factor, .. } => {
                if !(factor.is_finite() && *factor > 0.0) {
                    return Err(Refused::BadAmount);
                }
                let at = |t: i64| anchor + round((t - anchor) as f64 * factor);
                next.each(&self.resolve(notes), |note| {
                    let end = at(note.end());
                    note.start = at(note.start);
                    note.length = (end - note.start).max(1);
                })?;
            }
            A::SetNoteLength { notes, length, .. } => next.each(&self.resolve(notes), |note| note.length = *length)?,
            A::NudgeNoteLength { notes, by, least, .. } => {
                if *least < 1 {
                    return Err(Refused::BadAmount);
                }
                next.each(&self.resolve(notes), |note| {
                    note.length = note.length.saturating_add(*by).max((*least).min(note.length));
                })?;
            }
            A::ScaleNoteLength { notes, factor, .. } => {
                if !(factor.is_finite() && *factor > 0.0) {
                    return Err(Refused::BadAmount);
                }
                next.each(&self.resolve(notes), |note| note.length = round(note.length as f64 * factor).max(1))?;
            }
            A::TrimOverlaps { notes, .. } => {
                let all = next.notes.clone();
                next.each(&self.resolve(notes), |note| {
                    let following = all
                        .values()
                        .filter(|other| other.pitch == note.pitch && other.channel == note.channel && other.start > note.start)
                        .map(|other| other.start)
                        .min();
                    if let Some(following) = following.filter(|f| *f < note.end()) {
                        note.length = following - note.start;
                    }
                })?;
            }
            A::FixLengthsToGrid { notes, grid, .. } => {
                if *grid < 1 {
                    return Err(Refused::BadAmount);
                }
                next.each(&self.resolve(notes), |note| {
                    note.length = round(note.length as f64 / *grid as f64).max(1) * grid
                })?;
            }
            A::StrumChords { notes, shape, seed, .. } => {
                if !shape.is_valid() {
                    return Err(Refused::BadAmount);
                }
                let mut state = *seed;
                for (n, chord) in next.chords(&self.resolve(notes))?.into_iter().enumerate() {
                    let upward = match shape.direction {
                        Direction::Up => true,
                        Direction::Down => false,
                        Direction::Alternate => n % 2 == 0,
                    };
                    let count = chord.len();
                    let ordered: Vec<(NoteId, Note)> = if upward { chord } else { chord.into_iter().rev().collect() };
                    for (k, (id, original)) in ordered.into_iter().enumerate() {
                        let start = original.start + shape.offset(k, count) + spread(&mut state, shape.jitter);
                        let tilt = if count > 1 {
                            round(f64::from(shape.velocity_tilt) * k as f64 / (count - 1) as f64)
                        } else {
                            0
                        };
                        let note = next.note_mut(id)?;
                        note.start = start.max(0);
                        note.length = (original.end() - note.start).max(1);
                        note.velocity = velocity(i64::from(original.velocity) + tilt);
                    }
                }
            }
            A::InvertNotes { notes, axis, .. } => {
                for (id, note) in next.named(&self.resolve(notes))? {
                    let p = i32::from(note.pitch);
                    let (to, spelt) = match axis {
                        Axis::Pitch { pitch: about } => (2 * i32::from(*about) - p, None),
                        Axis::Degree { scale, pitch: about } => {
                            check_scale(scale)?;
                            let (centre, off) = scale.below(i32::from(*about));
                            if off != 0 {
                                return Err(Refused::OffScale { pitch: *about });
                            }
                            match scale.below(p) {
                                (degree, 0) => {
                                    let mirrored = 2 * centre - degree;
                                    (scale.pitch_of(mirrored), scale.spelling_of(mirrored))
                                }
                                _ => (2 * i32::from(*about) - p, None),
                            }
                        }
                    };
                    next.repitch(id, pitch(to), spelt)?;
                }
            }
            A::ReversePitches { notes, .. } => {
                let mut order = next.named(&self.resolve(notes))?;
                order.sort_by_key(|(id, note)| (note.start, note.pitch, *id));
                let pitches: Vec<(u8, Option<Spelling>)> = order.iter().rev().map(|(_, note)| (note.pitch, note.spelling)).collect();
                for ((id, note), (to, theirs)) in order.iter().zip(pitches) {
                    next.repitch(*id, to, note.spelling.and(theirs))?;
                }
            }
            A::RetrogradeNotes { notes, .. } => {
                let all = next.named(&self.resolve(notes))?;
                let low = all.iter().map(|(_, note)| note.start).min().unwrap_or(0);
                let high = all.iter().map(|(_, note)| note.end()).max().unwrap_or(0);
                next.each(&self.resolve(notes), |note| note.start = low + high - note.end())?;
            }
            A::TransposeInKey { notes, scale, steps, .. } => {
                check_scale(scale)?;
                for (id, note) in next.named(&self.resolve(notes))? {
                    let (degree, off) = scale.below(i32::from(note.pitch));
                    let to = scale.pitch_of(degree + steps) + off;
                    let spelt = if off == 0 { scale.spelling_of(degree + steps) } else { None };
                    next.repitch(id, pitch(to), spelt)?;
                }
            }
            A::SnapToScale { notes, scale, toward, .. } => {
                check_scale(scale)?;
                for (id, note) in next.named(&self.resolve(notes))? {
                    let p = i32::from(note.pitch);
                    let (degree, off) = scale.below(p);
                    if off == 0 {
                        continue;
                    }
                    let (down, up) = (degree, degree + 1);
                    let chosen = match toward {
                        Toward::Down => down,
                        Toward::Up => up,
                        Toward::Nearest if scale.pitch_of(up) - p < off => up,
                        Toward::Nearest => down,
                    };
                    next.repitch(id, pitch(scale.pitch_of(chosen)), scale.spelling_of(chosen))?;
                }
            }
            A::AddChordTones {
                notes,
                scale,
                degrees,
                first,
                ..
            } => {
                check_scale(scale)?;
                let mut n = first.0;
                for (from, note) in next.named(&self.resolve(notes))? {
                    let (degree, off) = scale.below(i32::from(note.pitch));
                    if off != 0 {
                        return Err(Refused::OffScale { pitch: note.pitch });
                    }
                    for up in degrees.iter().filter(|d| **d != 0) {
                        let id = NoteId(n);
                        if next.notes.contains_key(&id) {
                            return Err(Refused::NoteExists { note: id });
                        }
                        let spelling = note.spelling.and(scale.spelling_of(degree + up));
                        let tone = Note {
                            pitch: pitch(scale.pitch_of(degree + up)),
                            spelling,
                            ..note
                        };
                        check_note(&tone)?;
                        next.notes.insert(id, tone);
                        n += 1;
                    }
                    let _ = from; // the root keeps its notation; the tones have none.
                }
            }
            A::InvertChords { notes, up, .. } => {
                for chord in next.chords(&self.resolve(notes))? {
                    let moved = if *up { chord.first() } else { chord.last() };
                    if let Some((id, note)) = moved.copied().filter(|_| chord.len() > 1) {
                        let to = if *up {
                            i32::from(note.pitch) + 12
                        } else {
                            i32::from(note.pitch) - 12
                        };
                        next.repitch(id, pitch(to), None)?;
                    }
                }
            }
            A::SpreadVoicing { notes, drop, .. } => {
                if *drop == 0 {
                    return Err(Refused::BadAmount);
                }
                for chord in next.chords(&self.resolve(notes))? {
                    if chord.len() < usize::from(*drop) {
                        continue;
                    }
                    let (id, note) = chord[chord.len() - usize::from(*drop)];
                    next.repitch(id, pitch(i32::from(note.pitch) - 12), None)?;
                }
            }
            A::LimitVelocity { notes, low, high, .. } => {
                if !(1..=127).contains(low) || !(1..=127).contains(high) {
                    return Err(Refused::VelocityOutOfRange);
                }
                if low > high {
                    return Err(Refused::BadAmount);
                }
                next.each(&self.resolve(notes), |note| note.velocity = note.velocity.clamp(*low, *high))?;
            }
            A::CurveVelocity {
                notes, from, to, shape, ..
            } => {
                if !(1..=127).contains(from) || !(1..=127).contains(to) {
                    return Err(Refused::VelocityOutOfRange);
                }
                let mut order = next.named(&self.resolve(notes))?;
                order.sort_by_key(|(id, note)| (note.start, *id));
                let (first, last) = (order.first().map_or(0, |n| n.1.start), order.last().map_or(0, |n| n.1.start));
                for (id, note) in order {
                    let along = if last > first {
                        (note.start - first) as f64 / (last - first) as f64
                    } else {
                        0.0
                    };
                    next.note_mut(id)?.velocity = tools::curved(*from, *to, along, *shape);
                }
            }
            A::AccentGrid {
                notes,
                grid,
                every,
                amount,
                ..
            } => {
                if !grid.is_valid() || *every == 0 {
                    return Err(Refused::BadAmount);
                }
                next.each(&self.resolve(notes), |note| {
                    let (point, k) = grid.nearest(note.start);
                    if point == note.start && k.rem_euclid(i64::from(*every)) == 0 {
                        note.velocity = velocity(i64::from(note.velocity) + i64::from(*amount));
                    }
                })?;
            }
            A::SplitNotesAt { notes, at, first, .. } => {
                let mut n = first.0;
                for id in &self.resolve(notes) {
                    n = next.split_at(*id, at, n)?;
                }
            }
            A::SplitNotesAtGrid { notes, grid, first, .. } => {
                if !grid.is_valid() {
                    return Err(Refused::BadAmount);
                }
                let mut n = first.0;
                for (id, note) in next.named(&self.resolve(notes))? {
                    n = next.split_at(id, &grid.points_between(note.start, note.end()), n)?;
                }
            }
            A::GlueNotes { notes, max_gap, .. } => {
                if *max_gap < 0 {
                    return Err(Refused::BadAmount);
                }
                let mut order = next.named(&self.resolve(notes))?;
                order.sort_by_key(|(id, note)| (note.channel, note.pitch, note.start, *id));
                let mut kept: Option<(NoteId, Note)> = None;
                for (id, note) in order {
                    match kept {
                        Some((into, was))
                            if was.channel == note.channel && was.pitch == note.pitch && note.start - was.end() <= *max_gap =>
                        {
                            next.join_into(into, id)?;
                            kept = Some((into, *next.note_mut(into)?));
                        }
                        _ => kept = Some((id, note)),
                    }
                }
            }
            A::RemoveDuplicateNotes { notes, tolerance, .. } => {
                if *tolerance < 0 {
                    return Err(Refused::BadAmount);
                }
                let mut order = next.named(&self.resolve(notes))?;
                order.sort_by_key(|(id, note)| (note.channel, note.pitch, note.start, *id));
                let mut kept: Option<Note> = None;
                for (id, note) in order {
                    match kept {
                        Some(was) if was.channel == note.channel && was.pitch == note.pitch && note.start - was.start <= *tolerance => {
                            next.remove_note(id)?
                        }
                        _ => kept = Some(note),
                    }
                }
            }
            A::RestorePlayed { notes, .. } => {
                let marked = next.marked(&self.resolve(notes))?;
                for (id, (start, end)) in marked {
                    let note = next.note_mut(id)?;
                    let end = note.end() + end;
                    note.start = (note.start + start).max(0);
                    note.length = (end - note.start).max(1);
                    next.mark_played(id, None);
                }
            }
            A::ForgetPlayed { notes, .. } => {
                for (id, _) in next.marked(&self.resolve(notes))? {
                    next.mark_played(id, None);
                }
            }
            A::SetNotesVoice { notes, voice, .. } => {
                if !VOICES.contains(voice) {
                    return Err(Refused::NoSuchVoice);
                }
                for id in self.resolve(notes) {
                    next.note_mut(id)?;
                    next.set_voice(id, *voice);
                }
            }
            A::SetNotesStaff { notes, staff, .. } => {
                if !matches!(staff, None | Some(1 | 2)) {
                    return Err(Refused::NoSuchStaff);
                }
                for id in self.resolve(notes) {
                    next.note_mut(id)?;
                    next.set_staff(id, *staff);
                }
            }
            A::SetNotesWritten { notes, length, later, .. } => {
                if length.is_some_and(|length| length < 1) {
                    return Err(Refused::TooShort);
                }
                for id in self.resolve(notes) {
                    if next.note_mut(id)?.start.saturating_add(*later) < 0 {
                        return Err(Refused::BeforeTheContent);
                    }
                    next.set_written(id, (*later, *length));
                }
            }
            A::MarkNotes { notes, mark, on, .. } => {
                let ids = self.resolve(notes);
                let on = on.unwrap_or_else(|| !self.all_marked(&ids, *mark));
                for id in ids {
                    next.note_mut(id)?;
                    next.mark(id, *mark, on);
                }
            }
        }
        // Moved to a grid again: played is still when it was.
        if matches!(action, A::Quantize { .. } | A::QuantizeTo { .. } | A::QuantizeToGroove { .. }) {
            next.keep_played(self);
        }
        next.check()?;
        Ok(next)
    }
}

impl MidiItemAction {
    /// The notes it's for, when it's an edit of notes.
    pub fn notes_mut(&mut self) -> Option<&mut Target> {
        use MidiItemAction as A;
        match self {
            A::RemoveNotes { notes, .. }
            | A::MoveNotes { notes, .. }
            | A::CopyNotes { notes, .. }
            | A::TransposeNotes { notes, .. }
            | A::TransposeNotesByInterval { notes, .. }
            | A::SetVelocity { notes, .. }
            | A::NudgeVelocity { notes, .. }
            | A::RampVelocity { notes, .. }
            | A::ScaleVelocity { notes, .. }
            | A::SetNotesMuted { notes, .. }
            | A::SetNotesChannel { notes, .. }
            | A::Quantize { notes, .. }
            | A::Humanize { notes, .. }
            | A::Legato { notes, .. }
            | A::RespellNotes { notes, .. }
            | A::ClearNoteSpelling { notes, .. }
            | A::ClearNoteNotation { notes, .. }
            | A::QuantizeTo { notes, .. }
            | A::QuantizeToGroove { notes, .. }
            | A::StretchNotes { notes, .. }
            | A::SetNoteLength { notes, .. }
            | A::NudgeNoteLength { notes, .. }
            | A::ScaleNoteLength { notes, .. }
            | A::TrimOverlaps { notes, .. }
            | A::FixLengthsToGrid { notes, .. }
            | A::StrumChords { notes, .. }
            | A::InvertNotes { notes, .. }
            | A::ReversePitches { notes, .. }
            | A::RetrogradeNotes { notes, .. }
            | A::TransposeInKey { notes, .. }
            | A::SnapToScale { notes, .. }
            | A::AddChordTones { notes, .. }
            | A::InvertChords { notes, .. }
            | A::SpreadVoicing { notes, .. }
            | A::LimitVelocity { notes, .. }
            | A::CurveVelocity { notes, .. }
            | A::AccentGrid { notes, .. }
            | A::SplitNotesAt { notes, .. }
            | A::SplitNotesAtGrid { notes, .. }
            | A::GlueNotes { notes, .. }
            | A::RemoveDuplicateNotes { notes, .. }
            | A::RestorePlayed { notes, .. }
            | A::ForgetPlayed { notes, .. }
            | A::SetNotesVoice { notes, .. }
            | A::SetNotesStaff { notes, .. }
            | A::SetNotesWritten { notes, .. }
            | A::MarkNotes { notes, .. }
            | A::MoveNotesToItem { notes, .. } => Some(notes),
            A::AddNotes { .. }
            | A::SetNote { .. }
            | A::ResizeNote { .. }
            | A::RemapChannel { .. }
            | A::SplitNote { .. }
            | A::JoinNotes { .. }
            | A::AddEvents { .. }
            | A::RemoveEvents { .. }
            | A::SetEvent { .. }
            | A::MoveEvents { .. }
            | A::DrawExpression { .. }
            | A::PlaceNotes { .. }
            | A::DrawLane { .. }
            | A::RampLane { .. }
            | A::ScaleLane { .. }
            | A::EraseLane { .. }
            | A::SetNoteSpelling { .. }
            | A::SetNoteNotation { .. }
            | A::AddNoteNotation { .. }
            | A::SetContentLength { .. }
            | A::JoinItems { .. }
            | A::EditItems { .. }
            | A::Transform { .. } => None,
        }
    }

    /// The notes it's for, when it's an edit of notes.
    pub fn notes(&self) -> Option<&Target> {
        use MidiItemAction as A;
        match self {
            A::RemoveNotes { notes, .. }
            | A::MoveNotes { notes, .. }
            | A::CopyNotes { notes, .. }
            | A::TransposeNotes { notes, .. }
            | A::TransposeNotesByInterval { notes, .. }
            | A::SetVelocity { notes, .. }
            | A::NudgeVelocity { notes, .. }
            | A::RampVelocity { notes, .. }
            | A::ScaleVelocity { notes, .. }
            | A::SetNotesMuted { notes, .. }
            | A::SetNotesChannel { notes, .. }
            | A::Quantize { notes, .. }
            | A::Humanize { notes, .. }
            | A::Legato { notes, .. }
            | A::RespellNotes { notes, .. }
            | A::ClearNoteSpelling { notes, .. }
            | A::ClearNoteNotation { notes, .. }
            | A::QuantizeTo { notes, .. }
            | A::QuantizeToGroove { notes, .. }
            | A::StretchNotes { notes, .. }
            | A::SetNoteLength { notes, .. }
            | A::NudgeNoteLength { notes, .. }
            | A::ScaleNoteLength { notes, .. }
            | A::TrimOverlaps { notes, .. }
            | A::FixLengthsToGrid { notes, .. }
            | A::StrumChords { notes, .. }
            | A::InvertNotes { notes, .. }
            | A::ReversePitches { notes, .. }
            | A::RetrogradeNotes { notes, .. }
            | A::TransposeInKey { notes, .. }
            | A::SnapToScale { notes, .. }
            | A::AddChordTones { notes, .. }
            | A::InvertChords { notes, .. }
            | A::SpreadVoicing { notes, .. }
            | A::LimitVelocity { notes, .. }
            | A::CurveVelocity { notes, .. }
            | A::AccentGrid { notes, .. }
            | A::SplitNotesAt { notes, .. }
            | A::SplitNotesAtGrid { notes, .. }
            | A::GlueNotes { notes, .. }
            | A::RemoveDuplicateNotes { notes, .. }
            | A::RestorePlayed { notes, .. }
            | A::ForgetPlayed { notes, .. }
            | A::SetNotesVoice { notes, .. }
            | A::SetNotesStaff { notes, .. }
            | A::SetNotesWritten { notes, .. }
            | A::MarkNotes { notes, .. }
            | A::MoveNotesToItem { notes, .. } => Some(notes),
            A::AddNotes { .. }
            | A::SetNote { .. }
            | A::ResizeNote { .. }
            | A::RemapChannel { .. }
            | A::SplitNote { .. }
            | A::JoinNotes { .. }
            | A::AddEvents { .. }
            | A::RemoveEvents { .. }
            | A::SetEvent { .. }
            | A::MoveEvents { .. }
            | A::DrawExpression { .. }
            | A::PlaceNotes { .. }
            | A::DrawLane { .. }
            | A::RampLane { .. }
            | A::ScaleLane { .. }
            | A::EraseLane { .. }
            | A::SetNoteSpelling { .. }
            | A::SetNoteNotation { .. }
            | A::AddNoteNotation { .. }
            | A::SetContentLength { .. }
            | A::JoinItems { .. }
            | A::EditItems { .. }
            | A::Transform { .. } => None,
        }
    }

    /// It, on item `item` (a transform's step takes the transform's).
    pub fn set_item(&mut self, item: ItemId) {
        use MidiItemAction as A;
        match self {
            A::JoinItems { first, .. } | A::EditItems { first, .. } => *first = item,
            A::MoveNotesToItem { id, .. } => *id = item,
            A::AddNotes { id, .. } => *id = item,
            A::RemoveNotes { id, .. } => *id = item,
            A::SetNote { id, .. } => *id = item,
            A::MoveNotes { id, .. } => *id = item,
            A::CopyNotes { id, .. } => *id = item,
            A::ResizeNote { id, .. } => *id = item,
            A::TransposeNotes { id, .. } => *id = item,
            A::TransposeNotesByInterval { id, .. } => *id = item,
            A::SetVelocity { id, .. } => *id = item,
            A::NudgeVelocity { id, .. } => *id = item,
            A::RampVelocity { id, .. } => *id = item,
            A::ScaleVelocity { id, .. } => *id = item,
            A::SetNotesMuted { id, .. } => *id = item,
            A::SetNotesChannel { id, .. } => *id = item,
            A::RemapChannel { id, .. } => *id = item,
            A::Quantize { id, .. } => *id = item,
            A::Humanize { id, .. } => *id = item,
            A::Legato { id, .. } => *id = item,
            A::SplitNote { id, .. } => *id = item,
            A::JoinNotes { id, .. } => *id = item,
            A::AddEvents { id, .. } => *id = item,
            A::RemoveEvents { id, .. } => *id = item,
            A::SetEvent { id, .. } => *id = item,
            A::MoveEvents { id, .. } => *id = item,
            A::DrawExpression { id, .. } | A::PlaceNotes { id, .. } => *id = item,
            A::DrawLane { id, .. } => *id = item,
            A::RampLane { id, .. } => *id = item,
            A::ScaleLane { id, .. } => *id = item,
            A::EraseLane { id, .. } => *id = item,
            A::SetNoteSpelling { id, .. } => *id = item,
            A::RespellNotes { id, .. } => *id = item,
            A::ClearNoteSpelling { id, .. } => *id = item,
            A::SetNoteNotation { id, .. } => *id = item,
            A::AddNoteNotation { id, .. } => *id = item,
            A::ClearNoteNotation { id, .. } => *id = item,
            A::SetContentLength { id, .. } => *id = item,
            A::QuantizeTo { id, .. } => *id = item,
            A::QuantizeToGroove { id, .. } => *id = item,
            A::StretchNotes { id, .. } => *id = item,
            A::SetNoteLength { id, .. } => *id = item,
            A::NudgeNoteLength { id, .. } => *id = item,
            A::ScaleNoteLength { id, .. } => *id = item,
            A::TrimOverlaps { id, .. } => *id = item,
            A::FixLengthsToGrid { id, .. } => *id = item,
            A::StrumChords { id, .. } => *id = item,
            A::InvertNotes { id, .. } => *id = item,
            A::ReversePitches { id, .. } => *id = item,
            A::RetrogradeNotes { id, .. } => *id = item,
            A::TransposeInKey { id, .. } => *id = item,
            A::SnapToScale { id, .. } => *id = item,
            A::AddChordTones { id, .. } => *id = item,
            A::InvertChords { id, .. } => *id = item,
            A::SpreadVoicing { id, .. } => *id = item,
            A::LimitVelocity { id, .. } => *id = item,
            A::CurveVelocity { id, .. } => *id = item,
            A::AccentGrid { id, .. } => *id = item,
            A::SplitNotesAt { id, .. } => *id = item,
            A::SplitNotesAtGrid { id, .. } => *id = item,
            A::GlueNotes { id, .. } => *id = item,
            A::RemoveDuplicateNotes { id, .. } | A::RestorePlayed { id, .. } | A::ForgetPlayed { id, .. } => *id = item,
            A::SetNotesVoice { id, .. } | A::SetNotesStaff { id, .. } | A::SetNotesWritten { id, .. } | A::MarkNotes { id, .. } => {
                *id = item
            }
            A::Transform { id, .. } => *id = item,
        }
    }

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
            | A::DrawExpression { id, .. }
            | A::PlaceNotes { id, .. }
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
            | A::SetContentLength { id, .. }
            | A::QuantizeTo { id, .. }
            | A::QuantizeToGroove { id, .. }
            | A::StretchNotes { id, .. }
            | A::SetNoteLength { id, .. }
            | A::NudgeNoteLength { id, .. }
            | A::ScaleNoteLength { id, .. }
            | A::TrimOverlaps { id, .. }
            | A::FixLengthsToGrid { id, .. }
            | A::StrumChords { id, .. }
            | A::InvertNotes { id, .. }
            | A::ReversePitches { id, .. }
            | A::RetrogradeNotes { id, .. }
            | A::TransposeInKey { id, .. }
            | A::SnapToScale { id, .. }
            | A::AddChordTones { id, .. }
            | A::InvertChords { id, .. }
            | A::SpreadVoicing { id, .. }
            | A::LimitVelocity { id, .. }
            | A::CurveVelocity { id, .. }
            | A::AccentGrid { id, .. }
            | A::SplitNotesAt { id, .. }
            | A::SplitNotesAtGrid { id, .. }
            | A::GlueNotes { id, .. }
            | A::RemoveDuplicateNotes { id, .. }
            | A::RestorePlayed { id, .. }
            | A::ForgetPlayed { id, .. }
            | A::SetNotesVoice { id, .. }
            | A::SetNotesStaff { id, .. }
            | A::SetNotesWritten { id, .. }
            | A::MarkNotes { id, .. }
            | A::MoveNotesToItem { id, .. }
            | A::Transform { id, .. } => *id,
            A::JoinItems { first, .. } | A::EditItems { first, .. } => *first,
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
            // Joining makes a new source. A later edit to the joined
            // recording must not overwrite the original pool.
            let mut data = joined.write_into(&a.data);
            data.remove(crate::POOL);
            return Ok(vec![
                ItemAction::SetItemData { id: first, data },
                ItemAction::RemoveItem { id: second },
                ItemAction::TrimItem {
                    id: first,
                    start: a.position,
                    end: b.end().max(a.end()),
                },
            ]);
        }
        match self {
            MidiItemAction::EditItems {
                first,
                others,
                edit,
                extend,
            } => return together::edit_items(items, tempo, (*first, others), edit, *extend),
            MidiItemAction::MoveNotesToItem {
                id,
                notes,
                to,
                first,
                copy,
            } => {
                return together::move_notes(items, tempo, (*id, *to), notes, *first, *copy);
            }
            _ => {}
        }
        let id = self.item();
        let (item, content) = midi(id)?;
        let edited = content.apply(self)?;
        let mut actions = vec![ItemAction::SetItemData {
            id,
            data: edited.write_into(&item.data),
        }];
        if let Some(item::KindValue::Text(pool)) = item.data.get(crate::POOL)
            && !pool.is_empty()
        {
            for other in items.all() {
                if other.id != id && other.kind == crate::KIND && other.data.get(crate::POOL) == item.data.get(crate::POOL) {
                    actions.push(ItemAction::SetItemData {
                        id: other.id,
                        data: edited.write_into(&other.data),
                    });
                }
            }
        }
        Ok(actions)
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
