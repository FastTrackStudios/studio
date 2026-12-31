//! The MIDI kind of item: what a MIDI item holds beyond what every item
//! has (its content), and every edit the MIDI editor makes to it.
//!
//! **Positions are ticks**, [`TICKS_PER_QUARTER`] to the quarter note
//! (REAPER's `HASDATA 1 960 QN`, and what old Studio's SMF reader
//! normalised every file to, `daw-proto/src/midi/smf.rs:108`), counted
//! from the start of the content: whole numbers, so every edit is exact.
//! Which quarter notes they are is the item's [`timebase::Ruler`]: the
//! project's tempo (the usual), or the item's own ("ignore project tempo",
//! REAPER's `IGNTEMPO`). Old Studio said "ppq" and meant quarter notes in
//! one engine and ticks in the other; here it's ticks, always.
//!
//! **Every note and event has an id** ([`NoteId`], [`EventId`]), chosen by
//! whoever adds it, so an edit names what it changes and two people
//! editing two notes both keep their change. (Old Studio numbered events
//! by their index in time order, renumbered on every edit.) Which notes
//! are selected is the editor's, never the content's.
//!
//! **Stored one event per field** of [`item::Item::data`]: `note:<id>` and
//! `event:<id>`, each a short line of text ([`Note`]'s and [`Event`]'s
//! `encode`), and `length`. Any other field is left alone: that's where
//! data about the item that isn't MIDI goes (a chart's, `midi-conventions`).
//! An action comes down to [`item::ItemAction::SetItemData`] (and, to join
//! two items, a trim and a removal), so the project has one way to change
//! an item and the document names no kind.
//!
//! **Refused, not clamped:** an edit that would put a note before the
//! content, make one shorter than a tick, or a value out of range is
//! refused as a value, whole. Old Studio clamped or masked everything and
//! never refused (`standalone/src/midi.rs:311`); a view that wants the
//! clamp limits its delta first. Relative velocity nudges and humanising
//! do clamp, as a person expects of them.
//!
//! Items with the same nonempty [`POOL`] share MIDI edits (REAPER's
//! `POOLEDEVTS`). Joining items creates an independent source.
//!
//! **Not here yet:** CC lane interpolation settings (`CCINTERP`),
//! bank/program name files, the editor's per-item view settings
//! (`CFGEDIT`), string/fret (old editor's note fields).
//!
//! **Notation** (REAPER's notation editor's idea, kept natively): a note
//! can say how it is spelt ([`Note::spelling`]: C# and Db are one pitch,
//! two spellings) and carry notation events ([`Notation`]: articulations,
//! ornaments, dynamics, text, fingering, and a tool's own custom events),
//! stored in `notation:<note id>`; notation at a place but on no note is
//! an event ([`Body::Notation`]). Both follow the note through every edit
//! that keeps it; a transposition moves the spelling by the interval
//! (the `spelling` crate's rule). Items stored before notation load as
//! they were: no spelling, no notation.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod chase;
pub mod filter;
mod gone;
mod notation;
mod rule;
pub mod together;
pub mod tools;
mod written;

use alloc::{
    collections::BTreeMap,
    format,
    string::{String, ToString},
    vec::Vec,
};

use item::{Item, ItemId, KindData, KindValue};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;

pub use chase::{Chase, ChaseAction, Chased};
pub use filter::{EventFilter, NoteFilter, Target};
pub use notation::{Notation, NotationKind, decode_list as decode_notation, encode_list as encode_notation};
pub use rule::{ExpressionPoint, LanePoint, MOST_RAMP_POINTS, MidiItemAction, MidiItemError, NewEvent, NewNote, NotePitch, action_schema};
pub use together::Together;
pub use written::{Articulation, Dynamic, Mark, VOICES, Written};

/// What the MIDI kind's items say they are.
pub const KIND: &str = "midi";
/// Ticks to a quarter note.
pub const TICKS_PER_QUARTER: i64 = 960;
/// A note's release velocity when nothing says: MIDI's "no velocity".
pub const DEFAULT_RELEASE: u8 = 64;

