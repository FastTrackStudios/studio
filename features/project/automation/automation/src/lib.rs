//! Automation: envelopes that move a parameter over time. Values and pure
//! functions, so the engine plays the same curve a lane draws.
//!
//! - An envelope moves the parameter at a [`parameters::Address`]: any
//!   holder's (a strip, a send, an item or take, the master, an effect
//!   block, a signal chain's block or macro knob, the project, the lighting
//!   and video systems), by the rules in `parameters`' README. What is
//!   there, its unit, range and typed entry, is the catalogue's
//!   ([`parameters::Catalogue`]); [`range`] and [`point_value`] are the
//!   rules this crate needs without one. [`Target`] is a typed builder for
//!   the strip addresses (the old `EnvelopeType`, `SendEnvelopeKind` and
//!   `TakeEnvelopeKind`, `automation/envelope.rs` at `6985ad98f`).
//! - [`Envelope`]: its points in time order, its [`Mode`], whether it's
//!   shown and armed. [`Envelope::value_at`]: what it plays at a time, each
//!   segment bent by its point's [`Shape`] (`automation/play.rs`, ported).
//! - [`Automation`]: every envelope, one per target. [`AutomationAction`]
//!   and [`Automation::apply`]: what anyone can do, and when it's refused.
//!   Whether a target's track, send, item or effect exists is the
//!   project's to check: this crate knows addresses, not what they point at.
//!
//! **Units**: a strip's envelope holds plain values (volume a gain, 1 is
//! 0 dB, up to 4; pan −1 left to 1 right; width −1 to 1; mute 1 muted and 0
//! playing; pitch in semitones, ±48), as `parameters::strip` describes
//! them. **Every other holder's envelope holds normalized values, 0 to 1**
//! (an effect's, a macro knob's, a lighting control's), so a point never
//! needs the catalogue to be checked, and a plug-in swapped for another
//! keeps envelopes that mean "this far along the range". REAPER's
//! file has mute the other way up (1 plays): the importer turns it over,
//! as the old loader did (`project_loader.rs:1096`).
//!
//! - [`AutomationItems`]: pieces of curve kept in pools and placed on
//!   envelopes as items; [`AutomationItemAction`] and
//!   [`AutomationItems::apply`] (`items.rs`). [`by_section`]: a move made
//!   section by section, as points or pooled items.
//! - [`Over`] (`over.rs`): a parameter with a value of its own over some
//!   parts of the song, and what a ride written so says of them again
//!   ([`Envelope::parts`]).
//!
//! **Not here:** what touch, latch and write do while playing (the engine's), the
//! global override, the vocal leveler's stages.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod address;
mod authored;
pub mod by_section;
pub mod edits;
pub mod follow;
pub mod generate;
mod items;
pub mod manager;
mod modes;
mod over;
pub mod stretch;
pub mod timebase;

pub use self::address::OTHER;

// The curve itself (a point, a segment's shape, the value at a time) is
// its own contract, `curve`, so an item's player can apply one without
// this one (which depends on `item`). Its saved form is as before.
pub use self::authored::{Author, plan_authored, plan_authored_over, plan_clear_authored};
pub use self::by_section::BySection;
pub use self::edits::{Convert, Pivot, PointSet, Span};
pub use self::items::{
    ADDED_GRAIN, AutomationItem, AutomationItemAction, AutomationItemError, AutomationItemId, AutomationItems, Combine, MOST_POINTS,
    MOST_RATE, Pool, PoolId, curve_between, flatten, flatten_in_seconds, item_action_schema,
};
pub use self::modes::{ModeOwner, OwnedMode, TrackModes};
pub use self::over::{Carried, Held, LEAD, Over, Part, Parts};
pub use self::timebase::EnvelopeTime;
use curve::{Point, Shape, value_at};

use alloc::{
    collections::{BTreeMap, BTreeSet},
    string::String,
    vec::Vec,
};

use tempo_map::TempoMap;

use parameters::{Address, Holder, Parameter, ParameterId, names, strip};

use effect_chains::BlockId;
use item::ItemId;
use routing::SendId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;

/// An envelope. Chosen by whoever adds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct EnvelopeId(pub u64);

/// The parameter an envelope moves.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    /// A track's volume, after its effects (REAPER's `VOLENV2`).
    Volume(TrackId),
    /// Before its effects (`VOLENV`).
    VolumePreFx(TrackId),
    Pan(TrackId),
    PanPreFx(TrackId),
    Width(TrackId),
    WidthPreFx(TrackId),
    Mute(TrackId),
    SendVolume(SendId),
    SendPan(SendId),
    SendMute(SendId),
    ItemVolume(ItemId),
    ItemPan(ItemId),
    ItemMute(ItemId),
    /// An item's pitch, in semitones.
    ItemPitch(ItemId),
    /// One take's own volume (REAPER's take volume envelope): the take is
    /// the item's lane. What leveling writes, so it rides with the audio
    /// through every edit.
    TakeVolume {
        item: ItemId,
        lane: comping::LaneId,
    },
    MasterVolume,
    MasterPan,
    /// One of an effect's parameters, by its index; [`SLOT_BYPASS`], the
    /// slot's own bypass.
    Parameter {
        slot: BlockId,
        index: u32,
    },
    /// A track envelope REAPER has that's named nothing above, by its
    /// chunk's name: kept so nothing a file holds is dropped.
    Other {
        track: TrackId,
        name: String,
    },
}

/// The index of a [`Target::Parameter`] that is the slot's own bypass, not
/// one of its effect's parameters (REAPER's `<n>:bypass` FX envelope): 1
/// bypassed, 0 playing. While it plays, it decides, whatever the slot's on
/// says (as REAPER's does over an FX's bypass button). `effect_slot`
/// plays it (its `BYPASS_LANE`).
pub const SLOT_BYPASS: u32 = u32::MAX;

/// The largest gain a volume envelope reaches: 4, about +12 dB.
pub const MAX_GAIN: f64 = parameters::strip::MAX_GAIN;

impl Target {
    /// The lowest and highest value it takes.
    pub fn range(&self) -> (f64, f64) {
        match self {
            Target::Volume(_)
            | Target::VolumePreFx(_)
            | Target::SendVolume(_)
            | Target::ItemVolume(_)
            | Target::TakeVolume { .. }
            | Target::MasterVolume => (0.0, MAX_GAIN),
            Target::Pan(_)
            | Target::PanPreFx(_)
            | Target::Width(_)
            | Target::WidthPreFx(_)
            | Target::SendPan(_)
            | Target::ItemPan(_)
            | Target::MasterPan => (-1.0, 1.0),
            Target::Mute(_) | Target::SendMute(_) | Target::ItemMute(_) | Target::Parameter { .. } => (0.0, 1.0),
            Target::ItemPitch(_) => (-48.0, 48.0),
            Target::Other { .. } => (f64::MIN, f64::MAX),
        }
    }

    /// The value it rests at with no automation.
    pub fn neutral(&self) -> f64 {
        match self {
            Target::Volume(_)
            | Target::VolumePreFx(_)
            | Target::SendVolume(_)
            | Target::ItemVolume(_)
            | Target::TakeVolume { .. }
            | Target::MasterVolume => 1.0,
            Target::Width(_) | Target::WidthPreFx(_) => 1.0,
            _ => 0.0,
        }
    }

    /// The track it belongs to, when it belongs to one directly.
    pub fn track(&self) -> Option<TrackId> {
        match self {
            Target::Volume(track)
            | Target::VolumePreFx(track)
            | Target::Pan(track)
            | Target::PanPreFx(track)
            | Target::Width(track)
            | Target::WidthPreFx(track)
            | Target::Mute(track)
            | Target::Other { track, .. } => Some(*track),
            Target::SendVolume(_)
            | Target::SendPan(_)
            | Target::SendMute(_)
            | Target::ItemVolume(_)
            | Target::ItemPan(_)
            | Target::ItemMute(_)
            | Target::ItemPitch(_)
            | Target::TakeVolume { .. }
            | Target::MasterVolume
            | Target::MasterPan
            | Target::Parameter { .. } => None,
        }
    }
}

