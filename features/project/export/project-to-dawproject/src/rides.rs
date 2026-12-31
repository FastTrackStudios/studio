//! A track's items' volume rides (each item's one volume envelope, what
//! editors' curves come to) as one gain lane of the track.
//!
//! An item's ride is timed from its start; the lane's is the song's. The
//! ride ends with its item: the lane goes back to unity there, unless the
//! next ride begins there. Items whose rides overlap have no one curve: the
//! track gets no lane then, and it is said.

use automation::Target;
use interchange::dawproject::{
    AutomationPoint, AutomationPoints, AutomationTarget, AutomationUnit, ExpressionType, Interpolation, Lane, LaneContent,
};
use item::Item;
use project::ProjectState;

use crate::{Notes, Place, What, lanes};

/// The lane `points` are.
pub(crate) fn lane(id: &str, track: &str, points: Vec<AutomationPoint>) -> Lane {
    Lane {
        id: id.to_owned(),
        track: track.to_owned(),
        time_unit: None,
        content: LaneContent::Automation(AutomationPoints {
            id: id.to_owned(),
            target: AutomationTarget {
                expression: Some(ExpressionType::Gain),
                ..AutomationTarget::default()
            },
            unit: Some(AutomationUnit::Linear),
            points,
        }),
    }
}

/// The rides of `items` (one track's, in order), folded.
pub(crate) fn of(project: &ProjectState, items: &[&Item], place: &Place, notes: &mut Notes) -> Option<Vec<AutomationPoint>> {
    let ridden: Vec<(&Item, Vec<AutomationPoint>)> = items
        .iter()
        .filter_map(|item| {
            let envelope = project.automation.on(&Target::ItemVolume(item.id).address())?;
            let points = lanes::points(project, envelope);
            (project.plays(envelope) && !points.is_empty()).then_some((*item, points))
        })
        .collect();
    if ridden.is_empty() {
        return None;
    }
    const APART: f64 = 1e-9;
    if ridden.windows(2).any(|pair| pair[1].0.position < pair[0].0.end() - APART) {
        notes.add(place, What::OverlappingRides);
        return None;
    }
    let mut lane: Vec<AutomationPoint> = Vec::new();
    for (n, (item, points)) in ridden.iter().enumerate() {
        let held = |time: f64| AutomationPoint {
            time: item.position + time,
            value: value_at(points, time),
            interpolation: interpolation_at(points, time),
        };
        let inside = |point: &&AutomationPoint| point.time > -APART && point.time < item.length - APART;
        let own: Vec<AutomationPoint> = points
            .iter()
            .filter(inside)
            .map(|point| AutomationPoint {
                time: item.position + point.time,
                ..*point
            })
            .collect();
        // From its start, unless nothing before it says otherwise (a lane's
        // first value holds back to the song's start).
        let begins = own.first().is_some_and(|first| first.time <= item.position + APART);
        if !begins && (own.is_empty() || !lane.is_empty() || points[0].time < 0.0) {
            lane.push(held(0.0));
        }
        lane.extend(own);
        // Moving still where the item ends: there just before it does.
        const BEFORE: f64 = 1e-6;
        let goes_on = points.last().is_some_and(|last| last.time >= item.length - APART);
        let moving = lane.last().is_some_and(|last| last.interpolation == Interpolation::Linear);
        if goes_on && moving && item.length > BEFORE {
            lane.push(held(item.length - BEFORE));
        }
        // Up to its end it stays where it is.
        if let Some(last) = lane.last_mut() {
            last.interpolation = Interpolation::Hold;
        }
        let next_begins = ridden.get(n + 1).is_some_and(|(next, _)| next.position <= item.end() + APART);
        if !next_begins {
            lane.push(AutomationPoint {
                time: item.end(),
                value: 1.0,
                interpolation: Interpolation::Hold,
            });
        }
    }
    Some(lane)
}

/// What `points` (one at least, in order) are worth at `time`.
fn value_at(points: &[AutomationPoint], time: f64) -> f64 {
    let after = points.partition_point(|point| point.time <= time);
    let Some(from) = after.checked_sub(1).map(|n| points[n]) else {
        return points[0].value;
    };
    match points.get(after) {
        Some(to) if from.interpolation == Interpolation::Linear => {
            from.value + (to.value - from.value) * (time - from.time) / (to.time - from.time)
        }
        _ => from.value,
    }
}

/// How they go on from `time`: held before the first.
fn interpolation_at(points: &[AutomationPoint], time: f64) -> Interpolation {
    let after = points.partition_point(|point| point.time <= time);
    after.checked_sub(1).map_or(Interpolation::Hold, |n| points[n].interpolation)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lane_is_a_tracks_gain() {
        let made = lane("r", "t", Vec::new());
        let LaneContent::Automation(points) = made.content else {
            panic!("automation");
        };
        assert_eq!(points.target.expression, Some(ExpressionType::Gain));
    }

    #[test]
    fn a_ride_is_read_between_its_points() {
        let point = |time, value, interpolation| AutomationPoint {
            time,
            value,
            interpolation,
        };
        let points = [
            point(1.0, 0.5, Interpolation::Linear),
            point(3.0, 1.0, Interpolation::Hold),
            point(4.0, 0.2, Interpolation::Linear),
        ];
        let at: Vec<f64> = [0.0, 1.0, 2.0, 3.5, 4.0, 9.0].map(|time| value_at(&points, time)).to_vec();
        assert_eq!(at, [0.5, 0.5, 0.75, 1.0, 0.2, 0.2]);
    }
}
