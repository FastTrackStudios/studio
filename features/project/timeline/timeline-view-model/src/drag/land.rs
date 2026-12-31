//! Where a drag on items puts them, each with the actions that take it
//! there: what's drawn as it goes and what letting go asks for are the same
//! thing, for the item held and everything going along with it.

use std::collections::{BTreeMap, HashMap, HashSet};

use comping::LaneId;
use item::{Item, ItemAction, ItemId, MAX_RATE, MIN_RATE};
use item_editing::{Landed, go_along, hangs_on, landing_lane, plays};
use project::{ProjectAction, ProjectState, lanes::Owner};
use timeline::{Gesture, Reshape, Timeline};
use track::TrackId;

use super::{
    Grab, ItemEdge, SHORTEST,
    along::{along, along_alone, along_off, of_one_kit},
    fades, gain,
    joins::{self, Join, Part},
    next_item_id, pull,
};
use crate::Edit;
use crate::bindings::{Bindings, Held};
use crate::gesture::PointerAt;

/// An item as a drag would leave it.
#[derive(Debug, Clone, PartialEq)]
pub struct Landing {
    pub item: ItemId,
    pub how: Reshape,
    pub track: TrackId,
    pub start: f64,
    pub end: f64,
    pub fade_in: f64,
    pub fade_out: f64,
    /// Its own gain, dB, when that's what's dragged.
    pub gain: Option<f64>,
    /// How fast it would play, when it's being stretched.
    pub rate: Option<f64>,
    /// What takes it there.
    pub actions: Vec<ProjectAction>,
}

impl Landing {
    /// `item` where it is, with `actions` on it.
    fn staying(item: &Item, how: Reshape, actions: impl IntoIterator<Item = ItemAction>) -> Landing {
        Landing {
            item: item.id,
            how,
            track: item.track,
            start: item.position,
            end: item.end(),
            fade_in: item.fade_in.seconds,
            fade_out: item.fade_out.seconds,
            gain: None,
            rate: None,
            actions: actions.into_iter().map(ProjectAction::from).collect(),
        }
    }

    /// `item` with these edges and fades, its content where it was.
    fn reshaped(item: &Item, how: Reshape, (start, end): (f64, f64), fades: (f64, f64)) -> Landing {
        let (fade_in, fade_out) = fitted(fades, end - start);
        let trim = ((start, end) != (item.position, item.end())).then_some(ItemAction::TrimItem { id: item.id, start, end });
        let fade = ((fade_in, fade_out) != (item.fade_in.seconds, item.fade_out.seconds)).then_some(ItemAction::SetFades {
            id: item.id,
            fade_in,
            fade_out,
        });
        // Whichever first keeps the fades inside the item between the two.
        let actions = if fade_in + fade_out <= item.length {
            [fade, trim]
        } else {
            [trim, fade]
        };
        Landing {
            start,
            end,
            fade_in,
            fade_out,
            ..Landing::staying(item, how, actions.into_iter().flatten())
        }
    }

    /// As presence.
    #[must_use]
    pub fn gesture(&self) -> Gesture {
        Gesture::Item {
            item: self.item,
            how: self.how,
            track: self.track,
            start: self.start,
            end: self.end,
            fade_in: self.fade_in,
            fade_out: self.fade_out,
        }
    }

    /// What's changing, in words, when its box doesn't show it.
    #[must_use]
    pub fn readout(&self) -> Option<String> {
        self.gain
            .map(gain::said)
            .or_else(|| self.rate.map(|rate| format!("{rate:.3}\u{d7}")))
    }
}

/// `landings` as one step.
#[must_use]
pub fn edit(landings: Vec<Landing>) -> Vec<Edit> {
    let mut actions: Vec<ProjectAction> = landings.into_iter().flat_map(|landing| landing.actions).collect();
    match actions.len() {
        0 => Vec::new(),
        1 => actions.pop().map(Edit::Project).into_iter().collect(),
        _ => vec![Edit::Together(actions)],
    }
}