/// How an envelope plays and writes: REAPER's automation modes
/// (`AutomationMode`, `primitives/enums.rs:77`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Plays, and the fader trims what it plays.
    #[default]
    TrimRead,
    /// Plays.
    Read,
    /// Writes while the control is touched.
    Touch,
    /// Writes from the first touch until the transport stops.
    Latch,
    /// As latch, written only when asked.
    LatchPreview,
    /// Writes all the time it plays.
    Write,
    /// Ignored, playing and rendering.
    Off,
}

/// The range of values an envelope on `address` holds: a strip
/// parameter's own range (`parameters::strip::describe`), 0 to 1 for every
/// other holder's (normalized), and unbounded for a REAPER envelope kept by
/// its chunk's name (`other/…`) or anything a strip doesn't have.
#[must_use]
pub fn range(address: &Address) -> (f64, f64) {
    if strip::names(address.holder).is_empty() || is_macro(address) {
        return (0.0, 1.0);
    }
    match &address.parameter {
        ParameterId::Name(name) => {
            strip::describe(address.holder, name).map_or((f64::MIN, f64::MAX), |parameter| (parameter.min, parameter.max))
        }
        ParameterId::Number(_) => (f64::MIN, f64::MAX),
    }
}

/// The value the parameter at `address` rests at with no automation, as
/// its envelope holds it: a strip parameter's default; 0 otherwise (a
/// processor's own default is its catalogue's).
#[must_use]
pub fn neutral(address: &Address) -> f64 {
    match &address.parameter {
        ParameterId::Name(name) => strip::describe(address.holder, name).map_or(0.0, |parameter| parameter.default),
        ParameterId::Number(_) => 0.0,
    }
}

/// Whether `address` is a macro knob of a track's or the master's chain.
fn is_macro(address: &Address) -> bool {
    matches!(address.holder, Holder::Track(_) | Holder::Master) && names::macro_number(&address.parameter).is_some()
}

/// Whether an envelope may be put on `address` at all, by its form: a
/// strip holder takes only its own parameters by name (its chain's macro
/// knobs among them, and `other/…`, a REAPER envelope kept by name); any other holder takes any id, since
/// what it has is its catalogue's to say, and an envelope on an id it
/// lacks is kept, unresolved, rather than refused.
pub fn check_address(address: &Address) -> Result<(), AutomationError> {
    if strip::names(address.holder).is_empty() {
        return Ok(());
    }
    if is_macro(address) {
        return Ok(());
    }
    let automatable = match &address.parameter {
        ParameterId::Name(name) => strip::describe(address.holder, name).is_some() || name.starts_with(names::OTHER),
        ParameterId::Number(_) => false,
    };
    if automatable {
        Ok(())
    } else {
        Err(AutomationError::NotAutomatable)
    }
}

/// The value a point on `address` holds for `text` typed in `parameter`'s
/// unit (`-6 dB`, `2.5 kHz`, `30 %`): the plain value on a strip, its
/// normalized position on anything else. Refused when it isn't a value of
/// the parameter, or the parameter can't be automated.
pub fn point_value(address: &Address, parameter: &Parameter, text: &str) -> Result<f64, AutomationError> {
    if !parameter.automatable {
        return Err(AutomationError::NotAutomatable);
    }
    let plain = parameter.parse(text).map_err(|_| AutomationError::Unreadable)?;
    Ok(if strip::names(address.holder).is_empty() || is_macro(address) {
        parameter.normalize(plain).get()
    } else {
        plain
    })
}

/// The track the parameter at `address` belongs to, when it belongs to one directly.
#[must_use]
pub fn track_of(address: &Address) -> Option<TrackId> {
    match address.holder {
        Holder::Track(track) => Some(TrackId(track)),
        Holder::Send(_)
        | Holder::Item(_)
        | Holder::Master
        | Holder::Slot(_)
        | Holder::Take { .. }
        | Holder::Project
        | Holder::Lighting
        | Holder::Video => None,
    }
}

impl From<Target> for Address {
    fn from(target: Target) -> Address {
        target.address()
    }
}

/// An envelope's target as saved: an address (`{"holder": {"track": 1},
/// "parameter": "volume"}`), or as it was saved before (`{"volume": 1}`).
fn saved_target<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Address, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Saved {
        Address(Address),
        Old(Target),
    }
    Ok(match Saved::deserialize(deserializer)? {
        Saved::Address(address) => address,
        Saved::Old(target) => target.address(),
    })
}

/// A point's id within its envelope: stable through moves, so two people,
/// an agent and a lane drag all name the same point. Made by the envelope
/// (one more than the highest it has held), never reused while it lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct PointId(pub u64);

impl PointId {
    /// Point `n` of person `person`'s own range (the person in the high 24
    /// bits): what a client places points under (`place_point`) so that two
    /// people adding points to one envelope at once never pick the same id
    /// and both points stay. `add_point`'s next free id is for one person.
    #[must_use]
    pub const fn of_person(person: u32, n: u64) -> PointId {
        PointId(((person as u64 & 0xff_ffff) << 40) | (n & 0xff_ffff_ffff))
    }
}

/// Where an envelope's lane is drawn.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Placement {
    /// A lane of its own under its track (its height is the envelope's).
    #[default]
    Lane,
    /// Drawn over the track's media lane (REAPER's "in media lane").
    OverMedia,
}

/// One envelope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Envelope {
    pub id: EnvelopeId,
    /// The parameter it moves. Read from the old form (a [`Target`]) too.
    #[serde(deserialize_with = "saved_target")]
    pub target: Address,
    /// In time order (in [`time`](Envelope::time)'s count); two at one
    /// time are a jump.
    #[serde(default)]
    pub points: Vec<Point>,
    /// Each point's id, in the same order as `points`. Saves made before
    /// point ids have none: the points are numbered from 1 in time order
    /// when read ([`Automation::from_envelopes`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub point_ids: Vec<PointId>,
    /// What the points' times count.
    #[serde(default, skip_serializing_if = "is_default")]
    pub time: EnvelopeTime,
    /// Kept, not played: the control plays as if there were no envelope
    /// (what old Studio's `Off` on one envelope meant).
    #[serde(default, skip_serializing_if = "is_default")]
    pub bypassed: bool,
    /// The shape a new point takes.
    #[serde(default, skip_serializing_if = "is_default")]
    pub default_shape: Shape,
    /// How a volume envelope's points are joined: in amplitude, or along
    /// the fader (REAPER's `VOLTYPE 1`). Its points are gains either way.
    #[serde(default, skip_serializing_if = "is_default")]
    pub scaling: curve::Scaling,
    /// Shown in a lane of its own or over the media.
    #[serde(default)]
    pub visible: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    pub placement: Placement,
    /// Armed to be written by its track's writing mode.
    #[serde(default)]
    pub armed: bool,
    /// Its lane's height in pixels, once someone has set one.
    #[serde(default)]
    pub height: Option<u32>,
    /// Its lane's colour (`0xRRGGBB`), when it isn't the parameter's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<u32>,
    /// Where its lane sits among its track's (lower first; ties by id).
    #[serde(default, skip_serializing_if = "is_default")]
    pub order: u32,
    /// Who wrote each point that isn't the user's (a plug-in, a leveler,
    /// an agent, a by-section move): what a re-level or a plug-in's rewrite
    /// replaces, and what the user's own edits are kept from.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub authors: BTreeMap<PointId, Author>,
    /// The mode an envelope was saved with before modes were the track's:
    /// read only, folded into its track's mode by
    /// [`Automation::from_envelopes`] (and `Off` into `bypassed`), never
    /// written.
    #[serde(default, rename = "mode", skip_serializing)]
    #[schemars(skip)]
    pub saved_mode: Option<Mode>,
    /// A plug-in parameter's range in its own units, as the file it was
    /// read from gave it (REAPER's `<PARMENV>` header): the points are
    /// normalized (0 to 1) over it, and a file written back in those units
    /// is scaled with it. `None`: the points are what's written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<ParameterRange>,
}

