//! What a track plays once a recording is on its lanes. The newest take
//! plays where it was recorded; everything that was heard around it goes
//! on playing. A pass over all there was is its lane alone; a punch into
//! the middle of a song is a comp of what played before with the new pass
//! in it, and so is a loop stopped part of the way round, over the pass
//! before it.

use alloc::{format, string::String, vec, vec::Vec};

use comping::{Area, Choice, CompId, Comping, CompingAction, Lane, LaneId};
use item::{Item, ItemAction, ItemId};

use crate::{names_a_comp_or_edit, next_take_lane_name};

/// Stretches shorter than this (seconds) are nothing to keep.
const NOTHING: f64 = 0.001;

/// How far a comp's outer edges are from what it plays, seconds.
const AROUND: f64 = 1.0;

/// How long what played before and an audio take cross over at the edges
/// of a punch (seconds). It ends where the take starts, so the take's
/// first sound is whole.
pub const PUNCH_CROSSFADE: f64 = 0.010;

/// A pass on its lane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Recorded {
    pub lane: LaneId,
    pub start: f64,
    pub end: f64,
}

/// A track's items on no lane given one, so a take can be heard instead of
/// them and not on top of them: the lanes first, then the items.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Laned {
    pub lanes: Vec<CompingAction>,
    pub items: Vec<ItemAction>,
    /// The items that are on a lane now, by their ids in order.
    pub moved: Vec<(ItemId, LaneId)>,
}

/// A lane for what's on no lane of a track about to get takes over `spans`.
/// Where a lane plays, that one; with nothing chosen, a new one, `new_lane`,
/// which plays; where a comp plays, a new one with an area in it for each
/// (one that sounds beside what the comp plays there stays: a comp plays
/// one lane at a time). Nothing when no take lies over any of it.
pub fn laned(lanes: &Comping, on_track: &[Item], spans: &[(f64, f64)], new_lane: impl FnOnce() -> LaneId) -> Laned {
    let loose: Vec<&Item> = on_track.iter().filter(|item| item.lane.is_none()).collect();
    let over = |item: &&&Item| {
        spans
            .iter()
            .any(|(start, end)| item.position < end - NOTHING && item.end() > start + NOTHING)
    };
    if !loose.iter().any(|item| over(&item)) {
        return Laned::default();
    }
    let named = |lane| {
        let takes: Vec<&str> = lanes
            .lanes()
            .iter()
            .map(|lane| lane.name.as_str())
            .filter(|name| !names_a_comp_or_edit(name))
            .collect();
        let lane = Lane::new(lane, next_take_lane_name(&takes));
        CompingAction::AddLane { lane, at: None }
    };
    let (made, lane, going) = match lanes.choice() {
        Some(Choice::Lane(lane)) => (Vec::new(), lane, loose),
        None => {
            let lane = new_lane();
            (vec![named(lane), CompingAction::PlayLane { lane }], lane, loose)
        }
        Some(Choice::Comp(comp)) => {
            let lane = new_lane();
            let mut taken: Vec<(f64, f64)> = lanes
                .comp(comp)
                .map(|comp| comp.areas.iter().map(|area| (area.start, area.end)).collect())
                .unwrap_or_default();
            let mut made = vec![named(lane)];
            let mut going = Vec::new();
            for item in loose.iter().filter(over) {
                let (start, end) = (item.position, item.end());
                if taken.iter().all(|(from, to)| *to <= start || *from >= end) {
                    taken.push((start, end));
                    let area = Area::new(start, end, lane);
                    made.push(CompingAction::AddCompArea { comp, area });
                    going.push(*item);
                }
            }
            if going.is_empty() {
                return Laned::default();
            }
            (made, lane, going)
        }
    };
    let mut laned = Laned {
        lanes: made,
        ..Laned::default()
    };
    for item in going {
        let id = item.id;
        let put = ItemAction::SetItemLane { id, lane: Some(lane) };
        if item.locked {
            // A lock refuses another lane; it is where it was all the same.
            let lock = |locked| ItemAction::SetItemLock { id, locked };
            laned.items.extend([lock(false), put, lock(true)]);
        } else {
            laned.items.push(put);
        }
        laned.moved.push((id, lane));
    }
    laned.moved.sort_unstable();
    laned
}

