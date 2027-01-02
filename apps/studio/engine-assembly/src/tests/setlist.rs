//! A setlist played through the assembly, offline: three tiny session
//! folders made here, song 1 rendered into song 2 (roll-on on by default), the
//! hand-over on exactly the frame song 1 ends; then go to song 3; the
//! engine says which song is current throughout.

mod called;
mod held;
mod live;
mod locked;
mod logged;
mod packaged;
mod recorded;
mod three_songs;
mod within;

use super::studio_parts;
use std::path::{Path, PathBuf};

use crate::{Config, Engine, EngineAction, Output};
use setlist::{Details, EntryId, PerformAction, Piece, SetPerformer, SetlistAction, SetlistId, SetlistStore};
use setlist_files::Folders;
use song::SongId;
use time::SampleRate;
use transport::TransportAction;

const RATE: u32 = 48_000;
/// Each song is half a second: song 1 ends on frame 24,000.
const SONG: u32 = RATE / 2;

/// Song `n`'s one sample value, all through it.
fn level(n: u32) -> f32 {
    n as f32 / 8.0
}

fn write_wav(path: &Path, value: f32, frames: u32) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for _ in 0..frames {
        writer.write_sample(value).unwrap();
    }
    writer.finalize().unwrap();
}

fn engine() -> Engine {
    engine_hosting(None)
}

/// [`engine`], hosting plug-ins with `hosting`.
fn engine_hosting(hosting: Option<effect_making::Hosting>) -> Engine {
    let config = Config {
        output: Output::Offline,
        block_frames: 256,
        rate: SampleRate::constant(RATE),
        ..Config::default()
    };
    let engine = match hosting {
        Some(hosting) => studio_parts::start_hosting(config, Some(hosting)),
        None => studio_parts::start(config),
    }
    .unwrap();
    engine
        .execute(EngineAction::Transport(TransportAction::SetMetronome { on: false }))
        .unwrap();
    engine
}

/// `Songs/Song <n>/`: a session holding one track and one item, its own
/// media (a constant `level(n)`), made and saved through the engine.
fn make_song(engine: &Engine, songs: &Path, n: u32) -> PathBuf {
    make_song_named(engine, songs, n, &format!("Song {n}"), &format!("Song {n}"))
}

/// [`make_song`], in `Songs/<name>/`, its one track called `track`.
fn make_song_named(engine: &Engine, songs: &Path, n: u32, name: &str, track: &str) -> PathBuf {
    let folder = songs.join(name);
    engine.new_session(&folder).unwrap();
    let media = format!("Media/song{n}.wav");
    write_wav(&folder.join(&media), level(n), SONG);
    let description = folder.join("song.json");
    std::fs::write(
        &description,
        format!(
            r#"{{"tracks": [{{"id": 1, "name": "{track}"}}],
                "items": [{{"id": 1, "track": 1, "kind": "audio", "position": 0, "length": 0.5, "data": {{"source": "{media}"}}}}]}}"#
        ),
    )
    .unwrap();
    engine.open(&description).unwrap();
    engine.save().unwrap();
    std::fs::remove_file(description).unwrap();
    folder
}

/// The left side of frame `n` of interleaved stereo.
fn left(samples: &[f32], n: usize) -> f32 {
    samples[n * 2]
}