/// Where `grab`, let go at `at` with `held` keys, puts the item held (first)
/// and what goes with it; nothing when nothing changes, or it isn't a drag
/// on items.
#[must_use]
pub fn land(project: &ProjectState, timeline: &Timeline, grab: Grab, at: PointerAt, held: Held, bindings: &Bindings) -> Vec<Landing> {
    locations(project, timeline, grab, at, held, bindings, None)
}

/// A drag asks for the same group on every motion. Keep its ids only for
/// that drag. Selection, lanes and links can change underneath it, even
/// when the items themselves are unchanged. Release always starts fresh.
#[derive(Default)]
pub(crate) struct Motion(Option<Followers>);

struct Followers {
    independent: bool,
    tracks: track::Tracks,
    items: item::Items,
    lanes: project::lanes::Compings,
    groups: group::Groups,
    editing: editing::Editing,
    selected: Vec<ItemId>,
    going: Vec<ItemId>,
}

impl Motion {
    fn along<'a>(&mut self, project: &'a ProjectState, timeline: &Timeline, item: ItemId) -> Vec<&'a Item> {
        if let Some(last) = &self.0
            && last.going.first() == Some(&item)
            && last.independent == timeline.view.independent
            && last.tracks == project.tracks
            && last.selected == timeline.presence.items
            && last.items == project.items
            && last.lanes == project.compings
            && last.groups == project.groups
            && last.editing == project.editing
        {
            return last.going.iter().filter_map(|id| project.items.get(*id)).collect();
        }
        let going = along(project, timeline, item);
        self.0 = Some(Followers {
            independent: timeline.view.independent,
            tracks: project.tracks.clone(),
            items: project.items.clone(),
            lanes: project.compings.clone(),
            groups: project.groups.clone(),
            editing: project.editing.clone(),
            selected: timeline.presence.items.clone(),
            going: going.iter().map(|item| item.id).collect(),
        });
        going
    }

    pub(crate) fn preview(
        &mut self,
        project: &ProjectState,
        timeline: &Timeline,
        grab: Grab,
        at: PointerAt,
        held: Held,
        bindings: &Bindings,
    ) -> Vec<Landing> {
        if timeline.view.ripple != timeline::Ripple::Off
            && !bindings.copies(held)
            && let Grab::Move {
                item,
                track,
                position,
                offset,
                copy: false,
            } = grab
            && at.track.is_none_or(|onto| onto == track)
        {
            let going = self.along(project, timeline, item);
            let on = item_editing::On {
                independent: timeline.view.independent,
                ..item_editing::On::items(going.iter().map(|i| i.id).collect())
            };
            let request = item_editing::ArrangeRequest::NudgeItems {
                on,
                by: (at.seconds - offset).max(0.) - position,
            };
            let actions = match crate::by_hand::ripple(project, timeline, &[request]) {
                Some(Edit::Project(a)) => vec![a],
                Some(Edit::Together(actions)) => actions,
                _ => return Vec::new(),
            };
            return actions
                .into_iter()
                .filter_map(|action| {
                    let ProjectAction::Item(ItemAction::MoveItem { id, position, track }) = action else {
                        return None;
                    };
                    let old = project.items.get(id)?;
                    let moved = ItemAction::MoveItem { id, position, track };
                    Some(Landing {
                        track,
                        start: position,
                        end: position + old.length,
                        ..Landing::staying(old, Reshape::Move, [moved])
                    })
                })
                .collect();
        }
        locations(project, timeline, grab, at, held, bindings, Some(self))
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Phase {
    Preview,
    Release,
}

fn locations(
    project: &ProjectState,
    timeline: &Timeline,
    grab: Grab,
    at: PointerAt,
    held: Held,
    bindings: &Bindings,
    mut motion: Option<&mut Motion>,
) -> Vec<Landing> {
    let phase = if motion.is_some() { Phase::Preview } else { Phase::Release };
    let mut with = |item: ItemId| match motion.as_deref_mut() {
        Some(motion) => motion.along(project, timeline, item),
        None => along(project, timeline, item),
    };
    match grab {
        Grab::Move {
            item,
            track,
            position,
            offset,
            copy,
        } => {
            // Over another mic of its own kit it stays on its track.
            let onto = at.track.filter(|onto| !of_one_kit(project, track, *onto));
            let to = ((at.seconds - offset).max(0.0), onto.unwrap_or(track));
            if to == (position, track) {
                Vec::new()
            } else {
                let going = if to.1 == track {
                    with(item)
                } else {
                    along_off(project, timeline, item)
                };
                moved(project, &going, to, copy || bindings.copies(held), timeline.view.fades, phase)
            }
        }
        Grab::Trim { item, edge, .. } => trimmed(project, &with(item), edge, at.seconds),
        Grab::Stretch { item, edge, .. } => stretched(&with(item), edge, at.seconds),
        Grab::Fade { item, edge } => faded(&with(item), edge, at.seconds),
        Grab::FadeCurve { item, edge, from, curve } => {
            let Some(shape) = project.items.get(item).map(|item| fades::at(item, edge).shape) else {
                return Vec::new();
            };
            shaped(
                &with(item),
                edge,
                fades::curved(shape, curve + CURVE_PER_HEIGHT * (at.across - from)),
            )
        }
        Grab::NextFadeShape { item, edge } => {
            let Some(shape) = project.items.get(item).map(|item| fades::at(item, edge).shape) else {
                return Vec::new();
            };
            shaped(&with(item), edge, fades::next(shape))
        }
        Grab::Slip { item, from } => slipped(&with(item), at.seconds - from),
        Grab::Pull { item, from, note } => pull::pulled(&with(item), note, note + at.seconds - from)
            .into_iter()
            .map(|(item, actions)| Landing::staying(item, Reshape::Slip, actions))
            .collect(),
        Grab::Gain { item, from, line } => {
            let to = gain::at_line(gain_line((from, line), at.across, held));
            let Some(was) = project.items.get(item).and_then(gain::of) else {
                return Vec::new();
            };
            let by = to - was.max(gain::QUIETEST_DB);
            if at.across == from && line == gain::line(was) {
                Vec::new()
            } else {
                gained(project, &gain_members(project, timeline, item), |db| gain::moved(db, by))
            }
        }
        Grab::Roll { join, from } => rolled(project, &joins::pairs(project, timeline, &join), &join, at.seconds - from),
        Grab::Range { .. }
        | Grab::Swipe { .. }
        | Grab::Seam { .. }
        | Grab::Marquee { .. }
        | Grab::Razor { .. }
        | Grab::MoveRazor { .. } => Vec::new(),
    }
}

/// How far a fade bends for an item's whole height dragged.
const CURVE_PER_HEIGHT: f64 = 2.0;

// A folder gain gesture explicitly takes the other mics with it.
fn gain_members<'a>(project: &'a ProjectState, timeline: &Timeline, item: ItemId) -> Vec<&'a Item> {
    let mut at = project.items.get(item).map(|item| item.track);
    for _ in 0..64 {
        let Some(parent) = at.and_then(|track| project.tracks.get(track)?.parent) else {
            break;
        };
        if timeline.view.folded.contains(&parent) {
            return along(project, timeline, item);
        }
        at = Some(parent);
    }
    along_alone(project, timeline, item)
}

