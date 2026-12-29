//! Where two items on one track and lane meet: a crossfade where they
//! overlap, or an edit point where they just touch.

use item::{Item, ItemId};
use project::ProjectState;
use timeline::Timeline;

use super::along::along;

/// How far apart, seconds, two items still touch.
pub const TOUCHING: f64 = 0.002;

/// Which part of a join is held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// Where the later item starts.
    Start,
    /// Between: both edges.
    Middle,
    /// Where the earlier one ends.
    End,
}

/// Two items meeting: the later one's start, and the earlier one's end.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Join {
    pub before: ItemId,
    pub after: ItemId,
    pub start: f64,
    pub end: f64,
    pub part: Part,
}

impl Join {
    /// Whether they only touch (an edit point, not a crossfade).
    #[must_use]
    pub fn touches(&self) -> bool {
        self.end - self.start <= TOUCHING
    }
}

/// The join of `a` and `b`, in order, if they meet (one inside the other
/// doesn't).
fn between(a: &Item, b: &Item) -> Option<(ItemId, ItemId, f64, f64)> {
    let (before, after) = if a.position <= b.position { (a, b) } else { (b, a) };
    let meets = before.position < after.position && before.end() < after.end() && after.position <= before.end() + TOUCHING;
    meets.then(|| (before.id, after.id, after.position, before.end()))
}

/// The join of `item` with a neighbour that `at` seconds is on, `near`
/// either side of it: less by short items, which keep room between their
/// joins to be moved by, and none by one that [has no
/// edges](super::has_edges).
#[must_use]
pub fn at(project: &ProjectState, item: &Item, at: f64, near: f64) -> Option<Join> {
    let others = project
        .items
        .on(item.track)
        .filter(|other| other.id != item.id && other.lane == item.lane);
    let long = |item: &Item| item.end() - item.position;
    others
        .filter(|other| super::has_edges(item, near) && super::has_edges(other, near))
        .filter_map(|other| between(item, other).map(|join| (join, near.min(long(item).min(long(other)) / 8.0))))
        .find(|((_, _, start, end), near)| at >= start.min(*end) - near && at <= start.max(*end) + near)
        .map(|((before, after, start, end), near)| {
            let edge = near.min((end - start) / 4.0);
            let part = if end - start <= TOUCHING {
                Part::Middle
            } else if at <= start + edge {
                Part::Start
            } else if at >= end - edge {
                Part::End
            } else {
                Part::Middle
            };
            Join {
                before,
                after,
                start,
                end,
                part,
            }
        })
}

/// The pair `join` is of, first, and the pairs going with it that meet at
/// the same place (a drum kit's microphones).
#[must_use]
pub fn pairs<'a>(project: &'a ProjectState, timeline: &Timeline, join: &Join) -> Vec<(&'a Item, &'a Item)> {
    let (Some(before), Some(after)) = (project.items.get(join.before), project.items.get(join.after)) else {
        return Vec::new();
    };
    let same = |a: f64, b: f64| (a - b).abs() < 0.001;
    let earlier = along(project, timeline, join.before);
    let others = along(project, timeline, join.after)
        .into_iter()
        .filter(|b| b.id != after.id && same(b.position, after.position));
    let paired = others.filter_map(|b| {
        earlier
            .iter()
            .find(|a| a.id != before.id && a.id != b.id && (a.track, a.lane) == (b.track, b.lane) && same(a.end(), before.end()))
            .map(|a| (*a, b))
    });
    std::iter::once((before, after)).chain(paired).collect()
}
