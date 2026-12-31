//! A track's take lanes: their stars, which of them show, and which mics a
//! change of take leaves as they were.

use comping::{Comping, CompingAction, LaneId};
use item::{Item, ItemAction, Rating};
use project::{
    ProjectAction, ProjectState,
    lanes::{LaneAction, Owner, matching_lane},
};
use timeline::{Range, Timeline, View};
use track::TrackId;

use crate::{Edit, folds};

/// Whose take `lane` of `track`'s row is: its own, or for a shut folder the
/// fullest stack's inside it (another mic's of the same place, where that
/// one has nothing on it).
fn shown_lane(project: &ProjectState, view: &View, track: TrackId, lane: LaneId) -> (TrackId, LaneId) {
    if !view.folded.contains(&track) {
        return (track, lane);
    }
    let source = folds::stack_track(project, track);
    let has_one = |(mic, lane): &(TrackId, LaneId)| recorded(project, *mic, *lane, None).next().is_some();
    if has_one(&(source, lane)) {
        return (source, lane);
    }
    let own = project.comping(Owner::Track(source));
    let mics = folds::children(project, track).filter_map(|mic| Some((mic, in_place(&own, lane, &project.comping(Owner::Track(mic)))?)));
    mics.into_iter().find(has_one).unwrap_or((source, lane))
}

/// The lane of `theirs` in the place `lane` has in `own`: imported stacks in
/// a folder share their places, whatever their names.
fn in_place(own: &Comping, lane: LaneId, theirs: &Comping) -> Option<LaneId> {
    let pass = comping::matching_pass(own, own.lane_index(lane)?, theirs)?;
    theirs.lanes().get(pass).map(|lane| lane.id)
}

fn recorded(project: &ProjectState, track: TrackId, lane: LaneId, within: Option<Range>) -> impl Iterator<Item = &Item> {
    let on_it = project.items.on(track).filter(move |item| item.lane == Some(lane));
    on_it.filter(move |item| within.is_none_or(|range| item.position < range.end && item.end() > range.start))
}

/// The rating of a lane's takes (`within` a stretch of them): the best of
/// them. Turned down only when all that are rated are.
#[must_use]
pub fn rating(project: &ProjectState, view: &View, track: TrackId, lane: LaneId, within: Option<Range>) -> Option<Rating> {
    let (track, lane) = shown_lane(project, view, track, lane);
    let rated = recorded(project, track, lane, within).filter_map(crate::rating_of);
    rated.max_by_key(|rating| match rating {
        Rating::Down => 0,
        Rating::Up(stars) => *stars,
    })
}

/// Those of `lanes` that show: with the view asked for takes from so many
/// stars, the lanes with one of them. What plays is as it was.
pub fn that_show(project: &ProjectState, view: &View, track: TrackId, lanes: &mut Vec<LaneId>) {
    if view.takes_from > 0 {
        let enough = |rating| matches!(rating, Some(Rating::Up(stars)) if stars >= view.takes_from);
        lanes.retain(|lane| enough(rating(project, view, track, *lane, None)));
    }
}

/// The mics a take of `track` is on too: those inside a shut folder, or the
/// ones its comping is followed on.
fn mics(project: &ProjectState, view: &View, track: TrackId) -> Vec<TrackId> {
    if view.folded.contains(&track) {
        folds::children(project, track).collect()
    } else if view.independent {
        vec![track]
    } else {
        [track].into_iter().chain(project.comped_with(track)).collect()
    }
}

/// Where `mic` has the take `from` has on `lane` over `span`.
pub(crate) fn same_take(
    project: &ProjectState,
    view: &View,
    (from, lane): (TrackId, LaneId),
    mic: TrackId,
    span: (f64, f64),
) -> Vec<(f64, f64, LaneId)> {
    if mic == from {
        return vec![(span.0, span.1, lane)];
    }
    let (own, theirs) = (project.comping(Owner::Track(from)), project.comping(Owner::Track(mic)));
    let named = if view.folded.iter().any(|folder| project.tracks.is_within(mic, *folder)) {
        in_place(&own, lane, &theirs)
    } else {
        let name = own.lane(lane).map(|lane| lane.name.as_str()).unwrap_or_default();
        matching_lane(&theirs, lane, name)
    };
    project.pass_on((from, lane), mic, span, named)
}