#[test]
fn a_setlist_plays_song_1_into_song_2_on_the_sample_then_goes_to_song_3() {
    let root = tempfile::tempdir().unwrap();
    let folders = Folders {
        songs: root.path().join("Songs"),
        setlists: root.path().join("Setlists"),
    };
    let engine = engine();
    for n in 1..=3 {
        make_song(&engine, &folders.songs, n);
    }
    engine.open_setlists(folders.clone());
    let store = engine.setlist_store().unwrap();
    let id = SetlistId("gig".into());
    store
        .execute(SetlistAction::CreateSetlist {
            id: id.clone(),
            name: "Gig".into(),
            details: Details::default(),
        })
        .unwrap();
    for n in 1..=3 {
        store
            .execute(SetlistAction::AddEntry {
                setlist: id.clone(),
                piece: Piece::song(SongId(format!("song-{n}")), ""),
                at: None,
            })
            .unwrap();
    }
    assert!(store.problems().is_empty(), "{:?}", store.problems());

    let performer = engine.performer().unwrap();
    performer
        .perform(PerformAction::OpenSetlist {
            setlist: id.clone(),
            from: None,
        })
        .unwrap();
    assert_eq!(performer.performance().unwrap().current, EntryId(1));
    assert!(engine.session_folder().unwrap().ends_with("Song 1"));
    // Roll-on is on from the start: nothing in the setlist says stop.
    assert!(performer.performance().unwrap().live, "a setlist opened rolls on");
    performer.perform(PerformAction::PlaySetlist).unwrap();

    // Three quarters of a second, in blocks that don't land on 24,000.
    let mut samples = Vec::new();
    let start = engine.device_status().frames as usize;
    for _ in 0..(RATE * 3 / 4 / 1000) {
        engine.render_into(1000, &mut samples).unwrap();
        engine.link_tick(engine.midi_now_us());
    }
    assert_eq!(performer.performance().unwrap().current, EntryId(2), "song 2 is current");
    assert!(engine.session_folder().unwrap().ends_with("Song 2"));
    let handover = SONG as usize - start;
    let before = left(&samples, handover - 1);
    let after = left(&samples, handover);
    assert!(before != 0.0 && after != 0.0, "both sound: {before}, {after}");
    assert_eq!(
        after / before,
        level(2) / level(1),
        "frame {handover} is song 2's first; the one before is song 1's last"
    );
    // Play fades in over the declick (the master's), so song 1 is level past it.
    let settled = transport::DECLICK_FRAMES as usize + 100;
    assert_eq!(left(&samples, settled), before, "song 1 throughout, once play has faded in");
    assert_eq!(left(&samples, handover + 100), after, "song 2 from there on");

    // Go to song 3: it's loaded, plays from its start, and is current.
    performer.perform(PerformAction::GoToSong { entry: EntryId(3) }).unwrap();
    assert_eq!(performer.performance().unwrap().current, EntryId(3));
    let followed = performer.followed().unwrap();
    assert_eq!(followed.song, SongId("song-3".into()));
    assert!(followed.folder.ends_with("Song 3"));
    let mut samples = Vec::new();
    engine.render_into(1024, &mut samples).unwrap();
    let three = left(&samples, 512);
    assert_eq!(three / after, level(3) / level(2), "song 3 sounds");

    performer.perform(PerformAction::CloseSetlist).unwrap();
    assert_eq!(performer.performance(), None);
}

/// Two songs with the same plug-in in the same slot, its window open as a set
/// goes from one to the other before the engine has looked: the preset
/// chosen in it is the song's it was chosen in, and the next plays its own.
#[test]
fn a_preset_chosen_as_a_set_moves_on_is_kept_in_the_song_it_was_chosen_in() {
    preset_as_a_set_moves_on(false);
}

#[test]
fn a_silent_window_edit_stays_with_its_song() {
    preset_as_a_set_moves_on(true);
}

fn preset_as_a_set_moves_on(silent: bool) {
    use plugin_host::PluginHost as _;
    use project::Project as _;
    use std::sync::Arc;
    let root = tempfile::tempdir().unwrap();
    let folders = Folders {
        songs: root.path().join("Songs"),
        setlists: root.path().join("Setlists"),
    };
    let host = Arc::new(plugin_host_fake::FakeHost::new());
    let sound = Arc::clone(&host);
    let engine = engine_hosting(Some(effect_making::Hosting {
        host: Arc::clone(&host) as plugin_host::PluginHostRef,
        sound: Box::new(move |instance, rate, _| sound.processor(instance, rate)),
        reloading: None,
        feed: None,
        catalog: None,
        prepare_apart: None,
        late_answers: None,
        rescan: None,
        offline_failure: None,
    }));
    for n in 1..=2 {
        make_song(&engine, &folders.songs, n);
        let mut block = signal::Block::new(
            "10".to_string(),
            signal::BlockKind::from_processor(&plugin_host_fake::gain(), String::new()),
        );
        block.name = "Gain".into();
        engine
            .project
            .execute(project::ProjectAction::Effects(effect_chains::EffectsAction {
                owner: effect_chains::Owner::Track(track::TrackId(1)),
                action: signal::ChainAction::AddBlock {
                    layer: signal::MAIN.into(),
                    block,
                    at: None,
                },
            }))
            .unwrap();
        engine.save().unwrap();
    }
    engine.open_setlists(folders);
    let store = engine.setlist_store().unwrap();
    let id = SetlistId("gig".into());
    store
        .execute(SetlistAction::CreateSetlist {
            id: id.clone(),
            name: "Gig".into(),
            details: Details::default(),
        })
        .unwrap();
    for n in 1..=2 {
        store
            .execute(SetlistAction::AddEntry {
                setlist: id.clone(),
                piece: Piece::song(SongId(format!("song-{n}")), ""),
                at: None,
            })
            .unwrap();
    }
    // The performer's own handle, as a set going on by itself moves: nothing
    // of the engine's leaves the song first.
    let performer = engine.performer().unwrap();
    performer.perform(PerformAction::OpenSetlist { setlist: id, from: None }).unwrap();
    let playing = || {
        // The host may still have the previous song's instance until
        // its last audio block is through. Ask the graph which is playing.
        let instance = engine.mix.lock().unwrap().effects[&project_graph::Effect::Block(10)]
            .instance
            .unwrap();
        let gain = host.parameters(instance).unwrap().remove(0).id;
        let value = host.value(instance, gain.clone()).unwrap();
        (instance, gain, value)
    };
    let (instance, gain, own) = playing();
    engine
        .run(actions::Request {
            by: session::Author::LOCAL,
            action: actions::Action::PluginQuery(plugin_host::PluginQuery::OpenEditor { slot: 10 }),
        })
        .unwrap();
    let chosen = parameters::Normalized::new(0.75);
    assert_ne!(own, chosen);
    if silent {
        host.set_value(instance, gain, chosen).unwrap();
    } else {
        host.choose(instance, gain, chosen).unwrap();
    }

    performer.perform(PerformAction::GoToSong { entry: EntryId(2) }).unwrap();
    assert!(engine.session_folder().unwrap().ends_with("Song 2"));
    assert_eq!(playing().2, own, "the next song plays its own");
    assert_eq!(
        engine.project.state().effects.block(10).unwrap().2.state,
        None,
        "and nothing of it is written there"
    );
    performer.perform(PerformAction::GoToSong { entry: EntryId(1) }).unwrap();
    assert_eq!(playing().2, chosen, "kept in the song it was chosen in");
}

