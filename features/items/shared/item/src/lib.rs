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
//! Every item has a **timebase** (its own, or its track's, or the
//! project's: the `timebase` contract), its place in beats while that's a
//! beats mode, and a **ruler** (what its content is measured in). Beside
//! them: slip, lock, snap offset, group, loop source, reverse, pitch and
//! preserve-pitch, REAPER's seven fade shapes and their curve, stretch
//! markers, colour and notes, each with its action. What plays them
//! (stretching, reversing, pitch shifting) is each kind's player's.
//! An item's envelopes (volume, pan, mute, pitch) are `automation`'s, by
//! [`ItemId`] (`automation::Target::ItemVolume` and its neighbours).
//!
//! **Not here yet** (today's Items and Takes services have them): takes and
//! the active take (`take`, step 7: one take per item until then), take
//! markers, fixed lane (the comping worker's).
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{boxed::Box, collections::BTreeMap, format, string::String, vec::Vec};

use processor::Processor;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use timebase::{BeatPlace, Placed, Ruler, Timebase};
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

/// How a fade's level moves: REAPER's seven item fade shapes, in its
/// order (`C_FADEINSHAPE`; old Studio's `daw_proto::FadeShape`,
/// `item/item.rs:104`, and its importer, `session/import.rs:870`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FadeShape {
    /// In a straight line.
    #[default]
    Linear,
    FastStart,
    FastEnd,
    FastStartSteep,
    FastEndSteep,
    SlowStartEnd,
    SlowStartEndSteep,
}

impl FadeShape {
    const ALL: [FadeShape; 7] = [
        FadeShape::Linear,
        FadeShape::FastStart,
        FadeShape::FastEnd,
        FadeShape::FastStartSteep,
        FadeShape::FastEndSteep,
        FadeShape::SlowStartEnd,
        FadeShape::SlowStartEndSteep,
    ];

    /// From REAPER's number, 0 to 6; anything else is linear.
    pub fn from_reaper(number: i32) -> FadeShape {
        usize::try_from(number)
            .ok()
            .and_then(|n| FadeShape::ALL.get(n))
            .copied()
            .unwrap_or_default()
    }

    /// REAPER's number for it.
    pub fn to_reaper(self) -> i32 {
        FadeShape::ALL.iter().position(|shape| *shape == self).expect("every shape is listed") as i32
    }
}

/// A fade at one end of an item.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Fade {
    /// In seconds; 0 is no fade.
    pub seconds: f64,
    #[serde(default)]
    pub shape: FadeShape,
    /// How the shape bends, −1 to 1, 0 as drawn: REAPER's `D_FADEINDIR`.
    #[serde(default)]
    pub curve: f64,
}

impl Fade {
    pub const NONE: Fade = Fade {
        seconds: 0.0,
        shape: FadeShape::Linear,
        curve: 0.0,
    };

    pub const fn linear(seconds: f64) -> Fade {
        Fade {
            seconds,
            shape: FadeShape::Linear,
            curve: 0.0,
        }
    }
}

/// Which end of an item a fade is at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FadeEnd {
    In,
    Out,
}

/// The highest and lowest an item's pitch is shifted, in semitones.
pub const MAX_PITCH: f64 = 48.0;

/// A stretch marker, as REAPER and old Studio have it
/// (`daw-proto/src/stretch_marker/types.rs:28`): a place in the item
/// pinned to a place in its content; content between two markers is
/// stretched to fit between them.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct StretchMarker {
    /// Where, in seconds of the item played at its rate: (project time −
    /// the item's position) × its rate.
    pub position: f64,
    /// Which second of its content is pinned there (offset included).
    pub source: f64,
    /// How the rate changes towards the next marker: −1 to 1, 0 steady.
    #[serde(default)]
    pub slope: f64,
}

impl StretchMarker {
    pub const fn new(position: f64, source: f64) -> StretchMarker {
        StretchMarker {
            position,
            source,
            slope: 0.0,
        }
    }
}

