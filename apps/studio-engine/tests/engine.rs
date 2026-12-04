//! The assembly's test: the engine starts on the offline output, every
//! processor is in the graph with all its parts (its name, its meter, its
//! latency, its input connected), and it plays a click on the beat.

use studio_engine::{Config, Engine, Output, RenderError};
use time::SampleRate;
use transport::{Transport, TransportAction::*};

fn offline() -> Engine {
    studio_engine::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .expect("the offline output always opens")
}

/// The left channel of a rendered WAV file.
fn left(wav: Vec<u8>) -> Vec<f32> {
    let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).expect("a WAV file");
    assert_eq!((reader.spec().channels, reader.spec().sample_rate), (2, 48_000));
    reader.samples::<f32>().step_by(2).map(|sample| sample.expect("a sample")).collect()
}

/// The frames where a click starts: loud after silence.
fn onsets(left: &[f32]) -> Vec<usize> {
    (0..left.len())
        .filter(|n| left[*n] == metronome::LEVEL && (*n == 0 || left[n - 1] == 0.0))
        .collect()
}

#[test]
fn the_engine_starts_and_its_clock_keeps_its_promises() {
    time_conformance::a_clock_never_goes_backwards(|| offline().clock);
}

#[test]
fn every_processor_is_in_the_graph_metered_and_named() {
    let engine = offline();
    let names: Vec<_> = engine.meters().iter().map(|meter| meter.name).collect();
    assert_eq!(
        names,
        ["graph", "transport", "metronome", "track fader", "strip meter", "recorder", "outlet", "wake-up lateness"],
        "in the order they run (the track fader and the strip meter are the master's; the recorder follows the transport)"
    );
    engine.render_wav(48_000).expect("it renders");
    for meter in engine.meters() {
        assert_eq!(
            meter.stats.blocks, 94,
            "{} timed every block of a second (93.75 blocks of 512)",
            meter.name
        );
        assert_eq!(meter.latency_frames, 0, "{} declares no latency", meter.name);
        assert_eq!(
            meter.node.is_some(),
            !["graph", "wake-up lateness"].contains(&meter.name),
            "{}",
            meter.name
        );
    }
    assert_eq!(engine.device_status().frames, 48_000);
    assert_eq!(engine.device_status().xruns, 0);
    assert_eq!(engine.device_name(), "offline");
}

#[test]
fn it_plays_a_click_on_every_beat_from_where_it_was_sought_to() {
    let engine = offline();
    assert_eq!(
        left(engine.render_wav(4_800).unwrap()).iter().filter(|s| **s != 0.0).count(),
        0,
        "silent until played"
    );
    engine.transport.execute(Seek { seconds: 0.25 }).unwrap();
    engine.transport.execute(Play).unwrap();
    // From 12,000 on the timeline, at 120 bpm: beats at 24,000 and 48,000,
    // which are 12,000 and 36,000 frames into the render.
    let played = left(engine.render_wav(48_000).unwrap());
    assert_eq!(onsets(&played), [12_000, 36_000]);
    let state = engine.transport.state();
    assert!(state.playing);
    assert_eq!(
        state.position_at(engine.transport.now()).0,
        12_000 + 48_000,
        "the playhead moved a sample a frame"
    );
}

#[test]
fn turning_the_metronome_off_silences_it() {
    let engine = offline();
    engine.transport.execute(SetMetronome { on: false }).unwrap();
    engine.transport.execute(Play).unwrap();
    assert!(left(engine.render_wav(48_000).unwrap()).iter().all(|sample| *sample == 0.0));
}

#[test]
fn it_reports_without_panicking_and_only_the_offline_output_renders() {
    let engine = offline();
    engine.render_wav(512).unwrap();
    engine.report();
    // A sound card can't be opened in a test; the refusal is a value.
    assert!(matches!(RenderError::NotOffline.to_string().as_str(), s if s.contains("offline")));
    assert_eq!(engine.config.rate, SampleRate::constant(48_000));
}

#[test]
fn each_action_is_checked_against_the_ones_before_through_the_assembly() {
    let engine = offline();
    assert_eq!(engine.transport.execute(Play), Ok(()));
    assert_eq!(engine.transport.execute(Play), Err(transport::TransportError::AlreadyPlaying));
}

