//! Where slices meet, on every mic edited together: a seam's edges, a
//! slice's own, and the gaps between slices filled. Shared by the audio
//! editor, which works them out under the pointer, and the engine, which is
//! asked for them.

use std::collections::BTreeSet;

use item::{Item, ItemAction, ItemId, Items};

use crate::items::{fitted, keep_in_phase};

/// The crossfade a seam gets when it has none, s: the engine's own.
pub const SEAM: f64 = 0.004;
/// The least there is left of a slice, s.
pub const LEAST: f64 = 0.010;
/// Edges this near are one edge, s: a hundredth of a hit.
pub const SAME: f64 = 0.0005;
/// How much of a slice's start is never drawn out: its attack, s.
const ATTACK: f64 = 0.030;
/// The longest gap the slice after reaches back over; a longer one, the
/// slice before is drawn out.
const REACH: f64 = 0.060;
/// The most of a slice that's drawn out when nothing says where its last hit
/// is, s.
const RING: f64 = 1.0;
/// The slowest anything is drawn out.
const SLOWEST: f64 = 0.5;

/// What plays on each mic edited together, in time order.
pub type Mics<'a> = [&'a [Item]];

/// The place two slices meet, or one ends: where, and which sides there are.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Edge {
    /// Where the slice before stops, and the one after starts.
    pub ends: Option<f64>,
    pub starts: Option<f64>,
}

impl Edge {
    /// The middle of a crossfade, or the edge itself.
    #[must_use]
    pub fn at(&self) -> f64 {
        match (self.ends, self.starts) {
            (Some(end), Some(start)) => (end + start) / 2.0,
            (Some(at), None) | (None, Some(at)) => at,
            (None, None) => 0.0,
        }
    }

    /// The slice before and the one after, on one mic.
    #[must_use]
    pub fn sides<'a>(&self, items: &'a [Item]) -> (Option<&'a Item>, Option<&'a Item>) {
        (
            self.ends.and_then(|at| items.iter().find(|item| (item.end() - at).abs() < SAME)),
            self.starts
                .and_then(|at| items.iter().find(|item| (item.position - at).abs() < SAME)),
        )
    }
}

/// A slice's edges and fades, as an edit leaves them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds {
    pub start: f64,
    pub end: f64,
    pub fades: (f64, f64),
}

impl Bounds {
    #[must_use]
    pub fn of(item: &Item) -> Bounds {
        Bounds {
            start: item.position,
            end: item.end(),
            fades: (item.fade_in.seconds, item.fade_out.seconds),
        }
    }

    /// `item` made so. The fades are let go of first: each step is refused
    /// if it left them longer than the slice.
    pub fn put(self, item: &Item, out: &mut Vec<ItemAction>) {
        let was = Bounds::of(item);
        let longest = (self.end - self.start) / 2.0;
        let fades = (self.fades.0.min(longest), self.fades.1.min(longest));
        let moved = (self.start - was.start).abs() > 1e-9 || (self.end - was.end).abs() > 1e-9;
        if moved {
            if was.fades != (0.0, 0.0) {
                out.push(ItemAction::SetFades {
                    id: item.id,
                    fade_in: 0.0,
                    fade_out: 0.0,
                });
            }
            out.push(ItemAction::TrimItem {
                id: item.id,
                start: self.start,
                end: self.end,
            });
        }
        if fades != was.fades || (moved && fades != (0.0, 0.0)) {
            out.push(ItemAction::SetFades {
                id: item.id,
                fade_in: fades.0,
                fade_out: fades.1,
            });
        }
    }
}

/// How far before `item`'s start its recording goes, s of the song.
#[must_use]
pub fn before(item: &Item) -> f64 {
    if item.loop_source {
        f64::INFINITY
    } else {
        item.offset / item.rate.max(1e-6)
    }
}

/// The gaps between two slices from `from` to `to`, in time order, each once
/// whichever mics have it.
#[must_use]
pub fn gaps(mics: &Mics, (from, to): (f64, f64)) -> Vec<(f64, f64)> {
    let mut gaps: Vec<(f64, f64)> = mics
        .iter()
        .flat_map(|items| items.windows(2))
        .map(|pair| (pair[0].end(), pair[1].position))
        .filter(|(end, start)| start - end >= SAME && *end < to && *start > from)
        .collect();
    gaps.sort_by(|a, b| a.0.total_cmp(&b.0));
    gaps.dedup_by(|a, b| (a.0 - b.0).abs() < SAME && (a.1 - b.1).abs() < SAME);
    gaps
}

