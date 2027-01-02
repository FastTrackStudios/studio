//! The render rule (`editing::render`): a placement's pieces as item
//! actions on one track's edit lane. Ported from `render_ops`, `Warp` and
//! `clear_ops` (`engine-edit/src/hit_place.rs:561`, `:701`, `:733` at
//! `6985ad98f`); the one change is that a stretched copy is written as one
//! item per stretch span (`crate::items::copies`), `item` having no
//! stretch markers.
//!
//! [`render`] makes the whole lane; [`render_changed`] only where a new
//! layout plays something else than the one before it, so what a hand did to
//! the lane's other slices stays as the hand left it.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use audio_item::AudioItem;
use editing::render::{Joins, Piece, TrackLanes, Warp};
use editing::standing::PLACED;
use item::{Fade, Item, ItemAction, ItemId};

use crate::{
    items::{self, Placed},
    takes::source_of,
};
use vocal_tuning::Tuning;

/// Two times this close are one edge, seconds (`render_ops`' `EDGE`).
const EDGE: f64 = 1e-6;
/// Two places this close are one, seconds: a thousandth of a sample's worth.
const SAME: f64 = 2e-8;
/// Two places of a recording this close play on from one another, seconds:
/// half a sample.
const PLACE: f64 = 1e-5;
/// Two changes this close are one, and a scrap no longer than this beside
/// silence is no sound of its own, seconds.
const NEAR: f64 = 0.010;
/// The shortest silence that is a hole in a lane, seconds.
const HOLE: f64 = 0.001;
/// The most of a recording two slices side by side leave out between them,
/// seconds.
const SKIPPED: f64 = 1.0;
/// Further than this from what was laid somewhere, another part of the
/// recording plays there, not the same one nudged, seconds.
const ELSEWHERE: f64 = 0.050;
/// The fade beside a hole, seconds.
const HOLE_FADE: f64 = 0.002;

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
    out.extend(laid(lanes, pieces, (start, end), joins, new_id));
    keep_unchanged(&lanes.edit, &mut out);
    out
}

fn source_ends(items: &[Item]) -> Vec<f64> {
    // A source can overlap several later takes. Its end still bounds
    // the search even after a shorter take has ended.
    if items.len() < 16 || !items.is_sorted_by(|a, b| a.position <= b.position) {
        return Vec::new();
    }
    let mut end = f64::NEG_INFINITY;
    items
        .iter()
        .map(|item| {
            end = end.max(item.end());
            end
        })
        .collect()
}

fn candidates<'a>(items: &'a [Item], ends: &[f64], from: f64, to: f64) -> &'a [Item] {
    if ends.is_empty() {
        return items;
    }
    let start = ends.partition_point(|end| *end <= from + EDGE);
    let count = items[start..].partition_point(|item| item.position < to - EDGE);
    &items[start..start + count]
}

