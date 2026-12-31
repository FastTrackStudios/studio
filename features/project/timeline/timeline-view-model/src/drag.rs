//! Pressing, dragging and letting go in the arrangement's lanes, as the
//! action each asks for: an item moved along the timeline (and to another
//! track), an item's edge trimmed, a stretch of time selected, a comp area
//! swiped on a lane; the selected items split at the edit cursor; the zoom
//! changed about the pointer.
//!
//! The view says where the pointer is ([`PointerAt`], and the lane under it
//! on a track whose lanes are shown); [`press`] decides what was grabbed,
//! [`release`] what letting go there asks for. Nothing is sent while the
//! pointer moves: one gesture, one action, one undo step. [`progress`] says
//! where the gesture would land if let go now (presence: drawn in this
//! window and everyone else's by the same theme pages), and [`tool_of`]
//! which tool a press would take up.

use std::collections::HashMap;

use comping::{Area, Choice, CompId, CompingAction, Edge, LaneId};
use item::{Item, ItemAction, ItemId, Items};
use item_editing::{ArrangeError, Edited, Landed, comps_along};
use project::{ProjectAction, ProjectState, lanes::LaneAction, lanes::Owner};
use timeline::{Gesture, MAX_ZOOM, MIN_ZOOM, Pick, Range, RazorArea, Spot, Timeline, TimelineAction, Tool, View};
use track::TrackId;

use crate::Edit;
use crate::bindings::{Bindings, Does, Held, Place};
use crate::gesture::{PointerAt, ZOOM_RANGE};

pub mod along;
pub mod fades;
pub mod gain;
pub mod joins;
pub mod land;
pub mod lanes;
pub mod neighbours;
mod ranges;
use item_editing::pull;
pub(crate) use ranges::Ranges;

use joins::{Join, Part};
pub(crate) use lanes::TakeLanes;

/// How close to an item's edge a press trims it instead of moving it, in pixels.
pub const EDGE_PX: f64 = 6.0;

/// Whether `item` has edges to take, `near` seconds either side of each:
/// drawn narrower than the two together it's only moved, or no press on a
/// cut-up track would move anything with the whole song in view.
#[must_use]
pub fn has_edges(item: &Item, near: f64) -> bool {
    item.end() - item.position >= 2.0 * near
}

/// The shortest an item is trimmed to, and the shortest stretch a drag
/// selects or swipes, in seconds.
pub const SHORTEST: f64 = 0.01;

/// Which edge of an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemEdge {
    Start,
    End,
}

/// What a press in the lanes took hold of.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Grab {
    /// An item's body: it moves (or, `copy`, a copy goes) with the pointer,
    /// `offset` seconds behind it.
    Move {
        item: ItemId,
        track: TrackId,
        position: f64,
        offset: f64,
        copy: bool,
    },
    /// An item's edge: it follows the pointer, the other stays.
    Trim {
        item: ItemId,
        edge: ItemEdge,
        start: f64,
        end: f64,
    },
    /// A stretch of time from `from`.
    Range { from: f64 },
    /// A lane of a track whose lanes are shown: an area of `comp` on `lane`
    /// from `from`.
    Swipe {
        track: TrackId,
        comp: CompId,
        lane: LaneId,
        from: f64,
    },
    /// Where `comp` goes from one take to another, or starts or ends: the
    /// `edge` of its area `index`, at `at` seconds. It follows the pointer,
    /// the area on its other side with it; with Ctrl held the pointer pulls
    /// a crossfade out of it.
    Seam {
        track: TrackId,
        comp: CompId,
        index: u32,
        edge: Edge,
        at: f64,
    },
    /// A rectangle from `from`: the items inside are selected (`add`: as well).
    Marquee { from: PointerAt, add: bool },
    /// A razor area from `from` (`add`: as well as the others).
    Razor { from: PointerAt, add: bool },
    /// This person's razor areas, grabbed at `from` seconds: what's in them moves.
    MoveRazor { from: f64 },
    /// An item's fade handle at `edge`: the fade's length follows the pointer.
    Fade { item: ItemId, edge: ItemEdge },
    /// An item's content, grabbed at `from` seconds: it slips with the pointer.
    Slip { item: ItemId, from: f64 },
    /// The note of an item at `note` seconds, grabbed at `from`: it goes with
    /// the pointer.
    Pull { item: ItemId, from: f64, note: f64 },
    /// An item's edge: its content stretches to follow it, the other stays.
    Stretch { item: ItemId, edge: ItemEdge },
    /// An item's gain line, held `from` down its box (0 the top, 1 the
    /// foot) when it was at `line`: the pointer's `across` is down that box.
    Gain { item: ItemId, from: f64, line: f64 },
    /// An item's fade, held `from` down its box when it bent by `curve` (as
    /// it sounds): the pointer's `across` is down that box.
    FadeCurve {
        item: ItemId,
        edge: ItemEdge,
        from: f64,
        curve: f64,
    },
    /// An item's fade pressed: let go, it's the next shape.
    NextFadeShape { item: ItemId, edge: ItemEdge },
    /// Where two items meet, grabbed at `from` seconds.
    Roll { join: Join, from: f64 },
}

impl Grab {
    /// A changed item is still ours to drag. Only loss of its identity
    /// cancels the press, including either side of a shared edge.
    #[must_use]
    pub fn missing(self, project: &ProjectState) -> bool {
        match self {
            Self::Move { item, .. }
            | Self::Trim { item, .. }
            | Self::Fade { item, .. }
            | Self::Slip { item, .. }
            | Self::Pull { item, .. }
            | Self::Stretch { item, .. }
            | Self::Gain { item, .. }
            | Self::FadeCurve { item, .. }
            | Self::NextFadeShape { item, .. } => project.items.get(item).is_none(),
            Self::Roll { join, .. } => [join.before, join.after].iter().any(|id| project.items.get(*id).is_none()),
            Self::Swipe { track, .. } | Self::Seam { track, .. } => project.tracks.get(track).is_none(),
            Self::Range { .. } | Self::Marquee { .. } | Self::Razor { .. } | Self::MoveRazor { .. } => false,
        }
    }

    /// The items it takes hold of: one, two where they meet, or none.
    pub fn items(self) -> impl Iterator<Item = ItemId> {
        let (one, other) = match self {
            Self::Move { item, .. }
            | Self::Trim { item, .. }
            | Self::Fade { item, .. }
            | Self::Slip { item, .. }
            | Self::Pull { item, .. }
            | Self::Stretch { item, .. }
            | Self::Gain { item, .. }
            | Self::FadeCurve { item, .. }
            | Self::NextFadeShape { item, .. } => (Some(item), None),
            Self::Roll { join, .. } => (Some(join.before), Some(join.after)),
            Self::Swipe { .. }
            | Self::Seam { .. }
            | Self::Range { .. }
            | Self::Marquee { .. }
            | Self::Razor { .. }
            | Self::MoveRazor { .. } => (None, None),
        };
        one.into_iter().chain(other)
    }

    /// The item whose box the pointer's `across` is measured down, when
    /// it's not its track's row.
    #[must_use]
    pub fn boxed(&self) -> Option<ItemId> {
        match self {
            Grab::Gain { item, .. } | Grab::FadeCurve { item, .. } => Some(*item),
            _ => None,
        }
    }

    /// Held again where the pointer is (`across`, with `held`), as Shift is
    /// pressed or let go: the gain line goes on from where it was dragged.
    #[must_use]
    pub fn held_again(self, across: f64, held: Held) -> Grab {
        match self {
            Grab::Gain { item, from, line } => Grab::Gain {
                item,
                from: across,
                line: land::gain_line((from, line), across, held),
            },
            other => other,
        }
    }

    /// The cursor it shows, when its tool's own isn't right.
    #[must_use]
    pub fn cursor(&self) -> Option<&'static str> {
        match self {
            Grab::Gain { .. } | Grab::FadeCurve { .. } => Some("ns-resize"),
            Grab::NextFadeShape { .. } => Some("pointer"),
            Grab::Roll { .. } => Some("col-resize"),
            _ => None,
        }
    }
}

/// What's under the pointer, as a drag can take hold of it.
#[derive(Debug, Clone, Copy, Default)]
pub struct Under<'a> {
    pub item: Option<&'a Item>,
    /// The edge of it, or its fade's handle, the pointer is on.
    pub edge: Option<ItemEdge>,
    pub fade: Option<ItemEdge>,
    /// The fade of it the pointer is over, anywhere along it.
    pub faded: Option<ItemEdge>,
    /// Where it meets the item beside it.
    pub join: Option<Join>,
    /// Whether the pointer is on its gain line.
    pub gain: bool,
    /// How far down its box the pointer is.
    pub across: f64,
    /// The take lane's track, comp and lane.
    pub swipe: Option<(TrackId, CompId, LaneId)>,
    /// Whether it's in one of this person's razor areas.
    pub razor: bool,
}

impl Under<'_> {
    /// What a drag from here with `held` does: of every place this is, the
    /// most particular first, the first those keys do something on (a plain
    /// drag on a take lane swipes; Ctrl+Alt there slips the take under it).
    #[must_use]
    pub fn does(&self, held: Held, bindings: &Bindings) -> Option<Does> {
        let on_item = self.item.is_some();
        let places = [
            (Place::RazorArea, self.razor),
            (Place::FadeHandle, self.fade.is_some()),
            (Place::Crossfade, self.join.is_some_and(|join| !join.touches())),
            (Place::Boundary, self.join.is_some_and(|join| join.touches())),
            (Place::GainLine, self.gain),
            (Place::TakeLane, self.swipe.is_some()),
            (Place::ItemEdge, self.edge.is_some()),
            (Place::Fade, self.faded.is_some()),
            (Place::Item, on_item && self.edge.is_none()),
            (Place::EmptyLane, !on_item),
        ];
        places.into_iter().filter(|(_, here)| *here).find_map(|(place, _)| {
            if place == Place::Item
                && self.across >= 0.5
                && let Some(name) = bindings.gesture("item_lower", held)
            {
                return Does::named(name);
            }
            bindings.does(place, held)
        })
    }
}

/// The fade of `item` that `at` seconds is in.
#[must_use]
pub fn fade_over(item: &Item, at: f64) -> Option<ItemEdge> {
    let into = at - item.position;
    let left = item.end() - at;
    if (0.0..item.fade_in.seconds).contains(&into) {
        Some(ItemEdge::Start)
    } else if (0.0..item.fade_out.seconds).contains(&left) {
        Some(ItemEdge::End)
    } else {
        None
    }
}

/// How near its gain line, as a share of an item's height, a press takes it.
const GAIN_ACROSS: f64 = 0.05;

/// How far down a row an item's fade handles reach: its top quarter.
pub const FADE_HANDLE_ACROSS: f64 = 0.25;

/// The geometry-free planner uses the default reach. The live tool reads
/// the item page’s edge targets in [`crate::tools::edge_margin`].
/// What a press at `at` takes hold of, at `pixels_per_second`, with
/// `held` keys, by `bindings`. `lane` is the lane under the pointer when
/// its track's lanes are shown. Where it lands decides the [`Place`]: one
/// of this person's razor areas, a take lane with a comp to swipe into, an
/// item's edge (within [`EDGE_PX`]) or body (the one drawn on top wins,
/// [`lanes::Depth`]),
/// or empty lane space; the bindings say what a drag from there does.
/// Nothing over no track, or when nothing is bound.
pub fn press(
    project: &ProjectState,
    timeline: &Timeline,
    at: PointerAt,
    lane: Option<LaneId>,
    pixels_per_second: f64,
    held: Held,
    bindings: &Bindings,
) -> Option<Grab> {
    let track = at.track?;
    let in_razor = timeline
        .presence
        .razor
        .iter()
        .any(|area| area.track == track && area.range.contains(at.seconds));
    let near = EDGE_PX / pixels_per_second.max(f64::EPSILON);
    let lanes = TakeLanes::of(project, timeline);
    let here = Range {
        start: at.seconds - near,
        end: at.seconds + near,
    };
    let hit = project
        .items
        .on(track)
        .filter(|item| at.seconds >= item.position - near && at.seconds <= item.end() + near)
        .filter(|item| lanes.under(item, lane, here))
        .max_by(|a, b| lanes::Depth::of(a).against(lanes::Depth::of(b)));
    let wide = hit.filter(|item| has_edges(item, near));
    let edge = wide.and_then(|item| {
        if (at.seconds - item.position).abs() <= near {
            Some(ItemEdge::Start)
        } else if (at.seconds - item.end()).abs() <= near {
            Some(ItemEdge::End)
        } else {
            None
        }
    });
    // A fade handle: the top of the item, where a fade ends (at the item's
    // edge when there's no fade yet), before the edge's trim.
    let fade = wide.filter(|_| at.across <= FADE_HANDLE_ACROSS).and_then(|item| {
        if (at.seconds - (item.position + item.fade_in.seconds)).abs() <= near {
            Some(ItemEdge::Start)
        } else if (at.seconds - (item.end() - item.fade_out.seconds)).abs() <= near {
            Some(ItemEdge::End)
        } else {
            None
        }
    });
    let on_line = |item: &&Item| {
        edge.is_none()
            && timeline.presence.items.contains(&item.id)
            && gain::of(item).is_some_and(|db| (at.across - gain::line(db)).abs() <= GAIN_ACROSS)
    };
    let under = Under {
        item: hit,
        edge,
        fade,
        faded: hit.and_then(|item| fade_over(item, at.seconds)),
        join: hit.and_then(|item| joins::at(project, item, at.seconds, near)),
        gain: hit.as_ref().is_some_and(on_line),
        across: at.across,
        swipe: lane.map(|lane| (track, swipe_comp(project, track), lane)),
        razor: in_razor,
    };
    grab(under.does(held, bindings)?, &under, at).map(|grab| on_seam(project, grab, near))
}

/// `grab`, or, for a swipe begun within `near` seconds of where its lane's
/// area of the comp starts or ends, that seam; for a note pulled that near a
/// stretch marker, the marker's note.
#[must_use]
pub fn on_seam(project: &ProjectState, grab: Grab, near: f64) -> Grab {
    if let Grab::Pull { item, from, .. } = grab {
        let group = along::with_groups(project, &[item]);
        let items: Vec<&Item> = group.iter().filter_map(|id| project.items.get(*id)).collect();
        let note = pull::marker_near(&items, from, near).unwrap_or(from);
        return Grab::Pull { item, from, note };
    }
    let Grab::Swipe { track, comp, lane, from } = grab else {
        return grab;
    };
    let comping = project.comping(Owner::Track(track));
    let Some(made) = comping.comp(comp) else { return grab };
    let edges = made
        .areas
        .iter()
        .zip(0_u32..)
        .flat_map(|(area, index)| [(area, index, Edge::Start, area.start), (area, index, Edge::End, area.end)]);
    // A seam is held from either lane it joins: its own edge, or its neighbour's.
    let nearest = edges
        .filter(|(area, ..)| area.lane == lane)
        .map(|(_, index, edge, at)| (index, edge, at))
        .filter(|(.., at)| (from - at).abs() <= near)
        .min_by(|a, b| (from - a.2).abs().total_cmp(&(from - b.2).abs()));
    nearest.map_or(grab, |(index, edge, at)| Grab::Seam {
        track,
        comp,
        index,
        edge,
        at,
    })
}

/// Which of `areas` the seam held is the `edge` of: the one it was `at`,
/// wherever another person's edit has put it in the list since it was
/// pressed (at `index`). None when they moved it or took it away.
fn held_seam(areas: &[Area], index: u32, edge: Edge, at: f64) -> Option<u32> {
    let edge_of = |area: &Area| match edge {
        Edge::Start => area.start,
        Edge::End => area.end,
    };
    areas
        .iter()
        .zip(0_u32..)
        .filter(|(area, _)| edge_of(area) == at)
        .map(|(_, there)| there)
        .min_by_key(|there| there.abs_diff(index))
}

