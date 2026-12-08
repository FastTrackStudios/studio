//! The forms effects were kept in before chains: an owner's slot list, and
//! the slot actions. **Read, never stored**: a project description, a
//! `.session` file, a template or a history written with slots opens
//! through these, mapped to chains by [`crate::slots`]. The same JSON as
//! the `fx-chain` crate wrote (its `Slot`, `ChainSlots`, `FxAction`), so
//! every old file reads.

use alloc::{string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{BlockId, Owner, ParamValue};

/// Which effect: its format and its own identifier (`clap:com.x.eq`,
/// `vst3:<class id>`, `fts:FTS Mic`). A block's processor, as text.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct EffectId(pub String);

impl EffectId {
    pub fn new(id: impl Into<String>) -> EffectId {
        EffectId(id.into())
    }
}

/// One effect in a slot list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Slot {
    pub id: BlockId,
    pub effect: EffectId,
    #[serde(default)]
    pub name: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub offline: bool,
    #[serde(default = "one")]
    pub wet: f64,
    #[serde(default)]
    pub params: Vec<ParamValue>,
    #[serde(default)]
    pub state: Option<String>,
}

fn yes() -> bool {
    true
}

fn one() -> f64 {
    1.0
}

impl Slot {
    /// `effect`, on, fully wet, as it loads.
    pub fn new(id: BlockId, effect: EffectId, name: impl Into<String>) -> Slot {
        Slot {
            id,
            effect,
            name: name.into(),
            enabled: true,
            offline: false,
            wet: 1.0,
            params: Vec::new(),
            state: None,
        }
    }

    /// The value set on parameter `index`, if one is.
    #[must_use]
    pub fn param(&self, index: u32) -> Option<f64> {
        self.params.iter().find(|param| param.index == index).map(|param| param.value)
    }
}

/// One owner's slots, in order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChainSlots {
    pub chain: Owner,
    pub slots: Vec<Slot>,
}

/// A slot action, as a saved history or an old caller has it
/// (`{"action": "set_effect_enabled", "id": 7, "enabled": false}`): each
/// runs as the chain action it is ([`crate::slots::effects_change`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum FxAction {
    AddEffect {
        chain: Owner,
        slot: Slot,
        #[serde(default)]
        at: Option<u32>,
    },
    RemoveEffect {
        id: BlockId,
    },
    MoveEffect {
        id: BlockId,
        to: u32,
        #[serde(default)]
        chain: Option<Owner>,
    },
    ReplaceEffect {
        id: BlockId,
        effect: EffectId,
        #[serde(default)]
        name: String,
        #[serde(default)]
        state: Option<String>,
    },
    RenameEffect {
        id: BlockId,
        name: String,
    },
    SetEffectEnabled {
        id: BlockId,
        enabled: bool,
    },
    SetEffectOffline {
        id: BlockId,
        offline: bool,
    },
    SetEffectWet {
        id: BlockId,
        wet: f64,
    },
    SetParameter {
        id: BlockId,
        index: u32,
        value: f64,
    },
    RemoveParameter {
        id: BlockId,
        index: u32,
    },
    SetEffectState {
        id: BlockId,
        #[serde(default)]
        state: Option<String>,
    },
}
