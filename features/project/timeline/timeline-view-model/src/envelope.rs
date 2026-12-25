//! Envelope lanes, by the pointer: a point added where Shift+click lands,
//! a point dragged to a new time and value, as the automation actions they
//! are. A lane's height is 0 at its foot and 1 at its top; values go
//! through the lane's own scale (a volume lane is a fader's).

use automation::{AutomationAction, Envelope, EnvelopeId, EnvelopeTime};
use curve::Point;
use project::ProjectState;
use time::{Beats, Seconds};

use crate::{Edit, lane_value, value_at_lane};

/// How close, in pixels, a press must be to a point to take hold of it.
pub const POINT_PX: f64 = 6.0;

/// When `at`, as `envelope` counts, is on the song's time line, in seconds.
pub(crate) fn shown_at(project: &ProjectState, envelope: &Envelope, at: f64) -> f64 {
    match envelope.time {
        EnvelopeTime::Seconds => at,
        EnvelopeTime::Beats => project.tempo.seconds_at(Beats(at)).0,
    }
}

/// `seconds` on the song's time line as `envelope` counts it.
fn counted(project: &ProjectState, envelope: &Envelope, seconds: f64) -> f64 {
    match envelope.time {
        EnvelopeTime::Seconds => seconds,
        EnvelopeTime::Beats => project.tempo.beats_at(Seconds(seconds)).0,
    }
}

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
            let dx = (shown_at(project, envelope, point.at) - seconds) * pixels_per_second;
            let dy = (lane_value(&envelope.target, point.value) - lane) * height;
            (index, dx.hypot(dy))
        })
        .filter(|(_, distance)| *distance <= POINT_PX)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(index, _)| index)
}

/// Whether the pointer is on envelope `id`'s curve: within [`POINT_PX`] of
/// it up or down, the lane `height` pixels tall.
pub fn on_curve(project: &ProjectState, id: EnvelopeId, seconds: f64, lane: f64, height: f64) -> bool {
    let Some(envelope) = project.automation.get(id) else { return false };
    let points = envelope.points_in_seconds(&project.tempo);
    let value = curve::value_at(&points, seconds).unwrap_or_else(|| automation::neutral(&envelope.target));
    (lane_value(&envelope.target, value) - lane).abs() * height <= POINT_PX
}

/// Point `index` of envelope `id` back at its parameter's default, at its
/// own time. None when it's there.
pub fn reset_point(project: &ProjectState, id: EnvelopeId, index: usize) -> Option<Edit> {
    let envelope = project.automation.get(id)?;
    let (old, point) = (envelope.points.get(index)?, *envelope.point_ids.get(index)?);
    let to = Point {
        value: automation::neutral(&envelope.target),
        ..*old
    };
    (to != *old).then(|| Edit::Project(AutomationAction::MovePoint { id, point, to }.into()))
}

/// Point `index` of envelope `id` deleted.
pub fn delete_point(project: &ProjectState, id: EnvelopeId, index: usize) -> Option<Edit> {
    let point = *project.automation.get(id)?.point_ids.get(index)?;
    Some(Edit::Project(AutomationAction::DeletePoint { id, point }.into()))
}

/// A lane as the drag under way would leave it: drawn, not written.
#[derive(Debug, Clone, PartialEq)]
pub struct Draft {
    pub envelope: Envelope,
    /// The value under the hand, as the lane says it (`-6.0 dB`).
    pub readout: String,
}

/// Envelope `id` with `edit` done to it, the hand at lane height `lane`.
pub fn draft(project: &ProjectState, id: EnvelopeId, edit: &Edit, lane: f64) -> Option<Draft> {
    let actions = match edit {
        Edit::Project(action) => std::slice::from_ref(action),
        Edit::Together(actions) => actions.as_slice(),
        _ => return None,
    };
    let mut automation = project.automation.clone();
    for action in actions {
        let project::ProjectAction::Automation(action) = action else {
            return None;
        };
        automation = automation.apply(action).ok()?;
    }
    let envelope = automation.get(id)?.clone();
    let readout = said(&envelope.target, value_at_lane(&envelope.target, lane));
    Some(Draft { envelope, readout })
}

/// `value` of the parameter at `address`, as its lane says it: a volume in
/// dB, a pan by its side, a mute's state, anything else by its share.
fn said(address: &parameters::Address, value: f64) -> String {
    use automation::Target;
    match Target::from_address(address) {
        Some(
            Target::Volume(_)
            | Target::VolumePreFx(_)
            | Target::SendVolume(_)
            | Target::ItemVolume(_)
            | Target::TakeVolume { .. }
            | Target::MasterVolume,
        ) => {
            format!("{} dB", mixer_view_model::db_label(value))
        }
        Some(Target::Pan(_)) => match (value * 100.0).round() {
            0.0 => "C".to_owned(),
            side if side < 0.0 => format!("{:.0} L", -side),
            side => format!("{side:.0} R"),
        },
        _ => format!("{:.0} %", lane_value(address, value) * 100.0),
    }
}