/// Stretch markers in order, both their positions and their sources
/// rising, slopes in range.
fn stretch_markers_are_valid(markers: &[StretchMarker]) -> bool {
    markers
        .iter()
        .all(|marker| marker.position.is_finite() && marker.source.is_finite() && (-1.0..=1.0).contains(&marker.slope))
        && markers
            .windows(2)
            .all(|pair| pair[0].position < pair[1].position && pair[0].source < pair[1].source)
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
    /// Its own timebase, or `None` for its track's (`timebase::resolve`).
    #[serde(default)]
    pub timebase: Option<Timebase>,
    /// Its place in beats, while its timebase keeps one. Kept by the
    /// project, never set by an action: see `timebase` for which of this
    /// and the seconds is the truth.
    #[serde(default)]
    pub beats: Option<BeatPlace>,
    /// What its content is measured in: seconds (audio), the project's
    /// beats (MIDI), or its own tempo.
    #[serde(default)]
    pub ruler: Ruler,
    /// Where it snaps, in seconds from its start (0 to its length).
    #[serde(default)]
    pub snap_offset: f64,
    /// A locked item can't be moved, trimmed, split, slipped or sped up.
    #[serde(default)]
    pub locked: bool,
    /// Items in one group are selected and edited together.
    #[serde(default)]
    pub group: Option<u32>,
    /// Its content starts again when it runs out.
    #[serde(default)]
    pub loop_source: bool,
    /// Its content plays backwards.
    #[serde(default)]
    pub reversed: bool,
    /// Pitch shift in semitones, −[`MAX_PITCH`] to [`MAX_PITCH`].
    #[serde(default)]
    pub pitch: f64,
    /// Whether a rate other than 1 keeps the pitch.
    #[serde(default = "yes")]
    pub preserve_pitch: bool,
    /// In order of position.
    #[serde(default)]
    pub stretch_markers: Vec<StretchMarker>,
    /// `0xRRGGBB`, or `None` for its track's.
    #[serde(default)]
    pub color: Option<u32>,
    /// What a person wrote on it.
    #[serde(default)]
    pub notes: String,
}

fn normal_rate() -> f64 {
    1.0
}

