//! What an edit keeps goes with its items: a tempo change that moves the
//! items keeping their beats moves the hits found in them, the fills and
//! what a hand decided, or the next cut would be made of the old song; and
//! a comp's areas, or it would play other stretches of its takes.

use alloc::{collections::BTreeMap, vec::Vec};

use comping::{Choice, LaneId};
use editing::{Editing, GroupTrack, Moment};
use item::Items;
use track::TrackId;

use crate::{
    ProjectState,
    lanes::{Compings, Owner},
};

/// Where the items of one lane went, in time order.
struct Went(Vec<Move>);

/// One item's place, before and now.
struct Move {
    was: f64,
    now: f64,
    /// How much longer it lasts.
    stretched: f64,
}

impl Went {
    fn of(before: &Items, after: &Items, track: TrackId, lane: Option<LaneId>) -> Went {
        let mut moves: Vec<Move> = before
            .on(track)
            .filter(|item| item.lane == lane)
            .filter_map(|was| {
                let now = after.get(was.id)?;
                Some(Move {
                    was: was.position,
                    now: now.position,
                    stretched: now.length / was.length,
                })
            })
            .collect();
        moves.sort_by(|a, b| a.was.total_cmp(&b.was));
        Went(moves)
    }

    /// Where `at` is now: as far into the item there, the later of two that
    /// overlap; before them all, as far before the first.
    fn to(&self, at: f64) -> f64 {
        let next = self.0.partition_point(|item| item.was <= at);
        match self.0.get(next.saturating_sub(1)) {
            Some(first) if next == 0 => at + first.now - first.was,
            Some(item) => item.now + (at - item.was) * item.stretched,
            None => at,
        }
    }
}

impl ProjectState {
    /// The tracks' comps, their areas moved as the items under them were
    /// in `was`, before a tempo change; and an item's takes, their areas
    /// counted in seconds of what is counted in beats.
    pub(crate) fn comps_moved(&self, was: &ProjectState) -> Compings {
        let before = &was.items;
        let mut moved = self.compings.clone();
        for owned in self.compings.all().iter().filter(|owned| !owned.comping.comps().is_empty()) {
            let Owner::Item(id) = owned.owner else { continue };
            let (Some(item), Some(now)) = (before.get(id), self.items.get(id)) else {
                continue;
            };
            let scale = was.in_beats().bpm_at(item.position) / self.in_beats().bpm_at(now.position);
            if item.ruler == timebase::Ruler::Project && scale != 1.0 {
                moved.set(owned.owner, owned.comping.retimed(|_, at| at * scale));
            }
        }
        if self.items.shares(before) {
            return moved;
        }
        for owned in self.compings.all().iter().filter(|owned| !owned.comping.comps().is_empty()) {
            let Owner::Track(track) = owned.owner else { continue };
            let went: BTreeMap<LaneId, Went> = owned
                .comping
                .lanes()
                .iter()
                .map(|lane| (lane.id, Went::of(before, &self.items, track, Some(lane.id))))
                .collect();
            let comping = owned.comping.retimed(|lane, at| went.get(&lane).map_or(at, |went| went.to(at)));
            if comping != owned.comping {
                moved.set(owned.owner, comping);
            }
        }
        moved
    }

    /// The edit groups, moved as their items were from `before`: by the
    /// track that holds the most of the song on both lanes, as they are cut
    /// and moved as one. Before the first cut both are what plays.
    pub(crate) fn edits_moved(&self, before: &Items) -> Editing {
        if self.items.shares(before) {
            return self.editing.clone();
        }
        Editing::from_groups(self.editing.groups().iter().map(|group| {
            let went = |member: &GroupTrack| {
                let [source, edit] = match (member.lanes, self.comping(Owner::Track(member.track)).choice()) {
                    (Some(lanes), _) => [Some(lanes.source), Some(lanes.edit)],
                    (None, Some(Choice::Lane(plays))) => [Some(plays); 2],
                    (None, None) => [None; 2],
                    (None, Some(Choice::Comp(_))) => return None,
                };
                let on = before.on(member.track).filter(|item| item.lane == source);
                let held: f64 = on.map(|item| item.length).sum();
                let went = [source, edit].map(|lane| Went::of(before, &self.items, member.track, lane));
                went.iter().all(|went| !went.0.is_empty()).then_some((held, went))
            };
            let most = group.tracks.iter().filter_map(went);
            let most = most.reduce(|most, next| if next.0 > most.0 + 1e-3 { next } else { most });
            let Some((_, [recorded, played])) = most else {
                return group.clone();
            };
            group.retimed(|at| Moment::At(recorded.to(at)), |at| Moment::At(played.to(at)))
        }))
    }
}
