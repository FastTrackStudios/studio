//! Effect chains: which effects sit on a track, its input, an item or the
//! master, in what order, and how each is set. The effects themselves stay
//! behind their id: this crate never knows what an effect does, only which
//! one it is and the values and state the project keeps for it.
//!
//! - [`Slot`]: one effect in a chain: its [`EffectId`], the name shown,
//!   bypass, offline, wet, the parameter values set on it, and the state it
//!   saved. The old `daw-proto` `Fx` (`fx/types.rs` at `6985ad98f`) less
//!   what's live (window open, latency, parameter names and ranges: the
//!   host's to say).
//! - [`Chain`]: whose chain: a track's, a track's input (REAPER's record
//!   FX), an item's, the master's, or the monitoring chain (the old
//!   `FxChainContext`, with items added).
//! - [`FxChains`]: every chain. [`FxAction`] and [`FxChains::apply`]: what
//!   anyone can do to them, and when it's refused.
//!
//! **Not here:** containers and parallel routing (`fx/tree.rs`), presets
//! and named config, parameter modulation, the installed-effects catalogue
//! (the host's), the FTS default chains.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{string::String, vec::Vec};

use item::{ItemId, Items};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::{TrackId, Tracks};

/// One effect in a chain. Chosen by whoever adds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct SlotId(pub u64);

/// Which effect: its format and its own identifier, as the host finds it
/// (`clap:com.fasttrackstudio.eq`, `vst3:<class id>`, `vst:ReaEQ`,
/// `js:utility/volume`, `fts:FTS Mic`). Never empty.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct EffectId(pub String);

impl EffectId {
    pub fn new(id: impl Into<String>) -> EffectId {
        EffectId(id.into())
    }
}

/// Whose chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Chain {
    /// A track's effects, after its items and input.
    Track(TrackId),
    /// What a track records through (REAPER's input FX).
    Input(TrackId),
    /// An item's own effects.
    Item(ItemId),
    /// The master's.
    Master,
    /// The monitoring chain: heard, never rendered.
    Monitoring,
}

/// A parameter's value, by the effect's own parameter index: normalized,
/// 0 to 1, as `FxParams` and `FX_SET`'s `=0.4` have it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ParamValue {
    pub index: u32,
    pub value: f64,
}

/// One effect in a chain.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Slot {
    pub id: SlotId,
    pub effect: EffectId,
    /// The name shown on it.
    #[serde(default)]
    pub name: String,
    /// On (the default), or bypassed.
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Unloaded: takes no processing and passes nothing through it.
    #[serde(default)]
    pub offline: bool,
    /// How much of it is heard: 0 dry to 1 all of it (the default).
    #[serde(default = "one")]
    pub wet: f64,
    /// The values set on it over its state, by index, in index order.
    #[serde(default)]
    pub params: Vec<ParamValue>,
    /// The state it saved, as it saved it (base64, a REAPER chunk's text):
    /// raw, kept byte for byte.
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
    pub fn new(id: SlotId, effect: EffectId, name: impl Into<String>) -> Slot {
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
    pub fn param(&self, index: u32) -> Option<f64> {
        self.params.iter().find(|param| param.index == index).map(|param| param.value)
    }

    fn set_param(&mut self, index: u32, value: f64) {
        match self.params.binary_search_by_key(&index, |param| param.index) {
            Ok(at) => self.params[at].value = value,
            Err(at) => self.params.insert(at, ParamValue { index, value }),
        }
    }

    fn check(&self) -> Result<(), FxError> {
        if self.effect.0.is_empty() {
            return Err(FxError::NoEffect { id: self.id });
        }
        check_wet(self.wet)?;
        for param in &self.params {
            check_value(param.value)?;
        }
        Ok(())
    }

    /// The slot with its values brought into range and its params in order.
    fn tidy(mut self) -> Slot {
        self.wet = if self.wet.is_nan() { 1.0 } else { self.wet.clamp(0.0, 1.0) };
        let params = core::mem::take(&mut self.params);
        for param in params.into_iter().filter(|param| !param.value.is_nan()) {
            self.set_param(param.index, param.value.clamp(0.0, 1.0));
        }
        self
    }
}

fn check_wet(wet: f64) -> Result<(), FxError> {
    if (0.0..=1.0).contains(&wet) { Ok(()) } else { Err(FxError::WetOutOfRange { wet }) }
}

fn check_value(value: f64) -> Result<(), FxError> {
    if (0.0..=1.0).contains(&value) { Ok(()) } else { Err(FxError::ValueOutOfRange { value }) }
}

/// One chain's slots, in order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChainSlots {
    pub chain: Chain,
    pub slots: Vec<Slot>,
}

/// Every chain that has an effect in it, by owner.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct FxChains {
    chains: Vec<ChainSlots>,
}

