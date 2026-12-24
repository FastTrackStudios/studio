//! The edits of the audio itself: a slice, a slip, a trim, a crossfade, a
//! gap filled. Each is worked out for every mic edited together at the very
//! same moments, so what they heard together stays together, and comes out
//! as ordinary item actions, one undo step.

use std::collections::BTreeSet;
use std::rc::Rc;

use item::{Item, ItemAction, ItemId, Items};
use track::TrackId;

/// The crossfade a seam gets when it has none, s: the engine's own.
const SEAM: f64 = 0.004;
/// The least there is left of a slice, s.
const LEAST: f64 = 0.010;
/// Edges this near are one edge, s: a hundredth of a hit.
const SAME: f64 = 0.0005;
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

    fn sides<'a>(&self, items: &'a [Item]) -> (Option<&'a Item>, Option<&'a Item>) {
        (
            self.ends.and_then(|at| items.iter().find(|item| (item.end() - at).abs() < SAME)),
            self.starts.and_then(|at| items.iter().find(|item| (item.position - at).abs() < SAME)),
        )
    }
}

fn under(items: &[Item], at: f64) -> Option<usize> {
    items[..items.partition_point(|item| item.position <= at)].iter().rposition(|item| at < item.end())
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
        Edge { ends: before.map(Item::end), starts: Some(item.position) }
    } else {
        let after = items.get(n + 1).filter(|after| meet(item, after));
        Edge { ends: Some(item.end()), starts: after.map(|after| after.position) }
    })
}

/// Ids nobody has, one after another.
pub struct Ids(u64);

impl Ids {
    #[must_use]
    pub fn after(items: &Items) -> Ids {
        Ids(items.all().iter().map(|item| item.id.0).max().unwrap_or(0))
    }

    fn take(&mut self) -> ItemId {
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
                out.push(ItemAction::SplitItem { id: item.id, at, new_id: ids.take() });
            }
        }
    }
    out
}

/// A slice's edges and fades, as an edit leaves them.
#[derive(Clone, Copy)]
struct Bounds {
    start: f64,
    end: f64,
    fades: (f64, f64),
}

impl Bounds {
    fn of(item: &Item) -> Bounds {
        Bounds { start: item.position, end: item.end(), fades: (item.fade_in.seconds, item.fade_out.seconds) }
    }

    /// `item` made so. The fades are let go of first: each step is refused
    /// if it left them longer than the slice.
    fn put(self, item: &Item, out: &mut Vec<ItemAction>) {
        let was = Bounds::of(item);
        let longest = (self.end - self.start) / 2.0;
        let fades = (self.fades.0.min(longest), self.fades.1.min(longest));
        let moved = (self.start - was.start).abs() > 1e-9 || (self.end - was.end).abs() > 1e-9;
        if moved {
            if was.fades != (0.0, 0.0) {
                out.push(ItemAction::SetFades { id: item.id, fade_in: 0.0, fade_out: 0.0 });
            }
            out.push(ItemAction::TrimItem { id: item.id, start: self.start, end: self.end });
        }
        if fades != was.fades || (moved && fades != (0.0, 0.0)) {
            out.push(ItemAction::SetFades { id: item.id, fade_in: fades.0, fade_out: fades.1 });
        }
    }
}

/// How far before `item`'s start its recording goes, s of the song.
fn before(item: &Item) -> f64 {
    if item.loop_source { f64::INFINITY } else { item.offset / item.rate.max(1e-6) }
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
        if let Some(before) = n.checked_sub(1).map(|n| &items[n]).filter(|before| (before.end() - item.position).abs() < SAME) {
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
    mics.iter().map(|items| edge.sides(items)).fold((f64::NEG_INFINITY, f64::INFINITY), |(least, most), (left, right)| {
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
            Bounds { start: was.start + by, ..was }.put(right, &mut out);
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
                Bounds { end: at + width / 2.0, fades: (a.fades.0, width), ..a }.put(left, &mut out);
                Bounds { start: at - width / 2.0, fades: (width, b.fades.1), ..b }.put(right, &mut out);
            }
            (Some(item), None) => {
                let was = Bounds::of(item);
                Bounds { fades: (was.fades.0, width), ..was }.put(item, &mut out);
            }
            (None, Some(item)) => {
                let was = Bounds::of(item);
                Bounds { fades: (width, was.fades.1), ..was }.put(item, &mut out);
            }
            (None, None) => {}
        }
    }
    out
}