/// A parameter's range in its own units (an Audio Unit's cutoff in hertz,
/// 10 to 23 760; a VST's 0 to 1), and its default there.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ParameterRange {
    pub minimum: f64,
    pub maximum: f64,
    pub default: f64,
}

impl ParameterRange {
    /// `plain` (in the parameter's units) as 0 to 1 over the range; a range
    /// with no width gives 0.
    pub fn normalize(self, plain: f64) -> f64 {
        let width = self.maximum - self.minimum;
        if width == 0.0 { 0.0 } else { (plain - self.minimum) / width }
    }

    /// `normalized` (0 to 1) in the parameter's units.
    pub fn plain(self, normalized: f64) -> f64 {
        self.minimum + normalized * (self.maximum - self.minimum)
    }
}

/// What `points` give at `at` when they're joined on `scaling`, as the engine
/// plays them: [`curve::value_at`], a fader-scaled one's joins along the
/// fader's taper.
pub(crate) fn value_on(points: &[Point], scaling: curve::Scaling, at: f64) -> Option<f64> {
    let after = points.partition_point(|point| point.at <= at);
    match (after.checked_sub(1).map(|n| &points[n]), points.get(after)) {
        (Some(from), Some(to)) => value_between(scaling, from, to, at),
        _ => value_at(points, at),
    }
}

/// The value at `at` on the way from `from` to `to`, joined on `scaling` with
/// `from`'s shape.
pub fn value_between(scaling: curve::Scaling, from: &Point, to: &Point, at: f64) -> Option<f64> {
    if at == from.at {
        return Some(from.value);
    }
    let on = |point: &Point| Point {
        value: scaling.to_curve(point.value),
        ..*point
    };
    value_at(&[on(from), on(to)], at).map(|value| scaling.gain(value))
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

impl Envelope {
    pub fn new(id: EnvelopeId, target: impl Into<Address>) -> Envelope {
        Envelope {
            id,
            target: target.into(),
            points: Vec::new(),
            point_ids: Vec::new(),
            time: EnvelopeTime::Seconds,
            bypassed: false,
            default_shape: Shape::Linear,
            scaling: curve::Scaling::Amplitude,
            visible: false,
            placement: Placement::Lane,
            armed: false,
            height: None,
            colour: None,
            order: 0,
            authors: BTreeMap::new(),
            saved_mode: None,
            range: None,
        }
    }

    /// The value it gives at `at` (counted in its [`time`](Envelope::time)):
    /// the first point's before it, the last's after it, and between two
    /// points the first's shape. Where two points share a time the later
    /// holds from there on. `None` with no points (`play.rs`, `value_at`).
    /// A bypassed envelope still has a value here: whether it plays is the
    /// engine's.
    pub fn value_at(&self, at: f64) -> Option<f64> {
        value_on(&self.points, self.scaling, at)
    }

    /// Its points with their times in seconds, as the engine plays them.
    #[must_use]
    pub fn points_in_seconds(&self, tempo: &TempoMap) -> Vec<Point> {
        timebase::convert(&self.points, self.time, EnvelopeTime::Seconds, tempo)
    }

    /// Its points with their ids, in time order.
    pub fn identified(&self) -> impl Iterator<Item = (PointId, &Point)> + '_ {
        self.point_ids.iter().copied().zip(self.points.iter())
    }

    /// Where the point `point` is, in time order.
    #[must_use]
    pub fn index_of(&self, point: PointId) -> Option<usize> {
        self.point_ids.iter().position(|id| *id == point)
    }

    /// The id the next point added gets.
    #[must_use]
    pub fn next_point_id(&self) -> PointId {
        PointId(self.point_ids.iter().map(|id| id.0).max().unwrap_or(0) + 1)
    }

    fn check(&self) -> Result<(), AutomationError> {
        check_address(&self.target)?;
        for point in &self.points {
            check_point(&self.target, point)?;
        }
        if !self.point_ids.is_empty() {
            let unique = self.point_ids.iter().enumerate().all(|(n, id)| !self.point_ids[..n].contains(id));
            if self.point_ids.len() != self.points.len() || !unique {
                return Err(AutomationError::PointIdsDontMatch);
            }
        }
        Ok(())
    }

    /// Forget the authors of points it no longer has.
    fn prune_authors(&mut self) {
        if !self.authors.is_empty() {
            let ids = &self.point_ids;
            self.authors.retain(|id, _| ids.contains(id));
        }
    }

    /// Ids for points that have none: 1, 2, 3… in time order.
    pub fn number_points(&mut self) {
        if self.point_ids.len() != self.points.len() {
            self.points.sort_by(|a, b| a.at.total_cmp(&b.at));
            self.point_ids = (1..=self.points.len() as u64).map(PointId).collect();
        }
    }

    /// Put `point` in, after any already at its time, as `id`.
    fn insert(&mut self, id: PointId, point: Point) -> usize {
        let at = self.points.partition_point(|other| other.at <= point.at);
        self.points.insert(at, point);
        self.point_ids.insert(at, id);
        at
    }

    fn remove(&mut self, index: usize) -> (PointId, Point) {
        let id = self.point_ids.remove(index);
        // A point moved keeps its author (it's inserted again under its id);
        // one deleted is forgotten by its caller.
        (id, self.points.remove(index))
    }

    fn retain_points(&mut self, keep: impl Fn(&Point) -> bool) {
        let mut kept = self.points.iter().map(&keep);
        self.point_ids.retain(|_| kept.next().unwrap_or(true));
        self.points.retain(keep);
    }
}

fn check_point(target: &Address, point: &Point) -> Result<(), AutomationError> {
    if !point.at.is_finite() {
        return Err(AutomationError::NotATime { at: point.at });
    }
    let (low, high) = range(target);
    if !(low..=high).contains(&point.value) {
        return Err(AutomationError::ValueOutOfRange { value: point.value });
    }
    if !(-1.0..=1.0).contains(&point.tension) {
        return Err(AutomationError::TensionOutOfRange { tension: point.tension });
    }
    Ok(())
}

/// Whose mode an envelope plays by, when its address says so by itself: a
/// track's strip is that track's, the master's the master's. A send's, an
/// effect's or an item's belong to a track the project knows
/// (`project::ProjectState::mode_owner`).
#[must_use]
pub fn mode_owner_of(address: &Address) -> Option<ModeOwner> {
    match address.holder {
        Holder::Track(track) => Some(ModeOwner::Track(TrackId(track))),
        Holder::Master => Some(ModeOwner::Master),
        Holder::Send(_) | Holder::Item(_) | Holder::Take { .. } | Holder::Slot(_) | Holder::Project | Holder::Lighting | Holder::Video => {
            None
        }
    }
}

/// Every envelope, one per target, by id; and every track's mode.
#[derive(Debug, Clone, Default, PartialEq, Serialize, JsonSchema)]
pub struct Automation {
    envelopes: item::SharedList<Envelope>,
    #[serde(default, skip_serializing_if = "is_default")]
    modes: TrackModes,
    /// Leave track automation in place during arrangement edits.
    #[serde(default, skip_serializing_if = "is_default")]
    pub leave_points: bool,
}