impl FxChains {
    /// The chains to play from whatever a merged document or an importer
    /// holds, against `tracks` and `items`: a chain whose owner isn't there,
    /// a repeated slot id or a slot with no effect is dropped, and values
    /// out of range are brought into it.
    pub fn from_parts(chains: impl IntoIterator<Item = ChainSlots>, tracks: &Tracks, items: &Items) -> FxChains {
        let mut kept = FxChains::default();
        for ChainSlots { chain, slots } in chains {
            if !owner_exists(chain, tracks, items) {
                continue;
            }
            for slot in slots {
                if !slot.effect.0.is_empty() && kept.find(slot.id).is_none() {
                    kept.slots_mut(chain).push(slot.tidy());
                }
            }
        }
        kept
    }

    /// Every chain with an effect in it.
    pub fn chains(&self) -> &[ChainSlots] {
        &self.chains
    }

    /// The slots of `chain`, in order; none if it's empty.
    pub fn slots(&self, chain: Chain) -> &[Slot] {
        self.chains
            .iter()
            .find(|chains| chains.chain == chain)
            .map_or(&[], |chains| &chains.slots)
    }

    /// A slot, and the chain it's in.
    pub fn slot(&self, id: SlotId) -> Option<(Chain, &Slot)> {
        self.find(id).map(|(n, at)| (self.chains[n].chain, &self.chains[n].slots[at]))
    }

    pub fn is_empty(&self) -> bool {
        self.chains.is_empty()
    }

    /// The chains whose owners are in `tracks` and `items`: what removing a
    /// track or an item does here.
    pub fn with_owners(&self, tracks: &Tracks, items: &Items) -> FxChains {
        FxChains {
            chains: self
                .chains
                .iter()
                .filter(|chains| owner_exists(chains.chain, tracks, items))
                .cloned()
                .collect(),
        }
    }

    fn find(&self, id: SlotId) -> Option<(usize, usize)> {
        self.chains.iter().enumerate().find_map(|(n, chains)| {
            let at = chains.slots.iter().position(|slot| slot.id == id)?;
            Some((n, at))
        })
    }

    fn slots_mut(&mut self, chain: Chain) -> &mut Vec<Slot> {
        let n = match self.chains.iter().position(|chains| chains.chain == chain) {
            Some(n) => n,
            None => {
                let n = self.chains.partition_point(|other| other.chain < chain);
                self.chains.insert(n, ChainSlots { chain, slots: Vec::new() });
                n
            }
        };
        &mut self.chains[n].slots
    }

    fn slot_mut(&mut self, id: SlotId) -> Result<&mut Slot, FxError> {
        let (n, at) = self.find(id).ok_or(FxError::NoSuchSlot { id })?;
        Ok(&mut self.chains[n].slots[at])
    }

    /// Take a slot out, dropping its chain if that leaves it empty.
    fn take(&mut self, id: SlotId) -> Result<(Chain, usize, Slot), FxError> {
        let (n, at) = self.find(id).ok_or(FxError::NoSuchSlot { id })?;
        let chain = self.chains[n].chain;
        let slot = self.chains[n].slots.remove(at);
        if self.chains[n].slots.is_empty() {
            self.chains.remove(n);
        }
        Ok((chain, at, slot))
    }

    /// The chains after `action`, with these tracks and items, or why it's refused.
    pub fn apply(&self, tracks: &Tracks, items: &Items, action: &FxAction) -> Result<FxChains, FxError> {
        let mut next = self.clone();
        match action {
            FxAction::AddEffect { chain, slot, at } => {
                if !owner_exists(*chain, tracks, items) {
                    return Err(FxError::NoSuchOwner { chain: *chain });
                }
                if self.find(slot.id).is_some() {
                    return Err(FxError::SlotExists { id: slot.id });
                }
                slot.check()?;
                let slots = next.slots_mut(*chain);
                let at = at.map_or(slots.len(), |at| at as usize);
                if at > slots.len() {
                    return Err(FxError::OutOfRange {
                        to: at as u32,
                        count: slots.len() as u32,
                    });
                }
                slots.insert(at, slot.clone());
            }
            FxAction::RemoveEffect { id } => {
                next.take(*id)?;
            }
            FxAction::MoveEffect { id, to, chain } => {
                let (from, _, slot) = next.take(*id)?;
                let chain = chain.unwrap_or(from);
                if !owner_exists(chain, tracks, items) {
                    return Err(FxError::NoSuchOwner { chain });
                }
                let slots = next.slots_mut(chain);
                if *to as usize > slots.len() {
                    return Err(FxError::OutOfRange {
                        to: *to,
                        count: slots.len() as u32,
                    });
                }
                slots.insert(*to as usize, slot);
            }
            FxAction::ReplaceEffect { id, effect, name, state } => {
                let slot = next.slot_mut(*id)?;
                slot.effect = effect.clone();
                slot.name.clone_from(name);
                slot.state.clone_from(state);
                slot.params.clear();
                slot.check()?;
            }
            FxAction::RenameEffect { id, name } => next.slot_mut(*id)?.name.clone_from(name),
            FxAction::SetEffectEnabled { id, enabled } => next.slot_mut(*id)?.enabled = *enabled,
            FxAction::SetEffectOffline { id, offline } => next.slot_mut(*id)?.offline = *offline,
            FxAction::SetEffectWet { id, wet } => {
                check_wet(*wet)?;
                next.slot_mut(*id)?.wet = *wet;
            }
            FxAction::SetParameter { id, index, value } => {
                check_value(*value)?;
                next.slot_mut(*id)?.set_param(*index, *value);
            }
            FxAction::RemoveParameter { id, index } => {
                let slot = next.slot_mut(*id)?;
                let at = slot
                    .params
                    .binary_search_by_key(index, |param| param.index)
                    .map_err(|_| FxError::NoSuchParameter { id: *id, index: *index })?;
                slot.params.remove(at);
            }
            FxAction::SetEffectState { id, state } => {
                let slot = next.slot_mut(*id)?;
                slot.state.clone_from(state);
                slot.params.clear();
            }
        }
        Ok(next)
    }
}