/// Shared MIDI source identity. Positions and offsets remain per item.
pub const POOL: &str = "midi_pool";
/// Generated tonal clicks start on the first frame at or after each beat.
pub const ON_OR_AFTER_BEAT: &str = "on_or_after_beat";

const LENGTH: &str = "length";
const NOTE: &str = "note:";
const EVENT: &str = "event:";
const NOTATION: &str = "notation:";
pub(crate) use spelling::Spelling;

/// A note in one MIDI item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct NoteId(pub u64);

/// Any other event in one MIDI item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct EventId(pub u64);

/// A note: old Studio's `MidiNote` (`daw-proto/src/midi/note.rs:7`)
/// without its index and selection, with the editor's release velocity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Note {
    /// Ticks from the start of the content, 0 or more.
    pub start: i64,
    /// In ticks, at least 1.
    pub length: i64,
    /// 0 to 127; 60 is middle C.
    pub pitch: u8,
    /// 1 to 127.
    pub velocity: u8,
    /// 0 to 15.
    #[serde(default)]
    pub channel: u8,
    #[serde(default)]
    pub muted: bool,
    /// 0 to 127.
    #[serde(default = "default_release")]
    pub release: u8,
    /// How it is written, if a person (or the file it came from) said:
    /// it must name `pitch`. With none, the `spelling` rule decides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spelling: Option<Spelling>,
}

fn default_release() -> u8 {
    DEFAULT_RELEASE
}

impl Note {
    /// A note on channel 0, not muted, with no release velocity.
    pub const fn new(start: i64, length: i64, pitch: u8, velocity: u8) -> Note {
        Note {
            start,
            length,
            pitch,
            velocity,
            channel: 0,
            muted: false,
            release: DEFAULT_RELEASE,
            spelling: None,
        }
    }

    /// Where it ends, in ticks.
    pub const fn end(&self) -> i64 {
        self.start + self.length
    }

    /// As its field holds it: `start length pitch velocity channel muted
    /// release`, then its spelling if it has one (`0 960 61 85 0 0 64 Db`).
    pub fn encode(&self) -> String {
        let spelt = self.spelling.map(|s| format!(" {s}")).unwrap_or_default();
        format!(
            "{} {} {} {} {} {} {}{spelt}",
            self.start,
            self.length,
            self.pitch,
            self.velocity,
            self.channel,
            u8::from(self.muted),
            self.release
        )
    }

    /// Read back from its field; `None` if it isn't one.
    pub fn decode(text: &str) -> Option<Note> {
        let mut words = text.split(' ');
        let mut next = || words.next();
        let note = Note {
            start: next()?.parse().ok()?,
            length: next()?.parse().ok()?,
            pitch: next()?.parse().ok()?,
            velocity: next()?.parse().ok()?,
            channel: next()?.parse().ok()?,
            muted: next()? == "1",
            release: next()?.parse().ok()?,
            spelling: None,
        };
        let spelling = match next() {
            None => None,
            Some(word) => Some(Spelling::parse(word)?),
        };
        next().is_none().then_some(Note { spelling, ..note })
    }
}

/// A channel message other than a note: old Studio's `MidiCC`,
/// `MidiPitchBend`, `MidiProgramChange`, `MidiChannelPressure`,
/// `MidiPolyPressure` (`daw-proto/src/midi/cc.rs:7-75`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Message {
    /// A controller (0 to 127) to a value (0 to 127).
    Controller { controller: u8, value: u8 },
    /// −8192 to 8191; 0 is centre.
    PitchBend { value: i16 },
    /// 0 to 127.
    Program { program: u8 },
    /// 0 to 127.
    ChannelPressure { pressure: u8 },
    /// One note's pressure: note and pressure 0 to 127.
    PolyPressure { note: u8, pressure: u8 },
}

