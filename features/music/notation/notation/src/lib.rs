//! The one document for everything from a slash chart to a full score
//! (#943): one address space ([`Address`]) and one action set
//! ([`NotationAction`]) that every input mode speaks (Normal, by note
//! name, by duration, via syntax), on the chart view and on a MIDI item
//! in the arrangement alike.
//!
//! **What it is.** A score is *notated MIDI per part* plus *chart-level
//! structure*. Each [`Part`] is a MIDI item on that part's track: a note
//! here **is** a MIDI note (`midi-item`'s `Note`, its pitch sounding and
//! its spelling its own), what a note can't say is a notation event on it,
//! and what sits at a place is a notation event in the item. The chart
//! part ([`PartId::CHART`], always there) is the chart item: chord symbols
//! in their rhythm (slashes), and the structure every part shares
//! (meters, keys, tempo, barlines, voltas, markers, layout breaks,
//! multi-rests).
//!
//! **Where each element is kept** ([`Element::kept_in`]):
//!
//! | Element | Kept in |
//! |---|---|
//! | Note | a MIDI note of the part's item |
//! | Rest, Slash, Chord symbol, Text, Lyric, Clef, Multi-rest | a notation event at its place (`keyflow.rest`, `keyflow.rhythm`, text events, `keyflow.lyrics`…) |
//! | Tie, Slur, Tuplet, Beam break, Articulation, Dynamic, Hairpin | a notation event on the note it's attached to |
//! | Key, Meter, Barline, Volta, Marker, Layout break | a notation event at a place in the chart item |
//! | Tempo | the song's tempo map (and `keyflow.tempo` in the chart item) |
//!
//! `chart-midi`'s `keyflow.*` events are reused; nothing new is stored a
//! second way.
//!
//! **Every chart edit is one of these.** Each `chart::ChartAction` is
//! expressible as `NotationAction`s on the chart part (a chord set on a
//! beat is a [`Element::ChordSymbol`] inserted there and the one before
//! removed; a push moves it an eighth earlier; a bar added is
//! [`NotationAction::InsertBars`]): one undo and one collaboration path
//! for both.
//!
//! **The limits.** MIDI and notation events can't hold free-floating
//! graphics, positions set by hand beyond an offset, or beams across
//! staves. An element's nudge is kept as an `offset` notation event on it
//! (the engraver's); anything else is refused, never kept somewhere else.
//!
//! The rule ([`Score::check`], [`Score::apply`]) is decided from the score
//! alone; [`NotationDocument`] is the service that holds one.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod action;
mod rule;

use alloc::{string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use spelling::Spelling;

pub use action::{BreakKind, Clip, Clipped, NotationAction, NotationRefusal, Transposing};

/// Ticks of a quarter note: the MIDI item's (`midi_item::TICKS_PER_QUARTER`).
pub const TICKS_PER_QUARTER: u32 = 960;

/// The voices a part's staff holds (MuseScore's four).
pub const VOICES: u8 = 4;

/// A part of the score: a MIDI item on its track. [`PartId::CHART`] is the
/// chart item.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
pub struct PartId(pub u32);

impl PartId {
    /// The chart part: chord symbols in their rhythm and the structure
    /// every part shares.
    pub const CHART: PartId = PartId(0);
}

/// One element of the score, stable across engraving again: a MIDI note's
/// id, or a notation event's.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
pub struct ElementId(pub u64);

/// A place in the score: a part, a bar (from 1), a voice (1 to
/// [`VOICES`]) and ticks from the bar's start.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Address {
    pub part: PartId,
    pub bar: u32,
    pub voice: u8,
    pub at: u32,
}

impl Address {
    pub const fn new(part: PartId, bar: u32, voice: u8, at: u32) -> Address {
        Address { part, bar, voice, at }
    }
}

/// From one place to another (the end not included), in some parts (none
/// named: the part of `from`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Range {
    pub from: Address,
    pub to: Address,
    #[serde(default)]
    pub parts: Vec<PartId>,
}

/// A written note value: 1 a whole, 2 a half … 64, with dots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Duration {
    pub value: u8,
    #[serde(default)]
    pub dots: u8,
}

impl Duration {
    pub const WHOLE: Duration = Duration::of(1);
    pub const HALF: Duration = Duration::of(2);
    pub const QUARTER: Duration = Duration::of(4);
    pub const EIGHTH: Duration = Duration::of(8);

    pub const fn of(value: u8) -> Duration {
        Duration { value, dots: 0 }
    }

    pub const fn dotted(self) -> Duration {
        Duration {
            value: self.value,
            dots: self.dots + 1,
        }
    }

