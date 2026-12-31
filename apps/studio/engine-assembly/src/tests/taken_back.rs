//! Undo in the middle of an automation ride: what was being written isn't,
//! the control goes back to its envelope, and the history is left for the
//! next Undo.

use automation::{AutomationAction, Envelope, EnvelopeId, Mode, Target};
use automation_writing::{Touch, WritingAction};
use curve::Point;
use mixer::MixerAction;
use project::{HistoryAction, Project as _, ProjectAction};
use track::{Track, TrackAction, TrackId};
use transport::{Transport as _, TransportAction};

use super::studio_parts;
use crate::{Config, Engine, Output};

const RIDER: session::Author = session::Author {
    person: session::PersonId(1),
    device: session::DeviceId(1),
};
const OTHER: session::Author = session::Author {
    person: session::PersonId(2),
    device: session::DeviceId(2),
};

fn run(engine: &Engine, by: session::Author, action: impl Into<actions::Action>) -> Option<serde_json::Value> {
    engine.run(actions::Request { by, action: action.into() }).expect("runs")
}

fn begin(engine: &Engine, by: session::Author, track: u64) -> Touch {
    let address = Target::Volume(TrackId(track)).address();
    let begun = run(
        engine,
        by,
        actions::Action::AutomationWriting(WritingAction::BeginTouch { address, at: Some(0.2) }),
    );
    serde_json::from_value(begun.expect("a touch")).expect("a touch")
}

fn value(engine: &Engine, by: session::Author, touch: Touch, value: f64, at: f64) {
    let at = Some(at);
    run(
        engine,
        by,
        actions::Action::AutomationWriting(WritingAction::TouchValue { touch, value, at }),
    );
}

fn end(engine: &Engine, by: session::Author, touch: Touch, at: f64) {
    let at = Some(at);
    run(
        engine,
        by,
        actions::Action::AutomationWriting(WritingAction::EndTouch { touch, at }),
    );
}

#[test]
fn undo_in_the_middle_of_a_ride_takes_back_the_ride_and_then_the_history() {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 256,
        ..Config::default()
    })
    .expect("offline opens");
    let mut song: Vec<ProjectAction> = Vec::new();
    for id in [1, 2] {
        let track = Track::new(TrackId(id), format!("Track {id}"));
        song.push(TrackAction::AddTrack { track }.into());
        let owner = automation::ModeOwner::Track(TrackId(id));
        song.push(AutomationAction::SetTrackMode { owner, mode: Mode::Touch }.into());
    }
    // Track 1 has an envelope; track 2's first ride would make its own.
    let envelope = Envelope {
        points: vec![Point::new(0.0, 1.0)],
        armed: true,
        ..Envelope::new(EnvelopeId(1), Target::Volume(TrackId(1)))
    };
    song.push(AutomationAction::AddEnvelope { envelope }.into());
    engine.project.execute_all(song).expect("a song");
    let pan = |pan| -> ProjectAction {
        MixerAction::SetPan {
            id: TrackId(1).into(),
            pan,
        }
        .into()
    };
    engine.project.execute(pan(0.5)).expect("an edit before the ride");
    let before = engine.project.state();
    engine.transport.execute(TransportAction::Play).expect("plays");

    let undo = || run(&engine, RIDER, actions::Action::History(HistoryAction::Undo));
    let (one, two) = (begin(&engine, RIDER, 1), begin(&engine, OTHER, 2));
    value(&engine, RIDER, one, 0.25, 0.3);
    value(&engine, OTHER, two, 0.5, 0.3);
    undo();
    assert_eq!(engine.project.state(), before, "nothing written, and nothing before it taken back");
    // The hand goes on, and lets go: heard, not written.
    value(&engine, RIDER, one, 0.3, 0.35);
    end(&engine, RIDER, one, 0.4);
    assert_eq!(engine.project.state(), before, "what it did after that isn't either");
    // Somebody else's ride went on through it.
    end(&engine, OTHER, two, 0.4);
    let state = engine.project.state();
    let theirs = state.automation.on(&Target::Volume(TrackId(2)).address()).expect("written");
    assert_eq!(theirs.value_at(0.3), Some(0.5));
    // With no ride going on, Undo is the history's.
    undo();
    assert_ne!(engine.project.state(), state, "a step is taken back");
    // The next ride is written.
    let again = begin(&engine, RIDER, 1);
    value(&engine, RIDER, again, 0.25, 0.6);
    end(&engine, RIDER, again, 0.7);
    let state = engine.project.state();
    let mine = state.automation.get(EnvelopeId(1)).expect("still there");
    assert_eq!(mine.value_at(0.6), Some(0.25), "the next ride is written");
}