fn owner_exists(chain: Chain, tracks: &Tracks, items: &Items) -> bool {
    match chain {
        Chain::Track(track) | Chain::Input(track) => tracks.get(track).is_some(),
        Chain::Item(item) => items.get(item).is_some(),
        Chain::Master | Chain::Monitoring => true,
    }
}

/// Everything anyone can do to effect chains. As JSON an action is
/// `{"action": "set_effect_enabled", "id": 7, "enabled": false}`.
///
/// Covers the old `FX_ADD` (add_effect), `FX_REMOVE`, `FX_MOVE`,
/// `FX_ENABLE` (set_effect_enabled), `FX_SET` by index or normalized value
/// (set_parameter: its words, "the plugin's own", are the host's to turn
/// into a value), `FX_STATE_SET` (set_effect_state), and the Effects
/// service's `set_offline`, `add_at`, `move_to`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum FxAction {
    /// Put an effect in a chain, at place `at` (0 is first; the end when not given).
    AddEffect {
        chain: Chain,
        slot: Slot,
        #[serde(default)]
        at: Option<u32>,
    },
    /// Take an effect out.
    RemoveEffect { id: SlotId },
    /// Move an effect to place `to`, in its chain or another.
    MoveEffect {
        id: SlotId,
        to: u32,
        #[serde(default)]
        chain: Option<Chain>,
    },
    /// Put another effect in a slot: its settings go, its place stays.
    ReplaceEffect {
        id: SlotId,
        effect: EffectId,
        #[serde(default)]
        name: String,
        #[serde(default)]
        state: Option<String>,
    },
    /// Rename an effect.
    RenameEffect { id: SlotId, name: String },
    /// Bypass an effect (`enabled: false`), or turn it back on.
    SetEffectEnabled { id: SlotId, enabled: bool },
    /// Unload an effect, or load it again.
    SetEffectOffline { id: SlotId, offline: bool },
    /// How much of an effect is heard: 0 dry to 1 all of it.
    SetEffectWet { id: SlotId, wet: f64 },
    /// Set one of an effect's parameters, normalized 0 to 1.
    SetParameter { id: SlotId, index: u32, value: f64 },
    /// Let go of the value set on one of an effect's parameters: what its
    /// state (or the effect's default) says applies again.
    RemoveParameter { id: SlotId, index: u32 },
    /// Load a state into an effect: the values set over the old one go.
    SetEffectState {
        id: SlotId,
        #[serde(default)]
        state: Option<String>,
    },
}

/// Why an effect action was refused.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum FxError {
    #[error("there's no effect {}", id.0)]
    NoSuchSlot { id: SlotId },
    #[error("effect {} already exists", id.0)]
    SlotExists { id: SlotId },
    #[error("there's nothing to hold a chain for {chain:?}")]
    NoSuchOwner { chain: Chain },
    #[error("effect {} names no effect", id.0)]
    NoEffect { id: SlotId },
    #[error("place {to} is past the end of a chain of {count}")]
    OutOfRange { to: u32, count: u32 },
    #[error("a wet of {wet} is outside 0 to 1")]
    WetOutOfRange { wet: f64 },
    #[error("effect {} has no value set on parameter {index}", id.0)]
    NoSuchParameter { id: SlotId, index: u32 },
    #[error("a parameter value of {value} is outside 0 to 1")]
    ValueOutOfRange { value: f64 },
}

/// The JSON Schema of [`FxAction`], for the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(FxAction)
}

#[cfg(test)]
mod tests;
