//! The project's effects as signal chains: each owner (a track, a track's
//! input, an item, the master, the monitoring chain) has
//! one [`signal::Chain`], and the project keeps the rule a chain can't
//! see: **every block's id is a decimal number, unique across every chain
//! in the project** (what an old slot's id was, so automation, snapshots and
//! surfaces still name an effect's parameter `Holder::Slot(id)`).
//!
//! - [`EffectChains`]: the chains by owner, in order; [`EffectChains::from_parts`]
//!   keeps what the actions would.
//! - [`EffectsAction`]: a [`signal::ChainAction`] on one owner's chain;
//!   [`EffectChains::apply`] and [`EffectsError`].
//!
//! A flat chain (one plain layer) is exactly a slot list of old (the
//! [`old`] forms), both ways ([`slots::chain_of`] and [`slots::slots_of`]);
//! a chain can also hold layers, modules, macros and the rest, which slots
//! can't. Old slot data and slot actions are only read, and mapped.
//! Moving a block into another owner's chain is a remove and an add.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{
    collections::{BTreeMap, BTreeSet},
    format,
    string::String,
    vec::Vec,
};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use signal::{Block, Chain, ChainAction, Layer, Macro, SignalError};

/// Who a chain belongs to. As JSON `{"track": 1}`, `{"input": 1}`,
/// `{"item": 10}`, `"master"`, `"monitoring"`, `"mastering"` (what an old slot list's `Chain`
/// wrote, so every saved owner reads); in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Owner {
    /// A track's effects, after its items and input.
    Track(track::TrackId),
    /// What a track records through (its input effects).
    Input(track::TrackId),
    /// An item's own effects.
    Item(item::ItemId),
    /// The master's.
    Master,
    /// The monitoring chain: heard, never rendered.
    Monitoring,
    /// The mastering section: after the master's fader, in an export that
    /// asks for it and in playback while it's previewed, never in the mix.
    Mastering,
}

/// The same owner as `signal` names it (in a preset, in a macro's target).
impl From<Owner> for signal::Owner {
    fn from(owner: Owner) -> Self {
        match owner {
            Owner::Track(track) => Self::Track(track.0),
            Owner::Input(track) => Self::Input(track.0),
            Owner::Item(item) => Self::Item(item.0),
            Owner::Master => Self::Master,
            Owner::Monitoring => Self::Monitoring,
            Owner::Mastering => Self::Mastering,
        }
    }
}

impl From<signal::Owner> for Owner {
    fn from(owner: signal::Owner) -> Self {
        match owner {
            signal::Owner::Track(track) => Self::Track(track::TrackId(track)),
            signal::Owner::Input(track) => Self::Input(track::TrackId(track)),
            signal::Owner::Item(item) => Self::Item(item::ItemId(item)),
            signal::Owner::Master => Self::Master,
            signal::Owner::Monitoring => Self::Monitoring,
            signal::Owner::Mastering => Self::Mastering,
        }
    }
}

/// A block's project-wide number (its id, `"7"`, as a number): what
/// automation, snapshots and surfaces name an effect by
/// (`Holder::Slot(7)`), and what an old slot's id was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct BlockId(pub u64);

impl BlockId {
    /// The block id this number is (`"7"`).
    #[must_use]
    pub fn text(self) -> String {
        format!("{}", self.0)
    }
}

/// A numbered parameter's value: the effect's own index and a normalized
/// value, 0 to 1 (a block's `"3": 0.4`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ParamValue {
    pub index: u32,
    pub value: f64,
}

/// One owner's chain.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OwnedChain {
    pub owner: Owner,
    pub chain: Chain,
}

/// Every owner's chain, in owner order (tracks, inputs, items, master,
/// monitoring).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EffectChains {
    chains: item::SharedList<OwnedChain>,
}

/// A change to one owner's chain: the chain action's own fields and its
/// owner. As JSON `{"action": "bypass_block", "owner": {"track": 1},
/// "layer": "Main", "block": "7", "bypass": true}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EffectsAction {
    pub owner: Owner,
    #[serde(flatten)]
    pub action: ChainAction,
}