/// Where a seam pulled to `to` seconds lands: neither it nor the area beside
/// it left shorter than [`SHORTEST`], nor an area it doesn't touch crossed.
fn seam_to(areas: &[Area], index: u32, edge: Edge, to: f64) -> f64 {
    let Some(area) = areas.get(index as usize) else { return to };
    let (before, after) = (
        index.checked_sub(1).and_then(|n| areas.get(n as usize)),
        areas.get(index as usize + 1),
    );
    let (low, high) = match edge {
        Edge::Start => (
            before.map_or(0.0, |other| {
                if other.end == area.start {
                    other.start + SHORTEST
                } else {
                    other.end
                }
            }),
            area.end - SHORTEST,
        ),
        Edge::End => (
            area.start + SHORTEST,
            after.map_or(f64::INFINITY, |other| {
                if other.start == area.end {
                    other.end - SHORTEST
                } else {
                    other.start
                }
            }),
        ),
    };
    to.min(high).max(low)
}

/// The crossfade a seam pulled `length` seconds gives, at `edge` of area
/// `index` and at the edge it shares with the next: each side's fade, no
/// longer than its area has left beside its other fade.
fn seam_fades(areas: &[Area], comp: CompId, index: u32, edge: Edge, length: f64) -> Vec<CompingAction> {
    let Some(area) = areas.get(index as usize) else { return Vec::new() };
    let (at, beside) = match edge {
        Edge::Start => (area.start, index.checked_sub(1)),
        Edge::End => (area.end, Some(index + 1)),
    };
    let faded = |index: u32, edge: Edge| {
        let area = areas.get(index as usize)?;
        let (fade_in, fade_out) = match edge {
            Edge::Start => (length.min(area.length() - area.fade_out), area.fade_out),
            Edge::End => (area.fade_in, length.min(area.length() - area.fade_in)),
        };
        ((fade_in, fade_out) != (area.fade_in, area.fade_out)).then_some(CompingAction::SetCompAreaFades {
            comp,
            index,
            fade_in,
            fade_out,
        })
    };
    let other = if edge == Edge::Start { Edge::End } else { Edge::Start };
    let joined = beside.filter(|beside| {
        areas
            .get(*beside as usize)
            .is_some_and(|next| if edge == Edge::Start { next.end == at } else { next.start == at })
    });
    faded(index, edge)
        .into_iter()
        .chain(joined.and_then(|beside| faded(beside, other)))
        .collect()
}

/// `lane` from `start` to `end` in a comp, as a hand puts it there: ten
/// milliseconds of crossfade at each end, as REAPER gives a comp's, so no
/// seam clicks.
pub(crate) fn seamed(start: f64, end: f64, lane: LaneId) -> Area {
    let fade = f64::min(SEAM, (end - start).max(0.0) / 2.0);
    Area {
        fade_in: fade,
        fade_out: fade,
        ..Area::new(start, end, lane)
    }
}

/// How long a comp's takes cross at a seam made by hand, s.
const SEAM: f64 = 0.01;

/// A click on a take: the comp's area there comes from `lane`, as far as
/// what's recorded on it goes (the rest stays with the take that plays);
/// where the comp has none, `lane`'s item there is put in, as far as the
/// areas beside it. Where a finished edit plays, it is the phrase the comp
/// behind the edit has there. Empty when it's this lane's already, or
/// nothing of it is there.
pub(crate) fn choose(project: &ProjectState, track: TrackId, comp: CompId, lane: LaneId, at: f64) -> Vec<CompingAction> {
    let comping = project.comping(Owner::Track(track));
    let made = comping.comp(comp);
    if made.is_none() && comping.choice() == Some(Choice::Lane(lane)) && over_a_finished(project, track).is_some() {
        return Vec::new();
    }
    let areas = made.map_or(&[][..], |comp| &comp.areas);
    let on_lane = || project.items.on(track).filter(move |item| item.lane == Some(lane));
    let Some(item) = on_lane().find(|item| (item.position..item.end()).contains(&at)) else {
        return Vec::new();
    };
    let put = |start, end| {
        let area = CompingAction::AddCompArea {
            comp,
            area: seamed(start, end, lane),
        };
        match made {
            Some(_) => vec![area],
            None => first_comp(project, track, comp, area),
        }
    };
    let there = areas.iter().zip(0_u32..).find(|(area, _)| (area.start..area.end).contains(&at));
    let edited = match there {
        Some((area, _)) if area.lane == lane => return Vec::new(),
        Some((area, _)) => made_since(project, track, &comping, area.lane),
        None => made.is_none() && over_a_finished(project, track).is_some(),
    };
    let phrase = phrase_behind(project, track, at).filter(|_| edited);
    let within = match (there, phrase) {
        (Some((area, _)), Some(phrase)) => Some((area.start.max(phrase.start), area.end.min(phrase.end))),
        (Some((area, _)), None) => Some((area.start, area.end)),
        (None, phrase) => phrase.map(|phrase| (phrase.start, phrase.end)),
    };
    if let Some((first, last)) = within {
        let (from, to) = goes_on(item, on_lane, first, last);
        // Half a crossfade inside the recording's own ends, so all of it is on it.
        let start = if from > first { from + SEAM / 2.0 } else { first };
        let end = if to < last { to - SEAM / 2.0 } else { last };
        return match there {
            Some((area, index)) if (start, end) == (area.start, area.end) => {
                let taken = CompingAction::SetCompAreaLane { comp, index, lane };
                crossed(&comping, comp, index, &[Edge::Start, Edge::End], taken)
            }
            _ if end - start > SHORTEST => put(start, end),
            _ => Vec::new(),
        };
    }
    let start = areas
        .iter()
        .map(|area| area.end)
        .filter(|end| *end <= at)
        .fold(item.position, f64::max);
    let end = areas
        .iter()
        .map(|area| area.start)
        .filter(|start| *start > at)
        .fold(item.end(), f64::min);
    put(start, end)
}

/// From where to where there is sound on a lane about `item`: it, and what
/// touches or overlaps it.
fn goes_on<'i, I: Iterator<Item = &'i Item>>(item: &Item, on_lane: impl Fn() -> I, first: f64, last: f64) -> (f64, f64) {
    let (mut from, mut to) = (item.position, item.end());
    loop {
        let touching = on_lane().filter(|other| other.position <= to + HOLE && other.end() >= from - HOLE);
        let wider = touching.fold((from, to), |(from, to), other| (from.min(other.position), to.max(other.end())));
        if wider == (from, to) || (wider.0 <= first && wider.1 >= last) {
            return wider;
        }
        (from, to) = wider;
    }
}

/// The comp's area under `at` from the next lane after `playing` (or,
/// `back`, before) that has a take recorded there, round the end. Empty when
/// no other has.
pub(crate) fn swapped(project: &ProjectState, track: TrackId, comp: CompId, playing: LaneId, at: f64, back: bool) -> Vec<CompingAction> {
    let comping = project.comping(Owner::Track(track));
    let lanes = comping.lanes();
    let Some(playing) = comping.lane_index(playing) else {
        return Vec::new();
    };
    let count = lanes.len();
    let next = |by: usize| lanes[(playing + if back { count - by } else { by }) % count].id;
    (1..count)
        .map(next)
        .filter(|lane| !made_since(project, track, &comping, *lane))
        .map(|lane| choose(project, track, comp, lane, at))
        .find(|actions| !actions.is_empty())
        .unwrap_or_default()
}

/// `action` on area `index` of a comp, then a crossfade at each of `edges`
/// where a side of its seam has none: a punch begins hard where its file
/// does, and moved, or another take put there, it would begin mid-word.
fn crossed(comping: &comping::Comping, comp: CompId, index: u32, edges: &[Edge], action: CompingAction) -> Vec<CompingAction> {
    let Ok(mut after) = comping.apply(&action) else {
        return vec![action];
    };
    let mut actions = vec![action];
    for edge in edges {
        let areas = after.comp(comp).map_or(&[][..], |comp| &comp.areas);
        let Some(area) = areas.get(index as usize) else { continue };
        let beside = match edge {
            Edge::Start => index
                .checked_sub(1)
                .and_then(|n| areas.get(n as usize))
                .filter(|other| other.end == area.start),
            Edge::End => areas.get(index as usize + 1).filter(|other| other.start == area.end),
        };
        let hard = match edge {
            Edge::Start => area.fade_in == 0.0 || beside.is_some_and(|other| other.fade_out == 0.0),
            Edge::End => area.fade_out == 0.0 || beside.is_some_and(|other| other.fade_in == 0.0),
        };
        if !hard {
            continue;
        }
        let half = beside.map_or(f64::MAX, comping::Area::length).min(area.length()) / 2.0;
        for faded in seam_fades(areas, comp, index, *edge, SEAM.min(half)) {
            if let Ok(next) = after.apply(&faded) {
                after = next;
                actions.push(faded);
            }
        }
    }
    actions
}

/// A new comp on the takes of `track`, made and chosen, then `area` put in
/// it. Over a finished edit it is that edit, whole, and `area` in it. Named
/// as no comp of its edit group is, so that each track of the group makes
/// its own of what it plays, and none swipes into an old one.
pub(crate) fn first_comp(project: &ProjectState, track: TrackId, comp: CompId, area: CompingAction) -> Vec<CompingAction> {
    let group = project.editing.group_of(track);
    let members = || group.into_iter().flat_map(|group| group.tracks.iter().map(|member| member.track));
    let taken = |name: &String| {
        let mut on = members().chain([track]);
        on.any(|track| project.comping(Owner::Track(track)).comps().iter().any(|comp| comp.name == *name))
    };
    let name = std::iter::once("Comp".to_owned())
        .chain((2_u32..).map(|n| format!("Comp {n}")))
        .find(|name| !taken(name))
        .unwrap_or_default();
    let mut actions = vec![
        CompingAction::CreateComp { id: comp, name },
        CompingAction::SetActiveComp { id: Some(comp) },
    ];
    if let Some(lane) = over_a_finished(project, track) {
        // As far as what plays goes on any mic: each is cut a little apart.
        let mut start = f64::INFINITY;
        let mut end = f64::NEG_INFINITY;
        for member in members().chain([track]) {
            let comping = project.comping(Owner::Track(member));
            match comping.choice() {
                Some(Choice::Lane(playing)) => {
                    for item in project.items.on(member).filter(|item| item.lane == Some(playing)) {
                        start = start.min(item.position);
                        end = end.max(item.end());
                    }
                }
                Some(Choice::Comp(id)) => {
                    for area in comping.comp(id).into_iter().flat_map(|comp| &comp.areas) {
                        start = start.min(area.start);
                        end = end.max(area.end);
                    }
                }
                None => {}
            }
        }
        if start < end {
            actions.push(CompingAction::CompWholeLane { comp, lane, start, end });
        }
    }
    actions.push(area);
    actions
}

/// The lane `track` plays when it, or another track of its edit group, plays
/// a finished edit no comp has ([`finished`]): a gesture on one mic is made
/// on them all.
pub(crate) fn over_a_finished(project: &ProjectState, track: TrackId) -> Option<LaneId> {
    let Some(Choice::Lane(lane)) = project.comping(Owner::Track(track)).choice() else {
        return None;
    };
    let group = project.editing.group_of(track);
    let mut members = group.into_iter().flat_map(|group| group.tracks.iter().map(|member| member.track));
    (finished(project, track).is_some() || members.any(|member| finished(project, member).is_some())).then_some(lane)
}

/// The area `track`'s comps take from a take at `at`. The comps made of a
/// finished edit say it first, the newest before the others: behind the edit
/// it is the phrase that was edited there.
pub(crate) fn phrase_behind(project: &ProjectState, track: TrackId, at: f64) -> Option<Area> {
    let comping = project.comping(Owner::Track(track));
    let made = |area: &Area| made_since(project, track, &comping, area.lane);
    let of_a_take = |area: &&Area| (area.start..area.end).contains(&at) && !made(area);
    let (of_an_edit, others): (Vec<_>, Vec<_>) = comping.comps().iter().partition(|comp| comp.areas.iter().any(made));
    of_an_edit
        .into_iter()
        .rev()
        .chain(others)
        .find_map(|comp| comp.areas.iter().find(of_a_take).copied())
}

/// Whether `lane` of `track` was made from its takes, none of them itself: a
/// kit's cut and quantized lane, or a comp made items.
pub(crate) fn made_since(project: &ProjectState, track: TrackId, comping: &comping::Comping, lane: LaneId) -> bool {
    is_cut(project, track, lane) || made_items(comping, lane)
}

/// Whether `lane` is the one the kit `track` is of is cut on.
fn is_cut(project: &ProjectState, track: TrackId, lane: LaneId) -> bool {
    let group = project.editing.group_of(track);
    let member = group.and_then(|group| group.tracks.iter().find(|member| member.track == track));
    member.and_then(|member| member.lanes).is_some_and(|lanes| lanes.edit == lane)
}

/// Whether `lane` has the name a comp made items gets (that comp's, or
/// REAPER's `C1`), and the first comp takes nothing from it: one that does
/// was comped from it, a take with such a name.
fn made_items(comping: &comping::Comping, lane: LaneId) -> bool {
    let is_number = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    let named = comping.lane(lane).is_some_and(|lane| {
        let name = lane.name.trim();
        let of_a_comp = !name.is_empty() && comping.comps().iter().any(|comp| comp.name == name);
        of_a_comp || name.strip_prefix(['C', 'c']).is_some_and(is_number)
    });
    let first = comping.comps().first();
    named && first.is_some_and(|comp| comp.areas.iter().all(|area| area.lane != lane))
}

/// The lane `track` plays when it is a finished edit that no comp has: a
/// kit's cut and quantized lane, or a comp made items and edited since. A comp of
/// the takes has none of that work, so a comping gesture starts a new one
/// from the lane.
fn finished(project: &ProjectState, track: TrackId) -> Option<LaneId> {
    let comping = project.comping(Owner::Track(track));
    let Some(Choice::Lane(lane)) = comping.choice() else {
        return None;
    };
    let has_no_comp = match comping.comp_to_edit() {
        Some(comp) => !same_sound(project, track, &comping, lane, comp.id),
        None => made_since(project, track, &comping, lane),
    };
    (has_no_comp || is_cut(project, track, lane)).then_some(lane)
}

/// Whether `lane` plays what `comp` does wherever the comp has anything,
/// their crossfades apart.
fn same_sound(project: &ProjectState, track: TrackId, comping: &comping::Comping, lane: LaneId, comp: CompId) -> bool {
    /// Shorter than this is a crossfade, s.
    const CROSSED: f64 = 0.05;
    /// Nearer than this is the same place in a recording, s.
    const SAME: f64 = 1e-3;
    let pieces = |choice: CompingAction| {
        let playing = comping.apply(&choice).unwrap_or_else(|_| comping.clone());
        let audio = project
            .items
            .on(track)
            .filter(|item| item.kind == audio_item::KIND && item.lane.is_some());
        let mut pieces = audio_item::comp::pieces(audio, Some(&playing), |item| project.compings.get(Owner::Item(item)));
        pieces.sort_by(|a, b| a.position.total_cmp(&b.position));
        pieces
    };
    let playing = pieces(CompingAction::PlayLane { lane });
    let comped = pieces(CompingAction::SetActiveComp { id: Some(comp) });
    let at = |pieces: &[Item], at: f64| {
        let last = pieces.partition_point(|piece| piece.position <= at).checked_sub(1)?;
        Some(pieces[last].clone()).filter(|piece| piece.end() > at)
    };
    let mut edges: Vec<f64> = playing
        .iter()
        .chain(&comped)
        .flat_map(|piece| [piece.position, piece.end()])
        .collect();
    edges.sort_by(f64::total_cmp);
    edges.windows(2).filter(|edges| edges[1] - edges[0] > CROSSED).all(|edges| {
        let middle = f64::midpoint(edges[0], edges[1]);
        match (at(&comped, middle), at(&playing, middle)) {
            (None, _) => true,
            (Some(_), None) => false,
            (Some(comped), Some(playing)) => {
                comped.data == playing.data && (comped.content_time(middle) - playing.content_time(middle)).abs() < SAME
            }
        }
    })
}