/// Run an action by name, as a front end sends it; the answer, or the refusal.
fn by_name(engine: &Engine, json: serde_json::Value) -> Result<Option<serde_json::Value>, actions::Refusal> {
    let body: action_call::Value = serde_json::from_value(json).expect("a body");
    engine.run(actions::Request::from_value(body).expect("a request"))
}

#[test]
fn setlists_the_library_and_the_account_are_run_by_name_once_the_app_hands_them_over() {
    let engine = engine();
    let not_served =
        |answer: Result<_, actions::Refusal>| matches!(answer, Err(actions::Refusal::Action(actions::ActionError::NotServed { .. })));
    assert!(
        not_served(by_name(&engine, serde_json::json!({"action": "get_setlists"}))),
        "no folders yet"
    );
    assert!(
        not_served(by_name(&engine, serde_json::json!({"action": "get_account"}))),
        "no accounts yet"
    );

    let library = tempfile::tempdir().unwrap();
    engine.open_setlists(Folders {
        songs: library.path().join("Songs"),
        setlists: library.path().join("Setlists"),
    });
    engine.open_accounts(std::sync::Arc::new(account_local::LocalAccount::new(Some("Sam"))));
    by_name(
        &engine,
        serde_json::json!({"action": "create_setlist", "id": "sunday", "name": "Sunday"}),
    )
    .expect("made");
    let setlists = by_name(&engine, serde_json::json!({"action": "get_setlists"}))
        .expect("read")
        .expect("an answer");
    assert!(setlists.to_string().contains("\"Sunday\""), "{setlists}");
    assert!(
        library
            .path()
            .join("Setlists")
            .read_dir()
            .is_ok_and(|mut files| files.next().is_some()),
        "written as a file"
    );
    let library_now = by_name(&engine, serde_json::json!({"action": "get_library", "query": "x"})).expect("read");
    assert_eq!(library_now, Some(serde_json::json!([])), "no songs, none found");
    assert!(matches!(
        by_name(&engine, serde_json::json!({"action": "get_setlist", "setlist": "nope"})),
        Err(actions::Refusal::Setlist(_))
    ));
    for named in [serde_json::json!({}), serde_json::json!({"setlist": "sunday"}), serde_json::json!({"setlist": "Sunday"})] {
        let mut body = named;
        body["action"] = "get_setlist".into();
        let set = by_name(&engine, body).expect("the only one").expect("an answer");
        assert_eq!(set["setlist"]["name"], "Sunday");
    }
    assert_eq!(
        by_name(&engine, serde_json::json!({"action": "get_set_performance"})).expect("read"),
        Some(serde_json::Value::Null),
        "nothing playing"
    );
    assert!(matches!(
        by_name(&engine, serde_json::json!({"action": "next_song"})),
        Err(actions::Refusal::Perform(_))
    ));

    let account = by_name(&engine, serde_json::json!({"action": "get_account"}))
        .expect("read")
        .expect("an answer");
    assert_eq!(
        (account["me"]["name"].as_str(), account["signed_in"].as_bool()),
        (Some("Sam"), Some(false))
    );
    assert!(
        matches!(
            by_name(&engine, serde_json::json!({"action": "sign_in"})),
            Err(actions::Refusal::Account(_))
        ),
        "no account server"
    );
}