/// Where the gain line is for a pointer `across` an item, held `from` there
/// when the line was at `line`: with Shift, it follows a tenth as far.
#[must_use]
pub fn gain_line((from, line): (f64, f64), across: f64, held: Held) -> f64 {
    (line + (across - from) * if held.shift { gain::FINE } else { 1.0 }).clamp(0.0, 1.0)
}

/// `by` kept between `low` and `high`; nothing when there's no room.
fn within(by: f64, low: f64, high: f64) -> f64 {
    if low <= high { by.clamp(low, high) } else { 0.0 }
}

/// Two fades cut to fit in `length`, as they were to one another.
fn fitted((fade_in, fade_out): (f64, f64), length: f64) -> (f64, f64) {
    let both = fade_in + fade_out;
    if both <= length {
        return (fade_in, fade_out);
    }
    let share = length / both * (1.0 - 1e-9);
    (fade_in * share, fade_out * share)
}

fn most(items: &[&Item], of: impl Fn(&Item) -> f64) -> f64 {
    items.iter().map(|item| of(item)).fold(f64::NEG_INFINITY, f64::max)
}

fn least(items: &[&Item], of: impl Fn(&Item) -> f64) -> f64 {
    items.iter().map(|item| of(item)).fold(f64::INFINITY, f64::min)
}

