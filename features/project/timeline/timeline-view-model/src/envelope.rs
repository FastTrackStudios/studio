//! Envelope lanes, by the pointer: a point added where Shift+click lands,
//! a point dragged to a new time and value, as the automation actions they
//! are. A lane's height is 0 at its foot and 1 at its top; values go
//! through the lane's own scale (a volume lane is a fader's).

use automation::{AutomationAction, EnvelopeId};
use curve::Point;
use project::ProjectState;

use crate::{Edit, lane_value, value_at_lane};

/// How close, in pixels, a press must be to a point to take hold of it.
pub const POINT_PX: f64 = 6.0;

/// The point of envelope `id` under the pointer at `seconds` and lane
/// height `lane`, within [`POINT_PX`] across and down (the lane `height`
/// pixels tall), at `pixels_per_second`: the nearest, by its index.
pub fn point_at(project: &ProjectState, id: EnvelopeId, seconds: f64, lane: f64, pixels_per_second: f64, height: f64) -> Option<usize> {
    let envelope = project.automation.get(id)?;
    envelope
        .points
        .iter()
        .enumerate()
        .map(|(index, point)| {
            let dx = (point.at - seconds) * pixels_per_second;
            let dy = (lane_value(&envelope.target, point.value) - lane) * height;
            (index, dx.hypot(dy))
        })
        .filter(|(_, distance)| *distance <= POINT_PX)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(index, _)| index)
}

/// A point added to envelope `id` at `seconds`, at the value lane height `lane` stands for.
pub fn add_point(project: &ProjectState, id: EnvelopeId, seconds: f64, lane: f64) -> Option<Edit> {
    let envelope = project.automation.get(id)?;
    let point = Point::new(seconds.max(0.0), value_at_lane(&envelope.target, lane));
    Some(Edit::Project(AutomationAction::AddPoint { id, point }.into()))
}

/// Point `index` of envelope `id` moved to `seconds` and lane height
/// `lane`, its shape kept. None when it didn't move.
pub fn move_point(project: &ProjectState, id: EnvelopeId, index: usize, seconds: f64, lane: f64) -> Option<Edit> {
    let envelope = project.automation.get(id)?;
    let old = envelope.points.get(index)?;
    let point = Point {
        at: seconds.max(0.0),
        value: value_at_lane(&envelope.target, lane),
        ..*old
    };
    // By its id, so it stays the same point whoever else edits the lane.
    let moved = *envelope.point_ids.get(index)?;
    (point != *old).then(|| {
        Edit::Project(
            AutomationAction::MovePoint {
                id,
                point: moved,
                to: point,
            }
            .into(),
        )
    })
}

/// The envelope button on `track`'s panel: its volume and pan lanes
/// shown (each made where it has none), one step. None when both show.
pub fn show_envelopes(project: &ProjectState, track: track::TrackId) -> Option<Edit> {
    use automation::{Envelope, Target};
    let mut next = project
        .automation
        .envelopes()
        .iter()
        .map(|envelope| envelope.id.0)
        .max()
        .unwrap_or(0);
    let mut actions = Vec::new();
    for target in [Target::Volume(track), Target::Pan(track)] {
        let address: parameters::Address = target.clone().into();
        match project.automation.envelopes().iter().find(|envelope| envelope.target == address) {
            Some(envelope) if envelope.visible => {}
            Some(envelope) => actions.push(project::ProjectAction::Automation(AutomationAction::ShowEnvelope {
                id: envelope.id,
                visible: true,
            })),
            None => {
                next += 1;
                let mut envelope = Envelope::new(EnvelopeId(next), target);
                envelope.visible = true;
                actions.push(project::ProjectAction::Automation(AutomationAction::AddEnvelope { envelope }));
            }
        }
    }
    (!actions.is_empty()).then_some(Edit::Together(actions))
}

