//! What anyone can do to a chain, and when it's refused: [`ChainAction`]
//! and [`Chain::apply`].
//!
//! Everything here is what old Studio sent a Signal instance through
//! `SIGNAL_RUN` (`SIGNAL_SET`, `SIGNAL_BLOCK_ADD`, `SIGNAL_BLOCK_REMOVE`,
//! `SIGNAL_BLOCK_MOVE`, `crates/studio-engine/daw/clap-ext/docs/signal-chain.md`
//! at `6985ad98f`), set through `SIGNAL_BLOCK_SET` and `SIGNAL_BYPASS`, or
//! landed by `SIGNAL_ANALYZE`; plus what a person composing a chain does
//! that those didn't name (modules, layers, macros, a track's effect
//! settings). Presets are [`crate::PresetAction`].

use alloc::boxed::Box;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use parameter_modulation::{Route, RouteError};
use parameters::Normalized;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::SEPARATOR;
use crate::block::{AssetRef, Block, BlockKind};
use crate::chain::{Chain, Layer, LayerSend, Module, Phase, PhaseTrim, Trigger};
use crate::delay_times::Since;
use crate::macros::{Macro, MacroSet, MacroTarget};
use crate::notes::Notes;
use crate::offline::{Analysis, Range};
use crate::preset::Owner;

/// Everything anyone can do to a chain. As JSON an action is
/// `{"action": "bypass_block", "layer": "Main", "block": "rescue.gate", "bypass": true}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
#[expect(
    clippy::large_enum_variant,
    reason = "an action is built once and sent; boxing a variant would change every caller"
)]
pub enum ChainAction {
    // ── Blocks ──
    /// Put a block in a layer at place `at` (0 is first; the end when not
    /// given). Old `SIGNAL_BLOCK_ADD`.
    AddBlock {
        layer: String,
        #[serde(deserialize_with = "crate::block::new_block")]
        block: Block,
        #[serde(default)]
        at: Option<u32>,
    },
    /// Take a block out; the macro targets on it go too. Old `SIGNAL_BLOCK_REMOVE`.
    RemoveBlock { layer: String, block: String },
    /// Move a block to place `to`, in its layer or into `to_layer` (where
    /// it leaves its module). Old `SIGNAL_BLOCK_MOVE`.
    MoveBlock {
        layer: String,
        block: String,
        to: u32,
        #[serde(default)]
        to_layer: Option<String>,
    },
    /// Put another processor in a block's place, named `name` (empty: its
    /// kind's): its id, place, phase, module, bypass and wet stay; its
    /// settings, state, analysis and the macro targets on it go.
    ReplaceBlock {
        layer: String,
        block: String,
        kind: BlockKind,
        #[serde(default)]
        name: String,
        #[serde(default)]
        state: Option<String>,
    },
    /// The name shown on a block (empty: its kind's).
    RenameBlock { layer: String, block: String, name: String },
    /// Switch a block off, or on. Old `SIGNAL_SET {block, bypass}`,
    /// `SIGNAL_BLOCK_SET`'s `bypass`.
    BypassBlock { layer: String, block: String, bypass: bool },
    /// Unload a block, or load it again (a track effect's "offline").
    SetBlockUnloaded { layer: String, block: String, unloaded: bool },
    /// How much of a block is heard: 0 dry to 1 all of it.
    SetBlockWet { layer: String, block: String, wet: f64 },
    /// Swing one of a block's parameters while it plays, by a wave, a
    /// pattern or a follower: `route` is added, or takes the place of the
    /// one with its id. What the parameter is set or automated to stays,
    /// and is what it swings around.
    SetModulation { layer: String, block: String, route: Route },
    /// Take a block's modulation route away, and those that moved its depth.
    RemoveModulation { layer: String, block: String, id: u32 },
    /// Run another of the block's family's algorithms (`None`: the
    /// default). Old `SIGNAL_SET {block, algorithm}`.
    SetBlockAlgorithm {
        layer: String,
        block: String,
        #[serde(default)]
        algorithm: Option<String>,
    },
    /// Show the block through another of its views: a face package's id
    /// (`fts.comp.la2a-gray`), or `None` for its Pro, the complete one.
    /// Only the view changes: the face's algorithm is selected by the
    /// parameter writes that go with opening it, and nothing set in Pro is
    /// lost.
    SetBlockFace {
        layer: String,
        block: String,
        #[serde(default)]
        face: Option<String>,
    },
    /// Set one parameter, a plain value in its own units. Old
    /// `SIGNAL_BLOCK_SET`'s `params`.
    SetBlockParameter {
        layer: String,
        block: String,
        parameter: String,
        value: f64,
    },
    /// One undoable panel gesture, optionally saving editor state with its values.
    EditBlock {
        layer: String,
        block: String,
        changes: Vec<(String, f64)>,
        #[serde(default)]
        editor: Option<String>,
    },
    /// Let go of the value set on a parameter: its default applies again.
    ResetBlockParameter { layer: String, block: String, parameter: String },
    /// One of the words a block keeps: what band 3 of an EQ is called
    /// (`name_3`), the instrument its regions are named for (`profile`:
    /// `kick`, `lead-vocal`). `None`, or nothing in it: taken away, and the
    /// effect says its own again.
    SetBlockText {
        layer: String,
        block: String,
        key: String,
        #[serde(default)]
        text: Option<String>,
    },
    /// Load a state into a block (a hosted plug-in's own): the values set
    /// over the old one go.
    SetBlockState {
        layer: String,
        block: String,
        #[serde(default)]
        state: Option<String>,
    },
    /// The layer a block listens to (a gate's key, a sample's hits).
    SetBlockKey {
        layer: String,
        block: String,
        #[serde(default)]
        key: Option<String>,
    },
    /// The file a block needs (a NAM capture, a cab IR).
    SetBlockAsset {
        layer: String,
        block: String,
        #[serde(default)]
        asset: Option<AssetRef>,
    },
    /// The mix phase a block belongs to (`None`: outside the mix method).
    SetBlockPhase {
        layer: String,
        block: String,
        #[serde(default)]
        phase: Option<Phase>,
    },
    /// An offline block's analysis, as it landed (`None`: forgotten). Old
    /// `SIGNAL_ANALYZE`'s result, `SIGNAL_ANALYSIS_CLEAR`.
    SetBlockAnalysis {
        layer: String,
        block: String,
        #[serde(default)]
        analysis: Option<Analysis>,
    },
    /// The audio arriving changed over `range`: every analysed offline
    /// block of `layer` (or only `block`) is stale there. Old
    /// `SIGNAL_ANALYSIS_STALE`.
    MarkAnalysisStale {
        layer: String,
        #[serde(default)]
        block: Option<String>,
        range: Range,
    },