/// Shorter than this is a rounding, not a hole, s.
const HOLE: f64 = 1e-4;

/// `actions` on `comp` of `track`, and the comp heard after them. Where one
/// of its lanes plays instead (a recording's last take, REAPER's rendered
/// comp), an edit of the comp would change nothing that sounds: the lane is
/// taken into the comp wherever the comp has nothing, and the comp plays.
/// Only what was edited sounds different. (Over a finished edit the comp is
/// a new one, that has it all: [`first_comp`].)
pub(crate) fn heard(project: &ProjectState, track: TrackId, comp: CompId, mut actions: Vec<CompingAction>) -> Vec<CompingAction> {
    let was = project.comping(Owner::Track(track));
    if actions.is_empty() {
        return actions;
    }
    let Some(Choice::Lane(lane)) = was.choice() else {
        // Another take is auditioned over the comp, or nothing is chosen
        // (the comp that played deleted): what's edited is heard.
        let made = actions.iter().any(|action| matches!(action, CompingAction::SetActiveComp { .. }));
        if was.auditioned().is_some() || (was.choice().is_none() && !made) {
            actions.push(CompingAction::SetActiveComp { id: Some(comp) });
        }
        return actions;
    };
    let edited = actions.iter().try_fold(was.clone(), |comping, action| comping.apply(action));
    let Ok(edited) = edited else { return actions };
    let areas = edited.comp(comp).map_or(&[][..], |comp| &comp.areas);
    let mut playing: Vec<(f64, f64)> = project
        .items
        .on(track)
        .filter(|item| item.lane == Some(lane) && item.kind == audio_item::KIND)
        .map(|item| (item.position, item.end()))
        .collect();
    playing.sort_by(|a, b| a.0.total_cmp(&b.0));
    // Pieces that touch or cross are one stretch: their crossfades stay.
    playing.dedup_by(|next, before| {
        let joined = next.0 - before.1 <= HOLE;
        if joined {
            before.1 = before.1.max(next.1);
        }
        joined
    });
    let mut done = f64::MIN;
    for (start, end) in playing {
        let mut from = start.max(done);
        done = done.max(end);
        for area in areas.iter().filter(|area| area.start < end && area.end > start) {
            if area.start - from > HOLE {
                actions.push(CompingAction::AddCompArea {
                    comp,
                    area: seamed(from, area.start, lane),
                });
            }
            from = from.max(area.end);
        }
        if end - from > HOLE {
            actions.push(CompingAction::AddCompArea {
                comp,
                area: seamed(from, end, lane),
            });
        }
    }
    if edited.active() != Some(Choice::Comp(comp)) {
        actions.push(CompingAction::SetActiveComp { id: Some(comp) });
    }
    actions
}

/// `track` the selected one, if it isn't yet: what the keys act on next is
/// what was just pressed.
fn selected(timeline: &Timeline, track: TrackId) -> Option<Edit> {
    let select = || TimelineAction::SelectTracks {
        tracks: vec![track],
        how: Pick::Only,
    };
    (!timeline.presence.tracks.contains(&track)).then(|| select().into())
}

/// What `does`, started at `at` over `under`, takes hold of. None when what
/// `does` needs isn't there. ([`press`] decides what's there by its own
/// pixel rules; a tool decides it by the hit areas the pack declares.)
#[must_use]
pub fn grab(does: Does, under: &Under<'_>, at: PointerAt) -> Option<Grab> {
    let hit = under.item;
    let from = under.across;
    // The fade under the pointer, by its handle or anywhere along it.
    let fade = under.fade.or(under.faded);
    Some(match does {
        Does::Marquee | Does::MarqueeAdd => Grab::Marquee {
            from: at,
            add: does == Does::MarqueeAdd,
        },
        Does::Razor | Does::RazorAdd => Grab::Razor {
            from: at,
            add: does == Does::RazorAdd,
        },
        Does::MoveRazor => Grab::MoveRazor { from: at.seconds },
        Does::SelectTime => Grab::Range { from: at.seconds },
        Does::Swipe => {
            let (track, comp, lane) = under.swipe?;
            Grab::Swipe {
                track,
                comp,
                lane,
                from: at.seconds,
            }
        }
        Does::MoveItem | Does::CopyItem => {
            let item = hit?;
            Grab::Move {
                item: item.id,
                track: item.track,
                position: item.position,
                offset: at.seconds - item.position,
                copy: does == Does::CopyItem,
            }
        }
        Does::Trim => {
            let item = hit?;
            Grab::Trim {
                item: item.id,
                edge: under.edge?,
                start: item.position,
                end: item.end(),
            }
        }
        Does::Stretch => Grab::Stretch {
            item: hit?.id,
            edge: under.edge?,
        },
        Does::Fade => Grab::Fade {
            item: hit?.id,
            edge: under.fade?,
        },
        Does::FadeCurve => {
            let (item, edge) = (hit?, fade?);
            Grab::FadeCurve {
                item: item.id,
                edge,
                from,
                curve: fades::turned(edge, fades::at(item, edge).curve),
            }
        }
        Does::NextFadeShape => Grab::NextFadeShape {
            item: hit?.id,
            edge: fade?,
        },
        Does::Slip => Grab::Slip {
            item: hit?.id,
            from: at.seconds,
        },
        Does::Pull => Grab::Pull {
            item: hit?.id,
            from: at.seconds,
            note: at.seconds,
        },
        Does::Gain => {
            let item = hit?;
            Grab::Gain {
                item: item.id,
                from,
                line: gain::line(gain::of(item)?),
            }
        }
        Does::Crossfade => Grab::Roll {
            join: under.join?,
            from: at.seconds,
        },
        Does::Roll => Grab::Roll {
            join: Join {
                part: Part::Middle,
                ..under.join?
            },
            from: at.seconds,
        },
    })
}

/// The comp a swipe on `track`'s take lanes goes into
/// ([`comping::Comping::comp_to_edit`]), or a new one, made when the swipe is
/// let go: with none, or over a finished edit no comp has.
#[must_use]
pub fn swipe_comp(project: &ProjectState, track: TrackId) -> CompId {
    let comping = project.comping(Owner::Track(track));
    let behind = comping.comp_to_edit().filter(|_| over_a_finished(project, track).is_none());
    behind.map_or_else(
        || CompId(comping.comps().iter().map(|comp| comp.id.0).max().unwrap_or(0) + 1),
        |comp| comp.id,
    )
}

/// The tool a press that takes hold of `grab` is: what the pointer shows,
/// and what the others see it holding.
pub fn tool_of(grab: &Grab) -> Tool {
    match grab {
        Grab::Move { .. } => Tool::Move,
        Grab::Trim { .. } | Grab::Stretch { .. } | Grab::Roll { .. } => Tool::Trim,
        Grab::Range { .. } => Tool::Time,
        Grab::Swipe { .. } | Grab::Seam { .. } => Tool::Swipe,
        Grab::Marquee { .. } => Tool::Marquee,
        Grab::Razor { .. } | Grab::MoveRazor { .. } => Tool::Razor,
        Grab::Fade { .. } | Grab::FadeCurve { .. } | Grab::NextFadeShape { .. } | Grab::Gain { .. } => Tool::Fade,
        Grab::Slip { .. } | Grab::Pull { .. } => Tool::Slip,
    }
}

/// Where `at` is, as presence: its time, track and how far down the row.
pub fn spot(at: PointerAt) -> Spot {
    Spot {
        seconds: at.seconds,
        track: at.track,
        down: at.across.clamp(0.0, 1.0),
    }
}

/// Where `grab`, dragged to `at` with `held` keys, would land if let go
/// now: what [`release`] would do, as presence. `None` while it's still a
/// click (nothing moved), or when letting go would do nothing.
pub fn progress(project: &ProjectState, grab: Grab, at: PointerAt, held: Held, bindings: &Bindings) -> Option<Gesture> {
    match grab {
        Grab::Range { from } => stretch(from, at.seconds).map(|range| Gesture::Time { range }),
        Grab::Swipe { track, from, .. } => stretch(from, at.seconds).map(|range| Gesture::Swipe { track, range }),
        Grab::Seam {
            track,
            comp,
            index,
            edge,
            at: was,
        } => {
            let comping = project.comping(Owner::Track(track));
            let areas = &comping.comp(comp)?.areas;
            let index = held_seam(areas, index, edge, was)?;
            let area = areas.get(index as usize)?;
            let range = if held.ctrl {
                // The crossfade, as far out as the pointer on both sides.
                let length = (at.seconds - was).abs();
                (was - length, was + length)
            } else {
                let to = seam_to(areas, index, edge, at.seconds);
                match edge {
                    Edge::Start => (to, area.end),
                    Edge::End => (area.start, to),
                }
            };
            stretch(range.0, range.1).map(|range| Gesture::Swipe { track, range })
        }
        Grab::Marquee { from, .. } => stretch(from.seconds, at.seconds).map(|_| Gesture::Marquee {
            from: spot(from),
            to: spot(at),
        }),
        Grab::Razor { from, .. } => stretch(from.seconds, at.seconds).map(|_| Gesture::Razor {
            from: spot(from),
            to: spot(at),
        }),
        Grab::MoveRazor { from } => {
            let by = at.seconds - from;
            (by != 0.0).then_some(Gesture::MoveRazor {
                by,
                copy: bindings.copies(held),
            })
        }
        // A press alone: nothing on its way.
        Grab::NextFadeShape { .. } => None,
        // The item held; what goes along with it is [`land::land`]'s.
        _ => land::land(project, &Timeline::default(), grab, at, held, bindings)
            .first()
            .map(land::Landing::gesture),
    }
}

/// `actions` on track `track`'s comping as one step, made on every track of
/// its edit group too ([`ProjectState::comped_across_group`]); where the
/// group can't follow (a track of it without the take), on the track alone.
pub(crate) fn comped_across_group(project: &ProjectState, track: TrackId, actions: &[CompingAction]) -> Edit {
    let alone = || {
        actions
            .iter()
            .map(|action| LaneAction {
                owner: Owner::Track(track),
                action: action.clone(),
            })
            .collect()
    };
    let spread: Vec<LaneAction> = project.comped_across_group(track, actions).unwrap_or_else(|_| alone());
    match <[LaneAction; 1]>::try_from(spread) {
        Ok([one]) => Edit::Project(one.into()),
        Err(many) => Edit::Together(many.into_iter().map(ProjectAction::from).collect()),
    }
}

/// What letting go of `grab` at `at`, with `held` keys, asks for: nothing
/// when nothing changed (a click, which the view's click handlers answer);
/// a gesture that touches several items is one [`Edit::Together`].
pub fn release(project: &ProjectState, timeline: &Timeline, grab: Grab, at: PointerAt, held: Held, bindings: &Bindings) -> Vec<Edit> {
    release_indexed(project, timeline, grab, at, held, bindings, &mut Ranges::default())
}

pub(crate) fn release_indexed(
    project: &ProjectState,
    timeline: &Timeline,
    grab: Grab,
    at: PointerAt,
    held: Held,
    bindings: &Bindings,
    ranges: &mut Ranges,
) -> Vec<Edit> {
    if timeline.view.ripple != timeline::Ripple::Off {
        let on = |item| item_editing::On {
            independent: timeline.view.independent,
            ..item_editing::On::items(along::along(project, timeline, item).iter().map(|i| i.id).collect())
        };
        match grab {
            Grab::Move {
                item,
                track,
                position,
                offset,
                copy: false,
            } if !bindings.copies(held) => {
                let by = (at.seconds - offset).max(0.0) - position;
                let across = at.track.is_some_and(|to| to != track);
                if by.abs() > 1e-10 {
                    let request = item_editing::ArrangeRequest::NudgeItems { on: on(item), by };
                    let Some(step) = crate::by_hand::ripple(project, timeline, &[request]) else {
                        return Vec::new();
                    };
                    if !across {
                        return vec![step];
                    }
                    // First shift the timeline, then use the usual lane and
                    // group rules for the vertical part of this same drag.
                    let mut actions = match step {
                        Edit::Project(a) => vec![a],
                        Edit::Together(a) => a,
                        _ => return Vec::new(),
                    };
                    let Ok(shifted) = project.apply_all(&actions) else {
                        return Vec::new();
                    };
                    let Some(moved) = shifted.items.get(item) else { return Vec::new() };
                    let position = moved.position;
                    let vertical = Grab::Move {
                        item,
                        track,
                        position,
                        offset: 0.0,
                        copy: false,
                    };
                    let target = PointerAt { seconds: position, ..at };
                    let landed = land::land(&shifted, timeline, vertical, target, held, bindings);
                    actions.extend(landed.into_iter().flat_map(|l| l.actions));
                    return vec![Edit::Together(actions)];
                }
            }
            Grab::Trim { item, edge, .. } => {
                let mut selected = on(item);
                selected.items.sort_by_key(|id| *id != item);
                let request = item_editing::ArrangeRequest::TrimItems {
                    on: selected,
                    start: (edge == ItemEdge::Start).then_some(at.seconds),
                    end: (edge == ItemEdge::End).then_some(at.seconds),
                };
                return crate::by_hand::ripple(project, timeline, &[request]).into_iter().collect();
            }
            _ => {}
        }
    }
    let one = |edit: Edit| vec![edit];
    match grab {
        Grab::Range { from } => {
            stretch(from, at.seconds).map_or_else(
                Vec::new,
                |range| one(TimelineAction::SetTimeSelection { range: Some(range) }.into()),
            )
        }
        Grab::Swipe { track, comp, lane, from } => {
            let comped = swipe_edit(project, timeline, track, comp, lane, from, at.seconds);
            // A click puts the cursor there too: the take chosen is the one
            // the rating keys rate.
            let clicked = stretch(from, at.seconds).is_none();
            let cursor = clicked.then(|| TimelineAction::SetEditCursor { at: from.max(0.0) }.into());
            comped.into_iter().chain(selected(timeline, track)).chain(cursor).collect()
        }
        Grab::Seam {
            track,
            comp,
            index,
            edge,
            at: was,
        } => {
            let comping = project.comping(Owner::Track(track));
            let areas = comping.comp(comp).map_or(&[][..], |comp| &comp.areas);
            let Some(index) = held_seam(areas, index, edge, was) else {
                return Vec::new();
            };
            let to = seam_to(areas, index, edge, at.seconds);
            let actions = if held.ctrl {
                seam_fades(areas, comp, index, edge, (at.seconds - was).abs())
            } else if to == was {
                Vec::new()
            } else {
                crossed(
                    &comping,
                    comp,
                    index,
                    &[edge],
                    CompingAction::MoveCompAreaEdge { comp, index, edge, to },
                )
            };
            let actions = heard(project, track, comp, actions);
            if actions.is_empty() {
                Vec::new()
            } else {
                one(comped_across_group(project, track, &actions))
            }
        }
        Grab::Marquee { from, add } => {
            let Some(range) = stretch(from.seconds, at.seconds) else {
                return Vec::new();
            };
            let items = marqueed(project, timeline, from, at, range, ranges);
            let select = TimelineAction::SelectItems {
                items,
                how: if add { Pick::Add } else { Pick::Only },
            };
            std::iter::once(select.into()).chain(razor_gone(timeline, add)).collect()
        }
        Grab::Razor { from, add } => {
            let Some(range) = stretch(from.seconds, at.seconds) else {
                return Vec::new();
            };
            let mut tracks = tracks_between(project, from.track, at.track.or(from.track));
            crate::folds::expand_razor(project, &timeline.view.folded, &mut tracks, range);
            let areas: Vec<_> = tracks.into_iter().map(|track| RazorArea { track, range }).collect();
            let areas = over_groups(project, timeline, &areas);
            one(TimelineAction::SetRazor {
                areas,
                how: if add { Pick::Add } else { Pick::Only },
            }
            .into())
        }
        Grab::MoveRazor { from } => move_razor(project, timeline, at.seconds - from, bindings.copies(held)),
        _ => {
            let landed = land::land(project, timeline, grab, at, held, bindings);
            let kit = |track| project.editing.group_of(track).is_some();
            let moves_kit = landed
                .iter()
                .any(|l| kit(l.track) || project.items.get(l.item).is_some_and(|item| kit(item.track)));
            let edits = land::edit(landed);
            if moves_kit { with_hits(project, edits) } else { edits }
        }
    }
}

