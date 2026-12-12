//! Block presets: a block's parameters (and whether it's on), saved by
//! name per kind of block; module presets: the blocks a module (Time,
//! Drive, Amp…) sets, saved by name per module. The files are
//! `signal-performance-store`'s.

use alloc::{collections::BTreeMap, string::String, vec::Vec};

use serde::{Deserialize, Serialize};

/// What a block preset holds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BlockPreset {
    /// Values by parameter key, plain.
    #[serde(default)]
    pub params: BTreeMap<String, f64>,
    #[serde(default)]
    pub bypass: bool,
}

/// What a module preset holds: the blocks the module sets, in chain
/// order, each with the id it takes in a patch, its kind, values and
/// on/off (a capture's path in `state`, an IR's in `asset`). Applied to a
/// patch, a block of the same id takes them; one the patch hasn't is added.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ModulePreset {
    #[serde(default)]
    pub blocks: Vec<signal::Block>,
}
