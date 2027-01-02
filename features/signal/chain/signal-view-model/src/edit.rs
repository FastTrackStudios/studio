//! Every gesture on the chain editor, as the edit it sends: an
//! `effects.*` action on one owner's chain, or a `presets.*` one. Pure:
//! what a gesture means, worked out from the chains as they are.

use effect_chains::{EffectsAction, Owner};
use parameters::{Normalized, ParameterId};
use plugin_host::PluginId;
use signal::{Block, BlockKind, ChainAction, Layer, MacroMode, MacroTarget, PresetAction, PresetId};

use crate::{Processor, SignalEdit};

fn effects(owner: Owner, action: ChainAction) -> SignalEdit {
    SignalEdit::Effects(EffectsAction { owner, action })
}

/// The presets' name for an owner.
pub fn preset_owner(owner: Owner) -> signal::Owner {
    match owner {
        Owner::Track(track) => signal::Owner::Track(track.0),
        Owner::Input(track) => signal::Owner::Input(track.0),
        Owner::Item(item) => signal::Owner::Item(item.0),
        Owner::Master => signal::Owner::Master,
        Owner::Monitoring => signal::Owner::Monitoring,
        Owner::Mastering => signal::Owner::Mastering,
    }
}

/// A new block of `processor` in `layer` at place `at` (the end when
/// none), its id `id`: the next free one in the project.
pub fn add_block(id: String, owner: Owner, layer: &str, processor: &Processor, at: Option<u32>) -> Option<SignalEdit> {
    let plugin = PluginId::parse(&processor.id).ok()?;
    let block = Block::new(id, BlockKind::from_processor(&plugin, processor.name.clone()));
    Some(effects(
        owner,
        ChainAction::AddBlock {
            layer: layer.into(),
            block,
            at,
        },
    ))
}

pub fn remove_block(owner: Owner, layer: &str, block: &str) -> SignalEdit {
    effects(
        owner,
        ChainAction::RemoveBlock {
            layer: layer.into(),
            block: block.into(),
        },
    )
}

/// A block dragged to place `to` of `to_layer` (its own, or another).
pub fn move_block(owner: Owner, layer: &str, block: &str, to_layer: &str, to: u32) -> SignalEdit {
    let to_layer = (to_layer != layer).then(|| to_layer.to_owned());
    effects(
        owner,
        ChainAction::MoveBlock {
            layer: layer.into(),
            block: block.into(),
            to,
            to_layer,
        },
    )
}

/// Another processor in a block's place.
pub fn replace_block(owner: Owner, layer: &str, block: &str, processor: &Processor) -> Option<SignalEdit> {
    let id = PluginId::parse(&processor.id).ok()?;
    Some(effects(
        owner,
        ChainAction::ReplaceBlock {
            layer: layer.into(),
            block: block.into(),
            kind: BlockKind::from_processor(&id, processor.name.clone()),
            name: String::new(),
            state: None,
        },
    ))
}

/// A hosted plug-in's block pressed "Edit": its editor window opened (a
/// sandboxed plug-in's, by its own process). `None` for a built-in
/// processor, which is edited by its face, or a block with no slot number.
pub fn open_editor(block: &crate::BlockView) -> Option<SignalEdit> {
    let hosted = PluginId::parse(&block.processor).is_ok_and(|id| id.format != plugin_host::Format::BuiltIn);
    let slot = block.id.parse::<u64>().ok().filter(|_| hosted)?;
    Some(SignalEdit::Plugin(plugin_host::PluginQuery::OpenEditor { slot }))
}

pub fn bypass_block(owner: Owner, layer: &str, block: &str, bypass: bool) -> SignalEdit {
    effects(
        owner,
        ChainAction::BypassBlock {
            layer: layer.into(),
            block: block.into(),
            bypass,
        },
    )
}

pub fn set_wet(owner: Owner, layer: &str, block: &str, wet: f64) -> SignalEdit {
    effects(
        owner,
        ChainAction::SetBlockWet {
            layer: layer.into(),
            block: block.into(),
            wet,
        },
    )
}

/// The block's file (a capture, an impulse response) at `path`, or none.
pub fn set_asset(owner: Owner, layer: &str, block: &str, path: Option<String>) -> SignalEdit {
    effects(
        owner,
        ChainAction::SetBlockAsset {
            layer: layer.into(),
            block: block.into(),
            asset: path.map(signal::AssetRef::path),
        },
    )
}

/// What the block keeps in words under `key` (a band's name), or nothing.
pub fn set_text(owner: Owner, layer: &str, block: &str, key: String, text: Option<String>) -> SignalEdit {
    effects(
        owner,
        ChainAction::SetBlockText {
            layer: layer.into(),
            block: block.into(),
            key,
            text,
        },
    )
}

