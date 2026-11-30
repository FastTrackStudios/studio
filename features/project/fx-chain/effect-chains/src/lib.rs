//! The project's effects as signal chains: each owner `fx-chain` knows (a
//! track, a track's input, an item, the master, the monitoring chain) has
//! one [`signal::Chain`], and the project keeps the rule a chain can't
//! see: **every block's id is a decimal number, unique across every chain
//! in the project** (an `fx-chain` slot's id, so automation, snapshots and
//! surfaces still name an effect's parameter `Holder::Slot(id)`).
//!
//! - [`EffectChains`]: the chains by owner, in order; [`EffectChains::from_parts`]
//!   keeps what the actions would.
//! - [`EffectsAction`]: a [`signal::ChainAction`] on one owner's chain;
//!   [`EffectChains::apply`] and [`EffectsError`].
//!
//! A flat chain (one plain layer) is exactly an `fx-chain` slot list, both
//! ways (`signal-fx-chain`'s `chains_of` and `fx_chains_of`); a chain can
//! also hold layers, modules, macros and the rest, which slots can't.
//! Moving a block into another owner's chain is a remove and an add.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{collections::BTreeSet, format, string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use signal::{Block, Chain, ChainAction, SignalError};

/// Who a chain belongs to: `fx-chain`'s owners.
pub type Owner = fx_chain::Chain;

/// One owner's chain.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OwnedChain {
    pub owner: Owner,
    pub chain: Chain,
}

/// Every owner's chain, in owner order (tracks, inputs, items, master,
/// monitoring), as `fx-chain` keeps them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EffectChains {
    chains: Vec<OwnedChain>,
}

/// A change to one owner's chain. As JSON `{"owner": {"track": 1},
/// "action": {"action": "bypass_block", "layer": "Main", "block": "7", "bypass": true}}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EffectsAction {
    pub owner: Owner,
    pub action: ChainAction,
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
    #[error(transparent)]
    Signal(SignalError),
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

impl EffectChains {
    /// The chains from whatever a merged document or an importer holds,
    /// kept as the actions would: an owner that's `there`, once (the first);
    /// a chain that passes [`Chain::check`] and whose block ids are numbers
    /// no earlier chain has; an owner left with its empty chain has none.
    pub fn from_parts(chains: impl IntoIterator<Item = OwnedChain>, there: impl Fn(Owner) -> bool) -> EffectChains {
        let mut out = EffectChains::default();
        let mut taken: BTreeSet<String> = BTreeSet::new();
        for owned in chains {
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
        out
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

    /// The block numbered `id`, with its owner and layer: what `fx-chain`'s
    /// `slot(id)` was.
    #[must_use]
    pub fn block(&self, id: u64) -> Option<(Owner, &str, &Block)> {
        let id = alloc::string::ToString::to_string(&id);
        self.chains.iter().find_map(|owned| {
            owned
                .chain
                .lanes
                .iter()
                .find_map(|layer| layer.blocks.iter().find(|b| b.id == id).map(|b| (owned.owner, layer.name.as_str(), b)))
        })
    }

    /// Without the chains of owners that aren't `there` any more.
    #[must_use]
    pub fn with_owners(&self, there: impl Fn(Owner) -> bool) -> EffectChains {
        EffectChains {
            chains: self.chains.iter().filter(|owned| there(owned.owner)).cloned().collect(),
        }
    }

    /// The chains after `action`, or why it's refused: the owner must be
    /// `there`; the chain's own rule ([`Chain::apply`]); then every block's
    /// id a decimal number no other block in the project has.
    pub fn apply(&self, action: &EffectsAction, there: impl Fn(Owner) -> bool) -> Result<EffectChains, EffectsError> {
        let owner = action.owner;
        if !there(owner) {
            return Err(EffectsError::NoSuchOwner { owner });
        }
        let now = self.chain(owner).cloned().unwrap_or_else(|| new_chain(owner));
        let chain = now.apply(&action.action)?;
        let others: BTreeSet<&str> = self
            .chains
            .iter()
            .filter(|owned| owned.owner != owner)
            .flat_map(|owned| blocks(&owned.chain).map(|b| b.id.as_str()))
            .collect();
        for block in blocks(&chain) {
            if !is_number(&block.id) {
                return Err(EffectsError::NotABlockNumber { block: block.id.clone() });
            }
            if others.contains(block.id.as_str()) {
                return Err(EffectsError::BlockExists { block: block.id.clone() });
            }
        }
        let mut next = self.clone();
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
        Ok(next)
    }
}

/// The JSON Schema of [`EffectsAction`].
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(EffectsAction)
}

#[cfg(test)]
mod tests;