/// A block moved out of its chain into another owner's: the one change
/// that spans two chains (old `FxAction::MoveEffect` with a `chain`). As
/// JSON `{"action": "move_block_to_chain", "block": "7", "owner": "master", "at": 0}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum EffectsMove {
    /// Move a block out of its chain into another owner's, its settings kept.
    MoveBlockToChain {
        block: String,
        /// Whose chain it goes into.
        owner: Owner,
        /// Which layer of it; `Main` when not given.
        #[serde(default)]
        layer: Option<String>,
        /// Its place there (0 is first); the end when not given.
        #[serde(default)]
        at: Option<u32>,
    },
}

/// Why an effects action was refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum EffectsError {
    #[error("{owner:?} isn't there to hold effects")]
    NoSuchOwner { owner: Owner },
    #[error("block {block:?}'s id isn't a decimal number")]
    NotABlockNumber { block: String },
    #[error("there's already a block {block} in the project")]
    BlockExists { block: String },
    #[error("{text:?} isn't an effect id (`format:id`)")]
    NotAnEffectId { text: String },
    #[error("{owner:?} has no effects")]
    NoSuchChain { owner: Owner },
    #[error("there's no block {block} in the project")]
    NoSuchBlock { block: String },
    #[error("block {block} isn't an offline block: nothing to analyse")]
    NotOffline { block: String },
    #[error("{from} to {to} isn't a stretch of time")]
    BadRange { from: f64, to: f64 },
    /// A chain's own refusal, written as it is (a tag around it would be a
    /// second `error` beside its own).
    #[error(transparent)]
    #[serde(untagged)]
    Signal(SignalError),
}

/// Reads of the project's chains. As JSON `{"action": "get_chain", "owner": {"track": 1}}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum EffectsQuery {
    /// An owner's chain (old `SIGNAL_CHAIN`).
    GetChain { owner: Owner },
    /// One block (old `signal_block`).
    GetBlock { owner: Owner, layer: String, block: String },
    /// An offline block's analysis, if it has one (old `SIGNAL_ANALYSIS`).
    GetBlockAnalysis { owner: Owner, layer: String, block: String },
    /// Every owner's chain: what an editor showing the whole kit reads
    /// (old `SIGNAL_SESSION`).
    ListChains,
}

/// What a read of the chains answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "answer", rename_all = "snake_case")]
#[expect(
    clippy::large_enum_variant,
    reason = "an answer is built once and sent; boxing a variant would change every caller"
)]
pub enum EffectsAnswer {
    Chain {
        chain: Chain,
    },
    Block {
        block: Block,
        /// An equaliser's bands in words, each with what it is called and
        /// does ("Mud -3 dB at 280 Hz"); nothing for any other block, and
        /// where nobody says it ([`EffectsQuery::answer`] alone).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        bands: Vec<String>,
    },
    Analysis {
        analysis: Option<signal::offline::Analysis>,
    },
    Chains {
        chains: Vec<OwnedChain>,
    },
}

impl EffectsQuery {
    /// The answer from `chains`, or why there is none.
    pub fn answer(&self, chains: &EffectChains) -> Result<EffectsAnswer, EffectsError> {
        let block = |owner: Owner, layer: &str, block: &str| -> Result<Block, EffectsError> {
            let chain = chains.chain(owner).ok_or(EffectsError::NoSuchChain { owner })?;
            let found = chain.layer(layer).ok_or_else(|| SignalError::NoSuchLayer { layer: layer.into() })?;
            found.block(block).cloned().ok_or_else(|| {
                SignalError::NoSuchBlock {
                    layer: layer.into(),
                    block: block.into(),
                }
                .into()
            })
        };
        Ok(match self {
            EffectsQuery::GetChain { owner } => EffectsAnswer::Chain {
                chain: match (chains.chain(*owner), owner) {
                    (Some(chain), _) => chain.clone(),
                    // Every song has these two, with nothing in them at first.
                    (None, Owner::Master) => Chain::serial("master", Vec::new()),
                    (None, Owner::Mastering) => Chain::serial("mastering", Vec::new()),
                    (None, _) => return Err(EffectsError::NoSuchChain { owner: *owner }),
                },
            },
            EffectsQuery::GetBlock { owner, layer, block: id } => EffectsAnswer::Block {
                block: block(*owner, layer, id)?,
                bands: Vec::new(),
            },
            EffectsQuery::GetBlockAnalysis { owner, layer, block: id } => EffectsAnswer::Analysis {
                analysis: block(*owner, layer, id)?.analysis,
            },
            EffectsQuery::ListChains => EffectsAnswer::Chains {
                chains: chains.chains().to_vec(),
            },
        })
    }
}

