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
//! **Lanes and takes** are `comping`'s, the same system for both: an item
//! sits on one of its track's lanes ([`Item::lane`]); an item's takes are
//! the lanes of a `Comping` the project keeps for the item, and which take
//! sounds is that comping's choice. What's truly a take's own is here,
//! keyed by its lane: where it starts in its content, the kind's fields
//! for it, its rating and its markers ([`Take`]). A take's name is its
//! lane's. An item's comping counts in the item's **content seconds**
//! ([`Item::content_time`]), so moving, trimming, splitting and slipping
//! leave its areas where they were in the content.
//!
//! **Not here yet** (today's Items service has them): label; a take's own
//! volume, pan and channel mode (its kind's fields can carry them);
//! drum-hit marks on take markers (the drums' own).
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod item_list;
pub use item_list::ItemList;
mod shared_list;

pub use self::shared_list::SharedList;

use alloc::{
    boxed::Box,
    collections::{BTreeMap, BTreeSet},
    format,
    string::String,
    sync::Arc,
    vec::Vec,
};

use comping::LaneId;
use processor::{Direction, Port, Processor};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tempo_map::TempoMap;
use timebase::{BeatPlace, Placed, Ruler, Timebase, Timebases};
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
///
/// Shared until written: a copy of an item shares its fields (a MIDI
/// item's notes, an audio item's source) with the item it was copied from,
/// and a write copies only that item's fields. A project of 25,000 items is
/// copied whole whenever one item changes, and copying every item's fields
/// with it was most of an edit. It reads as the map it is (`Deref`).
#[derive(Clone, Default)]
pub struct KindData(Arc<BTreeMap<String, KindValue>>);

impl KindData {
    #[must_use]
    pub fn new() -> KindData {
        KindData::default()
    }

    /// Whether this and `other` are one map, shared (no field written
    /// since one was copied from the other): what a view keeps what it made
    /// of an item's fields by.
    #[must_use]
    pub fn shares(&self, other: &KindData) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// The shared map's address: what a copy shares with this one (while
    /// either is alive), to keep what was worked out of it by.
    #[must_use]
    pub fn address(&self) -> usize {
        Arc::as_ptr(&self.0).cast::<()>() as usize
    }
}

impl core::ops::Deref for KindData {
    type Target = BTreeMap<String, KindValue>;
    fn deref(&self) -> &BTreeMap<String, KindValue> {
        &self.0
    }
}

impl core::ops::DerefMut for KindData {
    fn deref_mut(&mut self) -> &mut BTreeMap<String, KindValue> {
        Arc::make_mut(&mut self.0)
    }
}

/// Two copies sharing their fields are equal without looking at them.
impl PartialEq for KindData {
    fn eq(&self, other: &KindData) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0 == other.0
    }
}

impl core::fmt::Debug for KindData {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.0.fmt(f)
    }
}

impl From<BTreeMap<String, KindValue>> for KindData {
    fn from(map: BTreeMap<String, KindValue>) -> KindData {
        KindData(Arc::new(map))
    }
}

impl FromIterator<(String, KindValue)> for KindData {
    fn from_iter<I: IntoIterator<Item = (String, KindValue)>>(fields: I) -> KindData {
        KindData(Arc::new(fields.into_iter().collect()))
    }
}

impl<const N: usize> From<[(String, KindValue); N]> for KindData {
    fn from(fields: [(String, KindValue); N]) -> KindData {
        fields.into_iter().collect()
    }
}

impl Extend<(String, KindValue)> for KindData {
    fn extend<I: IntoIterator<Item = (String, KindValue)>>(&mut self, fields: I) {
        Arc::make_mut(&mut self.0).extend(fields);
    }
}

impl IntoIterator for KindData {
    type Item = (String, KindValue);
    type IntoIter = alloc::collections::btree_map::IntoIter<String, KindValue>;
    fn into_iter(self) -> Self::IntoIter {
        Arc::try_unwrap(self.0).unwrap_or_else(|shared| (*shared).clone()).into_iter()
    }
}

impl<'a> IntoIterator for &'a KindData {
    type Item = (&'a String, &'a KindValue);
    type IntoIter = alloc::collections::btree_map::Iter<'a, String, KindValue>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl Serialize for KindData {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for KindData {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<KindData, D::Error> {
        BTreeMap::deserialize(deserializer).map(KindData::from)
    }
}

impl JsonSchema for KindData {
    fn schema_name() -> alloc::borrow::Cow<'static, str> {
        <BTreeMap<String, KindValue>>::schema_name()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        <BTreeMap<String, KindValue>>::json_schema(generator)
    }

    fn inline_schema() -> bool {
        <BTreeMap<String, KindValue>>::inline_schema()
    }
}