/// Old Studio's importer reads a missing preserve-pitch as on
/// (`session/import.rs:589-614`).
fn yes() -> bool {
    true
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
            timebase: None,
            beats: None,
            ruler: Ruler::Time,
            snap_offset: 0.0,
            locked: false,
            group: None,
            loop_source: false,
            reversed: false,
            pitch: 0.0,
            preserve_pitch: true,
            stretch_markers: Vec::new(),
            color: None,
            notes: String::new(),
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
            && (-1.0..=1.0).contains(&self.fade_in.curve)
            && (-1.0..=1.0).contains(&self.fade_out.curve)
            && (0.0..=self.length).contains(&self.snap_offset)
            && (-MAX_PITCH..=MAX_PITCH).contains(&self.pitch)
            && self.ruler.is_valid()
            && self
                .beats
                .is_none_or(|beats| beats.position.is_finite() && beats.length.is_finite() && beats.length >= 0.0)
            && stretch_markers_are_valid(&self.stretch_markers)
    }

    /// Where the timebase rules see it, with its timebase resolved.
    pub fn placed(&self, timebase: Timebase) -> Placed {
        Placed {
            position: self.position,
            length: self.length,
            offset: self.offset,
            rate: self.rate,
            fade_in: self.fade_in.seconds,
            fade_out: self.fade_out.seconds,
            timebase,
            ruler: self.ruler,
            beats: self.beats,
        }
    }

    /// Its place as the timebase rules left it.
    pub fn set_placed(&mut self, placed: &Placed) {
        self.position = placed.position;
        self.length = placed.length;
        self.rate = placed.rate;
        self.fade_in.seconds = placed.fade_in;
        self.fade_out.seconds = placed.fade_out;
        self.beats = placed.beats;
        self.snap_offset = self.snap_offset.min(self.length);
    }

    /// Its stretch markers after its start moves `by` seconds later on the
    /// timeline (a trim or a split): each stays at its place in the song.
    fn shift_markers(&mut self, by: f64) {
        let by = by * self.rate;
        for marker in &mut self.stretch_markers {
            marker.position -= by;
        }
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
        if let Some(id) = action.moves_or_reshapes().filter(|id| self.get(*id).is_some_and(|item| item.locked)) {
            return Err(ItemError::Locked { id });
        }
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
                item.shift_markers(start - item.position);
                item.snap_offset = (item.snap_offset - (start - item.position)).clamp(0.0, (end - start).max(0.0));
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
                second.snap_offset = 0.0;
                second.shift_markers(at - item.position);
                item.length = at - item.position;
                item.fade_out = Fade::NONE;
                item.snap_offset = item.snap_offset.min(item.length);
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
                // A new length keeps each fade's shape.
                (item.fade_in.seconds, item.fade_out.seconds) = (*fade_in, *fade_out);
                if !(*fade_in >= 0.0 && *fade_out >= 0.0 && fade_in + fade_out <= item.length) {
                    return Err(ItemError::FadesDontFit { id: *id });
                }
            }
            ItemAction::SetItemMute { id, muted } => next.item_mut(*id)?.muted = *muted,
            ItemAction::SetItemData { id, data } => next.item_mut(*id)?.data.clone_from(data),
            ItemAction::SetFadeShape { id, end, shape, curve } => {
                if !(-1.0..=1.0).contains(curve) {
                    return Err(ItemError::CurveOutOfRange { curve: *curve });
                }
                let item = next.item_mut(*id)?;
                let fade = match end {
                    FadeEnd::In => &mut item.fade_in,
                    FadeEnd::Out => &mut item.fade_out,
                };
                (fade.shape, fade.curve) = (*shape, *curve);
            }
            ItemAction::SlipItem { id, offset } => {
                let item = next.item_mut(*id)?;
                if !(*offset >= 0.0 && offset.is_finite()) {
                    return Err(ItemError::BeforeItsContent { id: *id });
                }
                // The content moves under the item; stretch markers go with it.
                let by = offset - item.offset;
                for marker in &mut item.stretch_markers {
                    marker.source += by;
                }
                item.offset = *offset;
            }
            ItemAction::SetItemTimebase { id, timebase } => {
                let item = next.item_mut(*id)?;
                item.timebase = *timebase;
                // Pinned again by the project, against its tempo map.
                item.beats = None;
            }
            ItemAction::SetItemRuler { id, ruler } => {
                if !ruler.is_valid() {
                    return Err(ItemError::BadRuler);
                }
                next.item_mut(*id)?.ruler = *ruler;
            }
            ItemAction::SetSnapOffset { id, seconds } => {
                let item = next.item_mut(*id)?;
                if !(0.0..=item.length).contains(seconds) {
                    return Err(ItemError::SnapOutside { id: *id, seconds: *seconds });
                }
                item.snap_offset = *seconds;
            }
            ItemAction::SetItemLock { id, locked } => next.item_mut(*id)?.locked = *locked,
            ItemAction::SetItemGroup { id, group } => next.item_mut(*id)?.group = *group,
            ItemAction::SetLoopSource { id, looped } => next.item_mut(*id)?.loop_source = *looped,
            ItemAction::SetReverse { id, reversed } => next.item_mut(*id)?.reversed = *reversed,
            ItemAction::SetPitch { id, semitones } => {
                if !(-MAX_PITCH..=MAX_PITCH).contains(semitones) {
                    return Err(ItemError::PitchOutOfRange { semitones: *semitones });
                }
                next.item_mut(*id)?.pitch = *semitones;
            }
            ItemAction::SetPreservePitch { id, preserve } => next.item_mut(*id)?.preserve_pitch = *preserve,
            ItemAction::AddStretchMarker { id, marker } => {
                let item = next.item_mut(*id)?;
                let at = item.stretch_markers.partition_point(|other| other.position < marker.position);
                item.stretch_markers.insert(at, *marker);
                if !stretch_markers_are_valid(&item.stretch_markers) {
                    return Err(ItemError::StretchMarkersOutOfOrder { id: *id });
                }
            }
            ItemAction::SetStretchMarker { id, index, marker } => {
                let item = next.item_mut(*id)?;
                *item
                    .stretch_markers
                    .get_mut(*index as usize)
                    .ok_or(ItemError::NoSuchStretchMarker { id: *id, index: *index })? = *marker;
                if !stretch_markers_are_valid(&item.stretch_markers) {
                    return Err(ItemError::StretchMarkersOutOfOrder { id: *id });
                }
            }
            ItemAction::RemoveStretchMarker { id, index } => {
                let item = next.item_mut(*id)?;
                if *index as usize >= item.stretch_markers.len() {
                    return Err(ItemError::NoSuchStretchMarker { id: *id, index: *index });
                }
                item.stretch_markers.remove(*index as usize);
            }
            ItemAction::SetItemColor { id, color } => {
                if color.is_some_and(|color| color > 0xff_ffff) {
                    return Err(ItemError::NotAColor { color: color.unwrap_or_default() });
                }
                next.item_mut(*id)?.color = *color;
            }
            ItemAction::SetItemNotes { id, notes } => next.item_mut(*id)?.notes.clone_from(notes),
        }
        Ok(next)
    }
}