/// Analysing an offline block over the audio arriving at it (old
/// `SIGNAL_ANALYZE`): asked of whatever renders offline; its result lands
/// in the chain as [`AnalysisRequest::result`], the chain's own
/// `set_block_analysis`. As JSON `{"action": "analyze_block", "owner":
/// {"track": 1}, "layer": "Main", "block": "7", "range": {"from": 0, "to": 30}}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum AnalysisRequest {
    /// Analyse an offline block over the audio arriving at it, and keep the result in its chain.
    AnalyzeBlock {
        owner: Owner,
        layer: String,
        block: String,
        /// The stretch to analyse (re-analysing part keeps the rest);
        /// the whole of what arrives when not given.
        #[serde(default)]
        range: Option<signal::offline::Range>,
        /// The block's analysis settings by name (`consistency`,
        /// `range_db`, `target_db`, `window_s` …).
        #[serde(default)]
        settings: alloc::collections::BTreeMap<String, f64>,
    },
}

impl AnalysisRequest {
    /// What the chains alone refuse: the block must be there and be one
    /// of Signal's offline blocks, the stretch a stretch of time.
    pub fn check(&self, chains: &EffectChains) -> Result<(), EffectsError> {
        let AnalysisRequest::AnalyzeBlock {
            owner,
            layer,
            block,
            range,
            settings,
        } = self;
        let found = EffectsQuery::GetBlock {
            owner: *owner,
            layer: layer.clone(),
            block: block.clone(),
        }
        .answer(chains)?;
        let EffectsAnswer::Block { block: found, .. } = found else {
            unreachable!("a block's read answers a block")
        };
        let offline =
            matches!(&found.kind, signal::BlockKind::Signal(name) if signal::offline::mode_of(name) == signal::offline::Mode::Offline);
        if !offline {
            return Err(EffectsError::NotOffline { block: block.clone() });
        }
        if let Some(range) = range
            && !(range.from.is_finite() && range.to.is_finite() && range.from >= 0.0 && range.to > range.from)
        {
            return Err(EffectsError::BadRange {
                from: range.from,
                to: range.to,
            });
        }
        if let Some(value) = settings.values().find(|v| !v.is_finite()) {
            return Err(SignalError::NotFinite { value: *value }.into());
        }
        Ok(())
    }

    /// Where the analysis lands: the block's own `set_block_analysis`.
    #[must_use]
    pub fn result(&self, analysis: signal::offline::Analysis) -> EffectsAction {
        let AnalysisRequest::AnalyzeBlock { owner, layer, block, .. } = self;
        EffectsAction {
            owner: *owner,
            action: ChainAction::SetBlockAnalysis {
                layer: layer.clone(),
                block: block.clone(),
                analysis: Some(analysis),
            },
        }
    }
}

impl From<SignalError> for EffectsError {
    fn from(why: SignalError) -> EffectsError {
        EffectsError::Signal(why)
    }
}

/// The chain an owner has before anything is put in it: one empty plain
/// layer, named for its owner.
#[must_use]
pub fn new_chain(owner: Owner) -> Chain {
    Chain::serial(owner_name(owner), Vec::new())
}