/// `edits` of items, and with them the hits of a kit whose recordings they
/// take somewhere else.
fn with_hits(project: &ProjectState, edits: Vec<Edit>) -> Vec<Edit> {
    let actions = match edits.as_slice() {
        [Edit::Project(action)] => vec![action.clone()],
        [Edit::Together(actions)] => actions.clone(),
        _ => return edits,
    };
    let moves_items = |action: &ProjectAction| matches!(action, ProjectAction::Item(_));
    if project.editing.groups().is_empty() || !actions.iter().any(moves_items) {
        return edits;
    }
    let Ok(after) = project.apply_all(&actions) else {
        return edits;
    };
    let hits = item_editing::hits_go_along(project, &after.items);
    if hits.is_empty() {
        return edits;
    }
    vec![Edit::Together(actions.into_iter().chain(hits).collect())]
}

/// This person's razor areas let go of, as something else is selected in
/// their place (not `add`ed): the keys act on what was picked last.
#[must_use]
pub fn razor_gone(timeline: &Timeline, add: bool) -> Option<Edit> {
    (!add && !timeline.presence.razor.is_empty()).then(|| TimelineAction::ClearRazor.into())
}

/// The items a marquee from `from` to `at`, across `range`, takes: those on
/// the tracks and the lanes it crosses, and the rest of their groups.
fn marqueed(project: &ProjectState, timeline: &Timeline, from: PointerAt, at: PointerAt, range: Range, ranges: &mut Ranges) -> Vec<ItemId> {
    let tracks = tracks_between(project, from.track, at.track.or(from.track));
    // How far down each track's row it reaches: the first from its corner,
    // the last to its own, those between whole.
    let upward = tracks.first() != from.track.as_ref();
    let (top, foot) = if upward {
        (at.across, from.across)
    } else {
        (from.across, at.across)
    };
    let rows = |n: usize| match (n == 0, n + 1 == tracks.len()) {
        (true, true) => (top.min(foot), top.max(foot)),
        (true, false) => (top, 1.0),
        (false, true) => (0.0, foot),
        (false, false) => (0.0, 1.0),
    };
    let lanes = TakeLanes::of(project, timeline);
    ranges.update(&project.items);
    let mut items = Vec::new();
    let mut grouped = false;
    for (n, &track) in tracks.iter().enumerate() {
        for id in ranges.crossed(track, range) {
            if let Some(item) = project.items.get(id)
                && lanes.crossed(item, rows(n), range)
            {
                grouped |= item.group.is_some();
                items.push(id);
            }
        }
    }
    // Preserve document order across tracks and overlapping takes.
    items.sort_unstable();
    let shut: Vec<_> = tracks.iter().copied().filter(|id| timeline.view.folded.contains(id)).collect();
    for span in crate::folds::spans(project, &shut) {
        if span.start < range.end && span.end > range.start {
            items.extend(span.items);
        }
    }
    if shut.is_empty() && !grouped && project.editing.groups().is_empty() && (!project.groups.ganging || project.groups.is_empty()) {
        return items;
    }
    if timeline.view.independent {
        items
    } else {
        along::with_groups(project, &items)
    }
}

/// `areas`, and the same stretches of the other mics of their kits: every
/// mic all of what any of them has.
fn over_groups(project: &ProjectState, timeline: &Timeline, areas: &[RazorArea]) -> Vec<RazorArea> {
    if timeline.view.independent {
        return areas.to_vec();
    }
    let mut over: Vec<RazorArea> = Vec::new();
    for area in areas {
        let kit = project.editing.group_of(area.track);
        let mics = kit.iter().flat_map(|kit| kit.tracks.iter().map(|member| member.track));
        let selected: Vec<_> = project
            .items
            .on(area.track)
            .filter(|i| i.position < area.range.end && i.end() > area.range.start && item_editing::plays(project, i))
            .map(|i| i.id)
            .collect();
        let group = along::with_groups(project, &selected);
        let others = group
            .iter()
            .filter_map(|id| project.items.get(*id))
            .filter(|i| i.position < area.range.end && i.end() > area.range.start)
            .map(|i| i.track);
        for track in mics.chain(others).filter(|track| *track != area.track).chain([area.track]) {
            // What it touches there becomes one with it.
            let mut range = area.range;
            over.retain(|one| {
                let apart = one.track != track || one.range.start > range.end || one.range.end < range.start;
                if !apart {
                    range.start = range.start.min(one.range.start);
                    range.end = range.end.max(one.range.end);
                }
                apart
            });
            over.push(RazorArea { track, range });
        }
    }
    over
}

/// Shorter than this isn't inside a razor area: a cut leaves no less.
const SLIVER: f64 = 0.001;

/// Razor areas by the stretch of time they're over, each with its tracks,
/// in the order they were made: an area drawn down several tracks is one.
#[must_use]
pub fn razor_stretches(areas: &[RazorArea]) -> Vec<(Range, Vec<TrackId>)> {
    let mut stretches: Vec<(Range, Vec<TrackId>)> = Vec::new();
    for area in areas {
        match stretches.iter_mut().find(|(range, _)| *range == area.range) {
            Some((_, tracks)) => tracks.push(area.track),
            None => stretches.push((area.range, vec![area.track])),
        }
    }
    stretches
}

/// How far razor areas dragged `by` seconds go: all alike, none before the
/// song's start.
#[must_use]
pub fn razor_by(areas: &[RazorArea], by: f64) -> f64 {
    by.max(-areas.iter().map(|area| area.range.start).fold(f64::INFINITY, f64::min))
}

/// What's in this person's razor areas, moved `by` seconds (or copied):
/// each item split where an area's edge crosses it, the part inside moved
/// (a copy of the part inside added, the original left whole), all as one
/// step; then the areas follow. Nothing when an item refuses it.
pub fn move_razor(project: &ProjectState, timeline: &Timeline, by: f64, copy: bool) -> Vec<Edit> {
    let expanded = over_groups(project, timeline, &timeline.presence.razor);
    let areas = &expanded;
    let by = razor_by(areas, by);
    if by == 0.0 || areas.is_empty() {
        return Vec::new();
    }
    let actions = match razored(project, timeline, areas, by, copy, true) {
        Ok(actions) => actions,
        Err(why) => {
            tracing::info!(%why, "a razor area's drag came to nothing");
            return Vec::new();
        }
    };
    let moved: Vec<RazorArea> = areas
        .iter()
        .map(|area| RazorArea {
            track: area.track,
            range: Range {
                start: (area.range.start + by).max(0.0),
                end: area.range.end + by,
            },
        })
        .collect();
    let mut edits = Vec::new();
    if !actions.is_empty() {
        edits.push(Edit::Together(actions));
    }
    edits.push(
        TimelineAction::SetRazor {
            areas: moved,
            how: Pick::Only,
        }
        .into(),
    );
    edits
}

/// A hand-drawn area names its own lanes. Follow items governs implicit
/// rides only, even when this edit also takes the clips on those tracks.
pub fn lane_slice(
    project: &ProjectState,
    timeline: &Timeline,
    range: Range,
    ids: &[automation::EnvelopeId],
    copy: bool,
    clips: bool,
) -> Option<Edit> {
    let by = timeline.presence.edit_cursor - range.start;
    if by.abs() < 1e-10 || range.end <= range.start {
        return None;
    }
    let selected = automation::Automation::from_envelopes(ids.iter().filter_map(|id| project.automation.get(*id).cloned()));
    let owner = |address: &_| match project.mode_owner(address) {
        Some(automation::ModeOwner::Track(id)) => Some(id.0),
        _ => None,
    };
    let mut tracks: Vec<_> = selected.envelopes().iter().filter_map(|env| owner(&env.target)).collect();
    tracks.sort_unstable();
    tracks.dedup();
    let moves: Vec<_> = tracks
        .iter()
        .map(|&track| automation::follow::ItemMove {
            from_track: track,
            to_track: track,
            copy,
            by,
            span: automation::Span {
                from: range.start,
                to: range.end,
            },
        })
        .collect();
    let mut actions = if clips {
        let areas: Vec<_> = tracks.into_iter().map(|id| RazorArea { track: TrackId(id), range }).collect();
        razored(project, timeline, &areas, by, copy, false).ok()?
    } else {
        Vec::new()
    };
    actions.extend(
        automation::follow::follow_all(&selected, &moves, &project.tempo, owner)
            .actions
            .into_iter()
            .map(ProjectAction::from),
    );
    (!actions.is_empty()).then_some(Edit::Together(actions))
}

/// What takes the parts of items inside the razor areas `by` seconds on, or
/// puts copies of them there, with what hangs on them.
fn razored(
    project: &ProjectState,
    timeline: &Timeline,
    areas: &[RazorArea],
    by: f64,
    copy: bool,
    follow: bool,
) -> Result<Vec<ProjectAction>, ArrangeError> {
    let lanes = TakeLanes::of(project, timeline);
    let stretches = razor_stretches(&over_groups(project, timeline, areas));
    for (range, tracks) in &stretches {
        if tracks.iter().any(|&id| project.tracks.get(id).is_some_and(|t| t.edit_locked))
            || (!copy
                && tracks.len() > 1
                && project.items.all().iter().any(|i| {
                    i.locked
                        && tracks.contains(&i.track)
                        && i.end().min(range.end) - i.position.max(range.start) > SLIVER
                        && lanes.razored(i, *range)
                }))
        {
            return Err(ArrangeError::NothingToDo {
                why: "A grouped razor edit crosses locked material".into(),
            });
        }
    }
    let mut edited = Edited::new(project);
    if copy {
        for (range, tracks) in &stretches {
            let crossed = razor_items(&project.items, &lanes, *range, tracks);
            copy_inside(project, &mut edited, &crossed, *range, by)?;
        }
    } else {
        for (range, tracks) in &stretches {
            let crossed = razor_items(&edited.items, &lanes, *range, tracks);
            item_editing::cut(&mut edited, &crossed, &[range.start, range.end])?;
        }
        let inside: Vec<Item> = stretches
            .iter()
            .flat_map(|(range, tracks)| razor_items(&edited.items, &lanes, *range, tracks))
            .collect();
        // What of each went where, for the comps that play them.
        let went = stretches.iter().flat_map(|(range, tracks)| {
            let crossed = razor_items(&project.items, &lanes, *range, tracks);
            let to = |part: Item| Landed::moved(&part, &project.in_beats().moved(&part, (part.position + by).max(0.0)));
            crossed.into_iter().filter_map(move |item| {
                let (start, end) = (item.position.max(range.start), item.end().min(range.end));
                project.in_beats().part(&item, start, end).map(to)
            })
        });
        edited.landed.extend(went);
        for piece in inside {
            edited.make(ItemAction::MoveItem {
                id: piece.id,
                track: piece.track,
                position: (piece.position + by).max(0.0),
            })?;
        }
    }
    edited.carried.extend(comps_along(project, &edited.landed));
    // The razor selects time, including the space between clips. Plan
    // from the uncut lanes once, even where two clips overlap.
    if follow && !project.automation.leave_points && !project.automation.envelopes().is_empty() {
        let moves: Vec<_> = stretches
            .iter()
            .flat_map(|(range, tracks)| {
                tracks.iter().map(move |track| automation::follow::ItemMove {
                    from_track: track.0,
                    to_track: track.0,
                    copy,
                    by,
                    span: automation::Span {
                        from: range.start,
                        to: range.end,
                    },
                })
            })
            .collect();
        edited
            .carried
            .extend(project.track_rides(&moves).into_iter().map(ProjectAction::from));
    }
    let outcome = edited.outcome();
    Ok(outcome.items.into_iter().map(ProjectAction::from).chain(outcome.carried).collect())
}

/// The items on `tracks` that a razor area over `range` takes, but locked ones.
fn razor_items(items: &Items, lanes: &TakeLanes<'_>, range: Range, tracks: &[TrackId]) -> Vec<Item> {
    let within = |item: &Item| item.end().min(range.end) - item.position.max(range.start) > SLIVER;
    items
        .all()
        .iter()
        .filter(|item| !item.locked && tracks.contains(&item.track) && within(item) && lanes.razored(item, range))
        .cloned()
        .collect()
}

/// Add copies of what of `items` is inside `range`, `by` seconds on, their
/// groups groups of their own.
fn copy_inside(project: &ProjectState, to: &mut Edited, items: &[Item], range: Range, by: f64) -> Result<(), ArrangeError> {
    let mut cropped = Edited::new(project);
    let mut groups: HashMap<u32, u32> = HashMap::new();
    for item in items {
        let start = item.position.max(range.start);
        let Some(piece) = cropped.crop(item.id, start, item.end().min(range.end))? else {
            continue;
        };
        let id = to.fresh();
        to.copied(id, item.id, start - item.position);
        let copy = Item {
            id,
            group: item.group.map(|own| *groups.entry(own).or_insert_with(|| to.fresh_group())),
            beats: None,
            ..project.in_beats().moved(&piece, (piece.position + by).max(0.0))
        };
        to.landed.push(Landed::copied(&piece, &copy));
        to.make(ItemAction::AddItem { item: copy })?;
    }
    Ok(())
}

/// A stretch of take lane `lane` swiped into `track`'s comp from outside the
/// arrangement (the audio editor): what the same swipe there does, on every
/// track edited with it.
#[must_use]
pub fn swiped(project: &ProjectState, timeline: &Timeline, track: TrackId, lane: LaneId, from: f64, to: f64) -> Option<Edit> {
    swipe_edit(project, timeline, track, swipe_comp(project, track), lane, from, to)
}

