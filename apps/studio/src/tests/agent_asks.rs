//! What an agent asks through the control socket with a window open: a
//! parameter its effect hasn't, or a value outside its range, is refused
//! with what it has; listening never holds the window up.

use std::{collections::BTreeSet, time::Duration};

use actions::{Action, Request};
use agent_socket::Host as _;
use effect_chains::{EffectsAction, Owner};
use signal::{Block, ChainAction};
use track::{Track, TrackAction, TrackId};

use super::common::{Room, Window, author, engine, run};
use crate::control::{Host, Inbox, Slot};

const SNARE: TrackId = TrackId(1);

fn on_snare(action: ChainAction) -> Action {
    Action::Effects(EffectsAction {
        owner: Owner::Track(SNARE),
        action,
    })
}

fn set(parameter: &str, value: f64) -> Action {
    on_snare(ChainAction::SetBlockParameter {
        layer: "Main".into(),
        block: "10".into(),
        parameter: parameter.into(),
        value,
    })
}

/// What `work` answers, on a thread of its own as the control socket's is,
/// `window` taking in what it asks meanwhile.
fn served<T: Send>(window: &mut Window, slot: &Slot, work: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|scope| {
        let working = scope.spawn(work);
        while !working.is_finished() {
            window.does(|screen| slot.serve(screen, &screen.platform));
            std::thread::park_timeout(Duration::from_millis(1));
        }
        working.join().expect("answered")
    })
}

#[test]
fn a_parameter_that_isnt_there_or_a_value_out_of_range_is_refused_with_what_is() {
    let engine = engine();
    let mut room = Room::new(engine.clone(), 0);
    let studio = room.join(1, "Someone");
    room.pump();
    run(
        &studio,
        TrackAction::AddTrack {
            track: Track::new(SNARE, "Snare"),
        },
    )
    .expect("a track");
    let block = Block::signal("10", "gate");
    run(
        &studio,
        on_snare(ChainAction::AddBlock {
            layer: "Main".into(),
            block,
            at: None,
        }),
    )
    .expect("a gate");
    room.pump();
    let mut window = Window::open_on(studio, Some(room.hub.clone()), "Session");
    let inbox = Inbox::default();
    let host = Host {
        inbox: inbox.clone(),
        windows: 1,
        engine,
        shots: None,
    };
    let slot = Slot { inbox, window: 0 };
    let mut ask =
        |action: Action| served(&mut window, &slot, || host.run(None, Request { by: author(1), action })).map_err(|why| why.to_string());
    ask(set("range", 45.0)).expect("within its range");
    let outside = ask(set("range", -45.0)).expect_err("outside it");
    assert!(outside.contains("range") && outside.contains("0 to 90"), "{outside}");
    let unknown = ask(set("depth", 1.0)).expect_err("a gate has none");
    assert!(unknown.contains("no parameter") && unknown.contains("hysteresis"), "{unknown}");
    // A block added in a step still open, which the engine hasn't been sent.
    ask(Action::ProjectHistory(history::HistoryAction::BeginHistoryStep {
        name: "Batch".into(),
        timeout_s: None,
    }))
    .expect("a step");
    ask(on_snare(ChainAction::AddBlock {
        layer: "Main".into(),
        block: Block::signal("11", "gate"),
        at: None,
    }))
    .expect("another gate");
    let set_new = |parameter: &str| {
        on_snare(ChainAction::SetBlockParameter {
            layer: "Main".into(),
            block: "11".into(),
            parameter: parameter.into(),
            value: 45.0,
        })
    };
    let unknown = ask(set_new("rnage")).expect_err("misspelt");
    assert!(unknown.contains("no parameter") && unknown.contains("range"), "{unknown}");
    ask(set_new("range")).expect("one it has");
}

/// The control socket as an agent's tools act through it.
struct Attached(Host);

impl action_surface::Runner for Attached {
    fn run(&self, request: Request) -> Result<Option<serde_json::Value>, actions::Refusal> {
        self.0.run(None, request)
    }
    fn has_window(&self) -> bool {
        true
    }
}

