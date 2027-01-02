//! Presets at each level: a block's, a module's, a layer's and a whole
//! chain's, kept in one library ([`Presets`]), saved from a chain and
//! loaded into one ([`PresetAction`], [`Presets::apply`]).
//!
//! | Level | Holds | Loading it |
//! |---|---|---|
//! | block | the processor and its settings: kind, name, algorithm, values, state, asset, wet, where it runs and its fallback | into a block: its id, place, phase, module, key and bypass stay |
//! | module | the module (name, bypass) and its blocks in order | as a new module of a layer, its blocks' ids made `<module>.<id>` |
//! | layer | its blocks, modules, phase make-ups and switched-off phases | into a layer: its name, routing, sends, trigger, gain and mute stay |
//! | chain | the whole chain | in place of the chain |
//!
//! Old Studio's rig presets (`signal-proto`'s `Preset`/`Snapshot`,
//! `ModulePreset`/`ModuleSnapshot`, `LayerSnapshot`) are read by
//! `signal-model` and turned into these at that edge.

use alloc::string::{String, ToString};
use alloc::vec::Vec;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::action::{Level, SignalError, check_block, check_name};
use crate::block::Block;
use crate::chain::{Chain, Layer, Module};

/// Whose chain a preset is saved from or loaded into: an owner of a chain
/// in the project, by its numbers. The same JSON as the project's own
/// owner (`effect_chains::Owner`: `{"track": 1}`, `"master"`), which
/// depends on this crate, so it can't be named here; whoever holds a
/// project turns one into the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Owner {
    /// A track's effects, by the track's id.
    Track(u64),
    /// What a track records through.
    Input(u64),
    /// An item's own effects, by the item's id.
    Item(u64),
    Master,
    /// The monitoring chain.
    Monitoring,
    /// The mastering section, after the master's fader.
    Mastering,
}

/// A preset's id: unique across every level. Chosen by whoever saves it
/// (a UUID's text in old presets).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct PresetId(pub String);

impl PresetId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }
}

/// A block's settings, saved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BlockPreset {
    pub id: PresetId,
    pub name: String,
    pub block: Block,
}

/// A module and its blocks, saved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ModulePreset {
    pub id: PresetId,
    pub name: String,
    pub module: Module,
    pub blocks: Vec<Block>,
}

/// A layer's processing, saved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LayerPreset {
    pub id: PresetId,
    pub name: String,
    pub layer: Layer,
}

/// A whole chain, saved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChainPreset {
    pub id: PresetId,
    pub name: String,
    pub chain: Chain,
}

/// Every preset, by level, each in the order it was saved.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Presets {
    #[serde(default)]
    pub blocks: Vec<BlockPreset>,
    #[serde(default)]
    pub modules: Vec<ModulePreset>,
    #[serde(default)]
    pub layers: Vec<LayerPreset>,
    #[serde(default)]
    pub chains: Vec<ChainPreset>,
}

/// What anyone can do with presets. Saving reads the chain; loading
/// changes it. As JSON `{"action": "save_block_preset", "id": "…", …}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum PresetAction {
    /// Keep a block, with its settings, as a preset.
    SaveBlockPreset {
        id: PresetId,
        name: String,
        owner: Owner,
        layer: String,
        block: String,
    },
    /// Keep a module and its blocks as a preset.
    SaveModulePreset {
        id: PresetId,
        name: String,
        owner: Owner,
        layer: String,
        module: String,
    },
    /// Keep a layer, with its blocks and modules, as a preset.
    SaveLayerPreset {
        id: PresetId,
        name: String,
        owner: Owner,
        layer: String,
    },
    /// Keep an owner's whole chain as a preset.
    SaveChainPreset { id: PresetId, name: String, owner: Owner },
    /// A block preset into an existing block.
    LoadBlockPreset {
        id: PresetId,
        owner: Owner,
        layer: String,
        block: String,
    },
    /// A module preset as a new module `module` of `layer`, at place `at`
    /// among its blocks (the end when not given).
    LoadModulePreset {
        id: PresetId,
        owner: Owner,
        layer: String,
        module: String,
        #[serde(default)]
        at: Option<u32>,
    },
    /// A layer preset into an existing layer.
    LoadLayerPreset { id: PresetId, owner: Owner, layer: String },
    /// A chain preset in place of the chain.
    LoadChainPreset { id: PresetId, owner: Owner },
    /// Rename a preset.
    RenamePreset { id: PresetId, name: String },
    /// Take a preset out of the library.
    DeletePreset { id: PresetId },
}

