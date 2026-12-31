//! Editing recorded items the way a person edits a song: many items at
//! once, on every track that belongs together, as one step.
//!
//! - [`ArrangeRequest`]: every edit there is. As JSON an edit is
//!   `{"action": "nudge_items", "on": {"items": [4, 5]}, "by": 0.01}`.
//! - [`On`]: what it's done to: items named, or what plays on some tracks,
//!   inside a stretch of time or not.
//! - [`plan()`]: what an edit comes to as ordinary item actions, from the
//!   project alone. The edits that listen first ([`ArrangeRequest::listens`])
//!   are worked out by the editing engine, with the same [`Edited`].
//! - [`Report`]: what it did, or would do, place by place.
//!
//! **What follows what.** Items in one item group, and items that start and
//! end together on the tracks of one edit group (a guitar's amp and its
//! DI), are edited together whichever of them was named. A split puts the
//! later pieces in a group of their own, so the two sides move apart.
//!
//! **What's heard.** An edit on tracks touches the lane that plays, never a
//! take that doesn't. A locked item is left alone.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{string::String, vec::Vec};

use item::{FadeShape, Item, ItemAction, ItemId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;

mod carried;
mod comped;
mod copied;
mod edited;
mod kits;
mod pins;
mod plan;
pub mod pull;
mod reach;
mod rides;
#[cfg(test)]
mod tests;

pub use comped::{Landed, areas_as, carry_plain_moves, comps_along, go_along};
pub use copied::hangs_on;
pub use edited::{Edited, Groups, SHORTEST, from_db, gain_of};
pub use kits::{groups_replaced, hits_go_along};
pub use pins::{pin_at, pin_place, unpinnable};
pub use plan::{CopiedFrom, cut, landing_lane, paste, pieces, plan, plan_scoped, ripple_move};
pub use reach::{held_in_group, media_pair, plays, reached, with_followers};

/// The field an item's data carries while it's a found sound turned down:
/// what it was found to be (`breath`, `click`, `noise`).
pub const FOUND: &str = "found";
/// And the gain it had before, to put back.
pub const FOUND_GAIN: &str = "found_gain";

/// What an edit is done to.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct On {
    /// Edit just the explicitly selected material in this window.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub independent: bool,
    /// These items, and what follows them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<ItemId>,
    /// And what plays on these tracks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tracks: Vec<TrackId>,
    /// Only from here, in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<f64>,
    /// Only up to here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<f64>,
}

impl On {
    /// These items, whole.
    #[must_use]
    pub fn items(items: Vec<ItemId>) -> On {
        On { items, ..On::default() }
    }

    /// The stretch of time it's limited to.
    #[must_use]
    pub fn span(&self) -> (f64, f64) {
        (self.from.unwrap_or(0.0), self.to.unwrap_or(f64::INFINITY))
    }
}

/// What's done about a kind of sound found between phrases.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Treat {
    /// Left as it is.
    #[default]
    Keep,
    /// Turned down by this many dB.
    Lower(f64),
    /// Taken out.
    Cut,
}

/// How loud is measured.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Measure {
    /// The highest sample.
    #[default]
    Peak,
    /// The average level of what sounds (the quiet between left out).
    Average,
    /// Integrated loudness of the channels played, in LUFS.
    Lufs,
}

/// What a part is tightened to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Against {
    /// The attacks on these tracks: the edited kick and snare.
    Hits(Vec<TrackId>),
    /// Another performance of the same part: a lead vocal, the left guitar.
    Lead(TrackId),
    /// The grid, in steps to the beat (4 is sixteenths).
    Grid(u32),
}

impl Against {
    /// The furthest a note is from what it follows, in seconds, when nobody
    /// says. Measured on edited songs: a bass is within 50 ms of the drum
    /// it's played with, and further off it's near one by chance; a double
    /// strays up to 80 ms from its lead.
    #[must_use]
    pub fn window(&self) -> f64 {
        match self {
            Against::Hits(_) | Against::Grid(_) => 0.05,
            Against::Lead(_) => 0.08,
        }
    }
}

