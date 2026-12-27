//! The plan's check for recording: a take recorded in one studio appears in
//! the other's. Two studios as two processes would be (each its own engine
//! and person) on one in-memory network (`carrier-fake`): what's sent is in
//! the receiver's inbox at once, so the test hands frames on until none is
//! left, never waiting on sockets or a clock (`two_studios.rs` covers the
//! real loopback carrier). The first's engine records with no sound card
//! (its inputs hear its own output, a known latency late). The second
//! joins the first's song: it opens no session of its own (a song of its
//! own is another document, whose frames the first's would drop, never
//! merge).

use super::common;

use std::{cell::RefCell, rc::Rc, sync::Arc};

use actions::{Action, Request};
use carrier_fake::FakeNetwork;

use crate::{
    hub::Hub,
    studio::{Parts, Studio, Who},
};
use mixer::{Input, MixerAction};
use project::{Project, ProjectAction};
use recording::RecorderAction;
use session::{Author, DeviceId, DeviceKind, PersonId, Role};
use studio_engine::{Config, Engine, Output};
use track::{Track, TrackAction, TrackId};
use transport::{Transport, TransportAction};

struct Process {
    engine: Arc<Engine>,
    hub: Hub,
    person: Rc<RefCell<Studio>>,
}

impl Process {
    fn start(network: &FakeNetwork, seed: u64, name: &str, folder: Option<&std::path::Path>) -> Process {
        let engine = crate::start_engine(Config {
            output: Output::Offline,
            loopback: Some(audio_device::Latency {
                input_frames: 100,
                output_frames: 300,
            }),
            ..Config::default()
        })
        .expect("an offline engine starts");
        if let Some(folder) = folder {
            engine.new_session(folder).expect("a session");
        }
        engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
        let engine = Arc::new(engine);
        let join = |peer: u64| -> carrier::CarrierRef { Arc::new(network.join(carrier::PeerId(peer))) };
        let engine_author = Author {
            person: PersonId(0),
            device: DeviceId(seed),
        };
        let invite = carrier::Invite("an in-process network".into());
        let hub = Hub::new(engine.clone(), join(engine_author.peer()), invite.clone());
        let author = Author {
            person: PersonId(seed + 1),
            device: DeviceId(seed + 100),
        };
        let copy = studio_assembly::copy(author.peer());
        let parts = Parts {
            project: copy.project,
            shared: copy.shared,
            carrier: join(author.peer()),
            invite,
            transport: engine.transport.clone(),
        };
        let who = Who {
            author,
            name: name.into(),
            role: Role::Member,
            device: DeviceKind::Desktop,
        };
        Process {
            engine,
            hub,
            person: Rc::new(RefCell::new(Studio::new(who, parts, 0.0))),
        }
    }

    fn frame(&mut self) -> usize {
        let hub = self.hub.receive(0.0);
        let person = self.person.borrow_mut().receive(0.0);
        hub.frames + hub.joined.len() + person.frames + person.joined.len()
    }
}

/// Hand every frame on until nobody has anything left to take in.
fn run(processes: &mut [&mut Process]) {
    for _ in 0..64 {
        let work: usize = processes.iter_mut().map(|process| process.frame()).sum();
        if work == 0 {
            return;
        }
    }
    panic!("frames still arriving after 64 rounds");
}

#[test]
fn a_take_recorded_in_one_studio_appears_in_the_other() {
    let network = FakeNetwork::new();
    let here = tempfile::tempdir().unwrap();
    let mut first = Process::start(&network, 1 << 20, "Cody", Some(here.path()));
    first
        .engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Mic"),
            }
            .into(),
            ProjectAction::Mixer(MixerAction::SetInput {
                id: TrackId(1),
                input: Some(Input::Audio { channel: 0 }),
                port: None,
            }),
            ProjectAction::Mixer(MixerAction::SetRecordArm {
                id: TrackId(1),
                armed: true,
            }),
        ])
        .expect("an armed track");
    let mut second = Process::start(&network, 2 << 20, "Carter", None);
    run(&mut [&mut first, &mut second]);

    first
        .engine
        .run_recorder(RecorderAction::StartRecording, common::ENGINE)
        .expect("recording starts");
    first.engine.render_wav(24_000).expect("a second of it");
    first
        .engine
        .run_recorder(RecorderAction::StopRecording, common::ENGINE)
        .expect("and stops");
    // The engine's own edit goes out as the hub announces it (as it does
    // for an edit from the command line or MCP).
    first.hub.announce();
    run(&mut [&mut first, &mut second]);

    let take = first
        .engine
        .project
        .state()
        .items
        .on(TrackId(1))
        .next()
        .cloned()
        .expect("the take, here");
    for process in [&first, &second] {
        let project = process.person.borrow().project();
        assert_eq!(
            project.items.on(TrackId(1)).next(),
            Some(&take),
            "the take in {}'s window",
            process.person.borrow().who().name
        );
        assert_eq!(
            process.engine.project.state().items.on(TrackId(1)).next(),
            Some(&take),
            "and engine"
        );
    }
}