impl PresetAction {
    /// Whose chain it saves from or loads into; none for a rename or a delete.
    #[must_use]
    pub fn owner(&self) -> Option<Owner> {
        match self {
            PresetAction::SaveBlockPreset { owner, .. }
            | PresetAction::SaveModulePreset { owner, .. }
            | PresetAction::SaveLayerPreset { owner, .. }
            | PresetAction::SaveChainPreset { owner, .. }
            | PresetAction::LoadBlockPreset { owner, .. }
            | PresetAction::LoadModulePreset { owner, .. }
            | PresetAction::LoadLayerPreset { owner, .. }
            | PresetAction::LoadChainPreset { owner, .. } => Some(*owner),
            PresetAction::RenamePreset { .. } | PresetAction::DeletePreset { .. } => None,
        }
    }

    /// Whether it changes the chain (a load) rather than the library.
    #[must_use]
    pub fn loads(&self) -> bool {
        matches!(
            self,
            PresetAction::LoadBlockPreset { .. }
                | PresetAction::LoadModulePreset { .. }
                | PresetAction::LoadLayerPreset { .. }
                | PresetAction::LoadChainPreset { .. }
        )
    }
}

/// The preset library as a store keeps it: the factory's presets (shipped,
/// read only) and the user's, and each action done to a chain and the
/// library. `signal-fake` keeps it in memory; `preset-library` in folders.
#[architect::service(fake)]
pub trait PresetLibrary {
    /// Every preset, the factory's and the user's.
    fn presets(&self) -> Presets;

    /// Do `action` against `chain` (the chain of the action's owner, or an
    /// empty one for a rename or a delete): a save keeps a preset of it, a
    /// load gives it back changed, a rename or a delete changes a user's
    /// preset (a factory preset is refused). The chain after.
    fn apply(&self, chain: Chain, action: PresetAction) -> Result<Chain, SignalError>;

    /// Whether `id` is one of the factory's.
    fn is_factory(&self, id: PresetId) -> bool;
}

impl PresetAction {
    /// Refused when it would rename or delete one of `factory`'s presets:
    /// a factory preset is kept as it was shipped.
    ///
    /// # Errors
    ///
    /// [`SignalError::FactoryPreset`].
    pub fn check_factory(&self, factory: &Presets) -> Result<(), SignalError> {
        match self {
            PresetAction::RenamePreset { id, .. } | PresetAction::DeletePreset { id } if factory.level(id).is_some() => {
                Err(SignalError::FactoryPreset { id: id.0.clone() })
            }
            _ => Ok(()),
        }
    }
}

impl Presets {
    /// These (the factory's) and `user`'s together, these first: the
    /// library a reader sees and an action is decided against.
    #[must_use]
    pub fn with(&self, user: &Presets) -> Presets {
        let mut all = self.clone();
        all.blocks.extend(user.blocks.iter().cloned());
        all.modules.extend(user.modules.iter().cloned());
        all.layers.extend(user.layers.iter().cloned());
        all.chains.extend(user.chains.iter().cloned());
        all
    }

    /// These without `factory`'s presets: the user's.
    #[must_use]
    pub fn without(&self, factory: &Presets) -> Presets {
        let theirs = |id: &PresetId| factory.level(id).is_some();
        Presets {
            blocks: self.blocks.iter().filter(|p| !theirs(&p.id)).cloned().collect(),
            modules: self.modules.iter().filter(|p| !theirs(&p.id)).cloned().collect(),
            layers: self.layers.iter().filter(|p| !theirs(&p.id)).cloned().collect(),
            chains: self.chains.iter().filter(|p| !theirs(&p.id)).cloned().collect(),
        }
    }

