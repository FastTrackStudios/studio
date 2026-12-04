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
//!
//! **Not here:** what touch, latch and write do while playing (the engine's), the
//! global override, the vocal leveler's stages.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod address;
pub mod by_section;
mod items;

pub use self::address::OTHER;

// The curve itself (a point, a segment's shape, the value at a time) is
// its own contract, `curve`, so an item's player can apply one without
// this one (which depends on `item`). Its saved form is as before.
use curve::{Point, value_at};
pub use self::items::{
    AutomationItem, AutomationItemAction, AutomationItemError, AutomationItemId, AutomationItems, Pool, PoolId, curve_between,
    item_action_schema,
};

use alloc::{string::String, vec::Vec};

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
    TakeVolume { item: ItemId, lane: comping::LaneId },
    MasterVolume,
    MasterPan,
    /// One of an effect's parameters, by its index.
    Parameter { slot: BlockId, index: u32 },
    /// A track envelope REAPER has that's named nothing above, by its
    /// chunk's name: kept so nothing a file holds is dropped.
    Other { track: TrackId, name: String },
}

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
    if strip::names(address.holder).is_empty() {
        return (0.0, 1.0);
    }
    match &address.parameter {
        ParameterId::Name(name) => strip::describe(address.holder, name).map_or((f64::MIN, f64::MAX), |parameter| (parameter.min, parameter.max)),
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

/// Whether an envelope may be put on `address` at all, by its form: a
/// strip holder takes only its own parameters by name (and `other/…`, a
/// REAPER envelope kept by name); any other holder takes any id, since
/// what it has is its catalogue's to say, and an envelope on an id it
/// lacks is kept, unresolved, rather than refused.
pub fn check_address(address: &Address) -> Result<(), AutomationError> {
    if strip::names(address.holder).is_empty() {
        return Ok(());
    }
    let automatable = match &address.parameter {
        ParameterId::Name(name) => strip::describe(address.holder, name).is_some() || name.starts_with(names::OTHER),
        ParameterId::Number(_) => false,
    };
    if automatable { Ok(()) } else { Err(AutomationError::NotAutomatable) }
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
    Ok(if strip::names(address.holder).is_empty() { parameter.normalize(plain).get() } else { plain })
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
        check_address(&self.target)?;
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
    /// importer holds: an address no envelope may have ([`check_address`])
    /// is left out, a repeated id or target keeps its first, points are
    /// put in time order (stable), points that aren't times dropped and
    /// values brought into the target's range.
    pub fn from_envelopes(envelopes: impl IntoIterator<Item = Envelope>) -> Automation {
        let mut kept = Automation::default();
        for mut envelope in envelopes {
            if kept.get(envelope.id).is_some() || kept.on(&envelope.target).is_some() || check_address(&envelope.target).is_err() {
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
    #[error("that parameter can't be automated")]
    NotAutomatable,
    #[error("that isn't a value of the parameter")]
    Unreadable,
}

/// The JSON Schema of [`AutomationAction`], for the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(AutomationAction)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod items_tests;