impl ItemAction {
    /// The item this moves, reshapes or re-times, which a lock refuses:
    /// its place, length, rate, fades, content offset and stretch markers.
    /// Removing a locked item is allowed (a track's removal takes its
    /// items), and so is everything that doesn't change where or how its
    /// content plays (mute, colour, notes, its kind's fields, the lock).
    pub fn moves_or_reshapes(&self) -> Option<ItemId> {
        match self {
            ItemAction::MoveItem { id, .. }
            | ItemAction::TrimItem { id, .. }
            | ItemAction::SplitItem { id, .. }
            | ItemAction::SetRate { id, .. }
            | ItemAction::SetFades { id, .. }
            | ItemAction::SetFadeShape { id, .. }
            | ItemAction::SlipItem { id, .. }
            | ItemAction::SetItemTimebase { id, .. }
            | ItemAction::SetItemRuler { id, .. }
            | ItemAction::AddStretchMarker { id, .. }
            | ItemAction::SetStretchMarker { id, .. }
            | ItemAction::RemoveStretchMarker { id, .. } => Some(*id),
            ItemAction::AddItem { .. }
            | ItemAction::RemoveItem { .. }
            | ItemAction::SetItemMute { .. }
            | ItemAction::SetItemData { .. }
            | ItemAction::SetSnapOffset { .. }
            | ItemAction::SetItemLock { .. }
            | ItemAction::SetItemGroup { .. }
            | ItemAction::SetLoopSource { .. }
            | ItemAction::SetReverse { .. }
            | ItemAction::SetPitch { .. }
            | ItemAction::SetPreservePitch { .. }
            | ItemAction::SetItemColor { .. }
            | ItemAction::SetItemNotes { .. } => None,
        }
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
    /// Mute or unmute an item.
    SetItemMute { id: ItemId, muted: bool },
    /// Replace an item's kind-specific fields. Each kind's own actions come down to this.
    SetItemData { id: ItemId, data: KindData },
    /// Set the shape of an item's fade in or out, and how it bends (−1 to 1).
    SetFadeShape { id: ItemId, end: FadeEnd, shape: FadeShape, curve: f64 },
    /// Slip an item's content under it: start `offset` seconds into its content; the item stays where it is.
    SlipItem { id: ItemId, offset: f64 },
    /// Set an item's own timebase, or `null` to use its track's.
    SetItemTimebase { id: ItemId, timebase: Option<Timebase> },
    /// Set what an item's content is measured in: seconds, the project's beats, or its own tempo and meter.
    SetItemRuler { id: ItemId, ruler: Ruler },
    /// Set where an item snaps, in seconds from its start.
    SetSnapOffset { id: ItemId, seconds: f64 },
    /// Lock or unlock an item: a locked item can't be moved, trimmed, split, slipped or retimed.
    SetItemLock { id: ItemId, locked: bool },
    /// Put an item in a group (edited together), or `null` for none.
    SetItemGroup { id: ItemId, group: Option<u32> },
    /// Loop an item's content when it runs out, or not.
    SetLoopSource { id: ItemId, looped: bool },
    /// Play an item's content backwards, or forwards.
    SetReverse { id: ItemId, reversed: bool },
    /// Shift an item's pitch, in semitones (−48 to 48).
    SetPitch { id: ItemId, semitones: f64 },
    /// Whether a rate other than 1 keeps an item's pitch.
    SetPreservePitch { id: ItemId, preserve: bool },
    /// Add a stretch marker to an item; markers stay in order of position and of source.
    AddStretchMarker { id: ItemId, marker: StretchMarker },
    /// Move an item's stretch marker `index` (in order of position) or change its slope.
    SetStretchMarker { id: ItemId, index: u32, marker: StretchMarker },
    /// Remove an item's stretch marker `index`.
    RemoveStretchMarker { id: ItemId, index: u32 },
    /// Colour an item (`0xRRGGBB`), or `null` for its track's colour.
    SetItemColor { id: ItemId, color: Option<u32> },
    /// Write notes on an item.
    SetItemNotes { id: ItemId, notes: String },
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
    #[error("item {} is locked", id.0)]
    Locked { id: ItemId },
    #[error("a fade's curve of {curve} is outside -1 to 1")]
    CurveOutOfRange { curve: f64 },
    #[error("an item's own tempo is outside 1 to 960 bpm, or its meter isn't one")]
    BadRuler,
    #[error("a snap offset of {seconds} s is outside item {}", id.0)]
    SnapOutside { id: ItemId, seconds: f64 },
    #[error("a pitch shift of {semitones} semitones is outside -{MAX_PITCH} to {MAX_PITCH}")]
    PitchOutOfRange { semitones: f64 },
    #[error("item {}'s stretch markers would be out of order, or a slope outside -1 to 1", id.0)]
    StretchMarkersOutOfOrder { id: ItemId },
    #[error("item {} has no stretch marker {index}", id.0)]
    NoSuchStretchMarker { id: ItemId, index: u32 },
    #[error("{color:#x} isn't a colour (0xRRGGBB)")]
    NotAColor { color: u32 },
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
