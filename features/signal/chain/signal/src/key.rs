//! What a block listens to besides its own input: its [`key`](Block::key),
//! and the parameters of Signal's own effects that tell one to listen to it.
//!
//! An effect of ours listens to itself until it's told to listen to its key
//! ([`Block::key_switches`]). Told to with nothing feeding the key, it hears
//! silence: a gate never opens. So whoever keys an effect, lets go of its
//! key or puts its settings back asks here which parameters those are.
//!
//! The names and places are the processors' own (a test of
//! `mixer-view-model`, which knows them, holds them equal), written here so
//! the chain's contract needs no processor's.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

use plugin_host::Format;

use crate::block::Block;

/// Our effects that take a key, as the engine's built-ins say (`key_in`).
const OURS: [&str; 5] = ["gate", "eq", "comp", "de-esser", "saturation"];

/// A parameter that says what its effect listens to, 1 its key and 0 itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeySwitch {
    pub name: String,
    /// Its place in the effect's list.
    pub place: usize,
}

impl KeySwitch {
    fn new(name: impl Into<String>, place: usize) -> Self {
        Self { name: name.into(), place }
    }

    /// Whether `block` has it on. A song from before effects kept names has
    /// it under its place, which counts while nothing is said under its name
    /// (as in [`Block::held`]; from 0 to 1, a switch is the same there).
    #[must_use]
    pub fn is_on(&self, block: &Block) -> bool {
        let value = block.params.get(&self.name).or_else(|| block.params.get(&self.place.to_string()));
        value.is_some_and(|value| *value >= 0.5)
    }
}

impl Block {
    /// Whether it may be keyed: ours by name; a hosted plug-in is asked
    /// nothing here, and one without a sidechain plays on as it was.
    #[must_use]
    pub fn takes_a_key(&self) -> bool {
        let id = self.kind.processor();
        id.format != Format::BuiltIn || OURS.contains(&id.id.as_str())
    }

    /// The parameters that say whether it listens to its key. The saturator
    /// has none: its key is one of the things its modulation follows. The
    /// places stay: the effects' lists only grow at their ends.
    #[must_use]
    pub fn key_switches(&self) -> Vec<KeySwitch> {
        let bands = |id: &'static str, count: usize, first: usize, apart: usize| {
            (0..count).map(move |band| KeySwitch::new(format!("{id}_{}", band + 1), first + band * apart))
        };
        let id = self.kind.processor();
        match id.id.as_str() {
            _ if id.format != Format::BuiltIn => Vec::new(),
            "comp" => core::iter::once(KeySwitch::new("scsrc", 64))
                .chain(bands("mb_scsrc", 6, 86, 15))
                .collect(),
            "gate" => vec![KeySwitch::new("key", 8), KeySwitch::new("sidechain", 14)],
            "de-esser" => vec![KeySwitch::new("key", 10)],
            "eq" => bands("dynkey", 24, 73, 21).collect(),
            _ => Vec::new(),
        }
    }

    /// The channels of its track its key names (`sidechain:5-6`), if it
    /// names any: the first, counted from 0, and how many.
    #[must_use]
    pub fn key_channels(&self) -> Option<(u32, u32)> {
        let (first, last) = self.key.as_deref()?.strip_prefix("sidechain:")?.split_once('-')?;
        let (first, last) = (first.parse::<u32>().ok()?, last.parse::<u32>().ok()?);
        (1 <= first && first <= last).then(|| (first - 1, last - first + 1))
    }

    /// Whether its key is a layer of its own chain, not what's sent to its
    /// track.
    #[must_use]
    pub fn keyed_by_a_layer(&self) -> bool {
        self.key.as_deref().is_some_and(|key| !key.starts_with("sidechain"))
    }
}