impl<'de> Deserialize<'de> for Automation {
    /// `{"envelopes": [...], "modes": [...]}`, or a list of envelopes as
    /// saved before track modes (their modes folded in).
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Automation, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Saved {
            Now {
                envelopes: Vec<Envelope>,
                #[serde(default)]
                modes: TrackModes,
                #[serde(default)]
                leave_points: bool,
            },
            Before(Vec<Envelope>),
        }
        Ok(match Saved::deserialize(deserializer)? {
            Saved::Now {
                envelopes,
                modes,
                leave_points,
            } => Automation {
                leave_points,
                ..Automation::from_parts(envelopes, modes)
            },
            Saved::Before(envelopes) => Automation::from_envelopes(envelopes),
        })
    }
}

impl Automation {
    /// The envelopes to play from whatever a merged document or an
    /// importer holds: an address no envelope may have ([`check_address`])
    /// is left out, a repeated id or target keeps its first, points are
    /// put in time order (stable), points that aren't times dropped, values
    /// brought into the target's range, and points with no ids numbered
    /// from 1. An old save's per-envelope modes become their track's mode
    /// (the most frequent; `Off` bypasses that envelope instead).
    pub fn from_envelopes(envelopes: impl IntoIterator<Item = Envelope>) -> Automation {
        Automation::from_parts(envelopes, TrackModes::default())
    }

    /// As [`from_envelopes`](Automation::from_envelopes), with the modes
    /// saved beside them (which win over any an envelope was saved with).
    pub fn from_parts(envelopes: impl IntoIterator<Item = Envelope>, modes: TrackModes) -> Automation {
        let mut kept = Automation::default();
        let mut votes: BTreeMap<ModeOwner, Vec<Mode>> = BTreeMap::new();
        let mut ids = BTreeSet::new();
        let mut targets = BTreeSet::new();
        for mut envelope in envelopes {
            if ids.contains(&envelope.id) || targets.contains(&envelope.target) || check_address(&envelope.target).is_err() {
                continue;
            }
            if let Some(mode) = envelope.saved_mode.take() {
                if mode == Mode::Off {
                    envelope.bypassed = true;
                } else if let Some(owner) = mode_owner_of(&envelope.target) {
                    votes.entry(owner).or_default().push(mode);
                }
            }
            let (low, high) = range(&envelope.target);
            envelope.number_points();
            let mut identified: Vec<(PointId, Point)> = envelope
                .point_ids
                .iter()
                .copied()
                .zip(envelope.points.iter().copied())
                .filter(|(_, point)| point.at.is_finite() && !point.value.is_nan())
                .collect();
            for (_, point) in &mut identified {
                point.value = point.value.clamp(low, high);
                if !(-1.0..=1.0).contains(&point.tension) {
                    point.tension = 0.0;
                }
            }
            identified.sort_by(|a, b| a.1.at.total_cmp(&b.1.at));
            // A merge may have given two points one id: the later ones are renumbered.
            let mut next = identified.iter().map(|(id, _)| id.0).max().unwrap_or(0);
            let mut seen = BTreeSet::new();
            for (id, _) in &mut identified {
                if !seen.insert(*id) {
                    next += 1;
                    *id = PointId(next);
                }
            }
            envelope.point_ids = identified.iter().map(|(id, _)| *id).collect();
            envelope.points = identified.into_iter().map(|(_, point)| point).collect();
            envelope.prune_authors();
            ids.insert(envelope.id);
            targets.insert(envelope.target.clone());
            kept.envelopes.push(envelope);
        }
        kept.envelopes.sort_by_key(|envelope| envelope.id);
        for (owner, modes) in votes {
            if let Some(mode) = modes::most_frequent(modes) {
                kept.modes.set(owner, mode);
            }
        }
        for owned in modes.iter() {
            kept.modes.set(owned.owner, owned.mode);
        }
        kept
    }

    /// This automation once the song's tempo went from `was` to `now`: the
    /// envelopes `keeps_beats` takes, counted in seconds, with their points
    /// on the beats they were on, as their tracks' items are.
    #[must_use]
    pub fn retimed(mut self, was: &TempoMap, now: &TempoMap, keeps_beats: impl Fn(&Envelope) -> bool) -> Automation {
        let moves = |envelope: &Envelope| envelope.time == EnvelopeTime::Seconds && keeps_beats(envelope);
        if !self.envelopes.iter().any(&moves) {
            return self;
        }
        for envelope in self.envelopes.iter_mut() {
            if moves(envelope) {
                let beats = timebase::convert(&envelope.points, EnvelopeTime::Seconds, EnvelopeTime::Beats, was);
                envelope.points = timebase::convert(&beats, EnvelopeTime::Beats, EnvelopeTime::Seconds, now);
            }
        }
        self
    }

    pub fn envelopes(&self) -> &[Envelope] {
        &self.envelopes
    }

    pub fn get(&self, id: EnvelopeId) -> Option<&Envelope> {
        self.envelopes.iter().find(|envelope| envelope.id == id)
    }

    /// The envelope on `target`, if it has one.
    pub fn on(&self, target: &Address) -> Option<&Envelope> {
        self.envelopes.iter().find(|envelope| envelope.target == *target)
    }

    pub fn is_empty(&self) -> bool {
        self.envelopes.is_empty() && self.modes == TrackModes::default()
    }

    /// Every track's mode.
    pub fn modes(&self) -> &TrackModes {
        &self.modes
    }

    /// Only the tracks' modes, no envelope: what a mixer strip shows of it,
    /// so an envelope's points moving draw no strip again.
    #[must_use]
    pub fn modes_alone(&self) -> Automation {
        Automation {
            leave_points: self.leave_points,
            modes: self.modes.clone(),
            ..Automation::default()
        }
    }

    /// `owner`'s mode.
    #[must_use]
    pub fn mode_of(&self, owner: ModeOwner) -> Mode {
        self.modes.mode_of(owner)
    }

    /// Each envelope on the target `to` gives for its own, the others and
    /// the modes as they are; one it gives none for goes. No two may be sent
    /// to one target.
    #[must_use]
    pub fn moved_targets(&self, to: impl Fn(&Address) -> Option<Address>) -> Automation {
        let mut next = self.clone();
        let moved = |envelope: &Envelope| {
            let target = to(&envelope.target)?;
            Some(Envelope {
                target,
                ..envelope.clone()
            })
        };
        next.envelopes = self.envelopes.iter().filter_map(moved).collect();
        next
    }

    /// The envelopes whose targets `keep` says still exist, and the modes of
    /// the owners `keep_owner` says do: what removing a track, a send, an
    /// item or an effect does here.
    pub fn retain_targets(&self, keep: impl Fn(&Address) -> bool) -> Automation {
        Automation {
            envelopes: self.envelopes.kept(|envelope| keep(&envelope.target)),
            leave_points: self.leave_points,
            modes: self.modes.retain(|owner| match owner {
                ModeOwner::Track(track) => keep(&Address::new(Holder::Track(track.0), strip::VOLUME)),
                ModeOwner::Master => true,
            }),
        }
    }

    fn envelope_mut(&mut self, id: EnvelopeId) -> Result<&mut Envelope, AutomationError> {
        self.envelopes
            .iter_mut()
            .find(|envelope| envelope.id == id)
            .ok_or(AutomationError::NoSuchEnvelope { id })
    }

    /// Envelope `id` replaced by what `plan` makes of it, every point
    /// checked (a time, a value in range, a tension).
    fn planned(
        &mut self,
        id: EnvelopeId,
        plan: impl FnOnce(&Envelope) -> Result<Envelope, AutomationError>,
    ) -> Result<(), AutomationError> {
        let envelope = self.envelope_mut(id)?;
        let planned = plan(envelope)?;
        for point in &planned.points {
            check_point(&planned.target, point)?;
        }
        *envelope = planned;
        Ok(())
    }

