//! The number a new track, send or effect gets: one nothing in the song has,
//! and none that a mix kept still has. A number used again is taken for what
//! was deleted: going back to that mix would set a new track as the old one,
//! and feed it what the old one was sent.
//!
//! Whoever makes one in a song that's open asks here.

use mix_snapshot::Snapshot;
use routing::{Send, SendId};
use track::TrackId;

use crate::ProjectState;

/// Numbers `taken` hasn't: those past its last, then its gaps.
fn unused<T: Iterator<Item = u64>>(taken: impl Fn() -> T) -> impl Iterator<Item = u64> {
    let first = taken().max().map_or(1, |last| last.checked_add(1).unwrap_or(1));
    (first..=u64::MAX).chain(1..first).filter(move |id| taken().all(|one| one != *id))
}

/// The tracks `mix` is about, and those it sends to.
fn tracks_of(mix: &Snapshot) -> impl Iterator<Item = TrackId> {
    let sent_to = mix.sends.iter().filter_map(Send::to_track_id);
    mix.strips.keys().chain(mix.scope.iter().flatten()).copied().chain(sent_to)
}

impl ProjectState {
    /// Every mix kept: the list's, the takes on a decision, and those a
    /// compare or an audition goes back to.
    fn kept_mixes(&self) -> impl Iterator<Item = &Snapshot> {
        let takes = self.mix_variants.all().flat_map(|(_, group)| {
            let before = group.audition.iter().map(|audition| &audition.before);
            group.variants.iter().map(|variant| &variant.mix).chain(before)
        });
        self.snapshots.held().chain(takes)
    }

    /// The number the next track gets.
    #[must_use]
    pub fn next_track(&self) -> TrackId {
        let taken = move || {
            let there = self.tracks.all().iter().map(|track| track.id);
            there.chain(self.kept_mixes().flat_map(tracks_of)).map(|id| id.0)
        };
        TrackId(unused(taken).next().unwrap_or_default())
    }

    /// The numbers the next sends get, as many as are asked for.
    pub fn next_sends(&self) -> impl Iterator<Item = SendId> {
        let taken = move || {
            let kept = self.kept_mixes().flat_map(|mix| &mix.sends);
            self.routing.sends().iter().chain(kept).map(|send| send.id.0)
        };
        unused(taken).map(SendId)
    }

    /// The number the next send gets.
    #[must_use]
    pub fn next_send(&self) -> SendId {
        self.next_sends().next().unwrap_or(SendId(0))
    }

    /// Numbers no track, send or effect has: for what places all three from
    /// one count, as a template does.
    pub fn next_numbers(&self) -> impl Iterator<Item = u64> {
        self.next_track().0.max(self.next_send().0).max(self.next_block())..=u64::MAX
    }

    /// The number the next effect gets: past those an envelope is still on,
    /// too.
    #[must_use]
    pub fn next_block(&self) -> u64 {
        let chains = self.effects.chains().iter().flat_map(|owned| &owned.chain.lanes);
        let there = chains.flat_map(|layer| &layer.blocks).filter_map(|block| block.id.parse().ok());
        let kept = self.kept_mixes().flat_map(|mix| mix.fx.keys()).map(|block| block.0);
        let envelopes = self.automation.envelopes().iter();
        let automated = envelopes.filter_map(|envelope| match envelope.target.holder {
            parameters::Holder::Slot(block) => Some(block),
            _ => None,
        });
        there
            .chain(kept)
            .chain(automated)
            .max()
            .map_or(1, |last: u64| last.saturating_add(1))
    }
}