/// `items` moved (or copied) as the first goes to `to`: the others as far
/// from it in time and in tracks as they were, all kept on the timeline and
/// among the tracks.
pub(super) fn moved(
    project: &ProjectState,
    items: &[&Item],
    (to, onto): (f64, TrackId),
    copy: bool,
    prefs: timeline::FadeDefaults,
    phase: Phase,
) -> Vec<Landing> {
    let Some(first) = items.first() else { return Vec::new() };
    let how = if copy { Reshape::Copy } else { Reshape::Move };
    if prefs.automatic && prefs.shape.is_none() && items.len() == 1 && first.lane.is_none() && !(copy && first.group.is_some()) {
        // One action, as `session do place_item` sends: the crossfades it
        // makes are its rule's (`Items::placing`).
        let copy = copy.then(|| ItemId(next_item_id(project)));
        let place = ItemAction::PlaceItem {
            id: first.id,
            track: onto,
            position: to,
            copy,
        };
        let mut landing = Landing {
            track: onto,
            start: to,
            end: to + first.length,
            ..Landing::staying(first, how, [place])
        };
        if phase == Phase::Release
            && let Some(id) = copy
        {
            let made = Item { id, ..(*first).clone() };
            landing.actions.extend(hangs_on(project, &[(made, first.id)]));
        }
        return vec![landing];
    }
    let by = (to - first.position).max(-least(items, |item| item.position));
    let order: Vec<TrackId> = project.tracks.all().iter().map(|track| track.id).collect();
    let row_of: HashMap<TrackId, i64> = order.iter().zip(0..).map(|(track, row)| (*track, row)).collect();
    let rows: Vec<i64> = items.iter().filter_map(|item| row_of.get(&item.track).copied()).collect();
    let (Some(top), Some(foot), Some(was), Some(now)) = (rows.iter().min(), rows.iter().max(), row_of.get(&first.track), row_of.get(&onto))
    else {
        return Vec::new();
    };
    let down = (now - was).clamp(-top, order.len() as i64 - 1 - foot);
    if (by, down) == (0.0, 0) {
        return Vec::new();
    }
    let mut next = if copy { next_item_id(project) } else { 0 };
    let mut groups: HashMap<u32, u32> = HashMap::new();
    let mut group = if copy {
        project.items.all().iter().filter_map(|item| item.group).max().unwrap_or(0)
    } else {
        0
    };
    let landed: Vec<Item> = items
        .iter()
        .map(|item| {
            let mut landed = project.in_beats().moved(item, (item.position + by).max(0.0));
            landed.track = row_of
                .get(&item.track)
                .and_then(|row| order.get(usize::try_from(row + down).ok()?))
                .copied()
                .unwrap_or(item.track);
            landed.lane = lane_onto(project, item, landed.track, landed.position);
            if copy {
                landed.id = ItemId(next);
                next += 1;
                // The copies are a group of their own.
                landed.group = item.group.map(|own| {
                    *groups.entry(own).or_insert_with(|| {
                        group += 1;
                        group
                    })
                });
            }
            landed
        })
        .collect();
    let mut landings: Vec<Landing> = items
        .iter()
        .zip(&landed)
        .map(|(item, landed)| {
            let id = landed.id;
            let place = ItemAction::MoveItem {
                id,
                track: landed.track,
                position: landed.position,
            };
            let on_lane = |lane| ItemAction::SetItemLane { id, lane };
            let actions = if copy {
                vec![ItemAction::AddItem { item: landed.clone() }]
            } else if (landed.track, landed.lane) == (item.track, item.lane) {
                vec![place]
            } else {
                // Let go of its lane where it is, then moved: the other
                // track may not have it.
                vec![on_lane(None), place, on_lane(landed.lane)]
            };
            Landing {
                track: landed.track,
                start: landed.position,
                end: landed.end(),
                ..Landing::staying(item, how, actions)
            }
        })
        .collect();
    if phase == Phase::Preview {
        return landings;
    }
    let faded = if prefs.automatic {
        crossfades(project, &landed, prefs.shape.unwrap_or(item::FadeShape::EqualPower))
    } else {
        Vec::new()
    };
    let made: Vec<(Item, ItemId)> = items
        .iter()
        .zip(&landed)
        .filter(|_| copy)
        .map(|(item, landed)| (landed.clone(), item.id))
        .collect();
    let went = if copy { Landed::copied } else { Landed::moved };
    let landed: Vec<Landed> = items.iter().zip(&landed).map(|(was, now)| went(was, now)).collect();
    if let Some(last) = landings.last_mut() {
        last.actions.extend(faded.into_iter().map(ProjectAction::from));
        last.actions.extend(go_along(project, &landed));
        last.actions.extend(hangs_on(project, &made));
    }
    landings
}