    // ── Modules ──
    /// Group blocks of a layer into a new module.
    CreateModule {
        layer: String,
        module: String,
        name: String,
        blocks: Vec<String>,
    },
    /// Put a block in a module, or take it out of its own (`None`).
    SetBlockModule {
        layer: String,
        block: String,
        #[serde(default)]
        module: Option<String>,
    },
    /// Undo a module: its blocks stay where they are, in no module.
    UngroupModule { layer: String, module: String },
    /// Take a module out with its blocks.
    RemoveModule { layer: String, module: String },
    /// Rename a module.
    RenameModule { layer: String, module: String, name: String },
    /// Switch every block of a module off, or on.
    BypassModule { layer: String, module: String, bypass: bool },
    /// Move a module's blocks, together and in their order, to place `to`
    /// among the layer's other blocks.
    MoveModule { layer: String, module: String, to: u32 },

    // ── Layers ──
    /// Put a layer in the chain at place `at` (the end when not given).
    AddLayer {
        layer: Layer,
        #[serde(default)]
        at: Option<u32>,
    },
    /// Take a layer out, with its blocks and the macro targets on them.
    /// Refused while another layer feeds into it or sends to it.
    RemoveLayer { layer: String },
    /// Rename a layer, and every reference to it (routing, sends, keys,
    /// pieces, macro targets).
    RenameLayer { layer: String, name: String },
    /// Move a layer to place `to` (0 is first).
    MoveLayer { layer: String, to: u32 },
    /// Set a layer's gain, in dB (0 leaves it as it is).
    SetLayerGain { layer: String, gain_db: f32 },
    /// Mute a layer, or let it sound.
    MuteLayer { layer: String, mute: bool },
    /// Show a layer's blocks in another form (a pedalboard, a rack, a
    /// strip: a form factor's id), or the view's own choice (`None`).
    /// Changes nothing heard.
    SetLayerForm {
        layer: String,
        #[serde(default)]
        form: Option<String>,
    },
    /// Where a layer goes: into layer `to`, or (`None`) to output channel
    /// pair `output`.
    SetLayerOutput {
        layer: String,
        #[serde(default)]
        to: Option<String>,
        #[serde(default)]
        output: u16,
    },
    /// Copy a layer into another, beside where it goes.
    AddLayerSend { layer: String, send: LayerSend },
    /// Stop a layer's send to `to`.
    RemoveLayerSend { layer: String, to: String },
    /// Detect hits on a layer's input, or stop (`None`).
    SetLayerTrigger {
        layer: String,
        #[serde(default)]
        trigger: Option<Trigger>,
    },
    /// Which notes reach a layer's blocks, and how it plays them: its keys
    /// and strengths with their fades, its octave, its channel. What is
    /// left out is as it was struck.
    SetLayerNotes { layer: String, notes: Notes },

    // ── Mix phases ──
    /// Switch a phase of a layer off, all its blocks and its make-up. Old
    /// `SIGNAL_SET {phase, bypass}`.
    BypassPhase { layer: String, phase: Phase, bypass: bool },
    /// A phase's gain-neutral make-up. Old `SIGNAL_SET {phase, makeup_db}`.
    SetPhaseMakeup { layer: String, phase: Phase, gain_db: f32 },

    // ── The whole chain ──
    /// Switch the whole chain off, or on. Old `SIGNAL_BYPASS` (which did it
    /// to every instance on the song: one action per chain).
    BypassChain { bypass: bool },
    /// Rename the chain.
    RenameChain { name: String },
    /// Put another chain in its place, whole. Old `SIGNAL_KIT` (a kit's
    /// chain onto its tracks).
    ReplaceChain { chain: Chain },