#[test]
fn set_playback_by_name_plays_a_song_of_the_set_and_hands_over_on_the_sample() {
    let engine = engine();
    assert!(
        matches!(
            by_name(&engine, serde_json::json!({"action": "play_song", "song": 1})),
            Err(actions::Refusal::Action(actions::ActionError::NotServed { .. }))
        ),
        "no setlists yet"
    );
    let root = tempfile::tempdir().unwrap();
    let folders = Folders {
        songs: root.path().join("Songs"),
        setlists: root.path().join("Setlists"),
    };
    for n in 1..=3 {
        make_song(&engine, &folders.songs, n);
    }
    engine.open_setlists(folders);
    by_name(&engine, serde_json::json!({"action": "create_setlist", "id": "gig", "name": "Gig"})).expect("made");
    for n in 1..=3 {
        by_name(
            &engine,
            serde_json::json!({"action": "add_entry", "setlist": "gig", "piece": {"kind": "song", "song": format!("song-{n}")}}),
        )
        .expect("added");
    }
    by_name(&engine, serde_json::json!({"action": "open_setlist", "setlist": "gig"})).expect("opened");

    // Song 2 now, song 3 queued at its end (half a second).
    by_name(&engine, serde_json::json!({"action": "play_song", "song": 2})).expect("plays");
    assert!(engine.session_folder().unwrap().ends_with("Song 2"), "loaded");
    by_name(&engine, serde_json::json!({"action": "queue_song", "song": 3, "at": 0.5})).expect("queued");
    assert!(matches!(
        by_name(&engine, serde_json::json!({"action": "play_song", "song": 3})),
        Err(actions::Refusal::SetPlayback(set_playback::SetError::AlreadyPlaying))
    ));
    let start = engine.device_status().frames as usize;
    let mut samples = Vec::new();
    for _ in 0..(RATE * 3 / 4 / 1000) {
        engine.render_into(1000, &mut samples).unwrap();
    }
    assert!(engine.session_folder().unwrap().ends_with("Song 3"), "handed over");
    let handover = SONG as usize - start;
    let (before, after) = (left(&samples, handover - 1), left(&samples, handover));
    assert_eq!(
        after / before,
        level(3) / level(2),
        "frame {handover} is song 3's first; the one before is song 2's last"
    );

    by_name(&engine, serde_json::json!({"action": "stop_song"})).expect("stops");
    assert!(matches!(
        by_name(&engine, serde_json::json!({"action": "unqueue"})),
        Err(actions::Refusal::SetPlayback(set_playback::SetError::NothingQueued))
    ));
    assert!(matches!(
        by_name(&engine, serde_json::json!({"action": "play_song", "song": 9})),
        Err(actions::Refusal::SetPlayback(set_playback::SetError::NotHere { .. }))
    ));
}