/// An owner's chain's name: `track 1`, `input 1`, `item 10`, `master`, `monitoring`.
#[must_use]
pub fn owner_name(owner: Owner) -> String {
    match owner {
        Owner::Track(track) => format!("track {}", track.0),
        Owner::Input(track) => format!("input {}", track.0),
        Owner::Item(item) => format!("item {}", item.0),
        Owner::Master => "master".into(),
        Owner::Monitoring => "monitoring".into(),
        Owner::Mastering => "mastering".into(),
    }
}

/// Every block of a chain, in every layer.
fn blocks(chain: &Chain) -> impl Iterator<Item = &Block> {
    chain.lanes.iter().flat_map(|layer| layer.blocks.iter())
}

/// Whether `id` is a block number as the project writes one.
fn is_number(id: &str) -> bool {
    id.parse::<u64>().is_ok_and(|n| alloc::string::ToString::to_string(&n) == id)
}

/// The layer of `chain` when it is **plain**: one layer, nothing but blocks
/// in order (no running macros, routing, hit detection, layer
/// gain or mute), every block id a slot's number. Its blocks are then run
/// one by one, each with the automation of its own parameters; any other
/// chain is run as one, and no parameter in it plays an envelope.
#[must_use]
pub fn plain(chain: &Chain) -> Option<&Layer> {
    chain.plain()
}

/// `chain` without the macro targets that move a block it doesn't have (one
/// person took the block out while another put it on a knob), and without a
/// macro left with none: the chain's effects don't go with them.
fn without_dangling_macros(mut chain: Chain) -> Chain {
    let mut macros = core::mem::take(&mut chain.macros);
    macros.retain_mut(|Macro { targets, .. }| {
        let had = !targets.is_empty();
        // What it moves on another track isn't this chain's to know.
        targets.retain(|target| target.is_outside() || chain.layer(&target.lane).is_some_and(|layer| layer.block(&target.block).is_some()));
        !had || !targets.is_empty()
    });
    chain.macros = macros;
    chain
}

/// `chain` with each block that names a module its layer hasn't got in none
/// (one person took the module apart, or renamed it, while another put the
/// block in it): the chain's effects don't go with it.
fn without_missing_modules(mut chain: Chain) -> Chain {
    for layer in &mut chain.lanes {
        let modules = &layer.modules;
        for block in &mut layer.blocks {
            if block
                .module
                .as_ref()
                .is_some_and(|named| !modules.iter().any(|module| module.id == *named))
            {
                block.module = None;
            }
        }
    }
    chain
}

impl EffectChains {
    /// The chains from whatever a merged document or an importer holds,
    /// kept as the actions would: an owner that's `there`, once (the first);
    /// a macro's targets that are in its chain; a block's module that's in
    /// its layer; a chain that passes
    /// [`Chain::check`] and whose block ids are numbers no earlier chain
    /// has; an owner left with its empty chain has none. A macro's targets on
    /// other tracks are kept while those are there.
    pub fn from_parts(chains: impl IntoIterator<Item = OwnedChain>, there: impl Fn(Owner) -> bool) -> EffectChains {
        let mut out = EffectChains::default();
        let mut taken: BTreeSet<String> = BTreeSet::new();
        for mut owned in chains {
            owned.chain = without_missing_modules(without_dangling_macros(owned.chain));
            if !there(owned.owner) || out.chain(owned.owner).is_some() || owned.chain.check().is_err() {
                continue;
            }
            let ids: Vec<&str> = blocks(&owned.chain).map(|b| b.id.as_str()).collect();
            let unique: BTreeSet<&str> = ids.iter().copied().collect();
            if unique.len() != ids.len() || ids.iter().any(|id| !is_number(id) || taken.contains(*id)) {
                continue;
            }
            taken.extend(ids.iter().map(|id| String::from(*id)));
            if owned.chain != new_chain(owned.owner) {
                out.chains.push(owned);
            }
        }
        out.chains.sort_by_key(|owned| owned.owner);
        out.let_go_of_gone(there);
        out
    }