impl Message {
    /// Its one value, as a number: what a lane draws.
    pub fn value(&self) -> i32 {
        match *self {
            Message::Controller { value, .. } => i32::from(value),
            Message::PitchBend { value } => i32::from(value),
            Message::Program { program } => i32::from(program),
            Message::ChannelPressure { pressure } | Message::PolyPressure { pressure, .. } => i32::from(pressure),
        }
    }

    /// The same message with its value set to `value`, if it's in range.
    pub fn with_value(self, value: i32) -> Option<Message> {
        let byte = u8::try_from(value).ok().filter(|byte| *byte <= 127);
        Some(match self {
            Message::Controller { controller, .. } => Message::Controller { controller, value: byte? },
            Message::PitchBend { .. } => Message::PitchBend {
                value: i16::try_from(value).ok().filter(|bend| (-8192..=8191).contains(bend))?,
            },
            Message::Program { .. } => Message::Program { program: byte? },
            Message::ChannelPressure { .. } => Message::ChannelPressure { pressure: byte? },
            Message::PolyPressure { note, .. } => Message::PolyPressure { note, pressure: byte? },
        })
    }

    /// Which lane it's drawn in: two messages in one lane replace each other.
    pub fn lane(&self) -> Lane {
        match *self {
            Message::Controller { controller, .. } => Lane::Controller(controller),
            Message::PitchBend { .. } => Lane::PitchBend,
            Message::Program { .. } => Lane::Program,
            Message::ChannelPressure { .. } => Lane::ChannelPressure,
            Message::PolyPressure { note, .. } => Lane::PolyPressure(note),
        }
    }

    fn is_valid(&self) -> bool {
        self.with_value(self.value()).is_some()
            && match *self {
                Message::Controller { controller, .. } => controller <= 127,
                Message::PolyPressure { note, .. } => note <= 127,
                Message::PitchBend { .. } | Message::Program { .. } | Message::ChannelPressure { .. } => true,
            }
    }
}

/// A lane of channel messages in the editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "lane", content = "number", rename_all = "snake_case")]
pub enum Lane {
    Controller(u8),
    PitchBend,
    Program,
    ChannelPressure,
    PolyPressure(u8),
}

impl Lane {
    /// This lane's message carrying `value`, if it's in range.
    pub fn message(self, value: i32) -> Option<Message> {
        let blank = match self {
            Lane::Controller(controller) => Message::Controller { controller, value: 0 },
            Lane::PitchBend => Message::PitchBend { value: 0 },
            Lane::Program => Message::Program { program: 0 },
            Lane::ChannelPressure => Message::ChannelPressure { pressure: 0 },
            Lane::PolyPressure(note) => Message::PolyPressure { note, pressure: 0 },
        };
        blank.with_value(value).filter(Message::is_valid)
    }
}

/// How a lane's value goes from one event to the next: REAPER's CC shapes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CurveShape {
    /// Holds until the next event.
    #[default]
    Square,
    Linear,
    SlowStartEnd,
    FastStart,
    FastEnd,
    Bezier,
}

impl CurveShape {
    /// How far a value has come from one event's toward the next's, `along`
    /// of the way (0 to 1): a held one not at all.
    #[must_use]
    pub fn ease(self, along: f64) -> f64 {
        let x = along.clamp(0.0, 1.0);
        match self {
            CurveShape::Square => 0.0,
            CurveShape::Linear => x,
            CurveShape::SlowStartEnd | CurveShape::Bezier => x * x * (3.0 - 2.0 * x),
            CurveShape::FastStart => 1.0 - (1.0 - x) * (1.0 - x),
            CurveShape::FastEnd => x * x,
        }
    }

    const ALL: [CurveShape; 6] = [
        CurveShape::Square,
        CurveShape::Linear,
        CurveShape::SlowStartEnd,
        CurveShape::FastStart,
        CurveShape::FastEnd,
        CurveShape::Bezier,
    ];

    /// REAPER's number for it, 0 to 5.
    pub fn number(self) -> u8 {
        CurveShape::ALL
            .iter()
            .position(|shape| *shape == self)
            .expect("every shape is listed") as u8
    }