/// A batch refused part way is taken back, but never with what the window's
/// person did by hand while it ran.
#[test]
fn a_refused_batch_never_takes_back_what_the_owner_did_meanwhile() {
    use architect_surface::Surface as _;
    let engine = engine();
    let mut room = Room::new(engine.clone(), 0);
    let studio = room.join(1, "Someone");
    room.pump();
    run(
        &studio,
        TrackAction::AddTrack {
            track: Track::new(SNARE, "Snare"),
        },
    )
    .expect("a track");
    room.pump();
    let mut window = Window::open_on(studio.clone(), Some(room.hub.clone()), "Session");
    let inbox = Inbox::default();
    let host = Host {
        inbox: inbox.clone(),
        windows: 1,
        engine,
        shots: None,
    };
    let slot = Slot { inbox, window: 0 };
    let surface = action_surface::ActionSurface::new(Attached(host), author(1));
    let add = |id: u64| {
        surface
            .call("track.add_track", serde_json::json!({ "track": { "id": id, "name": "Kick" } }))
            .map(drop)
    };
    let gain = || studio.borrow().state().mixer.strip(SNARE).gain;
    let has = |id: u64| studio.borrow().state().tracks.get(TrackId(id)).is_some();
    let fader = |gain| {
        Action::Mixer(mixer::MixerAction::SetVolume {
            id: mixer::StripId::Track(SNARE),
            gain,
        })
    };

    // Nobody else edits: all of it is taken back.
    served(&mut window, &slot, || {
        surface.begin_group("Batch")?;
        add(5)?;
        surface.end_group("Batch", false)
    })
    .expect("taken back");
    assert!(!has(5));

    // It did nothing, and the owner moved a fader: the fader stays.
    served(&mut window, &slot, || surface.begin_group("Batch")).expect("begun");
    window.does(|screen| screen.run_request(fader(0.5))).expect("the owner's");
    served(&mut window, &slot, || surface.end_group("Batch", false)).expect("nothing of its own to take back");
    assert_eq!(gain(), 0.5);

    // Both edited: both stay, and it's said.
    served(&mut window, &slot, || {
        surface.begin_group("Batch")?;
        add(6)
    })
    .expect("begun");
    window.does(|screen| screen.run_request(fader(0.25))).expect("the owner's");
    let left = served(&mut window, &slot, || surface.end_group("Batch", false)).expect_err("left in place");
    assert_eq!(
        left.detail,
        serde_json::json!({ "error": "edited_meanwhile", "left_in_place": ["track.add_track"] })
    );
    assert_eq!((gain(), has(6)), (0.25, true));
}

/// The window's one part in a listen is saying it may be made: with no
/// frame after that, the answer still comes.
#[test]
fn listening_is_apart_from_the_window() {
    let engine = engine();
    let mut room = Room::new(engine.clone(), 0);
    let studio = room.join(1, "Someone");
    run(
        &studio,
        TrackAction::AddTrack {
            track: Track::new(SNARE, "Snare"),
        },
    )
    .expect("a track");
    room.pump();
    let mut window = Window::open_on(studio, Some(room.hub.clone()), "Session");
    let inbox = Inbox::default();
    let host = Host {
        inbox: inbox.clone(),
        windows: 1,
        engine,
        shots: None,
    };
    let slot = Slot { inbox, window: 0 };
    let measure = render::MeasureMix {
        tracks: BTreeSet::from([SNARE]),
        ..serde_json::from_value(serde_json::json!({ "span": { "from": 0.0, "to": 1.0 } })).expect("a measure")
    };
    let answered = std::thread::scope(|scope| {
        let asked = scope.spawn(|| {
            host.run(
                None,
                Request {
                    by: author(1),
                    action: Action::Listen(render::ListenAction::MeasureMix(measure)),
                },
            )
        });
        // One request served, then the window's frames stop.
        while window.does(|screen| slot.serve(screen, &screen.platform)) == 0 {
            std::thread::park_timeout(Duration::from_millis(1));
        }
        asked.join().expect("answered")
    });
    assert!(answered.expect("measured").is_some());
}

/// A match renders the mix, and measuring gain and a search for missing files
/// take as long as the song may: the window has no part in them, so with
/// none of its frames coming each is answered.
#[test]
fn what_waits_on_the_song_never_waits_on_the_window() {
    let host = Host {
        inbox: Inbox::default(),
        windows: 1,
        engine: engine(),
        shots: None,
    };
    let ask = |action| host.run(None, Request { by: author(1), action });
    let matched = ask(Action::Reference(reference_compare::ReferenceAction::Match {
        from: None,
        to: None,
        mix_lufs: None,
    }));
    assert_eq!(matched, Err(actions::Refusal::Reference(reference_compare::Refused::NoReference)));
    let nothing = gain_staging::MatchLoudness {
        dry_run: true,
        tracks: BTreeSet::from([SNARE]),
        ..serde_json::from_value(serde_json::json!({ "tracks": [] })).expect("a staging")
    };
    let staged = ask(Action::GainStaging(gain_staging::GainStagingAction::MatchLoudness(nothing)));
    assert_eq!(
        staged,
        Err(actions::Refusal::GainStaging(gain_staging::Refused::NoSuchTrack { track: SNARE }))
    );
}