/// How a fade's level moves: REAPER's seven item fade shapes, in its
/// order (`C_FADEINSHAPE`; old Studio's `daw_proto::FadeShape`,
/// `item/item.rs:104`, and its importer, `session/import.rs:870`), and the
/// one its automatic crossfades write as `1.1`.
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
    /// Close to equal power (0.7098 halfway, sin's 0.7071): REAPER's
    /// automatic crossfades, written `1.1` in its files.
    EqualPower,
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

    /// From REAPER's number: 0 to 6, or one of them and a tenth, as its
    /// automatic crossfades write. Measured from its renders, `1.1` is
    /// [`FadeShape::EqualPower`], `5.1` plays as 6 and every other tenth
    /// as its whole number; anything else is linear.
    pub fn from_reaper(number: f64) -> FadeShape {
        // Toward zero, as `trunc` (not in `core`): REAPER's numbers are small.
        let whole = number as i64 as f64;
        let tenth = number - whole > 0.05;
        match (whole as i32, tenth) {
            (1, true) => FadeShape::EqualPower,
            (5, true) => FadeShape::SlowStartEndSteep,
            (whole, _) => usize::try_from(whole)
                .ok()
                .and_then(|n| FadeShape::ALL.get(n))
                .copied()
                .unwrap_or_default(),
        }
    }

    /// REAPER's number for it.
    pub fn to_reaper(self) -> f64 {
        match self {
            FadeShape::EqualPower => 1.1,
            shape => FadeShape::ALL
                .iter()
                .position(|listed| *listed == shape)
                .expect("every other shape is listed") as f64,
        }
    }

    /// [`level`](Self::level) bent by `curve` (−1 to 1), as REAPER bends
    /// it: the shape's level mixed with its curve's extreme, `|curve|` of
    /// the way, the extreme `x⁴` for a curve above 0 and `1 − (1 − x)⁴`
    /// below for linear, fast end and the two steep shapes (`x²` and
    /// `1 − (1 − x)²` for fast end), and `x⁴` for fast start above 0.
    /// Measured from REAPER 7's renders of a constant signal through each
    /// shape at curves −1, −0.5, −0.25, 0.25, 0.5 and 1: each matches to
    /// 3e-8 (a 32-bit float's step). Fast start below 0, the two slow
    /// shapes and equal power bend another way, not yet measured: they
    /// play at curve 0 ([`bends`](Self::bends) says which).
    pub fn bent(self, x: f64, curve: f64) -> f64 {
        let level = self.level(x);
        let curve = if curve.is_nan() { 0.0 } else { curve.clamp(-1.0, 1.0) };
        if curve == 0.0 || !self.bends(curve) {
            return level;
        }
        let x = x.clamp(0.0, 1.0);
        // By hand: `core` has no `powi`, and this crate has no `std`.
        let squared = |t: f64| t * t;
        let extreme = match (self, curve > 0.0) {
            (FadeShape::FastEnd, true) => squared(x),
            (FadeShape::FastEnd, false) => 1.0 - squared(1.0 - x),
            (_, true) => squared(squared(x)),
            (_, false) => 1.0 - squared(squared(1.0 - x)),
        };
        (1.0 - curve.abs()) * level + curve.abs() * extreme
    }

    /// Whether `curve` bends this shape as REAPER does here (see
    /// [`bent`](Self::bent)); one it doesn't plays at curve 0.
    pub fn bends(self, curve: f64) -> bool {
        match self {
            FadeShape::Linear | FadeShape::FastEnd | FadeShape::FastStartSteep | FadeShape::FastEndSteep => true,
            FadeShape::FastStart => curve >= 0.0,
            FadeShape::SlowStartEnd | FadeShape::SlowStartEndSteep | FadeShape::EqualPower => curve == 0.0,
        }
    }

    /// A fade in's level `x` of the way through it (0 to 1), as REAPER
    /// plays the shape at curve 0; a fade out is the same curve read from
    /// its end (`level(1 - x)`). Measured from REAPER 7's renders of a
    /// constant signal: fast start is `x(2 - x)`, slow start and end is
    /// smoothstep, the steep one two quartics meeting at the middle, and
    /// fast end and the two steep fast shapes are straight lines until
    /// their curve bends them. Equal power is a quartic starting at sin's
    /// slope (π/2) and ending flat, fitted to REAPER's render to 3e-8.
    pub fn level(self, x: f64) -> f64 {
        let x = x.clamp(0.0, 1.0);
        match self {
            FadeShape::Linear | FadeShape::FastEnd | FadeShape::FastStartSteep | FadeShape::FastEndSteep => x,
            FadeShape::FastStart => x * (2.0 - x),
            FadeShape::SlowStartEnd => x * x * (3.0 - 2.0 * x),
            FadeShape::SlowStartEndSteep => {
                let quartic = |at: f64| 0.5 * (2.0 * at) * (2.0 * at) * (2.0 * at) * (2.0 * at);
                if x < 0.5 { quartic(x) } else { 1.0 - quartic(1.0 - x) }
            }
            FadeShape::EqualPower => {
                use core::f64::consts::PI;
                x * (PI / 2.0 + x * ((4.0 - 1.25 * PI) + x * ((PI - 4.0) + x * (1.0 - PI / 4.0))))
            }
        }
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
    /// Which of its track's lanes it sits on; none when the track has no
    /// lanes (it always plays).
    #[serde(default)]
    pub lane: Option<LaneId>,
    /// Its takes' own content and marks, by the lane of the item's comping
    /// each is, in lane order (every action keeps them so); a take with none
    /// here plays the item's own `offset` and `data`.
    #[serde(default)]
    pub takes: Vec<Take>,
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
    /// A display name independent of the source file. Empty uses the source or kind.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// What a person wrote on it.
    #[serde(default)]
    pub notes: String,
}

/// How a take is rated: REAPER's rank markers (`TakeRating`, `item/take.rs`
/// at `6985ad98f`): `:)` to `:)))))` up, `:(` down.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Rating {
    /// 1 to 5 stars.
    Up(u8),
    Down,
}

impl Rating {
    /// From a REAPER rank marker's name (`TakeRating::from_marker_name`).
    pub fn from_marker_name(name: &str) -> Option<Rating> {
        let rest = name.trim().strip_prefix(':')?;
        if rest.is_empty() {
            None
        } else if rest.bytes().all(|byte| byte == b')') {
            Some(Rating::Up(rest.len().clamp(1, 5) as u8))
        } else if rest.bytes().all(|byte| byte == b'(') {
            Some(Rating::Down)
        } else {
            None
        }
    }

    /// As a REAPER rank marker's name.
    pub fn to_marker_name(self) -> String {
        match self {
            Rating::Up(stars) => format!(":{}", ")".repeat(usize::from(stars.clamp(1, 5)))),
            Rating::Down => String::from(":("),
        }
    }

    /// Whether it's a rating there is: 1 to 5 stars up, or down.
    pub fn is_valid(self) -> bool {
        match self {
            Rating::Up(stars) => (1..=5).contains(&stars),
            Rating::Down => true,
        }
    }
}

/// A take marker. Chosen by whoever adds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct TakeMarkerId(pub u64);

/// A mark on a take's content: at a place in the recording, so it stays
/// put however the item is cut, slipped or moved (`TakeMarker`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TakeMarker {
    pub id: TakeMarkerId,
    /// Duration in source seconds. A point has no duration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<f64>,
    /// Seconds into the take's content.
    pub at: f64,
    #[serde(default)]
    pub name: String,
    /// `0xRRGGBB`, or the default.
    #[serde(default)]
    pub color: Option<u32>,
}

/// What's a take's own: its content's start, the kind's fields for it,
/// its rating and its marks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Take {
    /// The take's own RGB colour, independent of the item colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<u32>,
    /// The lane of the item's comping this take is.
    pub lane: LaneId,
    /// How far into its content the item starts, for this take.
    #[serde(default)]
    pub offset: f64,
    /// The kind's own fields for this take (its source, its gain…).
    #[serde(default)]
    pub data: KindData,
    #[serde(default)]
    pub rating: Option<Rating>,
    /// In content order.
    #[serde(default)]
    pub markers: Vec<TakeMarker>,
}

