//! The old-data edge: `fx-chain`'s slots and a `signal` chain, both ways,
//! as pure functions (moved here from `signal-fx-chain`). What reads a
//! document, a `.session` file, a template or an `.rpp` written with slots
//! comes through here; so do the slot actions a caller still sends.
//!
//! A flat serial chain is a signal chain with one layer ([`signal::MAIN`]):
//!
//! | `fx_chain::Slot` | `signal::Block` |
//! |---|---|
//! | `id: SlotId(7)` | `id: "7"` |
//! | `effect: "clap:com.x.verb"` (an `EffectId`) | `kind`: the processor with that `PluginId` (`fts:` is Signal's own) |
//! | `name` | `name` (a plug-in's own name, `PluginRef::name`, is the host's to say: left empty) |
//! | `enabled` | `!bypass` |
//! | `offline` | `unloaded` |
//! | `wet` | `wet` |
//! | `params: [{index: 3, value: 0.4}]` (normalized) | `params: {"3": 0.4}` (a numbered key holds a normalized position) |
//! | `state` | `state` |
//!
//! [`chain_of`] is total over what `fx-chain` keeps (every effect id it
//! accepts parses as a `PluginId`, or the slot is refused by name);
//! [`slots_of`] refuses what a slot can't hold ([`MappingError`]): more
//! than one layer, modules, macros, routing, phases, keys, assets,
//! fallbacks, analyses, an algorithm, named (plain) values, a block id
//! that isn't a slot's number. [`chain_action`] says which `signal` action
//! each `fx-chain` action is.

use alloc::{
    string::{String, ToString},
    vec::Vec,
};

use crate::{EffectChains, EffectsAction, EffectsMove, OwnedChain};
use fx_chain::{ChainSlots, EffectId, FxAction, FxChains, ParamValue, Slot, SlotId};
use plugin_host::PluginId;
use signal::{Block, BlockKind, Chain, ChainAction, MAIN};

/// Why a slot or a chain has no form on the other side.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum MappingError {
    #[error("{text:?} is not an effect id (`format:id`)")]
    NotAnEffectId { text: String },
    #[error("block {block:?} is not a slot's number")]
    NotASlotId { block: String },
    #[error("the chain isn't one plain layer: it has {what}")]
    NotFlat { what: &'static str },
    #[error("block {block}'s value {key:?} is a plain value by name, not a numbered parameter")]
    NamedValue { block: String, key: String },
    #[error("a move into another chain is two actions, one on each chain")]
    AcrossChains,
}

/// Slot `slot` as a block.
///
/// # Errors
///
/// [`MappingError::NotAnEffectId`] when its effect id isn't `format:id`.
pub fn block_of(slot: &Slot) -> Result<Block, MappingError> {
    let processor = PluginId::parse(&slot.effect.0).map_err(|_| MappingError::NotAnEffectId {
        text: slot.effect.0.clone(),
    })?;
    // The plug-in's own name is the host's descriptor's, which a slot doesn't
    // keep: the name shown is the block's.
    let mut block = Block::new(slot.id.0.to_string(), BlockKind::from_processor(&processor, String::new()));
    block.name.clone_from(&slot.name);
    block.bypass = !slot.enabled;
    block.unloaded = slot.offline;
    block.wet = slot.wet;
    block.state.clone_from(&slot.state);
    block.params = slot.params.iter().map(|p| (p.index.to_string(), p.value)).collect();
    Ok(block)
}

/// A track's slots, in order, as a chain of one layer called `name`.
///
/// # Errors
///
/// [`MappingError::NotAnEffectId`] for a slot whose effect id isn't
/// `format:id`.
pub fn chain_of(name: &str, slots: &[Slot]) -> Result<Chain, MappingError> {
    let blocks = slots.iter().map(block_of).collect::<Result<Vec<_>, _>>()?;
    Ok(Chain::serial(name, blocks))
}

/// Block `block` as a slot.
///
/// # Errors
///
/// [`MappingError`]: a block id that isn't a number, a block with more
/// than a slot holds, a value kept by name.
pub fn slot_of(block: &Block) -> Result<Slot, MappingError> {
    let id = block
        .id
        .parse::<u64>()
        .ok()
        .filter(|n| n.to_string() == block.id)
        .ok_or_else(|| MappingError::NotASlotId { block: block.id.clone() })?;
    let more = [
        (block.algorithm.is_some(), "an algorithm"),
        (block.key.is_some(), "a key"),
        (block.asset.is_some(), "an asset"),
        (block.requires.is_some(), "a platform requirement"),
        (block.fallback.is_some(), "a fallback"),
        (block.phase.is_some(), "a mix phase"),
        (block.module.is_some(), "a module"),
        (block.analysis.is_some(), "an analysis"),
    ];
    if let Some((_, what)) = more.into_iter().find(|(has, _)| *has) {
        return Err(MappingError::NotFlat { what });
    }
    let mut params = Vec::with_capacity(block.params.len());
    for (key, value) in &block.params {
        let index = key.parse::<u32>().ok().filter(|n| n.to_string() == *key).ok_or_else(|| MappingError::NamedValue {
            block: block.id.clone(),
            key: key.clone(),
        })?;
        params.push(ParamValue { index, value: *value });
    }
    params.sort_by_key(|p| p.index);
    Ok(Slot {
        id: SlotId(id),
        effect: EffectId(block.kind.processor().to_string()),
        name: block.name.clone(),
        enabled: !block.bypass,
        offline: block.unloaded,
        wet: block.wet,
        params,
        state: block.state.clone(),
    })
}

