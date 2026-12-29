//! The effects of a place a macro can move.

use std::collections::BTreeSet;

use signal::{Block, Chain, Phase, Owner};

use crate::library::{When, effect_of};
use crate::place::{Inside, Place};
use crate::{Sets, phases};

/// An effect that is on, and where it is.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Found<'a> {
    /// `None`: the track's own.
    pub on: Option<Owner>,
    pub layer: &'a str,
    pub block: &'a Block,
    pub phase: Option<Phase>,
    /// The fader of the track it is alone on: how much of it is heard.
    pub fader: Option<f64>,
}

/// What to look for.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Wanted<'a> {
    pub effect: &'a str,
    /// `None`: in whichever.
    pub phase: Option<Phase>,
    pub when: &'a [When],
    /// On the tracks inside with one of these in their name; none given, on
    /// the track itself, and where that has none, on every one inside.
    pub tracks: &'a [String],
}

/// The effects of a place, each for one macro.
pub(crate) struct Effects<'a> {
    sets: &'a Sets,
    place: &'a Place<'a>,
    own: Vec<Found<'a>>,
    inside: Vec<(&'a Inside<'a>, Vec<Found<'a>>)>,
    /// Those a macro has, by id.
    taken: BTreeSet<&'a str>,
}

impl<'a> Effects<'a> {
    pub fn of(sets: &'a Sets, place: &'a Place<'a>) -> Self {
        let own = place.chain.map(|chain| sets.heard(chain, None, None)).unwrap_or_default();
        let inside = place.inside.iter().map(|track| {
            let heard = track.chain.map(|chain| sets.heard(chain, Some(track.owner), Some(track.strip.gain)));
            (track, heard.unwrap_or_default())
        });
        Self {
            sets,
            place,
            own,
            inside: inside.collect(),
            taken: BTreeSet::new(),
        }
    }

    /// The first that fits on each track that is asked for.
    pub fn find(&self, wanted: Wanted<'_>, is_deep: bool) -> Vec<Found<'a>> {
        let fits = |found: &&Found<'a>| {
            effect_of(found.block) == Some(wanted.effect)
                && (wanted.phase.is_none() || wanted.phase == found.phase)
                && !self.taken.contains(found.block.id.as_str())
                && self.sets.is_any(wanted.when, found.block)
        };
        let first = |all: &Vec<Found<'a>>| all.iter().find(fits).copied();
        if !wanted.tracks.is_empty() {
            return self.tracks(wanted.tracks).filter_map(|(_, all)| first(all)).collect();
        }
        match first(&self.own) {
            Some(own) => vec![own],
            None if is_deep => self.inside.iter().filter_map(|(_, all)| first(all)).collect(),
            None => Vec::new(),
        }
    }

    /// The tracks inside with one of `names` in theirs.
    pub fn tracks(&self, names: &[String]) -> impl Iterator<Item = &(&'a Inside<'a>, Vec<Found<'a>>)> {
        self.inside.iter().filter(move |(track, _)| names.iter().any(|name| phases::is_called(track.name, name)))
    }

    /// Those that do `effect` on the track itself.
    pub fn own(&self, effect: &str) -> impl Iterator<Item = Found<'a>> {
        self.own.iter().filter(move |found| effect_of(found.block) == Some(effect)).copied()
    }

    /// For one macro from here on.
    pub fn take(&mut self, found: &[Found<'a>]) {
        self.taken.extend(found.iter().map(|found| found.block.id.as_str()));
    }

    /// The effect with this id, on or off.
    pub fn with_id(&self, id: &str) -> Option<&'a Block> {
        let chains = self.place.chain.into_iter().chain(self.place.inside.iter().filter_map(|track| track.chain));
        chains.flat_map(|chain| &chain.lanes).find_map(|layer| layer.block(id))
    }

    /// Whether the effect with this id does nothing now.
    pub fn is_off(&self, id: &str) -> bool {
        let chains = self.place.chain.into_iter().chain(self.place.inside.iter().filter_map(|track| track.chain));
        let there = chains.flat_map(|chain| chain.lanes.iter().map(move |layer| (chain, layer)));
        let mut found = there.filter_map(|(chain, layer)| Some(chain.is_block_off(layer, layer.block(id)?)));
        found.next().unwrap_or(true)
    }
}

impl Sets {
    /// Every effect of `chain` that is on.
    fn heard<'a>(&self, chain: &'a Chain, on: Option<Owner>, fader: Option<f64>) -> Vec<Found<'a>> {
        let layers = chain.lanes.iter().filter(|layer| !layer.mute);
        let blocks = layers.flat_map(|layer| layer.blocks.iter().map(move |block| (layer, block)));
        let mut heard: Vec<Found<'a>> = blocks
            .filter(|(layer, block)| !chain.is_block_off(layer, block))
            .map(|(layer, block)| Found {
                on,
                layer: &layer.name,
                block,
                phase: self.phase_of(block),
                fader: None,
            })
            .collect();
        if let [alone] = heard.as_mut_slice() {
            alone.fader = fader;
        }
        heard
    }
}