/// The block's state (an amp simulator's files, as JSON).
pub fn set_state(owner: Owner, layer: &str, block: &str, state: Option<String>) -> SignalEdit {
    effects(
        owner,
        ChainAction::SetBlockState {
            layer: layer.into(),
            block: block.into(),
            state,
        },
    )
}

/// The block shown through face package `face`, or its Pro (`None`).
pub fn set_face(owner: Owner, layer: &str, block: &str, face: Option<String>) -> SignalEdit {
    effects(
        owner,
        ChainAction::SetBlockFace {
            layer: layer.into(),
            block: block.into(),
            face,
        },
    )
}

/// A face's control moved: parameter `parameter` (by its `parameters` id)
/// to plain `value`.
pub fn set_parameter(owner: Owner, layer: &str, block: &str, parameter: &ParameterId, value: f64) -> SignalEdit {
    effects(
        owner,
        ChainAction::SetBlockParameter {
            layer: layer.into(),
            block: block.into(),
            parameter: signal::parameter_key(parameter),
            value,
        },
    )
}

/// Commit a grouped gesture or a preset and its project-local editor state.
pub fn panel(owner: Owner, layer: &str, block: &str, changes: Vec<(ParameterId, f64)>, editor: Option<String>) -> SignalEdit {
    effects(
        owner,
        ChainAction::EditBlock {
            layer: layer.into(),
            block: block.into(),
            editor,
            changes: changes.into_iter().map(|(id, value)| (signal::parameter_key(&id), value)).collect(),
        },
    )
}

/// A new empty layer `name`, after the others.
pub fn add_layer(owner: Owner, name: &str) -> SignalEdit {
    let layer = Layer {
        name: name.into(),
        ..Layer::default()
    };
    effects(owner, ChainAction::AddLayer { layer, at: None })
}

pub fn remove_layer(owner: Owner, layer: &str) -> SignalEdit {
    effects(owner, ChainAction::RemoveLayer { layer: layer.into() })
}

/// Show `layer` in `form` (its id), or the view's choice.
pub fn set_layer_form(owner: Owner, layer: &str, form: Option<face_form::FormFactor>) -> SignalEdit {
    effects(
        owner,
        ChainAction::SetLayerForm {
            layer: layer.into(),
            form: form.map(|form| form.id().to_owned()),
        },
    )
}

/// The blocks `blocks` of `layer` grouped as module `module`, named `name`.
pub fn add_module(owner: Owner, layer: &str, module: &str, name: &str, blocks: &[&str]) -> SignalEdit {
    effects(
        owner,
        ChainAction::CreateModule {
            layer: layer.into(),
            module: module.into(),
            name: name.into(),
            blocks: blocks.iter().map(|block| (*block).to_owned()).collect(),
        },
    )
}

pub fn remove_module(owner: Owner, layer: &str, module: &str) -> SignalEdit {
    effects(
        owner,
        ChainAction::UngroupModule {
            layer: layer.into(),
            module: module.into(),
        },
    )
}

pub fn add_macro(owner: Owner, name: &str) -> SignalEdit {
    effects(owner, ChainAction::AddMacro { name: name.into() })
}

/// Macro `name` sets `parameter` of a block across its whole range (from
/// `min` at 0 to `max` at 1).
pub fn assign_macro(owner: Owner, name: &str, layer: &str, block: &str, parameter: &ParameterId, (min, max): (f64, f64)) -> SignalEdit {
    let target = MacroTarget {
        lane: layer.into(),
        block: block.into(),
        param: signal::parameter_key(parameter),
        mode: MacroMode::Set,
        min: min as f32,
        max: max as f32,
        ..MacroTarget::default()
    };
    effects(owner, ChainAction::AssignMacro { name: name.into(), target })
}

pub fn set_macro(owner: Owner, name: &str, value: f64) -> SignalEdit {
    effects(
        owner,
        ChainAction::SetMacro {
            name: name.into(),
            value: Normalized::new(value),
        },
    )
}

/// Where a preset is saved from or loaded into.
#[derive(Debug, Clone, PartialEq)]
pub enum PresetLevel {
    Block { layer: String, block: String },
    Module { layer: String, module: String },
    Layer { layer: String },
    Chain,
}

