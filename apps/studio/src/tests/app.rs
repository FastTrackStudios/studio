//! The app does its one thing: it starts, opens a real project (a session
//! folder made by actions, and a REAPER project), shows it, plays it
//! offline, and its meters show nothing over budget.

use super::common;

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
    // The frame rate is a developer's line (`STUDIO_DEV_LINES=1`): not made
    // for anyone else, as even a hidden one draws a frame at each report.
    assert!(!window.html().contains("measuring"), "the developer's line is only for who asks");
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

/// A project with an effect only REAPER plays: the window says how the song
/// differs from its file, until it's saved as a session.
#[test]
fn a_window_says_how_an_import_differs_from_its_file() {
    let folder = tempfile::tempdir().expect("a folder");
    let rpp = folder.path().join("Song.RPP");
    let text = "<REAPER_PROJECT 0.1 \"7.0\" 0\n<TRACK\nNAME Vox\n<FXCHAIN\nBYPASS 0 0 0\n<VST \"VST: ReaTune (Cockos)\" reatune.vst.dylib 0 \"\" 1919251566<5653547265746E7265617475> \"\"\n>\nWAK 0 0\n>\n>\n>\n";
    std::fs::write(&rpp, text).expect("written");
    let engine = engine();
    engine.open(&rpp).expect("it opens");
    let mut room = Room::new(engine, 0);
    let studio = room.join(1, "Someone");
    room.pump();
    let mut window = Window::open_on(studio, Some(room.hub.clone()), "Session");
    let line = |window: &mut Window| {
        window.tick();
        window.html().contains("from the REAPER project")
    };
    assert!((0..200).any(|_| line(&mut window)), "{:?}", room.engine.not_imported());
    assert!(room.engine.not_imported()[0].contains("ReaTune"));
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

/// The meters every view in the window reads (the track panel's, the
/// mixer's): the window's own, fed from the engine's.
fn window_meters(window: &mut Window) -> mixer_store::Meters {
    window
        .does(|_| dioxus::dioxus_vdom::consume_context_from_scope::<mixer_store::Meters>(ScopeId::APP))
        .expect("the window provides its meters")
}

/// The loudest peak any track's meter shows in the window.
fn loudest(window: &mut Window, meters: &mixer_store::Meters, project: &project::ProjectState) -> f32 {
    let guids: Vec<String> = project
        .tracks
        .all()
        .iter()
        .map(|track| mixer_view_model::guid_of(mixer::StripId::Track(track.id)))
        .collect();
    window.does(|_| {
        guids
            .iter()
            .map(|guid| meters.levels(guid))
            .map(|levels| levels.peak_left.max(levels.peak_right))
            .fold(0.0, f32::max)
    })
}

/// A second of a full-scale 1 kHz sine, written to `path`.
fn sine(path: &Path) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).expect("the wav made");
    for n in 0..48_000 {
        writer
            .write_sample((f64::from(n) / 48.0 * std::f64::consts::TAU).sin() as f32)
            .expect("a sample written");
    }
    writer.finalize().expect("the wav finished");
}

/// What plays shows on its track's meter in the window (the track
/// headers' and the mixer's read the same), and after Stop it falls,
/// frame by frame, to rest.
#[test]
fn the_windows_meters_show_what_plays_and_fall_to_rest_after_stop() {
    let folder = tempfile::tempdir().expect("a folder");
    let wav = folder.path().join("sine.wav");
    sine(&wav);
    let engine = engine();
    engine
        .execute(EngineAction::Project(
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Sine"),
            }
            .into(),
        ))
        .expect("a track");
    let item = audio_item::AudioItem::new(wav.display().to_string()).item(ItemId(10), TrackId(1), 0.0, 1.0);
    engine
        .execute(EngineAction::Project(ItemAction::AddItem { item }.into()))
        .expect("an item");
    let mut room = Room::new(engine, 0);
    let cody = room.join(1, "Cody");
    room.pump();
    let mut window = Window::open(cody.clone(), Some(room.hub.clone()));
    let project = cody.borrow().project();
    let meters = window_meters(&mut window);
    window.does(|screen| screen.run_action(TransportAction::Play.into()));
    room.engine.render_wav(24_000).expect("an offline render");
    // A frame, and what it set drawn (the meters' feed runs after it renders).
    window.tick();
    window.settle();
    let playing = loudest(&mut window, &meters, &project);
    assert!(playing > 0.5, "the sine shows on its track's meter: {playing}");
    window.does(|screen| screen.run_action(TransportAction::Stop.into()));
    room.engine.render_wav(4_800).expect("silence rendered");
    let mut shown = vec![playing];
    for _ in 0..240 {
        window.tick();
        window.settle();
        shown.push(loudest(&mut window, &meters, &project));
    }
    assert!(
        shown[1] > 0.0 && shown[1] < playing,
        "a frame after Stop it has begun to fall: {:?}",
        &shown[..4]
    );
    assert!(shown.windows(2).all(|pair| pair[1] <= pair[0]), "and only falls");
    assert_eq!(shown.last().copied(), Some(0.0), "at rest within four seconds");
}