    // ── Macros ──
    /// A new macro knob, at 0, moving nothing yet.
    AddMacro { name: String },
    /// Take a macro away; what it moved stays where it is.
    RemoveMacro { name: String },
    /// Rename a macro.
    RenameMacro { name: String, to: String },
    /// Let a macro move a block's parameter.
    AssignMacro { name: String, target: MacroTarget },
    /// Stop a macro moving a parameter.
    UnassignMacro {
        name: String,
        lane: String,
        block: String,
        param: String,
        /// Whose, when it isn't this chain's own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        on: Option<Owner>,
    },
    /// Turn a macro: each target it sets follows.
    SetMacro { name: String, value: Normalized },
    /// Put a macro in whole, with what it moves: in the place of the one of
    /// that name, or as a new one at `at` (the end when not given). It
    /// changes no parameter: only turning it does.
    PutMacro {
        knob: Macro,
        #[serde(default)]
        at: Option<u32>,
    },
    /// Move a macro to place `to` (0 is first).
    MoveMacro { name: String, to: u32 },
    /// Choose which macros the chain is offered beside its own.
    SetMacroSet { set: MacroSet },
}

/// Why an action on a chain or a preset was refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum SignalError {
    #[error("there's no layer {layer}")]
    NoSuchLayer { layer: String },
    #[error("there's no block {block} in {layer}")]
    NoSuchBlock { layer: String, block: String },
    #[error("there's no module {module} in {layer}")]
    NoSuchModule { layer: String, module: String },
    #[error("there's no macro {name}")]
    NoSuchMacro { name: String },
    #[error("macro {name} doesn't move {lane}/{block}/{param}")]
    NoSuchTarget {
        name: String,
        lane: String,
        block: String,
        param: String,
    },
    #[error("{block} in {layer} has no value set on {parameter}")]
    NoSuchParameter { layer: String, block: String, parameter: String },
    #[error("{layer} doesn't send to {to}")]
    NoSuchSend { layer: String, to: String },
    #[error("there's no preset {id}")]
    NoSuchPreset { id: String },
    #[error("there's already a layer {layer}")]
    LayerExists { layer: String },
    #[error("there's already a block {block} in {layer}")]
    BlockExists { layer: String, block: String },
    #[error("there's already a module {module} in {layer}")]
    ModuleExists { layer: String, module: String },
    #[error("there's already a macro {name}")]
    MacroExists { name: String },
    #[error("macro {name} already moves that parameter")]
    TargetExists { name: String },
    #[error("{layer} already sends to {to}")]
    SendExists { layer: String, to: String },
    #[error("there's already a preset {id}")]
    PresetExists { id: String },
    /// A factory preset: shipped with the app, kept as it is.
    #[error("{id} is a factory preset: save a copy to change it")]
    FactoryPreset { id: String },
    /// The library's files couldn't be read or written.
    #[error("the preset library: {why}")]
    PresetFiles { why: String },
    #[error("place {to} is past the end ({count})")]
    OutOfRange { to: u32, count: u32 },
    #[error("{name:?} can't be a name: empty, or holding '|'")]
    BadName { name: String },
    #[error("{value} isn't a number")]
    NotFinite { value: f64 },
    #[error("wet {wet} is outside 0 to 1")]
    WetOutOfRange { wet: f64 },
    #[error("{layer} is fed by {by}")]
    LayerInUse { layer: String, by: String },
    /// A layer's notes ([`Notes`]) that aren't a range of keys, strengths,
    /// channels or octaves.
    #[error("{layer} can't play these notes: {why}")]
    BadNotes { layer: String, why: String },
    #[error("{layer} would feed itself")]
    FeedsItself { layer: String },
    #[error("preset {id} holds a {holds}, not a {wanted}")]
    WrongLevel { id: String, holds: Level, wanted: Level },
    /// One of Signal's own that nothing here makes. The chain can't tell
    /// (it only holds names): the engine's registry does, for a new
    /// request, never for a session opened. `nearest`: the kinds there are
    /// that read like it, or all of them when none does.
    #[error("there's no effect {kind} (block {block}); there is {}", nearest.join(", "))]
    NoSuchEffect { block: String, kind: String, nearest: Vec<String> },
    /// A parameter one of Signal's own doesn't have, told as
    /// [`NoSuchEffect`](Self::NoSuchEffect) is. `has`: every one it has, a
    /// numbered family written once (`freq_1…freq_24`).
    #[error(
        "{kind} has no parameter {parameter} (block {block}){}; it has {}",
        did_you_mean(nearest),
        listed(has)
    )]
    UnknownParameter {
        block: String,
        kind: String,
        parameter: String,
        // Boxed: a refusal is passed about by value, and this is its widest.
        nearest: Box<[String]>,
        has: Box<[String]>,
    },
    #[error(transparent)]
    Modulation {
        #[from]
        refused: RouteError,
    },
}

fn did_you_mean(nearest: &[String]) -> String {
    if nearest.is_empty() {
        String::new()
    } else {
        alloc::format!(", did you mean {}?", nearest.join(" or "))
    }
}

fn listed(names: &[String]) -> String {
    if names.is_empty() {
        "none by name".to_string()
    } else {
        names.join(", ")
    }
}

