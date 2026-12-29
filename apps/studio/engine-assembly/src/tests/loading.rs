//! Opening a session reports what it's doing (`Engine::loading`): the
//! stages in order, each file and effect by name with its counts, and a
//! missing file or a plug-in that won't load as a problem while the load
//! goes on to the end.

use super::studio_parts;
use crate::{Config, Engine, Output};
use audio_item::AudioItem;
use effect_chains::{EffectsAction, Owner};
use item::{ItemAction, ItemId};
use loading::{ProblemKind, Stage, StageState};
use media::MediaStore as _;
use project::{Project, ProjectAction};
use signal::{Block, ChainAction, MAIN};
use track::{Track, TrackAction, TrackId};
use transport::Transport as _;

fn engine() -> Engine {
    studio_parts::start(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .expect("the offline output always opens")
}

pub(super) fn tone(path: &std::path::Path, frames: u32) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for n in 0..frames {
        writer.write_sample(((n as f32 * 0.05).sin() * 8_000.0) as i16).unwrap();
    }
    writer.finalize().unwrap();
}

fn effect(id: u64, effect: &str) -> Block {
    let processor = plugin_host::PluginId::parse(effect).expect("format:id");
    let mut block = Block::new(id.to_string(), signal::BlockKind::from_processor(&processor, String::new()));
    block.name = effect.into();
    block
}

/// A session in `folder`: "Vocals" playing Tone.wav through a reverb and a
/// plug-in this engine can't host, "Bass" playing a file that isn't there.
fn saved_song(folder: &std::path::Path) {
    std::fs::create_dir_all(folder.join("Media")).unwrap();
    tone(&folder.join("Media/Tone.wav"), 48_000);
    let making = engine();
    making.new_session(folder).unwrap();
    let mut actions: Vec<ProjectAction> = vec![
        TrackAction::AddTrack {
            track: Track::new(TrackId(1), "Vocals"),
        }
        .into(),
        TrackAction::AddTrack {
            track: Track::new(TrackId(2), "Bass"),
        }
        .into(),
        ItemAction::AddItem {
            item: AudioItem::new("Media/Tone.wav").item(ItemId(1), TrackId(1), 0.0, 1.0),
        }
        .into(),
        ItemAction::AddItem {
            item: AudioItem::new("Media/Gone.wav").item(ItemId(2), TrackId(2), 0.0, 1.0),
        }
        .into(),
    ];
    for block in [effect(10, "fts:reverb"), effect(11, "clap:com.example.not-here")] {
        actions.push(ProjectAction::Effects(EffectsAction {
            owner: Owner::Track(TrackId(1)),
            action: ChainAction::AddBlock {
                layer: MAIN.into(),
                block,
                at: None,
            },
        }));
    }
    making.project.execute_all(actions).unwrap();
    making.save().unwrap();
}

#[test]
fn opening_a_session_reports_each_file_and_effect_and_its_problems_to_the_end() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("My Song");
    saved_song(&folder);

    let engine = engine();
    assert!(engine.loading.progress().is_none(), "nothing loaded yet");
    engine.open(&folder).unwrap();
    // The load ends when its media, loaded in the background, is in.
    engine.wait_for_media();
    let progress = engine.loading.progress().expect("the open was a load");

    assert_eq!(progress.name, "My Song");
    assert!(progress.finished(), "the engine finished a load it began");
    assert_eq!(progress.fraction(), 1.0);
    assert_eq!(
        progress.stage(Stage::Instruments).state,
        StageState::Skipped,
        "no instruments in it"
    );
    for stage in Stage::ALL.into_iter().filter(|stage| *stage != Stage::Windows) {
        assert!(progress.stage(stage).state.over(), "{stage:?}");
    }
    assert_eq!(
        progress.stage(Stage::Windows).state,
        StageState::Waiting,
        "the windows are an app's"
    );
    let reading = progress.stage(Stage::Reading);
    assert!(reading.done == 1 && reading.bytes > 0, "the history read: {reading:?}");
    let media = progress.stage(Stage::Media);
    assert_eq!((media.done, media.total), (2, 2), "each file once: {media:?}");
    assert_eq!(
        media.bytes,
        std::fs::metadata(folder.join("Media/Tone.wav")).unwrap().len(),
        "the file there, by its size"
    );
    let effects = progress.stage(Stage::Effects);
    assert_eq!((effects.done, effects.total), (2, 2), "{effects:?}");

    let problems: Vec<(Stage, &str, ProblemKind)> = progress
        .problems
        .iter()
        .map(|(stage, problem)| (*stage, problem.item.as_str(), problem.kind))
        .collect();
    assert_eq!(
        problems,
        [
            (Stage::Effects, "clap:com.example.not-here on Vocals", ProblemKind::Unavailable),
            (Stage::Media, "Gone.wav", ProblemKind::Missing)
        ],
        "found and kept as they happened (a track's effects are made before its player loads); the load went on"
    );
}

