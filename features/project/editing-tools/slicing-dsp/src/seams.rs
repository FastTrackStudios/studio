//! Where slices meet, on every mic edited together: a seam's edges, a
//! slice's own, and the gaps between slices filled. Shared by the audio
//! editor, which works them out under the pointer, and the engine, which is
//! asked for them.
//!
//! **A gap** is a silence the edit left on one mic, not one the recording
//! has there ([`Mic::gaps`]): a stop of the take, or bleed stripped from
//! between a tom's hits, is the recording's own.

use std::collections::{BTreeMap, BTreeSet};

use item::{Item, ItemAction, ItemId, Items};

use crate::items::{TAIL_LEAST_RATE, cut_down, fitted, keep_in_phase, keep_pitch};
use crate::takes::source_of;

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
/// The slowest anything is drawn out, while the slice before can play on
/// instead; where it can't, [`TAIL_LEAST_RATE`].
const SLOWEST: f64 = 0.5;
/// Silence this long between a mic's slices is a gap, s.
pub const GAP: f64 = 0.003;
/// How long before a stroke's place its attack may start, s: a slice played
/// on stops this far before one.
const ATTACK_LEAD: f64 = 0.005;
/// Content this far past a source item's edge is still that item's, s: a
/// slice reaches past it by a crossfade.
const PAST_ITS_EDGE: f64 = 0.010;

/// What plays on each mic edited together, in time order.
pub type Mics<'a> = [&'a [Item]];

/// One mic of those edited together, each lane in time order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mic<'a> {
    /// What it plays: its edit lane.
    pub edit: &'a [Item],
    /// What that was cut from: its source lane.
    pub source: &'a [Item],
}

/// A silence between two slices, and the moments of the recording either
/// side of it: the last heard before, the first after, in the source
/// lane's time.
struct Silence {
    at: (f64, f64),
    recorded: (f64, f64),
}

impl Mic<'_> {
    /// The gaps the edit left on this mic, in time order: the silences
    /// longer than [`GAP`] where its recording sounds, not the recording's
    /// own stops, wherever they play now.
    #[must_use]
    pub fn gaps(&self) -> Vec<(f64, f64)> {
        let stops = holes(self.source);
        let inside = |at: f64, (from, to): (f64, f64)| from - GAP <= at && at <= to + GAP;
        self.silences()
            .filter(|gap| {
                let (last, first) = gap.recorded;
                !stops.iter().any(|stop| inside(last, *stop) && inside(first, *stop))
            })
            .map(|gap| gap.at)
            .collect()
    }

    /// Those of [`gaps`](Self::gaps) with no stop of the recording between
    /// their two sides: one that has can't be filled with what was played.
    fn fillable(&self) -> Vec<(f64, f64)> {
        let stops = holes(self.source);
        self.silences()
            .filter(|gap| {
                let (last, first) = gap.recorded;
                !stops.iter().any(|(from, to)| first.min(*to) - last.max(*from) > GAP)
            })
            .map(|gap| gap.at)
            .collect()
    }

    /// Every silence over a place where the source lane sounds.
    fn silences(&self) -> impl Iterator<Item = Silence> + '_ {
        holes(self.edit)
            .into_iter()
            .filter(move |(end, start)| self.source.iter().any(|item| item.position < start - GAP && end + GAP < item.end()))
            .map(move |(end, start)| {
                let (left, right) = Edge {
                    ends: Some(end),
                    starts: Some(start),
                }
                .sides(self.edit);
                let recorded = |side: Option<&Item>, at: f64| side.and_then(|item| self.recorded(item, at)).unwrap_or(at);
                Silence {
                    at: (end, start),
                    recorded: (recorded(left, end), recorded(right, start)),
                }
            })
    }

    /// Where on the source lane is what `item` plays at `at`; none when it
    /// plays nothing of it. Laid out twice there: the place nearest.
    fn recorded(&self, item: &Item, at: f64) -> Option<f64> {
        let (file, content) = (source_of(item)?, item.content_time(at));
        self.source
            .iter()
            .filter(|source| source_of(source) == Some(file))
            .map(|source| (source, source.timeline_time(content)))
            .filter(|(source, t)| source.position - PAST_ITS_EDGE <= *t && *t <= source.end() + PAST_ITS_EDGE)
            .map(|(_, t)| t)
            .min_by(|a, b| (a - at).abs().total_cmp(&(b - at).abs()))
    }
}

/// The silences between `items` (in time order) longer than [`GAP`].
#[must_use]
pub fn holes(items: &[Item]) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    let mut till: Option<f64> = None;
    for item in items {
        if let Some(till) = till
            && item.position - till > GAP
        {
            out.push((till, item.position));
        }
        till = Some(till.map_or(item.end(), |t| t.max(item.end())));
    }
    out
}

/// How far a mic's slices may play past their edges: up to a stop of the
/// recording, and to a stroke that sounds somewhere else.
struct Reach<'a> {
    mic: Mic<'a>,
    stops: Vec<(f64, f64)>,
    /// Where each recording is struck, seconds of its content, in order.
    struck: BTreeMap<String, Vec<f64>>,
    /// And where on the source lane, in order: past the end of a comped
    /// piece the take it is of plays the same stroke the next one does.
    strokes_at: Vec<f64>,
}