pub(crate) fn swipe_edit(
    project: &ProjectState,
    timeline: &Timeline,
    track: TrackId,
    comp: CompId,
    lane: LaneId,
    from: f64,
    to: f64,
) -> Option<Edit> {
    let held = |id| {
        project.tracks.get(id).is_some_and(|t| t.edit_locked)
            || project
                .items
                .on(id)
                .any(|i| i.locked && i.position <= from.max(to) && i.end() > from.min(to))
    };
    if held(track)
        || (!timeline.view.independent
            && project
                .editing
                .group_of(track)
                .is_some_and(|g| g.tracks.iter().any(|m| held(m.track))))
    {
        return None;
    }
    let swipe = |track, comp, lane| {
        let actions = match stretch(from, to) {
            Some(Range { start, end }) => {
                let swiped = CompingAction::AddCompArea {
                    comp,
                    area: seamed(start, end, lane),
                };
                let comping = project.comping(Owner::Track(track));
                if comping.comp(comp).is_some() {
                    vec![swiped]
                } else {
                    first_comp(project, track, comp, swiped)
                }
            }
            // Not dragged: a click chooses the take there.
            None => choose(project, track, comp, lane, from),
        };
        heard(project, track, comp, actions)
    };
    if timeline.view.folded.contains(&track) {
        let source = crate::folds::stack_track(project, track);
        project.comping(Owner::Track(source)).lane(lane)?;
        // A click is somewhere, not nowhere wide.
        let span = (from.min(to), from.max(to).max(from.min(to) + SEAM));
        let mut changes = Vec::new();
        for child in crate::folds::children(project, track) {
            let takes = project.comping(Owner::Track(child));
            if takes.lanes().len() < 2 {
                continue;
            }
            // One without it keeps what it plays (`takes::left_out` says so),
            // as one that plays it already does.
            let there = crate::takes::same_take(project, &timeline.view, (source, lane), child, span);
            let there: Vec<_> = there
                .into_iter()
                .filter(|(start, end, lane)| {
                    let mut on_it = project.items.on(child).filter(|item| item.lane == Some(*lane));
                    on_it.any(|item| item.position < *end && item.end() > *start)
                })
                .collect();
            let comp = swipe_comp(project, child);
            let actions = match (stretch(from, to), &there[..]) {
                (_, []) => continue,
                (Some(_), [(start, end, first), rest @ ..]) if !rest.is_empty() => {
                    let area = |start, end, lane| CompingAction::AddCompArea {
                        comp,
                        area: seamed(start, end, lane),
                    };
                    let first = area(*start, *end, *first);
                    let mut actions = if takes.comp(comp).is_some() {
                        vec![first]
                    } else {
                        first_comp(project, child, comp, first)
                    };
                    actions.extend(rest.iter().map(|(start, end, lane)| area(*start, *end, *lane)));
                    heard(project, child, comp, actions)
                }
                (_, [(_, _, lane), ..]) => swipe(child, comp, *lane),
            };
            changes.extend(actions.into_iter().map(|action| {
                ProjectAction::from(LaneAction {
                    owner: Owner::Track(child),
                    action,
                })
            }));
        }
        (!changes.is_empty()).then_some(Edit::Together(changes))
    } else {
        let actions = swipe(track, comp, lane);
        if actions.is_empty() {
            return None;
        }
        if timeline.view.independent {
            return Some(Edit::Together(
                actions
                    .into_iter()
                    .map(|action| {
                        LaneAction {
                            owner: Owner::Track(track),
                            action,
                        }
                        .into()
                    })
                    .collect(),
            ));
        }
        Some(comped_across_group(project, track, &actions))
    }
}

/// The tracks from `a` to `b` in the project's order, both included.
fn tracks_between(project: &ProjectState, a: Option<TrackId>, b: Option<TrackId>) -> Vec<TrackId> {
    let order: Vec<TrackId> = project.tracks.all().iter().map(|track| track.id).collect();
    crate::people::between(&order, a, b)
}

/// An item id past every item's.
fn next_item_id(project: &ProjectState) -> u64 {
    project.items.all().iter().map(|item| item.id.0).max().unwrap_or(0) + 1
}

/// From `a` to `b`, whichever comes first, never before the start; none
/// when it's shorter than [`SHORTEST`].
fn stretch(a: f64, b: f64) -> Option<Range> {
    let (start, end) = (a.min(b).max(0.0), a.max(b).max(0.0));
    (end - start >= SHORTEST).then_some(Range { start, end })
}

trait IntoEdit {
    fn into_edit(self) -> Edit;
}

impl IntoEdit for ItemAction {
    fn into_edit(self) -> Edit {
        Edit::Project(self.into())
    }
}

/// A take lane's height as a share of its track's head (40 px at the
/// default 70 so the waveform and swipe target stay readable).
pub const TAKE_LANE_SHARE: f64 = 40.0 / 70.0;

/// How a row `height` tall with `count` take lanes shown is stacked (old
/// Studio's lane stack): its head, what plays, at the track's own height
/// on top; under it each take lane, a share of that ([`TAKE_LANE_SHARE`]).
/// The head's height and each lane's, at any zoom of the rows.
#[must_use]
pub fn lane_stack(height: f64, count: usize) -> (f64, f64) {
    let head = height / (1.0 + TAKE_LANE_SHARE * count as f64);
    (head, head * TAKE_LANE_SHARE)
}

/// Where lane `n` of `count` is in a row `height` tall ([`lane_stack`]):
/// its top from the row's and its height.
#[must_use]
pub fn lane_band(height: f64, count: usize, n: usize) -> (f64, f64) {
    let (head, each) = lane_stack(height, count);
    (head + each * n as f64, each)
}

/// The lane under `y` pixels into a track's row `row_h` tall, its `lanes`
/// stacked under its head ([`lane_stack`]), top first; none over the head.
pub fn lane_at(y: f64, row_h: f64, lanes: &[LaneId]) -> Option<LaneId> {
    if lanes.is_empty() || !(0.0..row_h).contains(&y) {
        return None;
    }
    let (head, each) = lane_stack(row_h, lanes.len());
    if y < head {
        return None;
    }
    lanes.get(((y - head) / each) as usize).copied()
}

/// Split every selected item the edit cursor is inside, at the cursor
/// (REAPER's `S`): one split each, the second part a new id past every
/// item's.
pub fn split_selected(project: &ProjectState, timeline: &Timeline) -> Vec<Edit> {
    let at = timeline.presence.edit_cursor;
    let mut next = project.items.all().iter().map(|item| item.id.0).max().unwrap_or(0);
    timeline
        .presence
        .items
        .iter()
        .filter_map(|id| project.items.get(*id))
        .filter(|item| at > item.position && at < item.end())
        .map(|item| {
            next += 1;
            ItemAction::SplitItem {
                id: item.id,
                at,
                new_id: ItemId(next),
            }
            .into_edit()
        })
        .collect()
}

/// Zoom by `factor` keeping `at` seconds under the pointer, the zoom kept
/// inside [`ZOOM_RANGE`]: a factor that would leave it is cut to reach the
/// edge.
pub fn zoom_around(view: &View, factor: f64, at: f64) -> Edit {
    let zoom = (view.zoom * factor).clamp(ZOOM_RANGE.0, ZOOM_RANGE.1).clamp(MIN_ZOOM, MAX_ZOOM);
    TimelineAction::ZoomAround {
        factor: zoom / view.zoom,
        at: at.max(0.0),
    }
    .into()
}

#[cfg(test)]
mod tests {
    use comping::Lane;
    use item::Item;
    use project::ProjectAction;
    use timeline::Reshape;
    use track::{Track, TrackAction};

    use super::*;

    const GUITAR: TrackId = TrackId(1);
    const BASS: TrackId = TrackId(2);
    const RIFF: ItemId = ItemId(10);
    const COMP: CompId = CompId(1);
    const TAKE_2: LaneId = LaneId(2);
    /// 100 pixels a second: an edge is grabbed within 0.06 s.
    const PPS: f64 = 100.0;

    fn project() -> ProjectState {
        let on_guitar = |action| {
            ProjectAction::from(LaneAction {
                owner: Owner::Track(GUITAR),
                action,
            })
        };
        let actions: Vec<ProjectAction> = vec![
            TrackAction::AddTrack {
                track: Track::new(GUITAR, "Guitar"),
            }
            .into(),
            TrackAction::AddTrack {
                track: Track::new(BASS, "Bass"),
            }
            .into(),
            ItemAction::AddItem {
                item: Item::new(RIFF, GUITAR, "audio", 2.0, 4.0),
            }
            .into(),
            on_guitar(CompingAction::AddLane {
                lane: Lane::new(LaneId(1), "Take 1"),
                at: None,
            }),
            on_guitar(CompingAction::AddLane {
                lane: Lane::new(TAKE_2, "Take 2"),
                at: None,
            }),
            on_guitar(CompingAction::CreateComp {
                id: COMP,
                name: "Comp".into(),
            }),
        ];
        ProjectState::default().apply_all(&actions).expect("builds")
    }

    fn at(seconds: f64, track: TrackId) -> PointerAt {
        PointerAt {
            seconds,
            track: Some(track),
            across: 0.5,
        }
    }

    #[test]
    fn a_body_dragged_moves_the_item_keeping_where_it_was_held() {
        let grab = press(
            &project(),
            &Timeline::default(),
            at(3.0, GUITAR),
            None,
            PPS,
            Held::NONE,
            &Bindings::default(),
        )
        .expect("grabs");
        assert!(matches!(grab, Grab::Move { item: RIFF, .. }));
        assert_eq!(
            release(
                &project(),
                &Timeline::default(),
                grab,
                at(5.5, BASS),
                Held::NONE,
                &Bindings::default()
            )
            .into_iter()
            .next(),
            Some(
                ItemAction::PlaceItem {
                    id: RIFF,
                    track: BASS,
                    position: 4.5,
                    copy: None
                }
                .into_edit()
            )
        );
    }

    // ── a gesture in progress: where it would land, as presence ──────────

    fn grab_at(at: PointerAt, held: Held) -> Grab {
        press(&project(), &Timeline::default(), at, None, PPS, held, &Bindings::default()).expect("grabs")
    }

    #[test]
    fn an_item_on_its_way_is_where_letting_go_would_put_it() {
        let grab = grab_at(at(3.0, GUITAR), Held::NONE);
        assert_eq!(tool_of(&grab), Tool::Move);
        let going = progress(&project(), grab, at(5.5, BASS), Held::NONE, &Bindings::default());
        assert_eq!(
            going,
            Some(Gesture::Item {
                item: RIFF,
                how: Reshape::Move,
                track: BASS,
                start: 4.5,
                end: 8.5,
                fade_in: 0.0,
                fade_out: 0.0
            })
        );
        assert_eq!(
            progress(&project(), grab, at(3.0, GUITAR), Held::NONE, &Bindings::default()),
            None,
            "not moved yet: a click, no gesture"
        );
    }

    #[test]
    fn an_edge_on_its_way_is_the_trimmed_span() {
        let grab = grab_at(at(5.96, GUITAR), Held::NONE);
        assert_eq!(tool_of(&grab), Tool::Trim);
        assert!(matches!(
            progress(&project(), grab, at(7.0, GUITAR), Held::NONE, &Bindings::default()),
            Some(Gesture::Item {
                how: Reshape::Trim,
                start: 2.0,
                end: 7.0,
                ..
            })
        ));
    }

    #[test]
    fn a_marquee_razor_or_time_in_progress_is_its_two_corners_in_the_documents_units() {
        let marquee = grab_at(at(9.0, GUITAR), Held::NONE);
        assert_eq!(tool_of(&marquee), Tool::Marquee);
        assert_eq!(
            progress(
                &project(),
                marquee,
                PointerAt {
                    seconds: 7.0,
                    track: Some(BASS),
                    across: 0.25
                },
                Held::NONE,
                &Bindings::default()
            ),
            Some(Gesture::Marquee {
                from: Spot {
                    seconds: 9.0,
                    track: Some(GUITAR),
                    down: 0.5
                },
                to: Spot {
                    seconds: 7.0,
                    track: Some(BASS),
                    down: 0.25
                }
            })
        );
        let razor = grab_at(at(9.0, BASS), Held::CTRL);
        assert_eq!(tool_of(&razor), Tool::Razor);
        assert!(matches!(
            progress(&project(), razor, at(11.0, BASS), Held::CTRL, &Bindings::default()),
            Some(Gesture::Razor { .. })
        ));
        let time = grab_at(at(9.0, BASS), Held::ALT);
        assert_eq!(tool_of(&time), Tool::Time);
        assert_eq!(
            progress(&project(), time, at(7.0, BASS), Held::ALT, &Bindings::default()),
            Some(Gesture::Time {
                range: Range { start: 7.0, end: 9.0 }
            })
        );
        assert_eq!(
            progress(&project(), time, at(9.0, BASS), Held::ALT, &Bindings::default()),
            None,
            "a click selects no time"
        );
    }

    #[test]
    fn a_body_let_go_where_it_was_asks_for_nothing() {
        let grab = press(
            &project(),
            &Timeline::default(),
            at(3.0, GUITAR),
            None,
            PPS,
            Held::NONE,
            &Bindings::default(),
        )
        .expect("grabs");
        assert_eq!(
            release(
                &project(),
                &Timeline::default(),
                grab,
                at(3.0, GUITAR),
                Held::NONE,
                &Bindings::default()
            )
            .into_iter()
            .next(),
            None,
            "a click: the click selects"
        );
    }

    #[test]
    fn an_item_is_never_moved_before_the_start() {
        let grab = press(
            &project(),
            &Timeline::default(),
            at(3.0, GUITAR),
            None,
            PPS,
            Held::NONE,
            &Bindings::default(),
        )
        .expect("grabs");
        assert_eq!(
            release(
                &project(),
                &Timeline::default(),
                grab,
                at(0.5, GUITAR),
                Held::NONE,
                &Bindings::default()
            )
            .into_iter()
            .next(),
            Some(
                ItemAction::PlaceItem {
                    id: RIFF,
                    track: GUITAR,
                    position: 0.0,
                    copy: None
                }
                .into_edit()
            )
        );
    }

    #[test]
    fn an_edge_dragged_trims_that_edge() {
        let start = press(
            &project(),
            &Timeline::default(),
            at(2.03, GUITAR),
            None,
            PPS,
            Held::NONE,
            &Bindings::default(),
        )
        .expect("grabs");
        assert!(matches!(start, Grab::Trim { edge: ItemEdge::Start, .. }));
        assert_eq!(
            release(
                &project(),
                &Timeline::default(),
                start,
                at(2.5, GUITAR),
                Held::NONE,
                &Bindings::default()
            )
            .into_iter()
            .next(),
            Some(
                ItemAction::TrimItem {
                    id: RIFF,
                    start: 2.5,
                    end: 6.0
                }
                .into_edit()
            )
        );
        let end = press(
            &project(),
            &Timeline::default(),
            at(5.96, GUITAR),
            None,
            PPS,
            Held::NONE,
            &Bindings::default(),
        )
        .expect("grabs");
        assert_eq!(
            release(
                &project(),
                &Timeline::default(),
                end,
                at(7.0, GUITAR),
                Held::NONE,
                &Bindings::default()
            )
            .into_iter()
            .next(),
            Some(
                ItemAction::TrimItem {
                    id: RIFF,
                    start: 2.0,
                    end: 7.0
                }
                .into_edit()
            )
        );
    }

    #[test]
    fn an_edge_is_never_dragged_past_the_other() {
        let end = press(
            &project(),
            &Timeline::default(),
            at(6.0, GUITAR),
            None,
            PPS,
            Held::NONE,
            &Bindings::default(),
        )
        .expect("grabs");
        assert_eq!(
            release(
                &project(),
                &Timeline::default(),
                end,
                at(1.0, GUITAR),
                Held::NONE,
                &Bindings::default()
            )
            .into_iter()
            .next(),
            Some(
                ItemAction::TrimItem {
                    id: RIFF,
                    start: 2.0,
                    end: 2.0 + SHORTEST
                }
                .into_edit()
            )
        );
    }

    #[test]
    fn empty_lane_alt_dragged_either_way_selects_that_time() {
        let grab = press(
            &project(),
            &Timeline::default(),
            at(9.0, BASS),
            None,
            PPS,
            Held::ALT,
            &Bindings::default(),
        )
        .expect("grabs");
        assert_eq!(grab, Grab::Range { from: 9.0 });
        let wanted: Edit = TimelineAction::SetTimeSelection {
            range: Some(Range { start: 7.0, end: 9.0 }),
        }
        .into();
        assert_eq!(
            release(
                &project(),
                &Timeline::default(),
                grab,
                at(7.0, BASS),
                Held::ALT,
                &Bindings::default()
            )
            .into_iter()
            .next(),
            Some(wanted)
        );
        assert_eq!(
            release(
                &project(),
                &Timeline::default(),
                grab,
                at(9.0, BASS),
                Held::ALT,
                &Bindings::default()
            )
            .into_iter()
            .next(),
            None,
            "a click selects no time"
        );
    }