/// Ctrl+drag on envelope `id`'s lane from `from` to `to` (each seconds and
/// lane height): a line drawn, a point where it starts and where it ends,
/// one step. None for no line.
pub fn draw_line(project: &ProjectState, id: EnvelopeId, from: (f64, f64), to: (f64, f64)) -> Option<Edit> {
    let envelope = project.automation.get(id)?;
    let ((a, a_lane), (b, b_lane)) = if from.0 <= to.0 { (from, to) } else { (to, from) };
    if b - a <= 0.0 {
        return None;
    }
    let point = |at: f64, lane: f64| {
        project::ProjectAction::Automation(AutomationAction::AddPoint {
            id,
            point: Point::new(at.max(0.0), value_at_lane(&envelope.target, lane)),
        })
    };
    Some(Edit::Together(vec![point(a, a_lane), point(b, b_lane)]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use automation::{Envelope, Target};
    use project::ProjectAction;
    use track::{Track, TrackId};

    fn with_pan() -> ProjectState {
        let song = ProjectState::from_parts([Track::new(TrackId(1), "Keys")], []);
        let mut envelope = Envelope::new(EnvelopeId(7), Target::Pan(TrackId(1)));
        envelope.points = vec![Point::new(1.0, 0.0), Point::new(3.0, 0.5)];
        song.apply(&ProjectAction::Automation(AutomationAction::AddEnvelope { envelope }))
            .expect("an envelope")
    }

    #[test]
    fn the_envelope_button_shows_volume_and_pan_and_a_ctrl_drag_draws_a_line() {
        let song = ProjectState::from_parts([Track::new(TrackId(1), "Keys")], []);
        let Some(Edit::Together(made)) = show_envelopes(&song, TrackId(1)) else {
            panic!("made")
        };
        let shown = song.apply_all(&made).unwrap();
        assert_eq!(shown.automation.envelopes().iter().filter(|envelope| envelope.visible).count(), 2);
        assert_eq!(show_envelopes(&shown, TrackId(1)), None, "both show already");
        let volume = shown.automation.envelopes()[0].id;
        let Some(Edit::Together(drawn)) = draw_line(&shown, volume, (4.0, 0.2), (2.0, 0.8)) else {
            panic!("a line")
        };
        let after = shown.apply_all(&drawn).unwrap();
        let points: Vec<f64> = after.automation.get(volume).unwrap().points.iter().map(|point| point.at).collect();
        assert_eq!(points, [2.0, 4.0], "in time order, whichever way it was drawn");
    }

    #[test]
    fn a_point_near_the_pointer_is_found_and_one_far_is_not() {
        let song = with_pan();
        // Pan's lane: -1 at the foot, 1 at the top; 0 is half way. 100 px a second, a 60 px lane.
        assert_eq!(point_at(&song, EnvelopeId(7), 1.02, 0.5, 100.0, 60.0), Some(0));
        assert_eq!(point_at(&song, EnvelopeId(7), 3.0, 0.75, 100.0, 60.0), Some(1));
        assert_eq!(point_at(&song, EnvelopeId(7), 2.0, 0.5, 100.0, 60.0), None);
    }

    #[test]
    fn a_point_is_added_and_moved_at_the_lanes_scale() {
        let song = with_pan();
        let added = add_point(&song, EnvelopeId(7), 2.0, 1.0).expect("added");
        assert_eq!(
            added,
            Edit::Project(
                AutomationAction::AddPoint {
                    id: EnvelopeId(7),
                    point: Point::new(2.0, 1.0)
                }
                .into()
            ),
            "the top is hard right"
        );
        let moved = move_point(&song, EnvelopeId(7), 1, 4.0, 0.0).expect("moved");
        assert_eq!(
            moved,
            Edit::Project(
                AutomationAction::MovePoint {
                    id: EnvelopeId(7),
                    point: automation::PointId(2),
                    to: Point::new(4.0, -1.0)
                }
                .into()
            )
        );
        assert_eq!(move_point(&song, EnvelopeId(7), 1, 3.0, 0.75), None, "where it was");
    }
}
