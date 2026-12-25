//! The song's tempo and meter when time is taken out of every track or put
//! in, and the map that comes of it in place without moving an item: the
//! edit has moved them already, by the second.

use alloc::vec::Vec;

use item::{ItemAction, Items};
use project::{ProjectAction, ProjectState};
use tempo_map::{SAME_TIME, TempoAction, TempoMap, TempoPoint, TempoShape};
use time::Seconds;
use timebase::{Timebase, TimebaseAction};

/// Two tempos closer than this are one.
const SAME_TEMPO: f64 = 1e-9;

/// `map` with the stretches `taken` (in order, apart) gone, and closed up.
#[must_use]
pub fn closed(map: &TempoMap, taken: &[(f64, f64)]) -> TempoMap {
    // The last first: each leaves the ones before it where they were.
    let last_first = taken.iter().rev();
    last_first.fold(map.clone(), |map, (start, end)| without(&map, *start, *end))
}

/// `map` without what is from `start` to `end`: what follows goes on at the
/// tempo and in the meter it had there.
fn without(map: &TempoMap, start: f64, end: f64) -> TempoMap {
    let points = map.points();
    let earlier = points.iter().copied().filter(|point| point.at < start - SAME_TIME);
    let before = TempoMap::from_points(map.bpm, map.signature, earlier);
    let later = points.iter().filter(|point| point.at > end + SAME_TIME).map(|point| TempoPoint {
        at: point.at - (end - start),
        ..*point
    });
    let in_force = points.iter().rev().find(|point| point.at <= end + SAME_TIME);
    let own = in_force.filter(|point| point.at >= end - SAME_TIME);
    let signature = map.signature_at(Seconds(end + SAME_TIME));
    let changed = (signature != before.signature_at(Seconds(start))).then_some(signature);
    let goes_on = TempoPoint {
        at: start,
        bpm: own.map_or_else(|| map.tempo_at(Seconds(end)), |point| point.bpm),
        // A meter given there starts a bar, the same one or not.
        signature: own.and_then(|point| point.signature).or(changed),
        shape: in_force.map_or(TempoShape::Hold, |point| point.shape),
        tension: in_force.map_or(0.0, |point| point.tension),
    };
    let holds = |point: Option<&TempoPoint>| point.is_none_or(|point| point.shape == TempoShape::Hold);
    let already = holds(before.points().last())
        && holds(in_force)
        && (goes_on.bpm - before.tempo_at(Seconds(start))).abs() < SAME_TEMPO
        && goes_on.signature.is_none();
    let goes_on = (!already).then_some(goes_on);
    let points = before.points().iter().copied().chain(goes_on).chain(later);
    TempoMap::from_points(map.bpm, map.signature, points)
}

/// `map` with `seconds` put in at `at`, at the tempo it had reached there.
#[must_use]
pub fn opened(map: &TempoMap, at: f64, seconds: f64) -> TempoMap {
    let at = at.max(0.0);
    let points = map.points();
    let here = points.iter().find(|point| (point.at - at).abs() < SAME_TIME).copied();
    let earlier: Vec<TempoPoint> = points.iter().copied().filter(|point| point.at < at - SAME_TIME).collect();
    let later = points.iter().filter(|point| point.at >= at - SAME_TIME).map(|point| TempoPoint {
        at: point.at + seconds,
        ..*point
    });
    let ramp = earlier.last().copied().filter(|point| point.shape != TempoShape::Hold);
    let ramp = ramp.filter(|point| points.last().is_some_and(|last| last.at > point.at));
    let room = TempoPoint::new(at, here.map_or_else(|| map.tempo_at(Seconds(at)), |point| point.bpm));
    let (room, goes_on) = match (here, ramp) {
        // The song still opens as it did, the room with it.
        (Some(opening), _) if at < SAME_TIME => {
            let signature = opening.signature;
            (Some(TempoPoint { signature, ..room }), None)
        }
        // A change on its way waits in the room, and then goes on.
        (Some(_), Some(_)) => (Some(room), None),
        (None, Some(ramp)) => {
            let goes_on = TempoPoint {
                at: at + seconds,
                shape: ramp.shape,
                tension: ramp.tension,
                ..room
            };
            (Some(room), Some(goes_on))
        }
        (_, None) => (None, None),
    };
    let points = earlier.into_iter().chain(room).chain(goes_on).chain(later);
    TempoMap::from_points(map.bpm, map.signature, points)
}

/// The actions that make `map` the song's, every one of `items` (as the
/// edit leaves them) staying where it is: what is on beats is on time
/// meanwhile, and is then given its place in the new map.
#[must_use]
pub fn replaced(project: &ProjectState, items: &Items, map: &TempoMap) -> Vec<ProjectAction> {
    if *map == project.tempo {
        return Vec::new();
    }
    let (mut before, mut after): (Vec<ProjectAction>, Vec<ProjectAction>) = (Vec::new(), Vec::new());
    let timebase = project.timebases.project;
    if timebase.follows_beats() {
        let on_time = Timebase::Time;
        before.push(TimebaseAction::SetProjectTimebase { timebase: on_time }.into());
        after.push(TimebaseAction::SetProjectTimebase { timebase }.into());
    }
    for (track, timebase) in project.timebases.tracks().filter(|(_, timebase)| timebase.follows_beats()) {
        let set = |timebase: Timebase| {
            let timebase = Some(timebase);
            ProjectAction::from(TimebaseAction::SetTrackTimebase { track, timebase })
        };
        before.push(set(Timebase::Time));
        after.push(set(timebase));
    }
    let own = items.all().iter().filter(|item| item.timebase.is_some_and(Timebase::follows_beats));
    for item in own {
        let id = item.id;
        let lock = |locked| ProjectAction::from(ItemAction::SetItemLock { id, locked });
        let set = |timebase| ProjectAction::from(ItemAction::SetItemTimebase { id, timebase });
        before.extend(item.locked.then(|| lock(false)));
        before.push(set(Some(Timebase::Time)));
        after.push(set(item.timebase));
        after.extend(item.locked.then(|| lock(true)));
    }
    let map = TempoAction::ReplaceTempoMap {
        bpm: map.bpm,
        signature: map.signature,
        points: map.points().to_vec(),
    };
    before.push(map.into());
    before.extend(after);
    before
}