/// The lane `item` is on when it is put on `track` at `at`. One that isn't
/// heard stays on the lane of its number where the track has it (a kit's
/// recordings beside their slices).
fn lane_onto(project: &ProjectState, item: &Item, track: TrackId, at: f64) -> Option<LaneId> {
    let theirs = project.comping(Owner::Track(track));
    let own = item.lane.filter(|lane| !plays(project, item) && theirs.lane(*lane).is_some());
    own.or_else(|| landing_lane(project, item, track, at))
}

/// The fades that crossfade `landed` with the items staying where they are,
/// on one track and lane, across each overlap: the earlier out, the later in.
/// One lying inside the other keeps its fades, as `Items::placing` has it.
fn crossfades(project: &ProjectState, landed: &[Item], shape: item::FadeShape) -> Vec<ItemAction> {
    let moving: HashSet<ItemId> = landed.iter().map(|item| item.id).collect();
    let tracks: HashSet<TrackId> = landed.iter().map(|item| item.track).collect();
    let mut staying: HashMap<(TrackId, Option<LaneId>), Vec<&Item>> = HashMap::new();
    for item in project
        .items
        .all()
        .iter()
        .filter(|item| tracks.contains(&item.track) && !moving.contains(&item.id))
    {
        staying.entry((item.track, item.lane)).or_default().push(item);
    }
    let mut shapes = Vec::new();
    let mut fades: BTreeMap<ItemId, (f64, f64)> = BTreeMap::new();
    for item in landed {
        for other in staying.get(&(item.track, item.lane)).into_iter().flatten() {
            let (earlier, later) = if other.position <= item.position {
                (*other, item)
            } else {
                (item, *other)
            };
            let overlap = earlier.end() - later.position;
            if overlap <= 0.0 || earlier.end() >= later.end() || later.position <= earlier.position {
                continue;
            }
            let own = |fades: &BTreeMap<ItemId, (f64, f64)>, item: &Item| {
                fades
                    .get(&item.id)
                    .copied()
                    .unwrap_or((item.fade_in.seconds, item.fade_out.seconds))
            };
            let (out, into) = ((own(&fades, earlier).0, overlap), (overlap, own(&fades, later).1));
            for (item, both) in [(earlier, out), (later, into)] {
                if both.0 + both.1 <= item.length {
                    fades.insert(item.id, both);
                    let end = if item.id == earlier.id {
                        item::FadeEnd::Out
                    } else {
                        item::FadeEnd::In
                    };
                    shapes.push(ItemAction::SetFadeShape {
                        id: item.id,
                        end,
                        shape,
                        curve: 0.,
                    });
                }
            }
        }
    }
    fades
        .into_iter()
        .map(|(id, (fade_in, fade_out))| ItemAction::SetFades { id, fade_in, fade_out })
        .chain(shapes)
        .collect()
}

