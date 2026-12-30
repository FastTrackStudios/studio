//! Which effects there are and which parameters each has, asked before a
//! new request puts one in a chain.
//!
//! A chain is a contract's: it holds any name, so a misspelt kind or
//! parameter would be kept and do nothing. Whether a name means anything
//! here is the registry's to say ([`BuiltIns`]), and only of a request
//! made now: a session keeps what it was saved with, and
//! what a chain already holds stays when the chain is written again
//! ([`Vocabulary::check`] compares block by block, by id).
//!
//! Never refused: a plug-in (a session may name one this machine lacks)
//! and its parameters; a parameter's old name the chain still reads; a
//! parameter of an algorithm this machine doesn't have; anything at all in
//! an app with no effects of its own ([`NoBuiltIns`](crate::NoBuiltIns)).

use std::collections::HashSet;

use effect_chains::{EffectChains, EffectsAction, EffectsError};
use project_graph::effects::numbered;
use signal::{Block, BlockKind, Chain, ChainAction, SignalError};

use crate::BuiltIns;

/// How many near names a refusal gives.
const NEAREST: usize = 5;

/// The effects an engine has, for one check.
pub struct Vocabulary<'a> {
    pub built_ins: &'a dyn BuiltIns,
    /// The engine's own beside them, whose parameters are numbered as they
    /// are run (`signal`, `gain`).
    pub own: &'a [&'a str],
    /// Whether the plug-in host has a built-in of this name.
    pub hosted: &'a dyn Fn(&str) -> bool,
    /// What a block of the engine's own holds in its state.
    pub holds: &'a dyn Fn(&Block) -> Holds,
}

/// What a Signal fx's state is.
#[derive(Debug, Clone, PartialEq)]
pub enum Holds {
    /// Neither of the others.
    Nothing,
    /// The one chain it runs, its parameters numbered as that chain's are.
    Chain(Chain),
    /// A rig's patches, each by its id: its one parameter is which plays.
    Patches(Vec<(String, Chain)>),
}

impl Holds {
    /// The chains in it, each with its name.
    fn chains(self) -> Vec<(String, Chain)> {
        match self {
            Holds::Nothing => Vec::new(),
            Holds::Chain(chain) => vec![(String::new(), chain)],
            Holds::Patches(patches) => patches,
        }
    }
}