/// How a tightened note is moved.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    /// Cut before each attack and moved, crossfaded: nothing is stretched.
    #[default]
    Slice,
    /// Stretched between stretch markers: for long notes and voices.
    Stretch,
}

/// Every edit of items there is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ArrangeRequest {
    /// Split at each of these times.
    SplitItems { on: On, at: Vec<f64> },
    /// Print selected audio before track effects, one file per track.
    GlueItems { on: On },
    /// Print what the tracks' MIDI effects play into their MIDI items, and turn the effects off.
    PrintEffects { on: On },
    /// Move the starts, the ends or both to these times; the sound stays where it is.
    TrimItems {
        on: On,
        #[serde(default)]
        start: Option<f64>,
        #[serde(default)]
        end: Option<f64>,
    },
    /// Move by `by` seconds (earlier below zero), all by the same.
    NudgeItems { on: On, by: f64 },
    /// Slide the sound under the edges by `by` seconds: later sound when positive.
    SlipItems { on: On, by: f64 },
    /// Copies right after, `times` over.
    DuplicateItems {
        on: On,
        #[serde(default = "once")]
        times: u32,
    },
    /// Copies starting at `to`, the first track's going to `track` when
    /// it's given and the others' as far below it as they were.
    CopyItems {
        on: On,
        to: f64,
        #[serde(default)]
        track: Option<TrackId>,
    },
    /// The same, of items given whole: what was cut or copied before.
    PasteItems {
        items: Vec<Item>,
        to: f64,
        #[serde(default)]
        track: Option<TrackId>,
    },
    /// Take items out, or the stretch from `from` to `to` of them; with
    /// `close`, what's later on those tracks moves up; a stretch is taken
    /// out of every lane of them, so takes stay lined up.
    RemoveItems {
        on: On,
        #[serde(default)]
        close: bool,
    },
    /// Room of `seconds` made at `at`: items there split, the later moved on. No tracks: all.
    InsertTime {
        at: f64,
        seconds: f64,
        #[serde(default)]
        tracks: Vec<TrackId>,
    },
    /// Crossfades of `seconds` where one item meets the next; a gap no longer than that is closed by it.
    CrossfadeItems {
        on: On,
        #[serde(default = "short_crossfade")]
        seconds: f64,
        #[serde(default = "equal_power")]
        shape: FadeShape,
    },
    /// Set fades: how long, what shape, how bent (−1 to 1). What isn't given stays.
    FadeItems {
        on: On,
        #[serde(default)]
        fade_in: Option<f64>,
        #[serde(default)]
        fade_out: Option<f64>,
        #[serde(default)]
        shape: Option<FadeShape>,
        #[serde(default)]
        curve: Option<f64>,
    },
    /// Pieces of one recording that still line up made one item again; a
    /// gap of up to `across` seconds between them comes back too.
    JoinPieces {
        on: On,
        #[serde(default = "touching")]
        across: f64,
    },
    /// On each track, each item moved up to the end of the one before it, `gap` seconds between.
    CloseGaps {
        on: On,
        #[serde(default)]
        gap: f64,
    },
    /// Turn items up or down by `by_db` from where they are.
    ChangeGain { on: On, by_db: f64 },
    /// Set items' gain in dB (0 as recorded).
    SetGain { on: On, db: f64 },
    /// Turn items round, or back.
    ReverseItems { on: On },
    /// Found sounds that were turned down, and what was cut between pieces
    /// that still line up, put back as recorded.
    RestoreItems {
        on: On,
        #[serde(default = "any_gap")]
        across: f64,
    },
    /// Turned up or down until each (or, `together`, the loudest) is at `db`.
    NormalizeItems {
        on: On,
        db: f64,
        #[serde(default)]
        by: Measure,
        #[serde(default)]
        together: bool,
    },
    /// Split just before each note or word.
    SplitAtAttacks {
        on: On,
        /// 0 only the clearest, 1 every one.
        #[serde(default = "half")]
        sensitivity: f64,
    },
    /// The silence between phrases taken out.
    StripSilence {
        on: On,
        /// What's quieter is silence; none: judged from the recording's own noise.
        #[serde(default)]
        threshold_db: Option<f64>,
        /// Shorter silences are left.
        #[serde(default = "quarter")]
        least_silence: f64,
        /// Kept before a sound starts, and after it ends.
        #[serde(default = "lead_in")]
        before: f64,
        #[serde(default = "tail")]
        after: f64,
        #[serde(default = "short_crossfade")]
        fade: f64,
    },
    /// Breaths, clicks and noise between phrases, turned down or taken out.
    CleanUp {
        on: On,
        #[serde(default)]
        breaths: Treat,
        #[serde(default)]
        clicks: Treat,
        #[serde(default)]
        noise: Treat,
        #[serde(default = "half")]
        sensitivity: f64,
        /// Places (seconds) whose finding is left alone.
        #[serde(default)]
        leave: Vec<f64>,
    },
    /// A part's notes moved to the drums, a lead part or the grid.
    Tighten {
        on: On,
        to: Against,
        #[serde(default)]
        method: Method,
        /// How far of the way: 0 to 1.
        #[serde(default = "whole")]
        strength: f64,
        /// The furthest a note is moved, in seconds; none: 0.05 to the
        /// drums or the grid, 0.08 to a lead part.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window: Option<f64>,
        #[serde(default = "half")]
        sensitivity: f64,
        /// Notes (seconds, as recorded) left where they are.
        #[serde(default)]
        leave: Vec<f64>,
    },
    /// A stretch marker at each of these times, nothing moved by it.
    PinSound { on: On, at: Vec<f64> },
    /// The stretch marker nearest `at` taken out, or with no time all of them.
    UnpinSound {
        on: On,
        #[serde(default)]
        at: Option<f64>,
    },
    /// The beats of what's played put on the song's beats, stretched
    /// between: whole items, all of them alike, so mics stay in phase.
    ConformToTempo {
        on: On,
        /// Roughly how fast it was played, bpm; none: as the song.
        #[serde(default)]
        near: Option<f64>,
        /// How far of the way: 0 to 1.
        #[serde(default = "whole")]
        strength: f64,
    },
}