/// `items`' edges moved by as much as takes the first's to `to`, as far as
/// all of them can go: none past its other edge, or before its content.
fn trimmed(project: &ProjectState, items: &[&Item], edge: ItemEdge, to: f64) -> Vec<Landing> {
    let Some(first) = items.first() else { return Vec::new() };
    let asked = to - if edge == ItemEdge::Start { first.position } else { first.end() };
    let by = match edge {
        ItemEdge::Start => within(
            asked,
            -least(items, |item| item.position.min(project.in_beats().room(item).0)),
            least(items, |item| item.length - SHORTEST),
        ),
        ItemEdge::End => within(
            asked,
            most(items, |item| SHORTEST - item.length),
            least(items, |item| project.in_beats().room(item).1),
        ),
    };
    if by == 0.0 {
        return Vec::new();
    }
    let edges = |item: &Item| {
        // Exactly where it's put, when it can go there.
        let exact = (item.id == first.id && by == asked).then_some(to);
        match edge {
            ItemEdge::Start => (exact.unwrap_or(item.position + by).clamp(0.0, item.end() - SHORTEST), item.end()),
            ItemEdge::End => (item.position, exact.unwrap_or(item.end() + by).max(item.position + SHORTEST)),
        }
    };
    items
        .iter()
        .map(|item| Landing::reshaped(item, Reshape::Trim, edges(item), (item.fade_in.seconds, item.fade_out.seconds)))
        .collect()
}

/// `items` stretched as the first is when its edge goes to `to`, about its
/// other edge: the same content, faster or slower, at its own pitch.
fn stretched(items: &[&Item], edge: ItemEdge, to: f64) -> Vec<Landing> {
    let Some(first) = items.first() else { return Vec::new() };
    let (about, length) = match edge {
        ItemEdge::Start => (first.end(), first.end() - to),
        ItemEdge::End => (first.position, to - first.position),
    };
    let shortest = most(items, |item| (item.rate / MAX_RATE).max(SHORTEST / item.length));
    // Nothing pushed before the start.
    let room = least(items, |item| {
        if item.position < about {
            about / (about - item.position)
        } else {
            f64::INFINITY
        }
    });
    let longest = least(items, |item| item.rate / MIN_RATE).min(room);
    let by = (length / first.length).max(shortest).min(longest.max(shortest));
    if (by - 1.0).abs() < 1e-9 {
        return Vec::new();
    }
    items.iter().map(|item| stretched_by(item, about, by)).collect()
}

fn stretched_by(item: &Item, about: f64, by: f64) -> Landing {
    let rate = (item.rate / by).clamp(MIN_RATE, MAX_RATE);
    let start = (about + (item.position - about) * by).max(0.0);
    let pitch = (!item.preserve_pitch).then_some(ItemAction::SetPreservePitch {
        id: item.id,
        preserve: true,
    });
    let place = ((start - item.position).abs() > 1e-12).then_some(ItemAction::MoveItem {
        id: item.id,
        track: item.track,
        position: start,
    });
    let actions = [pitch, Some(ItemAction::SetRate { id: item.id, rate }), place]
        .into_iter()
        .flatten();
    Landing {
        start,
        end: start + item.length * by,
        fade_in: item.fade_in.seconds * by,
        fade_out: item.fade_out.seconds * by,
        rate: Some(rate),
        ..Landing::staying(item, Reshape::Stretch, actions)
    }
}

/// `items`' fades at `edge` as much longer as the first's is when it ends at
/// `to`: each stops at its item's other fade, and at nothing.
fn faded(items: &[&Item], edge: ItemEdge, to: f64) -> Vec<Landing> {
    let Some(first) = items.first() else { return Vec::new() };
    let by = match edge {
        ItemEdge::Start => to - first.position - first.fade_in.seconds,
        ItemEdge::End => first.end() - to - first.fade_out.seconds,
    };
    let landings: Vec<Landing> = items
        .iter()
        .map(|item| {
            let (fade_in, fade_out) = (item.fade_in.seconds, item.fade_out.seconds);
            let longer = |fade: f64, other: f64| (fade + by).clamp(0.0, (item.length - other).max(0.0));
            let fades = match edge {
                ItemEdge::Start => (longer(fade_in, fade_out), fade_out),
                ItemEdge::End => (fade_in, longer(fade_out, fade_in)),
            };
            Landing::reshaped(item, Reshape::Fade, (item.position, item.end()), fades)
        })
        .collect();
    changed(landings)
}