    #[test]
    fn shut_folder_swipes_by_pass_across_distinct_lane_ids() {
        let folder = TrackId(9);
        let mut actions = vec![ProjectAction::from(TrackAction::AddTrack {
            track: Track::new(folder, "Drums"),
        })];
        // Imported submixes have lane metadata even without a recording.
        let bus = TrackId(8);
        actions.push(
            TrackAction::AddTrack {
                track: Track {
                    parent: Some(folder),
                    ..Track::new(bus, "Kick")
                },
            }
            .into(),
        );
        for id in [31, 32, 33] {
            actions.push(
                LaneAction {
                    owner: Owner::Track(bus),
                    action: CompingAction::AddLane {
                        lane: Lane::new(LaneId(id), "Unused"),
                        at: None,
                    },
                }
                .into(),
            );
        }
        for track in [GUITAR, BASS] {
            actions.push(
                TrackAction::AddTrack {
                    track: Track {
                        parent: Some(folder),
                        ..Track::new(track, "Mic")
                    },
                }
                .into(),
            );
            // An extra comp lane on only one mic shifts both take indices.
            if track == GUITAR {
                actions.push(
                    LaneAction {
                        owner: Owner::Track(track),
                        action: CompingAction::AddLane {
                            lane: Lane::new(LaneId(99), "C2"),
                            at: None,
                        },
                    }
                    .into(),
                );
            }
            for pass in [1, 2] {
                let id = track.0 * 10 + pass;
                actions.push(
                    LaneAction {
                        owner: Owner::Track(track),
                        action: CompingAction::AddLane {
                            lane: Lane::new(LaneId(id), format!("Take {pass}")),
                            at: None,
                        },
                    }
                    .into(),
                );
                actions.push(
                    ItemAction::AddItem {
                        item: Item {
                            lane: Some(LaneId(id)),
                            ..Item::new(ItemId(id), track, "audio", 0.0, 8.0)
                        },
                    }
                    .into(),
                );
            }
        }
        let project = ProjectState::default().apply_all(&actions).unwrap();
        let mut timeline = Timeline::default();
        timeline.view.folded = vec![folder];
        timeline.view.lanes_shown = vec![folder];
        assert_eq!(crate::lanes_shown(&project, &timeline.view), [folder]);
        let spans = crate::folds::spans(&project, &[folder]);
        let rows = crate::folds::rows(&project, &spans, &[]);
        assert_eq!(rows.len(), 2);
        assert_eq!(&*rows[1].name, "Take 2");
        assert_eq!(spans[1].items, [ItemId(12), ItemId(22)]);
        let grab = Grab::Swipe {
            track: folder,
            comp: COMP,
            lane: rows[1].lane.unwrap(),
            from: 2.0,
        };
        let edits = release(&project, &timeline, grab, at(4.0, folder), Held::NONE, &Bindings::default());
        let Edit::Together(batch) = &edits[0] else { panic!("{edits:?}") };
        let after = project.apply_all(batch).unwrap();
        assert!(after.comping(Owner::Track(bus)).comps().is_empty());
        for track in [GUITAR, BASS] {
            let comping = after.comping(Owner::Track(track));
            assert!(
                comping
                    .active_comp()
                    .unwrap()
                    .areas
                    .iter()
                    .any(|area| area.start == 2.0 && area.end == 4.0 && area.lane == LaneId(track.0 * 10 + 2))
            );
        }
        use crate::commands::{Asked, Now, resolve};
        use key_bindings::Command;
        timeline.presence.tracks = vec![folder];
        timeline.presence.time_selection = Some(Range { start: 2.0, end: 4.0 });
        let apply = |project: &ProjectState, command| {
            let now = Now {
                project,
                timeline: &timeline,
                held: &[],
                held_from: None,
                playing: false,
                looping: false,
                metronome: false,
                playhead: 0.,
                loop_range: None,
            };
            match resolve(command, &now).as_slice() {
                [Asked::Edit(Edit::Project(action))] => project.apply(action).unwrap(),
                [Asked::Edit(Edit::Together(actions))] => project.apply_all(actions).unwrap(),
                other => panic!("{other:?}"),
            }
        };
        let kept = apply(&after, Command::KeepFolderTake);
        assert_eq!(kept.comp_holds[&folder].holding(2., 4.).unwrap().take.0, "Take 2");
        let ranked = apply(&after, Command::RankFolderTake { up: true });
        let rejected = apply(&after, Command::RankFolderTake { up: false });
        for id in [ItemId(12), ItemId(22)] {
            assert_eq!(crate::rating_of(ranked.items.get(id).unwrap()), Some(item::Rating::Up(1)));
            assert_eq!(crate::rating_of(rejected.items.get(id).unwrap()), Some(item::Rating::Down));
        }
        let switched = apply(&after, Command::PreviousTake);
        for track in [GUITAR, BASS] {
            let stack = switched.comping(Owner::Track(track));
            let comp = stack.active_comp().unwrap();
            assert_eq!(comp.areas[comp.area_at(3.0).unwrap()].lane, LaneId(track.0 * 10 + 1));
        }
    }

    #[test]
    fn a_shown_lane_dragged_swipes_an_area_into_the_comp() {
        let grab = press(
            &project(),
            &Timeline::default(),
            at(1.0, GUITAR),
            Some(TAKE_2),
            PPS,
            Held::NONE,
            &Bindings::default(),
        )
        .expect("grabs");
        let action = CompingAction::AddCompArea {
            comp: COMP,
            area: seamed(1.0, 3.0, TAKE_2),
        };
        assert_eq!(
            release(
                &project(),
                &Timeline::default(),
                grab,
                at(3.0, GUITAR),
                Held::NONE,
                &Bindings::default()
            )
            .into_iter()
            .next(),
            Some(Edit::Project(
                LaneAction {
                    owner: Owner::Track(GUITAR),
                    action
                }
                .into()
            ))
        );
    }

    /// The guitar's comp after `drags` on its lanes, each from, to, the lane
    /// and what's held, one after another.
    fn comped(drags: &[(f64, f64, LaneId, Held)]) -> Vec<Area> {
        comped_in(project(), drags)
    }

    fn comped_in(mut project: ProjectState, drags: &[(f64, f64, LaneId, Held)]) -> Vec<Area> {
        for &(from, to, lane, held) in drags {
            let grab = press(
                &project,
                &Timeline::default(),
                at(from, GUITAR),
                Some(lane),
                PPS,
                Held::NONE,
                &Bindings::default(),
            )
            .expect("grabs");
            for edit in release(&project, &Timeline::default(), grab, at(to, GUITAR), held, &Bindings::default()) {
                project = match edit {
                    Edit::Project(action) => project.apply(&action),
                    Edit::Together(actions) => project.apply_all(&actions),
                    // What's selected, and the cursor.
                    Edit::Timeline(_) => continue,
                    other => panic!("a project edit: {other:?}"),
                }
                .expect("applies");
            }
        }
        project.comping(Owner::Track(GUITAR)).comp(COMP).expect("the comp").areas.clone()
    }

    #[test]
    fn a_seam_dragged_moves_both_takes_and_with_ctrl_crossfades_them() {
        let one = LaneId(1);
        let swiped = [(1.0, 3.0, one, Held::NONE), (3.0, 5.0, TAKE_2, Held::NONE)];
        // The second starts on the first's end: off the seam, so it swipes.
        let two = [swiped[0], (5.0, 3.0, TAKE_2, Held::NONE)];
        let seam = |to, held| comped(&[two[0], two[1], (3.0, to, TAKE_2, held)]);
        assert_eq!(seam(3.5, Held::NONE), [seamed(1.0, 3.5, one), seamed(3.5, 5.0, TAKE_2)]);
        assert_eq!(
            seam(9.0, Held::NONE)[1].length(),
            5.0 - (5.0 - SHORTEST),
            "stopped before the take it eats is gone"
        );
        let faded = seam(3.1, Held::CTRL);
        assert!(
            (faded[0].fade_out - 0.1).abs() < 1e-9 && (faded[1].fade_in - 0.1).abs() < 1e-9,
            "{faded:?}"
        );
        assert_eq!((faded[0].end, faded[1].start), (3.0, 3.0));
    }

    /// A punch starts hard where its file does: its seam moved, or another
    /// take put there, it crosses into the take beside it.
    #[test]
    fn a_hard_seam_moved_or_a_take_swapped_beside_it_crossfades() {
        let one = LaneId(1);
        let add = |start, end, lane| CompingAction::AddCompArea {
            comp: COMP,
            area: Area::new(start, end, lane),
        };
        let hard = project().comping(Owner::Track(GUITAR));
        let hard = [add(1.0, 3.0, one), add(3.0, 5.0, TAKE_2)]
            .iter()
            .try_fold(hard, |comping, action| comping.apply(action))
            .expect("two areas");
        let after = |edges: &[Edge], action| {
            let actions = crossed(&hard, COMP, 1, edges, action);
            let after = actions.iter().try_fold(hard.clone(), |comping, action| comping.apply(action));
            let areas = after.expect("applies").comp(COMP).expect("the comp").areas.clone();
            (areas[0].fade_out, areas[1].fade_in, areas[1].fade_out)
        };
        let moved = CompingAction::MoveCompAreaEdge {
            comp: COMP,
            index: 1,
            edge: Edge::Start,
            to: 3.5,
        };
        assert_eq!(after(&[Edge::Start], moved), (SEAM, SEAM, 0.0));
        let swapped = CompingAction::SetCompAreaLane {
            comp: COMP,
            index: 1,
            lane: LaneId(1),
        };
        assert_eq!(after(&[Edge::Start, Edge::End], swapped), (SEAM, SEAM, SEAM));
    }

    #[test]
    fn a_swiped_area_crossfades_at_its_ends_however_short() {
        let area = seamed(1.0, 3.0, TAKE_2);
        assert_eq!((area.fade_in, area.fade_out), (0.01, 0.01));
        let short = seamed(1.0, 1.004, TAKE_2);
        assert!(short.fade_in + short.fade_out <= short.length() && short.fade_in > 0.001);
    }

    /// The take clicked is heard as far as it was recorded, crossing with
    /// the one that plays round it; where nothing was, nothing changes.
    #[test]
    fn a_click_on_a_take_chooses_it_there() {
        let one = LaneId(1);
        let recorded = |start: f64, end: f64| {
            let item = Item {
                lane: Some(TAKE_2),
                ..Item::new(ItemId(902), GUITAR, audio_item::KIND, start, end - start)
            };
            project().apply(&ItemAction::AddItem { item }.into()).expect("adds")
        };
        let click = |project, at| comped_in(project, &[(1.0, 9.0, one, Held::NONE), (at, at, TAKE_2, Held::NONE)]);
        assert_eq!(click(recorded(0.0, 10.0), 2.0), [seamed(1.0, 9.0, TAKE_2)]);
        assert_eq!(
            click(recorded(3.0, 5.0), 4.0),
            [seamed(1.0, 3.005, one), seamed(3.005, 4.995, TAKE_2), seamed(4.995, 9.0, one)]
        );
        assert_eq!(click(recorded(3.0, 5.0), 6.0), [seamed(1.0, 9.0, one)], "nothing recorded there");
    }

    /// REAPER leaves a comped track playing the lane it rendered the comp
    /// to, named as the comp is. Takes swiped there are heard, and the lane still is everywhere
    /// else, where the comp has nothing included.
    #[test]
    fn a_swipe_while_a_lane_plays_is_heard_and_nothing_else_changes() {
        const RENDERED: LaneId = LaneId(20);
        const TAKE: LaneId = LaneId(21);
        let on_guitar = |action| {
            ProjectAction::from(LaneAction {
                owner: Owner::Track(GUITAR),
                action,
            })
        };
        let lane = |id, name: &str| {
            on_guitar(CompingAction::AddLane {
                lane: Lane::new(id, name),
                at: None,
            })
        };
        let item = |id, lane, start: f64, end: f64| {
            let item = Item {
                lane: Some(lane),
                ..Item::new(ItemId(id), GUITAR, audio_item::KIND, start, end - start)
            };
            ProjectAction::from(ItemAction::AddItem { item })
        };
        let area = |start, end, lane| {
            on_guitar(CompingAction::AddCompArea {
                comp: COMP,
                area: Area::new(start, end, lane),
            })
        };
        let project = project()
            .apply_all(&[
                lane(RENDERED, "Comp"),
                lane(TAKE, "1"),
                item(901, RENDERED, 10.0, 20.0),
                item(902, RENDERED, 30.0, 40.0),
                item(903, TAKE, 10.0, 40.0),
                area(10.0, 15.0, TAKE),
                on_guitar(CompingAction::PlayLane { lane: RENDERED }),
            ])
            .expect("builds");
        let grab = Grab::Swipe {
            track: GUITAR,
            comp: COMP,
            lane: TAKE,
            from: 32.0,
        };
        let timeline = Timeline::default();
        let edits = release(&project, &timeline, grab, at(34.0, GUITAR), Held::NONE, &Bindings::default());
        let [Edit::Together(actions), Edit::Timeline(select)] = &edits[..] else {
            panic!("one step, and its track selected: {edits:?}")
        };
        assert!(matches!(select, TimelineAction::SelectTracks { tracks, .. } if tracks == &[GUITAR]));
        let done = project.apply_all(actions).expect("applies").comping(Owner::Track(GUITAR));
        let playing = done.active_comp().expect("the comp plays");
        assert_eq!(
            playing.areas,
            [
                Area {
                    fade_out: 0.01,
                    ..Area::new(10.0, 15.0, TAKE)
                },
                seamed(15.0, 20.0, RENDERED),
                seamed(30.0, 32.0, RENDERED),
                seamed(32.0, 34.0, TAKE),
                seamed(34.0, 40.0, RENDERED),
            ]
        );
    }

    /// Two comps, the lane named as the second heard: a swipe goes into the
    /// second; behind a lane no comp is named as (a comp flattened, a take
    /// recorded since), into a new one, made of what plays.
    /// While another take is auditioned it goes into the comp chosen, and
    /// that's what is heard after.
    #[test]
    fn a_swipe_goes_into_the_comp_thats_worked_on() {
        let on_guitar = |action| {
            ProjectAction::from(LaneAction {
                owner: Owner::Track(GUITAR),
                action,
            })
        };
        let second = CompId(COMP.0 + 1);
        let two = project()
            .apply(&on_guitar(CompingAction::CreateComp {
                id: second,
                name: "Take 2".into(),
            }))
            .expect("makes");
        let first = CompingAction::SetActiveComp { id: Some(COMP) };
        for (action, comp) in [
            (CompingAction::PlayLane { lane: TAKE_2 }, second),
            (CompingAction::PlayLane { lane: LaneId(1) }, CompId(second.0 + 1)),
            (first.clone(), COMP),
        ] {
            let playing = two.apply(&on_guitar(action)).expect("chooses");
            assert_eq!(swipe_comp(&playing, GUITAR), comp);
        }
        let auditioned = two
            .apply_all(&[on_guitar(first), on_guitar(CompingAction::AuditionLane { lane: Some(TAKE_2) })])
            .expect("auditions");
        assert_eq!(swipe_comp(&auditioned, GUITAR), COMP);
        let area = CompingAction::AddCompArea {
            comp: COMP,
            area: seamed(1.0, 2.0, TAKE_2),
        };
        let after = heard(&auditioned, GUITAR, COMP, vec![area]).into_iter().map(on_guitar);
        let after = auditioned
            .apply_all(&after.collect::<Vec<_>>())
            .expect("applies")
            .comping(Owner::Track(GUITAR));
        assert_eq!((after.active(), after.auditioned()), (Some(Choice::Comp(COMP)), None));
    }

