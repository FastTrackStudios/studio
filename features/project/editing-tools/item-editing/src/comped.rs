//! What a comp plays of an item goes along when the item does. Without it a
//! take moved, copied or deleted leaves its area behind: it falls silent,
//! and nothing plays where it was.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec::Vec,
};

use comping::{Area, Choice, Comping, CompingAction, How, LaneId, Went};
use item::{Item, ItemId};
use project::{
    ProjectAction, ProjectState,
    lanes::{LaneAction, Owner},
};
use track::TrackId;

/// How far short of an area's edge a lane's items may end and still be
/// there all of it: a crossfade's length.
const CLOSE: f64 = 0.02;

/// An item as it was, and as it is now if it is anywhere.
#[derive(Debug, Clone, PartialEq)]
pub struct Landed {
    pub was: Item,
    pub now: Option<Item>,
    /// It is where it was as well.
    pub copy: bool,
}

impl Landed {
    #[must_use]
    pub fn moved(was: &Item, now: &Item) -> Landed {
        Landed {
            was: was.clone(),
            now: Some(now.clone()),
            copy: false,
        }
    }

    #[must_use]
    pub fn copied(was: &Item, now: &Item) -> Landed {
        Landed {
            copy: true,
            ..Landed::moved(was, now)
        }
    }

    #[must_use]
    pub fn gone(was: &Item) -> Landed {
        Landed {
            was: was.clone(),
            now: None,
            copy: false,
        }
    }

    /// Whether it is now on the lane it was on, somewhere else or not.
    fn on_its_lane(&self) -> Option<&Item> {
        self.now
            .as_ref()
            .filter(|now| (now.track, now.lane) == (self.was.track, self.was.lane))
    }
}

/// The comps of the tracks `landed` came from and went to, their areas gone
/// along: as they are once the items are where they landed.
#[must_use]
pub fn go_along(project: &ProjectState, landed: &[Landed]) -> Vec<ProjectAction> {
    let tracks: BTreeSet<TrackId> = landed
        .iter()
        .flat_map(|landed| [Some(landed.was.track), landed.now.as_ref().map(|now| now.track)])
        .flatten()
        .collect();
    let mut out = Vec::new();
    for track in tracks {
        let owner = Owner::Track(track);
        let Some(was) = project.compings.get(owner).filter(|comping| !comping.comps().is_empty()) else {
            continue;
        };
        out.extend(areas_as(owner, was, &on_track(project, track, was, landed)));
    }
    out
}

/// The comps of `tracks` with each time where `to` says it is now on that
/// lane, what is `gone` for good let go of first.
pub(crate) fn retimed(
    project: &ProjectState,
    tracks: &[TrackId],
    gone: &[Landed],
    to: impl Fn(TrackId, LaneId, f64) -> f64,
) -> Vec<ProjectAction> {
    let mut out = Vec::new();
    for track in tracks.iter().copied().filter(|track| has_comps(project, *track)) {
        let owner = Owner::Track(track);
        let was = project.comping(owner);
        let now = on_track(project, track, &was, gone).retimed(|lane, at| to(track, lane, at));
        out.extend(areas_as(owner, &was, &now));
    }
    out
}

/// Whether `track` has comps: time put in or taken out goes through every
/// lane of it, or they would play the wrong moments.
pub(crate) fn has_comps(project: &ProjectState, track: TrackId) -> bool {
    let comping = project.compings.get(Owner::Track(track));
    comping.is_some_and(|comping| !comping.comps().is_empty())
}

/// The actions that give the comps of `was` the areas they have in `now`.
pub fn areas_as(owner: Owner, was: &Comping, now: &Comping) -> impl Iterator<Item = ProjectAction> {
    was.areas_as(now).into_iter().map(move |action| LaneAction { owner, action }.into())
}