/// What a track plays after `recorded` (its passes in order, on lanes
/// `lanes` has), as comping's own actions. `before` is what was on the
/// track, and `lanes` still chooses what played then. `crossfade` is how
/// long the two cross at each edge (0 for notes). A comp made for it is
/// called `name`: the same on every mic of a kit, or they'd be comped apart.
pub fn plays_after(
    lanes: &Comping,
    before: &[Item],
    recorded: &[Recorded],
    crossfade: f64,
    name: &str,
    new_comp: impl FnOnce() -> CompId,
) -> Vec<CompingAction> {
    // A pass stopped before anything of it was heard isn't played.
    let recorded: Vec<Recorded> = recorded.iter().filter(|pass| pass.end - pass.start > NOTHING).cloned().collect();
    let Some(last) = recorded.last() else { return Vec::new() };
    let newest = vec![CompingAction::PlayLane { lane: last.lane }];
    // A loop stopped part of the way round leaves the pass before it going
    // on past the last.
    let alone = recorded
        .iter()
        .all(|pass| pass.start >= last.start - NOTHING && pass.end <= last.end + NOTHING);
    let heard: Vec<Area> = match lanes.choice() {
        None => Vec::new(),
        Some(Choice::Lane(lane)) if lane == last.lane && alone => return newest,
        Some(Choice::Lane(lane)) => whole(before, lane).into_iter().collect(),
        Some(Choice::Comp(id)) => lanes.comp(id).map_or_else(Vec::new, |comp| comp.areas.clone()),
    };
    let heard = if heard.iter().any(|area| goes_on(area, before, &recorded)) {
        heard
    } else if alone {
        return newest;
    } else {
        Vec::new()
    };
    let mut actions = Vec::new();
    let mut after = lanes.clone();
    let mut run = |after: &mut Comping, action: CompingAction| {
        if let Ok(next) = after.apply(&action) {
            *after = next;
            actions.push(action);
        }
    };
    let comp = match lanes.choice() {
        Some(Choice::Comp(id)) => id,
        Some(Choice::Lane(_)) | None => {
            let id = new_comp();
            let name = String::from(name);
            run(&mut after, CompingAction::CreateComp { id, name });
            for area in heard {
                run(&mut after, CompingAction::AddCompArea { comp: id, area });
            }
            id
        }
    };
    // One crossfade for them all: passes that start together do so in the
    // comp too, however short the last one is.
    let shortest = recorded.iter().map(|pass| pass.end - pass.start).fold(f64::INFINITY, f64::min);
    let fade = crossfade.min(shortest / 4.0).max(0.0);
    for pass in &recorded {
        let area = Area {
            fade_out: fade,
            ..Area::new(pass.start - fade / 2.0, pass.end - fade, pass.lane)
        };
        run(&mut after, CompingAction::AddCompArea { comp, area });
        for action in crossed(&after, comp, area, fade) {
            run(&mut after, action);
        }
    }
    if lanes.auditioned().is_some() {
        run(&mut after, CompingAction::AuditionLane { lane: None });
    }
    actions
}

/// The fades of what touches `area` in `comp`: out into it, in after it.
fn crossed(lanes: &Comping, comp: CompId, area: Area, fade: f64) -> Vec<CompingAction> {
    let areas = lanes.comp(comp).map_or(&[][..], |comp| &comp.areas[..]);
    areas
        .iter()
        .enumerate()
        .filter_map(|(index, other)| {
            let (fade_in, fade_out) = if other.end == area.start {
                (other.fade_in, fade.min(other.length() - other.fade_in))
            } else if other.start == area.end {
                (fade.min(other.length() - other.fade_out), other.fade_out)
            } else {
                return None;
            };
            Some(CompingAction::SetCompAreaFades {
                comp,
                index: index as u32,
                fade_in: fade_in.max(0.0),
                fade_out: fade_out.max(0.0),
            })
        })
        .collect()
}

/// A name no comp of `tracks` has.
pub fn new_comp_name<'c>(tracks: impl Iterator<Item = &'c Comping> + Clone) -> String {
    let taken = |name: &str| tracks.clone().any(|comping| comping.comps().iter().any(|comp| comp.name == name));
    let numbered = (2..).map(|n: u32| format!("Comp {n}"));
    core::iter::once(String::from("Comp"))
        .chain(numbered)
        .find(|name| !taken(name))
        .unwrap_or_default()
}

/// From before the first of `items` on `lane` to after the end of the last,
/// so an edit that moves their edges a little is still heard whole.
fn whole(items: &[Item], lane: LaneId) -> Option<Area> {
    let on = || items.iter().filter(|item| item.lane == Some(lane));
    let start = on().map(|item| item.position).reduce(f64::min)?;
    let end = on().map(Item::end).reduce(f64::max)?;
    (end > start).then(|| Area::new((start - AROUND).max(start.min(0.0)), end + AROUND, lane))
}

/// Whether something of `before` is heard in `area` outside every pass.
fn goes_on(area: &Area, before: &[Item], recorded: &[Recorded]) -> bool {
    before
        .iter()
        .filter(|item| item.lane == Some(area.lane))
        .map(|item| (item.position.max(area.start), item.end().min(area.end)))
        .filter(|(start, end)| end - start > NOTHING)
        .any(|(start, end)| {
            let left = recorded.iter().fold(vec![(start, end)], |left, pass| {
                left.into_iter()
                    .flat_map(|(start, end)| [(start, end.min(pass.start)), (start.max(pass.end), end)])
                    .filter(|(start, end)| end - start > NOTHING)
                    .collect()
            });
            !left.is_empty()
        })
}