#[test]
fn a_window_reports_what_a_mix_recall_could_not_restore() {
    use serde_json::json;

    let mut room = Room::new(engine(), 0);
    let studio = room.join(1, "Mixer");
    room.pump();
    let ask = |value| run(&studio, Action::from_value(serde_json::from_value(value).unwrap()).unwrap()).unwrap();
    ask(json!({"action":"track.add_track","track":{"id":7,"name":"Return"}}));
    ask(json!({"action":"mix_snapshot.take_snapshot","id":1,"name":"Before"}));
    let recall = || ask(json!({"action":"mix_snapshot.recall_snapshot","id":1,"only":["volume"]}));
    assert_eq!(recall(), None);
    ask(json!({"action":"track.remove_track","id":7}));
    assert_eq!(recall(), Some(json!({"missing":[{"track":7}]})));
}

/// The client can quit as soon as it has its answer. Open the same song
/// independently, without a save or a clean shutdown of the first engine.
#[test]
fn an_acknowledged_edit_is_in_the_reopened_song() {
    use project::Project as _;
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let playing = engine();
    playing.new_session(&folder).unwrap();
    let mut room = Room::new(playing.clone(), 0);
    let studio = room.join(1, "Editor");
    room.pump();
    let mut window = Window::open_on(studio, Some(room.hub.clone()), "Session");
    let inbox = Inbox::default();
    let host = Host {
        inbox: inbox.clone(),
        windows: 1,
        engine: playing,
        shots: None,
    };
    let slot = Slot { inbox, window: 0 };
    let track = Track::new(SNARE, "Snare");
    let action = TrackAction::AddTrack { track: track.clone() }.into();
    run_in_room(&mut room, &mut window, &slot, &host, action);
    let reopened = engine();
    reopened.open(&folder).unwrap();
    assert_eq!(reopened.project.state().tracks.get(SNARE), Some(&track));
}

#[test]
fn a_restore_is_in_the_window_when_the_agent_gets_its_answer() {
    let dir = tempfile::tempdir().unwrap();
    let engine = engine();
    engine.new_session(&dir.path().join("Song")).unwrap();
    let mut room = Room::new(engine.clone(), 0);
    let studio = room.join(1, "Editor");
    room.pump();
    let name = String::from("Before");
    engine
        .run(Request {
            by: author(1),
            action: Action::ProjectHistory(history::HistoryAction::MarkHistory { name: name.clone() }),
        })
        .unwrap();
    run(
        &studio,
        TrackAction::AddTrack {
            track: Track::new(SNARE, "Snare"),
        },
    )
    .unwrap();
    room.pump();
    assert!(studio.borrow().state().tracks.get(SNARE).is_some());
    let mut window = Window::open_on(studio.clone(), Some(room.hub.clone()), "Session");
    let inbox = Inbox::default();
    let host = Host {
        inbox: inbox.clone(),
        windows: 1,
        engine,
        shots: None,
    };
    let slot = Slot { inbox, window: 0 };
    let action = Action::ProjectHistory(history::HistoryAction::RestoreHistory {
        to: history::RestoreTo::Mark { name },
    });
    run_in_room(&mut room, &mut window, &slot, &host, action);
    assert!(
        studio.borrow().state().tracks.get(SNARE).is_none(),
        "the next read should see the restored project"
    );
    for (step, present) in [(project::HistoryAction::Undo, true), (project::HistoryAction::Redo, false)] {
        run_in_room(&mut room, &mut window, &slot, &host, Action::History(step));
        room.pump();
        assert_eq!(studio.borrow().state().tracks.get(SNARE).is_some(), present);
        assert_eq!(project::Project::state(&*room.engine.project), studio.borrow().state());
    }
}

/// Keep delivering the room's frames while the socket waits, as the
/// running app does independently of the client.
fn run_in_room(room: &mut Room, window: &mut Window, slot: &Slot, host: &Host, action: Action) {
    std::thread::scope(|scope| {
        let reply = scope.spawn(|| host.run(None, Request { by: author(1), action }));
        while !reply.is_finished() {
            room.pump();
            window.does(|screen| slot.serve(screen, &screen.platform));
            std::thread::yield_now();
        }
        reply.join().unwrap().unwrap();
    });
}

#[test]
fn the_socket_reads_the_windows_unpublished_edit_without_an_engine_round_trip() {
    let engine = engine();
    let mut room = Room::new(engine.clone(), 0);
    let studio = room.join(1, "Window");
    room.pump();
    let mut window = Window::open_on(studio.clone(), Some(room.hub.clone()), "Session");
    let inbox = Inbox::default();
    let host = Host {
        inbox: inbox.clone(),
        windows: 1,
        engine,
        shots: None,
    };
    let slot = Slot { inbox, window: 0 };
    run(
        &studio,
        TrackAction::AddTrack {
            track: Track::new(SNARE, "Snare"),
        },
    )
    .unwrap();
    let read = Action::Read(actions::read::ReadAction::GetProject);
    let expected = run(&studio, read.clone()).unwrap();
    let received = served(&mut window, &slot, || {
        host.run(
            None,
            Request {
                by: author(1),
                action: read,
            },
        )
    })
    .unwrap();
    assert_eq!(received, expected);
}