/// An armed track on the first person's copy and the engine's, the window
/// recording through its engine.
fn ready_to_record(folder: &std::path::Path) -> Process {
    let network = FakeNetwork::new();
    let mut here = Process::start(&network, 1 << 20, "Cody", Some(folder));
    here.engine.project.execute_all(armed(TrackId(1))).expect("an armed track");
    here.hub.announce();
    here.person.borrow_mut().set_recorder(here.engine.clone());
    run(&mut [&mut here]);
    here
}

fn armed(id: TrackId) -> Vec<ProjectAction> {
    vec![
        TrackAction::AddTrack {
            track: Track::new(id, "Mic"),
        }
        .into(),
        ProjectAction::Mixer(MixerAction::SetInput {
            id,
            input: Some(Input::Audio { channel: 0 }),
            port: None,
        }),
        ProjectAction::Mixer(MixerAction::SetRecordArm { id, armed: true }),
    ]
}

/// What the window's person does, everyone told.
fn does(here: &mut Process, action: impl Into<Action>) {
    let by = here.person.borrow().who().author;
    let action = action.into();
    let name = action.name().to_string();
    let done = here.person.borrow_mut().execute(Request { by, action }, 0.0);
    done.unwrap_or_else(|why| panic!("{name}: {why}"));
    run(&mut [here]);
}

/// The takes on track 1 (start and length), in the window and the engine:
/// always the same.
fn takes(here: &Process) -> Vec<(f64, f64)> {
    let on = |project: project::ProjectState| -> Vec<(f64, f64)> {
        project.items.on(TrackId(1)).map(|item| (item.position, item.length)).collect()
    };
    let window = on(here.person.borrow().project());
    assert_eq!(
        window,
        on(here.engine.project.state()),
        "the window and the engine have the same takes"
    );
    window
}

#[test]
fn undo_after_recording_takes_back_the_recording_not_the_edit_before_it() {
    let folder = tempfile::tempdir().unwrap();
    let mut here = ready_to_record(folder.path());
    does(
        &mut here,
        TrackAction::AddTrack {
            track: Track::new(TrackId(2), "Made by hand"),
        },
    );
    does(&mut here, RecorderAction::StartRecording);
    here.engine.render_wav(24_000).expect("half a second of it");
    does(&mut here, RecorderAction::StopRecording);
    assert_eq!(takes(&here).len(), 1);

    does(&mut here, project::HistoryAction::Undo);
    assert_eq!(takes(&here), []);
    assert!(
        here.person.borrow().project().tracks.get(TrackId(2)).is_some(),
        "the edit before it stays"
    );
    does(&mut here, project::HistoryAction::Redo);
    assert_eq!(takes(&here).len(), 1, "and back again");
    // The transport's stop ends one the same way.
    does(&mut here, RecorderAction::StartRecording);
    here.engine.render_wav(24_000).expect("half a second more");
    does(&mut here, TransportAction::Stop);
    assert_eq!(takes(&here).len(), 2);
    does(&mut here, project::HistoryAction::Undo);
    assert_eq!(takes(&here).len(), 1);
}

/// The window's project set to punch in from 0.25 to 0.5 s, half a second
/// of post-roll after it.
fn set_to_punch(here: &mut Process) {
    use recording::{RecordMode, RecordingAction};
    for action in [
        RecordingAction::SetRecordMode {
            mode: RecordMode::Punch { start: 0.25, end: 0.5 },
        },
        RecordingAction::SetPostRoll { measures: 0.25 },
        RecordingAction::SetPostRollOn { on: true },
    ] {
        does(here, action);
    }
}

#[test]
fn a_punch_started_from_the_window_ends_as_a_step_of_the_windows() {
    let folder = tempfile::tempdir().unwrap();
    let mut here = ready_to_record(folder.path());
    set_to_punch(&mut here);
    does(&mut here, RecorderAction::StartRecording);
    here.engine.render_wav(24_000).unwrap();
    run(&mut [&mut here]);
    assert!(here.engine.recorder_state().recording(), "punched out, still in the post-roll");
    here.engine.render_wav(18_000).unwrap();
    // The engine leaves it to the window, whose next frame ends it.
    here.engine.link_tick(here.engine.midi_now_us());
    assert!(here.engine.recorder_state().recording());
    run(&mut [&mut here]);
    assert!(!here.engine.recorder_state().recording());
    // The takes go to the engine with the frame after it.
    run(&mut [&mut here]);
    assert_eq!(takes(&here), [(0.25, 0.25)]);
    does(&mut here, project::HistoryAction::Undo);
    assert_eq!(takes(&here), []);
}