/// The levels a chain is composed at, and a preset is saved at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Block,
    Module,
    Layer,
    Chain,
}

impl core::fmt::Display for Level {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Level::Block => "block",
            Level::Module => "module",
            Level::Layer => "layer",
            Level::Chain => "chain",
        })
    }
}

/// `name`, if it can be one: not blank, and without the separator an
/// address uses ([`SEPARATOR`]).
pub(crate) fn check_name(name: &str) -> Result<(), SignalError> {
    if name.trim().is_empty() || name.contains(SEPARATOR) {
        return Err(SignalError::BadName { name: name.to_string() });
    }
    Ok(())
}

fn check_finite(value: f64) -> Result<(), SignalError> {
    if value.is_finite() {
        Ok(())
    } else {
        Err(SignalError::NotFinite { value })
    }
}

fn check_wet(wet: f64) -> Result<(), SignalError> {
    if (0.0..=1.0).contains(&wet) {
        Ok(())
    } else {
        Err(SignalError::WetOutOfRange { wet })
    }
}

fn place(at: Option<u32>, count: usize) -> Result<usize, SignalError> {
    let at = at.map_or(count, |at| at as usize);
    if at > count {
        return Err(SignalError::OutOfRange {
            to: at as u32,
            count: count as u32,
        });
    }
    Ok(at)
}

fn no_layer(layer: &str) -> SignalError {
    SignalError::NoSuchLayer { layer: layer.to_string() }
}

fn no_block(layer: &str, block: &str) -> SignalError {
    SignalError::NoSuchBlock {
        layer: layer.to_string(),
        block: block.to_string(),
    }
}

fn no_module(layer: &str, module: &str) -> SignalError {
    SignalError::NoSuchModule {
        layer: layer.to_string(),
        module: module.to_string(),
    }
}

fn no_macro(name: &str) -> SignalError {
    SignalError::NoSuchMacro { name: name.to_string() }
}

/// A block and its parts, checked: its id a name, its wet in range, its
/// values numbers, and its fallback's too.
pub(crate) fn check_block(block: &Block) -> Result<(), SignalError> {
    check_name(&block.id)?;
    check_wet(block.wet)?;
    for value in block.params.values() {
        check_finite(*value)?;
    }
    if let Some(module) = &block.module {
        check_name(module)?;
    }
    match &block.fallback {
        Some(fallback) => check_block(fallback),
        None => Ok(()),
    }
}

impl Chain {
    /// The layer called `name`, to change.
    pub(crate) fn layer_mut(&mut self, name: &str) -> Result<&mut Layer, SignalError> {
        self.lanes.iter_mut().find(|l| l.name == name).ok_or_else(|| no_layer(name))
    }

    fn layer_index(&self, name: &str) -> Result<usize, SignalError> {
        self.lanes.iter().position(|l| l.name == name).ok_or_else(|| no_layer(name))
    }

    /// Block `block` of layer `layer`, to change.
    pub(crate) fn block_mut(&mut self, layer: &str, block: &str) -> Result<&mut Block, SignalError> {
        self.layer_mut(layer)?
            .blocks
            .iter_mut()
            .find(|b| b.id == block)
            .ok_or_else(|| no_block(layer, block))
    }

    fn macro_mut(&mut self, name: &str) -> Result<&mut Macro, SignalError> {
        self.macros.iter_mut().find(|m| m.name == name).ok_or_else(|| no_macro(name))
    }

    /// Drop the macro targets on `layer` (and on `block` of it, if given). One
    /// of a starting set goes with its last: it is offered again.
    pub(crate) fn drop_targets(&mut self, layer: &str, block: Option<&str>) {
        self.macros.retain_mut(|m| {
            let had = !m.targets.is_empty();
            m.targets
                .retain(|t| t.is_outside() || !(t.lane == layer && block.is_none_or(|b| t.block == b)));
            !had || !m.targets.is_empty() || m.origin.is_empty()
        });
    }

    /// Who feeds layer `name` (routes into it or sends to it), if anyone
    /// but itself does.
    fn fed_by(&self, name: &str) -> Option<&str> {
        self.lanes
            .iter()
            .filter(|l| l.name != name)
            .find(|l| l.to.as_deref() == Some(name) || l.sends.iter().any(|s| s.to == name))
            .map(|l| l.name.as_str())
    }

    /// Whether routing `layer` into `to` would come back round to `layer`.
    fn would_loop(&self, layer: &str, to: &str) -> bool {
        let mut at = Some(to);
        for _ in 0..=self.lanes.len() {
            match at {
                Some(next) if next == layer => return true,
                Some(next) => at = self.layer(next).and_then(|l| l.to.as_deref()),
                None => return false,
            }
        }
        true
    }