    /// Whether it's one a page can write: a power of two to 64, up to
    /// three dots that still land on a tick.
    pub fn is_valid(self) -> bool {
        self.value.is_power_of_two() && self.value <= 64 && self.dots <= 3 && self.base().is_multiple_of(1 << self.dots)
    }

    fn base(self) -> u32 {
        4 * TICKS_PER_QUARTER / u32::from(self.value.max(1))
    }

    /// How long it lasts, in ticks.
    pub fn ticks(self) -> u32 {
        let base = self.base();
        (0..=self.dots).map(|dot| base >> dot).sum()
    }
}

/// A barline's kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Barline {
    Double,
    Final,
    StartRepeat,
    EndRepeat,
}

/// One thing written on a staff.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "element", rename_all = "snake_case")]
pub enum Element {
    /// A note: its sounding pitch (a MIDI note), how it's spelt (else the
    /// key's way), its value.
    Note {
        pitch: u8,
        #[serde(default)]
        spelling: Option<Spelling>,
        duration: Duration,
    },
    Rest {
        duration: Duration,
    },
    /// A chart's beat slash, carrying the chord symbol over it.
    Slash {
        duration: Duration,
    },
    /// A chord symbol, as written (`Bbmaj7/D`).
    ChordSymbol {
        symbol: String,
    },
    /// On a note: tied into `to`.
    Tie {
        to: ElementId,
    },
    /// On a note: slurred to `to`.
    Slur {
        to: ElementId,
    },
    /// On the first note of a tuplet: `actual` notes in the time of
    /// `normal`, over `notes` notes.
    Tuplet {
        actual: u8,
        normal: u8,
        notes: u8,
    },
    /// On a note: its beam starts again here.
    BeamBreak,
    /// On a note: `staccato`, `accent`, `marcato`, `tenuto`, `fermata`…
    Articulation {
        name: String,
    },
    /// On a note (or at a place): `pp` … `fff`, `sfz`.
    Dynamic {
        level: String,
    },
    /// On a note: opening (`<`) or closing, lasting `ticks`.
    Hairpin {
        opening: bool,
        ticks: u32,
    },
    Text {
        text: String,
        #[serde(default)]
        above: bool,
    },
    /// On a note: a syllable of verse `verse` (from 1).
    Lyric {
        syllable: String,
        verse: u8,
    },
    /// `treble`, `bass`, `alto`, `tenor`, `percussion`.
    Clef {
        name: String,
    },
    /// Fifths from C (−7 to 7), minor or not.
    Key {
        fifths: i8,
        minor: bool,
    },
    Meter {
        beats: u8,
        unit: u8,
    },
    Tempo {
        bpm: u16,
    },
    Barline {
        kind: Barline,
    },
    /// The endings it is (1, 2…).
    Volta {
        endings: Vec<u8>,
    },
    /// `segno`, `coda`, `fine`, `to coda`.
    Marker {
        name: String,
    },
    LayoutBreak {
        kind: BreakKind,
    },
    /// `bars` bars of rest, drawn as one.
    MultiRest {
        bars: u32,
    },
}

/// Where an element is kept (the vocabulary table, crate docs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum KeptIn {
    /// A MIDI note of the part's item.
    MidiNote,
    /// A notation event at a place in the part's item.
    PlaceEvent,
    /// A notation event on the note it's attached to.
    NoteEvent,
    /// A notation event at a place in the chart item: what every part shares.
    ChartEvent,
    /// The song's tempo map.
    TempoMap,
}

impl Element {
    /// Where it's kept.
    pub fn kept_in(&self) -> KeptIn {
        match self {
            Element::Note { .. } => KeptIn::MidiNote,
            Element::Rest { .. }
            | Element::Slash { .. }
            | Element::ChordSymbol { .. }
            | Element::Text { .. }
            | Element::Lyric { .. }
            | Element::Clef { .. }
            | Element::MultiRest { .. } => KeptIn::PlaceEvent,
            Element::Tie { .. }
            | Element::Slur { .. }
            | Element::Tuplet { .. }
            | Element::BeamBreak
            | Element::Articulation { .. }
            | Element::Dynamic { .. }
            | Element::Hairpin { .. } => KeptIn::NoteEvent,
            Element::Key { .. }
            | Element::Meter { .. }
            | Element::Barline { .. }
            | Element::Volta { .. }
            | Element::Marker { .. }
            | Element::LayoutBreak { .. } => KeptIn::ChartEvent,
            Element::Tempo { .. } => KeptIn::TempoMap,
        }
    }