/// A script moves the faders of a kit while the disk doesn't answer: every
/// edit is made and says it isn't on the disk yet, none is called refused
/// or waits for the disk, and what is refused still is.
#[test]
fn an_edit_made_is_never_called_refused_because_the_disk_is_behind() {
    use mixer::{MixerAction, StripId};
    let dir = tempfile::tempdir().unwrap();
    let engine = engine();
    engine.new_session(&dir.path().join("Song")).unwrap();
    let mut room = Room::new(engine.clone(), 0);
    let studio = room.join(1, "Someone");
    studio.borrow_mut().set_recorder(engine.clone());
    for id in 1..=8 {
        let track = Track::new(TrackId(id), format!("Drum {id}"));
        run(&studio, TrackAction::AddTrack { track }).unwrap();
    }
    room.pump();
    let mut window = Window::open_on(studio.clone(), Some(room.hub.clone()), "Session");
    let inbox = Inbox::default();
    let host = Host {
        inbox: inbox.clone(),
        windows: 1,
        engine: engine.clone(),
        shots: None,
    };
    let slot = Slot { inbox, window: 0 };
    let mut ask = |action: Action| {
        std::thread::scope(|scope| {
            let asked = scope.spawn(|| host.run(None, Request { by: author(1), action }));
            while !asked.is_finished() {
                room.pump();
                window.does(|screen| slot.serve(screen, &screen.platform));
                std::thread::park_timeout(Duration::from_millis(1));
            }
            asked.join().expect("answered")
        })
    };
    let level = |id: u64, volume: f64| {
        Action::Mixer(MixerAction::SetVolume {
            id: StripId::Track(TrackId(id)),
            gain: volume,
        })
    };
    let said = |answer: &Option<serde_json::Value>| answer.as_ref().and_then(|answer| answer["not_on_disk"].as_str().map(str::to_owned));
    let written = ask(level(1, 0.9)).expect("a fader");
    assert_eq!(said(&written), None, "on the disk before it's answered: {written:?}");

    // The writer is held, as by a disk that doesn't answer.
    let (go, held) = std::sync::mpsc::channel::<()>();
    engine.once_written(move || drop(held.recv()));
    let begun = std::time::Instant::now();
    for id in 1..=8 {
        let answer = ask(level(id, 0.5)).expect("made, so not refused");
        let why = said(&answer).unwrap_or_else(|| panic!("says it isn't on the disk: {answer:?}"));
        assert!(why.starts_with("made, not yet on the disk"), "{why}");
    }
    assert!(
        begun.elapsed() < Duration::from_secs(12),
        "one short wait, not one for each: {:?}",
        begun.elapsed()
    );
    // An edit worked out beside the window, and one that can't be made.
    let undone = ask(Action::History(project::HistoryAction::Undo)).expect("undone");
    assert!(said(&undone).is_some(), "{undone:?}");
    ask(level(99, 0.5)).expect_err("no such track");

    drop(go);
    let settled = ask(level(8, 0.25)).expect("a fader");
    let settled = if said(&settled).is_some() {
        ask(level(8, 0.3)).expect("a fader")
    } else {
        settled
    };
    assert_eq!(said(&settled), None, "the disk answers again");
    use project::Project as _;
    let state = engine.project.state();
    let faders: Vec<f64> = (1..=7).map(|id| state.mixer.strip(TrackId(id)).gain).collect();
    assert_eq!(faders, [0.5; 7], "every one was moved");
}

// TEMPORARY A60: the fault of friction 10 on main.
#[test]
fn tmp_fault_a_song_reopened_with_unsaved_changes_isnt_called_saved() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let first = engine();
    first.new_session(&folder).unwrap();
    let add = |engine: &studio_engine::Engine, id| {
        use project::Project as _;
        let track = Track::new(TrackId(id), "Drum");
        engine.project.execute(TrackAction::AddTrack { track }.into()).unwrap();
    };
    add(&first, 1);
    first.save().unwrap();
    add(&first, 2);
    first.finish();
    let again = engine();
    again.open(&folder).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    let mut room = Room::new(again.clone(), 0);
    let studio = room.join(1, "Someone");
    room.pump();
    let window = Window::open_on(studio, Some(room.hub.clone()), "Session");
    println!("A60 says unsaved: {}", window.html().contains("nsaved"));
    assert_eq!(again.song_saved(), Some(false), "two tracks here, one in the file");
}