/// A MIDI edit through the engine is the item actions its contract says,
/// run as one step: a note added is in the item's content, and one undo
/// takes it back.
#[test]
fn a_midi_edit_runs_as_its_item_actions_in_one_step() {
    use item::ItemId;
    use midi_item::{MidiItem, MidiItemAction, NewNote, Note, NoteId};
    use project::{HistoryAction, Project, ProjectAction};
    use studio_engine::EngineAction;
    use track::{Track, TrackAction, TrackId};
    let engine = offline();
    let project = |action: ProjectAction| engine.execute(EngineAction::Project(action)).expect("allowed");
    project(TrackAction::AddTrack { track: Track::new(TrackId(1), "Keys") }.into());
    let item = MidiItem::default().item(ItemId(1), TrackId(1), 0.0, 2.0);
    project(item::ItemAction::AddItem { item }.into());
    let note = Note {
        start: 0,
        length: 480,
        pitch: 60,
        velocity: 100,
        channel: 0,
        muted: false,
        release: 64,
        spelling: None,
    };
    engine
        .execute(EngineAction::MidiItem(MidiItemAction::AddNotes {
            id: ItemId(1),
            notes: vec![NewNote { id: NoteId(1), note }],
        }))
        .expect("a note added");
    let content = |engine: &studio_engine::Engine| MidiItem::of(engine.project.state().items.get(ItemId(1)).expect("the item")).expect("MIDI");
    assert_eq!(content(&engine).notes.get(&NoteId(1)), Some(&note));
    // Refused by the MIDI contract's own rule: no such item.
    assert!(engine
        .execute(EngineAction::MidiItem(MidiItemAction::RemoveNotes { id: ItemId(9), notes: vec![NoteId(1)] }))
        .is_err());
    project(ProjectAction::History(HistoryAction::Undo));
    assert!(content(&engine).notes.is_empty(), "one undo takes the edit back");
}

#[test]
fn lighting_runs_by_name_the_show_in_the_project_and_a_lighting_item_as_its_data() {
    use item::ItemId;
    use lighting_item::{Clip, ClipContent, ClipId, Lane, LaneId, LightingItem};
    use project::{Project, ProjectAction};
    use studio_engine::EngineAction;
    use track::{Track, TrackAction, TrackId};
    let engine = offline();
    let run = |json: serde_json::Value| {
        let body: action_call::Value = serde_json::from_value(json).expect("a body");
        engine.run(actions::Request::from_value(body).expect("a request"))
    };
    assert_eq!(run(serde_json::json!({"action": "add_list", "list": 1, "name": "Song"})), Ok(None));
    assert_eq!(engine.project.state().show.lists[0].name, "Song");
    assert!(matches!(
        run(serde_json::json!({"action": "renumber_cues", "list": 9})),
        Err(actions::Refusal::Show(show::ShowError::NoSuchList { .. }))
    ));
    assert!(matches!(
        run(serde_json::json!({"action": "remove_fixture", "chan": 1})),
        Err(actions::Refusal::Patch(patch::PatchError::NoSuchFixture { chan: 1 }))
    ));
    engine
        .execute(EngineAction::Project(ProjectAction::from(TrackAction::AddTrack {
            track: Track::new(TrackId(1), "Lights"),
        })))
        .expect("a track");
    let timeline = LightingItem {
        lanes: vec![Lane::new(LaneId(1), "Wash")],
        clips: [(ClipId(1), Clip::new(ClipId(1), LaneId(1), 0.0, 4.0, ClipContent::Look { look: "warm".into() }))].into(),
    };
    let item = timeline.item(ItemId(1), TrackId(1), 0.0, 2.0);
    engine.execute(EngineAction::Project(item::ItemAction::AddItem { item }.into())).expect("a lighting item");
    let muted = serde_json::json!({"action": "edit_lighting", "id": 1, "edit": {"edit": "set_lane_muted", "lane": 1, "muted": true}});
    assert_eq!(run(muted), Ok(None));
    let data = engine.project.state().items.get(ItemId(1)).expect("the item").data.clone();
    assert!(LightingItem::from_data(&data).expect("still lighting").lanes[0].muted);
}

