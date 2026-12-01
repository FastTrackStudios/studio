//! Automation: envelopes that move a parameter over time. Values and pure
//! functions, so the engine plays the same curve a lane draws.
//!
//! - [`Target`]: the parameter an envelope moves, by address: a track's
//!   volume, pan, width or mute (before or after its effects), a send's,
//!   an item's, the master's, or an effect's parameter (the old
//!   `EnvelopeType`, `SendEnvelopeKind` and `TakeEnvelopeKind`,
//!   `automation/envelope.rs` at `6985ad98f`). Each has its range.
//! - [`Envelope`]: its points in time order, its [`Mode`], whether it's
//!   shown and armed. [`Envelope::value_at`]: what it plays at a time, each
//!   segment bent by its point's [`Shape`] (`automation/play.rs`, ported).
//! - [`Automation`]: every envelope, one per target. [`AutomationAction`]
//!   and [`Automation::apply`]: what anyone can do, and when it's refused.
//!   Whether a target's track, send, item or effect exists is the
//!   project's to check: this crate knows addresses, not what they point at.
//!
//! **Units** are the parameter's own: volume a gain (1 is 0 dB, up to 4),
//! pan −1 left to 1 right, width −1 to 1, mute 1 muted and 0 playing, an
//! effect parameter normalized 0 to 1, pitch in semitones (±48). REAPER's
//! file has mute the other way up (1 plays): the importer turns it over,
//! as the old loader did (`project_loader.rs:1096`).
//!
//! - [`AutomationItems`]: pieces of curve kept in pools and placed on
//!   envelopes as items; [`AutomationItemAction`] and
//!   [`AutomationItems::apply`] (`items.rs`). [`by_section`]: a move made
//!   section by section, as points or pooled items.
//!
//! **Not here:** what touch, latch and write do while playing (the engine's), the
//! global override, the vocal leveler's stages.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod address;
pub mod by_section;
mod items;
mod maths;

pub use self::address::OTHER;
pub use self::items::{
    AutomationItem, AutomationItemAction, AutomationItemError, AutomationItemId, AutomationItems, Pool, PoolId, curve_between,
    item_action_schema,
};

use alloc::{string::String, vec::Vec};

use parameters::{Address, Holder};

use fx_chain::SlotId;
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
    TakeVolume { item: ItemId, lane: comping::LaneId },
    MasterVolume,
    MasterPan,
    /// One of an effect's parameters, by its index.
    Parameter { slot: SlotId, index: u32 },
    /// A track envelope REAPER has that's named nothing above, by its
    /// chunk's name: kept so nothing a file holds is dropped.
    Other { track: TrackId, name: String },
}

/// The largest gain a volume envelope reaches: 4, about +12 dB.
pub const MAX_GAIN: f64 = 4.0;

