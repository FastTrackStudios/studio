//! What an edit keeps goes with its items: a tempo change that moves the
//! items keeping their beats moves the hits found in them, the fills and
//! what a hand decided, or the next cut would be made of the old song; and
//! a comp's areas, or it would play other stretches of its takes.

use alloc::{collections::BTreeMap, vec, vec::Vec};

use comping::LaneId;
use editing::{Editing, GroupTrack, Moment};
use item::Items;
use track::TrackId;

use crate::{
    ProjectState,
    lanes::{Compings, Owner},
};

/// How near two parts of a stretch are to be one, s.
const TOUCHING: f64 = 1e-6;

/// Where the items of one lane went, in time order.
struct Went(Vec<Move>);

/// One item's place, before and now.
struct Move {
    was: f64,
    now: f64,
    /// How much longer it lasts.
    stretched: f64,
}

impl Move {
    /// Where `at` is now: as far into it, or as far before it.
    fn to(&self, at: f64) -> f64 {
        if at < self.was {
            at + self.now - self.was
        } else {
            self.now + (at - self.was) * self.stretched
        }
    }
}

impl Went {
    /// Of a track without lanes, all its items.
    fn of(before: &Items, after: &Items, track: TrackId, lane: Option<LaneId>) -> Went {
        let mut moves: Vec<Move> = before
            .on(track)
            .filter(|item| lane.is_none() || item.lane == lane)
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
        self.0.get(self.under(at)).map_or(at, |item| item.to(at))
    }

    /// Which item `at` goes with.
    fn under(&self, at: f64) -> usize {
        self.0.partition_point(|item| item.was <= at).saturating_sub(1)
    }

    /// Where the parts of the stretch from `from` to `to` are now, by time:
    /// each goes with the item it is over, its end too, as the one after it
    /// may be anywhere. Two whose items still are one after the other are
    /// one part, with the time put in between them.
    fn stretch(&self, mut from: f64, to: f64) -> Vec<(f64, f64)> {
        if self.0.is_empty() {
            return vec![(from, to)];
        }
        let mut starts: Vec<f64> = self.0.iter().map(|item| item.now).collect();
        starts.sort_by(f64::total_cmp);
        let next = |after: f64| starts.get(starts.partition_point(|start| *start <= after)).copied();
        let mut parts: Vec<(f64, f64)> = Vec::new();
        let mut before: Option<f64> = None;
        for n in self.under(from)..self.0.len() {
            let item = &self.0[n];
            let until = self.0.get(n + 1).map_or(to, |next| next.was.min(to));
            if until <= from {
                continue;
            }
            let part = (item.to(from), item.to(until));
            match parts.last_mut() {
                Some(last) if before.and_then(next) == Some(item.now) => last.1 = last.1.max(part.1),
                _ => parts.push(part),
            }
            (before, from) = (Some(item.now), until);
        }
        parts.sort_by(|a, b| a.0.total_cmp(&b.0));
        parts.dedup_by(|later, earlier| {
            let one = later.0 <= earlier.1 + TOUCHING;
            if one {
                earlier.1 = earlier.1.max(later.1);
            }
            one
        });
        parts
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
    /// track that holds the most of the song, one that is cut before any
    /// that isn't, as they are cut and moved as one. Until they are cut, what
    /// plays is where it was recorded.
    #[must_use]
    pub fn edits_moved(&self, before: &Items) -> Editing {
        if self.items.shares(before) {
            return self.editing.clone();
        }
        Editing::from_groups(self.editing.groups().iter().map(|group| {
            let went = |member: &GroupTrack| {
                let lane = |lane| Some(Went::of(before, &self.items, member.track, lane)).filter(|went| !went.0.is_empty());
                let source = member.lanes.map(|lanes| lanes.source);
                let on = before.on(member.track).filter(|item| source.is_none() || item.lane == source);
                let held: f64 = on.map(|item| item.length).sum();
                let played = member.lanes.and_then(|lanes| lane(Some(lanes.edit)));
                Some((held, lane(source)?, played))
            };
            let most = group.tracks.iter().filter_map(went);
            let most = most.reduce(|most, next| {
                let better = match (&most.2, &next.2) {
                    (None, Some(_)) => true,
                    (Some(_), None) => false,
                    _ => next.0 > most.0 + 1e-3,
                };
                if better { next } else { most }
            });
            let Some((_, recorded, played)) = most else {
                return group.clone();
            };
            let played = played.as_ref().unwrap_or(&recorded);
            group.rearranged(
                |at| Moment::At(recorded.to(at)),
                |at| Moment::At(played.to(at)),
                |from, to| recorded.stretch(from, to),
            )
        }))
    }
}