    /// The seam held is the one that moves, though someone comped before it
    /// while it was dragged; taken away by them, none does.
    #[test]
    fn a_seam_dragged_stays_the_one_held_whoever_comps_before_it() {
        let area = |start, end| {
            ProjectAction::from(LaneAction {
                owner: Owner::Track(GUITAR),
                action: CompingAction::AddCompArea {
                    comp: COMP,
                    area: Area::new(start, end, TAKE_2),
                },
            })
        };
        let areas = |project: &ProjectState| project.comping(Owner::Track(GUITAR)).comp(COMP).map(|comp| comp.areas.clone());
        let pressed = project().apply_all(&[area(40.0, 44.0)]).expect("builds");
        let held = Grab::Swipe {
            track: GUITAR,
            comp: COMP,
            lane: TAKE_2,
            from: 44.0,
        };
        let grab = on_seam(&pressed, held, 0.1);
        assert!(matches!(grab, Grab::Seam { edge: Edge::End, .. }), "{grab:?}");
        let let_go = |project: &ProjectState| {
            release(
                project,
                &Timeline::default(),
                grab,
                at(46.0, GUITAR),
                Held::NONE,
                &Bindings::default(),
            )
        };

        let theirs = pressed.apply_all(&[area(30.0, 32.0)]).expect("theirs");
        let edits = let_go(&theirs);
        let [Edit::Together(actions)] = &edits[..] else {
            panic!("the seam, in one step: {edits:?}")
        };
        let done = areas(&theirs.apply_all(actions).expect("applies")).expect("the comp");
        let ours = done.iter().find(|area| area.start == 40.0).expect("ours");
        assert_eq!(ours.end, 46.0, "{done:?}");
        assert!(done.contains(&Area::new(30.0, 32.0, TAKE_2)), "theirs as it was: {done:?}");

        let gone = pressed.apply_all(&[area(39.0, 45.0)]).expect("theirs over it");
        assert_eq!(let_go(&gone), []);
    }

    #[test]
    fn a_swipe_on_a_track_of_an_edit_group_comps_the_group_as_one_step() {
        use editing::{EditGroup, EditGroupId, EditingAction, GroupTrack, Preset};
        let on_bass = |action| {
            ProjectAction::from(LaneAction {
                owner: Owner::Track(BASS),
                action,
            })
        };
        let mut group = EditGroup::new(EditGroupId(1), "Band", Preset::plain());
        group.tracks = vec![GroupTrack::new(GUITAR, []), GroupTrack::new(BASS, [])];
        let grouped = project()
            .apply_all(&[
                on_bass(CompingAction::AddLane {
                    lane: Lane::new(LaneId(7), "Take 2"),
                    at: None,
                }),
                EditingAction::AddEditGroup { group }.into(),
            ])
            .expect("builds");
        let grab = press(
            &grouped,
            &Timeline::default(),
            at(1.0, GUITAR),
            Some(TAKE_2),
            PPS,
            Held::NONE,
            &Bindings::default(),
        )
        .expect("grabs");
        let [Edit::Together(actions), ..] = &release(
            &grouped,
            &Timeline::default(),
            grab,
            at(3.0, GUITAR),
            Held::NONE,
            &Bindings::default(),
        )[..] else {
            panic!("one step")
        };
        let done = grouped.apply_all(actions).expect("applies");
        let bass = done.comping(Owner::Track(BASS));
        let comp = bass.comps().iter().find(|comp| comp.name == "Comp").expect("the bass has the comp");
        assert_eq!(comp.areas, [seamed(1.0, 3.0, LaneId(7))], "from its own Take 2");
        let locked = grouped
            .apply(
                &ItemAction::AddItem {
                    item: Item {
                        locked: true,
                        lane: Some(LaneId(7)),
                        ..Item::new(ItemId(500), BASS, "audio", 1., 2.)
                    },
                }
                .into(),
            )
            .unwrap();
        assert!(swipe_edit(&locked, &Timeline::default(), GUITAR, COMP, TAKE_2, 1., 3.).is_none());
    }

    /// Two mics of a kit cut and quantized: each plays its Edit lane, of
    /// slices, with the comp they were cut from behind it.
    fn quantized() -> ProjectState {
        use editing::{EditGroup, EditGroupId, EditLanes, EditingAction, GroupTrack, Preset};
        let mut actions = Vec::new();
        let mut group = EditGroup::new(EditGroupId(1), "Drums", Preset::plain());
        for (n, track) in [(0_u64, GUITAR), (1, BASS)] {
            let on = |action| {
                ProjectAction::from(LaneAction {
                    owner: Owner::Track(track),
                    action,
                })
            };
            let lane = |id, name| {
                on(CompingAction::AddLane {
                    lane: Lane::new(id, name),
                    at: None,
                })
            };
            if track == BASS {
                actions.extend([
                    lane(LaneId(1), "Take 1"),
                    lane(TAKE_2, "Take 2"),
                    on(CompingAction::CreateComp {
                        id: COMP,
                        name: "Comp".into(),
                    }),
                ]);
            }
            actions.extend([lane(SOURCE, "Source"), lane(EDIT, "Edit")]);
            let mut item = |id, lane, start: f64, end: f64| {
                let item = Item {
                    lane: Some(lane),
                    ..Item::new(ItemId(n * 100 + id), track, audio_item::KIND, start, end - start)
                };
                actions.push(ItemAction::AddItem { item }.into());
            };
            item(50, TAKE_2, 0.0, 20.0);
            // The second mic's cut goes on a little longer.
            let last = 20.0 + n as f64;
            for (id, (start, end)) in (60..).zip([(0.0, 5.01), (5.0, 10.01), (10.0, last)]) {
                item(id, EDIT, start, end);
            }
            actions.extend([
                on(CompingAction::AddCompArea {
                    comp: COMP,
                    area: Area::new(0.0, 12.0, LaneId(1)),
                }),
                on(CompingAction::PlayLane { lane: EDIT }),
            ]);
            group.tracks.push(GroupTrack {
                lanes: Some(EditLanes {
                    source: SOURCE,
                    edit: EDIT,
                }),
                ..GroupTrack::new(track, [])
            });
        }
        actions.push(EditingAction::AddEditGroup { group }.into());
        project().apply_all(&actions).expect("builds")
    }

    const SOURCE: LaneId = LaneId(30);
    const EDIT: LaneId = LaneId(31);

    /// What `track` plays, when a comp does, its crossfades apart.
    fn playing(project: &ProjectState, track: TrackId) -> Vec<Area> {
        project
            .comping(Owner::Track(track))
            .active_comp()
            .expect("a comp plays")
            .areas
            .iter()
            .map(|area| Area::new(area.start, area.end, area.lane))
            .collect()
    }

    #[test]
    fn a_plain_take_beside_an_old_comp_is_not_a_finished_edit() {
        let play = LaneAction {
            owner: Owner::Track(GUITAR),
            action: CompingAction::PlayLane { lane: TAKE_2 },
        };
        let plain = project().apply(&play.into()).unwrap();
        assert_eq!(over_a_finished(&plain, GUITAR), None);
    }

    #[test]
    fn a_mic_playing_its_own_comp_keeps_its_seams_and_tail() {
        let on = |action| {
            ProjectAction::from(LaneAction {
                owner: Owner::Track(BASS),
                action,
            })
        };
        let kit = quantized()
            .apply_all(&[
                on(CompingAction::AddCompArea {
                    comp: COMP,
                    area: seamed(12.0, 24.0, TAKE_2),
                }),
                on(CompingAction::SetActiveComp { id: Some(COMP) }),
            ])
            .unwrap();
        let comp = swipe_comp(&kit, GUITAR);
        let actions = first_comp(
            &kit,
            GUITAR,
            comp,
            CompingAction::AddCompArea {
                comp,
                area: seamed(3.0, 5.0, TAKE_2),
            },
        );
        let spread = kit.comped_across_group(GUITAR, &actions).unwrap();
        let done = kit
            .apply_all(&spread.into_iter().map(ProjectAction::from).collect::<Vec<_>>())
            .unwrap();
        let bass = done.comping(Owner::Track(BASS));
        let last = bass.active_comp().unwrap().areas.last().unwrap();
        assert_eq!((last.start, last.end, last.fade_in), (12.0, 24.0, SEAM));
    }

    /// A take swiped or clicked in a quantized kit is that take there and the
    /// quantized slices everywhere else, on every mic, and what is swiped
    /// after goes into the same comp. The old comp is as it was.
    #[test]
    fn a_take_swiped_into_a_quantized_kit_keeps_the_rest_of_the_edit() {
        let swiped = |project: &ProjectState, from, to| {
            let pressed = press(
                project,
                &Timeline::default(),
                at(from, GUITAR),
                Some(TAKE_2),
                PPS,
                Held::NONE,
                &Bindings::default(),
            )
            .expect("grabs");
            let let_go = at(to, GUITAR);
            let edits = release(project, &Timeline::default(), pressed, let_go, Held::NONE, &Bindings::default());
            let Some(Edit::Together(actions)) = edits.first() else {
                panic!("one step: {edits:?}")
            };
            project.apply_all(actions).expect("applies")
        };
        let kit = quantized();
        assert!(choose(&kit, GUITAR, swipe_comp(&kit, GUITAR), EDIT, 6.0).is_empty());
        let once = swiped(&kit, 6.0, 8.0);
        for mic in [GUITAR, BASS] {
            assert_eq!(
                playing(&once, mic),
                [Area::new(0.0, 6.0, EDIT), Area::new(6.0, 8.0, TAKE_2), Area::new(8.0, 21.0, EDIT)]
            );
            let old = |project: &ProjectState| project.comping(Owner::Track(mic)).comp(COMP).cloned();
            assert_eq!(old(&once), old(&kit));
        }
        let twice = swiped(&once, 15.0, 16.0);
        assert_eq!(playing(&twice, BASS).len(), 5, "in the same comp");
        assert_eq!(twice.comping(Owner::Track(BASS)).comps().len(), 2);

        let clicked = swiped(&kit, 3.0, 3.0);
        assert_eq!(
            playing(&clicked, BASS),
            [Area::new(0.0, 12.0, TAKE_2), Area::new(12.0, 21.0, EDIT)],
            "the area the old comp has there"
        );
        // And the next click takes no more than the old comp's area either.
        let again = swiped(&swiped(&kit, 15.0, 16.0), 3.0, 3.0);
        assert_eq!(
            playing(&again, BASS),
            [
                Area::new(0.0, 12.0, TAKE_2),
                Area::new(12.0, 15.0, EDIT),
                Area::new(15.0, 16.0, TAKE_2),
                Area::new(16.0, 21.0, EDIT)
            ]
        );
    }

    /// Swiped on a mic that has no edit (put up since the kit was cut), the
    /// others keep theirs outside the swipe.
    #[test]
    fn a_take_swiped_on_a_mic_without_an_edit_keeps_the_others() {
        use editing::{EditGroupId, EditingAction};
        let kit = quantized();
        let bare = kit
            .apply_all(&[
                EditingAction::SetTrackLanes {
                    id: EditGroupId(1),
                    track: GUITAR,
                    lanes: None,
                }
                .into(),
                LaneAction {
                    owner: Owner::Track(GUITAR),
                    action: CompingAction::PlayLane { lane: LaneId(1) },
                }
                .into(),
            ])
            .expect("builds");
        let grab = Grab::Swipe {
            track: GUITAR,
            comp: swipe_comp(&bare, GUITAR),
            lane: TAKE_2,
            from: 6.0,
        };
        let edits = release(&bare, &Timeline::default(), grab, at(8.0, GUITAR), Held::NONE, &Bindings::default());
        let Some(Edit::Together(actions)) = edits.first() else {
            panic!("one step: {edits:?}")
        };
        let done = bare.apply_all(actions).expect("applies");
        let swiped = |lane| [Area::new(0.0, 6.0, lane), Area::new(6.0, 8.0, TAKE_2), Area::new(8.0, 21.0, lane)];
        assert_eq!(playing(&done, GUITAR), swiped(LaneId(1)));
        assert_eq!(playing(&done, BASS), swiped(EDIT));
    }

    /// The quick-swap too, by its key.
    #[test]
    fn a_take_swapped_under_a_quantized_kit_keeps_the_rest_of_the_edit() {
        let mut timeline = Timeline::default();
        timeline.presence.tracks = vec![GUITAR, BASS];
        timeline.presence.edit_cursor = 3.0;
        let kit = quantized();
        let now = crate::commands::Now {
            project: &kit,
            timeline: &timeline,
            playing: false,
            looping: false,
            metronome: false,
            playhead: 0.0,
            loop_range: None,
            held: &[],
            held_from: None,
        };
        let asked = crate::commands::resolve(key_bindings::Command::SwapCompArea { back: false }, &now);
        let [crate::commands::Asked::Edit(Edit::Together(actions))] = &asked[..] else {
            panic!("one step: {asked:?}")
        };
        let swapped = kit.apply_all(actions).expect("applies");
        for mic in [GUITAR, BASS] {
            assert_eq!(playing(&swapped, mic), [Area::new(0.0, 12.0, TAKE_2), Area::new(12.0, 21.0, EDIT)]);
        }
        // That take laid into the edit, the next swap goes on from it.
        let laid_in = swapped
            .apply_all(&[GUITAR, BASS].map(|track| {
                ProjectAction::from(LaneAction {
                    owner: Owner::Track(track),
                    action: CompingAction::PlayLane { lane: EDIT },
                })
            }))
            .expect("plays");
        assert_eq!(phrase_behind(&laid_in, GUITAR, 3.0).map(|area| area.lane), Some(TAKE_2));
    }

    /// A comp made items is the comp still, until they're edited: from then
    /// on a swipe starts from them.
    #[test]
    fn a_comp_made_items_is_swiped_as_the_comp_until_the_items_are_edited() {
        const MADE: LaneId = LaneId(40);
        let on = |action| {
            ProjectAction::from(LaneAction {
                owner: Owner::Track(GUITAR),
                action,
            })
        };
        let item = |id, lane, start: f64, offset| {
            let item = Item {
                lane: Some(lane),
                offset,
                ..Item::new(ItemId(id), GUITAR, audio_item::KIND, start, 10.0)
            };
            ProjectAction::from(ItemAction::AddItem { item })
        };
        let made = project()
            .apply_all(&[
                on(CompingAction::AddLane {
                    lane: Lane::new(MADE, "Comp"),
                    at: None,
                }),
                item(901, TAKE_2, 0.0, 0.0),
                on(CompingAction::AddCompArea {
                    comp: COMP,
                    area: Area::new(2.0, 9.0, TAKE_2),
                }),
                item(902, MADE, 0.0, 0.0),
                on(CompingAction::PlayLane { lane: MADE }),
            ])
            .expect("builds");
        assert_eq!(swipe_comp(&made, GUITAR), COMP);
        // A recorded lane that is only named so is comped from as any take.
        let taken = made
            .apply(&on(CompingAction::AddCompArea {
                comp: COMP,
                area: Area::new(0.0, 2.0, MADE),
            }))
            .expect("comps");
        assert_eq!(swipe_comp(&taken, GUITAR), COMP);
        let moved = made
            .apply(&ItemAction::SlipItem { id: ItemId(902), by: 0.02 }.into())
            .expect("slips");
        assert_ne!(swipe_comp(&moved, GUITAR), COMP);
    }

    #[test]
    fn a_take_lane_alt_dragged_selects_time() {
        let grab = press(
            &project(),
            &Timeline::default(),
            at(9.0, BASS),
            Some(TAKE_2),
            PPS,
            Held::ALT,
            &Bindings::default(),
        )
        .expect("grabs");
        assert_eq!(grab, Grab::Range { from: 9.0 });
    }