    /// How long it lasts in its voice, if it takes time there (a note, a
    /// rest, a slash).
    pub fn duration(&self) -> Option<Duration> {
        match self {
            Element::Note { duration, .. } | Element::Rest { duration } | Element::Slash { duration } => Some(*duration),
            _ => None,
        }
    }

    /// Whether it's kept only once, for every part: in the chart part.
    pub fn is_chart_level(&self) -> bool {
        matches!(self.kept_in(), KeptIn::ChartEvent | KeptIn::TempoMap) || matches!(self, Element::MultiRest { .. })
    }

    /// Whether it's attached to a note, never placed alone.
    pub fn is_attached(&self) -> bool {
        self.kept_in() == KeptIn::NoteEvent || matches!(self, Element::Lyric { .. })
    }
}

/// One element where it is: on a note when it's attached.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Placed {
    pub id: ElementId,
    pub at: Address,
    pub element: Element,
    /// The element it's attached to.
    #[serde(default)]
    pub on: Option<ElementId>,
}

/// One part: its name, what it can play (sounding MIDI notes, lowest and
/// highest), how it's written (semitones from sounding: a B♭ clarinet is
/// 2), and whether it holds only a chart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Part {
    pub id: PartId,
    pub name: String,
    pub range: (u8, u8),
    #[serde(default)]
    pub transposition: i8,
    #[serde(default)]
    pub chart_only: bool,
}

impl Part {
    /// The chart part.
    pub fn chart() -> Part {
        Part {
            id: PartId::CHART,
            name: "Chart".into(),
            range: (0, 127),
            transposition: 0,
            chart_only: true,
        }
    }
}

/// The score as the rule reads it: its parts, its bars, every element.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Score {
    pub parts: Vec<Part>,
    /// How many bars.
    pub bars: u32,
    /// The meter at bar 1, until a [`Element::Meter`] changes it.
    pub meter: (u8, u8),
    pub elements: Vec<Placed>,
}

impl Default for Score {
    fn default() -> Score {
        Score::new(1, (4, 4))
    }
}

impl Score {
    /// `bars` empty bars in `meter`, the chart part only.
    pub fn new(bars: u32, meter: (u8, u8)) -> Score {
        Score {
            parts: alloc::vec![Part::chart()],
            bars,
            meter,
            elements: Vec::new(),
        }
    }

    pub fn part(&self, id: PartId) -> Option<&Part> {
        self.parts.iter().find(|part| part.id == id)
    }

    pub fn element(&self, id: ElementId) -> Option<&Placed> {
        self.elements.iter().find(|placed| placed.id == id)
    }

    /// The meter of bar `bar`: the last meter set at or before it.
    pub fn meter_of(&self, bar: u32) -> (u8, u8) {
        self.elements
            .iter()
            .filter(|placed| placed.at.bar <= bar)
            .filter_map(|placed| match placed.element {
                Element::Meter { beats, unit } => Some((placed.at.bar, (beats, unit))),
                _ => None,
            })
            .max_by_key(|(at, _)| *at)
            .map_or(self.meter, |(_, meter)| meter)
    }

    /// How long bar `bar` is, in ticks.
    pub fn bar_ticks(&self, bar: u32) -> u32 {
        let (beats, unit) = self.meter_of(bar);
        u32::from(beats) * 4 * TICKS_PER_QUARTER / u32::from(unit.max(1))
    }

    /// Where bar `bar` starts, ticks from the start of bar 1.
    pub fn bar_start(&self, bar: u32) -> u64 {
        (1..bar).map(|b| u64::from(self.bar_ticks(b))).sum()
    }

    /// The elements in `part`'s voice `voice` of bar `bar` that take time,
    /// in order.
    pub fn in_voice(&self, part: PartId, bar: u32, voice: u8) -> impl Iterator<Item = &Placed> {
        self.elements.iter().filter(move |p| {
            p.at.part == part && p.at.bar == bar && p.at.voice == voice && p.on.is_none() && p.element.duration().is_some()
        })
    }
}

/// The service that holds a score: what it is now, and every edit to it
/// through [`Score::check`]'s rule. The notation document does it over the
/// parts' MIDI items; the fake in memory.
pub trait NotationDocument {
    /// The score as it is now.
    fn score(&self) -> Score;

    /// Do `action`.
    ///
    /// # Errors
    ///
    /// The rule's refusal; nothing is changed.
    fn execute(&mut self, action: NotationAction) -> Result<(), NotationRefusal>;
}

#[cfg(test)]
mod tests;
