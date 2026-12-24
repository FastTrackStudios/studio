//! What a track plays once a recording is on its lanes. The newest take
//! plays where it was recorded; everything that was heard around it goes
//! on playing. A pass over all there was is its lane alone; a punch into
//! the middle of a song is a comp of what played before with the new pass
//! in it.

use alloc::{vec, vec::Vec};

use comping::{Area, Choice, CompId, Comping, CompingAction, Lane, LaneId};
use item::{Item, ItemAction};

/// Stretches shorter than this (seconds) are nothing to keep.
const NOTHING: f64 = 0.001;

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
/// them and not on top of them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Laned {
    pub lanes: Vec<CompingAction>,
    pub items: Vec<ItemAction>,
}

/// The lane for what's on no lane of a track about to get takes over
/// `spans`: the lane that plays, or with no lanes yet a first one,
/// `new_lane`. Nothing when no take lies over any of it, or a comp plays
/// (it plays one lane at a time, and they sound besides it).
pub fn laned(lanes: &Comping, on_track: &[Item], spans: &[(f64, f64)], new_lane: impl FnOnce() -> LaneId) -> Laned {
    let loose: Vec<&Item> = on_track.iter().filter(|item| item.lane.is_none()).collect();
    let over = |item: &&Item| {
        spans
            .iter()
            .any(|(start, end)| item.position < end - NOTHING && item.end() > start + NOTHING)
    };
    if !loose.iter().any(over) {
        return Laned::default();
    }
    let (lanes, lane) = match lanes.choice() {
        Some(Choice::Lane(lane)) => (Vec::new(), lane),
        None if lanes.lanes().is_empty() => {
            let lane = new_lane();
            let first = Lane::new(lane, "1");
            (
                vec![CompingAction::AddLane { lane: first, at: None }, CompingAction::PlayLane { lane }],
                lane,
            )
        }
        Some(Choice::Comp(_)) | None => return Laned::default(),
    };
    let items = loose
        .iter()
        .map(|item| ItemAction::SetItemLane {
            id: item.id,
            lane: Some(lane),
        })
        .collect();
    Laned { lanes, items }
}

/// What a track plays after `recorded` (its passes in order, on lanes
/// `lanes` has), as comping's own actions. `before` is what was on the
/// track, and `lanes` still chooses what played then. `crossfade` is how
/// long the two cross at each edge (0 for notes).
pub fn plays_after(
    lanes: &Comping,
    before: &[Item],
    recorded: &[Recorded],
    crossfade: f64,
    new_comp: impl FnOnce() -> CompId,
) -> Vec<CompingAction> {
    let Some(last) = recorded.last() else { return Vec::new() };
    let newest = vec![CompingAction::PlayLane { lane: last.lane }];
    let heard: Vec<Area> = match lanes.choice() {
        None => return newest,
        Some(Choice::Lane(lane)) if lane == last.lane => return newest,
        Some(Choice::Lane(lane)) => whole(before, lane).into_iter().collect(),
        Some(Choice::Comp(id)) => lanes.comp(id).map_or_else(Vec::new, |comp| comp.areas.clone()),
    };
    if !heard.iter().any(|area| goes_on(area, before, recorded)) {
        return newest;
    }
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
            let name = lanes.unused_comp_name("Comp");
            run(&mut after, CompingAction::CreateComp { id, name });
            for area in heard {
                run(&mut after, CompingAction::AddCompArea { comp: id, area });
            }
            id
        }
    };
    for pass in recorded {
        let fade = crossfade.min((pass.end - pass.start) / 4.0).max(0.0);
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

/// From the first of `items` on `lane` to the end of the last.
fn whole(items: &[Item], lane: LaneId) -> Option<Area> {
    let on = || items.iter().filter(|item| item.lane == Some(lane));
    let start = on().map(|item| item.position).reduce(f64::min)?;
    let end = on().map(Item::end).reduce(f64::max)?;
    (end > start).then(|| Area::new(start, end, lane))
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
