//! The render rule (`editing::render`): a placement's pieces as item
//! actions on one track's edit lane. Ported from `render_ops`, `Warp` and
//! `clear_ops` (`engine-edit/src/hit_place.rs:561`, `:701`, `:733` at
//! `6985ad98f`); the one change is that a stretched copy is written as one
//! item per stretch span (`crate::items::copies`), `item` having no
//! stretch markers.

use std::collections::BTreeSet;

use editing::render::{Joins, Piece, TrackLanes, Warp};
use item::{Item, ItemAction, ItemId};

use crate::items::{self, Placed};

/// Two times this close are one edge, seconds (`render_ops`' `EDGE`).
const EDGE: f64 = 1e-6;
/// Two places this close are one, seconds: a thousandth of a sample's worth.
const SAME: f64 = 2e-8;

/// What makes one track's edit lane over `start..end` the `pieces` of its
/// source lane, in the order to apply: what starts there cleared (one item
/// over the whole span cut either side of it), then each piece copied from
/// the source items under it, shifted, crossfaded into the one before; the
/// span's ends keep the fades they had, so its seams with what is outside
/// stay as they were. New items take their ids from `new_id`, in order.
pub fn render(
    lanes: &TrackLanes,
    pieces: &[Piece],
    (start, end): (f64, f64),
    joins: Joins,
    new_id: &mut dyn FnMut() -> ItemId,
) -> Vec<ItemAction> {
    let edge_fade_in = lanes
        .edit
        .iter()
        .find(|s| (s.position - start).abs() < EDGE)
        .map_or(0.0, |s| s.fade_in.seconds);
    let edge_fade_out = lanes
        .edit
        .iter()
        .find(|s| (s.end() - end).abs() < EDGE)
        .map_or(0.0, |s| s.fade_out.seconds);
    let mut out = Vec::new();
    // An item from before that only crossfades into the span, or one after
    // that crossfades in from its end, is left alone.
    for slice in lanes.edit.iter().filter(|s| {
        let starts_in = s.position >= start - EDGE && s.position < end - joins.crossfade - EDGE;
        let spans = s.position < start - EDGE && s.end() > start + joins.crossfade + EDGE;
        starts_in || spans
    }) {
        out.extend(clear(slice, (start, end), new_id));
    }
    // A seam the placement crossfades (the wire's 0.3) is that long, the
    // piece after starting where it says; one it leaves to the host (0.2)
    // reaches back by the crossfade.
    let seam_fade = |next: &Piece| match next.crossfade {
        Some(x) if x > 1e-4 => x,
        _ => joins.crossfade,
    };
    for (k, piece) in pieces.iter().enumerate() {
        let fade_in = if k == 0 { edge_fade_in } else { seam_fade(piece) };
        let fade_out = match pieces.get(k + 1) {
            None => edge_fade_out,
            Some(next) => seam_fade(next),
        };
        let reach_back = if k == 0 || piece.crossfade.is_some() { 0.0 } else { fade_in };
        let (from, to) = (piece.start - reach_back - piece.shift, piece.end - piece.shift);
        let warp = Warp::of(piece);
        // Not one the piece only touches: a sliver of it would take the
        // piece's fade from the item that sounds there.
        let under: Vec<&Item> = lanes
            .source
            .iter()
            .filter(|c| c.end() > from + EDGE && c.position < to - EDGE)
            .collect();
        for (n, source) in under.iter().enumerate() {
            let (a, b) = (source.position.max(from), source.end().min(to));
            let offset = source.content_time(a);
            // The piece's own ends crossfade; a join between two source
            // items inside it keeps the source lane's own fades.
            let (first, last) = (n == 0, n + 1 == under.len());
            let fin = if first { fade_in } else { source.fade_in.seconds };
            let fout = if last { fade_out } else { source.fade_out.seconds };
            let mut placed = Placed {
                at: a + piece.shift,
                length: b - a,
                offset,
                fade_in: fin,
                fade_out: fout,
                markers: None,
            };
            // The last resort: only the decay's last span drawn out to meet
            // the next piece — on every source item the span covers, each
            // by the one warp, never the last alone.
            if let Some(warp) = warp {
                let at = a + piece.shift;
                let till = b + piece.shift;
                if till > warp.from + 1e-9 {
                    let split = (warp.from - at).max(0.0);
                    let (starts, ends) = (warp.at(at), warp.at(till));
                    let content = (b - a) * source.rate;
                    let mut markers = vec![(0.0, offset)];
                    if split > 1e-6 {
                        markers.push((split, offset + split * source.rate));
                    }
                    markers.push((ends - starts, offset + content));
                    placed.at = starts;
                    placed.length = ends - starts;
                    placed.markers = Some(markers);
                }
            } else if last && let Some(reach) = piece.drawn_to {
                // The wire's 0.2: drawn from just past its attack.
                if let Some((longer, markers)) = items::draw_out(placed.length, offset, reach - placed.at) {
                    placed.length = longer;
                    placed.markers = Some(markers);
                }
            }
            out.extend(items::copies(source, lanes.edit_lane, &placed, &lanes.guide, new_id));
        }
    }
    keep_unchanged(&lanes.edit, &mut out);
    out
}

