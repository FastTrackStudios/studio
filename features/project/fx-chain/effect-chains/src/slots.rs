//! The old-data edge: a slot list ([`crate::old`]) and a `signal` chain,
//! both ways, as pure functions. What reads a document, a `.session` file,
//! a template or an `.rpp` written with slots comes through here; so does a
//! slot action in a saved history, replayed as the chain action it is.
//!
//! A flat serial chain is a signal chain with one layer ([`signal::MAIN`]):
//!
//! | `old::Slot` | `signal::Block` |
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
//! [`chain_of`] is total over what a slot list kept (every effect id it
//! accepts parses as a `PluginId`, or the slot is refused by name);
//! [`slots_of`] refuses what a slot can't hold ([`MappingError`]): more
//! than one layer, modules, macros, routing, phases, keys, assets,
//! fallbacks, analyses, an algorithm, named (plain) values, a block id
//! that isn't a slot's number. [`chain_action`] says which `signal` action
//! each slot action is.

use alloc::{
    string::{String, ToString},
    vec::Vec,
};

use crate::old::{ChainSlots, EffectId, FxAction, Slot};
use crate::{BlockId, EffectChains, EffectsAction, EffectsMove, OwnedChain, Owner, ParamValue};
use plugin_host::PluginId;
use signal::{Block, BlockKind, Chain, ChainAction, MAIN, Since};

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
    #[error("there's no block {block} in the project")]
    NoSuchBlock { block: String },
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
    // A slot is a saved form: a delay that leaves its times out is an old one.
    block.state_delay_times(Since::Before);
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
        (!block.texts.is_empty(), "words"),
        (block.requires.is_some(), "a platform requirement"),
        (block.fallback.is_some(), "a fallback"),
        (block.phase.is_some(), "a mix phase"),
        (block.module.is_some(), "a module"),
        (block.analysis.is_some(), "an analysis"),
        (!block.modulation.is_empty(), "modulation"),
    ];
    if let Some((_, what)) = more.into_iter().find(|(has, _)| *has) {
        return Err(MappingError::NotFlat { what });
    }
    // Written stating its times, as a block is.
    let mut block = block.clone();
    block.state_delay_times(Since::Now);
    let mut params = Vec::with_capacity(block.params.len());
    for (key, value) in &block.params {
        let index = key
            .parse::<u32>()
            .ok()
            .filter(|n| n.to_string() == *key)
            .ok_or_else(|| MappingError::NamedValue {
                block: block.id.clone(),
                key: key.clone(),
            })?;
        params.push(ParamValue { index, value: *value });
    }
    params.sort_by_key(|p| p.index);
    Ok(Slot {
        id: BlockId(id),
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
        return Err(MappingError::NotFlat {
            what: "more or fewer than one layer",
        });
    };
    let more = [
        (!chain.macros.is_empty(), "macros"),
        (chain.bypass, "the whole chain bypassed"),
        (layer.to.is_some() || !layer.sends.is_empty(), "routing"),
        (layer.trigger.is_some() || !layer.midi_hits.is_empty(), "hit detection"),
        (!layer.notes.is_all(), "a layer of only some notes"),
        (!layer.modules.is_empty(), "modules"),
        (!layer.trims.is_empty() || !layer.bypass_phases.is_empty(), "mix phases"),
        (layer.gain_db != 0.0 || layer.mute, "a layer gain or mute"),
    ];
    if let Some((_, what)) = more.into_iter().find(|(has, _)| *has) {
        return Err(MappingError::NotFlat { what });
    }
    layer.blocks.iter().map(slot_of).collect()
}