#[test]
fn a_cut_visits_its_source_and_any_overlapping_recording() {
    let mut items: Vec<_> = (0..1000)
        .map(|i| Item::new(ItemId(i + 1), track::TrackId(1), "audio", i as f64, 1.))
        .collect();
    items[497].length = 5.;
    let ends = source_ends(&items);
    let here = candidates(&items, &ends, 500., 501.);
    assert_eq!(here.len(), 4);
    let matching = |items: &[Item]| {
        items
            .iter()
            .filter(|item| item.end() > 500. + EDGE && item.position < 501. - EDGE)
            .map(|item| item.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(matching(here), matching(&items));
    assert_eq!(candidates(&items, &ends, 950., 951.).len(), 1);
    items.swap(1, 999);
    assert_eq!(candidates(&items, &source_ends(&items), 500., 501.).len(), items.len());
}

/// `pieces` as new items on the edit lane, nothing there cleared.
fn laid(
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
    // A seam the placement crossfades (the wire's 0.3) is that long, the
    // piece after starting where it says; one it leaves to the host (0.2)
    // reaches back by the crossfade.
    let seam_fade = |next: &Piece| match next.crossfade {
        Some(x) if x > 1e-4 => x,
        _ => joins.crossfade,
    };
    let ends = source_ends(&lanes.source);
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
        let under: Vec<&Item> = candidates(&lanes.source, &ends, from, to)
            .iter()
            .filter(|c| c.end() > from + EDGE && c.position < to - EDGE)
            .collect();
        let last_heard = under.iter().rposition(|source| !source.muted);
        for (n, source) in under.iter().enumerate() {
            let (a, b) = (source.position.max(from), source.end().min(to));
            let offset = source.content_time(a);
            // The piece's own ends crossfade; where a source item starts or
            // ends inside it (a join between two, one laid over another) the
            // source lane's own fades are kept.
            // A mic whose take ends a hair before the others' ends with them.
            let first = source.position <= from + reach_back + fade_in + EDGE;
            let last = source.end() >= to - fade_out - EDGE;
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
            } else if Some(n) == last_heard
                && let Some(reach) = piece.drawn_to
            {
                // The wire's 0.2: drawn from just past its attack.
                if let Some((longer, mut markers)) = items::draw_out(placed.length, offset, reach - placed.at) {
                    // Counted in seconds played: as many of its content as its rate.
                    for (_, content) in &mut markers {
                        *content = offset + (*content - offset) * source.rate;
                    }
                    placed.length = longer;
                    placed.markers = Some(markers);
                }
            }
            out.extend(items::copies(source, lanes.edit_lane, &placed, &lanes.guide, new_id));
        }
    }
    out
}

/// What makes one track's edit lane, which plays the layout `was`, play
/// `pieces` instead: only where the two differ ([`changed`]). Every slice
/// elsewhere is left as it is, whatever a hand did to it, and one the change
/// reaches keeps its mute, its gain, its pitch and its id. What a hand took out of the
/// lane isn't brought back by a piece that moves over it, and nothing is
/// changed inside `kept`: stretches a hand laid something else in
/// ([`laid_by_hand`]).
pub fn render_changed(
    lanes: &TrackLanes,
    was: &[Piece],
    pieces: &[Piece],
    span: (f64, f64),
    joins: Joins,
    kept: &[(f64, f64)],
    new_id: &mut dyn FnMut() -> ItemId,
) -> Vec<ItemAction> {
    let changes: Vec<(f64, f64)> = changed(was, pieces, joins.crossfade)
        .into_iter()
        .flat_map(|change| kept.iter().fold(vec![change], |left, kept| less(left, *kept)))
        .collect();
    if changes.is_empty() {
        return Vec::new();
    }
    let lay = |pieces: &[Piece]| laid_out(lanes, pieces, span, joins);
    let laid = lay(was);
    let gone = taken_out(&laid, &lanes.edit);
    let new = lay(pieces);
    let mut first = 0;
    let mut done: Vec<Slice> = Vec::new();
    let mut ahead: VecDeque<Slice> = lanes
        .edit
        .iter()
        .map(|item| Slice {
            item: item.clone(),
            made: false,
        })
        .collect();
    for (from, to) in changes {
        while let Some(slice) = ahead.pop_front_if(|slice| slice.item.end() < from - EDGE) {
            done.push(slice);
        }
        let mut touched = Vec::new();
        while let Some(slice) = ahead.pop_front_if(|slice| slice.item.position <= to + EDGE) {
            touched.push(slice);
        }
        let seams = seams(&laid, &touched, &lanes.ridden);
        while new.get(first).is_some_and(|item| item.end() < from - EDGE) {
            first += 1;
        }
        let here: Vec<Item> = new[first..]
            .iter()
            .take_while(|item| item.position <= to + EDGE)
            .flat_map(|item| without(item, &gone))
            .flat_map(|item| in_parts(item, &seams))
            .filter(|item| item.end() >= from - EDGE && item.position <= to + EDGE)
            .collect();
        for slice in spliced(&touched, here, (from, to), joins.crossfade, &lanes.ridden)
            .into_iter()
            .rev()
        {
            ahead.push_front(slice);
        }
    }
    done.extend(ahead);
    written(&lanes.edit, &done, new_id)
}