/// A chain of one plain layer as a track's slots, in order.
///
/// # Errors
///
/// [`MappingError`]: more than one layer, or what a slot list can't hold.
pub fn slots_of(chain: &Chain) -> Result<Vec<Slot>, MappingError> {
    let [layer] = chain.lanes.as_slice() else {
        return Err(MappingError::NotFlat { what: "more or fewer than one layer" });
    };
    let more = [
        (!chain.macros.is_empty(), "macros"),
        (chain.bypass, "the whole chain bypassed"),
        (layer.to.is_some() || !layer.sends.is_empty(), "routing"),
        (layer.trigger.is_some() || !layer.midi_hits.is_empty(), "hit detection"),
        (!layer.modules.is_empty(), "modules"),
        (!layer.trims.is_empty() || !layer.bypass_phases.is_empty(), "mix phases"),
        (layer.gain_db != 0.0 || layer.mute, "a layer gain or mute"),
    ];
    if let Some((_, what)) = more.into_iter().find(|(has, _)| *has) {
        return Err(MappingError::NotFlat { what });
    }
    layer.blocks.iter().map(slot_of).collect()
}

/// The `signal` action an `fx-chain` action is, on the chain of the slot
/// it names (its one layer, [`MAIN`]).
///
/// # Errors
///
/// [`MappingError::AcrossChains`] for a move into another chain (a remove
/// from one and an add to the other), and [`MappingError::NotAnEffectId`]
/// for an effect id that isn't `format:id`.
pub fn chain_action(action: &FxAction) -> Result<ChainAction, MappingError> {
    let layer = || String::from(MAIN);
    let block = |id: &SlotId| id.0.to_string();
    Ok(match action {
        FxAction::AddEffect { slot, at, .. } => ChainAction::AddBlock {
            layer: layer(),
            block: block_of(slot)?,
            at: *at,
        },
        FxAction::RemoveEffect { id } => ChainAction::RemoveBlock { layer: layer(), block: block(id) },
        FxAction::MoveEffect { chain: Some(_), .. } => return Err(MappingError::AcrossChains),
        FxAction::MoveEffect { id, to, chain: None } => ChainAction::MoveBlock {
            layer: layer(),
            block: block(id),
            to: *to,
            to_layer: None,
        },
        FxAction::ReplaceEffect { id, effect, name, state } => {
            let processor = PluginId::parse(&effect.0).map_err(|_| MappingError::NotAnEffectId { text: effect.0.clone() })?;
            ChainAction::ReplaceBlock {
                layer: layer(),
                block: block(id),
                kind: BlockKind::from_processor(&processor, String::new()),
                name: name.clone(),
                state: state.clone(),
            }
        }
        FxAction::RenameEffect { id, name } => ChainAction::RenameBlock {
            layer: layer(),
            block: block(id),
            name: name.clone(),
        },
        FxAction::SetEffectEnabled { id, enabled } => ChainAction::BypassBlock {
            layer: layer(),
            block: block(id),
            bypass: !enabled,
        },
        FxAction::SetEffectOffline { id, offline } => ChainAction::SetBlockUnloaded {
            layer: layer(),
            block: block(id),
            unloaded: *offline,
        },
        FxAction::SetEffectWet { id, wet } => ChainAction::SetBlockWet {
            layer: layer(),
            block: block(id),
            wet: *wet,
        },
        FxAction::SetParameter { id, index, value } => ChainAction::SetBlockParameter {
            layer: layer(),
            block: block(id),
            parameter: index.to_string(),
            value: *value,
        },
        FxAction::RemoveParameter { id, index } => ChainAction::ResetBlockParameter {
            layer: layer(),
            block: block(id),
            parameter: index.to_string(),
        },
        FxAction::SetEffectState { id, state } => ChainAction::SetBlockState {
            layer: layer(),
            block: block(id),
            state: state.clone(),
        },
    })
}