/// What's asked without changing anything.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ArrangeQuery {
    /// Closest zero crossing in the direction requested, in project seconds.
    ZeroCrossing {
        tracks: Vec<TrackId>,
        at: f64,
        #[serde(default)]
        back: bool,
    },
    /// What an edit would do, place by place.
    PreviewEdit { request: ArrangeRequest },
    /// How loud an item plays as recorded, its own gain and fades left out
    /// ([`Levels`]): what a gain would come to.
    ItemLevels { item: ItemId },
    /// The next note or word after `at` on these tracks (`back`: the one before).
    NextAttack {
        tracks: Vec<TrackId>,
        at: f64,
        #[serde(default)]
        back: bool,
    },
}

fn once() -> u32 {
    1
}
fn short_crossfade() -> f64 {
    0.010
}
fn equal_power() -> FadeShape {
    FadeShape::EqualPower
}
fn touching() -> f64 {
    0.002
}
fn any_gap() -> f64 {
    60.0
}
fn half() -> f64 {
    0.5
}
fn quarter() -> f64 {
    0.25
}
fn lead_in() -> f64 {
    0.03
}
fn tail() -> f64 {
    0.08
}
fn whole() -> f64 {
    1.0
}

/// What an edit came to: actions to make as one step, and the report.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Outcome {
    pub items: Vec<ItemAction>,
    /// What goes with them: automation and markers when time closes or
    /// opens; what hangs on an item, on the items made of it. After `items`.
    pub carried: Vec<project::ProjectAction>,
    pub report: Report,
}

