//! What any kind of thing on a track has: where it is, how long, how far
//! into its content it starts, how fast it plays, its fades, whether it's
//! muted, and **which kind** it is. This crate doesn't list the kinds: a
//! kind is its own contract (`audio-item`), stores its own fields in
//! [`Item::data`], and registers a document part and a player part in
//! [`ItemKinds`]. Moving, trimming, splitting and fading work on any kind,
//! because they're actions on `item`.
//!
//! Positions and lengths are seconds on the timeline (what an imported
//! project holds); beats come with the tempo map.
//!
//! Where an item starts in its content (`offset`) is here, not in a kind:
//! trimming the start and splitting both move it, for every kind.
//!
//! **Not here yet** (today's Items and Takes services have them): takes and
//! the active take (`take`, step 7: one take per item until then), take
//! markers and stretch markers, pitch and preserve-pitch (`stretch`), fade
//! shapes other than linear, snap offset, lock, group, fixed lane, loop
//! source, beat-attach mode, auto-stretch, colour, label, volume envelope.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{boxed::Box, collections::BTreeMap, format, string::String, vec::Vec};

use processor::Processor;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;

/// An item. Chosen by whoever adds it, so two people never pick the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct ItemId(pub u64);

/// The slowest and fastest an item plays.
pub const MIN_RATE: f64 = 0.01;
pub const MAX_RATE: f64 = 100.0;

/// One of a kind's own fields.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum KindValue {
    Flag(bool),
    Number(f64),
    Text(String),
}

/// A kind's own fields, by name: one field per fact, so two people changing
/// two fields of one item both keep their change.
pub type KindData = BTreeMap<String, KindValue>;

/// How a fade's level moves.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FadeShape {
    /// In a straight line.
    #[default]
    Linear,
}

/// A fade at one end of an item.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Fade {
    /// In seconds; 0 is no fade.
    pub seconds: f64,
    #[serde(default)]
    pub shape: FadeShape,
}

impl Fade {
    pub const NONE: Fade = Fade {
        seconds: 0.0,
        shape: FadeShape::Linear,
    };

    pub const fn linear(seconds: f64) -> Fade {
        Fade {
            seconds,
            shape: FadeShape::Linear,
        }
    }
}

/// One item on a track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Item {
    pub id: ItemId,
    pub track: TrackId,
    /// Which kind it is: "audio", "midi", "cue". Each kind names itself.
    pub kind: String,
    /// Where it starts on the timeline, in seconds.
    pub position: f64,
    /// How long it lasts on the timeline, in seconds.
    pub length: f64,
    /// How far into its content it starts, in seconds of content.
    #[serde(default)]
    pub offset: f64,
    /// How fast its content plays: 1 as recorded, 2 twice as fast.
    #[serde(default = "normal_rate")]
    pub rate: f64,
    #[serde(default)]
    pub fade_in: Fade,
    #[serde(default)]
    pub fade_out: Fade,
    #[serde(default)]
    pub muted: bool,
    /// The kind's own fields.
    #[serde(default)]
    pub data: KindData,
}

fn normal_rate() -> f64 {
    1.0
}

impl Item {
    /// An item of `kind` at `position` for `length` seconds, from the start
    /// of its content, at normal speed, with no fades.
    pub fn new(id: ItemId, track: TrackId, kind: &str, position: f64, length: f64) -> Item {
        Item {
            id,
            track,
            kind: kind.into(),
            position,
            length,
            offset: 0.0,
            rate: 1.0,
            fade_in: Fade::NONE,
            fade_out: Fade::NONE,
            muted: false,
            data: KindData::new(),
        }
    }

    /// Where it ends on the timeline.
    pub fn end(&self) -> f64 {
        self.position + self.length
    }

