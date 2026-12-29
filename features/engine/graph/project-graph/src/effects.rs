//! Which effect nodes a project's chains are (`ProjectState::effects`, a
//! `signal::Chain` per owner), read from the chains alone.
//!
//! - **A plain chain** (one layer, macros already applied to block values
//!   or no macros, no routing, hit detection, layer gain or mute, and
//!   every block id a slot's number) is one node per block, keyed by the
//!   block's id ([`Effect::Block`]), as a track's effects always were: a
//!   hosted plug-in, an instrument at the head, a gate with a key, each
//!   latency compensated on its own. How a block is run (by its processor,
//!   or in a chain of it alone) is the engine's registry's to say: it
//!   knows each processor's parameters.
//! - **Any other chain** is one node, the whole chain run by
//!   `signal-engine` (`fts:signal`, [`Effect::Chain`]): never split into
//!   blocks, so its layers, sends and macros stay what they are.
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
    /// What the registry makes: the block, or for a whole chain a
    /// `fts:signal` block whose state is the chain (as JSON).
    pub block: Cow<'s, Block>,
    /// Heard (not bypassed by itself, its module, its phase, its chain).
    pub on: bool,
    /// How much of it is heard, 0 dry to 1.
    pub wet: f64,
}

/// The built-in that runs a chain (`fts:signal`, `signal-engine`).
pub const SIGNAL: &str = "signal";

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
    let plain = chain.macros_are_in_the_values()
        && layer.to.is_none()
        && layer.sends.is_empty()
        && layer.trigger.is_none()
        && layer.midi_hits.is_empty()
        && layer.notes.is_all()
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

/// Block `block`, in `layer` of the plain chain `chain`, as its node.
fn block_run<'s>(owner: Owner, chain: &Chain, layer: &Layer, block: &'s Block) -> Run<'s> {
    Run {
        owner,
        block: Cow::Borrowed(block),
        // The whole phase fades once, after its last insert. The
        // processors in it keep running at their compensated delays.
        on: !chain.bypass
            && !block.is_off()
            && !block
                .module
                .as_deref()
                .is_some_and(|id| layer.module(id).is_some_and(|module| module.bypass)),
        wet: block.wet,
    }
}

/// The whole of `chain` as one node. What its blocks are shown through is
/// left out: another view picked is no other chain to run. So are the
/// macros whose values are in its blocks.
fn chain_run(owner: Owner, chain: &Chain) -> Run<'static> {
    let mut running = chain.clone().without_views().with_running_macros();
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

/// The owner's chain as a person counts it, first place first: each block's
/// effect node, none for one that is unloaded (or has no number), whose
/// place stays its own. A chain that isn't plain is one place.
pub fn places(chain: &Chain, owner: Owner) -> Vec<Option<Effect>> {
    match plain(chain) {
        Some(layer) => layer
            .blocks
            .iter()
            .map(|block| block_number(block).filter(|_| !block.unloaded).map(Effect::Block))
            .collect(),
        None if chain.lanes.is_empty() => Vec::new(),
        None => vec![Some(Effect::Chain(owner))],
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