    pub fn from_number(number: u8) -> Option<CurveShape> {
        CurveShape::ALL.get(usize::from(number)).copied()
    }
}

/// One dimension of per-note expression: old Studio's `NoteExpressionDim`
/// (`daw-proto/src/midi/cc.rs:79`), CLAP's and VST3's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Dimension {
    /// Linear gain, 0 to 4.
    Volume,
    /// 0 (left) to 1 (right).
    Pan,
    /// In semitones, −120 to 120.
    Tuning,
    /// 0 to 1.
    Vibrato,
    /// 0 to 1.
    Expression,
    /// 0 to 1.
    Brightness,
    /// 0 to 1.
    Pressure,
}

impl Dimension {
    pub const ALL: [Dimension; 7] = [
        Dimension::Volume,
        Dimension::Pan,
        Dimension::Tuning,
        Dimension::Vibrato,
        Dimension::Expression,
        Dimension::Brightness,
        Dimension::Pressure,
    ];

    /// The values it takes (`cc.rs:86`).
    pub fn range(self) -> core::ops::RangeInclusive<f64> {
        match self {
            Dimension::Volume => 0.0..=4.0,
            Dimension::Tuning => -120.0..=120.0,
            Dimension::Pan | Dimension::Vibrato | Dimension::Expression | Dimension::Brightness | Dimension::Pressure => 0.0..=1.0,
        }
    }

    fn number(self) -> u8 {
        Dimension::ALL
            .iter()
            .position(|dimension| *dimension == self)
            .expect("every dimension is listed") as u8
    }
}

/// What a text meta event is: the standard MIDI file's types 1 to 7, and
/// REAPER's notation events (15).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TextKind {
    Text,
    Copyright,
    TrackName,
    Instrument,
    Lyric,
    Marker,
    Cue,
    Notation,
}

impl TextKind {
    const ALL: [(TextKind, u8); 8] = [
        (TextKind::Text, 1),
        (TextKind::Copyright, 2),
        (TextKind::TrackName, 3),
        (TextKind::Instrument, 4),
        (TextKind::Lyric, 5),
        (TextKind::Marker, 6),
        (TextKind::Cue, 7),
        (TextKind::Notation, 15),
    ];

    /// Its meta event type: `FF <type>`.
    pub fn meta_type(self) -> u8 {
        TextKind::ALL
            .iter()
            .find(|(kind, _)| *kind == self)
            .expect("every kind is listed")
            .1
    }

    pub fn from_meta_type(meta: u8) -> Option<TextKind> {
        TextKind::ALL.iter().find(|(_, number)| *number == meta).map(|(kind, _)| *kind)
    }
}

/// What an event is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Body {
    /// A channel message (0 to 15) and how its lane leaves it.
    Channel {
        channel: u8,
        message: Message,
        #[serde(default)]
        shape: CurveShape,
    },
    /// Per-note expression, on one note of this item.
    Expression { note: NoteId, dimension: Dimension, value: f64 },
    /// System exclusive, `F0` to `F7` inclusive.
    Sysex { bytes: Vec<u8> },
    /// A text meta event: lyric, marker, cue…
    Text { kind: TextKind, text: String },
    /// A key signature meta event (`FF 59`): −7 (7 flats) to 7 sharps.
    Key { sharps: i8, minor: bool },
    /// Notation at this place, on no note: a dynamic, a text, a tool's own.
    Notation { notation: Notation },
}

/// One event other than a note.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Event {
    /// Ticks from the start of the content, 0 or more.
    pub at: i64,
    #[serde(flatten)]
    pub body: Body,
}

