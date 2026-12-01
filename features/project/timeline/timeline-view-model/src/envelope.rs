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
    let point = Point { at: seconds.max(0.0), value: value_at_lane(&envelope.target, lane), ..*old };
    (point != *old).then(|| Edit::Project(AutomationAction::SetPoint { id, index: index as u32, point }.into()))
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
        song.apply(&ProjectAction::Automation(AutomationAction::AddEnvelope { envelope })).expect("an envelope")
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
        assert_eq!(added, Edit::Project(AutomationAction::AddPoint { id: EnvelopeId(7), point: Point::new(2.0, 1.0) }.into()), "the top is hard right");
        let moved = move_point(&song, EnvelopeId(7), 1, 4.0, 0.0).expect("moved");
        assert_eq!(moved, Edit::Project(AutomationAction::SetPoint { id: EnvelopeId(7), index: 1, point: Point::new(4.0, -1.0) }.into()));
        assert_eq!(move_point(&song, EnvelopeId(7), 1, 3.0, 0.75), None, "where it was");
    }
}