/// Each gap between two slices from `from` to `to`, filled on every mic: a
/// short one by the slice after reaching back into the ring before its hit,
/// a longer one by the ring of the last of `hits` before it drawn out, one
/// longer than that can cover by the slice before playing on as recorded.
/// No hit moves.
#[must_use]
pub fn filled(mics: &Mics, hits: &[f64], (from, to): (f64, f64), ids: &mut Ids) -> Vec<ItemAction> {
    let mut gaps: Vec<(f64, f64)> = mics
        .iter()
        .flat_map(|items| items.windows(2))
        .map(|pair| (pair[0].end(), pair[1].position))
        .filter(|(end, start)| start - end >= SAME && *end < to && *start > from)
        .collect();
    gaps.sort_by(|a, b| a.0.total_cmp(&b.0));
    gaps.dedup_by(|a, b| (a.0 - b.0).abs() < SAME && (a.1 - b.1).abs() < SAME);
    // Each on what the one before left: a slice can have a gap either side.
    let mut now: Vec<Vec<Item>> = mics.iter().map(|items| items.to_vec()).collect();
    let mut out = Vec::new();
    for gap in gaps {
        let actions = fill(&now.iter().map(Vec::as_slice).collect::<Vec<_>>(), hits, gap, ids);
        for items in &mut now {
            done(items, &actions);
        }
        out.extend(actions);
    }
    out
}

/// `items` after those of `actions` that are about them.
fn done(items: &mut Vec<Item>, actions: &[ItemAction]) {
    let named: BTreeSet<ItemId> = actions.iter().filter_map(ItemAction::moves_or_reshapes).collect();
    let (held, mut rest): (Vec<Item>, Vec<Item>) = std::mem::take(items).into_iter().partition(|item| named.contains(&item.id));
    let mut held = Items::from_items(held);
    for action in actions {
        // One about another mic's slice isn't here to be done.
        let _ = held.apply_in_place(action);
    }
    rest.extend(held.all().iter().cloned());
    rest.sort_by(|a, b| a.position.total_cmp(&b.position));
    *items = rest;
}

fn fill(mics: &Mics, hits: &[f64], (end, start): (f64, f64), ids: &mut Ids) -> Vec<ItemAction> {
    let gap = start - end;
    let edge = Edge { ends: Some(end), starts: Some(start) };
    let sides: Vec<(&Item, &Item)> = mics.iter().map(|items| edge.sides(items)).filter_map(|(left, right)| left.zip(right)).collect();
    let mut out = Vec::new();
    if gap <= REACH && sides.iter().all(|(_, right)| before(right) >= gap) {
        for (left, right) in sides {
            let (a, b) = (Bounds::of(left), Bounds::of(right));
            Bounds { end: end + SEAM, fades: (a.fades.0, SEAM), ..a }.put(left, &mut out);
            Bounds { start: end, fades: (SEAM, b.fades.1), ..b }.put(right, &mut out);
        }
        return out;
    }
    // The same stretch of every mic, or they'd drift apart; and only what
    // rings after the last hit, or it would move.
    let hit = hits.iter().copied().filter(|hit| *hit < end - SAME).fold(end - RING, f64::max);
    let from = sides.iter().map(|(left, _)| left.position + left.fade_in.seconds).fold(hit, f64::max) + ATTACK;
    let tail = end - from;
    let rate = tail / (tail + gap);
    if tail <= LEAST || rate < SLOWEST {
        for (left, right) in sides {
            let (a, b) = (Bounds::of(left), Bounds::of(right));
            Bounds { end: start + SEAM, fades: (a.fades.0, SEAM), ..a }.put(left, &mut out);
            Bounds { fades: (SEAM, b.fades.1), ..b }.put(right, &mut out);
        }
        return out;
    }
    for (left, right) in sides {
        let (cut, drawn) = (left.end() - tail, ids.take());
        let (was, next) = (Bounds::of(left), Bounds::of(right));
        if was.fades.1 > 0.0 {
            out.push(ItemAction::SetFades { id: left.id, fade_in: was.fades.0, fade_out: 0.0 });
        }
        out.push(ItemAction::SplitItem { id: left.id, at: cut, new_id: drawn });
        out.push(ItemAction::SetPreservePitch { id: drawn, preserve: true });
        out.push(ItemAction::SetRate { id: drawn, rate: left.rate * rate });
        out.push(ItemAction::TrimItem { id: left.id, start: left.position, end: cut + SEAM });
        out.push(ItemAction::SetFades { id: left.id, fade_in: was.fades.0, fade_out: SEAM });
        out.push(ItemAction::TrimItem { id: drawn, start: cut, end: start + SEAM });
        out.push(ItemAction::SetFades { id: drawn, fade_in: SEAM, fade_out: SEAM });
        Bounds { fades: (SEAM, next.fades.1), ..next }.put(right, &mut out);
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