/// `pieces` as the slices they are on the lane, in order.
fn laid_out(lanes: &TrackLanes, pieces: &[Piece], span: (f64, f64), joins: Joins) -> Vec<Item> {
    let mut items: Vec<Item> = laid(lanes, pieces, span, joins, &mut || ItemId(0))
        .into_iter()
        .filter_map(|action| {
            if let ItemAction::AddItem { item } = action {
                Some(item)
            } else {
                None
            }
        })
        .collect();
    items.sort_by(|a, b| a.position.total_cmp(&b.position));
    items
}

/// The stretches of the track's edit lane that play another part of the
/// recording, or another one, than the layout `was` it was cut by: bars
/// pasted there, a fill replaced. In order, those that touch as one, each
/// inside its slices' fades.
pub fn laid_by_hand(lanes: &TrackLanes, was: &[Piece], span: (f64, f64), joins: Joins) -> Vec<(f64, f64)> {
    let laid = laid_out(lanes, was, span, joins);
    let as_laid = |slice: &Item, at: f64| {
        let begun = laid.partition_point(|item| item.position <= at);
        laid[..begun]
            .iter()
            .rev()
            .take(4)
            .filter(|item| at < item.end() && source_of(item) == source_of(slice))
            .any(|item| (item.content_time(at) - slice.content_time(at)).abs() < ELSEWHERE)
    };
    let mut out: Vec<(f64, f64)> = Vec::new();
    let mut reached = f64::NEG_INFINITY;
    for slice in &lanes.edit {
        if as_laid(slice, f64::midpoint(slice.position, slice.end())) {
            continue;
        }
        let (from, to) = (slice.position + slice.fade_in.seconds, slice.end() - slice.fade_out.seconds);
        match out.last_mut() {
            // Side by side, however long they crossfade.
            Some((_, till)) if slice.position - reached <= NEAR => *till = till.max(to),
            _ => out.push((from, to)),
        }
        reached = reached.max(slice.end());
    }
    out
}

/// A piece as it sounds: from where to where, crossfades with it.
struct Sounding {
    from: f64,
    to: f64,
    shift: f64,
    warp: Option<Warp>,
}

impl Sounding {
    /// What of the recording it plays at `t`.
    fn content(&self, t: f64) -> f64 {
        let undrawn = self.warp.filter(|w| t > w.from).map_or(t, |w| w.from + (t - w.from) * w.rate);
        undrawn - self.shift
    }
}

fn sounding(pieces: &[Piece], crossfade: f64) -> Vec<Sounding> {
    let mut out: Vec<Sounding> = pieces
        .iter()
        .enumerate()
        .map(|(k, piece)| {
            let reach_back = if k == 0 || piece.crossfade.is_some() { 0.0 } else { crossfade };
            // One that doesn't say where it is drawn from: its whole decay.
            let warp = Warp::of(&Piece {
                drawn_from: piece.drawn_from.or(Some(piece.start)),
                ..*piece
            });
            Sounding {
                from: piece.start - reach_back,
                to: if warp.is_some() { piece.reach() } else { piece.end },
                shift: piece.shift,
                warp,
            }
        })
        .collect();
    out.sort_by(|a, b| a.from.total_cmp(&b.from));
    out
}

