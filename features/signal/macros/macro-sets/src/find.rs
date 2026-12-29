//! The effects of a place a macro can move.

use std::collections::BTreeSet;

use signal::{Block, Chain, Owner, Phase};

use crate::bands::EQ;
use crate::library::{When, effect_of};
use crate::place::{Inside, Place};
use crate::{Sets, phases};

/// An effect, and where it is.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Found<'a> {
    /// `None`: the track's own.
    pub on: Option<Owner>,
    pub layer: &'a str,
    pub block: &'a Block,
    pub phase: Option<Phase>,
    /// The fader of the track it is alone on, or alone with EQs: how much of
    /// it is heard. On the track itself only of an effect of depth: that is
    /// a return, while another is what the track goes through.
    pub fader: Option<f64>,
    /// It is off: what it is set to isn't heard.
    pub is_asleep: bool,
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
    /// Also one that another macro has.
    pub shares: bool,
    /// Where none that is on fits, one that is switched off.
    pub wakes: bool,
}

/// The effects of a place, each for one macro: those that are on, then those
/// that are switched off.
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
        let own = place.chain.map(|chain| sets.found(chain, None, place.strip.gain));
        let inside = place.inside.iter().map(|track| {
            let found = track.chain.map(|chain| sets.found(chain, Some(track.owner), track.strip.gain));
            (track, found.unwrap_or_default())
        });
        Self {
            sets,
            place,
            own: own.unwrap_or_default(),
            inside: inside.collect(),
            taken: BTreeSet::new(),
        }
    }

    /// The first that fits on each track that is asked for.
    pub fn find(&self, wanted: Wanted<'_>, is_deep: bool) -> Vec<Found<'a>> {
        let fits = |found: &&Found<'a>| {
            effect_of(found.block) == Some(wanted.effect)
                && (wanted.wakes || !found.is_asleep)
                && (wanted.phase.is_none() || wanted.phase == found.phase)
                && (wanted.shares || !self.taken.contains(found.block.id.as_str()))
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
        self.inside
            .iter()
            .filter(move |(track, _)| names.iter().any(|name| phases::is_called(track.name, name)))
    }

    /// The first that does `effect` on the track `owner` inside.
    pub fn on(&self, owner: Owner, effect: &str) -> Option<&'a Block> {
        let (_, all) = self.inside.iter().find(|(track, _)| track.owner == owner)?;
        all.iter().map(|found| found.block).find(|block| effect_of(block) == Some(effect))
    }

    /// Those that are on and do `effect` on the track itself.
    pub fn own(&self, effect: &str) -> impl Iterator<Item = Found<'a>> {
        let own = self.own.iter().filter(|found| !found.is_asleep);
        own.filter(move |found| effect_of(found.block) == Some(effect)).copied()
    }

    /// For one macro from here on.
    pub fn take(&mut self, found: &[Found<'a>]) {
        self.taken.extend(found.iter().map(|found| found.block.id.as_str()));
    }

    /// The one with this id too, if it does `effect`.
    pub fn keep(&mut self, id: &str, effect: &str) {
        let block = self.with_id(id).filter(|block| effect_of(block) == Some(effect));
        self.taken.extend(block.map(|block| block.id.as_str()));
    }

    /// The effect with this id, on or off.
    pub fn with_id(&self, id: &str) -> Option<&'a Block> {
        let chains = self
            .place
            .chain
            .into_iter()
            .chain(self.place.inside.iter().filter_map(|track| track.chain));
        chains.flat_map(|chain| &chain.lanes).find_map(|layer| layer.block(id))
    }

    /// Whether the effect with this id does nothing now.
    pub fn is_off(&self, id: &str) -> bool {
        let chains = self
            .place
            .chain
            .into_iter()
            .chain(self.place.inside.iter().filter_map(|track| track.chain));
        let there = chains.flat_map(|chain| chain.lanes.iter().map(move |layer| (chain, layer)));
        let mut found = there.filter_map(|(chain, layer)| Some(chain.is_block_off(layer, layer.block(id)?)));
        found.next().unwrap_or(true)
    }
}

impl Sets {
    /// The effects of `chain`: those that are on, and after them those that
    /// were switched off by themselves. The chain's track stands at `gain`.
    fn found<'a>(&self, chain: &'a Chain, on: Option<Owner>, gain: f64) -> Vec<Found<'a>> {
        let layers = chain.lanes.iter().filter(|layer| !layer.mute);
        let blocks = layers.flat_map(|layer| layer.blocks.iter().map(move |block| (layer, block)));
        // Only its own switch is a macro's to turn.
        let reached = blocks.filter(|(layer, block)| !chain.is_block_kept_off(layer, block));
        let mut found: Vec<Found<'a>> = reached
            .map(|(layer, block)| Found {
                on,
                layer: &layer.name,
                block,
                phase: self.phase_of(block),
                fader: None,
                is_asleep: block.bypass,
            })
            .collect();
        found.sort_by_key(|found| found.is_asleep);
        let mut heard = found
            .iter_mut()
            .filter(|found| !found.is_asleep && effect_of(found.block) != Some(EQ));
        if let (Some(alone), None) = (heard.next(), heard.next()) {
            let is_a_return = on.is_some() || alone.phase == Some(Phase::Depth);
            alone.fader = is_a_return.then_some(gain);
        }
        found
    }
}