impl Target {
    /// The lowest and highest value it takes.
    pub fn range(&self) -> (f64, f64) {
        match self {
            Target::Volume(_)
            | Target::VolumePreFx(_)
            | Target::SendVolume(_)
            | Target::ItemVolume(_)
            | Target::TakeVolume { .. }
            | Target::MasterVolume => {
                (0.0, MAX_GAIN)
            }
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

/// How a segment goes from a point to the next: REAPER's six.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    #[default]
    Linear,
    /// Holds the point's value to the next point.
    Square,
    /// An S: eases out and in.
    SlowStartEnd,
    /// Most of the move early.
    FastStart,
    /// Most of the move late.
    FastEnd,
    /// Bent by the point's tension: a fast start below 0, a fast end above.
    Bezier,
}

impl Shape {
    /// REAPER's point shape number (0 linear … 5 bezier).
    pub fn from_reaper(shape: i32) -> Shape {
        match shape {
            1 => Shape::Square,
            2 => Shape::SlowStartEnd,
            3 => Shape::FastStart,
            4 => Shape::FastEnd,
            5 => Shape::Bezier,
            _ => Shape::Linear,
        }
    }

    pub fn to_reaper(self) -> i32 {
        match self {
            Shape::Linear => 0,
            Shape::Square => 1,
            Shape::SlowStartEnd => 2,
            Shape::FastStart => 3,
            Shape::FastEnd => 4,
            Shape::Bezier => 5,
        }
    }

    /// How far a segment has come from its first value toward its next,
    /// `f` of the way along it (`0..=1`), bent by this shape
    /// (`EnvelopeShape::ease`).
    pub fn ease(self, f: f64, tension: f64) -> f64 {
        let f = f.clamp(0.0, 1.0);
        match self {
            Shape::Linear => f,
            Shape::Square => 0.0,
            Shape::SlowStartEnd => f * f * (3.0 - 2.0 * f),
            Shape::FastStart => 1.0 - (1.0 - f) * (1.0 - f) * (1.0 - f),
            Shape::FastEnd => f * f * f,
            Shape::Bezier => maths::powf(f, maths::powf(4.0, tension.clamp(-1.0, 1.0))),
        }
    }
}

/// One point of an envelope.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Point {
    /// Where, in seconds (an item's envelope: from the item's start).
    pub at: f64,
    pub value: f64,
    /// How the segment from here to the next goes.
    #[serde(default)]
    pub shape: Shape,
    /// For a bezier: −1 to 1.
    #[serde(default)]
    pub tension: f64,
}

impl Point {
    pub fn new(at: f64, value: f64) -> Point {
        Point {
            at,
            value,
            shape: Shape::Linear,
            tension: 0.0,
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

/// The range of values a parameter takes at `address`: a strip's volume
/// 0 to its most, pan and width -1 to 1, mute 0 to 1, pitch -48 to 48, an
/// effect's parameter 0 to 1 (normalized); anything else is unbounded.
#[must_use]
pub fn range(address: &Address) -> (f64, f64) {
    match Target::from_address(address) {
        Some(target) => target.range(),
        None if matches!(address.holder, Holder::Slot(_)) => (0.0, 1.0),
        None => (f64::MIN, f64::MAX),
    }
}

/// The value the parameter at `address` rests at with no automation.
#[must_use]
pub fn neutral(address: &Address) -> f64 {
    Target::from_address(address).map_or(0.0, |target| target.neutral())
}

/// The track the parameter at `address` belongs to, when it belongs to one directly.
#[must_use]
pub fn track_of(address: &Address) -> Option<TrackId> {
    match address.holder {
        Holder::Track(track) => Some(TrackId(track)),
        Holder::Send(_) | Holder::Item(_) | Holder::Master | Holder::Slot(_) | Holder::Take { .. } => None,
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

/// One envelope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Envelope {
    pub id: EnvelopeId,
    /// The parameter it moves. Read from the old form (a [`Target`]) too.
    #[serde(deserialize_with = "saved_target")]
    pub target: Address,
    /// In time order; two at one time are a jump.
    #[serde(default)]
    pub points: Vec<Point>,
    #[serde(default)]
    pub mode: Mode,
    /// Shown in a lane of its own.
    #[serde(default)]
    pub visible: bool,
    /// Armed to be written.
    #[serde(default)]
    pub armed: bool,
    /// Its lane's height in pixels, once someone has set one.
    #[serde(default)]
    pub height: Option<u32>,
}

impl Envelope {
    pub fn new(id: EnvelopeId, target: impl Into<Address>) -> Envelope {
        Envelope {
            id,
            target: target.into(),
            points: Vec::new(),
            mode: Mode::TrimRead,
            visible: false,
            armed: false,
            height: None,
        }
    }

    /// The value it gives at `at`: the first point's before it, the last's
    /// after it, and between two points the first's shape. Where two
    /// points share a time the later holds from there on. `None` with no
    /// points (`play.rs`, `value_at`). An envelope that's off still has a
    /// value here: whether it plays is the mode's.
    pub fn value_at(&self, at: f64) -> Option<f64> {
        value_at(&self.points, at)
    }

    fn check(&self) -> Result<(), AutomationError> {
        for point in &self.points {
            check_point(&self.target, point)?;
        }
        Ok(())
    }

    fn insert(&mut self, point: Point) -> usize {
        let at = self.points.partition_point(|other| other.at <= point.at);
        self.points.insert(at, point);
        at
    }
}

/// [`Envelope::value_at`] over any points in time order.
pub fn value_at(points: &[Point], at: f64) -> Option<f64> {
    let after = points.partition_point(|point| point.at <= at);
    let before = after.checked_sub(1).map(|n| &points[n]);
    match (before, points.get(after)) {
        (None, next) => next.map(|point| point.value),
        (Some(point), None) => Some(point.value),
        (Some(a), Some(b)) => {
            let span = b.at - a.at;
            if span <= 0.0 {
                return Some(b.value);
            }
            let f = a.shape.ease((at - a.at) / span, a.tension);
            Some(a.value + (b.value - a.value) * f)
        }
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

/// Every envelope, one per target, by id.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct Automation {
    envelopes: Vec<Envelope>,
}

impl Automation {
    /// The envelopes to play from whatever a merged document or an
    /// importer holds: a repeated id or target keeps its first, points are
    /// put in time order (stable), points that aren't times dropped and
    /// values brought into the target's range.
    pub fn from_envelopes(envelopes: impl IntoIterator<Item = Envelope>) -> Automation {
        let mut kept = Automation::default();
        for mut envelope in envelopes {
            if kept.get(envelope.id).is_some() || kept.on(&envelope.target).is_some() {
                continue;
            }
            let (low, high) = range(&envelope.target);
            envelope.points.retain(|point| point.at.is_finite() && !point.value.is_nan());
            for point in &mut envelope.points {
                point.value = point.value.clamp(low, high);
                if !(-1.0..=1.0).contains(&point.tension) {
                    point.tension = 0.0;
                }
            }
            envelope.points.sort_by(|a, b| a.at.total_cmp(&b.at));
            kept.envelopes.push(envelope);
        }
        kept.envelopes.sort_by_key(|envelope| envelope.id);
        kept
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
        self.envelopes.is_empty()
    }

    /// The envelopes whose targets `keep` says still exist: what removing
    /// a track, a send, an item or an effect does here.
    pub fn retain_targets(&self, keep: impl Fn(&Address) -> bool) -> Automation {
        Automation {
            envelopes: self.envelopes.iter().filter(|envelope| keep(&envelope.target)).cloned().collect(),
        }
    }

    fn envelope_mut(&mut self, id: EnvelopeId) -> Result<&mut Envelope, AutomationError> {
        self.envelopes
            .iter_mut()
            .find(|envelope| envelope.id == id)
            .ok_or(AutomationError::NoSuchEnvelope { id })
    }

    /// The automation after `action`, or why it's refused.
    pub fn apply(&self, action: &AutomationAction) -> Result<Automation, AutomationError> {
        let mut next = self.clone();
        match action {
            AutomationAction::AddEnvelope { envelope } => {
                if self.get(envelope.id).is_some() {
                    return Err(AutomationError::EnvelopeExists { id: envelope.id });
                }
                if let Some(other) = self.on(&envelope.target) {
                    return Err(AutomationError::TargetTaken { id: other.id });
                }
                envelope.check()?;
                if envelope.points.windows(2).any(|pair| pair[1].at < pair[0].at) {
                    return Err(AutomationError::OutOfOrder);
                }
                let at = next.envelopes.partition_point(|other| other.id < envelope.id);
                next.envelopes.insert(at, envelope.clone());
            }
            AutomationAction::RemoveEnvelope { id } => {
                next.envelope_mut(*id)?;
                next.envelopes.retain(|envelope| envelope.id != *id);
            }
            AutomationAction::SetEnvelopeMode { id, mode } => next.envelope_mut(*id)?.mode = *mode,
            AutomationAction::SetEnvelopeTarget { id, target } => {
                if let Some(other) = self.on(target).filter(|other| other.id != *id) {
                    return Err(AutomationError::TargetTaken { id: other.id });
                }
                let envelope = next.envelope_mut(*id)?;
                envelope.target = target.clone();
                // Its points stay, so they must be values the new parameter takes.
                envelope.check()?;
            }
            AutomationAction::ShowEnvelope { id, visible } => next.envelope_mut(*id)?.visible = *visible,
            AutomationAction::SetEnvelopeArmed { id, armed } => next.envelope_mut(*id)?.armed = *armed,
            AutomationAction::SetLaneHeight { id, height } => next.envelope_mut(*id)?.height = *height,
            AutomationAction::AddPoint { id, point } => {
                let envelope = next.envelope_mut(*id)?;
                check_point(&envelope.target, point)?;
                envelope.insert(*point);
            }
            AutomationAction::RemovePoint { id, index } => {
                let envelope = next.envelope_mut(*id)?;
                if *index as usize >= envelope.points.len() {
                    return Err(AutomationError::NoSuchPoint { index: *index });
                }
                envelope.points.remove(*index as usize);
            }
            AutomationAction::SetPoint { id, index, point } => {
                let envelope = next.envelope_mut(*id)?;
                check_point(&envelope.target, point)?;
                if *index as usize >= envelope.points.len() {
                    return Err(AutomationError::NoSuchPoint { index: *index });
                }
                envelope.points.remove(*index as usize);
                envelope.insert(*point);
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
                    envelope.points.retain(|point| point.at < first.at || point.at > last.at);
                    for point in points {
                        envelope.insert(*point);
                    }
                }
            }
            AutomationAction::ClearPoints { id, from, to } => {
                let envelope = next.envelope_mut(*id)?;
                let (from, to) = (from.unwrap_or(f64::NEG_INFINITY), to.unwrap_or(f64::INFINITY));
                if to < from {
                    return Err(AutomationError::BackwardsRange { from, to });
                }
                envelope.points.retain(|point| point.at < from || point.at > to);
            }
        }
        Ok(next)
    }
}

/// Everything anyone can do to automation. As JSON an action is
/// `{"action": "add_point", "id": 4, "point": {"at": 12.5, "value": 0.5}}`.
///
/// Covers the old `AUTOMATION_SHOW` (add_envelope, show_envelope),
/// `AUTOMATION_MODE` and `AUTOMATION_SET_MODE` (set_envelope_mode),
/// `AUTOMATION_WRITE` and `FX_AUTOMATE` (write_points),
/// `AUTOMATION_CLEAR` and `FX_UNAUTOMATE` (clear_points, remove_envelope),
/// `AUTOMATION_POINTS_EDIT`'s edits (add, set, remove a point) and
/// `AUTOMATION_LANE_SET`'s (hide, mode, height).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum AutomationAction {
    /// Add an envelope on a target that has none.
    AddEnvelope { envelope: Envelope },
    /// Remove an envelope and its points.
    RemoveEnvelope { id: EnvelopeId },
    /// Set how an envelope plays and writes.
    SetEnvelopeMode { id: EnvelopeId, mode: Mode },
    /// Make an envelope move another parameter, its points kept (they must
    /// be in the new one's range). One envelope per parameter.
    SetEnvelopeTarget {
        id: EnvelopeId,
        #[serde(deserialize_with = "saved_target")]
        target: Address,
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
    /// Add a point, after any already at its time.
    AddPoint { id: EnvelopeId, point: Point },
    /// Remove the `index`th point (from 0, in time order).
    RemovePoint { id: EnvelopeId, index: u32 },
    /// Replace the `index`th point; it may move in the order.
    SetPoint { id: EnvelopeId, index: u32, point: Point },
    /// Write points in time order, replacing what was between the first and the last.
    WritePoints { id: EnvelopeId, points: Vec<Point> },
    /// Delete the points from `from` to `to` seconds (all of them when not given).
    ClearPoints {
        id: EnvelopeId,
        #[serde(default)]
        from: Option<f64>,
        #[serde(default)]
        to: Option<f64>,
    },
}

/// Why an automation action was refused.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error, Serialize, Deserialize)]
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
}

/// The JSON Schema of [`AutomationAction`], for the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(AutomationAction)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod items_tests;
