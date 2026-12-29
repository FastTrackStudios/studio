//! What every document holding automation promises (every
//! [`project::Project`]): each automation action does what
//! `automation::Automation::apply` says and is one undo step; a point keeps
//! its id through moves, undo and redo; a track's mode is the track's, goes
//! with it, and is refused for a track that isn't there. Each implementation
//! runs them with `automation_conformance::suite!(<a way to make an empty
//! one>)`, beside `project_conformance::suite!`.

use automation::{
    AutomationAction as A, Convert, Envelope, EnvelopeId, EnvelopeTime, Mode, ModeOwner, Pivot, Placement, PointId, PointSet, Span, Target,
};
use curve::{Point, Shape};
use project::{HistoryAction, Project, ProjectAction, ProjectError, ProjectRefusal, ProjectState};
use tempo_map::{TempoMap, TimeSignature};
use track::{Track, TrackAction, TrackId};

/// Two tracks, a volume envelope on the first with two points, and a pan
/// envelope on the second with none.
fn build<P: Project>(project: &P) {
    project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Vox"),
            }
            .into(),
            TrackAction::AddTrack {
                track: Track::new(TrackId(2), "Bass"),
            }
            .into(),
            A::AddEnvelope {
                envelope: Envelope {
                    points: vec![Point::new(0.0, 1.0), Point::new(4.0, 0.5)],
                    ..Envelope::new(EnvelopeId(1), Target::Volume(TrackId(1)))
                },
            }
            .into(),
            A::AddEnvelope {
                envelope: Envelope::new(EnvelopeId(2), Target::Pan(TrackId(2))),
            }
            .into(),
        ])
        .expect("a valid project builds");
}

fn undo<P: Project>(project: &P) -> Result<(), ProjectError> {
    project.execute(ProjectAction::History(HistoryAction::Undo))
}

fn redo<P: Project>(project: &P) -> Result<(), ProjectError> {
    project.execute(ProjectAction::History(HistoryAction::Redo))
}

/// Every envelope action the envelope gained with point ids and track
/// modes: each lands as the contract's rule says, and one undo takes it
/// back.
pub fn every_envelope_action_lands_and_is_one_undo_step<P: Project>(new: impl Fn() -> P) {
    let project = new();
    build(&project);
    let actions = [
        A::SetTrackMode {
            owner: ModeOwner::Track(TrackId(1)),
            mode: Mode::Latch,
        },
        A::SetTrackMode {
            owner: ModeOwner::Master,
            mode: Mode::Read,
        },
        A::SetEnvelopeBypassed {
            id: EnvelopeId(1),
            bypassed: true,
        },
        A::SetEnvelopePlacement {
            id: EnvelopeId(1),
            placement: Placement::OverMedia,
        },
        A::SetDefaultShape {
            id: EnvelopeId(1),
            shape: Shape::Square,
        },
        A::SetEnvelopeScaling {
            id: EnvelopeId(1),
            scaling: curve::Scaling::Fader,
        },
        A::SetEnvelopeColour {
            id: EnvelopeId(1),
            colour: Some(0x3388ff),
        },
        A::SetEnvelopeOrder {
            id: EnvelopeId(2),
            order: 4,
        },
        A::SetEnvelopeTime {
            id: EnvelopeId(1),
            time: EnvelopeTime::Beats,
            tempo: TempoMap::constant(90.0, TimeSignature::COMMON),
        },
        A::AddPoint {
            id: EnvelopeId(2),
            point: Point::new(1.0, -0.5),
        },
        A::PlacePoint {
            id: EnvelopeId(2),
            point_id: PointId(9),
            point: Point::new(2.0, 0.5),
        },
        A::MovePoint {
            id: EnvelopeId(1),
            point: PointId(1),
            to: Point::new(5.0, 0.25),
        },
        A::DeletePoint {
            id: EnvelopeId(1),
            point: PointId(2),
        },
        A::SetEnvelopeMode {
            id: EnvelopeId(2),
            mode: Mode::Off,
        },
        // The edits (automation 03).
        A::MovePoints {
            set: PointSet {
                envelope: EnvelopeId(2),
                ids: vec![PointId(1)],
            },
            by_time: 0.5,
            by_value: 0.1,
        },
        A::ScalePoints {
            set: PointSet {
                envelope: EnvelopeId(2),
                ids: vec![PointId(1), PointId(9)],
            },
            factor: 0.5,
            pivot: Pivot::Centre,
        },
        A::ShiftSpan {
            id: EnvelopeId(2),
            from: 1.0,
            by: 0.5,
        },
        A::CutSpan {
            id: EnvelopeId(2),
            span: Span { from: 1.2, to: 1.8 },
            close: true,
        },
        A::CopySpan {
            from: EnvelopeId(2),
            span: Span { from: 0.0, to: 3.0 },
            to: Target::Pan(TrackId(1)).address(),
            at: 0.0,
            convert: Convert::Plain,
            new_id: EnvelopeId(3),
        },
        A::ThinPoints {
            id: EnvelopeId(3),
            ids: None,
            span: None,
            tolerance: 0.01,
        },
        A::SmoothSpan {
            id: EnvelopeId(1),
            span: Span { from: 0.0, to: 2.0 },
            reach: 0.3,
        },
        A::ClearEnvelope { id: EnvelopeId(3) },
    ];
    for action in actions {
        let before = project.state();
        let expected = before
            .apply(&action.clone().into())
            .unwrap_or_else(|why| panic!("{action:?} fits: {why}"));
        project
            .execute(action.clone().into())
            .unwrap_or_else(|why| panic!("{action:?}: {why}"));
        assert_eq!(
            project.state().automation,
            expected.automation,
            "{action:?} does what the rule says"
        );
        assert_eq!(undo(&project), Ok(()));
        assert_eq!(project.state().automation, before.automation, "{action:?} is one step");
        assert_eq!(redo(&project), Ok(()));
        assert_eq!(project.state().automation, expected.automation, "{action:?} comes back");
    }
}

