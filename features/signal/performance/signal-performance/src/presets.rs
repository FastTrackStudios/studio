//! Block presets: a block's parameters (and whether it's on), saved by
//! name per kind of block (the files are `signal-performance-store`'s).

use alloc::{collections::BTreeMap, string::String};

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