impl Vocabulary<'_> {
    /// Refuse what `action` would add to `chains` that names no effect or
    /// no parameter there is.
    ///
    /// # Errors
    /// [`SignalError::NoSuchEffect`] or [`SignalError::UnknownParameter`].
    pub fn check(&self, chains: &EffectChains, action: &EffectsAction) -> Result<(), EffectsError> {
        if self.built_ins.names().is_empty() {
            return Ok(());
        }
        let chain = chains.chain(action.owner);
        // The block an action names, if it's there (if not, the chain's own rule says so).
        let there = |layer: &str, block: &str| chain.and_then(|chain| chain.layer(layer)).and_then(|layer| layer.block(block));
        match &action.action {
            ChainAction::AddBlock { block, .. } => self.block(block, None, "")?,
            ChainAction::AddLayer { layer, .. } => {
                for block in &layer.blocks {
                    self.block(block, None, "")?;
                }
            }
            ChainAction::ReplaceChain { chain: new } => self.chain(new, chain, "")?,
            ChainAction::ReplaceBlock {
                layer, block, kind, state, ..
            } => {
                let mut new = Block::new(block.clone(), kind.clone());
                new.state.clone_from(state);
                self.block(&new, there(layer, block), "")?;
            }
            ChainAction::SetBlockState { layer, block, state } => {
                if let Some(before) = there(layer, block) {
                    let mut new = Block::new(block.clone(), before.kind.clone());
                    new.state.clone_from(state);
                    self.block(&new, Some(before), "")?;
                }
            }
            ChainAction::SetBlockParameter {
                layer, block, parameter, ..
            } => {
                if let Some(block) = there(layer, block) {
                    self.parameter(block, parameter, "")?;
                }
            }
            ChainAction::EditBlock { layer, block, changes, .. } => {
                if let Some(block) = there(layer, block) {
                    for (parameter, _) in changes {
                        self.parameter(block, parameter, "")?;
                    }
                }
            }
            ChainAction::AssignMacro { target, .. } => {
                // (Its switch is one of every effect.)
                if let Some(block) = there(&target.lane, &target.block).filter(|_| target.param != signal::BYPASS) {
                    self.parameter(block, &target.param, "")?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Each value `block` holds that nothing here takes: a song file written
    /// by hand, or by a newer version. It is kept, and does nothing.
    #[must_use]
    pub fn unread(&self, block: &Block) -> Vec<SignalError> {
        if self.built_ins.names().is_empty() || self.kind(block, "").is_err() {
            return Vec::new();
        }
        let BlockKind::Signal(name) = &block.kind else {
            return Vec::new();
        };
        // What it has is worked out once for all its values: an EQ holds
        // hundreds of them, of hundreds.
        let Some(has) = self.parameters(block) else {
            return Vec::new();
        };
        let known: HashSet<&str> = has.iter().map(String::as_str).collect();
        block
            .params
            .keys()
            .filter(|key| numbered(key).is_some() || !known.contains(key.as_str()))
            .filter_map(|key| self.among(&has, block, name, key, "").err())
            .collect()
    }

    /// `new`, but for what `before` holds already. `inside`: where it is,
    /// before a block's id.
    fn chain(&self, new: &Chain, before: Option<&Chain>, inside: &str) -> Result<(), SignalError> {
        let was = |id: &str| before.and_then(|chain| chain.lanes.iter().find_map(|layer| layer.block(id)));
        for block in new.lanes.iter().flat_map(|layer| &layer.blocks) {
            self.block(block, was(&block.id), inside)?;
        }
        for target in new.macros.iter().flat_map(|knob| &knob.targets) {
            let Some(block) = new.layer(&target.lane).and_then(|layer| layer.block(&target.block)) else {
                continue;
            };
            // Kept with the block it moves: on another in its place, it is asked again.
            let kept = was(&block.id).is_some_and(|was| runs_the_same(was, block))
                && before.is_some_and(|chain| {
                    chain
                        .macros
                        .iter()
                        .flat_map(|knob| &knob.targets)
                        .any(|old| (&old.lane, &old.block, &old.param) == (&target.lane, &target.block, &target.param))
                });
            if !kept && target.param != signal::BYPASS {
                self.parameter(block, &target.param, inside)?;
            }
        }
        Ok(())
    }

    fn block(&self, new: &Block, before: Option<&Block>, inside: &str) -> Result<(), SignalError> {
        let before = before.filter(|before| before.kind == new.kind);
        if before.is_none() {
            self.kind(new, inside)?;
        }
        // A value it has already, on what it runs already, is written again
        // as it is; a new one, or one changed, is asked as setting it is.
        let kept = before.filter(|before| runs_the_same(before, new));
        for (key, value) in &new.params {
            if kept.is_none_or(|kept| kept.params.get(key) != Some(value)) {
                self.parameter(new, key, inside)?;
            }
        }
        if let Some(fallback) = &new.fallback {
            self.block(fallback, before.and_then(|before| before.fallback.as_deref()), inside)?;
        }
        let held = before.map(|before| (self.holds)(before).chains()).unwrap_or_default();
        for (name, chain) in (self.holds)(new).chains() {
            let was = held.iter().find(|(other, _)| *other == name).map(|(_, chain)| chain);
            self.chain(&chain, was, &format!("{inside}{}/{name}/", new.id).replace("//", "/"))?;
        }
        Ok(())
    }

    /// Whether something here makes a block of `kind`: always so of a
    /// plug-in, which another machine may have.
    fn knows(&self, kind: &BlockKind) -> bool {
        match kind {
            BlockKind::Plugin(_) => true,
            BlockKind::Signal(name) => self.kinds().contains(&name.as_str()) || self.built_ins.takes(name).is_some() || (self.hosted)(name),
        }
    }

    /// Every kind there is, for a refusal to name.
    fn kinds(&self) -> Vec<&str> {
        let mut kinds: Vec<&str> = self.built_ins.names();
        kinds.extend(self.built_ins.chain_names());
        kinds.extend(self.own);
        kinds.sort_unstable();
        kinds.dedup();
        kinds
    }

    fn kind(&self, block: &Block, inside: &str) -> Result<(), SignalError> {
        if self.knows(&block.kind) {
            return Ok(());
        }
        let kind = block.kind.to_string();
        let kinds = self.kinds();
        let near = nearest(&kind, &kinds);
        Err(SignalError::NoSuchEffect {
            block: format!("{inside}{}", block.id),
            kind,
            nearest: if near.is_empty() {
                kinds.into_iter().map(str::to_owned).collect()
            } else {
                near
            },
        })
    }

    fn parameter(&self, block: &Block, key: &str, inside: &str) -> Result<(), SignalError> {
        let BlockKind::Signal(name) = &block.kind else { return Ok(()) };
        self.kind(block, inside)?;
        // Hit timing is read by the MIDI player before notes reach the sampler.
        if project_graph::hit_group(block).is_some() && key.strip_prefix("align_ms_").is_some_and(|pad| pad.parse::<u8>().is_ok()) {
            return Ok(());
        }
        let Some(has) = self.parameters(block) else { return Ok(()) };
        self.among(&has, block, name, key, inside)
    }

    /// Refuse `key` when `block`, a `name` with the parameters `has`, takes
    /// no such value.
    fn among(&self, has: &[String], block: &Block, name: &str, key: &str, inside: &str) -> Result<(), SignalError> {
        let there = match numbered(key) {
            Some(place) => self.numbered(block, name, has.len()).is_none_or(|count| (place as usize) < count),
            None => has.iter().any(|each| each == key) || self.built_ins.reads_old(name, block.algorithm.as_deref(), key),
        };
        if there {
            return Ok(());
        }
        let names: Vec<&str> = has.iter().map(String::as_str).collect();
        Err(SignalError::UnknownParameter {
            block: format!("{inside}{}", block.id),
            kind: name.to_owned(),
            parameter: key.to_owned(),
            nearest: nearest(key, &names).into(),
            has: folded(&names).into(),
        })
    }

    /// How many parameters `block`, a `name`, has by number: its contract's
    /// list, else the `named` it has in a chain; the engine's own as they
    /// run. `None`: nobody here can say.
    fn numbered(&self, block: &Block, name: &str, named: usize) -> Option<usize> {
        if !self.own.contains(&name) {
            return Some(self.built_ins.parameters(name).map_or(named, |contract| contract.len()));
        }
        match (self.holds)(block) {
            Holds::Patches(_) => Some(1),
            Holds::Chain(chain) => self.built_ins.chain_numbered(&chain),
            // A signal block that stands alone runs in a chain of it.
            Holds::Nothing if named > 0 => self.built_ins.chain_numbered(&Chain::serial(name, vec![Block::signal(name, name)])),
            Holds::Nothing => Some(0),
        }
    }

    /// The names `block` takes values by: its contract's and its chain
    /// form's, or its algorithm's alone when it's on one. `None`: nobody
    /// here can say (an algorithm not on this machine, the host's own).
    fn parameters(&self, block: &Block) -> Option<Vec<String>> {
        let BlockKind::Signal(name) = &block.kind else { return None };
        let algorithm = block.algorithm.as_deref();
        let in_a_chain = self.built_ins.chain_parameters(name, algorithm);
        if algorithm.is_some() {
            return in_a_chain.map(|names| names.into_iter().map(str::to_owned).collect());
        }
        let contract = self.built_ins.parameters(name);
        if contract.is_none() && in_a_chain.is_none() {
            if self.own.contains(&name.as_str()) {
                return Some(match (self.holds)(block) {
                    Holds::Patches(_) => vec![signal::PATCH.to_owned()],
                    Holds::Chain(_) | Holds::Nothing => Vec::new(),
                });
            }
            // One of the app's with no parameters (the guide), else the host's.
            return self.built_ins.takes(name).map(|_| Vec::new());
        }
        let mut names: Vec<String> = contract
            .iter()
            .flat_map(|list| list.iter().map(|parameter| signal::parameter_key(&parameter.id)))
            .collect();
        for other in in_a_chain.into_iter().flatten() {
            if !names.iter().any(|name| name == other) {
                names.push(other.to_owned());
            }
        }
        Some(names)
    }
}

/// Whether two blocks run the same thing, so take the same parameters.
fn runs_the_same(a: &Block, b: &Block) -> bool {
    a.kind == b.kind && a.algorithm == b.algorithm
}

/// The names in `there` that read like `name`, nearest first: one holding
/// the other, else a few letters' edit away.
fn nearest(name: &str, there: &[&str]) -> Vec<String> {
    let asked = name.to_lowercase();
    if asked.is_empty() {
        return Vec::new();
    }
    let most = (asked.chars().count() / 3).max(2);
    let mut near: Vec<(usize, usize, &str)> = there
        .iter()
        .filter_map(|other| {
            let lower = other.to_lowercase();
            let edits = edit_distance(&asked, &lower);
            let holds = lower.contains(&asked) || (lower.len() > 1 && asked.contains(&lower));
            (holds || edits <= most).then_some((if holds { 0 } else { edits }, edits, *other))
        })
        .collect();
    near.sort_unstable();
    near.into_iter().take(NEAREST).map(|(_, _, name)| name.to_owned()).collect()
}

/// Levenshtein distance between `a` and `b`, by character.
fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (above + 1).min(row[j] + 1).min(diagonal + usize::from(ca != *cb));
            diagonal = above;
        }
    }
    row[b.len()]
}

/// `names` with each family that differs by one number written once, by
/// its first and last (`freq_1…freq_24`), at its first's place: an EQ has
/// hundreds.
fn folded(names: &[&str]) -> Vec<String> {
    let stem = |name: &str| -> Option<(String, String)> {
        let start = name.find(|c: char| c.is_ascii_digit())?;
        let digits = name[start..].find(|c: char| !c.is_ascii_digit()).unwrap_or(name.len() - start);
        Some((name[..start].to_owned(), name[start + digits..].to_owned()))
    };
    struct Family<'n> {
        stem: Option<(String, String)>,
        first: &'n str,
        last: &'n str,
    }
    let mut families: Vec<Family<'_>> = Vec::new();
    for &name in names {
        let stem = stem(name);
        match families.iter_mut().find(|family| stem.is_some() && family.stem == stem) {
            Some(family) => family.last = name,
            None => families.push(Family {
                stem,
                first: name,
                last: name,
            }),
        }
    }
    let written = |family: Family<'_>| {
        if family.first == family.last {
            family.first.to_owned()
        } else {
            format!("{}…{}", family.first, family.last)
        }
    };
    families.into_iter().map(written).collect()
}

#[cfg(test)]
mod tests;