#[test]
fn a_tracks_effects_read_as_its_signal_chain() {
    use project::ProjectAction;
    use studio_engine::EngineAction;
    use track::{Track, TrackAction, TrackId};
    let engine = offline();
    let run = |json: serde_json::Value| {
        let body: action_call::Value = serde_json::from_value(json).expect("a body");
        engine.run(actions::Request::from_value(body).expect("a request"))
    };
    engine
        .execute(EngineAction::Project(ProjectAction::from(TrackAction::AddTrack { track: Track::new(TrackId(1), "Vocal") })))
        .expect("a track");
    let processor = plugin_host::PluginId::parse("clap:fts.eq").unwrap();
    let mut block = signal::Block::new("7", signal::BlockKind::from_processor(&processor, String::new()));
    block.name = "EQ".into();
    let action = signal::ChainAction::AddBlock { layer: signal::MAIN.into(), block, at: None };
    let owner = effect_chains::Owner::Track(TrackId(1));
    engine
        .execute(EngineAction::Project(ProjectAction::Effects(effect_chains::EffectsAction { owner, action })))
        .expect("an effect");
    let chain = run(serde_json::json!({"action": "get_chain", "owner": {"track": 1}})).expect("served").expect("an answer");
    assert_eq!(chain["answer"], "chain");
    assert_eq!(chain["chain"]["lanes"][0]["blocks"][0]["id"], "7");
    assert!(matches!(
        run(serde_json::json!({"action": "get_chain", "owner": "master"})),
        Err(actions::Refusal::Effects(effect_chains::EffectsError::NoSuchChain { .. }))
    ));
}

fn request(json: serde_json::Value) -> actions::Request {
    let body: action_call::Value = serde_json::from_value(json).expect("a body");
    actions::Request::from_value(body).expect("a request")
}

fn batch(json: serde_json::Value) -> actions::Batch {
    let body: action_call::Value = serde_json::from_value(json).expect("a body");
    actions::Batch::from_value(body).expect("a batch")
}