    /// Apply a run of envelope additions in order. Index both kinds of
    /// conflict once, including envelopes earlier in this same run.
    pub fn adding<'a>(&'a self, additions: impl IntoIterator<Item = &'a Envelope>) -> Result<Self, AutomationError> {
        let mut next = self.clone();
        let mut ids = BTreeSet::new();
        let mut targets = BTreeMap::new();
        for envelope in self.envelopes.iter() {
            ids.insert(envelope.id);
            targets.insert(&envelope.target, envelope.id);
        }
        for envelope in additions {
            if !ids.insert(envelope.id) {
                return Err(AutomationError::EnvelopeExists { id: envelope.id });
            }
            if let Some(id) = targets.insert(&envelope.target, envelope.id) {
                return Err(AutomationError::TargetTaken { id });
            }
            next.insert_unique(envelope.clone())?;
        }
        Ok(next)
    }

    /// [`AutomationAction::AddEnvelope`], in place: refused, nothing changed.
    pub fn add(&mut self, envelope: Envelope) -> Result<(), AutomationError> {
        if self.get(envelope.id).is_some() {
            return Err(AutomationError::EnvelopeExists { id: envelope.id });
        }
        if let Some(other) = self.on(&envelope.target) {
            return Err(AutomationError::TargetTaken { id: other.id });
        }
        self.insert_unique(envelope)
    }

    fn insert_unique(&mut self, mut envelope: Envelope) -> Result<(), AutomationError> {
        envelope.check()?;
        if envelope.points.windows(2).any(|pair| pair[1].at < pair[0].at) {
            return Err(AutomationError::OutOfOrder);
        }
        envelope.number_points();
        // An importer's or an old script's per-envelope mode: off
        // bypasses it; any other sets its track's mode, as loading
        // an old save does (an owner the address doesn't name keeps
        // its own).
        match envelope.saved_mode.take() {
            Some(Mode::Off) => envelope.bypassed = true,
            Some(mode) => {
                if let Some(owner) = mode_owner_of(&envelope.target) {
                    self.modes.set(owner, mode);
                }
            }
            None => {}
        }
        let at = self.envelopes.partition_point(|other| other.id < envelope.id);
        self.envelopes.insert(at, envelope);
        Ok(())
    }

    /// `envelope` in place of the one of its id, on the same parameter.
    ///
    /// # Errors
    /// None of that id there, or points an envelope can't have.
    pub fn replace(&mut self, mut envelope: Envelope) -> Result<(), AutomationError> {
        envelope.check()?;
        if envelope.points.windows(2).any(|pair| pair[1].at < pair[0].at) {
            return Err(AutomationError::OutOfOrder);
        }
        envelope.number_points();
        let id = envelope.id;
        let was = self
            .envelopes
            .iter_mut()
            .find(|was| was.id == id && was.target == envelope.target)
            .ok_or(AutomationError::NoSuchEnvelope { id })?;
        *was = envelope;
        Ok(())
    }

    /// `over` on its parameter's ride: made when there is none, and gone
    /// with its last part unless its lane is open.
    fn set_over(&mut self, over: &Over) -> Result<(), AutomationError> {
        check_address(&over.address)?;
        let place = self.envelopes.iter().position(|envelope| envelope.target == over.address);
        let mut ride = match place {
            Some(place) => self.envelopes[place].clone(),
            None => {
                let last = self.envelopes.iter().map(|envelope| envelope.id.0).max().unwrap_or(0);
                Envelope::new(EnvelopeId(last + 1), over.address.clone())
            }
        };
        over.set_on(&mut ride)?;
        self.put(ride);
        Ok(())
    }

    /// `ride` in place of the one with its id, or beside the others; one
    /// with no points goes, unless its lane is open.
    pub fn put(&mut self, ride: Envelope) {
        let kept = !ride.points.is_empty() || ride.visible || ride.armed;
        match (self.envelopes.iter().position(|envelope| envelope.id == ride.id), kept) {
            (Some(place), true) => self.envelopes[place] = ride,
            (Some(place), false) => {
                self.envelopes.remove(place);
            }
            (None, true) => self.envelopes.push(ride),
            (None, false) => {}
        }
    }

    /// The automation after `action`, or why it's refused.
    pub fn apply(&self, action: &AutomationAction) -> Result<Automation, AutomationError> {
        let mut next = self.clone();
        match action {
            AutomationAction::AddEnvelope { envelope } => next.add(envelope.clone())?,
            AutomationAction::RemoveEnvelope { id } => {
                next.envelope_mut(*id)?;
                next.envelopes.retain(|envelope| envelope.id != *id);
            }
            AutomationAction::SetEnvelopeMode { id, mode } => {
                let envelope = next.envelope_mut(*id)?;
                envelope.bypassed = *mode == Mode::Off;
                if *mode != Mode::Off {
                    let owner = mode_owner_of(&envelope.target).ok_or(AutomationError::NoTrackMode)?;
                    next.modes.set(owner, *mode);
                }
            }
            AutomationAction::SetAutomationFollowsItems { on } => next.leave_points = !on,
            AutomationAction::SetTrackMode { owner, mode } => next.modes.set(*owner, *mode),
            AutomationAction::SetEnvelopeBypassed { id, bypassed } => next.envelope_mut(*id)?.bypassed = *bypassed,
            AutomationAction::SetEnvelopePlacement { id, placement } => next.envelope_mut(*id)?.placement = *placement,
            AutomationAction::SetDefaultShape { id, shape } => next.envelope_mut(*id)?.default_shape = *shape,
            AutomationAction::SetEnvelopeScaling { id, scaling } => next.envelope_mut(*id)?.scaling = *scaling,
            AutomationAction::SetEnvelopeColour { id, colour } => next.envelope_mut(*id)?.colour = *colour,
            AutomationAction::SetEnvelopeOrder { id, order } => next.envelope_mut(*id)?.order = *order,
            AutomationAction::SetEnvelopeTime { id, time, tempo } => {
                let envelope = next.envelope_mut(*id)?;
                if envelope.time != *time {
                    envelope.points = timebase::convert(&envelope.points, envelope.time, *time, tempo);
                    envelope.time = *time;
                }
            }
            AutomationAction::RemapEnvelope { id, to } => {
                if let Some(other) = self.on(to).filter(|other| other.id != *id) {
                    return Err(AutomationError::TargetTaken { id: other.id });
                }
                let envelope = next.envelope_mut(*id)?;
                envelope.target = to.clone();
                // Its points stay, so they must be values the new parameter takes.
                envelope.check()?;
            }
            AutomationAction::ShowEnvelope { id, visible } => next.envelope_mut(*id)?.visible = *visible,
            AutomationAction::SetEnvelopeArmed { id, armed } => next.envelope_mut(*id)?.armed = *armed,
            AutomationAction::SetLaneHeight { id, height } => next.envelope_mut(*id)?.height = *height,
            AutomationAction::AddPoint { id, point } => {
                let envelope = next.envelope_mut(*id)?;
                check_point(&envelope.target, point)?;
                let made = envelope.next_point_id();
                envelope.insert(made, *point);
            }
            AutomationAction::PlacePoint { id, point_id, point } => {
                let envelope = next.envelope_mut(*id)?;
                check_point(&envelope.target, point)?;
                if envelope.index_of(*point_id).is_some() {
                    return Err(AutomationError::PointIdTaken { point: *point_id });
                }
                envelope.insert(*point_id, *point);
            }
            AutomationAction::MovePoint { id, point, to } => {
                let envelope = next.envelope_mut(*id)?;
                check_point(&envelope.target, to)?;
                let index = envelope.index_of(*point).ok_or(AutomationError::NoSuchPointId { point: *point })?;
                envelope.remove(index);
                envelope.insert(*point, *to);
            }
            AutomationAction::DeletePoint { id, point } => {
                let envelope = next.envelope_mut(*id)?;
                let index = envelope.index_of(*point).ok_or(AutomationError::NoSuchPointId { point: *point })?;
                envelope.remove(index);
            }
            AutomationAction::RemovePoint { id, index } => {
                let envelope = next.envelope_mut(*id)?;
                if *index as usize >= envelope.points.len() {
                    return Err(AutomationError::NoSuchPoint { index: *index });
                }
                envelope.remove(*index as usize);
            }
            AutomationAction::SetPoint { id, index, point } => {
                let envelope = next.envelope_mut(*id)?;
                check_point(&envelope.target, point)?;
                if *index as usize >= envelope.points.len() {
                    return Err(AutomationError::NoSuchPoint { index: *index });
                }
                let (kept, _) = envelope.remove(*index as usize);
                envelope.insert(kept, *point);
            }
            AutomationAction::WritePoints { id, points } => {
                let envelope = next.envelope_mut(*id)?;
                for point in points {
                    check_point(&envelope.target, point)?;
                }
                if points.windows(2).any(|pair| pair[1].at < pair[0].at) {
                    return Err(AutomationError::OutOfOrder);
                }
                if let (Some(first), Some(last)) = (points.first(), points.last()) {
                    envelope.retain_points(|point| point.at < first.at || point.at > last.at);
                    for point in points {
                        let made = envelope.next_point_id();
                        envelope.insert(made, *point);
                    }
                }
            }
            AutomationAction::MovePoints { set, by_time, by_value } => {
                next.planned(set.envelope, |envelope| edits::plan_move(envelope, &set.ids, *by_time, *by_value))?;
            }
            AutomationAction::StretchPoints { set, span, to } => {
                next.planned(set.envelope, |envelope| edits::plan_stretch(envelope, &set.ids, *span, *to))?;
            }
            AutomationAction::ScalePoints { set, factor, pivot } => {
                next.planned(set.envelope, |envelope| edits::plan_scale(envelope, &set.ids, *factor, *pivot))?;
            }
            AutomationAction::OffsetPoints { set, by } => {
                next.planned(set.envelope, |envelope| edits::plan_offset(envelope, &set.ids, *by))?;
            }
            AutomationAction::CompressPoints { set, ratio, pivot } => {
                next.planned(set.envelope, |envelope| edits::plan_compress(envelope, &set.ids, *ratio, *pivot))?;
            }
            AutomationAction::TiltPoints { set, left_by, right_by } => {
                next.planned(set.envelope, |envelope| edits::plan_tilt(envelope, &set.ids, *left_by, *right_by))?;
            }
            AutomationAction::SetShapes { set, shape, tension } => {
                next.planned(set.envelope, |envelope| edits::plan_shapes(envelope, &set.ids, *shape, *tension))?;
            }
            AutomationAction::RampBetween { id, from, to, shape } => {
                next.planned(*id, |envelope| edits::plan_ramp(envelope, *from, *to, *shape))?;
            }
            AutomationAction::ThinPoints { id, ids, span, tolerance } => {
                next.planned(*id, |envelope| edits::plan_thin(envelope, ids.as_deref(), *span, *tolerance))?;
            }
            AutomationAction::SmoothSpan { id, span, reach } => {
                next.planned(*id, |envelope| stretch::plan_smooth(envelope, *span, *reach))?;
            }
            AutomationAction::ShiftSpan { id, from, by } => {
                // Refused as it is for any other ride.
                let there = next.envelope_mut(*id)?;
                let shifted = edits::plan_shift(there, *from, *by)?;
                if !there.change_parts(|parts| parts.shift(*from, *by)) {
                    *there = shifted;
                }
            }
            AutomationAction::CutSpan { id, span, close } => {
                let there = next.envelope_mut(*id)?;
                let cut = edits::plan_cut(there, *span, *close)?;
                if !there.change_parts(|parts| parts.cut(*span, *close)) {
                    *there = cut;
                }
            }
            AutomationAction::CarryOver { rides } => {
                for Carried { id, held } in rides {
                    let there = next.envelope_mut(*id)?.clone();
                    let parts = Some(&there)
                        .filter(|ride| ride.time == EnvelopeTime::Seconds)
                        .and_then(Envelope::parts);
                    let parts = parts.ok_or(AutomationError::RiddenByHand { id: *id })?;
                    next.put(there.with_parts(parts.carried(held)?));
                }
            }
            // The sections are the song's: a project answers this one.
            // Nor its effects' modulation.
            AutomationAction::BakeModulation { .. } => return Err(AutomationError::NeedsTheSong),
            AutomationAction::AutomateBySection { .. } => return Err(AutomationError::NeedsTheSong),
            AutomationAction::SetOver { rides } => {
                for over in rides {
                    next.set_over(over)?;
                }
            }
            AutomationAction::CopySpan {
                from,
                span,
                to,
                at,
                convert,
                new_id,
            } => {
                let span = span.check()?;
                let source = self.get(*from).ok_or(AutomationError::NoSuchEnvelope { id: *from })?;
                check_address(to)?;
                let points = edits::convert_points(&edits::take_span(source, span), &source.target, to, *convert)?;
                let id = match self.on(to) {
                    Some(target) => target.id,
                    None => {
                        if self.get(*new_id).is_some() {
                            return Err(AutomationError::EnvelopeExists { id: *new_id });
                        }
                        let made = Envelope {
                            time: source.time,
                            ..Envelope::new(*new_id, to.clone())
                        };
                        let place = next.envelopes.partition_point(|other| other.id < *new_id);
                        next.envelopes.insert(place, made);
                        *new_id
                    }
                };
                next.planned(id, |envelope| Ok(edits::plan_paste(envelope, &points, *at, true)))?;
            }
            AutomationAction::PasteSpan { id, points, at, replace } => {
                if points.windows(2).any(|pair| pair[1].at < pair[0].at) || points.first().is_some_and(|point| point.at < 0.0) {
                    return Err(AutomationError::OutOfOrder);
                }
                next.planned(*id, |envelope| Ok(edits::plan_paste(envelope, points, *at, *replace)))?;
            }
            AutomationAction::ClearEnvelope { id } => {
                let envelope = next.envelope_mut(*id)?;
                envelope.points.clear();
                envelope.point_ids.clear();
                envelope.authors.clear();
            }
            AutomationAction::ShowEnvelopes { filter, visible } => {
                for envelope in next.envelopes.iter_mut().filter(|envelope| filter.takes(envelope)) {
                    envelope.visible = *visible;
                }
            }
            AutomationAction::ArmEnvelopes { filter, armed } => {
                for envelope in next.envelopes.iter_mut().filter(|envelope| filter.takes(envelope)) {
                    envelope.armed = *armed;
                }
            }
            AutomationAction::BypassEnvelopes { filter, bypassed } => {
                for envelope in next.envelopes.iter_mut().filter(|envelope| filter.takes(envelope)) {
                    envelope.bypassed = *bypassed;
                }
            }
            AutomationAction::RemoveEmptyEnvelopes { holder } => {
                next.envelopes
                    .retain(|envelope| !(envelope.points.is_empty() && holder.is_none_or(|holder| envelope.target.holder == holder)));
            }
            AutomationAction::Automate { address, new_id } => {
                check_address(address)?;
                match next.envelopes.iter_mut().find(|envelope| envelope.target == *address) {
                    Some(envelope) => {
                        envelope.visible = true;
                        envelope.armed = true;
                    }
                    None => {
                        if self.get(*new_id).is_some() {
                            return Err(AutomationError::EnvelopeExists { id: *new_id });
                        }
                        let made = Envelope {
                            visible: true,
                            armed: true,
                            ..Envelope::new(*new_id, address.clone())
                        };
                        let place = next.envelopes.partition_point(|other| other.id < *new_id);
                        next.envelopes.insert(place, made);
                    }
                }
            }
            AutomationAction::Unautomate { address, force } => {
                let envelope = self.on(address).ok_or(AutomationError::NotAutomated)?;
                if !envelope.points.is_empty() && !force {
                    return Err(AutomationError::HasPoints {
                        points: envelope.points.len() as u32,
                    });
                }
                let id = envelope.id;
                next.envelopes.retain(|envelope| envelope.id != id);
            }
            AutomationAction::WriteAuthored {
                id,
                author,
                points,
                keep_user_edits,
            } => {
                next.planned(*id, |envelope| plan_authored(envelope, author, points, *keep_user_edits))?;
            }
            AutomationAction::ClearAuthored { id, author } => {
                next.planned(*id, |envelope| Ok(plan_clear_authored(envelope, author)))?;
            }
            AutomationAction::ClearPoints { id, from, to } => {
                let envelope = next.envelope_mut(*id)?;
                let (from, to) = (from.unwrap_or(f64::NEG_INFINITY), to.unwrap_or(f64::INFINITY));
                if to < from {
                    return Err(AutomationError::BackwardsRange { from, to });
                }
                envelope.retain_points(|point| point.at < from || point.at > to);
            }
        }
        // A point gone takes its author with it.
        for envelope in next.envelopes.iter_mut() {
            envelope.prune_authors();
        }
        Ok(next)
    }
}