/// The song opens and plays on; what was left out of it is named, with the
/// name that was probably meant.
#[test]
fn a_value_under_a_name_its_effect_doesnt_have_is_said_as_the_song_opens() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("My Song");
    let making = engine();
    making.new_session(&folder).unwrap();
    let mut limiter = effect(10, "fts:limiter");
    limiter.params.insert("gain_in".into(), 6.0);
    let actions = vec![
        TrackAction::AddTrack {
            track: Track::new(TrackId(1), "Drums"),
        }
        .into(),
        ProjectAction::Effects(EffectsAction {
            owner: Owner::Track(TrackId(1)),
            action: ChainAction::AddBlock {
                layer: MAIN.into(),
                block: limiter,
                at: None,
            },
        }),
    ];
    making.project.execute_all(actions).unwrap();
    making.save().unwrap();
    drop(making);

    let engine = engine();
    engine.open(&folder).unwrap();
    engine.wait_for_media();
    let progress = engine.loading.progress().expect("the open was a load");
    let [(stage, problem)] = progress.problems.as_slice() else {
        panic!("one thing to say: {:?}", progress.problems)
    };
    assert_eq!((*stage, problem.kind), (Stage::Effects, ProblemKind::Unreadable));
    assert!(problem.item.contains("Drums"), "{problem:?}");
    assert!(problem.why.contains("gain_in") && problem.why.contains("in_gain"), "{problem:?}");
}

/// A file's load ends a moment before the mix follows it, and following it
/// is what counts it. A load finished in that moment waits for it, so it's
/// never over with a file short. (The mix held here: the moment lasts.)
#[test]
fn a_load_finished_as_its_last_file_arrives_waits_until_it_is_followed() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(root.path().join("Media")).unwrap();
    tone(&root.path().join("Media/Tone.wav"), 48_000);
    let engine = engine();
    engine.new_session(root.path()).unwrap();
    engine.wait_for_media();
    engine.loading.begin("Song", loading::Opening::Session);
    {
        let _following_waits = engine.mix.lock().unwrap();
        assert_eq!(engine.media.load_later("Media/Tone.wav".into()), media::Loading::Pending);
        assert!(engine.media.wait_loaded(std::time::Duration::from_secs(30)), "loaded");
        engine.loading.finish();
        assert!(!engine.loading.progress().unwrap().finished(), "the file isn't followed yet");
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !engine.loading.progress().unwrap().finished() {
        assert!(std::time::Instant::now() < deadline, "never over: {:?}", engine.loading.progress());
        std::thread::yield_now();
    }
}

#[test]
fn a_load_the_app_began_is_the_apps_to_finish() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("Song");
    saved_song(&folder);
    let engine = engine();
    engine.loading.begin("Song", loading::Opening::Session);
    engine.open(&folder).unwrap();
    // Its media, loaded in the background, in: the engine's stages done.
    engine.wait_for_media();
    let progress = engine.loading.progress().unwrap();
    assert!(!progress.finished(), "the windows are still the app's to open");
    assert_eq!(progress.stage(Stage::Media).state, StageState::Done, "the engine's stages are done");
    engine.loading.finish();
    assert!(engine.loading.progress().unwrap().finished());
}

