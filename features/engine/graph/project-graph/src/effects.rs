//! Which effect nodes a project's chains are (`ProjectState::effects`, a
//! `signal::Chain` per owner), read from the chains alone.
//!
//! - **A plain chain** (one layer, nothing but blocks in order: no macros,
//!   routing, hit detection, modules, mix phases, layer gain or mute, and
//!   every block id a slot's number) is one node per block, keyed by the
//!   block's id ([`Effect::Block`]), as a track's effects always were: a
//!   hosted plug-in, an instrument at the head, a gate with a key, each
//!   latency compensated on its own.
//!   - A block the registry runs by its processor alone ([`by_processor`]:
//!     what an `fx-chain` slot could hold) is described as it is.
//!   - Any other block (a Signal block with an algorithm or named values,
//!     a fallback, an asset) is a chain of that one block, run by
//!     `signal-engine` (`fts:signal`): two blocks run that way play what
//!     the same two blocks in one chain play, frame for frame.
//! - **Any other chain** is one node, the whole chain run by
//!   `signal-engine` ([`Effect::Chain`]): never split into blocks, so its
//!   layers, sends and macros stay what they are.
//!
//! A node's bypass and wet are its slot's (`effect-slot` fades to dry), so
//! switching an effect off never rebuilds it: a block's are its own, a
//! whole chain's its `bypass`.

use std::borrow::Cow;

use effect_chains::Owner;
use signal::{Block, BlockKind, Chain, Layer};

/// One effect node: a block of a plain chain, or a whole chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Effect {
    /// The block with this id (unique across the project's chains).
    Block(u64),
    /// The owner's whole chain, as one.
    Chain(Owner),
}

/// What an effect node runs, and how it's heard.
#[derive(Debug, Clone, PartialEq)]
pub struct Run<'s> {
    /// Whose chain it is in.
    pub owner: Owner,
    /// What the registry makes: the block, or a `fts:signal` block whose
    /// state is the chain it runs (as JSON).
    pub block: Cow<'s, Block>,
    /// Heard (not bypassed by itself, its module, its phase, its chain).
    pub on: bool,
    /// How much of it is heard, 0 dry to 1.
    pub wet: f64,
}

/// The processor id that runs a chain (`signal-engine`).
pub const SIGNAL: &str = "signal";

/// Whether `block` is run by its processor alone, as a slot was: nothing
/// but a processor, numbered values, a state, its name, bypass, unloaded
/// and wet.
pub fn by_processor(block: &Block) -> bool {
    block.algorithm.is_none()
        && block.key.is_none()
        && block.asset.is_none()
        && block.requires.is_none()
        && block.fallback.is_none()
        && block.phase.is_none()
        && block.module.is_none()
        && block.analysis.is_none()
        && block.params.keys().all(|key| numbered(key).is_some())
}

/// A parameter key that is a number (a hosted plug-in's or a built-in
/// engine's place in its list).
pub fn numbered(key: &str) -> Option<u32> {
    key.parse::<u32>().ok().filter(|n| n.to_string() == key)
}

/// The block id that is a slot's number.
fn block_number(block: &Block) -> Option<u64> {
    block.id.parse::<u64>().ok().filter(|n| n.to_string() == block.id)
}

/// The layer of `chain` when it is plain: its blocks are nodes of their own.
pub fn plain(chain: &Chain) -> Option<&Layer> {
    let [layer] = chain.lanes.as_slice() else { return None };
    let plain = chain.macros.is_empty()
        && layer.to.is_none()
        && layer.sends.is_empty()
        && layer.trigger.is_none()
        && layer.midi_hits.is_empty()
        && layer.modules.is_empty()
        && layer.trims.is_empty()
        && layer.bypass_phases.is_empty()
        && layer.gain_db == 0.0
        && !layer.mute
        && layer.blocks.iter().all(|block| block_number(block).is_some());
    plain.then_some(layer)
}

/// `chain` as a `fts:signal` block: what runs it whole.
fn whole(name: &str, chain: &Chain) -> Block {
    let mut block = Block::new(name, BlockKind::Signal(SIGNAL.into()));
    block.state = Some(serde_json::to_string(chain).expect("a chain is plain data"));
    block
}

/// Block `block` of a plain chain as its node runs it: itself, or a
/// chain of it alone. Its bypass and wet are the node's, so they're left
/// out of the chain (switching it never remakes it).
fn block_node(block: &Block) -> Cow<'_, Block> {
    if by_processor(block) {
        return Cow::Borrowed(block);
    }
    let mut alone = block.clone();
    (alone.bypass, alone.unloaded, alone.wet) = (false, false, 1.0);
    let mut node = whole(&block.id, &Chain::serial(block.id.clone(), vec![alone]));
    node.name.clone_from(&block.name);
    Cow::Owned(node)
}

/// Block `block`, in `layer` of the plain chain `chain`, as its node.
fn block_run<'s>(owner: Owner, chain: &Chain, layer: &Layer, block: &'s Block) -> Run<'s> {
    Run {
        owner,
        block: block_node(block),
        on: !chain.is_block_off(layer, block),
        wet: block.wet,
    }
}

/// The whole of `chain` as one node.
fn chain_run(owner: Owner, chain: &Chain) -> Run<'static> {
    let mut running = chain.clone();
    running.bypass = false;
    Run {
        owner,
        block: Cow::Owned(whole(&effect_chains::owner_name(owner), &running)),
        on: !chain.bypass,
        wet: 1.0,
    }
}

/// The owner's chain as effect nodes, in chain order: a plain chain's
/// loaded blocks (an unloaded one is passed by), or the whole chain (none
/// for a chain of no layers).
pub fn of(chain: &Chain, owner: Owner) -> Vec<(Effect, Run<'_>)> {
    match plain(chain) {
        Some(layer) => layer
            .blocks
            .iter()
            .filter(|block| !block.unloaded)
            .filter_map(|block| Some((Effect::Block(block_number(block)?), block_run(owner, chain, layer, block))))
            .collect(),
        None if chain.lanes.is_empty() => Vec::new(),
        None => vec![(Effect::Chain(owner), chain_run(owner, chain))],
    }
}

/// What effect node `effect` runs now in `chains`, if it's still one.
pub fn find(chains: &effect_chains::EffectChains, effect: Effect) -> Option<Run<'_>> {
    match effect {
        Effect::Block(id) => {
            let (owner, _, block) = chains.block(id)?;
            let chain = chains.chain(owner)?;
            let layer = plain(chain)?;
            (!block.unloaded).then(|| block_run(owner, chain, layer, block))
        }
        Effect::Chain(owner) => {
            let chain = chains.chain(owner)?;
            (plain(chain).is_none() && !chain.lanes.is_empty()).then(|| chain_run(owner, chain))
        }
    }
}