    /// These with `chain`, loaded from a preset, as `owner`'s. A block whose
    /// number another chain has (the one it was saved from), or another
    /// effect of `owner`'s (whose envelopes it would take), or that has no
    /// number, gets one of its own (`from` or past it), and what names it (a macro, a send of one
    /// of its outputs) names that. The owner keeps its name, and its channels
    /// past what the preset was saved with: they're its track's.
    ///
    /// # Errors
    /// What the chain's own rule refuses.
    pub fn loaded(&self, owner: Owner, mut chain: Chain, from: u64) -> Result<EffectChains, EffectsError> {
        let others = self.chains.iter().filter(|owned| owned.owner != owner);
        let mut taken: BTreeSet<String> = others
            .flat_map(|owned| blocks(&owned.chain))
            .map(|block| block.id.clone())
            .collect();
        let every = self.chains.iter().flat_map(|owned| blocks(&owned.chain)).chain(blocks(&chain));
        let mut next = every
            .filter_map(|block| block.id.parse::<u64>().ok())
            .max()
            .unwrap_or(0)
            .saturating_add(1)
            .max(from);
        let own = self.chain(owner).into_iter().flat_map(|own| &own.lanes);
        let own: BTreeMap<&str, (&str, &signal::BlockKind)> = own
            .flat_map(|layer| {
                let named = layer.blocks.iter();
                named.map(move |block| (block.id.as_str(), (layer.name.as_str(), &block.kind)))
            })
            .collect();
        // Where one layer's preset is loaded into another layer of its own
        // chain, both have its numbers: they stay with the blocks that are there.
        let staying: BTreeSet<String> = own
            .iter()
            .filter(|(id, (layer, _))| chain.layer(layer).is_some_and(|layer| layer.block(id).is_some()))
            .map(|(id, _)| String::from(*id))
            .collect();
        // Each renumbered block, by its layer and what it was called there.
        let mut renumbered: BTreeMap<(String, String), String> = BTreeMap::new();
        let incoming: BTreeSet<String> = blocks(&chain).map(|block| block.id.clone()).collect();
        for layer in &mut chain.lanes {
            let previous = self.chain(owner).and_then(|chain| chain.layer(&layer.name));
            for (place, block) in layer.blocks.iter_mut().enumerate() {
                let same = own.get(block.id.as_str()).is_none_or(|(at, kind)| {
                    kind.processor() == block.kind.processor() && (*at == layer.name || !staying.contains(&block.id))
                });
                if same && is_number(&block.id) && taken.insert(block.id.clone()) {
                    continue;
                }
                // A preset from another track was numbered here already.
                // Never borrow the number of another incoming block.
                let existing = previous.and_then(|lane| lane.blocks.get(place)).filter(|was| {
                    was.kind.processor() == block.kind.processor()
                        && !own.contains_key(block.id.as_str())
                        && !incoming.contains(&was.id)
                        && !taken.contains(&was.id)
                });
                let id = if let Some(was) = existing {
                    was.id.clone()
                } else {
                    let id = alloc::string::ToString::to_string(&next);
                    next += 1;
                    id
                };
                taken.insert(id.clone());
                let was = core::mem::replace(&mut block.id, id.clone());
                renumbered.insert((layer.name.clone(), was), id);
            }
            for port in layer.sends.iter_mut().filter_map(|send| send.port.as_mut()) {
                if let Some(id) = renumbered.get(&(layer.name.clone(), port.block.clone())) {
                    port.block.clone_from(id);
                }
            }
        }
        let own = |target: &signal::MacroTarget| renumbered.get(&(target.lane.clone(), target.block.clone()));
        for knob in &mut chain.macros {
            knob.renumber(|id| renumbered.iter().find(|((_, was), _)| was == id).map(|(_, now)| now.clone()));
            for target in knob.targets.iter_mut().filter(|target| !target.is_outside()) {
                if let Some(id) = own(target) {
                    target.block.clone_from(id);
                }
            }
        }
        // The tracks it moved where it was saved aren't this owner's.
        chain.retarget_outside(|target| target.on.is_none());
        let was = self.chain(owner).cloned().unwrap_or_else(|| new_chain(owner));
        chain.name = was.name;
        (chain.inputs, chain.outputs) = (chain.inputs.max(was.inputs), chain.outputs.max(was.outputs));
        chain.check()?;
        let others = self.chains.iter().filter(|owned| owned.owner != owner).cloned();
        Ok(EffectChains::from_parts(others.chain([OwnedChain { owner, chain }]), |_| true))
    }