impl Event {
    /// As its field holds it: `<at> <type> <fields…>`, text last.
    pub fn encode(&self) -> String {
        let at = self.at;
        match &self.body {
            Body::Channel { channel, message, shape } => {
                let shape = shape.number();
                match *message {
                    Message::Controller { controller, value } => format!("{at} cc {channel} {shape} {controller} {value}"),
                    Message::PitchBend { value } => format!("{at} bend {channel} {shape} {value}"),
                    Message::Program { program } => format!("{at} program {channel} {shape} {program}"),
                    Message::ChannelPressure { pressure } => format!("{at} pressure {channel} {shape} {pressure}"),
                    Message::PolyPressure { note, pressure } => format!("{at} poly {channel} {shape} {note} {pressure}"),
                }
            }
            Body::Expression { note, dimension, value } => format!("{at} expression {} {} {value}", note.0, dimension.number()),
            Body::Sysex { bytes } => {
                let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
                format!("{at} sysex {hex}")
            }
            Body::Text { kind, text } => format!("{at} text {} {text}", kind.meta_type()),
            Body::Key { sharps, minor } => format!("{at} key {sharps} {}", u8::from(*minor)),
            Body::Notation { notation } => format!("{at} notation {}", notation.encode()),
        }
    }

    /// Read back from its field; `None` if it isn't one.
    pub fn decode(text: &str) -> Option<Event> {
        let (at, rest) = text.split_once(' ')?;
        let (kind, rest) = rest.split_once(' ').unwrap_or((rest, ""));
        let at = at.parse().ok()?;
        if kind == "text" {
            let (meta, text) = rest.split_once(' ').unwrap_or((rest, ""));
            let kind = TextKind::from_meta_type(meta.parse().ok()?)?;
            return Some(Event {
                at,
                body: Body::Text {
                    kind,
                    text: text.to_string(),
                },
            });
        }
        if kind == "notation" {
            return Some(Event {
                at,
                body: Body::Notation {
                    notation: Notation::decode(rest)?,
                },
            });
        }
        let words: Vec<&str> = rest.split(' ').collect();
        let number = |n: usize| -> Option<i64> { words.get(n)?.parse().ok() };
        let byte = |n: usize| -> Option<u8> { u8::try_from(number(n)?).ok() };
        let channel = |message: Message| -> Option<Body> {
            Some(Body::Channel {
                channel: byte(0)?,
                message,
                shape: CurveShape::from_number(byte(1)?)?,
            })
        };
        let (body, fields) = match kind {
            "cc" => (
                channel(Message::Controller {
                    controller: byte(2)?,
                    value: byte(3)?,
                })?,
                4,
            ),
            "bend" => (
                channel(Message::PitchBend {
                    value: i16::try_from(number(2)?).ok()?,
                })?,
                3,
            ),
            "program" => (channel(Message::Program { program: byte(2)? })?, 3),
            "pressure" => (channel(Message::ChannelPressure { pressure: byte(2)? })?, 3),
            "poly" => (
                channel(Message::PolyPressure {
                    note: byte(2)?,
                    pressure: byte(3)?,
                })?,
                4,
            ),
            "expression" => (
                Body::Expression {
                    note: NoteId(words.first()?.parse().ok()?),
                    dimension: *Dimension::ALL.get(usize::from(byte(1)?))?,
                    value: words.get(2)?.parse().ok()?,
                },
                3,
            ),
            "sysex" => {
                let hex = words.first()?;
                let bytes = (0..hex.len())
                    .step_by(2)
                    .map(|at| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok())
                    .collect::<Option<Vec<u8>>>()?;
                (Body::Sysex { bytes }, 1)
            }
            "key" => (
                Body::Key {
                    sharps: i8::try_from(number(0)?).ok()?,
                    minor: words.get(1)? == &"1",
                },
                2,
            ),
            _ => return None,
        };
        (words.len() == fields).then_some(Event { at, body })
    }
}

/// A MIDI item's content.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MidiItem {
    /// How long the content is, in ticks: where a looped item starts again.
    /// 0 is "as long as its last event".
    pub length: i64,
    pub notes: BTreeMap<NoteId, Note>,
    pub events: BTreeMap<EventId, Event>,
    /// Each note's notation events, in the order they were given; a note
    /// with none isn't here.
    pub notation: BTreeMap<NoteId, Vec<Notation>>,
}