    /// The rule for a whole chain: names, unique layers, blocks and
    /// modules, routing and sends that name layers of it and never loop,
    /// macros that move blocks of it.
    ///
    /// # Errors
    ///
    /// The first thing wrong with it.
    pub fn check(&self) -> Result<(), SignalError> {
        for (n, layer) in self.lanes.iter().enumerate() {
            check_name(&layer.name)?;
            if self.lanes[..n].iter().any(|l| l.name == layer.name) {
                return Err(SignalError::LayerExists { layer: layer.name.clone() });
            }
            layer.notes.check(&layer.name)?;
            for (m, block) in layer.blocks.iter().enumerate() {
                check_block(block)?;
                if layer.blocks[..m].iter().any(|b| b.id == block.id) {
                    return Err(SignalError::BlockExists {
                        layer: layer.name.clone(),
                        block: block.id.clone(),
                    });
                }
                if let Some(module) = &block.module
                    && layer.module(module).is_none()
                {
                    return Err(no_module(&layer.name, module));
                }
            }
            for (m, module) in layer.modules.iter().enumerate() {
                check_name(&module.id)?;
                if layer.modules[..m].iter().any(|o| o.id == module.id) {
                    return Err(SignalError::ModuleExists {
                        layer: layer.name.clone(),
                        module: module.id.clone(),
                    });
                }
            }
        }
        for layer in &self.lanes {
            if let Some(to) = &layer.to {
                self.layer(to).ok_or_else(|| no_layer(to))?;
                if self.would_loop(&layer.name, to) {
                    return Err(SignalError::FeedsItself { layer: layer.name.clone() });
                }
            }
            for send in &layer.sends {
                self.layer(&send.to).ok_or_else(|| no_layer(&send.to))?;
                if send.to == layer.name {
                    return Err(SignalError::FeedsItself { layer: layer.name.clone() });
                }
            }
        }
        for (n, m) in self.macros.iter().enumerate() {
            check_name(&m.name)?;
            if self.macros[..n].iter().any(|o| o.name == m.name) {
                return Err(SignalError::MacroExists { name: m.name.clone() });
            }
            for target in &m.targets {
                self.check_target(target)?;
            }
        }
        Ok(())
    }

    fn check_target(&self, target: &MacroTarget) -> Result<(), SignalError> {
        check_name(&target.param)?;
        check_finite(f64::from(target.min))?;
        check_finite(f64::from(target.max))?;
        if let Some(middle) = target.middle {
            check_finite(middle.value)?;
        }
        // Another's block, or a fader: whether it's there is for who holds
        // them all to say.
        if target.is_outside() {
            return Ok(());
        }
        let layer = self.layer(&target.lane).ok_or_else(|| no_layer(&target.lane))?;
        layer.block(&target.block).ok_or_else(|| no_block(&target.lane, &target.block))?;
        Ok(())
    }