/// A project's slot lists as its chains: each owner's slots a flat chain
/// named for its owner (`effect_chains::new_chain`'s name).
///
/// # Errors
///
/// [`MappingError::NotAnEffectId`] for a slot whose effect id isn't `format:id`.
pub fn chains_of(fx: &FxChains) -> Result<EffectChains, MappingError> {
    let chains = fx
        .chains()
        .iter()
        .map(|owned| {
            Ok(OwnedChain {
                owner: owned.chain,
                chain: chain_of(&crate::owner_name(owned.chain), &owned.slots)?,
            })
        })
        .collect::<Result<Vec<_>, MappingError>>()?;
    Ok(EffectChains::from_parts(chains, |_| true))
}

/// A project's chains as slot lists, when every chain is flat, against
/// the tracks and items there are.
///
/// # Errors
///
/// [`MappingError`]: a chain with more than a slot list holds.
pub fn fx_chains_of(chains: &EffectChains, tracks: &track::Tracks, items: &item::Items) -> Result<FxChains, MappingError> {
    let slots = chains
        .chains()
        .iter()
        .map(|owned| {
            Ok(ChainSlots {
                chain: owned.owner,
                slots: slots_of(&owned.chain)?,
            })
        })
        .collect::<Result<Vec<_>, MappingError>>()?;
    Ok(FxChains::from_parts(slots, tracks, items))
}

/// The `effect-chains` action an `fx-chain` action is, on the owner of the
/// slot it names (`fx`'s), or its own chain for an add.
///
/// # Errors
///
/// As [`chain_action`]; and [`MappingError::NotASlotId`] for a slot `fx`
/// doesn't have (its owner unknown).
pub fn effects_action(fx: &FxChains, action: &FxAction) -> Result<EffectsAction, MappingError> {
    let owner = match action {
        FxAction::AddEffect { chain, .. } => *chain,
        FxAction::RemoveEffect { id }
        | FxAction::MoveEffect { id, .. }
        | FxAction::ReplaceEffect { id, .. }
        | FxAction::RenameEffect { id, .. }
        | FxAction::SetEffectEnabled { id, .. }
        | FxAction::SetEffectOffline { id, .. }
        | FxAction::SetEffectWet { id, .. }
        | FxAction::SetParameter { id, .. }
        | FxAction::RemoveParameter { id, .. }
        | FxAction::SetEffectState { id, .. } => fx.slot(*id).map(|(owner, _)| owner).ok_or(MappingError::NotASlotId { block: id.0.to_string() })?,
    };
    Ok(EffectsAction {
        owner,
        action: chain_action(action)?,
    })
}

/// An owner's chain as slots when the slots hold all of it: reading them
/// back with [`chain_of`] gives the same chain (its name the owner's, a
/// plug-in's own name left blank, nothing a slot can't hold). What a text
/// writes as `effects` lines; any other chain is written whole.
#[must_use]
pub fn exact_slots(owner: crate::Owner, chain: &Chain) -> Option<Vec<Slot>> {
    let slots = slots_of(chain).ok()?;
    (chain_of(&crate::owner_name(owner), &slots).ok()? == *chain).then_some(slots)
}

/// The flat chains as slot lists (a chain with more than one plain layer
/// holds is left out), against the tracks and items there are: what reads
/// slots while the rest of the engine moves to chains.
#[must_use]
pub fn flat_view(chains: &EffectChains, tracks: &track::Tracks, items: &item::Items) -> FxChains {
    let flat = chains.chains().iter().filter_map(|owned| {
        Some(ChainSlots {
            chain: owned.owner,
            slots: slots_of(&owned.chain).ok()?,
        })
    });
    FxChains::from_parts(flat.collect::<Vec<_>>(), tracks, items)
}

/// What an `fx-chain` action is on the chains: an edit of one owner's
/// chain, or a move into another owner's.
#[derive(Debug, Clone, PartialEq)]
#[allow(clippy::large_enum_variant, reason = "made one at a time and taken apart at once; a box would only add an allocation")]
pub enum Mapped {
    Edit(EffectsAction),
    Move(EffectsMove),
}

/// The change an `fx-chain` action is on the chains, every one of them
/// (a move into another chain included).
///
/// # Errors
///
/// As [`effects_action`].
pub fn effects_change(fx: &FxChains, action: &FxAction) -> Result<Mapped, MappingError> {
    match action {
        FxAction::MoveEffect { id, to, chain: Some(owner) } => {
            fx.slot(*id).ok_or(MappingError::NotASlotId { block: id.0.to_string() })?;
            Ok(Mapped::Move(EffectsMove::MoveBlockToChain {
                block: id.0.to_string(),
                owner: *owner,
                layer: None,
                at: Some(*to),
            }))
        }
        _ => effects_action(fx, action).map(Mapped::Edit),
    }
}

