//! What an edit keeps goes with its items: a tempo change that moves the
//! items keeping their beats moves the hits found in them, the fills and
//! what a hand decided, or the next cut would be made of the old song; and
//! a comp's areas, or it would play other stretches of its takes.

use alloc::{collections::BTreeMap, vec::Vec};

use comping::{Choice, Comping, LaneId};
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
    /// Where it ended.
    until: f64,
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
                    until: was.end(),
                    now: now.position,
                    stretched: now.length / was.length,
                })
            })
            .collect();
        moves.sort_by(|a, b| a.was.total_cmp(&b.was));
        Went(moves)
    }

    /// Whether an item of it was at `at`.
    fn had(&self, at: f64) -> bool {
        self.0.iter().any(|item| item.was <= at && at < item.until)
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

/// Where what a track plays went: a comp plays a lane in each of its areas,
/// and what is on no lane always plays.
struct Played(Vec<(f64, f64, Went)>);

impl Played {
    fn of(before: &Items, after: &Items, track: TrackId, comping: &Comping) -> Played {
        let areas = match comping.choice() {
            None => Vec::new(),
            Some(Choice::Lane(lane)) => alloc::vec![(f64::NEG_INFINITY, f64::INFINITY, Some(lane))],
            Some(Choice::Comp(id)) => comping.comp(id).map_or_else(Vec::new, |comp| {
                comp.areas.iter().map(|area| (area.start, area.end, Some(area.lane))).collect()
            }),
        };
        let always = (f64::NEG_INFINITY, f64::INFINITY, None);
        let went = |(start, end, lane)| (start, end, Went::of(before, after, track, lane));
        let mut played: Vec<_> = areas.into_iter().chain([always]).map(went).collect();
        played.retain(|(.., went)| !went.0.is_empty());
        Played(played)
    }

    /// How much of the song it plays, seconds.
    fn held(&self) -> f64 {
        let within = |start: f64, end: f64, item: &Move| (item.until.min(end) - item.was.max(start)).max(0.0);
        let of = |(start, end, went): &(f64, f64, Went)| went.0.iter().map(|item| within(*start, *end, item)).sum::<f64>();
        self.0.iter().map(of).sum()
    }

    fn to(&self, at: f64) -> f64 {
        let here = || self.0.iter().filter(|(start, end, _)| *start <= at && at < *end);
        let there = here()
            .find(|(.., went)| went.had(at))
            .or_else(|| here().next())
            .or_else(|| self.0.first());
        there.map_or(at, |(.., went)| went.to(at))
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
                let on = |lane| {
                    let lane = Played(alloc::vec![(
                        f64::NEG_INFINITY,
                        f64::INFINITY,
                        Went::of(before, &self.items, member.track, Some(lane))
                    )]);
                    (!lane.0.iter().any(|(.., went)| went.0.is_empty())).then_some(lane)
                };
                let (recorded, played) = if let Some(lanes) = member.lanes {
                    (on(lanes.source)?, on(lanes.edit)?)
                } else {
                    let heard = || Played::of(before, &self.items, member.track, &self.comping(Owner::Track(member.track)));
                    (heard(), heard())
                };
                let held = recorded.held();
                (held > 0.0).then_some((held, recorded, played))
            };
            let most = group.tracks.iter().filter_map(went);
            let most = most.reduce(|most, next| if next.0 > most.0 + 1e-3 { next } else { most });
            let Some((_, recorded, played)) = most else {
                return group.clone();
            };
            group.retimed(|at| Moment::At(recorded.to(at)), |at| Moment::At(played.to(at)))
        }))
    }
}