/// The stretches of the timeline where `now` plays something else than
/// `was`, in order, those near one another as one. `crossfade`: the seam of a
/// piece that leaves its own to the host.
#[must_use]
pub fn changed(was: &[Piece], now: &[Piece], crossfade: f64) -> Vec<(f64, f64)> {
    let (was, now) = (sounding(was, crossfade), sounding(now, crossfade));
    let mut edges: Vec<f64> = was
        .iter()
        .chain(&now)
        .flat_map(|s| [s.from, s.to, s.warp.map_or(s.from, |w| w.from)])
        .collect();
    edges.sort_by(f64::total_cmp);
    edges.dedup_by(|a, b| (*a - *b).abs() < SAME);
    // What sounds from `a` to `b`, between two edges: a seam is two pieces.
    let plays = |pieces: &[Sounding], (a, b): (f64, f64)| -> Vec<(f64, f64)> {
        let middle = (a + b) / 2.0;
        let begun = pieces.partition_point(|s| s.from <= middle);
        pieces[..begun]
            .iter()
            .rev()
            .take(4)
            .filter(|s| middle < s.to)
            .map(|s| (s.content(a), s.content(b)))
            .collect()
    };
    let mut out: Vec<(f64, f64)> = Vec::new();
    for pair in edges.windows(2) {
        let between = (pair[0], pair[1]);
        let (before, after) = (plays(&was, between), plays(&now, between));
        let alike = before.len() == after.len()
            && before
                .iter()
                .zip(&after)
                .all(|(b, a)| (b.0 - a.0).abs() < EDGE && (b.1 - a.1).abs() < EDGE);
        if alike {
            continue;
        }
        match out.last_mut() {
            Some((_, till)) if between.0 - *till < NEAR => *till = between.1,
            _ => out.push(between),
        }
    }
    out
}

/// A stretch of one recording, content seconds.
struct Stretch {
    file: String,
    from: f64,
    to: f64,
}

/// `spans` without `from..to`, no scrap shorter than [`HOLE`] left of one it
/// cuts.
fn less(spans: Vec<(f64, f64)>, (from, to): (f64, f64)) -> Vec<(f64, f64)> {
    if !spans.iter().any(|(a, b)| *a < to && from < *b) {
        return spans;
    }
    spans
        .into_iter()
        .flat_map(|(a, b)| [(a, b.min(from)), (a.max(to), b)])
        .filter(|(a, b)| b - a > HOLE)
        .collect()
}

/// What a hand took out of `lane`: what the layout it was cut by (`laid`)
/// plays where it is silent, and it plays nowhere else.
fn taken_out(laid: &[Item], lane: &[Item]) -> Vec<Stretch> {
    let mut heard: Vec<(f64, f64)> = Vec::new();
    for item in lane {
        match heard.last_mut() {
            Some((_, till)) if item.position <= *till + HOLE => *till = till.max(item.end()),
            _ => heard.push((item.position, item.end())),
        }
    }
    // Each silence once, though it runs over many slices: with what those
    // leave out between them.
    let mut holes: Vec<Stretch> = Vec::new();
    let mut reached = f64::NEG_INFINITY;
    for item in laid {
        let Some(file) = source_of(item) else { continue };
        let begun = heard.partition_point(|(_, till)| *till <= item.position);
        let silent = heard[begun..]
            .iter()
            .take_while(|(from, _)| *from < item.end())
            .fold(vec![(item.position, item.end())], |silent, sounds| less(silent, *sounds));
        for (at, till) in silent {
            let (from, to) = (item.content_time(at), item.content_time(till));
            match holes.last_mut() {
                Some(hole) if at - reached <= HOLE && hole.file == file && (hole.from..hole.to + SKIPPED).contains(&from) => {
                    hole.to = hole.to.max(to);
                }
                _ => holes.push(Stretch {
                    file: file.to_owned(),
                    from,
                    to,
                }),
            }
            reached = till;
        }
    }
    holes
        .into_iter()
        .flat_map(|hole| {
            let left = lane
                .iter()
                .filter(|item| source_of(item) == Some(hole.file.as_str()))
                .fold(vec![(hole.from, hole.to)], |left, item| less(left, content_of(item)));
            left.into_iter().map(move |(from, to)| Stretch {
                file: hole.file.clone(),
                from,
                to,
            })
        })
        .filter(|hole| hole.to - hole.from > HOLE)
        .collect()
}

/// What of its recording `item` plays.
fn content_of(item: &Item) -> (f64, f64) {
    (item.content_time(item.position), item.content_time(item.end()))
}

/// `item` without what is `gone`, faded where it is cut.
fn without(item: &Item, gone: &[Stretch]) -> Vec<Item> {
    let whole = (item.position, item.end());
    let left = gone
        .iter()
        .filter(|stretch| source_of(item) == Some(stretch.file.as_str()))
        .fold(vec![whole], |left, stretch| {
            less(left, (item.timeline_time(stretch.from), item.timeline_time(stretch.to)))
        });
    left.into_iter()
        .map(|(from, to)| {
            let mut part = item.clone();
            if (from, to) != whole {
                put(&mut part, from, to);
            }
            if from > whole.0 {
                part.fade_in = Fade::linear(HOLE_FADE);
            }
            if to < whole.1 {
                part.fade_out = Fade::linear(HOLE_FADE);
            }
            part
        })
        .collect()
}

