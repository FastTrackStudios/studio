//! What a comp plays of an item goes along when the item does. Without it a
//! take moved, copied or deleted leaves its area behind: it falls silent,
//! and nothing plays where it was.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec,
    vec::Vec,
};

use comping::{Area, Choice, Comping, CompingAction, How, LaneId, Went};
use item::{Item, ItemId};
use project::{
    ProjectAction, ProjectState,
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

/// Carry the comp choices and track automation under an item edit.
#[must_use]
pub fn go_along(project: &ProjectState, landed: &[Landed]) -> Vec<ProjectAction> {
    let mut out = comps_along(project, landed);
    // Shared fades and layered items move the same span only once.
    if !project.automation.leave_points && !project.automation.envelopes().is_empty() {
        let mut moves: Vec<_> = landed
            .iter()
            .filter(|l| l.is_there(project))
            .filter_map(|l| {
                let now = l.now.as_ref()?;
                Some(automation::follow::ItemMove {
                    from_track: l.was.track.0,
                    to_track: now.track.0,
                    span: automation::Span {
                        from: l.was.position,
                        to: l.was.end(),
                    },
                    by: now.position - l.was.position,
                    copy: l.copy,
                })
            })
            .collect();
        unite(&mut moves);
        out.extend(project.track_rides(&moves).into_iter().map(ProjectAction::from));
    }
    out
}

/// A plain move, including a linked group, has no arrangement plan.
/// Trims, time edits, placements and plans with explicit curve edits
/// already decide what to carry and must never be expanded a second time.
pub fn carry_plain_moves(project: &ProjectState, actions: &mut Vec<ProjectAction>) {
    use item::ItemAction::MoveItem;
    if project.automation.leave_points
        || project.automation.envelopes().is_empty()
        || !actions.iter().all(|a| matches!(a, ProjectAction::Item(MoveItem { .. })))
    {
        return;
    }
    // A batch can reposition the same item more than once. Plan from its
    // original span to its final location only.
    let mut latest = BTreeMap::new();
    for action in actions.iter() {
        if let ProjectAction::Item(MoveItem { id, track, position }) = action {
            latest.insert(*id, (*track, *position));
        }
    }
    let mut moves: Vec<_> = latest
        .into_iter()
        .filter_map(|(id, (track, position))| {
            let was = project.items.get(id)?;
            Some(automation::follow::ItemMove {
                from_track: was.track.0,
                to_track: track.0,
                by: position - was.position,
                span: automation::Span {
                    from: was.position,
                    to: was.end(),
                },
                copy: false,
            })
        })
        .collect();
    unite(&mut moves);
    actions.extend(project.track_rides(&moves).into_iter().map(ProjectAction::from));
}

fn unite(moves: &mut Vec<automation::follow::ItemMove>) {
    let key = |m: &automation::follow::ItemMove| (m.from_track, m.to_track, m.copy);
    moves.sort_by(|a, b| key(a).cmp(&key(b)).then(a.by.total_cmp(&b.by)));
    for group in moves.chunk_by_mut(|a, b| key(a) == key(b) && (a.by - b.by).abs() < 1e-9) {
        group.sort_by(|a, b| a.span.from.total_cmp(&b.span.from));
    }
    moves.dedup_by(|next, prev| {
        if key(next) == key(prev) && (next.by - prev.by).abs() < 1e-9 && next.span.from <= prev.span.to {
            prev.span.to = prev.span.to.max(next.span.to);
            true
        } else {
            false
        }
    });
}

/// The comps of the tracks `landed` came from and went to, their areas gone
/// along: as they are once the items are where they landed.
#[must_use]
pub fn comps_along(project: &ProjectState, landed: &[Landed]) -> Vec<ProjectAction> {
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
    /// Old spans that move together. The quiet carried with one ends
    /// where the next begins, even when both have left the lane.
    moving: BTreeMap<LaneId, Vec<Span>>,
    /// What stayed and what landed there.
    now: BTreeMap<LaneId, Vec<Span>>,
}

impl Rows {
    fn of(project: &ProjectState, track: TrackId, landed: &[Landed]) -> Rows {
        let mut rows = Rows::default();
        let mut went: BTreeMap<ItemId, Vec<Span>> = BTreeMap::new();
        for landed in landed.iter().filter(|landed| !landed.copy) {
            if landed.was.track == track
                && let Some(lane) = landed.was.lane
            {
                rows.moving.entry(lane).or_default().push((landed.was.position, landed.was.end()));
            }
            went.entry(landed.was.id).or_default().push((landed.was.position, landed.was.end()));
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
    /// quiet on both sides as far as what stays on the lane, where an area
    /// may reach. Where something that stays overlaps it (a crossfade), the
    /// area stays for that as well.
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
        let moving = || self.moving.get(&lane).into_iter().flatten().copied();
        let before = staying()
            .take_while(|(start, _)| *start <= was.position)
            .map(|(_, end)| end)
            .chain(moving().map(|(_, end)| end).filter(|end| *end <= was.position))
            .fold(f64::NEG_INFINITY, f64::max);
        let after = staying()
            .map(|(start, _)| start)
            .filter(|start| *start > was.position)
            .chain(moving().map(|(start, _)| start).filter(|start| *start >= was.end()))
            .fold(f64::INFINITY, f64::min);
        went.push(stretch(before, was.position, how, true));
        went.push(stretch(was.end(), after, how, true));
        went.retain(|went| went.until > went.from);
        went
    }
}

#[test]
fn plain_moves_union_overlaps_and_carry_each_ride_once() {
    use automation::{Automation, Envelope, EnvelopeId, Target};
    use item::{ItemAction, ItemId};
    let track = TrackId(1);
    let mut song = ProjectState::from_parts(
        [track::Track::new(track, "Guitar")],
        [
            Item::new(ItemId(1), track, "audio", 1., 3.),
            Item::new(ItemId(2), track, "audio", 3., 2.),
        ],
    );
    let mut ride = Envelope::new(EnvelopeId(1), Target::Volume(track));
    ride.points = vec![curve::Point::new(0., 1.), curve::Point::new(3.5, 0.25), curve::Point::new(5., 1.)];
    song.automation = Automation::from_envelopes([ride]);
    let place = |id, position| {
        ProjectAction::Item(ItemAction::MoveItem {
            id: ItemId(id),
            track,
            position,
        })
    };
    let mut moves = vec![place(1, 6.), place(1, 9.), place(2, 11.)];
    carry_plain_moves(&song, &mut moves);
    assert_eq!(moves.len(), 5, "one cut and one paste");
    carry_plain_moves(&song, &mut moves);
    assert_eq!(moves.len(), 5);
    let after = song.apply_all(&moves).unwrap();
    let lane = after.automation.get(EnvelopeId(1)).unwrap();
    assert_eq!(lane.value_at(11.5), Some(0.25));
    assert_ne!(lane.value_at(3.5), Some(0.25));
}