/// `landings`, or nothing when none of them does anything.
fn changed(landings: Vec<Landing>) -> Vec<Landing> {
    if landings.iter().all(|landing| landing.actions.is_empty()) {
        Vec::new()
    } else {
        landings
    }
}

fn shaped(items: &[&Item], edge: ItemEdge, shape: (item::FadeShape, f64)) -> Vec<Landing> {
    changed(
        items
            .iter()
            .map(|item| Landing::staying(item, Reshape::Fade, fades::set(item, edge, shape)))
            .collect(),
    )
}

/// `items`' content slipped `by` seconds under them, as far as all have it.
fn slipped(items: &[&Item], by: f64) -> Vec<Landing> {
    let by = by.max(-least(items, |item| item.room().0.min(item.room().1)));
    if by == 0.0 {
        return Vec::new();
    }
    items
        .iter()
        .map(|item| Landing::staying(item, Reshape::Slip, [ItemAction::SlipItem { id: item.id, by }]))
        .collect()
}

/// `items` at the gain `to` makes of theirs, those that are audio.
fn gained(project: &ProjectState, items: &[&Item], to: impl Fn(f64) -> f64) -> Vec<Landing> {
    let one = |item: &&Item| {
        let db = to(gain::of(item)?);
        Some(Landing {
            gain: Some(db),
            actions: gain::set(project, item, db).into_iter().collect(),
            ..Landing::staying(item, Reshape::Gain, None)
        })
    };
    items.iter().filter_map(one).collect()
}

/// `item` and what goes with it back at 0 dB: what a double-click on the
/// gain line asks for.
#[must_use]
pub fn unity(project: &ProjectState, timeline: &Timeline, item: ItemId) -> Vec<Edit> {
    edit(gained(project, &gain_members(project, timeline, item), |_| 0.0))
}

/// `pairs` of items with their join dragged `by`: its middle moves both
/// edges, the overlap as it was; an edge of a crossfade moves alone, and
/// both fades last as long as the overlap then does.
fn rolled(project: &ProjectState, pairs: &[(&Item, &Item)], join: &Join, by: f64) -> Vec<Landing> {
    let (mut low, mut high) = (f64::NEG_INFINITY, f64::INFINITY);
    for (before, after) in pairs {
        let overlap = (before.end() - after.position).max(0.0);
        let earliest = -after.position.min(project.in_beats().room(after).0);
        let (from, to) = match join.part {
            Part::Middle => (
                earliest.max((before.fade_in.seconds + before.fade_out.seconds).max(SHORTEST) - before.length),
                (after.length - (after.fade_in.seconds + after.fade_out.seconds).max(SHORTEST)).min(project.in_beats().room(before).1),
            ),
            Part::Start => (
                earliest.max(overlap - before.length + before.fade_in.seconds),
                overlap.min(after.length - after.fade_out.seconds - SHORTEST),
            ),
            Part::End => (
                (-overlap).max(SHORTEST - before.length + before.fade_in.seconds),
                (after.length - after.fade_out.seconds - overlap).min(project.in_beats().room(before).1),
            ),
        };
        (low, high) = (low.max(from), high.min(to));
    }
    let by = within(by, low, high);
    if by == 0.0 {
        return Vec::new();
    }
    pairs
        .iter()
        .flat_map(|(before, after)| rolled_by(before, after, join.part, by))
        .collect()
}

fn rolled_by(before: &Item, after: &Item, part: Part, by: f64) -> Vec<Landing> {
    let end = if part == Part::Start { before.end() } else { before.end() + by };
    let start = if part == Part::End {
        after.position
    } else {
        (after.position + by).max(0.0)
    };
    let (out, into) = if part == Part::Middle {
        (before.fade_out.seconds, after.fade_in.seconds)
    } else {
        ((end - start).max(0.0), (end - start).max(0.0))
    };
    vec![
        Landing::reshaped(before, Reshape::Roll, (before.position, end), (before.fade_in.seconds, out)),
        Landing::reshaped(after, Reshape::Roll, (start, after.end()), (into, after.fade_out.seconds)),
    ]
}
