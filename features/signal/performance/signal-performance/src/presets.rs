//! Block presets: a block's parameters (and whether it's on), saved by
//! name per kind of block; module presets: the blocks a module (Time,
//! Drive, Amp…) sets, saved by name per module. The files are
//! `signal-performance-store`'s.

use alloc::{borrow::ToOwned, collections::BTreeMap, string::String, vec::Vec};

use serde::{Deserialize, Serialize};

/// What a block preset holds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BlockPreset {
    /// Values by parameter key, plain.
    #[serde(default)]
    pub params: BTreeMap<String, f64>,
    #[serde(default)]
    pub bypass: bool,
}

/// What a module preset holds: the blocks the module sets, in chain
/// order, each with the id it takes in a patch, its kind, values and
/// on/off (a capture's path in `state`, an IR's in `asset`). Applied to a
/// patch, a block of the same id takes them; one the patch hasn't is added.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ModulePreset {
    #[serde(default)]
    pub blocks: Vec<signal::Block>,
}

/// A patch's link to a module preset: module `module` (`Time`, `Amp`…),
/// preset `preset` (`Rhythmic · Eighth`). A linked preset is laid on the
/// patch each time its profile is read, so a better preset makes every
/// patch that links it better.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleLink {
    pub module: String,
    pub preset: String,
}

/// The blocks module `module` owns in a patch (a preset of it may set
/// only some: the rest are bypassed). None: a module that owns only what
/// its preset says.
#[must_use]
pub fn module_blocks(module: &str) -> &'static [&'static str] {
    match module.trim().to_ascii_lowercase().as_str() {
        "amp" => &["amp", "cab", "amp-r"],
        "drive" => &["drive-1", "drive-2"],
        "time" => &["delay", "delay2", "verb", "verb2"],
        "delay" => &["delay", "delay2"],
        "reverb" => &["verb", "verb2"],
        "modulation" => &["chorus"],
        _ => &[],
    }
}

/// Where a block of id `id` goes in a one-lane patch: the guitar chain's
/// order (gate, captures, chorus, delays, reverbs). One the order hasn't
/// goes before the limiter, which nothing may pass by.
pub(crate) fn rank(id: &str) -> usize {
    const ORDER: [&str; 36] = [
        "input",
        "transpose",
        "gate",
        "precomp",
        "swell",
        "pitch",
        "harmonizer",
        "filter",
        "volume",
        "boost-pedal",
        "drive-1",
        "drive-2",
        "drive-3",
        "drive",
        "premod",
        "predelay",
        "premotion",
        "spring",
        "amp",
        "cab",
        "amp-r",
        "amp2",
        "ampeq",
        "comp",
        "trem",
        "vibrato",
        "rotary",
        "chorus",
        "flanger",
        "phaser",
        "delay",
        "delay2",
        "verb",
        "verb2",
        "boost",
        "mastereq",
    ];
    match id {
        "limit" => ORDER.len() + 1,
        _ => ORDER.iter().position(|each| *each == id).unwrap_or(ORDER.len()),
    }
}

/// Module `module`'s preset `preset` on `chain`: each of its blocks takes
/// the place of the chain's block of the same id in whichever lane holds
/// it (the id and place kept), or is added to the first lane where it
/// goes; a block the module owns that the preset doesn't set is bypassed
/// (an amp capture with its cab in it leaves no cab playing). The ids
/// set, in order.
pub fn apply_module(chain: &mut signal::Chain, module: &str, preset: &ModulePreset) -> Vec<String> {
    let mut changed = Vec::new();
    for from in &preset.blocks {
        let here = chain
            .lanes
            .iter_mut()
            .find_map(|lane| lane.blocks.iter_mut().find(|block| block.id == from.id));
        match here {
            Some(here) => {
                let id = here.id.clone();
                *here = signal::Block { id, ..from.clone() };
            }
            None => {
                let Some(lane) = chain.lanes.first_mut() else { continue };
                let at = lane
                    .blocks
                    .iter()
                    .position(|block| rank(&block.id) > rank(&from.id))
                    .unwrap_or(lane.blocks.len());
                lane.blocks.insert(at, from.clone());
            }
        }
        changed.push(from.id.clone());
    }
    for owned in module_blocks(module) {
        if preset.blocks.iter().any(|block| block.id == *owned) {
            continue;
        }
        for block in chain
            .lanes
            .iter_mut()
            .flat_map(|lane| lane.blocks.iter_mut())
            .filter(|block| block.id == *owned)
        {
            block.bypass = true;
        }
    }
    changed
}

/// `chain` with each of `links` laid on it in order, a link's preset
/// found by `find` (`(module, preset)`); a link whose preset isn't found
/// leaves the chain as it is. The links not found.
pub fn compose(chain: &mut signal::Chain, links: &[ModuleLink], find: &dyn Fn(&str, &str) -> Option<ModulePreset>) -> Vec<ModuleLink> {
    let mut missing = Vec::new();
    for link in links {
        match find(&link.module, &link.preset) {
            Some(preset) => {
                apply_module(chain, &link.module, &preset);
            }
            None => missing.push(link.clone()),
        }
    }
    missing
}

/// `"<module>/<preset>"` as a link.
#[must_use]
pub fn link_of(words: &str) -> Option<ModuleLink> {
    let (module, preset) = words.split_once('/')?;
    let (module, preset) = (module.trim(), preset.trim());
    (!module.is_empty() && !preset.is_empty()).then(|| ModuleLink {
        module: module.to_owned(),
        preset: preset.to_owned(),
    })
}
