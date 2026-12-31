//! The multi-tool's zones on an envelope lane: over the points selected
//! there, else over the curve in the razor area on its track, else in the
//! time selection; each drag one edit of that envelope.

use automation::{AutomationAction, Envelope, EnvelopeId, PointId, Span};
use multi_tool::{Capture, Pt, Selection};
use tool::{Geometry, Mark, Rect};

use crate::Edit;
use crate::envelope::{seconds_of, time_of};
use crate::tools::Scene;

/// Beyond this many points selected one by one, their edit is too slow to
/// follow the hand: the time selection takes any number.
const MOST_POINTS: usize = 1000;

/// What the zones on one envelope take hold of.
#[derive(Debug, Clone, PartialEq)]
enum Over {
    Points(Vec<PointId>),
    Time(Span),
}

fn over(scene: &Scene, envelope: &Envelope, lane: &tool::Anchor) -> Option<Over> {
    let presence = &scene.timeline.presence;
    if !automation::stretch::is_continuous(envelope) {
        return None;
    }
    if let Some(set) = presence.envelope_points.as_ref().filter(|set| set.ids.len() > 1) {
        return (set.envelope == envelope.id && set.ids.len() <= MOST_POINTS).then(|| Over::Points(set.ids.clone()));
    }
    let range = if presence.razor.is_empty() {
        presence.time_selection
    } else {
        let on_track = |area: &&timeline::RazorArea| area.track.0 as f64 == lane.num("track");
        presence.razor.iter().find(on_track).map(|area| area.range)
    }?;
    (range.end > range.start).then_some(Over::Time(Span {
        from: range.start,
        to: range.end,
    }))
}

/// The points selected, in time order.
fn chosen(envelope: &Envelope, ids: &[PointId]) -> Vec<(PointId, curve::Point)> {
    let ids: std::collections::BTreeSet<_> = ids.iter().collect();
    envelope
        .identified()
        .filter(|(id, _)| ids.contains(id))
        .map(|(id, point)| (id, *point))
        .collect()
}

/// The zones' box on `lane`: across what they take hold of.
fn zones(scene: &Scene, envelope: &Envelope, over: &Over, lane: Rect) -> Option<Rect> {
    let (from, to) = match over {
        Over::Time(span) => (span.from, span.to),
        Over::Points(ids) => {
            let points = chosen(envelope, ids);
            let at = |point: &(PointId, curve::Point)| seconds_of(&scene.project, envelope, point.1.at);
            (at(points.first()?), at(points.last()?))
        }
    };
    let px = scene.pixels_per_second;
    Some(Rect {
        x: from * px,
        w: (to - from) * px,
        ..lane
    })
}

/// Every lane's zones where the view shows them.
pub(crate) fn marks(scene: &Scene, geometry: &Geometry) -> Vec<Mark> {
    if !scene.multi_tool {
        return Vec::new();
    }
    geometry
        .of_kind("envelope-lane")
        .filter_map(|lane| {
            let envelope = scene.project.automation.get(EnvelopeId(lane.num("envelope") as u64))?;
            let zones = zones(scene, envelope, &over(scene, envelope, lane)?, lane.rect)?;
            let right = match scene.lanes_px {
                shown if shown > 0.0 => (zones.x + zones.w).min(scene.across + shown),
                _ => zones.x + zones.w,
            };
            let x = zones.x.max(scene.across);
            Some(multi_tool::marks(envelope.id.0, Rect { x, w: right - x, ..zones }))
        })
        .flatten()
        .collect()
}

/// What envelope `id`'s zones hold now, and the box a drag is measured by.
pub(crate) fn selection(scene: &Scene, geometry: &Geometry, id: u64) -> Option<(Selection, Rect)> {
    let envelope = scene.project.automation.get(EnvelopeId(id))?;
    let lane = geometry.get(&format!("envelope:{id}"))?;
    let over = over(scene, envelope, lane)?;
    let points = match &over {
        Over::Points(ids) => chosen(envelope, ids).into_iter().map(|(_, point)| point).collect(),
        Over::Time(span) => automation::stretch::take(envelope, &scene.project.tempo, *span),
    };
    let points = points
        .iter()
        .map(|point| Pt {
            t: seconds_of(&scene.project, envelope, point.at),
            value: crate::lane_value(&envelope.target, point.value),
        })
        .collect();
    let zones = zones(scene, envelope, &over, lane.rect)?;
    Some((
        Selection {
            owner: id,
            values: Capture::new(points, (0.0, 1.0))?,
        },
        zones,
    ))
}

/// The edit that leaves envelope `id`'s points as `shaped`: the points
/// selected keep their ids; a stretch of time is written anew. None where
/// it would run over points outside what was taken hold of.
pub(crate) fn edit(scene: &Scene, geometry: &Geometry, id: u64, shaped: &[Pt]) -> Option<Edit> {
    let song = &scene.project;
    let envelope = song.automation.get(EnvelopeId(id))?;
    let placed = |was: curve::Point, to: &Pt| curve::Point {
        at: time_of(song, envelope, to.t),
        value: crate::value_at_lane(&envelope.target, to.value),
        ..was
    };
    let span = match over(scene, envelope, geometry.get(&format!("envelope:{id}"))?)? {
        Over::Points(ids) => {
            let moves = chosen(envelope, &ids).into_iter().zip(shaped).map(|((point, was), to)| {
                AutomationAction::MovePoint {
                    id: envelope.id,
                    point,
                    to: placed(was, to),
                }
                .into()
            });
            return Some(Edit::Together(moves.collect()));
        }
        Over::Time(span) => span,
    };
    let was = automation::stretch::take(envelope, &song.tempo, span);
    let (first, last) = (*was.first()?, *was.last()?);
    let mut points: Vec<_> = was.into_iter().zip(shaped).map(|(was, to)| placed(was, to)).collect();
    let (low, high) = (points.first()?.at, points.last()?.at);
    let in_the_way = |point: &curve::Point| (low..first.at).contains(&point.at) || last.at < point.at && point.at <= high;
    if envelope.points.iter().any(in_the_way) {
        return None;
    }
    // Drawn in, it leaves nothing of what was there behind.
    if low > first.at {
        points.insert(0, first);
    }
    if high < last.at {
        points.push(last);
    }
    Some(Edit::Project(automation::stretch::lay(envelope, &points)?.into()))
}
