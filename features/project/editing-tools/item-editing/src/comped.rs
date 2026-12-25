//! What a comp plays of an item goes along when the item does. Without it a
//! take moved, copied or deleted leaves its area behind: it falls silent,
//! and nothing plays where it was. And a copy is given what the item has of
//! its own outside itself: its takes' comp, its rides.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec,
    vec::Vec,
};

use comping::{Area, Choice, Comping, CompingAction, How, LaneId, Went};
use item::{Item, ItemId};
use project::{
    ItemsOwn, ProjectAction, ProjectState,
    lanes::{LaneAction, Owner},
};
use track::TrackId;

use crate::edited::SHORTEST;

/// An item as it was, and as it is now if it is anywhere.
#[derive(Debug, Clone, PartialEq)]
pub struct Landed {
    pub was: Item,
    pub now: Option<Item>,
    /// It is where it was as well.
    pub copy: bool,
    /// What a copy is given of its own; nothing for an item that has it.
    pub own: ItemsOwn,
}

impl Landed {
    #[must_use]
    pub fn moved(was: &Item, now: &Item) -> Landed {
        Landed {
            was: was.clone(),
            now: Some(now.clone()),
            copy: false,
            own: ItemsOwn::default(),
        }
    }

    /// `now` is another item, a copy of `was`, which has `own`
    /// ([`ProjectState::own_of`]) outside itself.
    #[must_use]
    pub fn copied(project: &ProjectState, was: &Item, now: &Item, own: ItemsOwn) -> Landed {
        Landed {
            copy: true,
            own: own.moved(project.in_beats(), was, now.position),
            ..Landed::moved(was, now)
        }
    }

    #[must_use]
    pub fn gone(was: &Item) -> Landed {
        Landed {
            was: was.clone(),
            now: None,
            copy: false,
            own: ItemsOwn::default(),
        }
    }

    /// Whether it is now on the lane it was on, somewhere else or not.
    fn on_its_lane(&self) -> Option<&Item> {
        self.now
            .as_ref()
            .filter(|now| (now.track, now.lane) == (self.was.track, self.was.lane))
    }

    /// How much later it is on the lane it was on, if it is still on it.
    fn later(&self) -> Option<f64> {
        self.on_its_lane().map(|now| now.position - self.was.position)
    }

    /// Whether it still is where it was copied from: what was cut, or moved
    /// away since, is not.
    fn is_there(&self, project: &ProjectState) -> bool {
        let was = &self.was;
        project.items.get(was.id).is_some_and(|item| {
            (item.track, item.lane) == (was.track, was.lane)
                && item.position <= was.position + SHORTEST
                && item.end() >= was.end() - SHORTEST
        })
    }
}

/// What goes along once the items are where they `landed`: the areas of the
/// comps of the tracks they came from and went to, and what each copy has
/// of its own.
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
    let given: Vec<(ItemId, &ItemsOwn)> = landed
        .iter()
        .filter_map(|landed| Some((landed.now.as_ref()?.id, &landed.own)))
        .collect();
    out.extend(project.giving(&given));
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
    for track in tracks.iter().copied() {
        let owner = Owner::Track(track);
        let was = project.comping(owner);
        let now = on_track(project, track, &was, gone).retimed(|lane, at| to(track, lane, at));
        out.extend(areas_as(owner, &was, &now));
    }
    out
}

/// Those of `tracks` with comps: time put in or taken out goes through every
/// lane of them, or they would play the wrong moments.
pub(crate) fn with_comps<'a>(project: &'a ProjectState, tracks: &'a [TrackId]) -> impl Iterator<Item = TrackId> + 'a {
    tracks.iter().copied().filter(|track| {
        let comping = project.compings.get(Owner::Track(*track));
        comping.is_some_and(|comping| !comping.comps().is_empty())
    })
}

/// The actions that give the comps of `was` the areas they have in `now`.
pub fn areas_as(owner: Owner, was: &Comping, now: &Comping) -> impl Iterator<Item = ProjectAction> {
    was.areas_as(now).into_iter().map(move |action| LaneAction { owner, action }.into())
}

fn on_track(project: &ProjectState, track: TrackId, comping: &Comping, landed: &[Landed]) -> Comping {
    let rows = Rows::of(project, track, landed);
    let here = |landed: &&Landed| landed.was.track == track && landed.is_there(project);
    let went: Vec<Went> = landed.iter().filter(here).flat_map(|landed| rows.went(landed)).collect();
    let mut after = comping.gone_along(&went, |lane| rows.now(lane));
    // What comes from elsewhere is heard where it was heard there.
    if let Some(Choice::Comp(comp)) = comping.choice() {
        let from_elsewhere = |landed: &&Landed| landed.on_its_lane().is_none() || (landed.copy && !landed.is_there(project));
        for landed in landed.iter().filter(from_elsewhere) {
            let Some((now, lane)) = landed
                .now
                .as_ref()
                .filter(|now| now.track == track)
                .and_then(|now| Some((now, now.lane?)))
            else {
                continue;
            };
            let by = now.position - landed.was.position;
            for (from, until) in heard(project, landed) {
                let area = Area::new(from + by, until + by, lane);
                if let Ok(next) = after.apply(&CompingAction::AddCompArea { comp, area }) {
                    after = next;
                }
            }
        }
    }
    after
}

