//! The edits of the audio itself: a slice, a slip, a trim, a crossfade, a
//! gap filled. Each is worked out for every mic edited together at the very
//! same moments, so what they heard together stays together, and comes out
//! as ordinary item actions, one undo step.

use std::collections::BTreeSet;
use std::ops::Range;
use std::rc::Rc;

use item::{Item, ItemAction, ItemId, Items};
use slicing_dsp::seams::{Bounds, Edge, LEAST, Mic, Mics, SAME, SEAM, before};
use track::TrackId;

fn under(items: &[Item], at: f64) -> Option<usize> {
    items[..items.partition_point(|item| item.position <= at)]
        .iter()
        .rposition(|item| at < item.end())
}

/// The edge nearest `at` of the slice there: with the one it meets.
#[must_use]
pub fn edge(items: &[Item], at: f64) -> Option<Edge> {
    let n = under(items, at)?;
    let item = &items[n];
    let early = at - item.position < item.end() - at;
    // They meet when they overlap, or touch.
    let meet = |a: &Item, b: &Item| b.position - a.end() < SAME;
    Some(if early {
        let before = n.checked_sub(1).map(|n| &items[n]).filter(|before| meet(before, item));
        Edge {
            ends: before.map(Item::end),
            starts: Some(item.position),
        }
    } else {
        let after = items.get(n + 1).filter(|after| meet(item, after));
        Edge {
            ends: Some(item.end()),
            starts: after.map(|after| after.position),
        }
    })
}

/// Ids nobody has, one after another.
pub struct Ids(u64);

impl Ids {
    #[must_use]
    pub fn after(items: &Items) -> Ids {
        Ids(items.all().iter().map(|item| item.id.0).max().unwrap_or(0))
    }

    pub fn take(&mut self) -> ItemId {
        self.0 += 1;
        ItemId(self.0)
    }
}

/// Whether `piece` is all of its item. A comp plays a stretch of one: that
/// stretch's edges given to the item would cut the recorded take.
#[must_use]
pub fn whole(items: &Items, piece: &Item) -> bool {
    items
        .get(piece.id)
        .is_some_and(|item| (item.position - piece.position).abs() < 1e-9 && (item.end() - piece.end()).abs() < 1e-9)
}

/// `actions`, or none of them when one is about a piece that isn't all of
/// its item: every mic is edited alike, or none is.
#[must_use]
pub fn on_whole(mics: &Mics, items: &Items, actions: Vec<ItemAction>) -> Vec<ItemAction> {
    let named: BTreeSet<ItemId> = actions.iter().filter_map(ItemAction::moves_or_reshapes).collect();
    let mut pieces = mics.iter().flat_map(|on| on.iter());
    if pieces.any(|piece| named.contains(&piece.id) && !whole(items, piece)) {
        return Vec::new();
    }
    actions
}

/// The gaps the edit left on `mics` from `span`'s start to its end, in time
/// order: those the judge calls gaps, never a stop of the recording's own,
/// between slices that are all of their items.
#[must_use]
pub fn left_open(mics: &[Mic], items: &Items, (from, to): (f64, f64)) -> Vec<(f64, f64)> {
    let mut gaps: Vec<(f64, f64)> = mics
        .iter()
        .flat_map(|mic| mic.gaps())
        .filter(|(end, start)| *end < to && *start > from)
        .collect();
    gaps.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    gaps.dedup();
    gaps.retain(|(end, start)| {
        let edge = Edge {
            ends: Some(*end),
            starts: Some(*start),
        };
        mics.iter().all(|mic| match edge.sides(mic.edit) {
            (Some(left), Some(right)) => whole(items, left) && whole(items, right),
            _ => true,
        })
    });
    gaps
}

/// Every mic cut at each of `moments`; one inside a fade, or on an edge,
/// is no cut.
#[must_use]
pub fn sliced(mics: &Mics, moments: &[f64], ids: &mut Ids) -> Vec<ItemAction> {
    let mut moments = moments.to_vec();
    moments.sort_by(f64::total_cmp);
    moments.dedup_by(|a, b| (*a - *b).abs() < LEAST);
    let mut out = Vec::new();
    // From the last, so the first part keeps its id through all of them.
    for at in moments.into_iter().rev() {
        for items in mics {
            if let Some(item) = under(items, at).map(|n| &items[n])
                && at - item.position > item.fade_in.seconds.max(LEAST)
                && item.end() - at > item.fade_out.seconds.max(LEAST)
            {
                out.push(ItemAction::SplitItem {
                    id: item.id,
                    at,
                    new_id: ids.take(),
                });
            }
        }
    }
    out
}