    /// No macro of another chain moves `block` any more.
    fn let_go_of(&mut self, block: &str) {
        self.let_go_where(|target| target.block == block);
    }

    /// No macro moves something outside its chain that `is_gone`.
    fn let_go_where(&mut self, is_gone: impl Fn(&signal::MacroTarget) -> bool) {
        let is_gone = |target: &signal::MacroTarget| target.is_outside() && is_gone(target);
        for at in 0..self.chains.len() {
            if self.chains[at].chain.macros.iter().flat_map(|knob| &knob.targets).any(is_gone) {
                self.chains[at].chain.retarget_outside(|target| !is_gone(target));
            }
        }
    }

    /// The block `id` of `owner`'s chain.
    fn block_named(&self, owner: Owner, id: &str) -> Option<&Block> {
        blocks(self.chain(owner)?).find(|block| block.id == id)
    }

    /// No macro moves what isn't there any more on another track: the number
    /// of an effect taken out is given to the next one put in.
    fn let_go_of_gone(&mut self, there: impl Fn(Owner) -> bool) {
        let outside = |knob: &Macro| knob.targets.iter().any(signal::MacroTarget::is_outside);
        if !self.chains.iter().any(|owned| owned.chain.macros.iter().any(outside)) {
            return;
        }
        let ids: BTreeSet<String> = self
            .chains
            .iter()
            .flat_map(|owned| blocks(&owned.chain))
            .map(|block| block.id.clone())
            .collect();
        let is_there = |target: &signal::MacroTarget| {
            if target.is_strip() {
                target.on.is_none_or(|on| there(on.into()))
            } else {
                ids.contains(&target.block)
            }
        };
        self.let_go_where(|target| !is_there(target));
    }

    /// Every owner's chain, in owner order.
    #[must_use]
    pub fn chains(&self) -> &[OwnedChain] {
        &self.chains
    }

    /// The chain `owner` has, if it has one.
    #[must_use]
    pub fn chain(&self, owner: Owner) -> Option<&Chain> {
        self.chains.iter().find(|owned| owned.owner == owner).map(|owned| &owned.chain)
    }

    /// The block numbered `id`, with its owner and layer: what an old slot
    /// list's `slot(id)` was.
    #[must_use]
    pub fn block(&self, id: u64) -> Option<(Owner, &str, &Block)> {
        let id = alloc::string::ToString::to_string(&id);
        self.chains.iter().find_map(|owned| {
            owned.chain.lanes.iter().find_map(|layer| {
                layer
                    .blocks
                    .iter()
                    .find(|b| b.id == id)
                    .map(|b| (owned.owner, layer.name.as_str(), b))
            })
        })
    }

    /// Without the chains of owners that aren't `there` any more, and with no
    /// macro of another that moves their effects: their numbers are given out
    /// again.
    #[must_use]
    pub fn with_owners(&self, there: impl Fn(Owner) -> bool) -> EffectChains {
        let mut next = EffectChains {
            chains: self.chains.kept(|owned| there(owned.owner)),
        };
        let gone = self.chains.iter().filter(|owned| !there(owned.owner));
        for block in gone.flat_map(|owned| blocks(&owned.chain)) {
            next.let_go_of(&block.id);
        }
        next
    }

    /// Without the macros' hold on the strip of `track`, which is gone: its
    /// number is given out again.
    #[must_use]
    pub fn without_track(&self, track: track::TrackId) -> EffectChains {
        let mut next = self.clone();
        next.let_go_where(|target| target.is_strip() && target.on.is_some_and(|on| Owner::from(on) == Owner::Track(track)));
        next
    }