/// Each of `gaps` filled on every mic: a short one by the slice after
/// reaching back into the ring before its hit, a longer one by the ring of
/// the last of `hits` before it drawn out, one longer than that can cover by
/// the slice before playing on as recorded. No hit moves. What is drawn out
/// keeps in phase with mic number `leads`, one that hears the whole kit.
#[must_use]
pub fn filled(mics: &Mics, hits: &[f64], gaps: &[(f64, f64)], leads: usize, new_id: &mut dyn FnMut() -> ItemId) -> Vec<ItemAction> {
    // Each on what the one before left: a slice can have a gap either side.
    let mut now: Vec<Vec<Item>> = mics.iter().map(|items| items.to_vec()).collect();
    let mut out = Vec::new();
    for gap in gaps {
        let actions = fill(&now.iter().map(Vec::as_slice).collect::<Vec<_>>(), hits, *gap, leads, new_id);
        for items in &mut now {
            done(items, &actions);
        }
        out.extend(actions);
    }
    out
}

/// `items`, one mic's, after those of `actions` that are about them.
fn done(items: &mut Vec<Item>, actions: &[ItemAction]) {
    let Some(track) = items.first().map(|item| item.track) else {
        return;
    };
    let named: BTreeSet<ItemId> = actions.iter().filter_map(ItemAction::moves_or_reshapes).collect();
    let (held, mut rest): (Vec<Item>, Vec<Item>) = std::mem::take(items).into_iter().partition(|item| named.contains(&item.id));
    let mut held = Items::from_items(held);
    for action in actions {
        if matches!(action, ItemAction::AddItem { item } if item.track != track) {
            continue;
        }
        // One about another mic's slice isn't here to be done.
        let _ = held.apply_in_place(action);
    }
    rest.extend(held.all().iter().cloned());
    rest.sort_by(|a, b| a.position.total_cmp(&b.position));
    *items = rest;
}

fn fill(mics: &Mics, hits: &[f64], (end, start): (f64, f64), leads: usize, new_id: &mut dyn FnMut() -> ItemId) -> Vec<ItemAction> {
    let gap = start - end;
    let edge = Edge {
        ends: Some(end),
        starts: Some(start),
    };
    let sides: Vec<(&Item, &Item)> = mics
        .iter()
        .map(|items| edge.sides(items))
        .filter_map(|(left, right)| left.zip(right))
        .collect();
    let mut out = Vec::new();
    if gap <= REACH && sides.iter().all(|(_, right)| before(right) >= gap) {
        for (left, right) in sides {
            let (a, b) = (Bounds::of(left), Bounds::of(right));
            Bounds {
                end: end + SEAM,
                fades: (a.fades.0, SEAM),
                ..a
            }
            .put(left, &mut out);
            Bounds {
                start: end,
                fades: (SEAM, b.fades.1),
                ..b
            }
            .put(right, &mut out);
        }
        return out;
    }
    // The same stretch of every mic, or they'd drift apart; and only what
    // rings after the last hit, or it would move.
    let hit = hits.iter().copied().filter(|hit| *hit < end - SAME).fold(end - RING, f64::max);
    let from = sides
        .iter()
        .map(|(left, _)| left.position + left.fade_in.seconds)
        .fold(hit, f64::max)
        + ATTACK;
    let tail = end - from;
    let rate = tail / (tail + gap);
    if tail <= LEAST || rate < SLOWEST {
        for (left, right) in sides {
            let (a, b) = (Bounds::of(left), Bounds::of(right));
            Bounds {
                end: start + SEAM,
                fades: (a.fades.0, SEAM),
                ..a
            }
            .put(left, &mut out);
            Bounds {
                fades: (SEAM, b.fades.1),
                ..b
            }
            .put(right, &mut out);
        }
        return out;
    }
    for (left, right) in sides {
        let (cut, next) = (left.end() - tail, Bounds::of(right));
        let mut drawn = Item {
            id: new_id(),
            position: cut,
            length: start + SEAM - cut,
            offset: left.content_time(cut),
            rate: left.rate * rate,
            preserve_pitch: true,
            ..left.clone()
        };
        (drawn.fade_in, drawn.fade_out) = fitted(SEAM, SEAM, drawn.length);
        keep_in_phase(&mut drawn, left, mics.get(leads).copied().unwrap_or_default());
        let was = Bounds::of(left);
        Bounds {
            end: cut + SEAM,
            fades: (was.fades.0, SEAM),
            ..was
        }
        .put(left, &mut out);
        out.push(ItemAction::AddItem { item: drawn });
        Bounds {
            fades: (SEAM, next.fades.1),
            ..next
        }
        .put(right, &mut out);
    }
    out
}