/// Two seams this close are the same one, s.
const ALIKE: f64 = 0.010;

/// The slice under `at` on every mic: from which of its items to which. The
/// one most of them have there; one cut finer (a trigger with seams of its
/// own) has every piece in it. None when a mic plays on past its edges:
/// what's done to the slice would take that mic's other sound along.
fn slice(mics: &Mics, at: f64) -> Option<Vec<(usize, Range<usize>)>> {
    let there: Vec<(&[Item], usize)> = mics.iter().filter_map(|on| Some((*on, under(on, at)?))).collect();
    let alike = |a: &Item, b: &Item| (a.position - b.position).abs() < ALIKE && (a.end() - b.end()).abs() < ALIKE;
    let have = |(on, n): &&(&[Item], usize)| there.iter().filter(|(other, m)| alike(&on[*n], &other[*m])).count();
    // Of two as many have, the first mic's.
    let (its, n) = there.iter().rev().max_by_key(have)?;
    let most = &its[*n];
    // Recordings begin and end each where it does.
    let (first, last) = (*n == 0, n + 1 == its.len());
    let (from, to) = (most.position, most.end());
    let middle = f64::midpoint(from, to);
    let mut out = Vec::new();
    for (mic, on) in mics.iter().enumerate() {
        let own = |item: &Item| {
            let its = f64::midpoint(item.position, item.end());
            (from..to).contains(&its) || (item.position..item.end()).contains(&middle)
        };
        for (n, item) in on.iter().enumerate() {
            // The slices either side reach in as far as their crossfade.
            let (before, after) = if own(item) {
                (from - item.position, item.end() - to)
            } else if item.position < from {
                (item.end() - from - item.fade_out.seconds, 0.0)
            } else {
                (0.0, to - item.position - item.fade_in.seconds)
            };
            let (starts, ends) = (first && n == 0, last && n + 1 == on.len());
            if (before > ALIKE && !starts) || (after > ALIKE && !ends) {
                return None;
            }
        }
        if let Some(first) = on.iter().position(own) {
            let last = on.iter().rposition(own).unwrap_or(first);
            out.push((mic, first..last + 1));
        }
    }
    Some(out)
}

/// The slice under `at` on every mic, its sound slid `by` seconds later
/// inside its edges, the seams either side crossfaded.
#[must_use]
pub fn slipped(mics: &Mics, at: f64, by: f64) -> Vec<ItemAction> {
    let Some(held) = slice(mics, at) else { return Vec::new() };
    // As far as the one with the least before it goes, all alike.
    let room = held
        .iter()
        .flat_map(|(mic, range)| mics[*mic][range.clone()].iter().map(before))
        .fold(f64::INFINITY, f64::min);
    let by = by.min(room);
    if by.abs() < 1e-9 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (mic, range) in held {
        let (items, pieces) = (mics[mic], &mics[mic][range.clone()]);
        let mut own: Vec<Bounds> = pieces.iter().map(Bounds::of).collect();
        out.extend(pieces.iter().map(|item| ItemAction::SlipItem { id: item.id, by: -by }));
        if let (Some(item), Some(own)) = (pieces.first(), own.first_mut())
            && let Some(before) = range
                .start
                .checked_sub(1)
                .map(|n| &items[n])
                .filter(|before| (before.end() - item.position).abs() < SAME)
        {
            let mut other = Bounds::of(before);
            (other.end, other.fades.1, own.fades.0) = (item.position + SEAM, SEAM, SEAM);
            other.put(before, &mut out);
        }
        if let (Some(item), Some(own)) = (pieces.last(), own.last_mut())
            && let Some(after) = items.get(range.end).filter(|after| (after.position - item.end()).abs() < SAME)
        {
            let mut other = Bounds::of(after);
            (own.end, own.fades.1, other.fades.0) = (after.position + SEAM, SEAM, SEAM);
            other.put(after, &mut out);
        }
        for (own, item) in own.into_iter().zip(pieces) {
            own.put(item, &mut out);
        }
    }
    out
}

/// How far `edge` can go, from the earliest to the latest, on every mic.
fn room(mics: &Mics, edge: Edge) -> (f64, f64) {
    mics.iter()
        .map(|items| edge.sides(items))
        .fold((f64::NEG_INFINITY, f64::INFINITY), |(least, most), (left, right)| {
            let inside = |item: &Item| item.length - (item.fade_in.seconds + item.fade_out.seconds).max(LEAST);
            let least = left.map_or(least, |left| least.max(-inside(left)));
            let (least, most) = right.map_or((least, most), |right| (least.max(-before(right)), most.min(inside(right))));
            (least.max(-edge.at()), most)
        })
}