impl Take {
    /// A take on `lane` playing `data` from `offset`.
    pub fn new(lane: LaneId, offset: f64, data: KindData) -> Take {
        Take {
            color: None,
            lane,
            offset,
            data,
            rating: None,
            markers: Vec::new(),
        }
    }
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
            lane: None,
            takes: Vec::new(),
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
            name: String::new(),
            notes: String::new(),
        }
    }

    /// Whether it plays its content backwards, from its end: only a recording
    /// does. Players of notes and pictures read them forwards whatever it says.
    pub fn backwards(&self) -> bool {
        self.reversed && self.kind == "audio"
    }

    /// Where timeline time `at` is in the item's content, in seconds: the
    /// clock its comping counts in. One that plays backwards has its content's
    /// start, `offset`, at its end.
    pub fn content_time(&self, at: f64) -> f64 {
        let into = if self.backwards() { self.end() - at } else { at - self.position };
        self.offset + into * self.rate
    }

    /// Where content time `at` is on the timeline.
    pub fn timeline_time(&self, at: f64) -> f64 {
        let into = (at - self.offset) / self.rate;
        if self.backwards() {
            self.end() - into
        } else {
            self.position + into
        }
    }

    /// Where content from `start` to `end` is on the timeline, earliest first.
    pub fn timeline_span(&self, start: f64, end: f64) -> (f64, f64) {
        let (a, b) = (self.timeline_time(start), self.timeline_time(end));
        if a <= b { (a, b) } else { (b, a) }
    }

    /// How far each edge can be pulled out before its content runs out, in
    /// seconds of the timeline: before its start and after its end. Only the
    /// content's start is known here, so one of the two has no limit.
    pub fn room(&self) -> (f64, f64) {
        let first = self.takes.iter().map(|take| take.offset).fold(self.offset, f64::min);
        let room = first / self.rate;
        if self.backwards() {
            (f64::INFINITY, room)
        } else {
            (room, f64::INFINITY)
        }
    }

    /// Its edges put at `start` and `end`, what it plays between them staying
    /// where it was in the song: its content, every take's, its stretch
    /// markers and where it snaps. The rule every cut goes by; its fades are
    /// the caller's.
    pub fn cut_to(&mut self, start: f64, end: f64) {
        let by = if self.backwards() {
            self.end() - end
        } else {
            start - self.position
        } * self.rate;
        self.shift_content(by);
        for marker in &mut self.stretch_markers {
            marker.position -= by;
        }
        self.snap_offset = (self.snap_offset - (start - self.position)).clamp(0.0, (end - start).max(0.0));
        (self.position, self.length) = (start, end - start);
    }

    /// The take on `lane`, if it has content of its own.
    pub fn take(&self, lane: LaneId) -> Option<&Take> {
        self.takes.iter().find(|take| take.lane == lane)
    }

    /// What `lane` plays: its take's offset and fields, or the item's own.
    pub fn content(&self, lane: LaneId) -> (f64, &KindData) {
        self.take(lane).map_or((self.offset, &self.data), |take| (take.offset, &take.data))
    }

    /// The take on `lane`, made from the item's own content if it has none.
    fn take_mut(&mut self, lane: LaneId) -> &mut Take {
        // Takes are kept in lane order, however they're made.
        let at = match self.takes.binary_search_by_key(&lane, |take| take.lane) {
            Ok(at) => at,
            Err(at) => {
                self.takes.insert(at, Take::new(lane, self.offset, self.data.clone()));
                at
            }
        };
        &mut self.takes[at]
    }

    /// Move where the item starts in its content by `by` seconds, and
    /// every take's with it (a trim or a split moves them all).
    fn shift_content(&mut self, by: f64) {
        self.offset += by;
        for take in &mut self.takes {
            take.offset += by;
        }
    }

    /// It starts where the tempo is `now`, not `was`: content counted in the
    /// project's beats still starts at the same beat of it, every take's too.
    /// (Its offset is kept in seconds of the tempo where it starts.)
    pub fn on_the_same_beat(&mut self, was: f64, now: f64) {
        if self.ruler != Ruler::Project || was == now {
            return;
        }
        self.offset *= was / now;
        for take in &mut self.takes {
            take.offset *= was / now;
        }
    }

    /// Where it ends on the timeline.
    pub fn end(&self) -> f64 {
        self.position + self.length
    }

    /// Keep both edges of a short imported audio edit. Some editors let
    /// the two fades cross (or extend past the clip). The player already
    /// multiplies the two ramps. Ordinary trims still require room for both.
    pub fn keep_overlapping_fades(&mut self) {
        if self.kind == "audio" && self.fade_in.seconds + self.fade_out.seconds > self.length {
            self.data.insert("overlapping_fades".into(), KindValue::Flag(true));
        }
    }

    fn overlapping_fades(&self) -> bool {
        self.kind == "audio" && self.data.get("overlapping_fades") == Some(&KindValue::Flag(true))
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
            && (fades <= self.length || (fades.is_finite() && self.overlapping_fades()))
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

    /// Its fades and snap point made to fit its length: worked out from
    /// other numbers they come out a hair too long, and two people changing
    /// one item at once (one its end, one its fade) leave a fade longer than
    /// the item. Never a reason to lose the item.
    fn fit(&mut self) {
        let fades = self.fade_in.seconds + self.fade_out.seconds;
        if !(self.length > 0.0 && self.length.is_finite() && fades.is_finite()) {
            return;
        }
        self.snap_offset = self.snap_offset.min(self.length);
        if fades > self.length && !self.overlapping_fades() && self.fade_in.seconds >= 0.0 && self.fade_out.seconds >= 0.0 {
            self.fade_in.seconds = (self.fade_in.seconds * (self.length / fades)).min(self.length);
            self.fade_out.seconds = self.length - self.fade_in.seconds;
            while self.fade_in.seconds + self.fade_out.seconds > self.length {
                self.fade_out.seconds = self.fade_out.seconds.next_down().max(0.0);
            }
        }
    }

    /// Played at `rate`, its snap point still at the same place of its
    /// content.
    fn play_at(&mut self, rate: f64) {
        self.snap_offset *= self.rate / rate;
        self.rate = rate;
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
        self.play_at(placed.rate);
        self.fade_in.seconds = placed.fade_in;
        self.fade_out.seconds = placed.fade_out;
        self.beats = placed.beats;
        self.fit();
    }
}

/// A fade in frames, as a player draws it: how long, its shape and its
/// curve ([`Fade::curve`]).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FadeFrames {
    pub frames: i64,
    pub shape: FadeShape,
    pub curve: f64,
}

impl FadeFrames {
    pub const fn linear(frames: i64) -> FadeFrames {
        FadeFrames {
            frames,
            shape: FadeShape::Linear,
            curve: 0.0,
        }
    }

    /// `fade` as `frames` frames long.
    pub const fn of(fade: &Fade, frames: i64) -> FadeFrames {
        FadeFrames {
            frames,
            shape: fade.shape,
            curve: fade.curve,
        }
    }
}

/// How loud frame `at` of an item `length` frames long is, from its fades
/// alone: a fade in rises from 0 on the first frame; a fade out falls so
/// that it would reach 0 on the frame after the last; each follows its
/// [`FadeShape::level`]. Frames, not seconds, so every player draws the
/// same fade. An item that doesn't start or end on a frame:
/// [`fade_level_placed`].
pub fn fade_level(at: i64, length: i64, fade_in: FadeFrames, fade_out: FadeFrames) -> f64 {
    fade_level_placed(at, FadeEdges::whole(length), fade_in, fade_out)
}