/// Where one slice ends and the next starts with something else set on it:
/// a hit's ring muted, or a muted hit before one that isn't.
struct Seam {
    file: String,
    /// What of the recording the part before plays to, and the one after
    /// from: they may crossfade.
    until: f64,
    from: f64,
    fades: (Fade, Fade),
    /// For two hits that lie apart: what of the recording has to play as
    /// one for the seam to be needed, half of each at least.
    both: Option<(f64, f64)>,
}

/// The seams of `slices`, in order: those a hand cut, which the layout they
/// were cut by (`laid`) has not, and those between two hits.
fn seams(laid: &[Item], slices: &[Slice], ridden: &BTreeSet<ItemId>) -> Vec<Seam> {
    let of_the_layout = |at: f64| {
        let next = laid.partition_point(|item| item.position < at - NEAR);
        laid.get(next).is_some_and(|item| item.position <= at + NEAR)
    };
    let has_ride = |item: &Item| ridden.contains(&item.id);
    slices
        .windows(2)
        .filter_map(|pair| {
            let (one, other) = (&pair[0].item, &pair[1].item);
            let differ = !alike(one, other) || (one.id != other.id && (has_ride(one) || has_ride(other)));
            if !differ || one.backwards() || other.backwards() || source_of(one) != source_of(other) {
                return None;
            }
            let file = source_of(one)?.to_owned();
            let at = other.position;
            let (first, last) = (content_of(one), content_of(other));
            let goes_on = (one.end() - at).abs() <= one.fade_out.seconds + HOLE && continues(one, other, at);
            if goes_on && !of_the_layout(at) {
                return Some(Seam {
                    file,
                    until: first.1,
                    from: last.0,
                    fades: (one.fade_out, other.fade_in),
                    both: None,
                });
            }
            let fade = Fade::linear(HOLE_FADE);
            (first.0 < last.0 && last.0 - first.1 < SKIPPED).then(|| Seam {
                file,
                until: last.0 + HOLE_FADE,
                from: last.0,
                fades: (fade, fade),
                both: Some((f64::midpoint(first.0, last.0), f64::midpoint(last.0, last.1))),
            })
        })
        .collect()
}

/// `item` cut again at the `seams` in what it plays, so each part gets what
/// was set on it.
fn in_parts(item: Item, seams: &[Seam]) -> Vec<Item> {
    let whole = content_of(&item);
    let mut out = vec![item];
    for seam in seams {
        let Some(last) = out.last_mut() else { continue };
        let (from, to) = content_of(last);
        let inside = from + NEAR < seam.from && seam.until < to - NEAR;
        // The ring of one drawn on over the start of the next is its own.
        let as_one = seam.both.is_none_or(|(from, to)| whole.0 < from && to < whole.1);
        if !inside || !as_one || last.backwards() || source_of(last) != Some(seam.file.as_str()) {
            continue;
        }
        let mut after = last.clone();
        let (start, end) = (last.position, last.end());
        put(&mut after, last.timeline_time(seam.from), end);
        after.fade_in = seam.fades.1;
        put(last, start, last.timeline_time(seam.until));
        last.fade_out = seam.fades.0;
        out.push(after);
    }
    out
}

/// One slice of a lane being changed.
#[derive(Clone)]
struct Slice {
    item: Item,
    /// Made by the change: not one of the lane's, no id of its own yet.
    made: bool,
}

/// A slice reaching out of a change, and whether what is new goes on from it.
struct Side {
    slice: Slice,
    met: bool,
}

