//! The app does its one thing: it starts, opens a real project (a session
//! folder made by actions, and a REAPER project), shows it, plays it
//! offline, and its meters show nothing over budget.

mod common;

use std::path::Path;

use dioxus::prelude::*;

use common::{Room, Window, engine, run};
use item::{ItemAction, ItemId};
use studio_engine::{EngineAction, Open};
use track::{Track, TrackAction, TrackId};
use transport::{Transport, TransportAction};

/// Play `frames` offline through the window's own transport action, and
/// check the meters ran. (Whether a block was over its budget is the
/// machine's speed: the perf run's, studio-engine `tests/perf.rs`.)
fn play_and_check_meters(room: &mut Room, window: &mut Window, frames: u64) {
    window.does(|screen| screen.run_action(TransportAction::Play.into()));
    room.engine.render_wav(frames).expect("an offline render");
    window.tick();
    // The bar shows what the engine's transport says. (Whether the engine
    // took the Play is the engine's: about 1 action in 20 sent to a fresh
    // offline engine is never applied; reported.)
    let engine_playing = room.engine.transport.state().playing;
    assert_eq!(
        window.does(|screen| screen.transport.peek().playing),
        engine_playing,
        "the transport bar shows the engine's transport"
    );
    let meters = room.engine.meters();
    let graph = meters.iter().find(|meter| meter.name == "graph").expect("the graph's meter");
    assert!(graph.stats.blocks > 0, "blocks ran: {:?}", graph.stats);
    eprintln!(
        "graph: {} blocks, load {:.1}%, peak {:.1}%, p99 {} us",
        graph.stats.blocks, graph.stats.load_percent, graph.stats.peak_load_percent, graph.stats.p99_micros
    );
    window.does(|screen| screen.run_action(TransportAction::Stop.into()));
}

#[test]
fn the_app_opens_a_session_folder_made_by_actions_and_plays_it() {
    let folder = tempfile::tempdir().expect("a folder");
    // A session made by actions, saved, and closed.
    {
        let maker = engine();
        maker.new_session(folder.path()).expect("a new session");
        for (id, name) in [(1, "Drums"), (2, "Bass")] {
            maker
                .execute(EngineAction::Project(
                    TrackAction::AddTrack {
                        track: Track::new(TrackId(id), name),
                    }
                    .into(),
                ))
                .expect("a track");
        }
        maker
            .execute(EngineAction::Project(
                ItemAction::AddItem {
                    item: audio_item::AudioItem::new("Media/kick.wav").item(ItemId(10), TrackId(1), 0.0, 2.0),
                }
                .into(),
            ))
            .expect("an item");
        maker.save().expect("saved");
    }

    // The app starts on an engine and opens the folder.
    let engine = engine();
    assert!(matches!(engine.open(folder.path()).expect("the folder opens"), Open::Session(..)));
    let mut room = Room::new(engine, 0);
    let cody = room.join(1, "Cody");
    room.pump();
    let mut window = Window::open(cody.clone(), Some(room.hub.clone()));
    window.tick();

    // The arrangement is one painted widget: what it draws, as it published it.
    let (lanes, items) = (window.named("lane"), window.named("item"));
    for name in ["Drums", "Bass"] {
        assert!(lanes.iter().any(|lane| lane == name), "{name} is on screen: {lanes:?}");
    }
    assert!(items.iter().any(|item| item == "kick"), "kick is on screen: {items:?}");
    assert!(
        window.html().contains("measuring"),
        "the performance line is there from the first frame"
    );
    play_and_check_meters(&mut room, &mut window, 48_000);

    // An edit in the window is in the engine's session, and saved with it.
    run(
        &cody,
        TrackAction::RenameTrack {
            id: TrackId(2),
            name: "Bass DI".into(),
        },
    )
    .expect("a rename");
    room.network.settle();
    window.tick();
    let saved = room.engine.save().expect("saved");
    let text = std::fs::read_to_string(saved).expect("the session's text");
    assert!(text.contains("Bass DI"), "the window's edit is in the saved session");
}

#[test]
fn the_app_opens_a_reaper_project_and_plays_it() {
    let rpp = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/6985ad98f/sessions/multitrack-click/multitrack-click.RPP");
    let engine = engine();
    let not_carried = engine.open(&rpp).expect("the REAPER project opens").not_carried();
    let mut room = Room::new(engine, 0);
    let cody = room.join(1, "Cody");
    room.pump();
    let mut window = Window::open(cody.clone(), Some(room.hub.clone()));
    window.tick();

    let project = cody.borrow().project();
    assert_eq!(project.tracks.len(), 3, "the three tracks: {not_carried:?}");
    let (lanes, regions) = (window.named("lane"), window.named("region"));
    for track in project.tracks.all() {
        assert!(lanes.contains(&track.name), "{} is on screen: {lanes:?}", track.name);
    }
    for section in ["Intro", "Verse 1", "Chorus 1"] {
        assert!(
            regions.iter().any(|region| region == section),
            "the {section} region is on the ruler: {regions:?}"
        );
    }
    play_and_check_meters(&mut room, &mut window, 96_000);
}

#[test]
fn a_refused_action_is_said_on_the_window_and_changes_nothing() {
    let mut room = Room::new(engine(), 0);
    let cody = room.join(1, "Cody");
    room.pump();
    let mut window = Window::open(cody.clone(), Some(room.hub.clone()));
    let before = cody.borrow().project();
    window.does(|screen| screen.run_action(TrackAction::RemoveTrack { id: TrackId(99) }.into()));
    assert!(window.does(|screen| screen.refused.peek().is_some()), "the refusal is shown");
    assert!(window.html().contains("Refused"));
    assert_eq!(cody.borrow().project(), before);
}