/// Where an item's fades start and end, in frames from its first one (the
/// frame nearest its start).
///
/// REAPER plays an item from the frame nearest its start to the one
/// before the frame nearest its end. Its fade in rises from the item's
/// start as it is, between frames. Its fade out reaches 0 the item's
/// length, rounded, after its first frame, which isn't always where it
/// stops playing. Measured from REAPER 7's renders of a constant signal
/// through items starting 0.48, 0.9 and 0.3 of a frame late, ending
/// 0.48, 0.9 and 0.7 late: every frame of each fade to 3e-8.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FadeEdges {
    /// The item's start, from its first frame (−0.5 to 0.5).
    pub fade_in_from: f64,
    /// Where its fade out reaches 0.
    pub fade_out_to: i64,
}

impl FadeEdges {
    /// An item that starts on a frame and lasts `length` whole frames.
    pub const fn whole(length: i64) -> FadeEdges {
        FadeEdges {
            fade_in_from: 0.0,
            fade_out_to: length,
        }
    }

    /// An item starting `start` frames into the timeline (its first frame,
    /// `start` rounded) and lasting `length`, as REAPER places its fades.
    pub fn placed(start: f64, length: f64) -> FadeEdges {
        let nearest = |frames: f64| {
            if frames < 0.0 {
                -((-frames + 0.5) as i64)
            } else {
                (frames + 0.5) as i64
            }
        };
        FadeEdges {
            fade_in_from: start - nearest(start) as f64,
            fade_out_to: nearest(length),
        }
    }
}

/// [`fade_level`] for an item whose fades are placed by `edges`.
pub fn fade_level_placed(at: i64, edges: FadeEdges, fade_in: FadeFrames, fade_out: FadeFrames) -> f64 {
    let mut level = 1.0;
    let into = at as f64 - edges.fade_in_from;
    if fade_in.frames > 0 && into < fade_in.frames as f64 {
        level *= fade_in.shape.bent(into / fade_in.frames as f64, fade_in.curve);
    }
    let left = edges.fade_out_to - at;
    if fade_out.frames > 0 && left < fade_out.frames {
        // A fade out's curve bends it the other way: REAPER's `D_FADEOUTDIR`
        // at 1 holds a fade out up longer, as −1 does a fade in.
        level *= fade_out.shape.bent(left as f64 / fade_out.frames as f64, -fade_out.curve);
    }
    level
}

/// Every item, in id order.
///
/// Shared, not copied, when the project is: a project of 25,000 items is
/// copied for every edit, and an edit changes one item. A first write copies
/// the directory and the touched page, leaving unrelated pages shared.
#[derive(Debug, Clone, Default)]
pub struct Items {
    list: Arc<ItemList>,
    changes: Option<Arc<Changes>>,
}

/// A document publication names an exact pair of immutable roots. A
/// subsequent write through Arc::make_mut detaches the weak pointer even
/// when only one strong owner remains. No previous project is kept alive.
#[derive(Debug)]
struct Changes {
    from: alloc::sync::Weak<ItemList>,
    to: alloc::sync::Weak<ItemList>,
    ids: Vec<ItemId>,
}

/// Two copies sharing one list are equal without looking at it: a window
/// asks whether the project changed every frame, and comparing 25,000
/// items to themselves was most of a frame (`Arc`'s own `==` only takes
/// that shortcut for `Eq` contents, which items, holding floats, aren't).
impl PartialEq for Items {
    fn eq(&self, other: &Items) -> bool {
        Arc::ptr_eq(&self.list, &other.list) || self.list == other.list
    }
}

impl Items {
    /// The items to show and play, from whatever a merged document holds:
    /// fades too long for their item are made to fit, invalid items are left
    /// out, a repeated id keeps its first.
    pub fn from_items(items: impl IntoIterator<Item = Item>) -> Items {
        let mut list: Vec<Item> = items
            .into_iter()
            .map(|mut item| {
                item.fit();
                item
            })
            .filter(Item::is_valid)
            .map(|mut item| {
                // One rule for takes' order, whatever a merge or an importer left: by lane.
                item.takes.sort_by_key(|take| take.lane);
                item.takes.dedup_by_key(|take| take.lane);
                item
            })
            .collect();
        list.sort_by_key(|item| item.id);
        list.dedup_by_key(|item| item.id);
        Items {
            list: Arc::new(ItemList::sorted(list)),
            changes: None,
        }
    }

    /// Publish all keys written in a single document transaction. The
    /// writer may include no-ops, duplicates and keys in any order.
    pub fn publish_changes(&mut self, before: &Self, mut ids: Vec<ItemId>) {
        if self.shares(before) {
            return;
        }
        ids.sort_unstable();
        ids.dedup();
        ids.retain(|id| self.get(*id) != before.get(*id));
        #[cfg(any(debug_assertions, test))]
        assert_eq!(ids, before.list.changed_ids(&self.list));
        self.changes = Some(Arc::new(Changes {
            from: Arc::downgrade(&before.list),
            to: Arc::downgrade(&self.list),
            ids,
        }));
    }