#[test]
fn a_track_deleted_while_it_records_comes_back_with_its_take_as_one_step() {
    let folder = tempfile::tempdir().unwrap();
    let mut here = ready_to_record(folder.path());
    here.engine.project.execute_all(armed(TrackId(2))).expect("another");
    here.hub.announce();
    run(&mut [&mut here]);
    does(&mut here, RecorderAction::StartRecording);
    here.engine.render_wav(24_000).unwrap();
    does(&mut here, TrackAction::RemoveTrack { id: TrackId(2) });
    does(&mut here, RecorderAction::StopRecording);
    assert_eq!(takes(&here).len(), 1);
    let tracks = |here: &Process| here.person.borrow().project().tracks.get(TrackId(2)).is_some();
    assert!(tracks(&here), "the track comes back for its take");
    // One step, as the recording is.
    does(&mut here, project::HistoryAction::Undo);
    assert_eq!((takes(&here), tracks(&here)), (vec![], false));
}

#[test]
fn a_punch_whose_window_draws_no_more_is_ended_by_the_engine() {
    let folder = tempfile::tempdir().unwrap();
    let mut here = ready_to_record(folder.path());
    set_to_punch(&mut here);
    does(&mut here, RecorderAction::StartRecording);
    here.engine.render_wav(2 * 48_000).unwrap();
    here.engine.link_tick(here.engine.midi_now_us());
    assert!(!here.engine.recorder_state().recording());
    here.hub.announce();
    run(&mut [&mut here]);
    assert_eq!(takes(&here), [(0.25, 0.25)]);
}

#[test]
fn a_take_the_windows_copy_refuses_is_kept_on_the_engines() {
    let folder = tempfile::tempdir().unwrap();
    let mut here = ready_to_record(folder.path());
    does(&mut here, RecorderAction::StartRecording);
    here.engine.render_wav(24_000).unwrap();
    let by = here.person.borrow().who().author;
    let project = here.engine.project.state();
    here.engine.finish_recording((&project, None), by, &mut |_| None).unwrap();
    here.hub.announce();
    run(&mut [&mut here]);
    assert_eq!(takes(&here).len(), 1);
}

#[test]
fn a_take_undone_right_after_the_stop_stays_undone_when_the_song_is_left() {
    let folder = tempfile::tempdir().unwrap();
    let mut here = ready_to_record(folder.path());
    does(&mut here, RecorderAction::StartRecording);
    here.engine.render_wav(24_000).unwrap();
    does(&mut here, RecorderAction::StopRecording);
    assert_eq!(takes(&here).len(), 1);
    does(&mut here, project::HistoryAction::Undo);
    here.engine.finish();
    assert_eq!(here.engine.project.state().items.on(TrackId(1)).count(), 0);
}

#[test]
fn a_song_left_while_the_window_makes_its_takes_has_them_once() {
    let folder = tempfile::tempdir().unwrap();
    let mut here = ready_to_record(folder.path());
    does(&mut here, RecorderAction::StartRecording);
    here.engine.render_wav(24_000).unwrap();
    let (by, version) = (here.person.borrow().who().author, here.person.borrow().version());
    let (engine, project) = (here.engine.clone(), here.engine.project.state());
    let mut leaving = None;
    let make = &mut |actions: Vec<ProjectAction>| {
        assert!(!actions.is_empty());
        let (engine, (left, waits)) = (engine.clone(), std::sync::mpsc::channel());
        leaving = Some(std::thread::spawn(move || {
            engine.finish();
            left.send(())
        }));
        let gone = waits.recv_timeout(std::time::Duration::from_millis(100));
        assert!(gone.is_err(), "it waits for the window");
        Some(version.clone())
    };
    engine.finish_recording((&project, None), by, make).unwrap();
    let _ = leaving.expect("asked to make them").join();
    let takes = engine.project.state().items.on(TrackId(1)).count();
    assert_eq!(takes, 0, "the window's to make, not the engine's too");
}