/// A point keeps its id through a move past its neighbour, an undo and a
/// redo; a point added after a delete never takes a live point's id.
pub fn a_point_keeps_its_id_through_moves_and_undo<P: Project>(new: impl Fn() -> P) {
    let project = new();
    build(&project);
    let ids = |state: &ProjectState| -> Vec<u64> {
        state
            .automation
            .get(EnvelopeId(1))
            .expect("envelope 1")
            .point_ids
            .iter()
            .map(|id| id.0)
            .collect()
    };
    assert_eq!(ids(&project.state()), [1, 2], "numbered from 1 when added");
    project
        .execute(
            A::MovePoint {
                id: EnvelopeId(1),
                point: PointId(1),
                to: Point::new(6.0, 0.2),
            }
            .into(),
        )
        .expect("a move");
    assert_eq!(ids(&project.state()), [2, 1], "it passed its neighbour and kept its id");
    assert_eq!(undo(&project), Ok(()));
    assert_eq!(ids(&project.state()), [1, 2]);
    assert_eq!(redo(&project), Ok(()));
    assert_eq!(ids(&project.state()), [2, 1]);
    project
        .execute(
            A::AddPoint {
                id: EnvelopeId(1),
                point: Point::new(1.0, 0.9),
            }
            .into(),
        )
        .expect("an add");
    assert_eq!(ids(&project.state()), [3, 2, 1]);
}

/// A copy onto a parameter that has no envelope makes one only where its
/// holder is there; refused (nothing changed) otherwise.
pub fn a_copy_makes_an_envelope_only_where_the_parameter_is<P: Project>(new: impl Fn() -> P) {
    let project = new();
    build(&project);
    let before = project.state();
    let nowhere = Target::Volume(TrackId(9)).address();
    let copy = |to: parameters::Address| A::CopySpan {
        from: EnvelopeId(1),
        span: Span { from: 0.0, to: 4.0 },
        to,
        at: 0.0,
        convert: Convert::Plain,
        new_id: EnvelopeId(5),
    };
    assert_eq!(
        project.execute(copy(nowhere.clone()).into()),
        Err(ProjectError::Project(ProjectRefusal::NoSuchTarget { target: nowhere }))
    );
    assert_eq!(project.state(), before);
    project
        .execute(copy(Target::Volume(TrackId(2)).address()).into())
        .expect("track 2 is there");
    assert_eq!(
        project.state().automation.on(&Target::Volume(TrackId(2)).address()).map(|e| e.id),
        Some(EnvelopeId(5))
    );
}

/// A track's mode is refused for a track that isn't there (nothing
/// changes), and goes when its track is removed.
pub fn a_track_mode_is_the_tracks<P: Project>(new: impl Fn() -> P) {
    let project = new();
    build(&project);
    let before = project.state();
    assert_eq!(
        project.execute(
            A::SetTrackMode {
                owner: ModeOwner::Track(TrackId(9)),
                mode: Mode::Write
            }
            .into()
        ),
        Err(ProjectError::Project(ProjectRefusal::NoTrackForMode { track: TrackId(9) }))
    );
    assert_eq!(project.state(), before, "a refusal changes nothing");
    project
        .execute(
            A::SetTrackMode {
                owner: ModeOwner::Track(TrackId(2)),
                mode: Mode::Touch,
            }
            .into(),
        )
        .expect("track 2 is there");
    let state = project.state();
    assert_eq!(state.automation.mode_of(ModeOwner::Track(TrackId(2))), Mode::Touch);
    assert_eq!(
        state.mode_for(&Target::Pan(TrackId(2)).address()),
        Mode::Touch,
        "its envelopes read it"
    );
    assert_eq!(
        state.mode_for(&Target::Volume(TrackId(1)).address()),
        Mode::TrimRead,
        "another track's don't"
    );
    project
        .execute(TrackAction::RemoveTrack { id: TrackId(2) }.into())
        .expect("a removal");
    assert_eq!(
        project.state().automation.mode_of(ModeOwner::Track(TrackId(2))),
        Mode::TrimRead,
        "gone with its track"
    );
}

/// Every promise above as a `#[test]` of its own, in a module called
/// `conformance`. Give it `Fn() -> impl Project`, empty.
#[macro_export]
macro_rules! suite {
    ($new:expr) => {
        /// The automation's promises (`automation-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn every_envelope_action_lands_and_is_one_undo_step() {
                $crate::every_envelope_action_lands_and_is_one_undo_step($new);
            }

            #[test]
            fn a_point_keeps_its_id_through_moves_and_undo() {
                $crate::a_point_keeps_its_id_through_moves_and_undo($new);
            }

            #[test]
            fn a_copy_makes_an_envelope_only_where_the_parameter_is() {
                $crate::a_copy_makes_an_envelope_only_where_the_parameter_is($new);
            }

            #[test]
            fn a_track_mode_is_the_tracks() {
                $crate::a_track_mode_is_the_tracks($new);
            }
        }
    };
}