    /// Reuse the publication only across exactly one matching step. A
    /// skipped version or a separately loaded copy uses the page diff.
    #[must_use]
    pub fn changed_since(&self, before: &Self) -> alloc::borrow::Cow<'_, [ItemId]> {
        use alloc::borrow::Cow;
        if self.shares(before) {
            return Cow::Borrowed(&[]);
        }
        if let Some(change) = &self.changes
            && change.from.as_ptr() == Arc::as_ptr(&before.list)
            && change.to.as_ptr() == Arc::as_ptr(&self.list)
        {
            return Cow::Borrowed(&change.ids);
        }
        Cow::Owned(before.list.changed_ids(&self.list))
    }

    /// Whether this and `other` are one list, shared (neither changed
    /// since one was copied from the other): what a view keeps what it made
    /// of the items by.
    #[must_use]
    pub fn shares(&self, other: &Items) -> bool {
        Arc::ptr_eq(&self.list, &other.list)
    }

    pub fn all(&self) -> &ItemList {
        &self.list
    }

    pub fn get(&self, id: ItemId) -> Option<&Item> {
        self.list.find(id).ok().map(|at| self.list.at(at))
    }

    /// The items on one track, in id order.
    pub fn on(&self, track: TrackId) -> impl Iterator<Item = &Item> {
        self.list.iter().filter(move |item| item.track == track)
    }

    /// What an [`ItemAction::PlaceItem`] is, as the actions that do it:
    /// the item moved there (or its copy added there), then a crossfade
    /// with each item it overlaps on that track, the overlap faded out of
    /// the earlier and into the later. One lying inside the other keeps its
    /// fades, as does an item a fade wouldn't fit in. Anything else is itself.
    pub fn placing(&self, action: &ItemAction) -> Result<Vec<ItemAction>, ItemError> {
        let ItemAction::PlaceItem { id, track, position, copy } = action else {
            return Ok(alloc::vec![action.clone()]);
        };
        let original = self.get(*id).ok_or(ItemError::NoSuchItem { id: *id })?;
        let landed = Item {
            id: copy.unwrap_or(*id),
            track: *track,
            position: *position,
            ..original.clone()
        };
        let mut actions = alloc::vec![match copy {
            Some(_) => ItemAction::AddItem { item: landed.clone() },
            None => ItemAction::MoveItem {
                id: *id,
                track: *track,
                position: *position
            },
        }];
        for other in self
            .all()
            .iter()
            .filter(|other| other.id != landed.id && other.track == landed.track && other.lane == landed.lane)
        {
            let (start, end) = (landed.position.max(other.position), landed.end().min(other.end()));
            if end <= start {
                continue;
            }
            let overlap = end - start;
            let (earlier, later) = if other.position <= landed.position {
                (other, &landed)
            } else {
                (&landed, other)
            };
            if earlier.end() >= later.end() || later.position <= earlier.position {
                // One lies inside the other: neither leads into the other.
                continue;
            }
            let fit = |item: &Item, fade_in: f64, fade_out: f64| {
                (fade_in + fade_out <= item.length).then_some(ItemAction::SetFades {
                    id: item.id,
                    fade_in,
                    fade_out,
                })
            };
            actions.extend(fit(earlier, earlier.fade_in.seconds, overlap));
            actions.extend(fit(later, overlap, later.fade_out.seconds));
        }
        Ok(actions)
    }

    fn item_mut(&mut self, id: ItemId) -> Result<&mut Item, ItemError> {
        let at = self.list.find(id).map_err(|_| ItemError::NoSuchItem { id })?;
        Ok(Arc::make_mut(&mut self.list).at_mut(at))
    }

    /// Change the items in place, each through `change`, keeping the list
    /// shared when `change` changes none (it says whether it changed one).
    /// `change` mustn't change an item's id.
    pub fn update(&mut self, mut change: impl FnMut(&Item) -> Option<Item>) {
        let changed: Vec<_> = self
            .list
            .iter()
            .filter_map(|item| {
                let new = change(item)?;
                debug_assert_eq!(new.id, item.id, "an update keeps the item's id");
                Some(new)
            })
            .collect();
        for new in changed {
            let id = new.id;
            *self.item_mut(id).expect("an item just read") = new;
        }
    }

    /// Change one item through `change`, the list kept shared when it says
    /// there's nothing to change (or there's no such item).
    pub fn update_one(&mut self, id: ItemId, change: impl FnOnce(&Item) -> Option<Item>) {
        let Ok(at) = self.list.find(id) else {
            return;
        };
        if let Some(new) = change(self.list.at(at)) {
            debug_assert_eq!(new.id, id, "an update keeps the item's id");
            *Arc::make_mut(&mut self.list).at_mut(at) = new;
        }
    }

    /// Take several items out at once: the same as an
    /// [`ItemAction::RemoveItem`] for each, but the list is gone through
    /// once, not once an item (an edit replacing a kit's 25,000 pieces).
    ///
    /// # Errors
    /// The first that isn't there, or is named twice; none are then taken.
    pub fn remove_all(&mut self, ids: impl IntoIterator<Item = ItemId>) -> Result<(), ItemError> {
        let mut gone = BTreeSet::new();
        for id in ids {
            if self.get(id).is_none() || !gone.insert(id) {
                return Err(ItemError::NoSuchItem { id });
            }
        }
        if !gone.is_empty() {
            Arc::make_mut(&mut self.list).remove_all(&gone);
        }
        Ok(())
    }

    /// `actions` in turn, in place; a run of items taken out goes at once
    /// ([`Items::remove_all`]). Refused, some of them may be done: for a
    /// copy that is then dropped.
    ///
    /// # Errors
    /// The first refusal.
    pub fn apply_each(&mut self, actions: &[ItemAction]) -> Result<(), ItemError> {
        let removes = |action: &ItemAction| match action {
            ItemAction::RemoveItem { id } => Some(*id),
            _ => None,
        };
        for run in actions.chunk_by(|a, b| removes(a).is_some() && removes(b).is_some()) {
            match run {
                [action] => self.apply_in_place(action)?,
                _ => self.remove_all(run.iter().filter_map(removes))?,
            }
        }
        Ok(())
    }

    /// The items after `action`, or why it's refused. Whether the track
    /// exists is the project's rule, not this one.
    pub fn apply(&self, action: &ItemAction) -> Result<Items, ItemError> {
        let mut next = self.clone();
        next.apply_in_place(action)?;
        Ok(next)
    }

    /// Put item `id` back as it was (`None`: not there), whatever an edit
    /// left: how a holder undoes a refused [`Items::apply_in_place`] from
    /// the items it named, saved before.
    pub fn restore(&mut self, id: ItemId, was: Option<Item>) {
        let list = Arc::make_mut(&mut self.list);
        let at = list.find(id);
        match (at, was) {
            (Ok(at), Some(item)) => *list.at_mut(at) = item,
            (Ok(at), None) => {
                list.remove(at);
            }
            (Err(at), Some(item)) => list.insert(at, item),
            (Err(_), None) => {}
        }
    }

    /// [`Items::apply`], changing these items. Refused, they may be
    /// changed part way: for a holder that drops them on a refusal (a
    /// batch of edits run as one step).
    pub fn apply_in_place(&mut self, action: &ItemAction) -> Result<(), ItemError> {
        if let Some(id) = action
            .moves_or_reshapes()
            .filter(|id| self.get(*id).is_some_and(|item| item.locked))
        {
            return Err(ItemError::Locked { id });
        }
        if let ItemAction::PlaceItem { .. } = action {
            for placed in self.placing(action)? {
                self.apply_in_place(&placed)?;
            }
            return Ok(());
        }
        let next = self;
        match action {
            ItemAction::PlaceItem { .. } => unreachable!("placed above, as the actions it is"),
            ItemAction::AddItem { item } => {
                let Err(at) = next.list.find(item.id) else {
                    return Err(ItemError::ItemExists { id: item.id });
                };
                check(item)?;
                Arc::make_mut(&mut next.list).insert(at, item.clone());
            }
            ItemAction::RemoveItem { id } => {
                let at = next.list.find(*id).map_err(|_| ItemError::NoSuchItem { id: *id })?;
                Arc::make_mut(&mut next.list).remove(at);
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
                item.cut_to(*start, *end);
                if item.offset < -1e-9 || item.takes.iter().any(|take| take.offset < -1e-9) {
                    return Err(ItemError::BeforeItsContent { id: *id });
                }
                item.offset = item.offset.max(0.0);
                for take in &mut item.takes {
                    take.offset = take.offset.max(0.0);
                }
                check(item)?;
            }
            ItemAction::SplitItem { id, at, new_id } => {
                if next.get(*new_id).is_some() {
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
                second.cut_to(*at, item.end());
                second.fade_in = Fade::NONE;
                second.snap_offset = 0.0;
                item.cut_to(item.position, *at);
                item.fade_out = Fade::NONE;
                // Cut where a fade ends: the length comes out a hair under it.
                second.fit();
                item.fit();
                let list = Arc::make_mut(&mut next.list);
                let at = list.find(second.id).expect_err("the split id is new");
                list.insert(at, second);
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
                item.play_at(*rate);
                item.fit();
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
            ItemAction::SlipItem { id, by } => {
                let item = next.item_mut(*id)?;
                // The content slides under the edges, its stretch markers and
                // every take's content with it (as a trim or a split moves them).
                let content = by * item.rate;
                item.shift_content(content);
                for marker in &mut item.stretch_markers {
                    marker.source += content;
                }
                if item.offset.is_nan() || item.offset < -1e-9 || item.takes.iter().any(|take| take.offset.is_nan() || take.offset < -1e-9)
                {
                    return Err(ItemError::BeforeItsContent { id: *id });
                }
                item.offset = item.offset.max(0.0);
            }
            ItemAction::SetItemMute { id, muted } => next.item_mut(*id)?.muted = *muted,
            ItemAction::SetItemData { id, data } => next.item_mut(*id)?.data.clone_from(data),
            ItemAction::SetItemLane { id, lane } => next.item_mut(*id)?.lane = *lane,
            ItemAction::SetTake { id, take } => {
                if !(take.offset >= 0.0 && take.offset.is_finite()) {
                    return Err(ItemError::BeforeItsContent { id: *id });
                }
                if take.rating.is_some_and(|rating| !rating.is_valid()) {
                    return Err(ItemError::BadRating);
                }
                let item = next.item_mut(*id)?;
                item.takes.retain(|other| other.lane != take.lane);
                item.takes.push(take.clone());
                item.takes.sort_by_key(|take| take.lane);
            }
            ItemAction::ClearTake { id, lane } => {
                let item = next.item_mut(*id)?;
                if item.take(*lane).is_none() {
                    return Err(ItemError::NoSuchTake { id: *id, lane: *lane });
                }
                item.takes.retain(|take| take.lane != *lane);
            }
            ItemAction::RateTake { id, lane, rating } => {
                if rating.is_some_and(|rating| !rating.is_valid()) {
                    return Err(ItemError::BadRating);
                }
                next.item_mut(*id)?.take_mut(*lane).rating = *rating;
            }
            ItemAction::AddTakeMarker { id, lane, marker } => {
                check_mark(marker.at)?;
                if let Some(length) = marker.length {
                    check_mark(length)?;
                }
                let take = next.item_mut(*id)?.take_mut(*lane);
                if take.markers.iter().any(|other| other.id == marker.id) {
                    return Err(ItemError::TakeMarkerExists { marker: marker.id });
                }
                take.markers.push(marker.clone());
                take.markers.sort_by(|a, b| a.at.total_cmp(&b.at));
            }
            ItemAction::MoveTakeMarker { id, lane, marker, at } => {
                check_mark(*at)?;
                let item = next.item_mut(*id)?;
                let take = item
                    .takes
                    .iter_mut()
                    .find(|take| take.lane == *lane)
                    .ok_or(ItemError::NoSuchTake { id: *id, lane: *lane })?;
                let mark = take
                    .markers
                    .iter_mut()
                    .find(|mark| mark.id == *marker)
                    .ok_or(ItemError::NoSuchTakeMarker { marker: *marker })?;
                mark.at = *at;
                take.markers.sort_by(|a, b| a.at.total_cmp(&b.at));
            }
            ItemAction::RemoveTakeMarker { id, lane, marker } => {
                let item = next.item_mut(*id)?;
                let take = item
                    .takes
                    .iter_mut()
                    .find(|take| take.lane == *lane)
                    .ok_or(ItemError::NoSuchTake { id: *id, lane: *lane })?;
                if !take.markers.iter().any(|mark| mark.id == *marker) {
                    return Err(ItemError::NoSuchTakeMarker { marker: *marker });
                }
                take.markers.retain(|mark| mark.id != *marker);
            }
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
            ItemAction::SetItemOffset { id, offset } => {
                let item = next.item_mut(*id)?;
                if !(*offset >= 0.0 && offset.is_finite()) {
                    return Err(ItemError::BeforeItsContent { id: *id });
                }
                // The content moves under the item; stretch markers go with
                // it, and so does every take's (as a trim or a split moves them).
                let by = offset - item.offset;
                for marker in &mut item.stretch_markers {
                    marker.source += by;
                }
                item.shift_content(by);
                item.offset = *offset;
                if item.takes.iter().any(|take| take.offset < -1e-9) {
                    return Err(ItemError::BeforeItsContent { id: *id });
                }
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
                    return Err(ItemError::SnapOutside {
                        id: *id,
                        seconds: *seconds,
                    });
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
                    return Err(ItemError::NotAColor {
                        color: color.unwrap_or_default(),
                    });
                }
                next.item_mut(*id)?.color = *color;
            }
            ItemAction::RenameItem { id, name } => next.item_mut(*id)?.name.clone_from(name),
            ItemAction::SetItemNotes { id, notes } => next.item_mut(*id)?.notes.clone_from(notes),
        }
        Ok(())
    }
}

