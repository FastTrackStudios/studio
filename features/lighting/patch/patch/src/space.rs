//! Where a fixture is: on the wire and in the room. Moved here from
//! `lighting-vocabulary` (old `ignition-proto`), with the same JSON.

use alloc::string::String;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::ChanId;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Vec3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Quat {
    pub w: f64,
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

/// A fixture's placement in the venue.
///
/// `position` and `orientation` are the *hang* (how it is rigged), never
/// the aim — see
/// `docs/domain/norco-venue-reference.md` for why conflating the two is a
/// bug: it draws the fixture bolted on at a false angle and offsets every
/// live pan/tilt reading.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Placement {
    pub position: Vec3,
    pub orientation: Quat,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PatchEntry {
    pub chan: ChanId,
    pub fixture_type: String,
    pub placement: Placement,
    /// Where this fixture actually lives on the wire — absent for a fixture
    /// that isn't DMX-controlled at all (a static prop/architectural
    /// object never has this). `None` means "render at its fixed
    /// placement/colour, there is no live signal to read."
    #[serde(default)]
    pub dmx: Option<DmxAddress>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DmxAddress {
    pub universe: u16,
    /// 1-based start channel within the universe (1..=512), matching Eos/QLC+
    /// convention — the fixture's footprint runs from here through
    /// `start + footprint_len - 1` per its `ChannelMap`.
    pub start_channel: u16,
}

