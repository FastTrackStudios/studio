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

/// A match renders the mix, and gain staging and a search for missing files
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