/// A set lit as one (#1149): song 1 given Room 138's rig, a palette and a
/// desk column; `setlist_lighting.copy_to_set` writes them into song 2's
/// session, which opens with them (its own show kept); copied back from
/// song 2, song 1 is already the same.
#[test]
fn a_songs_rig_palettes_and_desk_are_copied_to_the_rest_of_its_set() {
    use project::Project as _;
    let root = tempfile::tempdir().unwrap();
    let folders = Folders {
        songs: root.path().join("Songs"),
        setlists: root.path().join("Setlists"),
    };
    let engine = engine();
    for n in 1..=2 {
        make_song(&engine, &folders.songs, n);
    }
    engine.open_setlists(folders.clone());
    let store = engine.setlist_store().unwrap();
    let id = SetlistId("gig".into());
    store
        .execute(SetlistAction::CreateSetlist {
            id: id.clone(),
            name: "Gig".into(),
            details: Details::default(),
        })
        .unwrap();
    for n in 1..=2 {
        store
            .execute(SetlistAction::AddEntry {
                setlist: id.clone(),
                piece: Piece::song(SongId(format!("song-{n}")), ""),
                at: None,
            })
            .unwrap();
    }
    let performer = engine.performer().unwrap();
    performer
        .perform(PerformAction::OpenSetlist {
            setlist: id.clone(),
            from: None,
        })
        .unwrap();
    assert!(engine.session_folder().unwrap().ends_with("Song 1"));
    by_name(
        &engine,
        serde_json::json!({ "action": "patch_import.import_venue", "venue": "room138-cbu" }),
    )
    .expect("the rig");
    // The venue brings its own palettes with the rig (a colour named Red among them), so the column below presses that one.
    let group = show_import::pairing::rig(&engine.project.state()).patch.groups()[0].name.clone();
    let column = serde_json::json!({ "id": 1, "name": "Front colour", "target": { "group": group }, "family": "colour", "tier": "look", "exclusive": "one", "entries": [{ "id": 1, "name": "Red", "mode": "latch", "content": { "content": "palette", "palette": { "kind": "colour", "name": "Red" } } }] });
    by_name(
        &engine,
        serde_json::json!({ "action": "desk.add_column", "index": 0, "column": column }),
    )
    .expect("a column");
    let lit = engine.project.state();
    // Something done in song 2 and never saved: the copy leaves it.
    let second = engine
        .session
        .song(&folders.songs.join("Song 2"))
        .unwrap()
        .expect("not the open one");
    second
        .execute_all(&[track::TrackAction::AddTrack {
            track: track::Track::new(track::TrackId(77), "Not saved"),
        }
        .into()])
        .unwrap();
    let copied = by_name(
        &engine,
        serde_json::json!({ "action": "setlist_lighting.copy_to_set", "setlist": "gig" }),
    )
    .expect("copied")
    .expect("an answer");
    assert_eq!(
        copied["songs"].as_array().map(Vec::len),
        Some(1),
        "the other song, not the one open: {copied}"
    );
    assert_eq!(copied["songs"][0]["lighting"], "changed", "{copied}");
    engine.save().unwrap();
    performer.perform(PerformAction::GoToSong { entry: EntryId(2) }).unwrap();
    assert!(engine.session_folder().unwrap().ends_with("Song 2"));
    let two = engine.project.state();
    assert_eq!(
        (&two.show.venue, &two.patch, &two.show.palettes, &two.show.desk),
        (&lit.show.venue, &lit.patch, &lit.show.palettes, &lit.show.desk),
        "song 2 opens lit as song 1, paired as it"
    );
    assert_eq!(
        two.tracks.all().first().map(|t| t.name.clone()),
        Some("Song 2".into()),
        "its own song kept"
    );
    assert!(
        two.tracks.get(track::TrackId(77)).is_some(),
        "and what was done in it since its save"
    );
    let back = by_name(
        &engine,
        serde_json::json!({ "action": "setlist_lighting.copy_to_set", "setlist": "gig" }),
    )
    .unwrap()
    .unwrap();
    assert_eq!(back["songs"][0]["lighting"], "same", "{back}");
}