/// Leaves the items an edit takes out only to put the same back: a hit
/// settled by hand changes the slices beside it, not the song's thousands.
fn keep_unchanged(edit: &[Item], out: &mut Vec<ItemAction>) {
    let removed: BTreeSet<ItemId> = out
        .iter()
        .filter_map(|action| {
            if let ItemAction::RemoveItem { id } = action {
                Some(*id)
            } else {
                None
            }
        })
        .collect();
    let mut going: Vec<&Item> = edit.iter().filter(|item| removed.contains(&item.id)).collect();
    going.sort_by(|a, b| a.position.total_cmp(&b.position));
    let mut kept = BTreeSet::new();
    out.retain(|action| {
        let ItemAction::AddItem { item } = action else { return true };
        let near = going.partition_point(|was| was.position < item.position - EDGE);
        let was = going[near..]
            .iter()
            .take_while(|was| was.position <= item.position + EDGE)
            .find(|was| !kept.contains(&was.id) && same(was, item));
        was.is_none_or(|was| !kept.insert(was.id))
    });
    out.retain(|action| !matches!(action, ItemAction::RemoveItem { id } if kept.contains(id)));
}

/// Whether two items sound and look the same, whatever their ids: their
/// places to within [`SAME`], the rest exactly.
fn same(was: &Item, now: &Item) -> bool {
    let near = |a: f64, b: f64| (a - b).abs() < SAME;
    let places =
        near(was.position, now.position) && near(was.length, now.length) && near(was.offset, now.offset) && near(was.rate, now.rate);
    let fades = near(was.fade_in.seconds, now.fade_in.seconds) && near(was.fade_out.seconds, now.fade_out.seconds);
    if !places || !fades {
        return false;
    }
    let mut like = now.clone();
    (like.id, like.position, like.length, like.offset, like.rate) = (was.id, was.position, was.length, was.offset, was.rate);
    (like.fade_in.seconds, like.fade_out.seconds) = (was.fade_in.seconds, was.fade_out.seconds);
    like == *was
}

/// What takes `start..end` out of `item` (`clear_ops`): gone if it lies
/// inside, else trimmed to what is either side — a new item keeping the
/// part after.
fn clear(item: &Item, (start, end): (f64, f64), new_id: &mut dyn FnMut() -> ItemId) -> Vec<ItemAction> {
    let (at, till) = (item.position, item.end());
    let (head, tail) = (at < start - EDGE, till > end + EDGE);
    let mut out = Vec::new();
    if tail {
        if head {
            out.push(items::part(item, end, till, 0.0, item.fade_out.seconds, new_id));
        } else {
            out.extend(items::trimmed(item, end, till, 0.0, item.fade_out.seconds));
        }
    }
    if head {
        out.extend(items::trimmed(item, at, start, item.fade_in.seconds, 0.0));
    } else if !tail {
        out.push(ItemAction::RemoveItem { id: item.id });
    }
    out
}
