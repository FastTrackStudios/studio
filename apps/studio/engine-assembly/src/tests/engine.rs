//! The assembly's test: the engine starts on the offline output, every
//! processor is in the graph with all its parts (its name, its meter, its
//! latency, its input connected), and it plays a click on the beat.

use super::studio_parts;
use crate::{Config, Engine, Output, RenderError};
use time::SampleRate;
use transport::{Transport, TransportAction::*};

fn offline() -> Engine {
    studio_parts::start(Config {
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
        [
            "graph",
            "transport",
            "metronome",
            "track fader",
            "strip meter",
            "recorder",
            "outlet",
            "wake-up lateness"
        ],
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
    use crate::EngineAction;
    use item::ItemId;
    use midi_item::{MidiItem, MidiItemAction, NewNote, Note, NoteId};
    use project::{HistoryAction, Project, ProjectAction};
    use track::{Track, TrackAction, TrackId};
    let engine = offline();
    let project = |action: ProjectAction| engine.execute(EngineAction::Project(action)).expect("allowed");
    project(
        TrackAction::AddTrack {
            track: Track::new(TrackId(1), "Keys"),
        }
        .into(),
    );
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
    let content = |engine: &crate::Engine| MidiItem::of(engine.project.state().items.get(ItemId(1)).expect("the item")).expect("MIDI");
    assert_eq!(content(&engine).notes.get(&NoteId(1)), Some(&note));
    // Refused by the MIDI contract's own rule: no such item.
    assert!(
        engine
            .execute(EngineAction::MidiItem(MidiItemAction::RemoveNotes {
                id: ItemId(9),
                notes: vec![NoteId(1)].into()
            }))
            .is_err()
    );
    project(ProjectAction::History(HistoryAction::Undo));
    assert!(content(&engine).notes.is_empty(), "one undo takes the edit back");
}

#[test]
fn lighting_runs_by_name_the_show_in_the_project_and_a_lighting_item_as_its_data() {
    use crate::EngineAction;
    use item::ItemId;
    use lighting_item::{Clip, ClipContent, ClipId, Lane, LaneId, LightingItem};
    use project::{Project, ProjectAction};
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
        clips: [(
            ClipId(1),
            Clip::new(ClipId(1), LaneId(1), 0.0, 4.0, ClipContent::Look { look: "warm".into() }),
        )]
        .into(),
    };
    let item = timeline.item(ItemId(1), TrackId(1), 0.0, 2.0);
    engine
        .execute(EngineAction::Project(item::ItemAction::AddItem { item }.into()))
        .expect("a lighting item");
    let muted = serde_json::json!({"action": "edit_lighting", "id": 1, "edit": {"edit": "set_lane_muted", "lane": 1, "muted": true}});
    assert_eq!(run(muted), Ok(None));
    let data = engine.project.state().items.get(ItemId(1)).expect("the item").data.clone();
    assert!(LightingItem::from_data(&data).expect("still lighting").lanes[0].muted);
}

#[test]
fn a_tracks_effects_read_as_its_signal_chain() {
    use crate::EngineAction;
    use project::ProjectAction;
    use track::{Track, TrackAction, TrackId};
    let engine = offline();
    let run = |json: serde_json::Value| {
        let body: action_call::Value = serde_json::from_value(json).expect("a body");
        engine.run(actions::Request::from_value(body).expect("a request"))
    };
    engine
        .execute(EngineAction::Project(ProjectAction::from(TrackAction::AddTrack {
            track: Track::new(TrackId(1), "Vocal"),
        })))
        .expect("a track");
    let processor = plugin_host::PluginId::parse("clap:fts.eq").unwrap();
    let mut block = signal::Block::new("7", signal::BlockKind::from_processor(&processor, String::new()));
    block.name = "EQ".into();
    let action = signal::ChainAction::AddBlock {
        layer: signal::MAIN.into(),
        block,
        at: None,
    };
    let owner = effect_chains::Owner::Track(TrackId(1));
    engine
        .execute(EngineAction::Project(ProjectAction::Effects(effect_chains::EffectsAction {
            owner,
            action,
        })))
        .expect("an effect");
    let chain = run(serde_json::json!({"action": "get_chain", "owner": {"track": 1}}))
        .expect("served")
        .expect("an answer");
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
    let tracks = |engine: &crate::Engine| engine.project.state().tracks.all().len();
    let two = serde_json::json!([
        {"action": "add_track", "track": {"id": 1, "name": "Kick"}},
        {"action": "add_track", "track": {"id": 2, "name": "Snare"}},
        {"action": "set_volume", "id": 2, "gain": 0.5}
    ]);
    let revision = engine
        .run_batch(batch(serde_json::json!({"actions": two, "label": "Kit"})))
        .expect("all three");
    assert_eq!(tracks(&engine), 2);
    let refused = engine.run_batch(batch(serde_json::json!({"actions": [
        {"action": "add_track", "track": {"id": 3, "name": "Tom"}},
        {"action": "set_volume", "id": 9, "gain": 0.5}
    ]})));
    assert!(matches!(refused, Err(actions::BatchError::Refused { step: 1, .. })), "{refused:?}");
    assert_eq!(tracks(&engine), 2, "none of a refused batch is applied");
    let stale = engine.run_batch(batch(
        serde_json::json!({"actions": [{"action": "set_volume", "id": 2, "gain": 0.7}], "if_revision": revision}),
    ));
    assert!(
        matches!(stale, Err(actions::BatchError::Stale { .. })),
        "the document moved on since"
    );
    engine.run(request(serde_json::json!({"action": "undo"}))).expect("undo");
    assert_eq!(tracks(&engine), 0, "one undo takes the whole batch back");
    let since = engine
        .run(request(serde_json::json!({"action": "changes_since", "since": revision})))
        .expect("served")
        .expect("an answer");
    let names: Vec<&str> = since["actions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["track.add_track", "track.add_track", "mixer.set_volume", "history.undo"]);
}

/// The rule holds for whoever asks: one action or a batch, judged by where
/// the batch leaves the song.
#[test]
fn nobody_gives_a_song_two_starts_or_lays_sections_over_each_other() {
    use project::Project;
    let engine = offline();
    let section = |id: u64, start: f64, end: f64, name: &str| serde_json::json!({"action": "add_region", "region": {"id": id, "start": start, "end": end, "name": name, "lane": 1}});
    let bounds = |id: u64, start: f64, end: f64| serde_json::json!({"action": "set_region_bounds", "id": id, "start": start, "end": end});
    engine
        .run_batch(batch(serde_json::json!({"actions": [
            {"action": "add_marker", "marker": {"id": 1, "at": 0.0, "name": "SONGSTART"}},
            {"action": "add_marker", "marker": {"id": 2, "at": 4.0, "name": "Lead"}},
            section(3, 0.0, 8.0, "VS 1"),
            section(4, 8.0, 16.0, "CH 1"),
        ]})))
        .expect("a song");
    let marks = |engine: &crate::Engine| engine.project.state().marks.clone();
    let before = marks(&engine);
    let two = engine.run(request(
        serde_json::json!({"action": "rename_marker", "id": 2, "name": "SONGSTART"}),
    ));
    assert!(two.is_err(), "a second start: {two:?}");
    assert!(engine.run(request(bounds(3, 0.0, 9.0))).is_err(), "over the chorus");
    let late = engine.run_batch(batch(serde_json::json!({"actions": [bounds(4, 9.0, 16.0), bounds(3, 0.0, 10.0)]})));
    assert!(late.is_err(), "a batch that leaves them over each other: {late:?}");
    assert_eq!(marks(&engine), before, "none of it was done");
    engine
        .run_batch(batch(serde_json::json!({"actions": [bounds(3, 0.0, 10.0), bounds(4, 10.0, 16.0)]})))
        .expect("the edge they share");

    let colour = |engine: &crate::Engine| marks(engine).region(marker::MarkId(3)).expect("there").color;
    let verse = colour(&engine);
    assert!(verse.is_some(), "a verse has its kind's colour");
    let rename = |name: &str| request(serde_json::json!({"action": "rename_region", "id": 3, "name": name}));
    engine.run(rename("BR")).expect("renamed");
    assert_ne!(colour(&engine), verse, "a bridge has another");
    engine.run(request(serde_json::json!({"action": "undo"}))).expect("undo");
    assert_eq!(
        (colour(&engine), marks(&engine).region(marker::MarkId(3)).unwrap().name.as_str()),
        (verse, "VS 1"),
        "one step"
    );
}

struct Following {
    engine: crate::Engine,
    tracks: u64,
}

impl changes_conformance::Rig for Following {
    type Changes = crate::Engine;

    fn changes(&self) -> &crate::Engine {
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
    Following {
        engine: offline(),
        tracks: 0,
    }
}

changes_conformance::suite!(following);

/// An old project clicked at its owner on Play: a song from a file is heard
/// as it is until the metronome is turned on.
#[test]
fn a_song_opened_or_imported_starts_without_the_metronome() {
    use project::Project as _;
    let root = tempfile::tempdir().expect("a folder");
    let engine = offline();
    let on = || engine.transport.sent().metronome;
    let [river, shore, more] = ["River", "Shore", "More"].map(|name| root.path().join(name));
    engine.new_session(&river).expect("a new song");
    let track = track::Track::new(track::TrackId(1), "Keys");
    engine
        .project
        .execute(track::TrackAction::AddTrack { track }.into())
        .expect("a track");
    engine.save().expect("saved");
    engine.new_session(&shore).expect("a new song");
    assert!(on(), "a new song: on, as ever");
    engine.open(&root.path().join("Nowhere")).map(drop).expect_err("no song there");
    assert!(on(), "what didn't open changes nothing");

    engine.open(&river).expect("opens");
    assert!(!on(), "opened");
    engine.transport.execute(SetMetronome { on: true }).expect("on");
    engine.open(&river).expect("opens");
    assert!(on(), "the song open already keeps it");
    engine.new_session(&more).expect("a new song");
    assert!(on(), "a new song again");

    let old = root.path().join("Old.json");
    std::fs::write(&old, serde_json::to_string(&engine.project.state()).expect("text")).expect("a file");
    engine.open_song_file(&old).map(drop).expect("imports");
    assert!(!on(), "imported");
}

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
    assert!(
        !engine.transport.sent().metronome,
        "what was asked is put back, not what a block had applied"
    );
    engine.render_wav(512).expect("a block");
    assert!(!engine.transport.state().metronome, "and it's what plays");
}

/// The engine plays a play rate (varispeed: the item players read through
/// a sinc, `audio-item-player`'s `varispeed`): a rate in range is taken,
/// one outside it is refused, saying why, and 1 is taken back.
#[test]
fn a_play_rate_in_range_is_taken_and_one_outside_is_refused() {
    let engine = offline();
    engine
        .run(request(serde_json::json!({"action": "transport.set_play_rate", "rate": 2.0})))
        .unwrap();
    assert_eq!(engine.transport.sent().play_rate, 2.0);
    let refused = engine
        .run(request(serde_json::json!({"action": "transport.set_play_rate", "rate": 8.0})))
        .unwrap_err();
    assert!(refused.to_string().contains("is outside"), "{refused}");
    engine
        .run(request(serde_json::json!({"action": "transport.set_play_rate", "rate": 1.0})))
        .unwrap();
    assert_eq!(engine.transport.sent().play_rate, 1.0);
}

/// Pitch preserved: the recordings' players stretch from then on, and stop
/// when it's let go of.
#[test]
fn preserving_pitch_has_the_recordings_stretch() {
    let engine = offline();
    let stretches = || engine.mix.lock().unwrap().keep_pitch.stretches();
    let ask = |on: bool| {
        engine
            .run(request(
                serde_json::json!({"action": "transport.set_play_preserve_pitch", "on": on}),
            ))
            .unwrap();
    };
    assert!(!stretches() && !engine.transport.sent().preserve_pitch);
    ask(true);
    assert!(stretches() && engine.transport.sent().preserve_pitch);
    // A leader chased and let go of leaves it as it was asked.
    engine.chase(true);
    engine.chase(false);
    assert!(stretches());
    ask(false);
    assert!(!stretches() && !engine.transport.sent().preserve_pitch);
}

/// The owner's song (the golden session: 159 tracks, 25,491 items, 246
/// effect slots) opened in an engine made for 512 processors: it panicked
/// the app ("Full { capacity: 512 }"). The graph grows to fit, off the
/// device's thread, and is built whole: no fault; a block renders (its
/// media is offline: silence, but every player and effect runs).
#[test]
fn the_owners_song_opens_in_an_engine_made_for_fewer_processors() {
    let engine = studio_parts::start(crate::Config {
        output: crate::Output::Offline,
        capacity: 512,
        ..crate::Config::default()
    })
    .unwrap();
    let folder = std::path::PathBuf::from(crate::tests::target_tmpdir()).join(format!("golden-open-{}", std::process::id()));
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
    assert_eq!(
        monitoring_unarmed.len(),
        62,
        "kept as saved (63 before the second guide track left the session)"
    );
    let live = engine.live_tracks();
    assert!(
        monitoring_unarmed.iter().all(|id| !live.contains(id)),
        "none of them live: {live:?}"
    );
    assert!(engine.graph_capacity() > 512, "it grew: {}", engine.graph_capacity());
    let wav = engine.render_wav(512).expect("a block renders");
    assert!(!wav.is_empty());
    // Ours, made above.
    std::fs::remove_dir_all(&folder).unwrap();
}

/// Where clicks start, and whether each is a bar's first beat (its second
/// sample is the accent's): loud after silence.
fn clicks(left: &[f32]) -> Vec<(usize, bool)> {
    let length = (metronome::SECONDS * 48_000.0) as usize;
    let accent = metronome::click_sample(1, length, metronome::ACCENT_PITCH, SampleRate::constant(48_000));
    onsets(left).into_iter().map(|n| (n, left.get(n + 1) == Some(&accent))).collect()
}

/// Play `seconds` from `from` and give the clicks heard, as frames of the
/// timeline.
fn clicks_from(engine: &Engine, from: f64, seconds: f64) -> Vec<(i64, bool)> {
    engine.transport.execute(Seek { seconds: from }).unwrap();
    engine.transport.execute(Play).unwrap();
    let played = left(engine.render_wav((seconds * 48_000.0) as u64).unwrap());
    engine.transport.execute(Stop).unwrap();
    let start = (from * 48_000.0).round() as i64;
    clicks(&played).into_iter().map(|(n, accent)| (start + n as i64, accent)).collect()
}

/// The golden session's click is on its beats (#1146): it clicked at the
/// transport's 120 bpm over a song at 160 that goes to 120 and through 3/4,
/// 2/4 and 6/8 to 77. Opened as a session holding only its tempo map (its
/// parts would sound over the click), played offline from the start and
/// across every change: each click within a sample of the tempo map's own
/// time for that beat (bar by bar, beat by beat, in each bar's meter, eighths
/// in 6/8), a bar's first beat accented, none missing or extra. The
/// transport's own tempo is the song's opening one (its delays, plug-ins
/// and MIDI clock read it); the click follows the whole map.
#[test]
fn the_golden_sessions_click_lands_on_its_beats() {
    use tempo_map::BarPosition;
    use time::Seconds;
    let tempo = golden_session::project().tempo.clone();
    assert!(tempo.points().len() >= 8, "the golden session's tempo map: {tempo:?}");
    let engine = offline();
    let folder = std::path::PathBuf::from(crate::tests::target_tmpdir()).join(format!("golden-click-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("tempo.json");
    let song = project::ProjectState {
        tempo: tempo.clone(),
        ..project::ProjectState::default()
    };
    std::fs::write(&path, serde_json::to_string(&song).unwrap()).unwrap();
    engine.open(&path).expect("the session opens");
    // A song opened starts without the metronome: turned on, as a person does.
    engine.transport.execute(SetMetronome { on: true }).expect("the click on");
    assert_eq!(
        engine.transport.sent().bpm,
        tempo.tempo_at(Seconds(0.0)),
        "the transport's tempo is the song's"
    );

    // Every beat of the map, as (time in frames, downbeat), up to 360 s.
    let mut beats = Vec::new();
    for bar in 1.. {
        let downbeat = tempo
            .seconds_at_bar(BarPosition {
                bar,
                beat: 1,
                fraction: 0.0,
            })
            .0;
        if downbeat > 360.0 {
            break;
        }
        let next = tempo
            .seconds_at_bar(BarPosition {
                bar: bar + 1,
                beat: 1,
                fraction: 0.0,
            })
            .0;
        let signature = tempo.signature_at(Seconds(downbeat + 1e-6));
        for beat in 1..=signature.numerator as i32 {
            let at = tempo.seconds_at_bar(BarPosition { bar, beat, fraction: 0.0 }).0;
            assert!(at < next, "bar {bar} holds {} beats", signature.numerator);
            beats.push((at * 48_000.0, beat == 1));
        }
    }
    for (from, seconds) in [(0.0, 8.0), (276.0, 80.0)] {
        let (start, end) = (from * 48_000.0, (from + seconds) * 48_000.0);
        let wanted: Vec<&(f64, bool)> = beats.iter().filter(|(at, _)| *at >= start - 1.0 && at.ceil() < end).collect();
        let heard = clicks_from(&engine, from, seconds);
        assert_eq!(heard.len(), wanted.len(), "from {from} s: heard {heard:?}");
        for ((frame, accent), (at, downbeat)) in heard.iter().zip(wanted) {
            let late = *frame as f64 - at;
            assert!(
                (0.0..1.0).contains(&late),
                "a click {late} frames from its beat at {} s",
                at / 48_000.0
            );
            assert_eq!(accent, downbeat, "the accent at {} s", at / 48_000.0);
        }
    }
    // The 6/8 bars (286.5 s to 291 s at 120): six eighths a bar, 12,000 frames apart.
    let six_eight: Vec<(i64, bool)> = clicks_from(&engine, 286.5, 4.5);
    assert_eq!(six_eight.len(), 18);
    assert!(six_eight.windows(2).all(|pair| pair[1].0 - pair[0].0 == 12_000), "{six_eight:?}");
    assert_eq!(six_eight.iter().filter(|(_, accent)| *accent).count(), 3);
    std::fs::remove_dir_all(&folder).unwrap();
}

/// The song's opening time signature is the transport's (what plug-ins
/// read), and follows an edit to it.
#[test]
fn the_songs_meter_is_the_transports() {
    use project::Project as _;
    let engine = offline();
    assert_eq!(engine.transport.sent().meter, transport::Meter::COMMON);
    let six_eight = tempo_map::TimeSignature {
        numerator: 6,
        denominator: 8,
    };
    engine
        .project
        .execute_all(vec![tempo_map::TempoAction::SetSongSignature { signature: six_eight }.into()])
        .expect("a meter of 6/8");
    assert_eq!(
        engine.transport.sent().meter,
        transport::Meter {
            numerator: 6,
            denominator: 8
        }
    );
}

/// An edit to the tempo map is the click's from the next block: the song's
/// tempo set to 90, a beat every 32,000 frames.
#[test]
fn a_tempo_map_edit_moves_the_click() {
    use project::Project as _;
    let engine = offline();
    assert_eq!(clicks_from(&engine, 0.0, 1.5), [(0, true), (24_000, false), (48_000, false)]);
    engine
        .project
        .execute_all(vec![tempo_map::TempoAction::SetSongTempo { bpm: 90.0 }.into()])
        .expect("a tempo of 90");
    assert_eq!(clicks_from(&engine, 0.0, 1.5), [(0, true), (32_000, false), (64_000, false)]);
}

/// Read at one revision and run at a later one: refused only when what it
/// changes was changed since, by the engine or by hand in a window.
#[test]
fn a_stale_outcome_is_refused_only_when_its_scope_changed() {
    use project::Project;
    let engine = offline();
    let run = |action: serde_json::Value| engine.run(request(action)).expect("served");
    let next = || {
        let happened = run(serde_json::json!({"action": "changes_since"})).expect("an answer");
        happened["next"].as_u64().expect("a revision")
    };
    let level = |id: u64, gain: f64, at: u64| {
        engine.run_batch(batch(
            serde_json::json!({"actions": [{"action": "set_volume", "id": id, "gain": gain}], "if_revision": at}),
        ))
    };
    let gain = |id: u64| engine.project.state().mixer.strip(track::TrackId(id)).gain;
    for (id, name) in [(1, "Kick"), (2, "Snare")] {
        run(serde_json::json!({"action": "add_track", "track": {"id": id, "name": name}}));
    }
    let read_at = next();
    run(serde_json::json!({"action": "set_volume", "id": 2, "gain": 0.5}));
    level(1, 0.8, read_at).expect("the other track was changed, not this one");
    let refused = level(2, 0.9, read_at).expect_err("this one was");
    let actions::BatchError::Stale { expected, changed, .. } = &refused else {
        panic!("{refused:?}");
    };
    assert_eq!(*expected, read_at);
    assert!(changed.iter().any(|thing| thing.contains('2')), "{changed:?}");
    assert_eq!((gain(1), gain(2)), (0.8, 0.5));

    // By hand, in a window: made on its copy, then told.
    let read_at = next();
    let by_hand = mixer::MixerAction::SetVolume {
        id: track::TrackId(1).into(),
        gain: 0.3,
    };
    engine.project.execute(by_hand.into()).expect("a step");
    let version = sync::SharedDocument::version(&engine.session);
    engine.tell_step(
        session::Author {
            person: session::PersonId(7),
            device: session::DeviceId(1),
        },
        &version,
        history::NewStep {
            label: "Kick: volume".into(),
            ..history::NewStep::default()
        },
    );
    assert!(level(1, 1.0, read_at).is_err(), "the hand's level stays");
    level(2, 0.6, read_at).expect("not what the hand changed");
    assert_eq!((gain(1), gain(2)), (0.3, 0.6));
    // From before anything kept: read again.
    let refused = level(2, 0.1, 0).expect_err("no such revision");
    assert!(refused.to_string().contains("read it again"), "{refused}");
}