/// A setlist opened is made ready, every song, on a thread of its own: the
/// first song is loaded and can play at once; once ready, every song's
/// media is held, so going to song 3 reads nothing from the disk (its file
/// gone by then, it still sounds).
#[test]
fn a_setlist_opened_makes_every_song_ready_so_going_to_one_reads_nothing() {
    let root = tempfile::tempdir().unwrap();
    let folders = Folders {
        songs: root.path().join("Songs"),
        setlists: root.path().join("Setlists"),
    };
    let engine = engine();
    for n in 1..=3 {
        make_song(&engine, &folders.songs, n);
    }
    engine.open_setlists(folders.clone());
    let store = engine.setlist_store().unwrap();
    let id = SetlistId("gig".into());
    store
        .execute(SetlistAction::CreateSetlist {
            id: id.clone(),
            name: "Gig".into(),
            details: Details::default(),
        })
        .unwrap();
    for n in 1..=3 {
        store
            .execute(SetlistAction::AddEntry {
                setlist: id.clone(),
                piece: Piece::song(SongId(format!("song-{n}")), ""),
                at: None,
            })
            .unwrap();
    }
    let performer = engine.performer().unwrap();
    performer.perform(PerformAction::OpenSetlist { setlist: id, from: None }).unwrap();
    assert!(
        engine.session_folder().unwrap().ends_with("Song 1"),
        "the first song is loaded at once"
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !engine.setlist_ready().unwrap().done {
        assert!(
            std::time::Instant::now() < deadline,
            "made ready within ten seconds: {:?}",
            engine.setlist_ready()
        );
        std::thread::yield_now();
    }
    let ready = engine.setlist_ready().unwrap();
    assert_eq!((ready.songs, ready.ready, ready.loaded, ready.streamed), (3, 3, 3, 0), "{ready:?}");
    // Each song's project, for a window to build its views ahead: the open
    // song as it is, the others as made ready.
    for n in 1..=3 {
        let song = engine
            .prepared_song(&folders.songs.join(format!("Song {n}")))
            .expect("open or made ready");
        assert_eq!(song.tracks.all()[0].name, format!("Song {n}"));
    }
    assert!(engine.prepared_song(&folders.songs.join("Song 9")).is_none(), "not in the setlist");
    std::fs::remove_file(folders.songs.join("Song 3/Media/song3.wav")).unwrap();
    performer.perform(PerformAction::GoToSong { entry: EntryId(3) }).unwrap();
    engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
    let mut samples = Vec::new();
    engine.render_into(1024, &mut samples).unwrap();
    assert_eq!(left(&samples, 512), level(3), "song 3 sounds from what was made ready");
}

/// The drums' markers an older import left (#1149) put in the open song:
/// `stop` the band's, the rest a kit's hits.
fn drum_markers(engine: &Engine, from: u64, marks: &[(f64, &str)]) {
    use project::Project as _;
    let actions = marks
        .iter()
        .zip(from..)
        .map(|((at, name), id)| {
            project::ProjectAction::Marker(marker::MarkerAction::AddMarker {
                marker: marker::Marker::new(marker::MarkId(id), *at, *name),
            })
        })
        .collect();
    engine.project.execute_all(actions).unwrap();
}

/// The open song's marker names, and its hit tracks (`Ignition/Drum
/// hits/<drum>`).
fn markers_and_hit_tracks(engine: &Engine) -> (Vec<String>, Vec<String>) {
    use project::Project as _;
    let state = engine.project.state();
    let markers = state.marks.markers().iter().map(|m| m.name.clone()).collect();
    let hits = state
        .tracks
        .all()
        .iter()
        .filter(|t| t.parent.and_then(|p| state.tracks.get(p)).is_some_and(|p| p.name == "Drum hits"))
        .map(|t| t.name.clone())
        .collect();
    (markers, hits)
}

/// The owner's "run these things off of the live running instance": a
/// setlist's switch to a song whose drums are markers moves them to hit
/// items, however the switch is made (the window's perform, an agent's
/// `perform.go_to_song`, a performer handle the engine runs after); and
/// `show_import.drum_hits_from_markers` on the live song does the same,
/// says what moved by drum, and is undone as one step.
#[test]
fn a_setlist_switch_moves_a_songs_drum_markers_and_the_live_action_does_the_same() {
    let root = tempfile::tempdir().unwrap();
    let folders = Folders {
        songs: root.path().join("Songs"),
        setlists: root.path().join("Setlists"),
    };
    let engine = engine();
    // Songs 2 to 4 saved as the older import left them: drum markers.
    for n in 1..=4 {
        make_song(&engine, &folders.songs, n);
        if n > 1 {
            drum_markers(&engine, 11, &[(0.1, "kick"), (0.2, "snare 53%"), (0.3, "kick 80%"), (0.4, "stop")]);
            engine.save().unwrap();
            assert_eq!(markers_and_hit_tracks(&engine).0.len(), 4, "song {n} saved with its drum markers");
        }
    }
    engine.open_setlists(folders);
    by_name(&engine, serde_json::json!({"action": "create_setlist", "id": "gig", "name": "Gig"})).expect("made");
    for n in 1..=4 {
        by_name(
            &engine,
            serde_json::json!({"action": "add_entry", "setlist": "gig", "piece": {"kind": "song", "song": format!("song-{n}")}}),
        )
        .expect("added");
    }
    by_name(&engine, serde_json::json!({"action": "open_setlist", "setlist": "gig"})).expect("opened");
    assert!(engine.session_folder().unwrap().ends_with("Song 1"));

    // The window's way (`Hub::perform_typed`): `Engine::perform`.
    engine.perform(PerformAction::GoToSong { entry: EntryId(2) }).unwrap();
    assert!(engine.session_folder().unwrap().ends_with("Song 2"));
    assert_eq!(
        markers_and_hit_tracks(&engine),
        (vec!["stop".to_string()], vec!["Kick".to_string(), "Snare".to_string()]),
        "the window's switch moved them"
    );

    // An agent's way: `perform.go_to_song` by name.
    by_name(&engine, serde_json::json!({"action": "go_to_song", "entry": 3})).expect("switched");
    assert!(engine.session_folder().unwrap().ends_with("Song 3"));
    assert_eq!(
        markers_and_hit_tracks(&engine),
        (vec!["stop".to_string()], vec!["Kick".to_string(), "Snare".to_string()]),
        "the agent's switch moved them"
    );

    // A performer handle used directly: the engine's next step catches it.
    engine
        .performer()
        .unwrap()
        .perform(PerformAction::GoToSong { entry: EntryId(4) })
        .unwrap();
    assert!(engine.session_folder().unwrap().ends_with("Song 4"));
    by_name(&engine, serde_json::json!({"action": "lighting_item_read.drum_hits"})).expect("read");
    assert_eq!(
        markers_and_hit_tracks(&engine).1,
        ["Kick", "Snare"],
        "caught on the engine's next step"
    );

    // The live action, on markers put in the open song now.
    drum_markers(&engine, 21, &[(0.05, "crash"), (0.15, "kick 90%"), (0.25, "kick")]);
    let said = by_name(&engine, serde_json::json!({"action": "show_import.drum_hits_from_markers"}))
        .expect("ran")
        .expect("an answer");
    assert_eq!(
        (
            said["total"].clone(),
            said["moved"]["kick"].clone(),
            said["moved"]["crash"].clone(),
            said["kept"].clone()
        ),
        (
            serde_json::json!(3),
            serde_json::json!(2),
            serde_json::json!(1),
            serde_json::json!(1)
        ),
        "{said}"
    );
    assert_eq!(
        markers_and_hit_tracks(&engine),
        (
            vec!["stop".to_string()],
            vec!["Kick".to_string(), "Snare".to_string(), "Crash".to_string()]
        ),
        "{said}"
    );
    // One step: undone, the three markers are back.
    by_name(&engine, serde_json::json!({"action": "history.undo"})).expect("undone");
    assert_eq!(markers_and_hit_tracks(&engine).0.len(), 4, "undone");
    // Nothing to move: it says so.
    by_name(&engine, serde_json::json!({"action": "history.redo"})).expect("redone");
    let again = by_name(&engine, serde_json::json!({"action": "show_import.drum_hits_from_markers"}))
        .expect("ran")
        .expect("an answer");
    assert_eq!(again["total"], 0, "{again}");
    // The venue: a song holding no copy of one says there's nothing to pair.
    let paired = by_name(&engine, serde_json::json!({"action": "show_import.pair_venue"}))
        .expect("ran")
        .expect("an answer");
    assert!(paired["venue"].is_null(), "{paired}");
}

/// Every file in the song's folder `folder` a person keeps, with its bytes:
/// the song's text, its light shows, its media. Not what the app keeps for
/// itself beside them (its history, its caches: hidden, or made by reading).
fn kept_files(folder: &Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
    let mut found = std::collections::BTreeMap::new();
    let mut dirs = vec![folder.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.file_name().unwrap().to_string_lossy().starts_with('.') {
                continue;
            }
            if path.is_dir() {
                dirs.push(path);
            } else if ["session", "ignition", "wav"].iter().any(|ext| path.extension().is_some_and(|e| e == *ext)) {
                found.insert(path.strip_prefix(folder).unwrap().to_path_buf(), std::fs::read(&path).unwrap());
            }
        }
    }
    found
}