/// Everything anyone can do to automation. As JSON an action is
/// `{"action": "add_point", "id": 4, "point": {"at": 12.5, "value": 0.5}}`.
///
/// Covers the old `AUTOMATION_SHOW` (add_envelope, show_envelope),
/// `AUTOMATION_MODE` and `AUTOMATION_SET_MODE` (set_track_mode, and
/// set_envelope_mode for the old per-envelope form),
/// `AUTOMATION_WRITE` and `FX_AUTOMATE` (write_points),
/// `AUTOMATION_CLEAR` and `FX_UNAUTOMATE` (clear_points, remove_envelope),
/// `AUTOMATION_POINTS_EDIT`'s edits (add, move, delete a point) and
/// `AUTOMATION_LANE_SET`'s (hide, bypass, placement, height, colour, order).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum AutomationAction {
    /// Add an envelope on a target that has none. Points with no ids are
    /// numbered from 1. A `mode` on it (the old per-envelope form) sets its
    /// track's mode, or bypasses it when `off`.
    AddEnvelope { envelope: Envelope },
    /// Remove an envelope and its points.
    RemoveEnvelope { id: EnvelopeId },
    /// The old per-envelope mode, kept for one release: `off` bypasses
    /// the envelope; any other mode un-bypasses it and sets its track's
    /// mode (refused for an envelope no track's mode reads by itself: use
    /// `set_track_mode`).
    SetEnvelopeMode { id: EnvelopeId, mode: Mode },
    /// Set how every envelope a track (or the master) owns plays and writes.
    SetTrackMode { owner: ModeOwner, mode: Mode },
    /// Carry track automation with moves, copies, ripple and section edits.
    SetAutomationFollowsItems { on: bool },
    /// Keep an envelope but don't play it, or play it again.
    SetEnvelopeBypassed { id: EnvelopeId, bypassed: bool },
    /// Draw an envelope in its own lane or over the media.
    SetEnvelopePlacement { id: EnvelopeId, placement: Placement },
    /// The shape new points on an envelope take.
    SetDefaultShape { id: EnvelopeId, shape: Shape },
    /// How a volume envelope's points are joined: in amplitude or along the fader.
    SetEnvelopeScaling { id: EnvelopeId, scaling: curve::Scaling },
    /// Give an envelope's lane a colour (`0xRRGGBB`), or the parameter's.
    SetEnvelopeColour {
        id: EnvelopeId,
        #[serde(default)]
        colour: Option<u32>,
    },
    /// Set where an envelope's lane sits among its track's (lower first;
    /// ties by id). A reorder gesture sends one per lane it moved.
    SetEnvelopeOrder { id: EnvelopeId, order: u32 },
    /// Count an envelope's points in seconds or beats from now on; their
    /// times are converted through `tempo` (the project's map), so the
    /// curve is where it was.
    SetEnvelopeTime {
        id: EnvelopeId,
        time: EnvelopeTime,
        tempo: TempoMap,
    },
    /// Point an envelope at another parameter, its points kept (they must
    /// be in the new one's range). One envelope per parameter. What a
    /// replaced processor's envelopes are moved by, and how an unresolved
    /// one is pointed somewhere that is there. Read from its old name,
    /// `set_envelope_target` with a `target`, too.
    #[serde(alias = "set_envelope_target")]
    RemapEnvelope {
        id: EnvelopeId,
        #[serde(deserialize_with = "saved_target", alias = "target")]
        to: Address,
    },
    /// Show an envelope in a lane of its own, or hide it.
    ShowEnvelope { id: EnvelopeId, visible: bool },
    /// Arm an envelope to be written, or disarm it.
    SetEnvelopeArmed { id: EnvelopeId, armed: bool },
    /// Set an envelope lane's height in pixels, or let it take the default.
    SetLaneHeight {
        id: EnvelopeId,
        #[serde(default)]
        height: Option<u32>,
    },
    /// Add a point, after any already at its time. It gets the next id.
    AddPoint { id: EnvelopeId, point: Point },
    /// Put a point in under an id of the caller's (what a `.session`
    /// import or a merge does, so ids survive), after any already at its
    /// time.
    PlacePoint { id: EnvelopeId, point_id: PointId, point: Point },
    /// Move the point `point` (its time, value, shape, tension); it keeps
    /// its id and may pass its neighbours.
    MovePoint { id: EnvelopeId, point: PointId, to: Point },
    /// Delete the point `point`.
    DeletePoint { id: EnvelopeId, point: PointId },
    /// Remove the `index`th point (from 0, in time order). The index form
    /// of `delete_point`, kept for one release.
    RemovePoint { id: EnvelopeId, index: u32 },
    /// Replace the `index`th point; it keeps its id and may move in the
    /// order. The index form of `move_point`, kept for one release.
    SetPoint { id: EnvelopeId, index: u32, point: Point },
    /// Write points in time order, replacing what was between the first and the last.
    WritePoints { id: EnvelopeId, points: Vec<Point> },
    /// Move selected points by a time and a value (in the parameter's
    /// space: dB on a strip's gain); each passes its neighbours.
    MovePoints { set: PointSet, by_time: f64, by_value: f64 },
    /// Map selected points' times from `span` onto `to`.
    StretchPoints { set: PointSet, span: Span, to: Span },
    /// Scale selected values by `factor` about `pivot` (in the parameter's space).
    ScalePoints { set: PointSet, factor: f64, pivot: Pivot },
    /// Offset selected values by `by` (dB on a strip's gain).
    OffsetPoints { set: PointSet, by: f64 },
    /// Compress selected values towards `pivot` by `ratio`.
    CompressPoints { set: PointSet, ratio: f64, pivot: Pivot },
    /// Tilt selected values: `left_by` at the first, `right_by` at the last.
    TiltPoints { set: PointSet, left_by: f64, right_by: f64 },
    /// Give selected points' segments a shape (and a tension).
    SetShapes {
        set: PointSet,
        shape: Shape,
        #[serde(default)]
        tension: Option<f64>,
    },
    /// One segment from `from` to `to` in `shape`; what lay between goes.
    RampBetween {
        id: EnvelopeId,
        from: PointId,
        to: PointId,
        shape: Shape,
    },
    /// Drop the points (these, or those in `span`, or all) the curve can
    /// lose and stay within `tolerance` (in the parameter's space).
    ThinPoints {
        id: EnvelopeId,
        #[serde(default)]
        ids: Option<Vec<PointId>>,
        #[serde(default)]
        span: Option<Span>,
        tolerance: f64,
    },
    /// Take the wobble out of the curve in `span`: each value averaged with
    /// those up to `reach` before and after it. The values at the ends stay,
    /// and the curve outside is unchanged.
    SmoothSpan { id: EnvelopeId, span: Span, reach: f64 },
    /// Move every point after `from` by `by` (a ripple; the curve up to
    /// `from` unchanged).
    ShiftSpan { id: EnvelopeId, from: f64, by: f64 },
    /// Delete what lies in `span` (the curve outside unchanged); with
    /// `close`, pull what follows back by its length.
    CutSpan { id: EnvelopeId, span: Span, close: bool },
    /// Copy `span` of one envelope onto the parameter at `to`, starting
    /// at `at`, replacing what was there; the envelope is made (as
    /// `new_id`) when `to` has none.
    CopySpan {
        from: EnvelopeId,
        span: Span,
        to: Address,
        at: f64,
        convert: Convert,
        new_id: EnvelopeId,
    },
    /// Lay `points` (times from 0, in order) into an envelope at `at`;
    /// with `replace`, what was under them goes.
    PasteSpan {
        id: EnvelopeId,
        points: Vec<Point>,
        at: f64,
        replace: bool,
    },
    /// Delete every point of an envelope (the envelope stays).
    ClearEnvelope { id: EnvelopeId },
    /// Show or hide every envelope `filter` takes.
    ShowEnvelopes { filter: manager::Filter, visible: bool },
    /// Arm or disarm every envelope `filter` takes.
    ArmEnvelopes { filter: manager::Filter, armed: bool },
    /// Bypass or play every envelope `filter` takes.
    BypassEnvelopes { filter: manager::Filter, bypassed: bool },
    /// Remove every envelope with no points (on `holder`, or anywhere).
    RemoveEmptyEnvelopes {
        #[serde(default)]
        holder: Option<Holder>,
    },
    /// Automate a parameter: its envelope made (as `new_id`) when it has
    /// none, shown and armed (what a parameter's menu and "show last
    /// touched" do).
    Automate { address: Address, new_id: EnvelopeId },
    /// Stop automating a parameter: its envelope removed; refused while it
    /// has points unless `force`.
    Unautomate {
        address: Address,
        #[serde(default)]
        force: bool,
    },
    /// Points written by `author` (a leveler, a plug-in, an agent) over the
    /// span they cover, replacing what's there; with `keep_user_edits`, the
    /// user's own points there stay and shape their stretches.
    WriteAuthored {
        id: EnvelopeId,
        author: Author,
        points: Vec<Point>,
        #[serde(default)]
        keep_user_edits: bool,
    },
    /// "Only here": parameters with a value of their own over some parts of
    /// the song, and as they are everywhere else. Sets, never adds; a part
    /// with no value is taken away, and a ride goes with its last one. The
    /// ride is made where there is none, and refused where somebody has
    /// automated the parameter by hand.
    SetOver { rides: Vec<Over> },
    /// A parameter set section by section: up in every chorus, down where
    /// it's quiet. Sections are picked by name, by kind or by how they
    /// sound; asked again, it replaces what it wrote. Refused where somebody
    /// has automated the parameter by hand.
    AutomateBySection { by_section: BySection },
    /// Write what modulation makes of an effect's parameter from `from` to
    /// `to` (seconds) into its envelope, and switch those routes off: it
    /// plays the same there, as points. Around the envelope there is, or
    /// `around` (0 to 1), what the parameter is set to, where it has none.
    /// Refused for a follower, which needs the sound going by.
    BakeModulation {
        address: Address,
        from: f64,
        to: f64,
        #[serde(default)]
        around: Option<f64>,
    },
    /// Values set over parts of the song (`set_over`) somewhere else in it,
    /// as when their sections are moved: every part of each ride, where it
    /// is now. No value changes, so a locked fader's go along too.
    #[serde(rename = "carry_automation", alias = "carry_over")]
    CarryOver { rides: Vec<Carried> },
    /// Delete the points `author` wrote (the leveler's, a plug-in's).
    ClearAuthored { id: EnvelopeId, author: Author },
    /// Delete the points from `from` to `to` (all of them when not given).
    ClearPoints {
        id: EnvelopeId,
        #[serde(default)]
        from: Option<f64>,
        #[serde(default)]
        to: Option<f64>,
    },
}