    /// The chains after a block moved into another owner's chain: taken
    /// out of its own (as `remove_block` does) and put in the other (as
    /// `add_block` does), or neither and why.
    pub fn move_block(&self, action: &EffectsMove, there: impl Fn(Owner) -> bool) -> Result<EffectChains, EffectsError> {
        let EffectsMove::MoveBlockToChain { block, owner, layer, at } = action;
        let (from, from_layer, moved) = self
            .chains
            .iter()
            .find_map(|owned| {
                owned.chain.lanes.iter().find_map(|l| {
                    l.blocks
                        .iter()
                        .find(|b| b.id == *block)
                        .map(|b| (owned.owner, l.name.clone(), b.clone()))
                })
            })
            .ok_or_else(|| SignalError::NoSuchBlock {
                layer: String::from(signal::MAIN),
                block: block.clone(),
            })?;
        let taken = self.apply(
            &EffectsAction {
                owner: from,
                action: ChainAction::RemoveBlock {
                    layer: from_layer,
                    block: block.clone(),
                },
            },
            &there,
        )?;
        let mut next = taken.apply(
            &EffectsAction {
                owner: *owner,
                action: ChainAction::AddBlock {
                    layer: layer.clone().unwrap_or_else(|| String::from(signal::MAIN)),
                    block: moved,
                    at: *at,
                },
            },
            &there,
        )?;
        // It was only gone in between: a folder's macro moves it where it is.
        for at in 0..next.chains.len() {
            let owned = &next.chains[at];
            let was = self
                .chain(owned.owner)
                .filter(|was| owned.owner != from && was.macros != owned.chain.macros);
            if let Some(was) = was {
                next.chains[at].chain.macros.clone_from(&was.macros);
            }
        }
        Ok(next)
    }

    /// The chains after `action`, or why it's refused: the owner must be
    /// `there`; the chain's own rule ([`Chain::apply`]); then every block's
    /// id a decimal number no other block in the project has, in another
    /// chain or in another layer of this one ([`EffectChains::from_parts`]
    /// would leave the whole chain out).
    pub fn apply(&self, action: &EffectsAction, there: impl Fn(Owner) -> bool) -> Result<EffectChains, EffectsError> {
        let owner = action.owner;
        if !there(owner) {
            return Err(EffectsError::NoSuchOwner { owner });
        }
        let now = self.chain(owner).cloned().unwrap_or_else(|| new_chain(owner));
        let chain = now.apply(&action.action)?;
        let mut taken: BTreeSet<&str> = self
            .chains
            .iter()
            .filter(|owned| owned.owner != owner)
            .flat_map(|owned| blocks(&owned.chain).map(|b| b.id.as_str()))
            .collect();
        for block in blocks(&chain) {
            if !is_number(&block.id) {
                return Err(EffectsError::NotABlockNumber { block: block.id.clone() });
            }
            if !taken.insert(block.id.as_str()) {
                return Err(EffectsError::BlockExists { block: block.id.clone() });
            }
        }
        let mut next = self.clone();
        // Another effect under a number that's there isn't what a folder's
        // macro moved.
        if let ChainAction::ReplaceBlock { block, .. } = &action.action {
            next.let_go_of(block);
        }
        match next.chains.iter().position(|owned| owned.owner == owner) {
            Some(at) if chain == new_chain(owner) => {
                next.chains.remove(at);
            }
            Some(at) => next.chains[at].chain = chain,
            None if chain == new_chain(owner) => {}
            None => {
                let at = next.chains.partition_point(|other| other.owner < owner);
                next.chains.insert(at, OwnedChain { owner, chain });
            }
        }
        // Only of what left with this: one that isn't there yet may come with
        // the next edit of the same step.
        let left: Vec<&Block> = blocks(&now).filter(|block| next.block_named(owner, &block.id).is_none()).collect();
        for block in left {
            next.let_go_of(&block.id);
        }
        Ok(next)
    }
}

/// The JSON Schema of [`EffectsAction`].
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(EffectsAction)
}

pub mod old;
pub mod slots;

#[cfg(test)]
mod slots_tests;
#[cfg(test)]
mod tests;