#[test]
fn anyone_reads_the_load_as_an_action() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("Song");
    saved_song(&folder);
    let engine = engine();
    let read = |engine: &Engine| {
        let action: actions::Action =
            serde_json::from_value(serde_json::json!({"contract": "read", "action": "get_load"})).expect("read.get_load by name");
        engine
            .run(actions::Request {
                by: session::Author::LOCAL,
                action,
            })
            .expect("served")
            .expect("answered")
    };
    assert_eq!(read(&engine), serde_json::Value::Null, "nothing opened yet");
    engine.open(&folder).unwrap();
    // The load ends when its media, loaded in the background, is in.
    engine.wait_for_media();
    let progress: loading::Progress = serde_json::from_value(read(&engine)).expect("a loading::Progress");
    assert_eq!(progress, engine.loading.progress().unwrap());
    assert!(progress.finished() && progress.stage(Stage::Media).done == 2);
}

/// An item stretched by another file's sound (its guide, which no item
/// plays) asks for it only once its own is here: a render waits for both,
/// so it's the same just opened and opened long ago.
#[test]
fn a_render_waits_for_a_stretched_items_guide_too() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("Guided");
    std::fs::create_dir_all(folder.join("Media")).unwrap();
    tone(&folder.join("Media/Close.wav"), 48_000);
    tone(&folder.join("Media/Room.wav"), 47_000);
    let making = engine();
    making.new_session(&folder).unwrap();
    let mut audio = AudioItem::new("Media/Close.wav");
    audio.guide = Some(audio_item::Guide {
        source: "Media/Room.wav".into(),
        later: 0.0,
    });
    let mut item = audio.item(ItemId(1), TrackId(1), 0.0, 1.2);
    (item.rate, item.preserve_pitch) = (0.8, true);
    making
        .project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Close"),
            }
            .into(),
            ItemAction::AddItem { item }.into(),
        ])
        .unwrap();
    making.save().unwrap();
    drop(making);

    let render = |settled: bool| {
        let engine = engine();
        engine.open(&folder).unwrap();
        if settled {
            engine.wait_for_media();
        }
        engine.transport.execute(transport::TransportAction::Play).unwrap();
        engine.render_wav(24_000).unwrap()
    };
    let (cold, settled) = (render(false), render(true));
    let sounds = |wav: &[u8]| {
        let mut reader = hound::WavReader::new(wav).unwrap();
        match reader.spec().sample_format {
            hound::SampleFormat::Float => reader.samples::<f32>().any(|sample| sample.unwrap().abs() > 0.01),
            hound::SampleFormat::Int => reader.samples::<i32>().any(|sample| sample.unwrap().abs() > 100),
        }
    };
    assert!(sounds(&cold), "it isn't silent");
    assert!(cold == settled, "and starts as it always does");
}

#[test]
fn opening_requests_only_the_first_audio_and_render_restores_the_rest() {
    let engine = engine();
    let root = tempfile::tempdir().unwrap();
    engine.new_session(root.path()).unwrap();
    // Offline engines don't opt in. Exercise the same handover without
    // starting a device or relying on worker timing.
    engine.open_at_playhead();
    assert!(engine.mix.lock().unwrap().opening_at.is_none());
    engine.peak_builder.paused.store(true, std::sync::atomic::Ordering::Release);
    engine.mix.lock().unwrap().opening_at = Some(0.0);
    let mut actions: Vec<ProjectAction> = vec![
        TrackAction::AddTrack {
            track: Track::new(TrackId(1), "First"),
        }
        .into(),
    ];
    for (id, name, start) in [(1, "now.wav", 0.0), (2, "later.wav", 5.0)] {
        tone(&root.path().join(name), 4800);
        actions.push(
            ItemAction::AddItem {
                item: AudioItem::new(name).item(ItemId(id), TrackId(1), start, 0.1),
            }
            .into(),
        );
    }
    engine.project.execute_all(actions).unwrap();
    assert!(engine.media.audio(media::MediaId("later.wav".into())).is_none());
    assert!(engine.media.wait_loaded(std::time::Duration::from_secs(5)));
    assert!(engine.media.audio(media::MediaId("now.wav".into())).is_some());
    assert!(engine.media.audio(media::MediaId("later.wav".into())).is_none());
    engine.wait_for_media();
    assert!(engine.media.audio(media::MediaId("later.wav".into())).is_some());
}

