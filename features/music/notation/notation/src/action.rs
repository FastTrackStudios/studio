//! Every edit to a score, and every way one is refused.

use alloc::{string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use spelling::{Interval, Spelling};

use crate::{Address, Duration, Element, ElementId, Part, PartId, Range};

/// A layout break after a bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BreakKind {
    Line,
    Page,
    Section,
}

/// How a transposition moves notes: by the interval exactly (chromatic),
/// or by its steps along the key (diatonic: a third up is the key's next
/// third but one, major or minor).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Transposing {
    Chromatic,
    Diatonic,
}

/// What's copied: elements, each ticks after the clip's start in a voice
/// (they land in the part pasted into).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Clip {
    pub elements: Vec<Clipped>,
}

/// One element of a [`Clip`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Clipped {
    pub after: u64,
    pub voice: u8,
    pub element: Element,
}

/// Everything anyone does to a score. New elements carry the ids their
/// maker chose (as the MIDI item's notes do), so every device names them
/// the same.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum NotationAction {
    /// Put `element` at `at` (an attached element: use [`Attach`](Self::Attach)).
    Insert {
        id: ElementId,
        element: Element,
        at: Address,
    },
    /// Take elements away, and what's attached to them (ties and slurs into them too).
    Remove {
        ids: Vec<ElementId>,
    },
    /// A note's sounding pitch, and how it's spelt (none: the key's way).
    SetPitch {
        id: ElementId,
        pitch: u8,
        spelling: Option<Spelling>,
    },
    /// A note's, a rest's or a slash's value.
    SetDuration {
        id: ElementId,
        duration: Duration,
    },
    /// Elements, later by `ticks` (earlier when negative), over barlines.
    Move {
        ids: Vec<ElementId>,
        ticks: i64,
    },
    /// Elements into voice `voice` of their staff.
    SetVoice {
        ids: Vec<ElementId>,
        voice: u8,
    },
    /// Note `from` tied into note `to`: the same pitch, `to` straight after.
    Tie {
        id: ElementId,
        from: ElementId,
        to: ElementId,
    },
    /// Notes `from` to `to` slurred.
    Slur {
        id: ElementId,
        from: ElementId,
        to: ElementId,
    },
    /// The notes `ids` (one after another in a voice) as `actual` in the
    /// time of `normal`.
    MakeTuplet {
        id: ElementId,
        ids: Vec<ElementId>,
        actual: u8,
        normal: u8,
    },
    /// Whether note `on`'s beam starts again at it.
    SetBeam {
        id: ElementId,
        on: ElementId,
        breaks: bool,
    },
    /// `mark` (an articulation, a dynamic, a hairpin, a text, a lyric)
    /// attached to `to`.
    Attach {
        id: ElementId,
        mark: Element,
        to: ElementId,
    },
    /// How a note is spelt, its pitch kept.
    Respell {
        id: ElementId,
        spelling: Spelling,
    },
    /// The notes in `range` moved by `interval`.
    Transpose {
        range: Range,
        interval: Interval,
        mode: Transposing,
    },
    /// `clip` laid in at `at`, its elements' ids counting up from `first`.
    Paste {
        at: Address,
        clip: Clip,
        first: ElementId,
    },
    /// A layout break after bar `bar` (none: taken away).
    SetBreak {
        id: ElementId,
        bar: u32,
        kind: Option<BreakKind>,
    },
    /// `count` empty bars after bar `after` (0: at the start).
    InsertBars {
        after: u32,
        count: u32,
    },
    /// `count` bars from bar `from` taken away, with what's in them.
    DeleteBars {
        from: u32,
        count: u32,
    },
    AddPart {
        part: Part,
    },
    RemovePart {
        part: PartId,
    },
    /// How part `part` is written: semitones from sounding.
    SetTransposition {
        part: PartId,
        semitones: i8,
    },
}

/// Why an edit can't be done. Nothing is changed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "refusal", rename_all = "snake_case")]
pub enum NotationRefusal {
    #[error("there is no element {}", id.0)]
    NoSuchElement { id: ElementId },
    #[error("element {} is already there", id.0)]
    IdTaken { id: ElementId },
    #[error("there is no part {}", part.0)]
    NoSuchPart { part: PartId },
    #[error("there is already a part {}", part.0)]
    PartTaken { part: PartId },
    #[error("there is no bar {bar}")]
    NoSuchBar { bar: u32 },
    #[error("bar {bar} is too full: over by {over_by} ticks")]
    DoesNotFit { bar: u32, over_by: u32 },
    #[error("voice {voice} of bar {bar} already has something there")]
    VoiceFull { bar: u32, voice: u8 },
    #[error("there is no voice {voice} (1 to 4)")]
    NoSuchVoice { voice: u8 },
    #[error("tick {at} isn't in bar {bar}'s meter")]
    NotInMeter { bar: u32, at: u32 },
    #[error("{beats}/{unit} isn't a meter")]
    NotAMeter { beats: u8, unit: u8 },
    #[error("that isn't a note value")]
    NotADuration,
    #[error("{actual} in the time of {normal} over these notes doesn't make a whole tuplet")]
    TupletIncomplete { actual: u8, normal: u8 },
    #[error("part {} holds only a chart", part.0)]
    PartIsChartOnly { part: PartId },
    #[error("that is kept once for every part: put it in the chart part")]
    BelongsToChart,
    #[error("{instrument} can't play note {pitch}")]
    OutOfRange { instrument: String, pitch: u8 },
    #[error("{spelling} doesn't spell note {pitch}")]
    CannotSpell { pitch: u8, spelling: Spelling },
    #[error("element {} isn't a note", id.0)]
    NotANote { id: ElementId },
    #[error("that is attached to a note: attach it")]
    MustBeAttached,
    #[error("that can't be attached to a note")]
    CannotAttach,
    #[error("notes {} and {} can't be tied: the same pitch, one straight after the other", from.0, to.0)]
    CannotTie { from: ElementId, to: ElementId },
    #[error("a slur goes forward in one part")]
    CannotSlur,
    #[error("a score keeps at least one bar")]
    LastBar,
}