/// Save what `level` names as preset `id` called `name`.
pub fn save_preset(owner: Owner, level: PresetLevel, id: &str, name: &str) -> SignalEdit {
    let (id, name, owner) = (PresetId(id.into()), name.to_owned(), preset_owner(owner));
    SignalEdit::Presets(match level {
        PresetLevel::Block { layer, block } => PresetAction::SaveBlockPreset {
            id,
            name,
            owner,
            layer,
            block,
        },
        PresetLevel::Module { layer, module } => PresetAction::SaveModulePreset {
            id,
            name,
            owner,
            layer,
            module,
        },
        PresetLevel::Layer { layer } => PresetAction::SaveLayerPreset { id, name, owner, layer },
        PresetLevel::Chain => PresetAction::SaveChainPreset { id, name, owner },
    })
}

/// Load preset `id` into what `level` names (a module preset as a new
/// module at the end of its layer).
pub fn load_preset(owner: Owner, level: PresetLevel, id: &str) -> SignalEdit {
    let (id, owner) = (PresetId(id.into()), preset_owner(owner));
    SignalEdit::Presets(match level {
        PresetLevel::Block { layer, block } => PresetAction::LoadBlockPreset { id, owner, layer, block },
        PresetLevel::Module { layer, module } => PresetAction::LoadModulePreset {
            id,
            owner,
            layer,
            module,
            at: None,
        },
        PresetLevel::Layer { layer } => PresetAction::LoadLayerPreset { id, owner, layer },
        PresetLevel::Chain => PresetAction::LoadChainPreset { id, owner },
    })
}

/// Block `now` made to sound as `then`, an earlier or another setting of
/// the same effect (the other side of an A/B), as one step: its state, its
/// values, its words, its face, its file and its algorithm, how much of it is heard. `None` when it already does.
pub fn restore(owner: Owner, layer: &str, now: &Block, then: &Block) -> Option<SignalEdit> {
    let action = |action: ChainAction| EffectsAction { owner, action };
    let (layer, block) = (|| layer.to_owned(), || now.id.clone());
    let mut actions = Vec::new();
    // A state loaded lets go of every value set over the old one, so it's
    // first, and every value follows it.
    let reloaded = now.state != then.state;
    if reloaded {
        actions.push(action(ChainAction::SetBlockState {
            layer: layer(),
            block: block(),
            state: then.state.clone(),
        }));
    }
    let changes: Vec<(String, f64)> = then
        .params
        .iter()
        .filter(|(id, value)| reloaded || now.params.get(*id) != Some(value))
        .map(|(id, value)| (id.clone(), *value))
        .collect();
    if !changes.is_empty() {
        actions.push(action(ChainAction::EditBlock {
            layer: layer(),
            block: block(),
            changes,
            editor: None,
        }));
    }
    if !reloaded {
        let gone = now.params.keys().filter(|id| !then.params.contains_key(*id));
        actions.extend(gone.map(|id| {
            action(ChainAction::ResetBlockParameter {
                layer: layer(),
                block: block(),
                parameter: id.clone(),
            })
        }));
    }
    let words = then.texts.iter().map(|(key, text)| (key, Some(text)));
    let gone = now.texts.keys().filter(|key| !then.texts.contains_key(*key)).map(|key| (key, None));
    let changed = words.chain(gone).filter(|(key, text)| now.texts.get(*key) != *text);
    actions.extend(changed.map(|(key, text)| {
        action(ChainAction::SetBlockText {
            layer: layer(),
            block: block(),
            key: key.clone(),
            text: text.cloned(),
        })
    }));
    if now.face != then.face {
        actions.push(action(ChainAction::SetBlockFace {
            layer: layer(),
            block: block(),
            face: then.face.clone(),
        }));
    }
    if now.algorithm != then.algorithm {
        actions.push(action(ChainAction::SetBlockAlgorithm {
            layer: layer(),
            block: block(),
            algorithm: then.algorithm.clone(),
        }));
    }
    if now.asset != then.asset {
        actions.push(action(ChainAction::SetBlockAsset {
            layer: layer(),
            block: block(),
            asset: then.asset.clone(),
        }));
    }
    if now.wet != then.wet {
        actions.push(action(ChainAction::SetBlockWet {
            layer: layer(),
            block: block(),
            wet: then.wet,
        }));
    }
    if now.modulation != then.modulation {
        // Taken away and put on again, as one route may lead to another.
        let gone = now
            .modulation
            .iter()
            .rev()
            .filter(|route| parameter_modulation::depth_of(&route.parameter).is_none());
        actions.extend(gone.map(|route| {
            action(ChainAction::RemoveModulation {
                layer: layer(),
                block: block(),
                id: route.id,
            })
        }));
        actions.extend(parameter_modulation::in_order(&then.modulation).map(|route| {
            action(ChainAction::SetModulation {
                layer: layer(),
                block: block(),
                route: route.clone(),
            })
        }));
    }
    (!actions.is_empty()).then_some(SignalEdit::Together(actions))
}