/// How loud an item is as recorded, before its own gain.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Levels {
    /// The highest it reaches between samples too, dBTP; none, silent.
    pub true_peak_db: Option<f64>,
    /// Integrated loudness, LUFS; none, too short or too quiet to say.
    pub lufs: Option<f64>,
    /// The file it plays: its own rate in Hz, its channels, and its length
    /// in seconds.
    pub rate: u32,
    pub channels: u32,
    pub seconds: f64,
}

/// The highest a gain should take an item, dBTP: what streaming services
/// ask of a master.
pub const TRUE_PEAK_LIMIT: f64 = -1.0;

impl Levels {
    /// The true peak with `gain_db` on it.
    #[must_use]
    pub fn peak_at(&self, gain_db: f64) -> Option<f64> {
        self.true_peak_db.map(|peak| peak + gain_db)
    }

    /// The most gain it takes before it's over [`TRUE_PEAK_LIMIT`].
    #[must_use]
    pub fn most_gain(&self) -> Option<f64> {
        self.true_peak_db.map(|peak| TRUE_PEAK_LIMIT - peak)
    }
}

/// What an edit did, or would do.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Report {
    /// Items changed, and items made.
    pub changed: u32,
    pub made: Vec<ItemId>,
    pub removed: u32,
    /// Items left as they were, and why.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left: Vec<Left>,
    /// The places found, in time order: what a preview shows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spots: Vec<Spot>,
    /// How tight the part was and is, when it was tightened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tightness: Option<Tight>,
    /// The tempo heard, when it was conformed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tempo: Option<Played>,
}

/// How fast a recording was played, bpm.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Played {
    pub bpm: f64,
    pub slowest: f64,
    pub fastest: f64,
}

/// An item left as it was.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Left {
    pub item: ItemId,
    pub why: String,
}

/// One place an edit found.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Spot {
    pub track: TrackId,
    /// `silence`, `breath`, `click`, `noise`, `attack`, `note` or `beat`.
    pub what: String,
    pub start: f64,
    pub end: f64,
    /// Where a tightened note goes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<f64>,
    /// How sure it is, 0 to 1.
    pub sure: f64,
    /// How loud, dBFS.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub db: Option<f64>,
}

/// How far a part's notes are from what they were tightened to, on average.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Tight {
    pub notes: u32,
    pub moved: u32,
    pub before_ms: f64,
    pub after_ms: f64,
    pub worst_ms: f64,
    pub unsure: u32,
}

/// Why an edit was refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum ArrangeError {
    #[error("nothing to edit there: name items, or tracks something plays on")]
    NothingThere,
    #[error("there's no item {}", id.0)]
    NoSuchItem { id: ItemId },
    #[error("there's no track {}", id.0)]
    NoSuchTrack { id: TrackId },
    #[error("{what} can't be {value}")]
    OutOfRange { what: String, value: f64 },
    #[error("{why}")]
    NothingToDo { why: String },
    #[error("this edit listens to the recording: the engine works it out")]
    Listens,
    #[error("the recording couldn't be read: {why}")]
    Media { why: String },
    #[error("stopped part way: nothing was changed")]
    Stopped,
    #[error(transparent)]
    #[serde(untagged)]
    Item(#[from] item::ItemError),
}

impl ArrangeRequest {
    /// Whether it needs the recording heard first.
    #[must_use]
    pub fn listens(&self) -> bool {
        use ArrangeRequest::{CleanUp, ConformToTempo, GlueItems, NormalizeItems, PrintEffects, SplitAtAttacks, StripSilence, Tighten};
        matches!(
            self,
            GlueItems { .. }
                | PrintEffects { .. }
                | NormalizeItems { .. }
                | SplitAtAttacks { .. }
                | StripSilence { .. }
                | CleanUp { .. }
                | Tighten { .. }
                | ConformToTempo { .. }
        )
    }
}