    /// The chain after `action`, or why it's refused.
    ///
    /// # Errors
    ///
    /// [`SignalError`]: what it names isn't there, what it makes already
    /// is, a place past the end, a name that can't be one, a value that
    /// isn't a number or is out of range, a layer that would feed itself
    /// or still has something feeding it.
    pub fn apply(&self, action: &ChainAction) -> Result<Chain, SignalError> {
        let mut next = self.clone();
        match action {
            ChainAction::AddBlock { layer, block, at } => {
                check_block(block)?;
                let target = next.layer_mut(layer)?;
                if target.block(&block.id).is_some() {
                    return Err(SignalError::BlockExists {
                        layer: layer.clone(),
                        block: block.id.clone(),
                    });
                }
                if let Some(module) = &block.module
                    && target.module(module).is_none()
                {
                    return Err(no_module(layer, module));
                }
                let at = place(*at, target.blocks.len())?;
                target.blocks.insert(at, block.clone());
            }
            ChainAction::RemoveBlock { layer, block } => {
                let target = next.layer_mut(layer)?;
                let at = target
                    .blocks
                    .iter()
                    .position(|b| b.id == *block)
                    .ok_or_else(|| no_block(layer, block))?;
                target.blocks.remove(at);
                next.drop_targets(layer, Some(block));
            }
            ChainAction::MoveBlock {
                layer,
                block,
                to,
                to_layer,
            } => {
                let from = next.layer_mut(layer)?;
                let at = from
                    .blocks
                    .iter()
                    .position(|b| b.id == *block)
                    .ok_or_else(|| no_block(layer, block))?;
                let mut moving = from.blocks.remove(at);
                let into = to_layer.as_deref().unwrap_or(layer);
                if into != layer {
                    moving.module = None;
                }
                let target = next.layer_mut(into)?;
                if into != layer && target.block(block).is_some() {
                    return Err(SignalError::BlockExists {
                        layer: into.to_string(),
                        block: block.clone(),
                    });
                }
                let at = place(Some(*to), target.blocks.len())?;
                target.blocks.insert(at, moving);
                for m in &mut next.macros {
                    for t in m
                        .targets
                        .iter_mut()
                        .filter(|t| !t.is_outside() && t.lane == *layer && t.block == *block)
                    {
                        t.lane = into.to_string();
                    }
                }
            }
            ChainAction::ReplaceBlock {
                layer,
                block,
                kind,
                name,
                state,
            } => {
                let target = next.block_mut(layer, block)?;
                target.kind = kind.clone();
                target.name.clone_from(name);
                target.state.clone_from(state);
                target.algorithm = None;
                target.params.clear();
                target.texts.clear();
                target.analysis = None;
                target.asset = None;
                target.fallback = None;
                target.requires = None;
                target.modulation.clear();
                next.drop_targets(layer, Some(block));
            }
            ChainAction::RenameBlock { layer, block, name } => next.block_mut(layer, block)?.name.clone_from(name),
            ChainAction::BypassBlock { layer, block, bypass } => next.block_mut(layer, block)?.bypass = *bypass,
            ChainAction::SetBlockUnloaded { layer, block, unloaded } => next.block_mut(layer, block)?.unloaded = *unloaded,
            ChainAction::SetBlockWet { layer, block, wet } => {
                check_wet(*wet)?;
                next.block_mut(layer, block)?.wet = *wet;
            }
            ChainAction::SetModulation { layer, block, route } => {
                parameter_modulation::set(&mut next.block_mut(layer, block)?.modulation, route.clone())?;
            }
            ChainAction::RemoveModulation { layer, block, id } => {
                parameter_modulation::remove(&mut next.block_mut(layer, block)?.modulation, *id)?;
            }
            ChainAction::SetBlockAlgorithm { layer, block, algorithm } => {
                next.block_mut(layer, block)?.algorithm.clone_from(algorithm);
            }
            ChainAction::SetBlockFace { layer, block, face } => {
                if let Some(id) = face {
                    check_name(id)?;
                }
                next.block_mut(layer, block)?.face.clone_from(face);
            }
            ChainAction::SetBlockParameter {
                layer,
                block,
                parameter,
                value,
            } => {
                check_name(parameter)?;
                check_finite(*value)?;
                next.block_mut(layer, block)?.params.insert(parameter.clone(), *value);
            }
            ChainAction::EditBlock {
                layer,
                block,
                changes,
                editor,
            } => {
                let target = next.block_mut(layer, block)?;
                for (name, value) in changes {
                    check_name(name)?;
                    check_finite(*value)?;
                    target.params.insert(name.clone(), *value);
                }
                if let Some(state) = editor {
                    target.state = Some(state.clone());
                }
            }
            ChainAction::ResetBlockParameter { layer, block, parameter } => {
                if next.block_mut(layer, block)?.params.remove(parameter).is_none() {
                    return Err(SignalError::NoSuchParameter {
                        layer: layer.clone(),
                        block: block.clone(),
                        parameter: parameter.clone(),
                    });
                }
            }
            ChainAction::SetBlockText { layer, block, key, text } => {
                check_name(key)?;
                let texts = &mut next.block_mut(layer, block)?.texts;
                match text.as_deref().map(str::trim).filter(|text| !text.is_empty()) {
                    Some(text) => {
                        texts.insert(key.clone(), text.into());
                    }
                    None => {
                        texts.remove(key);
                    }
                }
            }
            ChainAction::SetBlockState { layer, block, state } => {
                let target = next.block_mut(layer, block)?;
                target.state.clone_from(state);
                target.params.clear();
            }
            ChainAction::SetBlockKey { layer, block, key } => next.block_mut(layer, block)?.key.clone_from(key),
            ChainAction::SetBlockAsset { layer, block, asset } => next.block_mut(layer, block)?.asset.clone_from(asset),
            ChainAction::SetBlockPhase { layer, block, phase } => next.block_mut(layer, block)?.phase = *phase,
            ChainAction::SetBlockAnalysis { layer, block, analysis } => {
                next.block_mut(layer, block)?.analysis.clone_from(analysis);
            }
            ChainAction::MarkAnalysisStale { layer, block, range } => {
                let target = next.layer_mut(layer)?;
                if let Some(block) = block
                    && target.block(block).is_none()
                {
                    return Err(no_block(layer, block));
                }
                let marked = target.blocks.iter_mut().filter(|b| block.as_ref().is_none_or(|id| b.id == *id));
                for analysis in marked.filter_map(|b| b.analysis.as_mut()) {
                    analysis.mark_stale(*range);
                }
            }
            ChainAction::CreateModule {
                layer,
                module,
                name,
                blocks,
            } => {
                check_name(module)?;
                let target = next.layer_mut(layer)?;
                if target.module(module).is_some() {
                    return Err(SignalError::ModuleExists {
                        layer: layer.clone(),
                        module: module.clone(),
                    });
                }
                for id in blocks {
                    target.block(id).ok_or_else(|| no_block(layer, id))?;
                }
                for b in target.blocks.iter_mut().filter(|b| blocks.contains(&b.id)) {
                    b.module = Some(module.clone());
                }
                target.modules.push(Module {
                    id: module.clone(),
                    name: name.clone(),
                    bypass: false,
                });
            }
            ChainAction::SetBlockModule { layer, block, module } => {
                let target = next.layer_mut(layer)?;
                if let Some(module) = module
                    && target.module(module).is_none()
                {
                    return Err(no_module(layer, module));
                }
                let b = target
                    .blocks
                    .iter_mut()
                    .find(|b| b.id == *block)
                    .ok_or_else(|| no_block(layer, block))?;
                b.module.clone_from(module);
            }
            ChainAction::UngroupModule { layer, module } => {
                let target = next.layer_mut(layer)?;
                let at = target
                    .modules
                    .iter()
                    .position(|m| m.id == *module)
                    .ok_or_else(|| no_module(layer, module))?;
                target.modules.remove(at);
                for b in target.blocks.iter_mut().filter(|b| b.module.as_deref() == Some(module.as_str())) {
                    b.module = None;
                }
            }
            ChainAction::RemoveModule { layer, module } => {
                let target = next.layer_mut(layer)?;
                let at = target
                    .modules
                    .iter()
                    .position(|m| m.id == *module)
                    .ok_or_else(|| no_module(layer, module))?;
                target.modules.remove(at);
                let gone: Vec<String> = target.module_blocks(module).map(|b| b.id.clone()).collect();
                target.blocks.retain(|b| b.module.as_deref() != Some(module.as_str()));
                for block in &gone {
                    next.drop_targets(layer, Some(block));
                }
            }
            ChainAction::RenameModule { layer, module, name } => {
                let target = next.layer_mut(layer)?;
                let m = target
                    .modules
                    .iter_mut()
                    .find(|m| m.id == *module)
                    .ok_or_else(|| no_module(layer, module))?;
                m.name.clone_from(name);
            }
            ChainAction::BypassModule { layer, module, bypass } => {
                let target = next.layer_mut(layer)?;
                let m = target
                    .modules
                    .iter_mut()
                    .find(|m| m.id == *module)
                    .ok_or_else(|| no_module(layer, module))?;
                m.bypass = *bypass;
            }
            ChainAction::MoveModule { layer, module, to } => {
                let target = next.layer_mut(layer)?;
                target.module(module).ok_or_else(|| no_module(layer, module))?;
                let (moving, mut rest): (Vec<Block>, Vec<Block>) = core::mem::take(&mut target.blocks)
                    .into_iter()
                    .partition(|b| b.module.as_deref() == Some(module.as_str()));
                let at = place(Some(*to), rest.len())?;
                rest.splice(at..at, moving);
                target.blocks = rest;
            }
            ChainAction::AddLayer { layer, at } => {
                check_name(&layer.name)?;
                if next.layer(&layer.name).is_some() {
                    return Err(SignalError::LayerExists { layer: layer.name.clone() });
                }
                let at = place(*at, next.lanes.len())?;
                next.lanes.insert(at, layer.clone());
                next.check()?;
            }
            ChainAction::RemoveLayer { layer } => {
                let at = next.layer_index(layer)?;
                if let Some(by) = next.fed_by(layer) {
                    return Err(SignalError::LayerInUse {
                        layer: layer.clone(),
                        by: by.to_string(),
                    });
                }
                next.lanes.remove(at);
                next.drop_targets(layer, None);
            }
            ChainAction::RenameLayer { layer, name } => {
                check_name(name)?;
                if name != layer && next.layer(name).is_some() {
                    return Err(SignalError::LayerExists { layer: name.clone() });
                }
                next.layer_mut(layer)?.name.clone_from(name);
                next.rename_references(layer, name);
            }
            ChainAction::MoveLayer { layer, to } => {
                let at = next.layer_index(layer)?;
                let moving = next.lanes.remove(at);
                let to = place(Some(*to), next.lanes.len())?;
                next.lanes.insert(to, moving);
            }
            ChainAction::SetLayerGain { layer, gain_db } => {
                check_finite(f64::from(*gain_db))?;
                next.layer_mut(layer)?.gain_db = *gain_db;
            }
            ChainAction::MuteLayer { layer, mute } => next.layer_mut(layer)?.mute = *mute,
            ChainAction::SetLayerForm { layer, form } => next.layer_mut(layer)?.form.clone_from(form),
            ChainAction::SetLayerOutput { layer, to, output } => {
                next.layer_index(layer)?;
                if let Some(to) = to {
                    next.layer(to).ok_or_else(|| no_layer(to))?;
                    if next.would_loop(layer, to) {
                        return Err(SignalError::FeedsItself { layer: layer.clone() });
                    }
                }
                let target = next.layer_mut(layer)?;
                target.to.clone_from(to);
                target.output = *output;
            }
            ChainAction::AddLayerSend { layer, send } => {
                next.layer(&send.to).ok_or_else(|| no_layer(&send.to))?;
                check_finite(f64::from(send.gain_db))?;
                if send.to == *layer {
                    return Err(SignalError::FeedsItself { layer: layer.clone() });
                }
                let target = next.layer_mut(layer)?;
                if target.sends.iter().any(|s| s.to == send.to) {
                    return Err(SignalError::SendExists {
                        layer: layer.clone(),
                        to: send.to.clone(),
                    });
                }
                if let Some(port) = &send.port {
                    target.block(&port.block).ok_or_else(|| no_block(layer, &port.block))?;
                }
                target.sends.push(send.clone());
            }
            ChainAction::RemoveLayerSend { layer, to } => {
                let target = next.layer_mut(layer)?;
                let at = target
                    .sends
                    .iter()
                    .position(|s| s.to == *to)
                    .ok_or_else(|| SignalError::NoSuchSend {
                        layer: layer.clone(),
                        to: to.clone(),
                    })?;
                target.sends.remove(at);
            }
            ChainAction::SetLayerTrigger { layer, trigger } => {
                if let Some(trigger) = trigger {
                    check_finite(f64::from(trigger.threshold_db))?;
                }
                next.layer_mut(layer)?.trigger.clone_from(trigger);
            }
            ChainAction::SetLayerNotes { layer, notes } => {
                notes.check(layer)?;
                next.layer_mut(layer)?.notes.clone_from(notes);
            }
            ChainAction::BypassPhase { layer, phase, bypass } => {
                let target = next.layer_mut(layer)?;
                target.bypass_phases.retain(|p| p != phase);
                if *bypass {
                    target.bypass_phases.push(*phase);
                    target.bypass_phases.sort();
                }
            }
            ChainAction::SetPhaseMakeup { layer, phase, gain_db } => {
                check_finite(f64::from(*gain_db))?;
                let target = next.layer_mut(layer)?;
                match target.trims.iter_mut().find(|t| t.phase == *phase) {
                    Some(trim) => trim.gain_db = *gain_db,
                    None => {
                        target.trims.push(PhaseTrim {
                            phase: *phase,
                            gain_db: *gain_db,
                        });
                        target.trims.sort_by_key(|t| t.phase);
                    }
                }
            }
            ChainAction::BypassChain { bypass } => next.bypass = *bypass,
            ChainAction::RenameChain { name } => next.name.clone_from(name),
            ChainAction::ReplaceChain { chain } => {
                chain.check()?;
                next = chain.clone();
            }
            ChainAction::AddMacro { name } => {
                check_name(name)?;
                if next.macros.iter().any(|m| m.name == *name) {
                    return Err(SignalError::MacroExists { name: name.clone() });
                }
                next.macros.push(Macro {
                    name: name.clone(),
                    ..Macro::default()
                });
            }
            ChainAction::RemoveMacro { name } => {
                let at = next.macros.iter().position(|m| m.name == *name).ok_or_else(|| no_macro(name))?;
                next.macros.remove(at);
            }
            ChainAction::RenameMacro { name, to } => {
                check_name(to)?;
                if to != name && next.macros.iter().any(|m| m.name == *to) {
                    return Err(SignalError::MacroExists { name: to.clone() });
                }
                next.macro_mut(name)?.name.clone_from(to);
            }
            ChainAction::AssignMacro { name, target } => {
                next.check_target(target)?;
                let m = next.macro_mut(name)?;
                if m.targets.iter().any(|t| t.moves_the_same(target)) {
                    return Err(SignalError::TargetExists { name: name.clone() });
                }
                m.targets.push(target.clone());
            }
            ChainAction::UnassignMacro {
                name,
                lane,
                block,
                param,
                on,
            } => {
                let m = next.macro_mut(name)?;
                let at = m
                    .targets
                    .iter()
                    .position(|t| t.on == *on && t.lane == *lane && t.block == *block && t.param == *param)
                    .ok_or_else(|| SignalError::NoSuchTarget {
                        name: name.clone(),
                        lane: lane.clone(),
                        block: block.clone(),
                        param: param.clone(),
                    })?;
                m.targets.remove(at);
            }
            // What it moves outside this chain is for who holds both.
            ChainAction::SetMacro { name, value } => next = self.turned(name, *value, |_| None)?.chain,
            ChainAction::PutMacro { knob, at } => {
                check_name(&knob.name)?;
                for (n, target) in knob.targets.iter().enumerate() {
                    next.check_target(target)?;
                    if knob.targets[..n].iter().any(|other| other.moves_the_same(target)) {
                        return Err(SignalError::TargetExists { name: knob.name.clone() });
                    }
                }
                let there = next.macros.iter().position(|m| m.name == knob.name);
                if let Some(there) = there {
                    next.macros.remove(there);
                }
                let to = match at {
                    Some(_) => place(*at, next.macros.len())?,
                    None => there.unwrap_or(next.macros.len()),
                };
                next.macros.insert(to, knob.clone());
            }
            ChainAction::MoveMacro { name, to } => {
                let from = next.macros.iter().position(|m| m.name == *name).ok_or_else(|| no_macro(name))?;
                let knob = next.macros.remove(from);
                let to = place(Some(*to), next.macros.len())?;
                next.macros.insert(to, knob);
            }
            ChainAction::SetMacroSet { set } => {
                if let Some(id) = &set.id {
                    check_name(id)?;
                }
                next.macro_set.clone_from(set);
            }
        }
        // A delay always says how it is timed, whatever put it here or took
        // a value of it off.
        for block in next.lanes.iter_mut().flat_map(|layer| &mut layer.blocks) {
            block.state_delay_times(Since::Now);
        }
        Ok(next)
    }

    /// Point everything that names layer `from` at `to`.
    fn rename_references(&mut self, from: &str, to: &str) {
        let rename = |name: &mut String| {
            if name == from {
                *name = to.to_string();
            }
        };
        for layer in &mut self.lanes {
            if let Some(target) = layer.to.as_mut() {
                rename(target);
            }
            for send in &mut layer.sends {
                rename(&mut send.to);
            }
            for hit in &mut layer.midi_hits {
                rename(&mut hit.piece);
            }
            for block in &mut layer.blocks {
                if let Some(key) = block.key.as_mut() {
                    rename(key);
                }
            }
        }
        for m in &mut self.macros {
            for t in m.targets.iter_mut().filter(|t| !t.is_outside()) {
                rename(&mut t.lane);
            }
        }
    }
}