/// `edge` moved to `to` on every mic that has it: the slice before and the
/// one after both, their crossfade with them.
#[must_use]
pub fn trimmed(mics: &Mics, edge: Edge, to: f64) -> Vec<ItemAction> {
    let (least, most) = room(mics, edge);
    let by = (to - edge.at()).min(most).max(least);
    let mut out = Vec::new();
    for (left, right) in mics.iter().map(|items| edge.sides(items)) {
        if let Some(left) = left {
            let was = Bounds::of(left);
            Bounds { end: was.end + by, ..was }.put(left, &mut out);
        }
        if let Some(right) = right {
            let was = Bounds::of(right);
            Bounds {
                start: was.start + by,
                ..was
            }
            .put(right, &mut out);
        }
    }
    out
}

/// A seam crossfaded over `width` seconds about its middle, or the end of a
/// slice that meets no other faded over it.
#[must_use]
pub fn faded(mics: &Mics, edge: Edge, width: f64) -> Vec<ItemAction> {
    let at = edge.at();
    let mut out = Vec::new();
    let sides: Vec<_> = mics.iter().map(|items| edge.sides(items)).collect();
    // As wide as the narrowest of them has room for.
    let width = sides
        .iter()
        .map(|side| match side {
            (Some(left), Some(right)) => {
                let inside = (at - left.position - left.fade_in.seconds).min(right.end() - right.fade_out.seconds - at);
                2.0 * inside.min(right.position - at + before(right))
            }
            (Some(item), None) => item.length - item.fade_in.seconds,
            (None, Some(item)) => item.length - item.fade_out.seconds,
            (None, None) => f64::INFINITY,
        })
        .fold(width.max(0.0), f64::min)
        .max(0.0);
    for side in sides {
        match side {
            (Some(left), Some(right)) => {
                let (a, b) = (Bounds::of(left), Bounds::of(right));
                Bounds {
                    end: at + width / 2.0,
                    fades: (a.fades.0, width),
                    ..a
                }
                .put(left, &mut out);
                Bounds {
                    start: at - width / 2.0,
                    fades: (width, b.fades.1),
                    ..b
                }
                .put(right, &mut out);
            }
            (Some(item), None) => {
                let was = Bounds::of(item);
                Bounds {
                    fades: (was.fades.0, width),
                    ..was
                }
                .put(item, &mut out);
            }
            (None, Some(item)) => {
                let was = Bounds::of(item);
                Bounds {
                    fades: (width, was.fades.1),
                    ..was
                }
                .put(item, &mut out);
            }
            (None, None) => {}
        }
    }
    out
}

/// The slice under `at` taken out of every mic: none of them where one is a
/// piece of a longer take.
#[must_use]
pub fn taken_out(mics: &Mics, items: &Items, at: f64) -> Vec<ItemAction> {
    let there = slice(mics, at).unwrap_or_default();
    let held: Vec<&Item> = there.into_iter().flat_map(|(mic, range)| &mics[mic][range]).collect();
    if held.iter().any(|piece| !whole(items, piece)) {
        return Vec::new();
    }
    held.iter().map(|piece| ItemAction::RemoveItem { id: piece.id }).collect()
}

/// The items `actions` draw otherwise: a gain is what an item's data says.
pub fn named(actions: &[ItemAction]) -> impl Iterator<Item = ItemId> + '_ {
    actions.iter().filter_map(|action| match action {
        ItemAction::SetItemData { id, .. } => Some(*id),
        _ => action.moves_or_reshapes(),
    })
}

/// What plays on each mic once `actions` are done, as far as they reach:
/// the row, the items they change, and those as they'd be.
#[must_use]
pub fn previewed(plays: &[Rc<Vec<Item>>], tracks: &[TrackId], actions: &[ItemAction]) -> Vec<(usize, Vec<ItemId>, Vec<Item>)> {
    let named: BTreeSet<ItemId> = named(actions).collect();
    let held = || plays.iter().flat_map(|items| items.iter()).filter(|item| named.contains(&item.id));
    let mut items = Items::from_items(held().cloned());
    for action in actions {
        if items.apply_in_place(action).is_err() {
            return Vec::new();
        }
    }
    tracks
        .iter()
        .enumerate()
        .filter_map(|(row, track)| {
            let was: Vec<ItemId> = held().filter(|item| item.track == *track).map(|item| item.id).collect();
            let now: Vec<Item> = items.on(*track).cloned().collect();
            (!was.is_empty()).then_some((row, was, now))
        })
        .collect()
}
