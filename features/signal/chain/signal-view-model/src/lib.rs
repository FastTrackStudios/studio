//! What the chain editor draws, worked out from the contracts alone, and
//! every gesture on it as the named action it sends.
//!
//! - [`chain_view`]: a [`signal::Chain`] (one owner's, from `effect-chains`)
//!   with which processors have a face of their own in which form (the
//!   `face` kit's registry, asked by the view) and their parameters
//!   ([`Catalog`]) → [`ChainView`]: layers as lanes, each in its form factor
//!   (the layer's own `form`, or the view's); a lane's blocks in order,
//!   grouped by module; each block's face (its processor's own in that form,
//!   or the generic one), its parameters and their values, bypass and wet;
//!   the sends between layers; the chain's macros.
//! - [`edit`]: each gesture → a [`SignalEdit`]: an `effects.*` action (a
//!   `signal::ChainAction` on one owner's chain) or a `presets.*` one.
//!
//! The view never changes anything itself: its host runs the edit through
//! the one `execute` it was given, and draws the chain that comes back.

use std::collections::BTreeMap;

use effect_chains::{EffectChains, EffectsAction, Owner};
use face_form::FormFactor;
use parameters::Parameter;
use signal::{Block, Chain, PresetAction};

pub mod edit;

/// A processor a block can be: built in (`fts:reverb`) or hosted
/// (`clap:com.u-he.diva`), by the id the face registry and `plugin-host`
/// use, with its parameters (its contract's, or what the host describes).
#[derive(Debug, Clone, PartialEq)]
pub struct Processor {
    pub id: String,
    pub name: String,
    pub hosted: bool,
    pub parameters: Vec<Parameter>,
}

/// Every processor the browser offers, built-in first.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Catalog {
    pub processors: Vec<Processor>,
}

impl Catalog {
    pub fn get(&self, id: &str) -> Option<&Processor> {
        self.processors.iter().find(|processor| processor.id == id)
    }

    /// The browser's two lists: built in, and hosted.
    pub fn built_in(&self) -> impl Iterator<Item = &Processor> {
        self.processors.iter().filter(|processor| !processor.hosted)
    }

    pub fn hosted(&self) -> impl Iterator<Item = &Processor> {
        self.processors.iter().filter(|processor| processor.hosted)
    }
}

/// One edit, as the view sends it.
#[derive(Debug, Clone, PartialEq)]
#[expect(
    clippy::large_enum_variant,
    reason = "an action is built once and sent; boxing a variant would change every caller"
)]
pub enum SignalEdit {
    /// `effects.*`: a chain action on one owner's chain.
    Effects(EffectsAction),
    /// Several of those done by one gesture, so undone by one undo.
    Together(Vec<EffectsAction>),
    /// `presets.*`: saving or loading a preset at some level.
    Presets(PresetAction),
    /// `plugin_query.*`: a hosted plug-in's editor window opened.
    Plugin(plugin_host::PluginQuery),
}

/// Whose face a block is drawn with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaceChoice {
    /// Its processor's own, in the lane's form.
    Own,
    /// The generic face from its parameters (no face of its own in that
    /// form, a hosted plug-in, a processor the catalog doesn't know).
    Generic,
}

/// A block as drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct BlockView {
    pub state: Option<String>,
    /// The file it plays (a capture, an impulse response), by its path.
    pub asset: Option<String>,
    pub id: String,
    pub name: String,
    /// The processor, as the registry knows it (`fts:reverb`).
    pub processor: String,
    /// Its place in its layer (what a move counts in).
    pub index: u32,
    pub bypass: bool,
    pub wet: f64,
    pub form: FormFactor,
    pub face: FaceChoice,
    /// The view its panel shows: a face package's id, or `None` for its
    /// Pro (the block's `face`).
    pub view: Option<String>,
    pub parameters: Vec<Parameter>,
    /// Each parameter's plain value, in the same order: the block's, or the
    /// default.
    pub values: Vec<f64>,
    /// What it keeps in words (an equaliser: what its bands are called).
    pub texts: BTreeMap<String, String>,
    /// The macros with a target on it.
    pub macros: Vec<String>,
    /// The module it's in.
    pub module: Option<String>,
}

/// A module's header.
#[derive(Debug, Clone, PartialEq)]
pub struct ModuleView {
    pub id: String,
    pub name: String,
    pub bypass: bool,
}

/// A run of a lane's blocks: a module's, or loose ones.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub module: Option<ModuleView>,
    pub blocks: Vec<BlockView>,
}

/// A send from one layer into another.
#[derive(Debug, Clone, PartialEq)]
pub struct SendView {
    pub to: String,
    pub gain_db: f32,
    pub pre: bool,
}

/// A layer as a lane.
#[derive(Debug, Clone, PartialEq)]
pub struct LayerView {
    pub name: String,
    /// The form its blocks' faces are drawn in, and whether the layer
    /// chose it (else the view's).
    pub form: FormFactor,
    pub form_set: bool,
    pub gain_db: f32,
    pub mute: bool,
    /// The layer it feeds instead of the outputs.
    pub to: Option<String>,
    pub sends: Vec<SendView>,
    pub groups: Vec<Group>,
}