/// Why an automation action was refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum AutomationError {
    #[error("there's no envelope {}", id.0)]
    NoSuchEnvelope { id: EnvelopeId },
    #[error("envelope {} already exists", id.0)]
    EnvelopeExists { id: EnvelopeId },
    #[error("that parameter already has an envelope: {}", id.0)]
    TargetTaken { id: EnvelopeId },
    #[error("there's no point number {index}")]
    NoSuchPoint { index: u32 },
    #[error("there's no point {}", point.0)]
    NoSuchPointId { point: PointId },
    #[error("{at} isn't a time")]
    NotATime { at: f64 },
    #[error("a value of {value} is outside what the parameter takes")]
    ValueOutOfRange { value: f64 },
    #[error("a tension of {tension} is outside −1 to 1")]
    TensionOutOfRange { tension: f64 },
    #[error("the points aren't in time order")]
    OutOfOrder,
    #[error("from {from} s to {to} s runs backwards")]
    BackwardsRange { from: f64, to: f64 },
    #[error("that parameter can't be automated")]
    NotAutomatable,
    #[error("that isn't a value of the parameter")]
    Unreadable,
    #[error("the point ids aren't one per point, each once")]
    PointIdsDontMatch,
    #[error("envelope already has a point {}", point.0)]
    PointIdTaken { point: PointId },
    #[error("no track's mode reads that envelope by itself: set its track's mode")]
    NoTrackMode,
    #[error("no points are selected")]
    EmptySelection,
    #[error("that parameter has no envelope")]
    NotAutomated,
    #[error("its envelope has {points} points: say force to remove them")]
    HasPoints { points: u32 },
    #[error("a reach of {reach} isn't a positive time")]
    BadReach { reach: f64 },
    #[error("a parameter that's only on or off can't be smoothed")]
    NotContinuous,
    #[error("a ratio of {ratio} isn't a positive number")]
    BadRatio { ratio: f64 },
    #[error("those two parameters' units differ: copy them normalised")]
    CannotConvert,
    #[error("it's already automated by hand: change it in its lane, or clear the lane first")]
    RiddenByHand { id: EnvelopeId },
    #[error("the song has no section called {section}")]
    NoSuchSection { section: String },
    #[error("no section is {pick}")]
    NothingPicked { pick: String },
    #[error("how loud and how sung the sections are isn't given, so none can be picked as {pick}: measure them first")]
    SectionsNotMeasured { pick: String },
    #[error("only a whole song knows its sections and its effects")]
    NeedsTheSong,
    #[error("no modulation moves it")]
    NotModulated,
    #[error("its modulation follows a sound, which can't be written without playing it")]
    FollowsASound,
    #[error("it has no envelope: say what it's set to (around, 0 to 1)")]
    NeedsItsValue,
}

/// The JSON Schema of [`AutomationAction`], for the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(AutomationAction)
}

#[cfg(test)]
mod items_tests;
#[cfg(test)]
mod over_tests;
#[cfg(test)]
mod tests;