#[test]
fn opening_seek_puts_the_destination_before_the_remaining_tracks() {
    let engine = engine();
    let root = tempfile::tempdir().unwrap();
    engine.new_session(root.path()).unwrap();
    engine.peak_builder.paused.store(true, std::sync::atomic::Ordering::Release);
    engine.mix.lock().unwrap().opening_at = Some(0.);
    let mut actions: Vec<ProjectAction> = vec![];
    for (id, name, start) in [(1, "last.wav", 120.), (2, "near.wav", 64.), (3, "target.wav", 60.)] {
        let track = TrackId(id);
        tone(&root.path().join(name), 4800);
        actions.push(
            TrackAction::AddTrack {
                track: Track::new(track, name),
            }
            .into(),
        );
        actions.push(
            ItemAction::AddItem {
                item: AudioItem::new(name).item(ItemId(id), track, start, 0.1),
            }
            .into(),
        );
    }
    engine.project.execute_all(actions).unwrap();
    let heard = |name: &str| engine.media.audio(media::MediaId(name.into())).is_some();
    assert!(!heard("target.wav"));
    engine.mix.lock().unwrap().prioritize(60., &engine.streamed.0);
    assert!(engine.media.wait_loaded(std::time::Duration::from_secs(5)));
    assert!(heard("target.wav"));
    assert!(!heard("near.wav") && !heard("last.wav"));
    assert!(engine.mix.lock().unwrap().next_audio());
    assert!(engine.media.wait_loaded(std::time::Duration::from_secs(5)));
    assert!(heard("near.wav"));
    assert!(!heard("last.wav"));
    engine.wait_for_media();
    assert!(heard("last.wav"));
    assert!(!engine.peak_builder.paused.load(std::sync::atomic::Ordering::Acquire));
}

/// A song in `folder`: a track with "now.wav" at its start and one with
/// "later.wav" five seconds in.
fn song_of_two(folder: &std::path::Path) {
    let making = engine();
    making.new_session(folder).unwrap();
    let mut actions: Vec<ProjectAction> = Vec::new();
    for (id, name, start) in [(1, "now.wav", 0.0), (2, "later.wav", 5.0)] {
        tone(&folder.join(name), 4800);
        let track = TrackId(id);
        actions.push(
            TrackAction::AddTrack {
                track: Track::new(track, name),
            }
            .into(),
        );
        let item = AudioItem::new(name).item(ItemId(id), track, start, 0.1);
        actions.push(ItemAction::AddItem { item }.into());
    }
    making.project.execute_all(actions).unwrap();
    making.save().unwrap();
}

/// An engine that opens songs as one with a sound card does.
fn live_engine() -> std::sync::Arc<Engine> {
    let engine = engine();
    engine.mix.lock().unwrap().rendering = effect_making::Rendering::Live;
    std::sync::Arc::new(engine)
}

/// Opening a big song in a running window held it for 12 to 98 s: the whole
/// of it was made to play, every file opened, before the window had any.
#[test]
fn a_song_opened_in_a_window_is_the_windows_before_anything_plays_it() {
    let root = tempfile::tempdir().unwrap();
    let song = root.path().join("Song");
    std::fs::create_dir(&song).unwrap();
    song_of_two(&song);
    let engine = live_engine();
    let (send, given) = std::sync::mpsc::channel();
    let its = std::sync::Arc::downgrade(&engine);
    let in_place = Box::new(move || {
        let engine = its.upgrade().unwrap();
        let copy = engine.for_window(1234).expect("the window's own copy");
        let mix = engine.mix.lock().unwrap();
        send.send((copy.state().items.all().len(), mix.players.len(), engine.media.loads_ended()))
            .unwrap();
    });
    engine.open_song_in_window(&song, in_place).unwrap();
    assert_eq!(given.try_recv().unwrap(), (2, 0, 0), "both items, no player and no file yet");
    assert!(given.try_recv().is_err(), "given once");
    // Whoever renders still waits for all of it.
    engine.wait_for_media();
    for name in ["now.wav", "later.wav"] {
        assert!(engine.media.audio(media::MediaId(name.into())).is_some(), "{name}");
    }
    assert!(!engine.peak_builder.paused.load(std::sync::atomic::Ordering::Acquire));
}