/// Following a song reads its light show and writes nothing of it (#679):
/// a set opened, chased, switched, played and left again has every song's
/// text, light show and media as they were, byte for byte. Even a song the
/// app tidies as it opens (drum markers an older import left, moved to the
/// lighting folder) is tidied in the open song only: its files change when
/// a person saves.
#[test]
fn following_and_playing_a_set_writes_nothing_of_its_songs() {
    use project::Project as _;
    let root = tempfile::tempdir().unwrap();
    let folders = Folders {
        songs: root.path().join("Songs"),
        setlists: root.path().join("Setlists"),
    };
    let engine = engine();
    let mut songs = Vec::new();
    for n in 1..=3 {
        songs.push(make_song(&engine, &folders.songs, n));
        by_name(
            &engine,
            serde_json::json!({"action": "add_track", "track": {"id": 2, "name": "Lights"}}),
        )
        .unwrap();
        let scene = lighting_item::LightingItem::default();
        engine
            .project
            .execute_all(vec![
                item::ItemAction::AddItem {
                    item: scene.item(item::ItemId(2), track::TrackId(2), 0.0, 0.5),
                }
                .into(),
            ])
            .unwrap();
        if n == 2 {
            drum_markers(&engine, 11, &[(0.1, "kick"), (0.2, "snare 53%")]);
        }
        engine.session.choose_light_show("Main").unwrap();
        engine.save().unwrap();
    }
    let before: Vec<_> = songs.iter().map(|song| kept_files(song)).collect();
    for files in &before {
        assert!(files.contains_key(Path::new("Ignition/Main.ignition")), "{:?}", files.keys());
        assert!(files.keys().any(|file| file.extension().is_some_and(|ext| ext == "session")));
    }

    engine.open_setlists(folders);
    by_name(&engine, serde_json::json!({"action": "create_setlist", "id": "gig", "name": "Gig"})).unwrap();
    for n in 1..=3 {
        by_name(
            &engine,
            serde_json::json!({"action": "add_entry", "setlist": "gig", "piece": {"kind": "song", "song": format!("song-{n}")}}),
        )
        .unwrap();
    }
    by_name(&engine, serde_json::json!({"action": "open_setlist", "setlist": "gig"})).unwrap();
    engine.chase(true);
    let mut samples = Vec::new();
    for entry in [1, 2, 3, 2, 1] {
        engine.perform(PerformAction::GoToSong { entry: EntryId(entry) }).unwrap();
        if entry == 2 {
            assert_eq!(markers_and_hit_tracks(&engine).1, ["Kick", "Snare"], "tidied where it's open");
        }
        assert_ne!(engine.session.is_saved(), Some(false), "nobody changed song {entry}");
        engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
        engine.render_into(4096, &mut samples).unwrap();
        engine.execute(EngineAction::Transport(TransportAction::Stop)).unwrap();
        engine.render_into(256, &mut samples).unwrap();
    }
    drop(engine);
    for (song, was) in songs.iter().zip(before) {
        let now = kept_files(song);
        assert!(now.keys().eq(was.keys()), "{:?} was {:?}", now.keys(), was.keys());
        for (file, bytes) in was {
            assert!(now[&file] == bytes, "{} of {} was written", file.display(), song.display());
        }
    }
}