#[test]
fn a_window_not_on_the_song_recorded_yet_leaves_the_take_to_the_engine() {
    for empty in [false, true] {
        let folder = tempfile::tempdir().unwrap();
        let mut here = ready_to_record(folder.path());
        does(&mut here, RecorderAction::StartRecording);
        here.engine.render_wav(24_000).unwrap();
        let by = here.person.borrow().who().author;
        let of_another = Some(here.engine.document() ^ 1);
        let (project, document) = if empty {
            (project::ProjectState::default(), None)
        } else {
            (here.engine.project.state(), of_another)
        };
        let make = &mut |_| unreachable!("its copy is of another song");
        here.engine.finish_recording((&project, document), by, make).unwrap();
        here.hub.announce();
        run(&mut [&mut here]);
        assert_eq!(takes(&here).len(), 1);
    }
}

#[test]
fn a_recording_stopped_before_its_start_leaves_nothing_to_come_back() {
    let folder = tempfile::tempdir().unwrap();
    let mut here = ready_to_record(folder.path());
    set_to_punch(&mut here);
    does(&mut here, recording::RecordingAction::SetPreRoll { measures: 0.25 });
    does(&mut here, recording::RecordingAction::SetPreRollOn { on: true });
    does(&mut here, RecorderAction::StartRecording);
    here.engine.render_wav(4_800).unwrap();
    does(&mut here, RecorderAction::StopRecording);
    assert_eq!(takes(&here), []);
    here.engine.finish();
    assert!(!folder.path().join(".session-recording").exists());
}

#[test]
fn a_recording_starts_in_the_mode_the_window_shows() {
    use recording::RecordMode as M;

    use crate::studio::mode_of_start;
    let selection = Some(timeline::Range { start: 4.0, end: 6.0 });
    let punch = M::Punch { start: 1.0, end: 2.0 };
    // A punch is on the time selection as it is now, or where it was set.
    assert_eq!(mode_of_start(punch, false, selection), M::Punch { start: 4.0, end: 6.0 });
    assert_eq!(mode_of_start(punch, false, None), punch);
    assert_eq!(mode_of_start(M::Normal, false, selection), M::Normal);
    let round = M::Loop { start: 4.0, end: 6.0 };
    assert_eq!(mode_of_start(M::Normal, true, selection), round);
    // The last recording's loop doesn't outlive the repeat.
    assert_eq!(mode_of_start(round, false, selection), M::Normal);
}

#[cfg(unix)]
#[test]
fn recording_warning_uses_the_armed_inputs_and_confirmation_still_places_one_undoable_take() {
    let folder = tempfile::tempdir().unwrap();
    let mut here = ready_to_record(folder.path());
    here.engine.report();
    assert!(here.engine.recording_seconds_left().is_some());
    does(&mut here, RecorderAction::RecordAnyway);
    here.engine.render_wav(24_000).unwrap();
    does(&mut here, RecorderAction::StopRecording);
    assert_eq!(takes(&here).len(), 1);
    does(&mut here, project::HistoryAction::Undo);
    assert!(takes(&here).is_empty());
    does(
        &mut here,
        MixerAction::SetRecordArm {
            id: TrackId(1),
            armed: false,
        },
    );
    here.engine.report();
    assert_eq!(here.engine.recording_seconds_left(), None);
}

#[test]
fn duplicating_the_recorded_track_by_command_is_one_window_and_engine_undo() {
    use key_bindings::Command;
    let folder = tempfile::tempdir().unwrap();
    let mut here = ready_to_record(folder.path());
    does(&mut here, RecorderAction::StartRecording);
    here.engine.render_wav(24000).unwrap();
    does(&mut here, RecorderAction::StopRecording);
    let before = here.person.borrow().project();
    let mut timeline = timeline::Timeline::default();
    timeline.presence.tracks.push(TrackId(1));
    let now = timeline_view_model::commands::Now {
        project: &before,
        timeline: &timeline,
        playing: false,
        looping: false,
        metronome: false,
        playhead: 0.,
        loop_range: None,
        held: &[],
        held_from: None,
    };
    let named = |c: Command| crate::keys::command_actions(&c.call(), &now).unwrap();
    let actions = named(Command::DuplicateTracks);
    assert_eq!(actions, named(Command::SmartDuplicate));
    assert_eq!(actions, named(Command::DuplicateItems));
    let by = here.person.borrow().who().author;
    here.person.borrow_mut().execute_all(by, actions, 0.).unwrap();
    run(&mut [&mut here]);
    let after = here.person.borrow().project();
    assert_eq!(after.items.on(TrackId(2)).count(), 1);
    assert!(!after.mixer.strip(TrackId(2)).armed);
    assert_eq!(here.engine.project.state().items, after.items);
    does(&mut here, project::HistoryAction::Undo);
    assert_eq!(here.person.borrow().project().tracks, before.tracks);
    assert_eq!(here.engine.project.state().items, before.items);
    does(&mut here, project::HistoryAction::Redo);
    assert_eq!(here.engine.project.state().items, after.items);
}
