//! Old rig presets as `signal`'s: the edge where `signal-proto`'s block
//! and module presets (and their snapshots) become [`signal::BlockPreset`]s
//! and [`signal::ModulePreset`]s, so a library saved before still loads.
//!
//! - A block [`Preset`] becomes one block preset per snapshot: the default
//!   snapshot under the preset's own id and name, each other snapshot under
//!   its id, named `"<preset> / <snapshot>"`.
//! - A value was stored normalized with the range it was read on
//!   ([`macro_modulation::BlockParameter`]); a `signal` block keeps the
//!   plain value, so each is turned through its own range.
//! - What the old block was ([`crate::block_kind::BlockKind`]) becomes
//!   the processor it names: `Native` the Signal block of its type (an
//!   `eq` type is `fts:eq`, a `compressor` `fts:comp`), `Nam` the `nam`
//!   block and its model, `ImpulseResponse` the `cab` block and its IR,
//!   `Sample` the `sample` block and its spec, `HostedPlugin` the plug-in.
//!   A REAPER chain document and a caller-defined kind are no one block:
//!   [`Unconvertible`].
//! - A [`ModulePreset`]'s blocks are taken from the block library when they
//!   name a preset (its default or one snapshot), or as stored when inline;
//!   their overrides applied. A module with parallel lanes isn't a run of
//!   one layer's blocks: [`Unconvertible::Parallel`].

use signal::{AssetRef, BlockKind as Kind, PluginFormat, PluginRef};

use crate::block::BlockType;
use crate::block_kind::BlockKind;
use crate::model::{Block, ModuleBlock, ModuleBlockSource, ModulePreset, Preset};
use crate::{PresetId, SnapshotId};

/// Why an old preset has no `signal` form.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Unconvertible {
    #[error("a {kind} block is not one processor")]
    NotOneProcessor { kind: &'static str },
    #[error("{format:?} is not a plug-in format")]
    UnknownFormat { format: String },
    #[error("module {module} runs blocks in parallel")]
    Parallel { module: String },
    #[error("block {block} names preset {preset}, which isn't in the library")]
    MissingPreset { block: String, preset: String },
}

/// The Signal block a native block of `block_type` is.
#[must_use]
pub fn native_block(block_type: BlockType) -> &'static str {
    match block_type {
        BlockType::Compressor | BlockType::Limiter => "comp",
        BlockType::Saturator | BlockType::Drive | BlockType::Boost => "drive",
        BlockType::Cabinet => "cab",
        BlockType::Sampler => "sample",
        BlockType::Volume | BlockType::Input => "gain",
        other => other.as_str(),
    }
}

/// An old block of `block_type`, as `signal`'s block `id`.
///
/// # Errors
///
/// [`Unconvertible`] for a kind that isn't one processor, or a plug-in
/// format `signal` doesn't name.
pub fn block(old: &Block, block_type: BlockType, id: &str, name: &str) -> Result<signal::Block, Unconvertible> {
    let (kind, asset, state) = match &old.kind {
        BlockKind::Native => (Kind::Signal(native_block(block_type).into()), None, None),
        BlockKind::Nam { model } => (Kind::Signal("nam".into()), Some(AssetRef::path(&model.model_path)), None),
        BlockKind::ImpulseResponse { ir } => (Kind::Signal("cab".into()), Some(AssetRef::path(&ir.path)), None),
        BlockKind::Sample { sample } => (Kind::Signal("sample".into()), Some(AssetRef::path(&sample.spec_path)), None),
        BlockKind::HostedPlugin { plugin } => {
            let format = match plugin.format.to_ascii_lowercase().as_str() {
                "clap" => PluginFormat::Clap,
                "vst3" => PluginFormat::Vst3,
                "vst" | "vst2" => PluginFormat::Vst,
                "lv2" => PluginFormat::Lv2,
                "au" | "auv3" => PluginFormat::Auv3,
                _ => {
                    return Err(Unconvertible::UnknownFormat {
                        format: plugin.format.clone(),
                    });
                }
            };
            let reference = PluginRef {
                format,
                id: plugin.path.clone(),
                name: name.into(),
                version: None,
            };
            (Kind::Plugin(reference), None, plugin.state_b64.clone())
        }
        BlockKind::HostChain { .. } | BlockKind::Custom { .. } => return Err(Unconvertible::NotOneProcessor { kind: old.kind.tag() }),
    };
    let mut block = signal::Block::new(id, kind);
    block.asset = asset;
    block.state = state;
    for parameter in old.parameters() {
        block.params.insert(parameter.id().into(), f64::from(parameter.real()));
    }
    // The rig library is from before a delay opened synced.
    block.state_delay_times(signal::Since::Before);
    Ok(block)
}