/// `item` playing from `start` to `end`, its content where it was.
fn put(item: &mut Item, start: f64, end: f64) {
    let mut now = items::cut_down(item, item.content_time(start).max(0.0), end - start, item.rate);
    now.position = start;
    // A splice can make both sides of the same slice. The second is
    // already a copy and never goes through trimmed().
    let (head, tail) = editing::render::partial_fades(item, start - item.position, end - item.position);
    if head {
        now.fade_in = Fade::NONE;
    }
    if tail {
        now.fade_out = Fade::NONE;
    }
    *item = now;
}

/// Whether `new` plays on, at `at`, what `held` plays.
fn continues(held: &Item, new: &Item, at: f64) -> bool {
    source_of(held) == source_of(new) && (held.rate - new.rate).abs() < EDGE && (held.content_time(at) - new.content_time(at)).abs() < PLACE
}

/// Whether two items sound the same, wherever and whatever they play.
fn alike(a: &Item, b: &Item) -> bool {
    // What it keeps in phase with is worked out from its place, and where
    // an edit put it is no part of how it sounds.
    fn own(item: &Item) -> impl Iterator<Item = (&String, &item::KindValue)> {
        item.data.iter().filter(|(name, _)| !name.starts_with("guide") && *name != PLACED)
    }
    // A drawn piece may preserve pitch just to compensate for its rate.
    // Compare both at the same rate before deciding this was a hand cut.
    let (pitch, preserve_pitch) = carried_pitch(b, a);
    let like = Item {
        pitch,
        preserve_pitch,
        id: b.id,
        position: b.position,
        length: b.length,
        offset: b.offset,
        rate: b.rate,
        fade_in: b.fade_in,
        fade_out: b.fade_out,
        snap_offset: b.snap_offset,
        beats: b.beats,
        data: b.data.clone(),
        takes: b.takes.clone(),
        stretch_markers: b.stretch_markers.clone(),
        ..a.clone()
    };
    like == *b && own(a).eq(own(b))
}

/// The slice of `had` that played most of what `new` plays from `from` to
/// `to`: at least half of it.
fn owner<'i>(new: &Item, (from, to): (f64, f64), had: &'i [Slice]) -> Option<&'i Item> {
    let (a, b) = (new.content_time(from), new.content_time(to));
    let recording = source_of(new);
    had.iter()
        .map(|slice| &slice.item)
        .map(|held| {
            let (from, to) = content_of(held);
            (to.min(b) - from.max(a), held)
        })
        // Only compare recording names for plausible owners. Keep lane
        // order so the last equally good match still wins.
        .filter(|(shared, held)| *shared >= (b - a) / 2.0 && source_of(held) == recording)
        .max_by(|(one, _), (other, _)| one.total_cmp(other))
        .map(|(_, held)| held)
}

fn carried_pitch(new: &Item, held: &Item) -> (f64, bool) {
    if (held.rate - new.rate).abs() < 1e-9 || !(held.preserve_pitch || new.preserve_pitch) {
        (held.pitch, held.preserve_pitch)
    } else {
        // One of them drawn out, the other not: as high as it sounded.
        let by_rate = |item: &Item| if item.preserve_pitch { 0.0 } else { 12.0 * item.rate.log2() };
        let pitch = (held.pitch + by_rate(held) - by_rate(new)).clamp(-item::MAX_PITCH, item::MAX_PITCH);
        (pitch, new.preserve_pitch)
    }
}

/// `new` with what a hand set on `held`, whose sound it plays.
fn carry(item: &mut Item, held: &Item) {
    item.muted = held.muted;
    audio_item::set_inverted(&mut item.data, audio_item::inverted(&held.data));
    item.color = held.color;
    item.notes.clone_from(&held.notes);
    (item.pitch, item.preserve_pitch) = carried_pitch(item, held);
    if let (Some(own), Some(set)) = (AudioItem::from_data(&item.data), AudioItem::from_data(&held.data))
        && (own.gain, own.channels, own.pan) != (set.gain, set.channels, set.pan)
    {
        let audio = AudioItem {
            gain: set.gain,
            channels: set.channels,
            pan: set.pan,
            ..own
        };
        item.data = audio.write_into(&item.data);
    }
    // Its tuned notes, at seconds of the recording: right wherever it's cut.
    if let Some(tuning) = Tuning::from_data(&held.data) {
        item.data = tuning.write_into(&item.data);
    }
}