    /// On the timeline, longer than nothing, from inside its content, at a
    /// rate it can play, with fades that fit.
    pub fn is_valid(&self) -> bool {
        let fades = self.fade_in.seconds + self.fade_out.seconds;
        self.position >= 0.0
            && self.position.is_finite()
            && self.length > 0.0
            && self.length.is_finite()
            && self.offset >= 0.0
            && self.offset.is_finite()
            && (MIN_RATE..=MAX_RATE).contains(&self.rate)
            && self.fade_in.seconds >= 0.0
            && self.fade_out.seconds >= 0.0
            && fades <= self.length
    }
}

/// How loud frame `at` of an item `length` frames long is, from its fades
/// alone: a fade in rises in a straight line from 0 on the first frame; a
/// fade out falls so that it would reach 0 on the frame after the last.
/// Frames, not seconds, so every player draws the same fade.
pub fn fade_level(at: i64, length: i64, fade_in: i64, fade_out: i64) -> f64 {
    let mut level = 1.0;
    if at < fade_in {
        level *= at as f64 / fade_in as f64;
    }
    let left = length - at;
    if left < fade_out {
        level *= left as f64 / fade_out as f64;
    }
    level
}

/// Every item, in id order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Items {
    list: Vec<Item>,
}

impl Items {
    /// The items to show and play, from whatever a merged document holds:
    /// invalid ones are left out, a repeated id keeps its first.
    pub fn from_items(items: impl IntoIterator<Item = Item>) -> Items {
        let mut list: Vec<Item> = items.into_iter().filter(Item::is_valid).collect();
        list.sort_by_key(|item| item.id);
        list.dedup_by_key(|item| item.id);
        Items { list }
    }

    pub fn all(&self) -> &[Item] {
        &self.list
    }

    pub fn get(&self, id: ItemId) -> Option<&Item> {
        self.list.iter().find(|item| item.id == id)
    }

    /// The items on one track, in id order.
    pub fn on(&self, track: TrackId) -> impl Iterator<Item = &Item> {
        self.list.iter().filter(move |item| item.track == track)
    }

    fn item_mut(&mut self, id: ItemId) -> Result<&mut Item, ItemError> {
        self.list.iter_mut().find(|item| item.id == id).ok_or(ItemError::NoSuchItem { id })
    }

    /// The items after `action`, or why it's refused. Whether the track
    /// exists is the project's rule, not this one.
    pub fn apply(&self, action: &ItemAction) -> Result<Items, ItemError> {
        let mut next = self.clone();
        match action {
            ItemAction::AddItem { item } => {
                if self.get(item.id).is_some() {
                    return Err(ItemError::ItemExists { id: item.id });
                }
                next.list.push(item.clone());
                next.list.sort_by_key(|item| item.id);
                check(item)?;
            }
            ItemAction::RemoveItem { id } => {
                next.item_mut(*id)?;
                next.list.retain(|item| item.id != *id);
            }
            ItemAction::MoveItem { id, track, position } => {
                let item = next.item_mut(*id)?;
                (item.track, item.position) = (*track, *position);
                check(item)?;
            }
            ItemAction::TrimItem { id, start, end } => {
                let item = next.item_mut(*id)?;
                // Not `start >= end`: a NaN edge is refused too.
                if start.partial_cmp(end) != Some(core::cmp::Ordering::Less) {
                    return Err(ItemError::NotOnTheTimeline { id: *id });
                }
                item.offset += (start - item.position) * item.rate;
                if item.offset < -1e-9 {
                    return Err(ItemError::BeforeItsContent { id: *id });
                }
                item.offset = item.offset.max(0.0);
                (item.position, item.length) = (*start, end - start);
                check(item)?;
            }
            ItemAction::SplitItem { id, at, new_id } => {
                if self.get(*new_id).is_some() {
                    return Err(ItemError::ItemExists { id: *new_id });
                }
                let item = next.item_mut(*id)?;
                if !(*at > item.position && *at < item.end()) {
                    return Err(ItemError::NotInsideItem { id: *id, at: *at });
                }
                if *at < item.position + item.fade_in.seconds || *at > item.end() - item.fade_out.seconds {
                    return Err(ItemError::InsideAFade { id: *id, at: *at });
                }
                let mut second = item.clone();
                second.id = *new_id;
                second.position = *at;
                second.length = item.end() - at;
                second.offset = item.offset + (at - item.position) * item.rate;
                second.fade_in = Fade::NONE;
                item.length = at - item.position;
                item.fade_out = Fade::NONE;
                next.list.push(second);
                next.list.sort_by_key(|item| item.id);
            }
            ItemAction::SetRate { id, rate } => {
                if !(MIN_RATE..=MAX_RATE).contains(rate) {
                    return Err(ItemError::RateOutOfRange { rate: *rate });
                }
                let item = next.item_mut(*id)?;
                // The same content, played faster, takes less time.
                let scale = item.rate / rate;
                item.length *= scale;
                item.fade_in.seconds *= scale;
                item.fade_out.seconds *= scale;
                item.rate = *rate;
                check(item)?;
            }
            ItemAction::SetFades { id, fade_in, fade_out } => {
                let item = next.item_mut(*id)?;
                (item.fade_in, item.fade_out) = (Fade::linear(*fade_in), Fade::linear(*fade_out));
                if !(*fade_in >= 0.0 && *fade_out >= 0.0 && fade_in + fade_out <= item.length) {
                    return Err(ItemError::FadesDontFit { id: *id });
                }
            }
            ItemAction::SlipItem { id, by } => {
                let item = next.item_mut(*id)?;
                item.offset += by * item.rate;
                if !(item.offset >= -1e-9) {
                    return Err(ItemError::BeforeItsContent { id: *id });
                }
                item.offset = item.offset.max(0.0);
            }
            ItemAction::SetItemMute { id, muted } => next.item_mut(*id)?.muted = *muted,
            ItemAction::SetItemData { id, data } => next.item_mut(*id)?.data.clone_from(data),
        }
        Ok(next)
    }
}