    /// Which level preset `id` is at, if it's here.
    #[must_use]
    pub fn level(&self, id: &PresetId) -> Option<Level> {
        if self.blocks.iter().any(|p| p.id == *id) {
            Some(Level::Block)
        } else if self.modules.iter().any(|p| p.id == *id) {
            Some(Level::Module)
        } else if self.layers.iter().any(|p| p.id == *id) {
            Some(Level::Layer)
        } else if self.chains.iter().any(|p| p.id == *id) {
            Some(Level::Chain)
        } else {
            None
        }
    }

    fn fresh(&self, id: &PresetId, name: &str) -> Result<(), SignalError> {
        check_name(name)?;
        if self.level(id).is_some() {
            return Err(SignalError::PresetExists { id: id.0.clone() });
        }
        Ok(())
    }

    fn wanted(&self, id: &PresetId, wanted: Level) -> Result<(), SignalError> {
        match self.level(id) {
            None => Err(SignalError::NoSuchPreset { id: id.0.clone() }),
            Some(holds) if holds != wanted => Err(SignalError::WrongLevel {
                id: id.0.clone(),
                holds,
                wanted,
            }),
            Some(_) => Ok(()),
        }
    }

    /// The presets and the chain after `action`, or why it's refused.
    ///
    /// # Errors
    ///
    /// [`SignalError`]: a preset or what it names isn't there, an id
    /// already taken, a preset of another level, a name that can't be one,
    /// a loaded module whose blocks' ids are already in the layer.
    pub fn apply(&self, chain: &Chain, action: &PresetAction) -> Result<(Presets, Chain), SignalError> {
        let mut presets = self.clone();
        let mut chain = chain.clone();
        match action {
            PresetAction::SaveBlockPreset {
                id, name, layer, block, ..
            } => {
                presets.fresh(id, name)?;
                let saved = chain
                    .layer(layer)
                    .ok_or_else(|| SignalError::NoSuchLayer { layer: layer.clone() })?
                    .block(block)
                    .ok_or_else(|| SignalError::NoSuchBlock {
                        layer: layer.clone(),
                        block: block.clone(),
                    })?;
                presets.blocks.push(BlockPreset {
                    id: id.clone(),
                    name: name.clone(),
                    block: saved.clone(),
                });
            }
            PresetAction::SaveModulePreset {
                id, name, layer, module, ..
            } => {
                presets.fresh(id, name)?;
                let from = chain
                    .layer(layer)
                    .ok_or_else(|| SignalError::NoSuchLayer { layer: layer.clone() })?;
                let saved = from.module(module).ok_or_else(|| SignalError::NoSuchModule {
                    layer: layer.clone(),
                    module: module.clone(),
                })?;
                presets.modules.push(ModulePreset {
                    id: id.clone(),
                    name: name.clone(),
                    module: saved.clone(),
                    blocks: from.module_blocks(module).cloned().collect(),
                });
            }
            PresetAction::SaveLayerPreset { id, name, layer, .. } => {
                presets.fresh(id, name)?;
                let saved = chain
                    .layer(layer)
                    .ok_or_else(|| SignalError::NoSuchLayer { layer: layer.clone() })?;
                presets.layers.push(LayerPreset {
                    id: id.clone(),
                    name: name.clone(),
                    layer: saved.clone(),
                });
            }
            PresetAction::SaveChainPreset { id, name, .. } => {
                presets.fresh(id, name)?;
                presets.chains.push(ChainPreset {
                    id: id.clone(),
                    name: name.clone(),
                    chain: chain.clone(),
                });
            }
            PresetAction::LoadBlockPreset { id, layer, block, .. } => {
                presets.wanted(id, Level::Block)?;
                let saved = &presets.blocks.iter().find(|p| p.id == *id).expect("its level was found").block;
                let target = chain.block_mut(layer, block)?;
                *target = Block {
                    id: target.id.clone(),
                    phase: target.phase,
                    module: target.module.clone(),
                    key: target.key.clone(),
                    bypass: target.bypass,
                    analysis: None,
                    // Its pins are its track's wiring, not the preset's.
                    pins: target.pins.clone(),
                    ..saved.clone()
                };
                chain.drop_targets(layer, Some(block));
            }
            PresetAction::LoadModulePreset { id, layer, module, at, .. } => {
                presets.wanted(id, Level::Module)?;
                check_name(module)?;
                let saved = presets.modules.iter().find(|p| p.id == *id).expect("its level was found");
                let target = chain.layer_mut(layer)?;
                if target.module(module).is_some() {
                    return Err(SignalError::ModuleExists {
                        layer: layer.clone(),
                        module: module.clone(),
                    });
                }
                let mut blocks = Vec::with_capacity(saved.blocks.len());
                for block in &saved.blocks {
                    let id = alloc::format!("{module}.{}", block.id);
                    if target.block(&id).is_some() {
                        return Err(SignalError::BlockExists {
                            layer: layer.clone(),
                            block: id,
                        });
                    }
                    blocks.push(Block {
                        id,
                        module: Some(module.clone()),
                        ..block.clone()
                    });
                }
                let at = match at {
                    Some(at) if *at as usize > target.blocks.len() => {
                        return Err(SignalError::OutOfRange {
                            to: *at,
                            count: target.blocks.len() as u32,
                        });
                    }
                    Some(at) => *at as usize,
                    None => target.blocks.len(),
                };
                target.blocks.splice(at..at, blocks);
                target.modules.push(Module {
                    id: module.clone(),
                    ..saved.module.clone()
                });
            }
            PresetAction::LoadLayerPreset { id, layer, .. } => {
                presets.wanted(id, Level::Layer)?;
                let saved = &presets.layers.iter().find(|p| p.id == *id).expect("its level was found").layer;
                let target = chain.layer_mut(layer)?;
                target.blocks.clone_from(&saved.blocks);
                target.modules.clone_from(&saved.modules);
                target.trims.clone_from(&saved.trims);
                target.bypass_phases.clone_from(&saved.bypass_phases);
                let kept: Vec<String> = target.blocks.iter().map(|b| b.id.clone()).collect();
                for m in &mut chain.macros {
                    m.targets.retain(|t| t.is_outside() || t.lane != *layer || kept.contains(&t.block));
                }
                chain.check()?;
            }
            PresetAction::LoadChainPreset { id, .. } => {
                presets.wanted(id, Level::Chain)?;
                let saved = &presets.chains.iter().find(|p| p.id == *id).expect("its level was found").chain;
                saved.check()?;
                chain = saved.clone();
            }
            PresetAction::RenamePreset { id, name } => {
                check_name(name)?;
                let renamed = presets
                    .blocks
                    .iter_mut()
                    .map(|p| (&p.id, &mut p.name))
                    .chain(presets.modules.iter_mut().map(|p| (&p.id, &mut p.name)))
                    .chain(presets.layers.iter_mut().map(|p| (&p.id, &mut p.name)))
                    .chain(presets.chains.iter_mut().map(|p| (&p.id, &mut p.name)))
                    .find(|(at, _)| *at == id)
                    .ok_or_else(|| SignalError::NoSuchPreset { id: id.0.clone() })?;
                *renamed.1 = name.clone();
            }
            PresetAction::DeletePreset { id } => match presets.level(id) {
                Some(Level::Block) => presets.blocks.retain(|p| p.id != *id),
                Some(Level::Module) => presets.modules.retain(|p| p.id != *id),
                Some(Level::Layer) => presets.layers.retain(|p| p.id != *id),
                Some(Level::Chain) => presets.chains.retain(|p| p.id != *id),
                None => return Err(SignalError::NoSuchPreset { id: id.0.clone() }),
            },
        }
        Ok((presets, chain))
    }

    /// Every preset's block, checked (what a library read from a file must
    /// pass before it's used).
    ///
    /// # Errors
    ///
    /// The first block or chain that breaks its rule.
    pub fn check(&self) -> Result<(), SignalError> {
        for p in &self.blocks {
            check_block(&p.block)?;
        }
        for p in &self.modules {
            check_name(&p.module.id)?;
            for b in &p.blocks {
                check_block(b)?;
            }
        }
        for p in &self.layers {
            check_name(&p.layer.name)?;
            for b in &p.layer.blocks {
                check_block(b)?;
            }
        }
        for p in &self.chains {
            p.chain.check()?;
        }
        Ok(())
    }
}

impl core::fmt::Display for PresetId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for PresetId {
    fn from(id: &str) -> Self {
        Self(id.to_string())
    }
}