fn on_track(project: &ProjectState, track: TrackId, comping: &Comping, landed: &[Landed]) -> Comping {
    let rows = Rows::of(project, track);
    let gone: BTreeSet<ItemId> = landed.iter().filter(|landed| !landed.copy).map(|landed| landed.was.id).collect();
    let went: Vec<Went> = landed
        .iter()
        .filter(|landed| landed.was.track == track)
        .flat_map(|landed| rows.went(landed))
        .collect();
    let mut after = comping.gone_along(&went, |lane, from, until| rows.has(lane, from, until, &gone));
    // What comes from another track or lane is heard where it was heard there.
    if let Some(Choice::Comp(comp)) = comping.choice() {
        for landed in landed.iter().filter(|landed| landed.on_its_lane().is_none()) {
            let Some((now, lane)) = landed
                .now
                .as_ref()
                .filter(|now| now.track == track)
                .and_then(|now| Some((now, now.lane?)))
            else {
                continue;
            };
            let by = now.position - landed.was.position;
            for (from, until) in heard(project, &landed.was) {
                let area = Area::new(from + by, until + by, lane);
                if let Ok(next) = after.apply(&CompingAction::AddCompArea { comp, area }) {
                    after = next;
                }
            }
        }
    }
    after
}

/// Where `item` is heard, of its own length. One that is not in the song
/// (cut, and now pasted) is all heard.
fn heard(project: &ProjectState, item: &Item) -> Vec<(f64, f64)> {
    let all = (item.position, item.end());
    let comping = project.compings.get(Owner::Track(item.track));
    let (Some(lane), Some(comping), Some(_)) = (item.lane, comping, project.items.get(item.id)) else {
        return alloc::vec![all];
    };
    match comping.choice() {
        None => Vec::new(),
        Some(Choice::Lane(playing)) => (playing == lane).then_some(all).into_iter().collect(),
        Some(Choice::Comp(comp)) => comping
            .comp(comp)
            .into_iter()
            .flat_map(|comp| &comp.areas)
            .filter(|area| area.lane == lane)
            .map(|area| (area.start.max(all.0), area.end.min(all.1)))
            .filter(|(from, until)| until > from)
            .collect(),
    }
}

/// A track's items by lane, in time order.
struct Rows<'a>(BTreeMap<LaneId, Vec<&'a Item>>);

impl<'a> Rows<'a> {
    fn of(project: &'a ProjectState, track: TrackId) -> Rows<'a> {
        let mut rows: BTreeMap<LaneId, Vec<&Item>> = BTreeMap::new();
        for item in project.items.on(track) {
            if let Some(lane) = item.lane {
                rows.entry(lane).or_default().push(item);
            }
        }
        for row in rows.values_mut() {
            row.sort_by(|a, b| a.position.total_cmp(&b.position));
        }
        Rows(rows)
    }

    /// The stretches of its lane that go with an item: its own, and the
    /// quiet on both sides as far as the next item, where an area may reach.
    fn went(&self, landed: &Landed) -> Vec<Went> {
        let was = &landed.was;
        let Some(lane) = was.lane else { return Vec::new() };
        let how = match (landed.on_its_lane(), landed.copy) {
            (Some(now), true) => How::Copied(now.position - was.position),
            (Some(now), false) => How::Moved(now.position - was.position),
            (None, true) => return Vec::new(),
            (None, false) => How::Gone,
        };
        let stretch = |from: f64, until: f64, under: bool| Went {
            lane,
            from,
            until,
            how,
            under,
        };
        let mut went = alloc::vec![stretch(was.position, was.end(), false)];
        if !landed.copy {
            let others = || self.0.get(&lane).into_iter().flatten().filter(|item| item.id != was.id);
            let before = others()
                .take_while(|item| item.position <= was.position)
                .map(|item| item.end())
                .fold(f64::NEG_INFINITY, f64::max);
            let after = others()
                .map(|item| item.position)
                .find(|position| *position > was.position)
                .unwrap_or(f64::INFINITY);
            went.push(stretch(before, was.position, true));
            went.push(stretch(was.end(), after, true));
        }
        went.retain(|went| went.until > went.from);
        went
    }

    /// Whether `lane` has something all the way from `from` to `until`,
    /// what is `gone` from it left out.
    fn has(&self, lane: LaneId, from: f64, until: f64, gone: &BTreeSet<ItemId>) -> bool {
        let row = self.0.get(&lane).into_iter().flatten().filter(|item| !gone.contains(&item.id));
        let reached = row.fold(from, |at, item| if item.position <= at + CLOSE { at.max(item.end()) } else { at });
        reached >= until - CLOSE
    }
}