fn check(item: &Item) -> Result<(), ItemError> {
    if item.is_valid() {
        Ok(())
    } else {
        Err(ItemError::NotOnTheTimeline { id: item.id })
    }
}

/// Everything anyone can do to an item of any kind. As JSON:
/// `{"action": "move_item", "id": 4, "track": 2, "position": 8.5}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ItemAction {
    /// Add an item, of any kind, to a track.
    AddItem { item: Item },
    /// Remove an item.
    RemoveItem { id: ItemId },
    /// Move an item to a track and a position, in seconds.
    MoveItem { id: ItemId, track: TrackId, position: f64 },
    /// Move an item's edges to `start` and `end`, in seconds; its content stays where it was on the timeline.
    TrimItem { id: ItemId, start: f64, end: f64 },
    /// Cut an item in two at `at` seconds, outside its fades. The second part gets `new_id`.
    SplitItem { id: ItemId, at: f64, new_id: ItemId },
    /// Set how fast an item plays (1 as recorded); its length changes to keep its content.
    SetRate { id: ItemId, rate: f64 },
    /// Set an item's fade in and fade out, in seconds.
    SetFades { id: ItemId, fade_in: f64, fade_out: f64 },
    /// Slide an item's content under its edges by `by` seconds of the
    /// timeline: later content shows when `by` is positive. Its edges stay.
    SlipItem { id: ItemId, by: f64 },
    /// Mute or unmute an item.
    SetItemMute { id: ItemId, muted: bool },
    /// Replace an item's kind-specific fields. Each kind's own actions come down to this.
    SetItemData { id: ItemId, data: KindData },
}