/// A point added to envelope `id` at `seconds`, at the value lane height `lane` stands for.
pub fn add_point(project: &ProjectState, id: EnvelopeId, seconds: f64, lane: f64) -> Option<Edit> {
    let envelope = project.automation.get(id)?;
    let point = Point::new(counted(project, envelope, seconds.max(0.0)), value_at_lane(&envelope.target, lane));
    Some(Edit::Project(AutomationAction::AddPoint { id, point }.into()))
}

/// Point `index` of envelope `id` moved to `seconds` and lane height
/// `lane`, its shape kept. None when it didn't move.
pub fn move_point(project: &ProjectState, id: EnvelopeId, index: usize, seconds: f64, lane: f64) -> Option<Edit> {
    let envelope = project.automation.get(id)?;
    let old = envelope.points.get(index)?;
    let point = Point {
        at: counted(project, envelope, seconds.max(0.0)),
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
/// shown (each made where it has none, armed, so a ride is written), one step; both showing, every lane
/// of the track's put away.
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
                (envelope.visible, envelope.armed) = (true, true);
                actions.push(project::ProjectAction::Automation(AutomationAction::AddEnvelope { envelope }));
            }
        }
    }
    if actions.is_empty() {
        let shown = project
            .automation
            .envelopes()
            .iter()
            .filter(|envelope| envelope.visible && automation::track_of(&envelope.target) == Some(track));
        actions.extend(shown.map(|envelope| {
            project::ProjectAction::Automation(AutomationAction::ShowEnvelope {
                id: envelope.id,
                visible: false,
            })
        }));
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
            point: Point::new(counted(project, envelope, at.max(0.0)), value_at_lane(&envelope.target, lane)),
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
        let ready = shown
            .automation
            .envelopes()
            .iter()
            .filter(|envelope| envelope.visible && envelope.armed);
        assert_eq!(ready.count(), 2, "shown, and a ride is written in them");
        let Some(Edit::Together(hidden)) = show_envelopes(&shown, TrackId(1)) else {
            panic!("both show already: put away")
        };
        assert!(
            shown
                .apply_all(&hidden)
                .unwrap()
                .automation
                .envelopes()
                .iter()
                .all(|envelope| !envelope.visible)
        );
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
    fn a_draft_is_the_lane_as_the_drag_would_leave_it() {
        let song = with_pan();
        assert!(on_curve(&song, EnvelopeId(7), 2.0, 0.625, 60.0), "half way between the points");
        assert!(!on_curve(&song, EnvelopeId(7), 2.0, 0.2, 60.0));
        let moved = move_point(&song, EnvelopeId(7), 1, 4.0, 0.25).expect("moved");
        let draft = draft(&song, EnvelopeId(7), &moved, 0.25).expect("a draft");
        assert_eq!(draft.readout, "50 L");
        assert_eq!(draft.envelope.points[1].at, 4.0);
        assert_eq!(song.automation.get(EnvelopeId(7)).unwrap().points[1].at, 3.0, "nothing written");
        let gone = delete_point(&song, EnvelopeId(7), 0).expect("deleted");
        assert_eq!(super::draft(&song, EnvelopeId(7), &gone, 0.5).unwrap().envelope.points.len(), 1);
    }

    #[test]
    fn a_lane_counted_in_beats_is_drawn_and_edited_where_it_plays() {
        let mut song = with_pan();
        let beats = AutomationAction::SetEnvelopeTime {
            id: EnvelopeId(7),
            time: EnvelopeTime::Beats,
            tempo: song.tempo.clone(),
        };
        let played = |song: &ProjectState| -> Vec<f64> {
            let points = song.automation.get(EnvelopeId(7)).unwrap().points_in_seconds(&song.tempo);
            points.iter().map(|point| point.at).collect()
        };
        song.automation = song.automation.apply(&beats).unwrap();
        assert_ne!(song.automation.get(EnvelopeId(7)).unwrap().points[1].at, 3.0, "counted in beats");
        assert_eq!(point_at(&song, EnvelopeId(7), 3.0, 0.75, 100.0, 50.0), Some(1));
        let drawn = crate::envelope_preview(&song, song.automation.get(EnvelopeId(7)).unwrap());
        assert_eq!(drawn.points[1].0, 3.0);
        for edit in [
            add_point(&song, EnvelopeId(7), 4.0, 0.5),
            move_point(&song, EnvelopeId(7), 1, 4.0, 0.5),
            draw_line(&song, EnvelopeId(7), (3.5, 0.5), (4.0, 0.5)),
        ] {
            let actions = match edit.unwrap() {
                Edit::Project(action) => vec![action],
                Edit::Together(actions) => actions,
                other => panic!("{other:?}"),
            };
            let last = *played(&song.apply_all(&actions).unwrap()).last().unwrap();
            assert!((last - 4.0).abs() < 1e-9, "{last}");
        }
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