    #[test]
    fn nothing_is_grabbed_over_no_track() {
        assert_eq!(
            press(
                &project(),
                &Timeline::default(),
                PointerAt {
                    seconds: 1.0,
                    track: None,
                    across: 0.5
                },
                None,
                PPS,
                Held::NONE,
                &Bindings::default()
            ),
            None
        );
    }

    #[test]
    fn lanes_are_stacked_under_the_head() {
        // A 70 px head and two lanes of 40 under it: 150 px.
        let lanes = [LaneId(1), LaneId(2)];
        let row = 70.0 * (1.0 + 2.0 * TAKE_LANE_SHARE);
        assert!((row - 150.0).abs() < 1e-9);
        assert_eq!(lane_stack(row, 2), (70.0, 40.0));
        assert_eq!(lane_at(10.0, row, &lanes), None, "the head: what plays");
        assert_eq!(lane_at(80.0, row, &lanes), Some(LaneId(1)));
        assert_eq!(lane_at(120.0, row, &lanes), Some(LaneId(2)));
        assert_eq!(lane_at(151.0, row, &lanes), None);
        assert_eq!(lane_at(10.0, row, &[]), None);
    }

    #[test]
    fn split_cuts_each_selected_item_under_the_cursor() {
        let timeline = [
            TimelineAction::SelectItems {
                items: vec![RIFF],
                how: timeline::Pick::Only,
            },
            TimelineAction::SetEditCursor { at: 3.0 },
        ]
        .iter()
        .try_fold(Timeline::default(), |timeline, action| timeline.apply(action))
        .expect("selects");
        assert_eq!(
            split_selected(&project(), &timeline),
            [ItemAction::SplitItem {
                id: RIFF,
                at: 3.0,
                new_id: ItemId(11)
            }
            .into_edit()]
        );
        let outside = timeline.apply(&TimelineAction::SetEditCursor { at: 9.0 }).expect("moves");
        assert!(split_selected(&project(), &outside).is_empty());
    }

    #[test]
    fn zoom_about_the_pointer_stays_in_range() {
        let view = View {
            zoom: 40.0,
            ..Timeline::default().view
        };
        assert_eq!(
            zoom_around(&view, 2.0, 5.0),
            TimelineAction::ZoomAround { factor: 2.0, at: 5.0 }.into()
        );
        let far = View {
            zoom: ZOOM_RANGE.1,
            ..view
        };
        assert_eq!(
            zoom_around(&far, 2.0, 5.0),
            TimelineAction::ZoomAround { factor: 1.0, at: 5.0 }.into()
        );
    }

    fn let_go(timeline: &Timeline, from: PointerAt, to: PointerAt, held: Held) -> Vec<Edit> {
        let grab = press(&project(), timeline, from, None, PPS, held, &Bindings::default()).expect("grabs");
        release(&project(), timeline, grab, to, held, &Bindings::default())
    }

    #[test]
    fn a_plain_drag_on_empty_space_selects_the_items_it_crosses() {
        // From empty space on Bass at 9 s up to Guitar at 3 s: the riff (2 s to 6 s on Guitar) is inside.
        let edits = let_go(&Timeline::default(), at(9.0, BASS), at(3.0, GUITAR), Held::NONE);
        assert_eq!(
            edits,
            [Edit::Timeline(TimelineAction::SelectItems {
                items: vec![RIFF],
                how: Pick::Only
            })]
        );
        let over_a_razor = let_go(&razored(7.0, 8.0), at(9.0, BASS), at(3.0, GUITAR), Held::NONE);
        assert_eq!(
            over_a_razor.last(),
            Some(&Edit::Timeline(TimelineAction::ClearRazor)),
            "the items are what's picked now"
        );
        let added = let_go(&Timeline::default(), at(9.0, BASS), at(3.0, GUITAR), Held::SHIFT);
        assert_eq!(
            added,
            [Edit::Timeline(TimelineAction::SelectItems {
                items: vec![RIFF],
                how: Pick::Add
            })]
        );
    }

    #[test]
    fn ctrl_drag_makes_a_razor_area_on_every_track_crossed_and_shift_ctrl_adds_one() {
        let range = Range { start: 3.0, end: 9.0 };
        let made = let_go(&Timeline::default(), at(9.0, BASS), at(3.0, GUITAR), Held::CTRL);
        let areas: Vec<RazorArea> = [GUITAR, BASS].map(|track| RazorArea { track, range }).into_iter().collect();
        // Guitar comes before Bass in the song.
        let mut wanted = areas.clone();
        wanted.sort_by_key(|area| project().tracks.all().iter().position(|t| t.id == area.track));
        assert_eq!(
            made,
            [Edit::Timeline(TimelineAction::SetRazor {
                areas: wanted,
                how: Pick::Only
            })]
        );
        let added = let_go(&Timeline::default(), at(9.0, BASS), at(8.0, BASS), Held::CTRL_SHIFT);
        assert_eq!(
            added,
            [Edit::Timeline(TimelineAction::SetRazor {
                areas: vec![RazorArea {
                    track: BASS,
                    range: Range { start: 8.0, end: 9.0 }
                }],
                how: Pick::Add
            })]
        );
    }

    fn razored(start: f64, end: f64) -> Timeline {
        Timeline::default()
            .apply(&TimelineAction::SetRazor {
                areas: vec![RazorArea {
                    track: GUITAR,
                    range: Range { start, end },
                }],
                how: Pick::Only,
            })
            .unwrap()
    }

    #[test]
    fn moving_an_item_four_bars_nulls_the_shifted_ridden_samples() {
        use automation::{AutomationAction, Envelope, EnvelopeId, Target};
        use curve::Point;
        let mut envelope = Envelope::new(EnvelopeId(1), Target::Volume(GUITAR));
        envelope.points = vec![
            Point::new(0., 1.),
            Point::new(2., 0.9),
            Point::new(3.25, 0.2),
            Point::new(4., 0.8),
            Point::new(6., 0.4),
            Point::new(7., 1.),
        ];
        let song = project().apply(&AutomationAction::AddEnvelope { envelope }.into()).unwrap();
        let moved = song
            .apply(
                &ItemAction::PlaceItem {
                    id: RIFF,
                    track: GUITAR,
                    position: 10.,
                    copy: None,
                }
                .into(),
            )
            .unwrap();
        let rendered = |song: &ProjectState| {
            let clip = song.items.get(RIFF).unwrap();
            let gain = song.automation.get(EnvelopeId(1)).unwrap();
            (0..192000)
                .map(|frame| {
                    let time = f64::from(frame) / 48000.;
                    let sample = (time * std::f64::consts::TAU * 220.).sin();
                    (sample * gain.value_at(clip.position + time).unwrap()) as f32
                })
                .collect::<Vec<_>>()
        };
        let before = rendered(&song);
        let after = rendered(&moved);
        assert_eq!(moved.items.get(RIFF).unwrap().position, 10.);
        assert!(before.iter().any(|v| v.abs() > 0.5));
        let peak = before.iter().zip(after).map(|(a, b)| (a - b).abs()).fold(0_f32, f32::max);
        assert_eq!(peak, 0.);
    }

    #[test]
    fn razor_areas_take_rides_across_gaps_and_empty_tracks_in_the_same_step() {
        use automation::{AutomationAction, Envelope, EnvelopeId, Target};
        use curve::Point;
        let mut song = project();
        for track in [GUITAR, BASS] {
            let mut envelope = Envelope::new(EnvelopeId(track.0), Target::Pan(track));
            envelope.points = vec![Point::new(0., 0.), Point::new(6.5, 0.75), Point::new(7., 0.)];
            song = song
                .apply(&ProjectAction::Automation(AutomationAction::AddEnvelope { envelope }))
                .unwrap();
        }
        let areas = [GUITAR, BASS]
            .map(|track| RazorArea {
                track,
                range: Range { start: 3., end: 7.5 },
            })
            .to_vec();
        let timeline = Timeline::default()
            .apply(&TimelineAction::SetRazor { areas, how: Pick::Only })
            .unwrap();
        for copy in [false, true] {
            let edits = move_razor(&song, &timeline, 8., copy);
            let [Edit::Together(actions), Edit::Timeline(_)] = edits.as_slice() else {
                panic!("{edits:?}")
            };
            let moved = song.apply_all(actions).unwrap();
            for track in [GUITAR, BASS] {
                let lane = moved.automation.get(EnvelopeId(track.0)).unwrap();
                assert_eq!(lane.value_at(14.5), Some(0.75));
                assert_eq!(lane.value_at(6.5) == Some(0.75), copy);
            }
        }
    }

    #[test]
    fn dragging_a_razor_area_splits_at_its_edges_and_moves_whats_inside_as_one_step() {
        // The riff is 2 s to 6 s; the area 3 s to 5 s, dragged 4 s later.
        let timeline = razored(3.0, 5.0);
        let edits = let_go(&timeline, at(4.0, GUITAR), at(8.0, GUITAR), Held::NONE);
        let next = project().items.all().iter().map(|item| item.id.0).max().unwrap() + 1;
        assert_eq!(edits.len(), 2, "the items as one step, then the area: {edits:?}");
        let Edit::Together(actions) = &edits[0] else {
            panic!("one step: {edits:?}")
        };
        let applied = project().apply_all(actions).expect("the contracts take it");
        let riff: Vec<(f64, f64)> = applied
            .items
            .all()
            .iter()
            .filter(|item| item.track == GUITAR)
            .map(|item| (item.position, item.end()))
            .collect();
        assert!(
            riff.contains(&(2.0, 3.0)) && riff.contains(&(5.0, 6.0)) && riff.contains(&(7.0, 9.0)),
            "split and the middle moved: {riff:?}"
        );
        assert!(applied.items.get(ItemId(next)).is_some(), "the middle is a new item");
        assert_eq!(
            edits[1],
            Edit::Timeline(TimelineAction::SetRazor {
                areas: vec![RazorArea {
                    track: GUITAR,
                    range: Range { start: 7.0, end: 9.0 }
                }],
                how: Pick::Only
            })
        );
    }

    #[test]
    fn alt_held_when_a_razor_drag_is_let_go_copies_instead() {
        let timeline = razored(3.0, 5.0);
        let grab = press(&project(), &timeline, at(4.0, GUITAR), None, PPS, Held::NONE, &Bindings::default()).expect("grabs");
        // Alt pressed while dragging: held when it's let go.
        let edits = release(&project(), &timeline, grab, at(8.0, GUITAR), Held::ALT, &Bindings::default());
        let Edit::Together(actions) = &edits[0] else {
            panic!("one step: {edits:?}")
        };
        let applied = project().apply_all(actions).expect("the contracts take it");
        let riff: Vec<(f64, f64)> = applied
            .items
            .all()
            .iter()
            .filter(|item| item.track == GUITAR)
            .map(|item| (item.position, item.end()))
            .collect();
        assert!(riff.contains(&(2.0, 6.0)), "the original left whole: {riff:?}");
        assert!(riff.contains(&(7.0, 9.0)), "a copy of the inside: {riff:?}");
    }

    #[test]
    fn alt_dragging_an_item_copies_it() {
        let edits = let_go(&Timeline::default(), at(3.0, GUITAR), at(10.0, GUITAR), Held::ALT);
        let Some(Edit::Project(ProjectAction::Item(ItemAction::PlaceItem {
            id: RIFF,
            track: GUITAR,
            position,
            copy: Some(copy),
        }))) = edits.first()
        else {
            panic!("a copy: {edits:?}")
        };
        assert_eq!(*position, 9.0);
        assert_ne!(*copy, RIFF);
        let Some(Edit::Project(placing)) = edits.first() else {
            unreachable!("matched above")
        };
        let after = project().apply(placing).expect("the contracts take it");
        let item = after.items.get(*copy).expect("the copy is there");
        assert_eq!((item.track, item.position, item.length), (GUITAR, 9.0, 4.0));
        assert_eq!(after.items.get(RIFF).map(|riff| riff.position), Some(2.0), "the original stays");
    }

    fn top(seconds: f64, track: TrackId) -> PointerAt {
        PointerAt {
            seconds,
            track: Some(track),
            across: 0.1,
        }
    }

    #[test]
    fn the_top_corner_of_an_item_is_its_fade_handle() {
        // The riff, 2 s to 6 s, no fades: its fade-in handle is at its start, in the top quarter.
        let grab = press(
            &project(),
            &Timeline::default(),
            top(2.03, GUITAR),
            None,
            PPS,
            Held::NONE,
            &Bindings::default(),
        )
        .expect("grabs");
        assert_eq!(
            grab,
            Grab::Fade {
                item: RIFF,
                edge: ItemEdge::Start
            }
        );
        let edits = release(
            &project(),
            &Timeline::default(),
            grab,
            top(3.0, GUITAR),
            Held::NONE,
            &Bindings::default(),
        );
        assert_eq!(
            edits,
            [ItemAction::SetFades {
                id: RIFF,
                fade_in: 1.0,
                fade_out: 0.0
            }
            .into_edit()]
        );
        let out = press(
            &project(),
            &Timeline::default(),
            top(5.98, GUITAR),
            None,
            PPS,
            Held::NONE,
            &Bindings::default(),
        )
        .expect("grabs");
        let edits = release(
            &project(),
            &Timeline::default(),
            out,
            top(10.0, GUITAR),
            Held::NONE,
            &Bindings::default(),
        );
        assert_eq!(
            edits,
            [ItemAction::SetFades {
                id: RIFF,
                fade_in: 0.0,
                fade_out: 0.0
            }
            .into_edit()]
            .iter()
            .take(0)
            .cloned()
            .collect::<Vec<_>>(),
            "past the end: no fade, as it was"
        );
        // Lower down, the same place is the edge: a trim.
        let low = press(
            &project(),
            &Timeline::default(),
            at(2.03, GUITAR),
            None,
            PPS,
            Held::NONE,
            &Bindings::default(),
        );
        assert!(matches!(low, Some(Grab::Trim { .. })), "{low:?}");
    }

    #[test]
    fn an_item_moved_over_another_crossfades_with_it() {
        // A second item on Guitar, 7 s to 9 s; the riff (2 s to 6 s) dragged 2 s later overlaps it by 1 s.
        let mut song = project();
        song = song
            .apply(
                &ItemAction::AddItem {
                    item: Item::new(ItemId(77), GUITAR, "audio", 7.0, 2.0),
                }
                .into(),
            )
            .unwrap();
        let grab = press(
            &song,
            &Timeline::default(),
            at(3.0, GUITAR),
            None,
            PPS,
            Held::NONE,
            &Bindings::default(),
        )
        .expect("grabs");
        let edits = release(&song, &Timeline::default(), grab, at(5.0, GUITAR), Held::NONE, &Bindings::default());
        let Some(Edit::Project(placing)) = edits.first() else {
            panic!("one action: {edits:?}")
        };
        let after = song.apply(placing).expect("the contracts take it");
        let (riff, other) = (after.items.get(RIFF).unwrap(), after.items.get(ItemId(77)).unwrap());
        assert_eq!(
            (riff.position, riff.fade_out.seconds),
            (4.0, 1.0),
            "the earlier fades out across the overlap"
        );
        assert_eq!(other.fade_in.seconds, 1.0, "the later fades in");
    }

    #[test]
    fn ctrl_alt_dragging_an_item_slips_its_content() {
        let edits = let_go(&Timeline::default(), at(3.0, GUITAR), at(3.5, GUITAR), Held::CTRL_ALT);
        assert_eq!(edits, [ItemAction::SlipItem { id: RIFF, by: 0.5 }.into_edit()]);
        let after = project()
            .apply_all(&[ProjectAction::Item(ItemAction::SlipItem { id: RIFF, by: 0.5 })])
            .expect("the contract takes it");
        assert_eq!(
            after.items.get(RIFF).map(|item| item.position),
            project().items.get(RIFF).map(|item| item.position),
            "the item stays"
        );
    }
}

#[cfg(test)]
mod editing_tests;