/// A take marker sits at a place in the content: never before its start.
fn check_mark(at: f64) -> Result<(), ItemError> {
    if at >= 0.0 && at.is_finite() {
        Ok(())
    } else {
        Err(ItemError::BadTakeMarker { at })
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
            | ItemAction::PlaceItem { id, copy: None, .. }
            | ItemAction::TrimItem { id, .. }
            | ItemAction::SplitItem { id, .. }
            | ItemAction::SetRate { id, .. }
            | ItemAction::SetFades { id, .. }
            | ItemAction::SetFadeShape { id, .. }
            | ItemAction::SlipItem { id, .. }
            | ItemAction::SetItemOffset { id, .. }
            | ItemAction::SetItemTimebase { id, .. }
            | ItemAction::SetItemRuler { id, .. }
            | ItemAction::AddStretchMarker { id, .. }
            | ItemAction::SetStretchMarker { id, .. }
            | ItemAction::RemoveStretchMarker { id, .. }
            // Another lane, or another take's content, is another place or sound.
            | ItemAction::SetItemLane { id, .. }
            | ItemAction::SetTake { id, .. }
            | ItemAction::ClearTake { id, .. } => Some(*id),
            ItemAction::AddItem { .. }
            // A copy placed: the original isn't moved.
            | ItemAction::PlaceItem { copy: Some(_), .. }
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
            | ItemAction::RenameItem{..}
            | ItemAction::SetItemNotes { .. }
            // A take's rating and marks say what it is, not where or how it plays.
            | ItemAction::RateTake { .. }
            | ItemAction::AddTakeMarker { .. }
            | ItemAction::MoveTakeMarker { .. }
            | ItemAction::RemoveTakeMarker { .. } => None,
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
#[expect(
    clippy::large_enum_variant,
    reason = "an action is built once and sent; boxing a variant would change every caller"
)]
pub enum ItemAction {
    /// Add an item, of any kind, to a track.
    AddItem { item: Item },
    /// Remove an item.
    RemoveItem { id: ItemId },
    /// Move an item to a track and a position, in seconds: that one item. A
    /// drum kit's mics are moved together by `arrange.nudge_items`.
    MoveItem { id: ItemId, track: TrackId, position: f64 },
    /// Put an item on a track at a position, in seconds, crossfaded with
    /// each item it then overlaps there: what dragging it does. With
    /// `copy`, a copy of it goes there under that id and it stays.
    PlaceItem {
        id: ItemId,
        track: TrackId,
        position: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        copy: Option<ItemId>,
    },
    /// Move an item's edges to `start` and `end`, in seconds; its content stays where it was on the timeline.
    /// That one item: a kit's mics together are `arrange.trim_items`.
    TrimItem { id: ItemId, start: f64, end: f64 },
    /// Cut an item in two at `at` seconds, outside its fades. The second part gets `new_id`.
    /// That one item: a kit's mics together are `arrange.split_items`.
    SplitItem { id: ItemId, at: f64, new_id: ItemId },
    /// Set how fast an item plays (1 as recorded); its length changes to keep its content.
    SetRate { id: ItemId, rate: f64 },
    /// Set an item's fade in and fade out, in seconds.
    SetFades { id: ItemId, fade_in: f64, fade_out: f64 },
    /// Slide an item's content under its edges by `by` seconds of the
    /// timeline: later content shows when `by` is positive. Its edges stay.
    /// That one item: a kit's mics together are `arrange.slip_items`.
    SlipItem { id: ItemId, by: f64 },
    /// Mute or unmute an item.
    SetItemMute { id: ItemId, muted: bool },
    /// Replace an item's kind-specific fields. Each kind's own actions come down to this.
    SetItemData { id: ItemId, data: KindData },
    /// Put an item on one of its track's lanes, or on none. (Whether the
    /// lane is there is the project's rule.)
    SetItemLane {
        id: ItemId,
        #[serde(default)]
        lane: Option<LaneId>,
    },
    /// Set a take's own content and marks (by its lane), replacing any it had.
    SetTake { id: ItemId, take: Take },
    /// Forget a take's own content: its lane plays the item's own again.
    ClearTake { id: ItemId, lane: LaneId },
    /// Rate a take, or clear its rating.
    RateTake {
        id: ItemId,
        lane: LaneId,
        #[serde(default)]
        rating: Option<Rating>,
    },
    /// Put a marker on a take's content.
    AddTakeMarker { id: ItemId, lane: LaneId, marker: TakeMarker },
    /// Move a take marker to `at` seconds into the content.
    MoveTakeMarker {
        id: ItemId,
        lane: LaneId,
        marker: TakeMarkerId,
        at: f64,
    },
    /// Take a marker out of a take.
    RemoveTakeMarker { id: ItemId, lane: LaneId, marker: TakeMarkerId },
    /// Set the shape of an item's fade in or out, and how it bends (−1 to 1).
    SetFadeShape {
        id: ItemId,
        end: FadeEnd,
        shape: FadeShape,
        curve: f64,
    },
    /// Set where an item's content starts: `offset` seconds into it; the
    /// item stays where it is (what `slip_item` does by an amount, to a place).
    SetItemOffset { id: ItemId, offset: f64 },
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
    /// Give this item a display name. Empty restores the automatic name.
    RenameItem { id: ItemId, name: String },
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
    #[error("item {} has no take of its own on lane {}", id.0, lane.0)]
    NoSuchTake { id: ItemId, lane: LaneId },
    #[error("a rating is 1 to 5 stars up, or down")]
    BadRating,
    #[error("there's no take marker {}", marker.0)]
    NoSuchTakeMarker { marker: TakeMarkerId },
    #[error("take marker {} already exists", marker.0)]
    TakeMarkerExists { marker: TakeMarkerId },
    #[error("a take marker at {at} s isn't in the content")]
    BadTakeMarker { at: f64 },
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
// frame by frame and against `processor-conformance` in its own crate;
// that its processor has the outputs it declares is
// [`ItemKinds::missing_parts`].
pub trait KindPlayer: Send + Sync {
    /// The kind it plays.
    fn kind(&self) -> &'static str;
    /// What its player produces: its processor's output ports, each with
    /// its media (`audio`, `midi`, `dmx`, `video`). Whoever builds the
    /// graph routes each by its media, without making a player first: audio
    /// to the track's fader, MIDI to the track's MIDI, DMX to the lighting
    /// outlet, video to a video outlet (`project-graph`).
    fn outputs(&self) -> &'static [Port];
    /// A new player: the processor for the graph (a `timeline` input and
    /// the [`outputs`](Self::outputs) it declares), and the handle that
    /// tells it what to play.
    fn player(&self) -> (Box<dyn Processor>, Box<dyn ItemPlayer>);
}

/// An item's own envelopes, as its player applies them: the `automation`
/// contract's item and take envelopes (volume a gain, pan −1 to 1, mute 1
/// muted, pitch in semitones), given by whoever follows the project.
/// Points are seconds from the item's start on the timeline, as old
/// Studio's take envelopes were (`render/item_mix.rs:66`). An envelope
/// that's off or has no points isn't here.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ItemCurves {
    /// Where the item starts on the timeline: its envelopes' 0. A comp
    /// piece of it, starting later, plays them from there.
    pub origin: f64,
    /// Valued as `volume_scaling` joins them ([`curve::Scaling::to_curve`]).
    pub volume: Vec<curve::Point>,
    pub volume_scaling: curve::Scaling,
    pub pan: Vec<curve::Point>,
    pub mute: Vec<curve::Point>,
    pub pitch: Vec<curve::Point>,
    /// Each take's own volume envelope, over the stretch of the timeline
    /// that take plays.
    pub takes: Vec<TakeCurve>,
}