impl MidiItem {
    /// No notes, no events.
    pub fn new() -> MidiItem {
        MidiItem::default()
    }

    /// Where the content ends, in ticks: its length, or its last note's end
    /// or event, whichever is later.
    pub fn end(&self) -> i64 {
        let notes = self.notes.values().map(Note::end);
        let events = self.events.values().map(|event| event.at);
        notes.chain(events).fold(self.length, i64::max)
    }

    /// The messages a lane's curves pass through between its events: a
    /// linear or bent one's value each time it changes, at most one every
    /// `step` ticks; `(tick, channel, message)`, in no order. A held one,
    /// and a program, has none.
    #[must_use]
    pub fn curved(&self, step: i64) -> Vec<(i64, u8, Message)> {
        let mut lanes: Vec<((u8, Lane), Vec<(i64, Message, CurveShape)>)> = Vec::new();
        for event in self.events.values() {
            let Body::Channel { channel, message, shape } = event.body else {
                continue;
            };
            let lane = (channel, message.lane());
            let point = (event.at, message, shape);
            match lanes.iter_mut().find(|(at, _)| *at == lane) {
                Some((_, points)) => points.push(point),
                None => lanes.push((lane, alloc::vec![point])),
            }
        }
        let mut between = Vec::new();
        for ((channel, lane), mut points) in lanes {
            points.sort_by_key(|(at, ..)| *at);
            for pair in points.windows(2) {
                let [(from, was, shape), (to, next, _)] = pair else { continue };
                if *shape == CurveShape::Square || lane == Lane::Program || was.value() == next.value() {
                    continue;
                }
                let (low, span) = (f64::from(was.value()), f64::from(next.value() - was.value()));
                let mut last = was.value();
                for at in ((*from + step.max(1))..*to).step_by(step.max(1) as usize) {
                    let along = (at - from) as f64 / (to - from) as f64;
                    let value = rule::round(low + span * shape.ease(along)) as i32;
                    if value != last
                        && let Some(message) = was.with_value(value)
                    {
                        between.push((at, channel, message));
                        last = value;
                    }
                }
            }
        }
        between
    }

    /// The content, read from an item's data. `None` when a field of its
    /// own is unreadable or out of range. Fields that aren't its own are
    /// left for whoever owns them; notation and expression on a note that
    /// isn't there (one person deleted it as another wrote them) are left out.
    pub fn from_data(data: &KindData) -> Option<MidiItem> {
        let mut content = MidiItem::new();
        for (name, value) in data {
            content.read_field(name, value)?;
        }
        content.drop_strays();
        Some(content)
    }

    /// This content, read from `was`, updated to `now`: only the fields
    /// that differ are read again (a remote one-note change reads one
    /// note, #899), and how many were. `None` as [`from_data`](Self::from_data)
    /// says.
    pub fn reread(&self, was: &KindData, now: &KindData) -> Option<(MidiItem, usize)> {
        if was.shares(now) {
            return Some((self.clone(), 0));
        }
        let mut content = self.clone();
        let mut read = 0;
        for (name, value) in now {
            if was.get(name) == Some(value) {
                continue;
            }
            read += 1;
            content.read_field(name, value)?;
        }
        for name in was.keys().filter(|name| !now.contains_key(*name)) {
            read += 1;
            content.forget_field(name)?;
        }
        // A note back again (an undo) may have what was left out without it.
        if now.keys().any(|name| name.starts_with(NOTE) && !was.contains_key(name)) {
            for (name, value) in now.iter().filter(|(name, _)| self.left_out(name)) {
                read += usize::from(was.get(name) == Some(value));
                content.read_field(name, value)?;
            }
        }
        content.drop_strays();
        Some((content, read))
    }

    /// Whether `name` is an event's or a note's notation this hasn't.
    fn left_out(&self, name: &str) -> bool {
        if let Some(id) = name.strip_prefix(EVENT) {
            id.parse().is_ok_and(|id| !self.events.contains_key(&EventId(id)))
        } else if let Some(id) = name.strip_prefix(NOTATION) {
            id.parse().is_ok_and(|id| !self.notation.contains_key(&NoteId(id)))
        } else {
            false
        }
    }

