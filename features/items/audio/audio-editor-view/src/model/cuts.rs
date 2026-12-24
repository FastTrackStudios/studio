//! The edits of the audio itself: a slice, a slip, a trim, a crossfade, a
//! gap filled. Each is worked out for every mic edited together at the very
//! same moments, so what they heard together stays together, and comes out
//! as ordinary item actions, one undo step.

use std::collections::BTreeSet;
use std::rc::Rc;

use item::{Item, ItemAction, ItemId, Items};
use slicing_dsp::seams::{Bounds, Edge, LEAST, Mics, SAME, SEAM, before};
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

/// The slice under `at` on every mic, its sound slid `by` seconds later
/// inside its edges, the seams either side crossfaded.
#[must_use]
pub fn slipped(mics: &Mics, at: f64, by: f64) -> Vec<ItemAction> {
    let held: Vec<(&[Item], usize)> = mics.iter().filter_map(|items| Some((*items, under(items, at)?))).collect();
    // As far as the one with the least before it goes, all alike.
    let room = held.iter().map(|(items, n)| before(&items[*n])).fold(f64::INFINITY, f64::min);
    let by = by.min(room);
    if by.abs() < 1e-9 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (items, n) in held {
        let item = &items[n];
        out.push(ItemAction::SlipItem { id: item.id, by: -by });
        let mut own = Bounds::of(item);
        if let Some(before) = n
            .checked_sub(1)
            .map(|n| &items[n])
            .filter(|before| (before.end() - item.position).abs() < SAME)
        {
            let mut other = Bounds::of(before);
            (other.end, other.fades.1, own.fades.0) = (item.position + SEAM, SEAM, SEAM);
            other.put(before, &mut out);
        }
        if let Some(after) = items.get(n + 1).filter(|after| (after.position - item.end()).abs() < SAME) {
            let mut other = Bounds::of(after);
            (own.end, own.fades.1, other.fades.0) = (after.position + SEAM, SEAM, SEAM);
            other.put(after, &mut out);
        }
        own.put(item, &mut out);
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

#[must_use]
pub fn removed(ids: &[ItemId]) -> Vec<ItemAction> {
    ids.iter().map(|id| ItemAction::RemoveItem { id: *id }).collect()
}

/// What plays on each mic once `actions` are done, as far as they reach:
/// the row, the items they change, and those as they'd be.
#[must_use]
pub fn previewed(plays: &[Rc<Vec<Item>>], tracks: &[TrackId], actions: &[ItemAction]) -> Vec<(usize, Vec<ItemId>, Vec<Item>)> {
    let named: BTreeSet<ItemId> = actions.iter().filter_map(ItemAction::moves_or_reshapes).collect();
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