impl<'a> Reach<'a> {
    /// `hits`: where the strokes play. `recorded`: where every one of them,
    /// deleted ones too, is on the source lane; with no source lane to look
    /// on, they are read from the slices that play them.
    fn of(mic: Mic<'a>, hits: &[f64], recorded: &[f64]) -> Reach<'a> {
        let (items, times) = if mic.source.is_empty() {
            (mic.edit, hits)
        } else {
            (mic.source, recorded)
        };
        let mut struck: BTreeMap<String, Vec<f64>> = BTreeMap::new();
        for at in times {
            let after = items.partition_point(|item| item.position <= *at);
            // The last few: over a crossfade two sound at once.
            for item in items[..after].iter().rev().take(4).filter(|item| *at < item.end()) {
                if let Some(file) = source_of(item) {
                    struck.entry(file.to_owned()).or_default().push(item.content_time(*at));
                }
            }
        }
        struck.values_mut().for_each(|times| times.sort_by(f64::total_cmp));
        let mut strokes_at = recorded.to_vec();
        strokes_at.sort_by(f64::total_cmp);
        Reach {
            mic,
            stops: holes(mic.source),
            struck,
            strokes_at,
        }
    }

    fn strokes(&self, item: &Item) -> &[f64] {
        source_of(item)
            .and_then(|file| self.struck.get(file))
            .map_or(&[][..], Vec::as_slice)
    }

    /// How long `item` can play on past its end, s.
    fn on(&self, item: &Item) -> f64 {
        let end = item.content_time(item.end());
        let strokes = self.strokes(item);
        let stroke = strokes.get(strokes.partition_point(|at| *at < end - SAME));
        let to_stroke = stroke.map_or(f64::INFINITY, |at| (at - end) / item.rate - ATTACK_LEAD);
        let to_stop = self.mic.recorded(item, item.end()).map_or(f64::INFINITY, |at| {
            let stop = self.stops.iter().find(|(_, to)| *to > at).map(|(from, _)| *from);
            let stop = stop.unwrap_or_else(|| self.mic.source.iter().map(Item::end).fold(at, f64::max));
            let next = self.strokes_at.partition_point(|stroke| *stroke < at - SAME);
            let next = self.strokes_at.get(next).map_or(f64::INFINITY, |stroke| stroke - ATTACK_LEAD);
            stop.min(next) - at
        });
        to_stroke.min(to_stop).max(0.0)
    }

    /// How far before its start `item` can start, s.
    fn back(&self, item: &Item) -> f64 {
        let start = item.content_time(item.position);
        let strokes = self.strokes(item);
        let stroke = strokes[..strokes.partition_point(|at| *at < start - SAME)].last();
        let to_stroke = stroke.map_or(f64::INFINITY, |at| (start - at) / item.rate - ATTACK_LEAD);
        let to_stop = self.mic.recorded(item, item.position).map_or(f64::INFINITY, |at| {
            let stop = self.stops.iter().rev().find(|(from, _)| *from < at).map(|(_, to)| *to);
            let stop = stop.unwrap_or_else(|| self.mic.source.first().map_or(at, |first| first.position));
            let last = self.strokes_at.partition_point(|stroke| *stroke < at - SAME);
            let last = self.strokes_at[..last]
                .last()
                .map_or(f64::NEG_INFINITY, |stroke| stroke + ATTACK_LEAD);
            at - stop.max(last)
        });
        to_stroke.min(to_stop).min(before(item)).max(0.0)
    }
}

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
/// the slice before playing on as recorded. No hit moves, and none sounds
/// again: where playing on would reach the next stroke recorded, the ring
/// is drawn out as slow as it takes, and where there is none to draw it
/// plays on up to that stroke. What is drawn out keeps in phase with mic
/// number `leads`, one that hears the whole kit.
///
/// It doesn't know the recording's own stops: with the source lanes at
/// hand, [`gaps_filled`].
#[must_use]
pub fn filled(mics: &Mics, hits: &[f64], gaps: &[(f64, f64)], leads: usize, new_id: &mut dyn FnMut() -> ItemId) -> Vec<ItemAction> {
    let mics: Vec<(Mic, Vec<(f64, f64)>)> = mics.iter().map(|&edit| (Mic { edit, source: &[] }, gaps.to_vec())).collect();
    each_filled(&mics, hits, &[], leads, new_id).0
}

/// The gaps the edit left on `mics` inside `spans` (anywhere, when none)
/// filled as [`filled`] says, each on the mics that have it, and how many
/// were closed. The recording's own stops stay ([`Mic::gaps`]), and no
/// slice plays over one. `hits` are where the strokes play, `recorded`
/// where each is on the source lanes.
#[must_use]
pub fn gaps_filled(
    mics: &[Mic],
    spans: &[(f64, f64)],
    (hits, recorded): (&[f64], &[f64]),
    leads: usize,
    new_id: &mut dyn FnMut() -> ItemId,
) -> (Vec<ItemAction>, usize) {
    let asked = |(end, start): &(f64, f64)| spans.is_empty() || spans.iter().any(|(from, to)| end < to && start > from);
    let mics: Vec<(Mic, Vec<(f64, f64)>)> = mics
        .iter()
        .map(|mic| (*mic, mic.fillable().into_iter().filter(asked).collect()))
        .collect();
    each_filled(&mics, hits, recorded, leads, new_id)
}

fn same_gap(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).abs() < SAME && (a.1 - b.1).abs() < SAME
}