/// The rest of the audio is still to come while its players haven't asked
/// for it: the load isn't over, and says so.
#[test]
fn a_load_is_not_over_while_the_rest_of_the_song_is_held_back() {
    use jobs::Jobs as _;
    let root = tempfile::tempdir().unwrap();
    let song = root.path().join("Song");
    std::fs::create_dir(&song).unwrap();
    song_of_two(&song);
    let engine = live_engine();
    engine.loading.begin("Song", loading::Opening::Session);
    // As a window opens it, its last step still to come.
    engine.open_path(&song, true, Some(Box::new(|| ()))).unwrap();
    engine.loading.finish();
    assert!(engine.media.wait_loaded(std::time::Duration::from_secs(5)));
    assert!(engine.loading.loading(), "\"later.wav\" hasn't been asked for");
    let told = |engine: &Engine| engine.jobs.list().iter().any(|job| job.label == crate::LOADING_AUDIO);
    assert!(told(&engine), "and the status line says it's loading");
    engine.wait_for_media();
    assert!(!engine.loading.loading() && !told(&engine), "all in");
    let load = engine.loading.progress().unwrap();
    assert_eq!((load.stage(Stage::Media).done, load.stage(Stage::Media).total), (2, 2));
}

/// Another song opened while the rest of one is still being given: that
/// one's thread doesn't give the new one's.
#[test]
fn what_is_left_of_the_last_song_is_dropped_as_the_next_one_opens() {
    let root = tempfile::tempdir().unwrap();
    let engine = live_engine();
    let songs = ["One", "Two"].map(|name| root.path().join(name));
    for song in &songs {
        std::fs::create_dir(song).unwrap();
        song_of_two(song);
        engine.open_path(song, true, Some(Box::new(|| ()))).unwrap();
        let mix = engine.mix.lock().unwrap();
        assert_eq!(
            mix.remaining.pending.keys().collect::<Vec<_>>(),
            [&TrackId(2)],
            "{}",
            song.display()
        );
    }
    let first = engine.mix.lock().unwrap().opening - 1;
    engine.give_remaining(first);
    assert_eq!(engine.mix.lock().unwrap().remaining.pending.len(), 1, "still the second's to give");
    engine.finish_opening();
    assert!(engine.mix.lock().unwrap().remaining.pending.is_empty());
}

/// Playing 25 s into one song and opening another left the new one at 0:25.
#[test]
fn another_song_opens_at_its_start_and_the_same_one_where_it_was() {
    let root = tempfile::tempdir().unwrap();
    let engine = std::sync::Arc::new(engine());
    let [one, two] = ["One", "Two"].map(|name| root.path().join(name));
    for song in [&one, &two] {
        std::fs::create_dir(song).unwrap();
        song_of_two(song);
    }
    let open = |song: &std::path::Path| engine.open_song_in_window(song, Box::new(|| ()));
    open(&one).unwrap();
    engine
        .transport
        .execute(transport::TransportAction::Seek { seconds: 25.0 })
        .unwrap();
    engine.render_wav(512).unwrap();
    open(&root.path().join("Gone.rpp")).unwrap_err();
    assert!((engine.playhead() - 25.0).abs() < 0.1, "not opened: {}", engine.playhead());
    open(&one).unwrap();
    assert!((engine.playhead() - 25.0).abs() < 0.1, "the same song again: {}", engine.playhead());
    open(&two).unwrap();
    engine.render_wav(512).unwrap();
    assert!(engine.playhead() < 0.1, "{}", engine.playhead());
}