/// Where what `landed` was heard, of its own length: all of it when it is
/// not there any more.
fn heard(project: &ProjectState, landed: &Landed) -> Vec<(f64, f64)> {
    let item = &landed.was;
    let all = (item.position, item.end());
    let comping = project.compings.get(Owner::Track(item.track));
    let (Some(lane), Some(comping), true) = (item.lane, comping, landed.is_there(project)) else {
        return vec![all];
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

/// A stretch of time, seconds.
type Span = (f64, f64);

/// What is on each lane of a track, by time.
#[derive(Default)]
struct Rows {
    /// What stays where it is: of an item that went in part, the rest.
    staying: BTreeMap<LaneId, Vec<Span>>,
    /// That and what landed there.
    now: BTreeMap<LaneId, Vec<Span>>,
    /// What goes, and how much later on its lane; none where it leaves it.
    going: BTreeMap<LaneId, Vec<(Span, Option<f64>)>>,
}

impl Rows {
    fn of(project: &ProjectState, track: TrackId, landed: &[Landed]) -> Rows {
        let mut went: BTreeMap<ItemId, Vec<Span>> = BTreeMap::new();
        for landed in landed.iter().filter(|landed| !landed.copy) {
            went.entry(landed.was.id).or_default().push((landed.was.position, landed.was.end()));
        }
        let mut rows = Rows::default();
        for landed in landed.iter().filter(|landed| !landed.copy && landed.was.track == track) {
            let was = &landed.was;
            if let Some(lane) = was.lane {
                rows.going
                    .entry(lane)
                    .or_default()
                    .push(((was.position, was.end()), landed.later()));
            }
        }
        for item in project.items.on(track) {
            let Some(lane) = item.lane else { continue };
            let mut left = vec![(item.position, item.end())];
            for (from, until) in went.get(&item.id).into_iter().flatten() {
                left = left
                    .into_iter()
                    .flat_map(|(start, end)| [(start, end.min(*from)), (start.max(*until), end)])
                    .filter(|(start, end)| end - start > SHORTEST)
                    .collect();
            }
            rows.staying.entry(lane).or_default().extend(left);
        }
        rows.now = rows.staying.clone();
        for now in landed
            .iter()
            .filter_map(|landed| landed.now.as_ref())
            .filter(|now| now.track == track)
        {
            if let Some(lane) = now.lane {
                rows.now.entry(lane).or_default().push((now.position, now.end()));
            }
        }
        for row in rows.staying.values_mut().chain(rows.now.values_mut()) {
            row.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        rows
    }

    /// Where `lane` has something, once all has landed.
    fn now(&self, lane: LaneId) -> Vec<Span> {
        self.now.get(&lane).cloned().unwrap_or_default()
    }

    /// The stretches of its lane that go with an item: its own, and the
    /// quiet on both sides as far as what stays on the lane or goes
    /// somewhere else, where an area may reach. Where something that stays
    /// overlaps it (a crossfade), the area stays for that as well.
    fn went(&self, landed: &Landed) -> Vec<Went> {
        let was = &landed.was;
        let Some(lane) = was.lane else { return Vec::new() };
        let (how, also) = match (landed.on_its_lane(), landed.copy) {
            (Some(now), true) => (How::Copied(now.position - was.position), None),
            (Some(now), false) => {
                let by = now.position - was.position;
                (How::Moved(by), Some(How::Copied(by)))
            }
            (None, true) => return Vec::new(),
            (None, false) => (How::Gone, None),
        };
        let stretch = |from: f64, until: f64, how: How, under: bool| Went {
            lane,
            from,
            until,
            how,
            under,
        };
        if landed.copy {
            return vec![stretch(was.position, was.end(), how, false)];
        }
        let staying = || self.staying.get(&lane).into_iter().flatten().copied();
        let mut went = Vec::new();
        let mut from = was.position;
        for (start, end) in staying().filter(|(start, end)| *end > was.position && *start < was.end()) {
            went.push(stretch(from, start.max(from), how, false));
            went.extend(also.map(|also| stretch(start.max(from), end.min(was.end()), also, false)));
            from = from.max(end.min(was.end()));
        }
        went.push(stretch(from, was.end(), how, false));
        let later = landed.later();
        let along = |by: Option<f64>| match (by, later) {
            (Some(by), Some(later)) => (by - later).abs() <= SHORTEST,
            (by, later) => by.is_none() && later.is_none(),
        };
        let going = self.going.get(&lane).into_iter().flatten();
        let elsewhere = going.filter(|(_, by)| !along(*by)).map(|(span, _)| *span);
        let (mut before, mut after) = (f64::NEG_INFINITY, f64::INFINITY);
        for (start, end) in staying().chain(elsewhere) {
            if start <= was.position {
                before = before.max(end);
            } else {
                after = after.min(start);
            }
        }
        went.push(stretch(before, was.position, how, true));
        went.push(stretch(was.end(), after, how, true));
        went.retain(|went| went.until > went.from);
        went
    }
}