/// A block preset and its snapshots, as `signal`'s block presets.
///
/// # Errors
///
/// [`Unconvertible`], as [`block`].
pub fn block_presets(old: &Preset) -> Result<Vec<signal::BlockPreset>, Unconvertible> {
    let default = old.default_snapshot();
    let mut presets = Vec::with_capacity(old.snapshots().len().max(1));
    presets.push(signal::BlockPreset {
        id: signal::PresetId::new(old.id().as_str()),
        name: old.name().into(),
        block: block(&default.block(), old.block_type(), old.block_type().as_str(), old.name())?,
    });
    for snapshot in old.snapshots().iter().filter(|s| s.id() != default.id()) {
        presets.push(signal::BlockPreset {
            id: signal::PresetId::new(snapshot.id().as_str()),
            name: format!("{} / {}", old.name(), snapshot.name()),
            block: block(&snapshot.block(), old.block_type(), old.block_type().as_str(), old.name())?,
        });
    }
    Ok(presets)
}

/// A module preset and its snapshots, as `signal`'s module presets, its
/// blocks found among `library`'s block presets.
///
/// # Errors
///
/// [`Unconvertible`]: a parallel module, a block preset not in `library`,
/// or a block as [`block`] refuses it.
pub fn module_presets(old: &ModulePreset, library: &[Preset]) -> Result<Vec<signal::ModulePreset>, Unconvertible> {
    let default = old.default_snapshot();
    let mut presets = Vec::with_capacity(old.snapshots().len().max(1));
    let snapshots = core::iter::once((default.clone(), old.id().as_str().to_owned(), old.name().to_owned())).chain(
        old.snapshots()
            .iter()
            .filter(|s| s.id() != default.id())
            .map(|s| (s.clone(), s.id().as_str().to_owned(), format!("{} / {}", old.name(), s.name()))),
    );
    for (snapshot, id, name) in snapshots {
        let chain = snapshot.module().chain();
        if !chain.is_serial() {
            return Err(Unconvertible::Parallel { module: name });
        }
        let module_id = old.module_type().as_str().to_owned();
        let mut blocks = Vec::new();
        for module_block in chain.blocks() {
            let mut converted = module_block_of(module_block, library)?;
            converted.module = Some(module_id.clone());
            blocks.push(converted);
        }
        presets.push(signal::ModulePreset {
            id: signal::PresetId::new(id),
            name: name.clone(),
            module: signal::Module {
                id: module_id,
                name: old.name().into(),
                bypass: false,
            },
            blocks,
        });
    }
    Ok(presets)
}

fn module_block_of(module_block: &ModuleBlock, library: &[Preset]) -> Result<signal::Block, Unconvertible> {
    let missing = |preset: &PresetId| Unconvertible::MissingPreset {
        block: module_block.id().into(),
        preset: preset.as_str().into(),
    };
    let find = |preset: &PresetId| library.iter().find(|p| p.id() == preset).ok_or_else(|| missing(preset));
    let found: Block = match module_block.source() {
        ModuleBlockSource::Inline { block } => block.clone(),
        ModuleBlockSource::PresetDefault { preset_id, .. } => find(preset_id)?.default_snapshot().block(),
        ModuleBlockSource::PresetSnapshot {
            preset_id, snapshot_id, ..
        } => snapshot_of(find(preset_id)?, snapshot_id).ok_or_else(|| missing(preset_id))?,
    };
    let mut converted = block(&found, module_block.block_type(), module_block.id(), module_block.label())?;
    converted.name = module_block.label().into();
    for over in module_block.overrides() {
        let range = found
            .parameters()
            .iter()
            .find(|p| p.id() == over.parameter_id())
            .map(|p| *p.range());
        let plain = range.map_or(over.value().get(), |range| range.denormalize(over.value().get()));
        converted.params.insert(over.parameter_id().into(), f64::from(plain));
    }
    Ok(converted)
}

fn snapshot_of(preset: &Preset, snapshot: &SnapshotId) -> Option<Block> {
    preset.snapshot(snapshot).map(|s| s.block())
}