#[test]
fn a_batch_is_all_or_nothing_one_undo_step_and_guarded_by_its_revision() {
    use project::Project;
    let engine = offline();
    let tracks = |engine: &studio_engine::Engine| engine.project.state().tracks.all().len();
    let two = serde_json::json!([
        {"action": "add_track", "track": {"id": 1, "name": "Kick"}},
        {"action": "add_track", "track": {"id": 2, "name": "Snare"}},
        {"action": "set_volume", "id": 2, "gain": 0.5}
    ]);
    let revision = engine.run_batch(batch(serde_json::json!({"actions": two, "label": "Kit"}))).expect("all three");
    assert_eq!(tracks(&engine), 2);
    let refused = engine.run_batch(batch(serde_json::json!({"actions": [
        {"action": "add_track", "track": {"id": 3, "name": "Tom"}},
        {"action": "set_volume", "id": 9, "gain": 0.5}
    ]})));
    assert!(matches!(refused, Err(actions::BatchError::Refused { step: 1, .. })), "{refused:?}");
    assert_eq!(tracks(&engine), 2, "none of a refused batch is applied");
    let stale = engine.run_batch(batch(serde_json::json!({"actions": [{"action": "add_track", "track": {"id": 3, "name": "Tom"}}], "if_revision": revision})));
    assert!(matches!(stale, Err(actions::BatchError::Stale { .. })), "the document moved on since");
    engine.run(request(serde_json::json!({"action": "undo"}))).expect("undo");
    assert_eq!(tracks(&engine), 0, "one undo takes the whole batch back");
    let since = engine.run(request(serde_json::json!({"action": "changes_since", "since": revision}))).expect("served").expect("an answer");
    let names: Vec<&str> = since["actions"].as_array().unwrap().iter().map(|a| a["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["track.add_track", "track.add_track", "mixer.set_volume", "history.undo"]);
}

struct Following {
    engine: studio_engine::Engine,
    tracks: u64,
}

impl changes_conformance::Rig for Following {
    type Changes = studio_engine::Engine;

    fn changes(&self) -> &studio_engine::Engine {
        &self.engine
    }

    fn step(&mut self, by: session::Author) -> Vec<String> {
        self.tracks += 1;
        let mut asked = request(serde_json::json!({"action": "add_track", "track": {"id": self.tracks, "name": "Track"}}));
        asked.by = by;
        self.engine.run(asked).expect("a track");
        vec!["track.add_track".to_string()]
    }
}

fn following() -> Following {
    Following { engine: offline(), tracks: 0 }
}

changes_conformance::suite!(following);

#[test]
fn a_metronome_switched_off_just_before_a_render_stays_off_after_it() {
    use transport::Transport as _;
    let engine = offline();
    use project::Project as _;
    // A song with something in it, so the render really runs: one MIDI item.
    let content = midi_item::MidiItem::new();
    engine
        .project
        .execute_all(vec![
            track::TrackAction::AddTrack {
                track: track::Track::new(track::TrackId(1), "Keys"),
            }
            .into(),
            item::ItemAction::AddItem {
                item: content.item(item::ItemId(1), track::TrackId(1), 0.0, 0.25),
            }
            .into(),
        ])
        .expect("a song");
    engine.transport.execute(SetMetronome { on: false }).expect("off");
    engine.render_song_wav().expect("a quarter second rendered");
    assert!(!engine.transport.sent().metronome, "what was asked is put back, not what a block had applied");
    engine.render_wav(512).expect("a block");
    assert!(!engine.transport.state().metronome, "and it's what plays");
}

/// The transport takes a play rate (varispeed), but the engine's item
/// players read a sample a frame: a rate other than 1 is refused, saying
/// why, rather than heard wrong; 1 is taken.
#[test]
fn a_play_rate_the_players_dont_follow_is_refused() {
    let engine = offline();
    let refused = engine.run(request(serde_json::json!({"action": "transport.set_play_rate", "rate": 2.0}))).unwrap_err();
    assert!(refused.to_string().contains("don't follow a play rate"), "{refused}");
    engine.run(request(serde_json::json!({"action": "transport.set_play_rate", "rate": 1.0}))).unwrap();
}

/// The owner's song (the golden session: 159 tracks, 25,491 items, 246
/// effect slots) opened in an engine made for 512 processors: it panicked
/// the app ("Full { capacity: 512 }"). The graph grows to fit, off the
/// device's thread, and is built whole: no fault; a block renders (its
/// media is offline: silence, but every player and effect runs).
#[test]
fn the_owners_song_opens_in_an_engine_made_for_fewer_processors() {
    let engine = studio_engine::start(studio_engine::Config {
        output: studio_engine::Output::Offline,
        capacity: 512,
        ..studio_engine::Config::default()
    })
    .unwrap();
    let folder = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("golden-open-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("unbreakable.json");
    std::fs::write(&path, serde_json::to_string(&*golden_session::project()).unwrap()).unwrap();
    engine.open(&path).expect("the song opens");
    assert_eq!(engine.graph_fault(), None, "the graph built whole");
    // Saved with 63 tracks monitoring unarmed: they open as they were (the
    // setting kept), and none is live: monitoring is an armed track's only.
    use project::Project as _;
    let state = engine.project.state();
    let monitoring_unarmed: Vec<_> = state
        .tracks
        .all()
        .iter()
        .map(|track| track.id)
        .filter(|id| state.mixer.strip(*id).monitoring != mixer::Monitoring::Off && !state.mixer.strip(*id).armed)
        .collect();
    assert_eq!(monitoring_unarmed.len(), 62, "kept as saved (63 before the second guide track left the session)");
    let live = engine.live_tracks();
    assert!(monitoring_unarmed.iter().all(|id| !live.contains(id)), "none of them live: {live:?}");
    assert!(engine.graph_capacity() > 512, "it grew: {}", engine.graph_capacity());
    let wav = engine.render_wav(512).expect("a block renders");
    assert!(!wav.is_empty());
    // Ours, made above.
    std::fs::remove_dir_all(&folder).unwrap();
}