/// The slices `touched` with `new` played from `from` to `to`: what reaches
/// in from outside plays on where `new` goes on with it, else crossfades
/// into it over `crossfade`. One of the `ridden` stays a slice of its own.
fn spliced(touched: &[Slice], new: Vec<Item>, (from, to): (f64, f64), crossfade: f64, ridden: &BTreeSet<ItemId>) -> Vec<Slice> {
    let mut out = Vec::new();
    let (mut before, mut after): (Vec<Side>, Vec<Side>) = (Vec::new(), Vec::new());
    for slice in touched {
        let (at, till) = (slice.item.position, slice.item.end());
        if till < from - EDGE || at > to + EDGE {
            out.push(slice.clone());
            continue;
        }
        let (head, tail) = (at < from - EDGE, till > to + EDGE);
        if tail {
            let slice = Slice {
                item: slice.item.clone(),
                made: slice.made || head,
            };
            after.push(Side { slice, met: false });
        }
        if head {
            before.push(Side {
                slice: slice.clone(),
                met: false,
            });
        }
    }
    // How far what is new goes past an end of the change, and its fade there.
    let past = |sides: &[Side]| {
        if sides.is_empty() {
            (0.0, HOLE_FADE)
        } else {
            (crossfade, crossfade)
        }
    };
    for item in new {
        let (enters, leaves) = (item.position < from - EDGE, item.end() > to + EDGE);
        let inside = (if enters { from } else { item.position }, if leaves { to } else { item.end() });
        let length = inside.1 - inside.0;
        let on = |sides: &[Side], at: f64| sides.iter().position(|side| !side.met && continues(&side.slice.item, &item, at));
        let left = if enters { on(&before, from) } else { None };
        let right = if leaves { on(&after, to) } else { None };
        // A scrap past a seam is the slice's it runs on from.
        let held = if length > NEAR { owner(&item, inside, touched) } else { None };
        let held = held
            .or_else(|| left.map(|k| &before[k].slice.item))
            .or_else(|| right.map(|k| &after[k].slice.item))
            .or_else(|| owner(&item, inside, touched));
        let mut made = item;
        if let Some(held) = held {
            carry(&mut made, held);
        }
        let of = held.map(|held| held.id);
        let same_ride = |side: &Side| {
            let id = side.slice.item.id;
            of == Some(id) || !(ridden.contains(&id) || of.is_some_and(|of| ridden.contains(&of)))
        };
        let left = left.filter(|k| alike(&before[*k].slice.item, &made) && same_ride(&before[*k]));
        let right = right.filter(|k| alike(&after[*k].slice.item, &made) && same_ride(&after[*k]));
        let (start, fade_in) = if enters {
            (from, Fade::linear(past(&before).1))
        } else {
            (made.position, made.fade_in)
        };
        let (end, fade_out) = if leaves {
            let (reach, fade) = past(&after);
            ((to + reach).min(made.end()), Fade::linear(fade))
        } else {
            (made.end(), made.fade_out)
        };
        match (left, right) {
            // One slice again.
            (Some(l), Some(r)) => {
                let rest = after.remove(r).slice.item;
                let held = &mut before[l];
                let start = held.slice.item.position;
                put(&mut held.slice.item, start, rest.end());
                held.slice.item.fade_out = rest.fade_out;
                held.met = true;
            }
            (Some(l), None) => {
                let held = &mut before[l];
                let start = held.slice.item.position;
                put(&mut held.slice.item, start, end);
                held.slice.item.fade_out = fade_out;
                held.met = true;
            }
            (None, Some(r)) => {
                let held = &mut after[r];
                let end = held.slice.item.end();
                put(&mut held.slice.item, start, end);
                held.slice.item.fade_in = fade_in;
                held.met = true;
            }
            (None, None) => {
                // The end of a slice that isn't there is none of its own.
                let alone = (enters && before.is_empty()) || (leaves && after.is_empty());
                if (enters || leaves) && length < if alone { NEAR } else { HOLE } {
                    continue;
                }
                put(&mut made, start, end);
                (made.fade_in, made.fade_out) = (fade_in, fade_out);
                out.push(Slice { item: made, made: true });
            }
        }
    }
    for Side { mut slice, met } in before {
        let (start, end) = (slice.item.position, slice.item.end());
        if !met && end > from + EDGE {
            put(&mut slice.item, start, end.min(from + crossfade));
            slice.item.fade_out = Fade::linear(crossfade);
        }
        out.push(slice);
    }
    for Side { mut slice, met } in after {
        let (start, end) = (slice.item.position, slice.item.end());
        if !met && start < to - EDGE {
            put(&mut slice.item, to, end);
            slice.item.fade_in = Fade::linear(crossfade);
        }
        out.push(slice);
    }
    out.sort_by(|a, b| a.item.position.total_cmp(&b.item.position));
    out
}