    /// Without the notation and expression of notes that aren't here.
    fn drop_strays(&mut self) {
        let notes = &self.notes;
        self.notation.retain(|note, _| notes.contains_key(note));
        self.events
            .retain(|_, event| !matches!(&event.body, Body::Expression { note, .. } if !notes.contains_key(note)));
    }

    /// One of its own fields read into it; any other left alone.
    fn read_field(&mut self, name: &str, value: &KindValue) -> Option<()> {
        if name == LENGTH {
            match value {
                KindValue::Number(length) if *length >= 0.0 && *length == (*length as i64) as f64 => self.length = *length as i64,
                _ => return None,
            }
        } else if let Some(id) = name.strip_prefix(NOTE) {
            let KindValue::Text(text) = value else { return None };
            let note = Note::decode(text)?;
            rule::check_note(&note).ok()?;
            self.notes.insert(NoteId(id.parse().ok()?), note);
        } else if let Some(id) = name.strip_prefix(EVENT) {
            let KindValue::Text(text) = value else { return None };
            let event = Event::decode(text)?;
            rule::check_event(&event).ok()?;
            self.events.insert(EventId(id.parse().ok()?), event);
        } else if let Some(id) = name.strip_prefix(NOTATION) {
            let KindValue::Text(text) = value else { return None };
            let list = notation::decode_list(text)?;
            let id = NoteId(id.parse().ok()?);
            if list.is_empty() {
                self.notation.remove(&id);
            } else {
                self.notation.insert(id, list);
            }
        }
        Some(())
    }

    /// One of its own fields gone.
    fn forget_field(&mut self, name: &str) -> Option<()> {
        if name == LENGTH {
            self.length = 0;
        } else if let Some(id) = name.strip_prefix(NOTE) {
            self.notes.remove(&NoteId(id.parse().ok()?));
        } else if let Some(id) = name.strip_prefix(EVENT) {
            self.events.remove(&EventId(id.parse().ok()?));
        } else if let Some(id) = name.strip_prefix(NOTATION) {
            self.notation.remove(&NoteId(id.parse().ok()?));
        }
        Some(())
    }

    /// `data` with its own fields replaced by this content's, and every
    /// other field kept.
    pub fn write_into(&self, data: &KindData) -> KindData {
        let mut data: KindData = data
            .iter()
            .filter(|(name, _)| *name != LENGTH && !name.starts_with(NOTE) && !name.starts_with(EVENT) && !name.starts_with(NOTATION))
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        data.insert(LENGTH.to_string(), KindValue::Number(self.length as f64));
        for (id, note) in &self.notes {
            data.insert(format!("{NOTE}{}", id.0), KindValue::Text(note.encode()));
        }
        for (id, event) in &self.events {
            data.insert(format!("{EVENT}{}", id.0), KindValue::Text(event.encode()));
        }
        for (id, list) in self.notation.iter().filter(|(_, list)| !list.is_empty()) {
            data.insert(format!("{NOTATION}{}", id.0), KindValue::Text(notation::encode_list(list)));
        }
        data
    }

    /// A MIDI item holding this, on `track` at `position` for `length`
    /// seconds, in the project's beats.
    pub fn item(&self, id: ItemId, track: TrackId, position: f64, length: f64) -> Item {
        Item {
            data: self.write_into(&KindData::new()),
            ruler: timebase::Ruler::Project,
            ..Item::new(id, track, KIND, position, length)
        }
    }

    /// Whether `item` is a MIDI item, and its content if so.
    pub fn of(item: &Item) -> Option<MidiItem> {
        (item.kind == KIND).then(|| MidiItem::from_data(&item.data)).flatten()
    }
}

#[cfg(test)]
mod filter_tests;
#[cfg(test)]
mod notation_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod together_tests;
#[cfg(test)]
mod tools_tests;