/// Why an item action was refused.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum ItemError {
    #[error("there's no item {}", id.0)]
    NoSuchItem { id: ItemId },
    #[error("item {} already exists", id.0)]
    ItemExists { id: ItemId },
    #[error("item {} would be off the timeline, empty, or with fades longer than itself", id.0)]
    NotOnTheTimeline { id: ItemId },
    #[error("item {} would start before its content does", id.0)]
    BeforeItsContent { id: ItemId },
    #[error("{at} s isn't inside item {}", id.0)]
    NotInsideItem { id: ItemId, at: f64 },
    #[error("{at} s is inside one of item {}'s fades", id.0)]
    InsideAFade { id: ItemId, at: f64 },
    #[error("a rate of {rate} is outside {MIN_RATE} to {MAX_RATE}")]
    RateOutOfRange { rate: f64 },
    #[error("item {}'s fades don't fit in it", id.0)]
    FadesDontFit { id: ItemId },
}

/// The JSON Schema of [`ItemAction`], for the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(ItemAction)
}

// ── kinds ───────────────────────────────────────────────────────────────

/// A kind's document part: how its fields are read from the document.
// conformance:none. A registry part: what it promises (it knows its own
// fields) is each kind's contract's rule, tested there; that every kind has
// one is the assembly's test.
pub trait KindDocument: Send + Sync {
    /// The kind it reads: the same name its items carry.
    fn kind(&self) -> &'static str;
    /// Whether `data` holds this kind's fields, valid. An item that doesn't
    /// is kept in the document and left out of what plays.
    fn is_valid(&self, data: &KindData) -> bool;
}

/// A kind's player part: makes a player for one track's items of the kind.
// conformance:none. A registry part: each player is a processor, tested
// frame by frame and against `processor-conformance` in its own crate.
pub trait KindPlayer: Send + Sync {
    /// The kind it plays.
    fn kind(&self) -> &'static str;
    /// A new player: the processor for the graph (a `timeline` input and an
    /// audio `out`), and the handle that tells it what to play.
    fn player(&self) -> (Box<dyn Processor>, Box<dyn ItemPlayer>);
}

/// Tells one player what to play. Called on the control side whenever the
/// project changes; it never waits for the real-time side.
// conformance:none. What a player plays is checked frame by frame in its
// own crate; nothing comes back through this trait to check.
pub trait ItemPlayer: Send + Sync {
    /// Play these items from now on: one track's items of this kind.
    fn follow(&self, items: &[&Item]);
}

/// Every kind the engine knows, each with its parts. Filled by the
/// assembly. A kind missing a part compiles, and fails
/// [`missing_parts`](Self::missing_parts), which the assembly's test calls.
#[derive(Default)]
pub struct ItemKinds {
    documents: Vec<Box<dyn KindDocument>>,
    players: Vec<Box<dyn KindPlayer>>,
}

impl ItemKinds {
    pub fn with_document(mut self, part: impl KindDocument + 'static) -> Self {
        self.documents.push(Box::new(part));
        self
    }

    pub fn with_player(mut self, part: impl KindPlayer + 'static) -> Self {
        self.players.push(Box::new(part));
        self
    }

    pub fn document(&self, kind: &str) -> Option<&dyn KindDocument> {
        self.documents.iter().find(|part| part.kind() == kind).map(|part| &**part)
    }

    pub fn players(&self) -> impl Iterator<Item = &dyn KindPlayer> {
        self.players.iter().map(|part| &**part)
    }

    /// Whether an item can be played: a kind that has its parts, and data
    /// its document part accepts.
    pub fn plays(&self, item: &Item) -> bool {
        self.document(&item.kind).is_some_and(|part| part.is_valid(&item.data))
    }

    /// Every part a registered kind lacks, as a sentence each. Empty when
    /// every kind is whole.
    pub fn missing_parts(&self) -> Vec<String> {
        let documents = self.documents.iter().map(|part| part.kind());
        let players = self.players.iter().map(|part| part.kind());
        let mut missing: Vec<String> = documents
            .clone()
            .filter(|kind| !players.clone().any(|other| other == *kind))
            .map(|kind| format!("the {kind} kind has a document part but no player"))
            .collect();
        missing.extend(
            players
                .filter(|kind| !documents.clone().any(|other| other == *kind))
                .map(|kind| format!("the {kind} kind has a player but no document part")),
        );
        missing
    }
}

#[cfg(test)]
mod tests;