/// One take's volume envelope and the timeline it plays over, seconds.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TakeCurve {
    pub from: f64,
    pub to: f64,
    /// Valued as `scaling` joins them ([`curve::Scaling::to_curve`]).
    pub volume: Vec<curve::Point>,
    pub scaling: curve::Scaling,
}

impl ItemCurves {
    /// Whether it moves nothing.
    pub fn is_empty(&self) -> bool {
        self.volume.is_empty()
            && self.pan.is_empty()
            && self.mute.is_empty()
            && self.pitch.is_empty()
            && self.takes.iter().all(|take| take.volume.is_empty())
    }

    /// The take curve playing at timeline second `at`, if any: of two
    /// overlapping there (a crossfade between takes), the later starting.
    pub fn take_at(&self, at: f64) -> Option<&TakeCurve> {
        self.takes
            .iter()
            .filter(|take| take.from <= at && at < take.to)
            .max_by(|a, b| a.from.total_cmp(&b.from))
    }
}

/// Every item's envelopes, by item.
pub type ItemEnvelopes = BTreeMap<ItemId, ItemCurves>;

/// No item's envelopes.
pub static NO_ENVELOPES: ItemEnvelopes = BTreeMap::new();

/// What a player follows besides its items: the song's tempo map, every
/// track's timebase and every item's envelopes, as values, so a player that
/// counts in beats (MIDI) turns them into frames on the control side, and
/// one that applies envelopes has them, and neither reads the document.
#[derive(Debug, Clone, Copy)]
pub struct Song<'a> {
    pub tempo: &'a TempoMap,
    pub timebases: &'a Timebases,
    pub envelopes: &'a ItemEnvelopes,
}