/// `lane` of `track`'s row rated `stars` (none at 0), over the time
/// selection or all along, on every mic the takes are on. A take is rated
/// whole: one the selection's edge crosses is rated with those in it.
#[must_use]
pub fn rate(project: &ProjectState, timeline: &Timeline, track: TrackId, lane: LaneId, stars: u8) -> Option<Edit> {
    let within = timeline.presence.time_selection;
    let rating = (stars > 0).then(|| Rating::Up(stars.min(5)));
    let (from, lane) = shown_lane(project, &timeline.view, track, lane);
    let (start, end) = recorded(project, from, lane, within).fold((f64::INFINITY, f64::NEG_INFINITY), |(start, end), item| {
        (start.min(item.position), end.max(item.end()))
    });
    let span = within.map_or((start, end), |range| (range.start.max(start), range.end.min(end)));
    if span.0 >= span.1 {
        return None;
    }
    let mut actions: Vec<ProjectAction> = Vec::new();
    for mic in mics(project, &timeline.view, track) {
        let mut rated = std::collections::BTreeSet::new();
        for (start, end, lane) in same_take(project, &timeline.view, (from, lane), mic, span) {
            for item in recorded(project, mic, lane, Some(Range { start, end })) {
                if crate::rating_of(item) != rating && rated.insert(item.id) {
                    actions.push(ItemAction::RateTake { id: item.id, lane, rating }.into());
                }
            }
        }
    }
    (!actions.is_empty()).then_some(Edit::Together(actions))
}

/// The mics `edit` leaves as they were, having nothing of the take it puts
/// on the others, in words. None when all of them follow.
#[must_use]
pub fn left_out(project: &ProjectState, timeline: &Timeline, edit: &Edit) -> Option<String> {
    if timeline.view.independent {
        return None;
    }
    let one;
    let actions = match edit {
        Edit::Project(action) => {
            one = [action.clone()];
            &one[..]
        }
        Edit::Together(actions) => &actions[..],
        _ => return None,
    };
    let lanes = actions.iter().filter_map(|action| match action {
        ProjectAction::Lanes(LaneAction {
            owner: Owner::Track(track),
            action,
        }) => Some((*track, action)),
        _ => None,
    });
    // The gesture's own track is first; what follows it comes after.
    let (first, _) = lanes.clone().next()?;
    let comping = project.comping(Owner::Track(first));
    let taken: Vec<(LaneId, (f64, f64))> = lanes
        .clone()
        .filter(|(track, _)| *track == first)
        .filter_map(|(_, action)| match *action {
            CompingAction::AddCompArea { area, .. } => Some((area.lane, (area.start, area.end))),
            CompingAction::SetCompAreaLane { comp, index, lane } => {
                let area = comping.comp(comp)?.areas.get(index as usize)?;
                Some((lane, (area.start, area.end)))
            }
            _ => None,
        })
        .collect();
    if taken.is_empty() {
        return None;
    }
    // A shut folder's own gesture; a kit's reaches past a folder in it.
    let shut = timeline.view.folded.iter().copied();
    let folder = shut
        .filter(|folder| lanes.clone().all(|(track, _)| project.tracks.is_within(track, *folder)))
        .next();
    let all = match folder {
        // A mic with one lane plays along with every take.
        Some(folder) => folds::children(project, folder)
            .filter(|mic| project.comping(Owner::Track(*mic)).lanes().len() > 1)
            .collect(),
        None => mics(project, &timeline.view, first),
    };
    let followed = |mic: &TrackId| {
        taken.iter().all(|(lane, span)| {
            let there = same_take(project, &timeline.view, (first, *lane), *mic, *span);
            let covered: f64 = there.iter().map(|(start, end, _)| end - start).sum();
            covered > (span.1 - span.0) / 2.0
        })
    };
    let missing: Vec<&str> = all
        .iter()
        .filter(|mic| !followed(mic))
        .filter_map(|mic| project.tracks.get(*mic).map(|track| track.name.as_str()))
        .collect();
    (!missing.is_empty()).then(|| format!("Missing on {}: kept as it was", missing.join(", ")))
}

#[cfg(test)]
mod tests;