/// What makes the lane `edit` the slices `now`: those gone removed, those
/// with other edges trimmed, those made added.
fn written(edit: &[Item], now: &[Slice], new_id: &mut dyn FnMut() -> ItemId) -> Vec<ItemAction> {
    let near = |a: f64, b: f64| (a - b).abs() < SAME;
    let kept: BTreeMap<ItemId, &Item> = now
        .iter()
        .filter(|slice| !slice.made)
        .map(|slice| (slice.item.id, &slice.item))
        .collect();
    let mut out = Vec::new();
    let mut added: Vec<&Item> = Vec::new();
    for was in edit {
        let Some(item) = kept.get(&was.id).copied() else {
            out.push(ItemAction::RemoveItem { id: was.id });
            continue;
        };
        let places = near(was.position, item.position) && near(was.end(), item.end());
        if places && near(was.fade_in.seconds, item.fade_in.seconds) && near(was.fade_out.seconds, item.fade_out.seconds) {
            continue;
        }
        if was.locked {
            // A locked item can't be trimmed: a copy of it takes its place.
            out.push(ItemAction::RemoveItem { id: was.id });
            added.push(item);
        } else {
            let fades = (item.fade_in.seconds, item.fade_out.seconds);
            out.extend(items::trimmed(was, item.position, item.end(), fades.0, fades.1, new_id));
        }
    }
    added.extend(now.iter().filter(|slice| slice.made).map(|slice| &slice.item));
    added.sort_by(|a, b| a.position.total_cmp(&b.position));
    for item in added {
        let mut item = item.clone();
        item.id = new_id();
        let (fade_in, fade_out) = items::fitted(item.fade_in.seconds, item.fade_out.seconds, item.length);
        (item.fade_in.seconds, item.fade_out.seconds) = (fade_in.seconds, fade_out.seconds);
        out.push(ItemAction::AddItem { item });
    }
    keep_unchanged(edit, &mut out);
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
    // Said of what is laid down, once this has answered.
    like.data.remove(PLACED);
    like.data.extend(was.data.get(PLACED).map(|at| (PLACED.to_owned(), at.clone())));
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
            out.extend(items::trimmed(item, end, till, 0.0, item.fade_out.seconds, new_id));
        }
    }
    if head {
        out.extend(items::trimmed(item, at, start, item.fade_in.seconds, 0.0, new_id));
    } else if !tail {
        out.push(ItemAction::RemoveItem { id: item.id });
    }
    out
}

#[test]
fn a_splice_uses_the_last_tied_owner_of_at_least_half_the_audio() {
    let audio = |id, length, file: &str| {
        let mut item = Item::new(ItemId(id), track::TrackId(1), "audio", 0., length);
        item.data.insert("source".into(), item::KindValue::Text(file.into()));
        Slice { item, made: false }
    };
    let new = audio(4, 2., "one");
    let had = [audio(1, 1., "one"), audio(2, 1., "one"), audio(3, 2., "two")];
    let found = owner(&new.item, (0., 2.), &had).unwrap();
    assert!(core::ptr::eq(found, &had[1].item));
    assert!(owner(&new.item, (0.1, 2.), &had).is_none());
}