/// Each mic's own gaps filled, and how many were closed.
fn each_filled(
    mics: &[(Mic, Vec<(f64, f64)>)],
    hits: &[f64],
    recorded: &[f64],
    leads: usize,
    new_id: &mut dyn FnMut() -> ItemId,
) -> (Vec<ItemAction>, usize) {
    let mut gaps: Vec<(f64, f64)> = mics.iter().flat_map(|(_, gaps)| gaps).copied().collect();
    gaps.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    gaps.dedup_by(|a, b| same_gap(*a, *b));
    let reach: Vec<Reach> = mics.iter().map(|(mic, _)| Reach::of(*mic, hits, recorded)).collect();
    // Each on what the one before left: a slice can have a gap either side.
    let mut now: Vec<Vec<Item>> = mics.iter().map(|(mic, _)| mic.edit.to_vec()).collect();
    let (mut out, mut closed) = (Vec::new(), 0);
    for (end, start) in gaps {
        let edge = Edge {
            ends: Some(end),
            starts: Some(start),
        };
        let sides: Vec<Side> = mics
            .iter()
            .zip(&reach)
            .zip(&now)
            .filter(|(((_, own), _), _)| own.iter().any(|gap| same_gap(*gap, (end, start))))
            .filter_map(|((_, reach), items)| {
                let (left, right) = edge.sides(items);
                let (left, right) = left.zip(right)?;
                Some(Side {
                    left,
                    right,
                    on: reach.on(left),
                    back: reach.back(right),
                })
            })
            .collect();
        let guide = now.get(leads).map(Vec::as_slice).unwrap_or_default();
        let (actions, whole) = fill(&sides, hits, (end, start), guide, new_id);
        closed += usize::from(whole);
        for items in &mut now {
            done(items, &actions);
        }
        out.extend(actions);
    }
    (out, closed)
}

/// One mic at a gap: the slice before and the one after, and how far each
/// may play into it as recorded, s.
struct Side<'a> {
    left: &'a Item,
    right: &'a Item,
    on: f64,
    back: f64,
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

/// One gap filled on the mics that have it, all alike, and whether it is
/// closed.
fn fill(
    sides: &[Side],
    hits: &[f64],
    (end, start): (f64, f64),
    guide: &[Item],
    new_id: &mut dyn FnMut() -> ItemId,
) -> (Vec<ItemAction>, bool) {
    let gap = start - end;
    let mut out = Vec::new();
    if sides.is_empty() {
        return (out, false);
    }
    if gap <= REACH && sides.iter().all(|side| side.back >= gap) {
        for Side { left, right, .. } in sides {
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
        return (out, true);
    }
    // The same stretch of every mic, or they'd drift apart; and only what
    // rings after the last hit, or it would move.
    let hit = hits.iter().copied().filter(|hit| *hit < end - SAME).fold(end - RING, f64::max);
    let from = sides
        .iter()
        .map(|side| side.left.position + side.left.fade_in.seconds)
        .fold(hit, f64::max)
        + ATTACK;
    let tail = end - from;
    let rate = tail / (tail + gap);
    let on = sides.iter().map(|side| side.on).fold(f64::INFINITY, f64::min);
    let plays_on = on >= gap + SEAM;
    // A slice drawn out before is slow already.
    let slowest = sides.iter().map(|side| side.left.rate).fold(1.0, f64::min) * rate;
    let drawn_out = tail > LEAST && if plays_on { rate >= SLOWEST } else { slowest >= TAIL_LEAST_RATE };
    if !drawn_out && !plays_on {
        // Up to the stroke or the stop, and silent from there: a stroke
        // heard twice is worse than a gap.
        if on > SEAM {
            for Side { left, .. } in sides {
                let was = Bounds::of(left);
                Bounds {
                    end: end + on,
                    fades: (was.fades.0, SEAM),
                    ..was
                }
                .put(left, &mut out);
            }
        }
        return (out, false);
    }
    if !drawn_out {
        for Side { left, right, .. } in sides {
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
        return (out, true);
    }
    for Side { left, right, .. } in sides {
        let (cut, next) = (left.end() - tail, Bounds::of(right));
        let mut drawn = cut_down(left, left.content_time(cut), start + SEAM - cut, left.rate * rate);
        drawn.id = new_id();
        drawn.position = cut;
        keep_pitch(&mut drawn, left);
        (drawn.fade_in, drawn.fade_out) = fitted(SEAM, SEAM, drawn.length);
        keep_in_phase(&mut drawn, left, guide);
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
    (out, true)
}