/// The `signal` action a slot action is, on the chain of the slot
/// it names (its one layer, [`MAIN`]).
///
/// # Errors
///
/// [`MappingError::AcrossChains`] for a move into another chain (a remove
/// from one and an add to the other), and [`MappingError::NotAnEffectId`]
/// for an effect id that isn't `format:id`.
pub fn chain_action(action: &FxAction) -> Result<ChainAction, MappingError> {
    let layer = || String::from(MAIN);
    let block = |id: &BlockId| id.0.to_string();
    Ok(match action {
        FxAction::AddEffect { slot, at, .. } => ChainAction::AddBlock {
            layer: layer(),
            block: block_of(slot)?,
            at: *at,
        },
        FxAction::RemoveEffect { id } => ChainAction::RemoveBlock {
            layer: layer(),
            block: block(id),
        },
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
/// named for its owner (`effect_chains::new_chain`'s name). A slot whose
/// effect id isn't `format:id` is left out; an owner `there` says isn't
/// there, and its slots, go.
#[must_use]
pub fn chains_of(fx: &[ChainSlots], there: impl Fn(Owner) -> bool) -> EffectChains {
    let owned = fx.iter().map(|owned| OwnedChain {
        owner: owned.chain,
        chain: Chain::serial(
            crate::owner_name(owned.chain),
            owned.slots.iter().filter_map(|slot| block_of(slot).ok()).collect(),
        ),
    });
    EffectChains::from_parts(owned.collect::<Vec<_>>(), there)
}

/// The owner of the block an action names: an add's own chain, else the
/// chain that holds the block now.
fn owner_of(chains: &EffectChains, action: &FxAction) -> Result<Owner, MappingError> {
    match action {
        FxAction::AddEffect { chain, .. } => Ok(*chain),
        FxAction::RemoveEffect { id }
        | FxAction::MoveEffect { id, .. }
        | FxAction::ReplaceEffect { id, .. }
        | FxAction::RenameEffect { id, .. }
        | FxAction::SetEffectEnabled { id, .. }
        | FxAction::SetEffectOffline { id, .. }
        | FxAction::SetEffectWet { id, .. }
        | FxAction::SetParameter { id, .. }
        | FxAction::RemoveParameter { id, .. }
        | FxAction::SetEffectState { id, .. } => chains
            .block(id.0)
            .map(|(owner, ..)| owner)
            .ok_or(MappingError::NoSuchBlock { block: id.0.to_string() }),
    }
}

/// The `effect-chains` action a slot action is, on the owner of the block
/// it names in `chains`, or its own chain for an add.
///
/// # Errors
///
/// As [`chain_action`]; and [`MappingError::NoSuchBlock`] for a block no
/// chain holds.
pub fn effects_action(chains: &EffectChains, action: &FxAction) -> Result<EffectsAction, MappingError> {
    Ok(EffectsAction {
        owner: owner_of(chains, action)?,
        action: chain_action(action)?,
    })
}

/// An owner's chain as slots when the slots hold all of it: reading them
/// back with [`chain_of`] gives the same chain (its name the owner's, a
/// plug-in's own name left blank, nothing a slot can't hold). What a text
/// writes as `effects` lines; any other chain is written whole.
#[must_use]
pub fn exact_slots(owner: Owner, chain: &Chain) -> Option<Vec<Slot>> {
    let slots = slots_of(chain).ok()?;
    (chain_of(&crate::owner_name(owner), &slots).ok()? == *chain).then_some(slots)
}

/// The flat chains seen as slot lists: derived from the chains whenever
/// it's asked for, never kept. For what compares or edits a chain slot by
/// slot (a `.session` text's `effects` lines).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FlatView {
    chains: Vec<ChainSlots>,
}

impl FlatView {
    /// Every flat chain's slots, in owner order.
    #[must_use]
    pub fn chains(&self) -> &[ChainSlots] {
        &self.chains
    }

    /// `owner`'s slots: none when its chain isn't flat or there's none.
    #[must_use]
    pub fn slots(&self, owner: Owner) -> &[Slot] {
        self.chains
            .iter()
            .find(|chains| chains.chain == owner)
            .map_or(&[], |chains| &chains.slots)
    }

    /// The slot numbered `id`, with its owner.
    #[must_use]
    pub fn slot(&self, id: BlockId) -> Option<(Owner, &Slot)> {
        self.chains
            .iter()
            .find_map(|chains| chains.slots.iter().find(|slot| slot.id == id).map(|slot| (chains.chain, slot)))
    }
}

/// The flat chains as slot lists (a chain with more than one plain layer
/// holds is left out).
#[must_use]
pub fn flat_view(chains: &EffectChains) -> FlatView {
    FlatView {
        chains: chains
            .chains()
            .iter()
            .filter_map(|owned| {
                Some(ChainSlots {
                    chain: owned.owner,
                    slots: slots_of(&owned.chain).ok()?,
                })
            })
            .collect(),
    }
}

/// What a slot action is on the chains: an edit of one owner's chain, or a
/// move into another owner's.
#[derive(Debug, Clone, PartialEq)]
#[allow(
    clippy::large_enum_variant,
    reason = "made one at a time and taken apart at once; a box would only add an allocation"
)]
pub enum Mapped {
    Edit(EffectsAction),
    Move(EffectsMove),
}

/// The change a slot action is on `chains`, every one of them (a move into
/// another chain included).
///
/// # Errors
///
/// As [`effects_action`].
pub fn effects_change(chains: &EffectChains, action: &FxAction) -> Result<Mapped, MappingError> {
    match action {
        FxAction::MoveEffect {
            id,
            to,
            chain: Some(owner),
        } => {
            chains.block(id.0).ok_or(MappingError::NoSuchBlock { block: id.0.to_string() })?;
            Ok(Mapped::Move(EffectsMove::MoveBlockToChain {
                block: id.0.to_string(),
                owner: *owner,
                layer: None,
                at: Some(*to),
            }))
        }
        _ => effects_action(chains, action).map(Mapped::Edit),
    }
}