/// `Songs/<name>/`: an empty session (no items, so only the click sounds)
/// at `bpm`, saved.
fn make_song_at(engine: &Engine, songs: &Path, name: &str, bpm: f64) -> PathBuf {
    use project::Project as _;
    let folder = songs.join(name);
    engine.new_session(&folder).unwrap();
    engine
        .project
        .execute_all(vec![tempo_map::TempoAction::SetSongTempo { bpm }.into()])
        .unwrap();
    engine.save().unwrap();
    folder
}

/// The frames a click starts on: loud after a stretch of silence.
fn onsets(left: &[f32]) -> Vec<usize> {
    let mut quiet = usize::MAX;
    let mut found = Vec::new();
    for (n, sample) in left.iter().enumerate() {
        if sample.abs() > 0.25 && quiet > 2_000 {
            found.push(n);
        }
        quiet = if sample.abs() > 1e-4 { 0 } else { quiet.saturating_add(1) };
    }
    found
}

/// voyager, at rehearsal: a setlist's song at 160 clicked at the transport's
/// 120 over its own Click track. Opened from a setlist (and switched to), the
/// song's tempo is the transport's, and the metronome clicks on its beats.
#[test]
fn a_setlist_songs_tempo_is_the_transports_and_the_clicks() {
    use transport::Transport as _;
    let root = tempfile::tempdir().unwrap();
    let folders = Folders {
        songs: root.path().join("Songs"),
        setlists: root.path().join("Setlists"),
    };
    let engine = engine();
    make_song_at(&engine, &folders.songs, "Fast", 160.0);
    make_song_at(&engine, &folders.songs, "Slow", 96.0);
    engine.open_setlists(folders.clone());
    let store = engine.setlist_store().unwrap();
    let id = SetlistId("gig".into());
    store
        .execute(SetlistAction::CreateSetlist {
            id: id.clone(),
            name: "Gig".into(),
            details: Details::default(),
        })
        .unwrap();
    make_song_named(&engine, &folders.songs, 1, "Clicked", "Click");
    for song in ["fast", "slow", "clicked"] {
        store
            .execute(SetlistAction::AddEntry {
                setlist: id.clone(),
                piece: Piece::song(SongId(song.into()), ""),
                at: None,
            })
            .unwrap();
    }
    assert!(store.problems().is_empty(), "{:?}", store.problems());
    let performer = engine.performer().unwrap();
    performer
        .perform(PerformAction::OpenSetlist {
            setlist: id.clone(),
            from: None,
        })
        .unwrap();
    engine
        .execute(EngineAction::Transport(TransportAction::SetMetronome { on: true }))
        .unwrap();
    performer.perform(PerformAction::PlaySetlist).unwrap();
    let mut samples = Vec::new();
    engine.render_into(u64::from(RATE) * 2, &mut samples).unwrap();
    let left: Vec<f32> = samples.iter().step_by(2).copied().collect();
    let found = onsets(&left);
    let gaps: Vec<usize> = found.windows(2).map(|pair| pair[1] - pair[0]).collect();
    assert!(gaps.len() >= 3, "clicks heard: {found:?}");
    assert!(
        gaps.iter().all(|gap| gap.abs_diff(18_000) <= 1),
        "a beat every 18,000 frames at 160: {gaps:?}"
    );
    assert_eq!(engine.transport.state().bpm, 160.0, "the song's tempo is the transport's");

    performer.perform(PerformAction::GoToSong { entry: EntryId(2) }).unwrap();
    engine.render_into(256, &mut Vec::new()).unwrap();
    assert_eq!(engine.transport.state().bpm, 96.0, "the next song's tempo is the transport's");
    assert!(
        engine.transport.sent().metronome,
        "a song without its own click keeps the metronome"
    );

    // A song with a Click track of its own: one click, its own.
    performer.perform(PerformAction::GoToSong { entry: EntryId(3) }).unwrap();
    assert!(!engine.transport.sent().metronome, "the song's own click silences the metronome");
    performer.perform(PerformAction::GoToSong { entry: EntryId(1) }).unwrap();
    assert!(engine.transport.sent().metronome, "and the next song without one has it back");
}