impl LayerView {
    /// Every block, in order.
    pub fn blocks(&self) -> impl Iterator<Item = &BlockView> {
        self.groups.iter().flat_map(|group| group.blocks.iter())
    }
}

/// A macro's knob.
#[derive(Debug, Clone, PartialEq)]
pub struct MacroView {
    pub name: String,
    pub value: f64,
    pub targets: usize,
}

/// The chain as drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct ChainView {
    pub owner: Owner,
    pub name: String,
    pub bypass: bool,
    pub layers: Vec<LayerView>,
    pub macros: Vec<MacroView>,
}

impl ChainView {
    pub fn block(&self, layer: &str, block: &str) -> Option<&BlockView> {
        self.layers
            .iter()
            .find(|each| each.name == layer)?
            .blocks()
            .find(|each| each.id == block)
    }
}

/// The processor id a block names (`fts:reverb`, `clap:…`).
pub fn processor_of(block: &Block) -> String {
    block.kind.processor().to_string()
}

/// `chain`, owned by `owner`, as drawn: each layer in its own form or
/// `form`, each block with its own face where `own_face(processor, name, form)`
/// says it has one (else the generic) and its parameters from `catalog`
/// (none for a processor it doesn't know: the generic face draws what
/// there is).
pub fn chain_view(
    chain: &Chain,
    owner: Owner,
    own_face: &dyn Fn(&str, &str, FormFactor) -> bool,
    catalog: &Catalog,
    form: FormFactor,
) -> ChainView {
    let macros_on = |layer: &str, block: &str| -> Vec<String> {
        chain
            .macros
            .iter()
            .filter(|each| each.targets.iter().any(|target| target.lane == layer && target.block == block))
            .map(|each| each.name.clone())
            .collect()
    };
    let layers = chain
        .lanes
        .iter()
        .map(|layer| {
            let own = layer.form.as_deref().and_then(FormFactor::from_id);
            let shown = own.unwrap_or(form);
            let mut groups: Vec<Group> = Vec::new();
            for (index, block) in layer.blocks.iter().enumerate() {
                let processor = processor_of(block);
                let parameters = catalog.get(&processor).map(|known| known.parameters.clone()).unwrap_or_default();
                let values = parameters
                    .iter()
                    .enumerate()
                    .map(|(at, parameter)| block.held(&parameters, at).unwrap_or(parameter.default))
                    .collect();
                let face = if own_face(&processor, block.shown_name(), shown) {
                    FaceChoice::Own
                } else {
                    FaceChoice::Generic
                };
                let view = BlockView {
                    state: block.state.clone(),
                    asset: block.asset.as_ref().map(|a| a.path.clone()),
                    id: block.id.clone(),
                    name: block.shown_name().to_owned(),
                    processor,
                    index: index as u32,
                    bypass: block.bypass,
                    wet: block.wet,
                    form: shown,
                    face,
                    view: block.face.clone(),
                    parameters,
                    values,
                    texts: block.texts.clone(),
                    macros: macros_on(&layer.name, &block.id),
                    module: block.module.clone(),
                };
                let module = block
                    .module
                    .as_ref()
                    .and_then(|id| layer.modules.iter().find(|module| &module.id == id))
                    .map(|module| ModuleView {
                        id: module.id.clone(),
                        name: module.name.clone(),
                        bypass: module.bypass,
                    });
                match groups.last_mut() {
                    Some(last) if last.module == module => last.blocks.push(view),
                    _ => groups.push(Group {
                        module,
                        blocks: vec![view],
                    }),
                }
            }
            LayerView {
                name: layer.name.clone(),
                form: shown,
                form_set: own.is_some(),
                gain_db: layer.gain_db,
                mute: layer.mute,
                to: layer.to.clone(),
                sends: layer
                    .sends
                    .iter()
                    .map(|send| SendView {
                        to: send.to.clone(),
                        gain_db: send.gain_db,
                        pre: send.pre,
                    })
                    .collect(),
                groups,
            }
        })
        .collect();
    ChainView {
        owner,
        name: chain.name.clone(),
        bypass: chain.bypass,
        layers,
        macros: chain
            .macros
            .iter()
            .map(|each| MacroView {
                name: each.name.clone(),
                value: each.value.get(),
                targets: each.targets.len(),
            })
            .collect(),
    }
}

/// The id a new block gets: one past the largest decimal id in any chain
/// (`effect-chains`' rule: every block's id is a decimal number, unique in
/// the project).
pub fn next_block_id(chains: &EffectChains) -> String {
    let largest = chains
        .chains()
        .iter()
        .flat_map(|owned| owned.chain.lanes.iter().flat_map(|layer| layer.blocks.iter()))
        .filter_map(|block| block.id.parse::<u64>().ok())
        .max()
        .unwrap_or(0);
    (largest + 1).to_string()
}

#[cfg(test)]
mod tests;