impl<'a> Song<'a> {
    /// A song with no item envelopes.
    pub fn new(tempo: &'a TempoMap, timebases: &'a Timebases) -> Song<'a> {
        Song {
            tempo,
            timebases,
            envelopes: &NO_ENVELOPES,
        }
    }
}

impl Song<'_> {
    /// `item` as the timebase rules see it: its timebase resolved (its own,
    /// its track's, the project's).
    pub fn placed(&self, item: &Item) -> Placed {
        item.placed(self.timebases.resolve(item.timebase, item.track))
    }
}

/// A track's immutable inputs for one side of an edit. Sharing the same
/// allocation lets a player recognise a return to these exact cuts and rides.
pub struct PlayerPart {
    pub pieces: Vec<Item>,
    pub song: Arc<PlayerSong>,
}

/// The values shared by every track on one side of an edit.
pub struct PlayerSong {
    pub tempo: TempoMap,
    pub timebases: Timebases,
    pub envelopes: ItemEnvelopes,
}

impl PlayerSong {
    pub fn as_song(&self) -> Song<'_> {
        Song {
            tempo: &self.tempo,
            timebases: &self.timebases,
            envelopes: &self.envelopes,
        }
    }
}

/// Prepare two immutable sides on a worker, without activating either.
pub type PrepareParts = Box<dyn FnOnce(&Arc<PlayerPart>, &Arc<PlayerPart>) + Send>;

/// Tells one player what to play. Called on the control side whenever the
/// project changes; it never waits for the real-time side.
// conformance:none. What a player plays is checked frame by frame in its
// own crate; nothing comes back through this trait to check.
pub trait ItemPlayer: Send + Sync {
    /// Play these items from now on: one track's items of this kind, on
    /// `song`'s tempo map.
    fn follow(&self, items: &[&Item], song: &Song<'_>);

    /// A regular follow invalidates any outstanding preparation.
    fn prepare_parts(&self) -> Option<PrepareParts> {
        None
    }

    /// Follow inputs the editor keeps for a possible reversal.
    fn follow_part(&self, part: &Arc<PlayerPart>) {
        let song = part.song.as_song();
        self.follow(&part.pieces.iter().collect::<Vec<_>>(), &song);
    }

    /// Can this player land alongside others? Claim each window by its
    /// identity while the set of players is fixed. A refused claim means
    /// another player writes the same window, so keep the calls serial.
    fn claim_landing(&self, _claim: &mut dyn FnMut(usize) -> bool) -> bool {
        false
    }

    /// A locate to `seconds` is about to be made while playing: read now,
    /// on the control side, what the first moments there need (media
    /// streamed from disk), so they play the moment it lands. Nothing to do
    /// for a kind whose players read nothing slow.
    fn land(&self, seconds: f64) {
        let _ = seconds;
    }

    /// The song is played round a loop that starts at `seconds`: what
    /// [`land`](Self::land) reads there, kept for every pass until another
    /// loop. Called after each [`follow`](Self::follow) while it loops.
    fn land_loop(&self, seconds: f64) {
        let _ = seconds;
    }

    /// Sound these notes now, played by hand and not by the song (pitch,
    /// velocity, channel), and end those it was given before that aren't
    /// among them; all of them after `frames` at the latest. One sounding
    /// already carries on, or starts again with the others where they're
    /// struck `afresh`. Whether it can: a kind that sends no notes can't.
    fn hear(&self, notes: &[[u8; 3]], frames: u64, afresh: bool) -> bool {
        let _ = (notes, frames, afresh);
        false
    }

    /// The player is about to leave the graph, perhaps in the middle of its
    /// song: a node to put where it was, that ends what it leaves sounding,
    /// and whether it has. None for a kind that leaves nothing.
    fn let_go(&self) -> Option<(Box<dyn Processor>, alloc::sync::Arc<core::sync::atomic::AtomicBool>)> {
        None
    }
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

    /// Every part a registered kind lacks, as a sentence each, and every
    /// player whose processor lacks an output its part declares (the graph
    /// would route it and find no such port). Empty when every kind is whole.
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
        for part in &self.players {
            let (processor, _) = part.player();
            let made: Vec<&Port> = processor
                .ports()
                .iter()
                .filter(|port| port.direction == Direction::Output)
                .collect();
            let declared = part.outputs();
            if declared.len() != made.len() || declared.iter().any(|port| !made.contains(&port)) {
                missing.push(format!(
                    "the {} kind's player declares outputs its processor doesn't have",
                    part.kind()
                ));
            }
        }
        missing
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
#[test]
fn a_published_change_is_only_used_for_the_exact_pair_of_lists() {
    use alloc::borrow::Cow;
    let one = ItemId(1);
    let two = ItemId(2);
    let start = Items::from_items([one, two].map(|id| Item::new(id, TrackId(1), "audio", 0., 1.)));
    let mut next = start.clone();
    next.restore(one, None);
    next.publish_changes(&start, alloc::vec![two, one, one]);
    assert!(matches!(next.changed_since(&start), Cow::Borrowed(ids) if ids==[one]));
    let mut later = next.clone();
    later.restore(two, None);
    later.publish_changes(&next, alloc::vec![two]);
    assert!(matches!(later.changed_since(&start),Cow::Owned(ids) if ids==[one,two]));
    drop(later);
    next.restore(two, None);
    assert_eq!(next.changed_since(&start).as_ref(), &[one, two]);
}
