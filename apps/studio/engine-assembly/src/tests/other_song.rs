//! A song that isn't open, edited by name while another plays
//! (`Engine::run_on`): song 1 open and playing, song 2's item rate set,
//! undone, set again and saved. Song 2's file changes; song 1, the
//! transport, the setlist's place and the song followed don't. Going to
//! song 2 afterwards plays the edited copy (one copy of a song). Song 2 is
//! rendered offline meanwhile; what needs the live engine is refused.

use super::studio_parts;
use std::path::{Path, PathBuf};

use crate::{Config, Engine, EngineAction, Output};
use project::Project as _;
use setlist::{Details, EntryId, PerformAction, Piece, SetPerformer, SetlistAction, SetlistId, SetlistStore};
use setlist_files::Folders;
use song::SongId;
use time::SampleRate;
use transport::{Transport, TransportAction};

const RATE: u32 = 48_000;
const SONG: u32 = RATE / 2;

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
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 256,
        rate: SampleRate::constant(RATE),
        ..Config::default()
    })
    .unwrap();
    engine
        .execute(EngineAction::Transport(TransportAction::SetMetronome { on: false }))
        .unwrap();
    engine
}

/// `Songs/Song <n>/`: one track, one item, its own media, saved.
fn make_song(engine: &Engine, songs: &Path, n: u32) -> PathBuf {
    let folder = songs.join(format!("Song {n}"));
    engine.new_session(&folder).unwrap();
    let media = format!("Media/song{n}.wav");
    write_wav(&folder.join(&media), n as f32 / 8.0, SONG);
    let description = folder.join("song.json");
    std::fs::write(
        &description,
        format!(
            r#"{{"tracks": [{{"id": 1, "name": "Song {n}"}}],
                "items": [{{"id": 1, "track": 1, "kind": "audio", "position": 0, "length": 0.5, "data": {{"source": "{media}"}}}}]}}"#
        ),
    )
    .unwrap();
    engine.open(&description).unwrap();
    engine.save().unwrap();
    std::fs::remove_file(description).unwrap();
    folder
}

fn request(body: serde_json::Value) -> actions::Request {
    let body: action_call::Value = serde_json::from_value(body).expect("a body");
    actions::Request::from_value(body).expect("a request")
}

fn rate_of(project: &project::ProjectState) -> f64 {
    project.items.all()[0].rate
}

#[test]
fn a_song_not_open_is_edited_undone_and_saved_while_another_plays() {
    let root = tempfile::tempdir().unwrap();
    let folders = Folders {
        songs: root.path().join("Songs"),
        setlists: root.path().join("Setlists"),
    };
    let engine = engine();
    let songs: Vec<PathBuf> = (1..=3).map(|n| make_song(&engine, &folders.songs, n)).collect();
    let song_2 = songs[1].clone();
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
    performer
        .perform(PerformAction::OpenSetlist {
            setlist: id.clone(),
            from: None,
        })
        .unwrap();
    performer.perform(PerformAction::PlaySetlist).unwrap();
    let mut heard = Vec::new();
    engine.render_into(2048, &mut heard).unwrap();

    // Song 1 open and playing: what's left alone is noted.
    let song_1 = engine.project.state();
    let transport = engine.transport.state();
    assert!(transport.playing);
    let followed = performer.followed();
    let performance = performer.performance();
    let file = song_2.join("Song 2.session");
    let saved_before = std::fs::read_to_string(&file).unwrap();

    // By its title (the entry's, or its folder's when the entry has none),
    // spaced and cased any way.
    let set_rate = |rate: f64| request(serde_json::json!({ "action": "item.set_rate", "id": 1, "rate": rate }));
    engine.run_on("song  2", set_rate(2.0)).expect("song 2's item takes a rate");
    let read = |song: &str| -> project::ProjectState {
        serde_json::from_value(
            engine
                .run_on(song, request(serde_json::json!({ "action": "read.get_project" })))
                .unwrap()
                .unwrap(),
        )
        .unwrap()
    };
    assert_eq!(rate_of(&read("Song 2")), 2.0);
    assert_eq!(engine.project.state(), song_1, "song 1 is untouched");
    assert_eq!(engine.transport.state(), transport, "the transport is untouched");

    // Its own undo; by its entry's id.
    engine
        .run_on("2", request(serde_json::json!({ "action": "history.undo" })))
        .unwrap();
    assert_eq!(rate_of(&read("Song 2")), 1.0, "undone");
    assert_eq!(engine.project.state(), song_1, "song 1's history is its own");
    engine.run_on("Song 2", set_rate(2.0)).unwrap();

    // Saved: its file, and only its.
    let done = engine
        .run_on("Song 2", request(serde_json::json!({ "action": "project_file.save_session" })))
        .unwrap()
        .unwrap();
    assert!(done["path"].as_str().unwrap().ends_with("Song 2.session"), "{done}");
    let saved = std::fs::read_to_string(&file).unwrap();
    assert_ne!(saved, saved_before, "song 2's file changed");
    let reopened = engine_reading(&song_2);
    assert_eq!(rate_of(&reopened), 2.0, "on disk");
    let song = engine
        .run_on(
            "Song 2",
            request(serde_json::json!({ "action": "project_file_read.get_song_file" })),
        )
        .unwrap()
        .unwrap();
    assert!(song.to_string().contains("Song 2"), "the song's own file: {song}");

    // Nothing of song 1's moved, and it plays on.
    assert_eq!(engine.project.state(), song_1);
    assert_eq!(engine.transport.state(), transport);
    assert_eq!(performer.followed(), followed, "the song followed is the same");
    assert_eq!(performer.performance(), performance, "the setlist's place is the same");
    assert!(engine.session_folder().unwrap().ends_with("Song 1"));
    engine.render_into(1024, &mut heard).unwrap();
    assert!(engine.transport.state().playing);

    // What needs its sound, refused with the reason.
    let refused = engine
        .run_on("Song 2", request(serde_json::json!({ "action": "transport.play" })))
        .expect_err("not song 2's to play");
    assert!(refused.to_string().contains("isn't open"), "{refused}");
    // The effect library is the app's: asked on a song not open, the app
    // answers (the engine here has none open, and says so as the open song
    // would).
    let library = |song: &str| {
        engine
            .run_on(song, request(serde_json::json!({ "action": "effect_library.list_effect_files" })))
            .map_err(|why| why.to_string())
    };
    assert_eq!(library("Song 2"), library("Song 1"), "song 2's effect library is the app's");
    // An unknown song, said so.
    let unknown = engine.run_on("No Such Song", set_rate(1.0)).expect_err("no such song");
    assert!(unknown.to_string().contains("No Such Song"), "{unknown}");

    // Rendered: song 2, offline, from its own document and media, while
    // song 1 stays open and the transport where it was.
    let transport = engine.transport.state();
    let render = actions::Request {
        by: session::Author::LOCAL,
        action: actions::Action::Listen(render::ListenAction::RenderMix(render::RenderMix {
            request: render::RenderRequest::default(),
            change: Vec::new(),
            bypass_signal: false,
            exact: true,
            full: false,
        })),
    };
    let files: Vec<render::RenderedFile> =
        serde_json::from_value(engine.run_on("Song 2", render).expect("song 2 renders").unwrap()).unwrap();
    let wav = &files[0];
    // Beside the song it's of: its own folder.
    let path = song_2.join(&wav.path);
    assert!(path.starts_with(&song_2) && path.exists(), "{}", wav.path);
    let samples: Vec<f32> = hound::WavReader::open(&path)
        .unwrap()
        .samples::<f32>()
        .map(Result::unwrap)
        .collect();
    // Its level where it sounds (the median, past the edges' ringing).
    let mut sounding: Vec<f64> = samples
        .iter()
        .map(|sample| f64::from(sample.abs()))
        .filter(|level| *level > 0.01)
        .collect();
    sounding.sort_by(f64::total_cmp);
    let level = sounding[sounding.len() / 2] / 10f64.powf(wav.gain_db / 20.0);
    // Song 2's media is 2/8, song 1's 1/8; played at twice its rate and
    // through the pan law, song 2's sits near its own, twice song 1's.
    assert!((0.2..0.3).contains(&level), "song 2's level, not song 1's: {level} ({})", wav.path);
    assert_eq!(engine.project.state(), song_1, "song 1 is untouched by the render");
    assert_eq!(engine.transport.state(), transport, "the transport too");
    assert!(engine.session_folder().unwrap().ends_with("Song 1"));
    let tap = engine
        .run_on(
            "Song 2",
            request(serde_json::json!({ "action": "listen.close_live_tap", "point": { "track": 1 } })),
        )
        .expect_err("a live tap is the open song's");
    assert!(tap.to_string().contains("isn't open"), "{tap}");

    // The open song by name is the open song.
    engine.run_on("Song 1", set_rate(0.5)).unwrap();
    assert_eq!(rate_of(&engine.project.state()), 0.5);

    // Going to song 2: the copy edited is the one that plays.
    performer.perform(PerformAction::GoToSong { entry: EntryId(2) }).unwrap();
    assert!(engine.session_folder().unwrap().ends_with("Song 2"));
    assert_eq!(rate_of(&engine.project.state()), 2.0);
}

/// The song in `folder` as a fresh engine reads it from disk.
fn engine_reading(folder: &Path) -> project::ProjectState {
    let reader = engine();
    reader.open(folder).unwrap();
    reader.project.state()
}

/// The songs of a set bounced into one folder, in its order, while one of
/// them is open and playing: each from its own document, numbered, the mix
/// and its one bus; the one with no session here said, the others made. The
/// set moves on meanwhile: what's open then is neither song's doing.
#[test]
fn a_set_is_bounced_in_its_order_while_it_plays_on() {
    let root = tempfile::tempdir().unwrap();
    let folders = Folders {
        songs: root.path().join("Songs"),
        setlists: root.path().join("Setlists"),
    };
    let engine = engine();
    for n in 1..=2 {
        make_song(&engine, &folders.songs, n);
    }
    engine.open_setlists(folders);
    let store = engine.setlist_store().unwrap();
    let id = SetlistId("album".into());
    let create = SetlistAction::CreateSetlist {
        id: id.clone(),
        name: "Album".into(),
        details: Details::default(),
    };
    store.execute(create).unwrap();
    let song = |n: u32| SetlistAction::AddEntry {
        setlist: id.clone(),
        piece: {
            let mut piece = Piece::song(SongId(format!("song-{n}")), "");
            if n == 2
                && let Piece::Song { part, .. } = &mut piece
            {
                *part = Some(setlist::Part { start: 0.1, end: 0.5 });
            }
            piece
        },
        at: None,
    };
    let lost = SetlistAction::AddReferenceSong {
        setlist: id.clone(),
        title: "Lost".into(),
        artist: None,
        reference: String::new(),
        at: None,
    };
    for entry in [song(2), lost, song(1)] {
        store.execute(entry).unwrap();
    }
    // The last song open as it starts, the first by the time its turn comes.
    let performer = engine.performer().unwrap();
    let from = Some(EntryId(3));
    performer.perform(PerformAction::OpenSetlist { setlist: id.clone(), from }).unwrap();
    performer.perform(PerformAction::PlaySetlist).unwrap();
    let into = root.path().join("Bounced");
    let asked = serde_json::json!({
        "action": "listen.start_bounce", "songs": "playing_set", "stems": true, "sample": "float32",
        "tail_ms": 100, "tail_until_db": null, "folder": into.to_str().unwrap(),
    });
    engine.run(request(asked)).expect("it starts");
    performer.perform(PerformAction::GoToSong { entry: EntryId(1) }).unwrap();
    engine.bounces.wait();
    let report: render::BounceReport = serde_json::from_value(
        engine
            .run(request(serde_json::json!({ "action": "listen.read_bounce" })))
            .unwrap()
            .unwrap(),
    )
    .unwrap();

    assert_eq!(
        report.phase,
        render::BouncePhase::Failed {
            why: "not made: Lost".into()
        },
        "{report:?}"
    );
    let level = |song: usize| -> f32 {
        let files = &report.songs[song].files;
        assert_eq!(files.len(), 2, "the mix and its one bus: {:?}", report.songs[song]);
        // The first entry skips 100 ms. Both include the requested tail.
        let tenths = if song == 0 { 5 } else { 6 };
        assert!(files.iter().all(|file| file.frames == u64::from(RATE) * tenths / 10));
        let mut samples = hound::WavReader::open(&files[0].path).unwrap().into_samples::<f32>();
        samples.nth(RATE as usize / 2).unwrap().unwrap()
    };
    // Song 2 holds twice song 1's level: each played its own.
    assert!((level(0) / level(2) - 2.0).abs() < 0.01);
    assert!(into.join("01 Song 2.wav").exists() && into.join("03 Song 1.wav").exists());
    assert!(engine.songs_edited().is_empty(), "a song only read isn't kept");
}

/// Songs asked for by name while another is open: each is as it was when
/// the export started, and the report says which step of it that was.
#[test]
fn an_exported_song_is_as_it_was_at_the_step_the_report_names() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine();
    let songs: Vec<PathBuf> = (1..=3).map(|n| make_song(&engine, root.path(), n)).collect();
    let fader = |gain: f64| {
        let asked = request(serde_json::json!({ "action": "mixer.set_volume", "id": 1, "gain": gain }));
        engine.run_on(songs[0].to_str().unwrap(), asked)
    };
    fader(0.5).expect("edited beside the open song");
    let asked_at = engine.session.song(&songs[0]).unwrap().unwrap().at();
    let named: Vec<&str> = [1, 0].iter().map(|n| songs[*n].to_str().unwrap()).collect();
    let asked = serde_json::json!({
        "action": "listen.start_bounce", "songs": { "named": named }, "sample": "float32", "tail_ms": 0, "tail_until_db": null,
        "folder": root.path().join("Out").to_str().unwrap(),
    });
    engine.run(request(asked)).expect("it starts");
    fader(0.25).expect("edited since");
    engine.bounces.wait();
    let report = engine.bounces.read(None).unwrap();
    assert_eq!(report.phase, render::BouncePhase::Finished, "{report:?}");
    let level = |song: usize| -> f32 {
        let mut samples = hound::WavReader::open(&report.songs[song].files[0].path)
            .unwrap()
            .into_samples::<f32>();
        samples.nth(RATE as usize / 2).unwrap().unwrap()
    };
    // Song 2 holds twice song 1's level, whose fader was at half.
    assert!((level(0) / level(1) - 4.0).abs() < 0.01, "{} {}", level(0), level(1));
    assert!(asked_at.revision > 0 && !asked_at.edited_since, "{asked_at:?}");
    assert_eq!(
        (report.songs[1].revision, report.songs[1].edited_since),
        (Some(asked_at.revision), false)
    );
}

/// A solo left on and a scrap past `=END` are no part of a bounce, and stay
/// as they are in the song.
#[test]
fn a_bounce_is_the_whole_mix_up_to_the_songs_end() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine();
    make_song(&engine, root.path(), 1);
    let song = engine.project.state();
    let scrap = item::Item {
        id: item::ItemId(2),
        position: 0.55,
        ..song.items.all()[0].clone()
    };
    engine
        .project
        .execute_all(vec![
            project::ProjectAction::Track(track::TrackAction::AddTrack {
                track: track::Track::new(track::TrackId(2), "Empty"),
            }),
            project::ProjectAction::Mixer(mixer::MixerAction::SetSolo {
                id: track::TrackId(2),
                soloed: true,
            }),
            project::ProjectAction::Item(item::ItemAction::AddItem { item: scrap }),
            project::ProjectAction::Marker(marker::MarkerAction::AddMarker {
                marker: marker::Marker::new(marker::MarkId(1), 0.5, "=END"),
            }),
        ])
        .unwrap();
    let as_it_was = engine.project.state();
    let asked = serde_json::json!({ "action": "listen.start_bounce", "sample": "float32", "tail_ms": 200, "tail_until_db": null });
    engine.run(request(asked)).expect("it starts");
    engine.bounces.wait();
    let report = engine.bounces.read(None).unwrap();
    assert_eq!(report.phase, render::BouncePhase::Finished, "{report:?}");
    let samples: Vec<f32> = hound::WavReader::open(&report.songs[0].files[0].path)
        .unwrap()
        .into_samples::<f32>()
        .map(Result::unwrap)
        .collect();
    let rate = RATE as usize;
    assert_eq!(samples.len(), rate * 7 / 10 * 2);
    assert!(samples[rate / 2].abs() > 0.01, "the solo's other tracks are heard");
    assert!(samples[rate * 6 / 10 * 2..].iter().all(|sample| *sample == 0.0), "the scrap isn't");
    assert_eq!(engine.project.state(), as_it_was, "the song is as it was");
}

#[test]
fn album_limiter_is_last_and_match_is_off_on_the_copy_only() {
    let engine = engine();
    let mut copy = engine.mixdown.as_it_is();
    let plan = setlist::AlbumTrack {
        drive_tenths_db: Some(15),
        ceiling_tenths_db: Some(-12),
        ..Default::default()
    };
    assert_eq!(copy.master_for_album(&plan).unwrap(), ["master-limiter"]);
    let chain = copy.state.effects.chain(effect_chains::Owner::Master).unwrap();
    let block = chain.lanes[0].blocks.last().unwrap();
    assert_eq!(block.params["match"], 0.0);
    assert_eq!(block.params["ceiling"], -1.2);
    assert_eq!(block.params["in_gain"], 1.5);
    assert!(engine.project.state().effects.chain(effect_chains::Owner::Master).is_none());
    assert_eq!(copy.master_for_album(&plan).unwrap(), ["master-limiter"]);
}

#[test]
fn album_output_and_delivery_share_the_running_order_bounds_and_gap() {
    let root = tempfile::tempdir().unwrap();
    let folders = Folders {
        songs: root.path().join("Songs"),
        setlists: root.path().join("Setlists"),
    };
    let engine = engine();
    for n in 1..=2 {
        make_song(&engine, &folders.songs, n);
    }
    engine.open_setlists(folders);
    let store = engine.setlist_store().unwrap();
    let id = SetlistId("album".into());
    store
        .execute(SetlistAction::CreateSetlist {
            id: id.clone(),
            name: "Album".into(),
            details: Details::default(),
        })
        .unwrap();
    for n in [2, 1] {
        store
            .execute(SetlistAction::AddEntry {
                setlist: id.clone(),
                piece: Piece::song(SongId(format!("song-{n}")), &format!("Song {n}")),
                at: None,
            })
            .unwrap();
    }
    let run = |body| engine.run(request(body)).unwrap();
    run(serde_json::json!({"action":"setlist.set_entry_master","setlist":"album","entry":1,
        "part":{"start":0.1,"end":0.5},"album":{"gap_ms":100}}));
    let reference = root.path().join("reference.wav");
    write_wav(&reference, 0.4, SONG);
    let listen = |command| run(serde_json::json!({"action":"listen.album","command":command}));
    listen(serde_json::json!({"op":"prepare","setlist":"album","reference":reference}));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while engine.album.read().preparing {
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    let report = engine.album.read();
    assert_eq!(report.error, None);
    assert_eq!(report.measured.len(), 3);
    let prepared = engine.album.prepared().unwrap();
    let songs = prepared.songs().map(|(m, r)| (m.title.as_str(), r)).collect::<Vec<_>>();
    assert_eq!(songs, [("Song 2", 0..19200), ("Song 1", 24000..48000)]);
    let samples = prepared.samples();
    assert_eq!(samples.len(), 96000);
    assert!(samples[38400..48000].iter().all(|v| *v == 0.0));
    assert!(samples[30000] > samples[56000] && samples[56000] > 0.0);
    listen(serde_json::json!({"op":"play","entry":1,"offset_s":0.35}));
    let mut out = Vec::new();
    engine.render_into(12000, &mut out).unwrap();
    assert_eq!(out.len(), 24000);
    assert!(out == samples[33600..57600]);
    // A trim updates the running monitor at the device position. Neither
    // the source song nor the other track is rendered again.
    run(serde_json::json!({"action":"setlist.set_entry_master","setlist":"album","entry":2,
        "album":{"trim_tenths_db":-60}}));
    let mut heard = Vec::new();
    engine.render_into(256, &mut heard).unwrap();
    assert!((heard[0] - samples[57600] * 10f32.powf(-0.3)).abs() < 1e-6);
    let wait = || {
        while engine.album.read().measuring {
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        let report = engine.album.read();
        assert_eq!(report.error, None);
        assert!(!report.stale);
        assert_eq!(report.measured.len(), 3);
        report
    };
    let revised = wait();
    assert!(revised.measured[1].reused);
    assert_eq!(revised.measured[0].loudness, report.measured[0].loudness);
    assert_eq!(revised.cursor, Some((Some(2), 5056. / 48000., true)));
    // Editing the inherited chain outside the album also leaves the
    // pre-insert mix intact.
    engine
        .project
        .execute(project::ProjectAction::Effects(effect_chains::EffectsAction {
            owner: effect_chains::Owner::Master,
            action: signal::ChainAction::AddBlock {
                layer: signal::MAIN.into(),
                block: signal::Block::signal("9", "eq"),
                at: None,
            },
        }))
        .unwrap();
    assert_eq!(wait().measured[0].chain, ["eq"]);
    run(serde_json::json!({"action":"item.set_rate","id":1,"rate":0.9}));
    assert!(engine.album.read().stale);
    assert!(engine.album.prepared().is_none());
    listen(serde_json::json!({"op":"prepare","setlist":"album"}));
    while engine.album.read().preparing {
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    let report = engine.album.read();
    assert_eq!(report.error, None);
    assert!(!report.stale);
    assert_eq!(report.measured.iter().map(|m| m.reused).collect::<Vec<_>>(), [false, true]);
    run(serde_json::json!({"action":"setlist.move_entry","setlist":"album","entry":2,"to":0}));
    assert!(engine.album.prepared().is_none());
}

#[test]
fn album_ten_live_chains_null_the_delivery_with_overlaps_and_gaps() {
    let root = tempfile::tempdir().unwrap();
    let folders = Folders {
        songs: root.path().join("Songs"),
        setlists: root.path().join("Setlists"),
    };
    let engine = engine();
    for n in 1..=10 {
        make_song(&engine, &folders.songs, n);
    }
    engine.open_setlists(folders);
    let setlist = SetlistId("album".into());
    let store = engine.setlist_store().unwrap();
    store
        .execute(SetlistAction::CreateSetlist {
            id: setlist.clone(),
            name: "Album".into(),
            details: Details::default(),
        })
        .unwrap();
    for n in 1..=10 {
        store
            .execute(SetlistAction::AddEntry {
                setlist: setlist.clone(),
                piece: Piece::song(SongId(format!("song-{n}")), &format!("Song {n}")),
                at: None,
            })
            .unwrap();
        let mut limiter = signal::Block::signal("4", "master-limiter");
        limiter.params.insert("width".into(), 0.8);
        let rack = signal::Chain::serial(
            "master",
            vec![
                signal::Block::signal("1", "eq"),
                signal::Block::signal("2", "comp"),
                signal::Block::signal("3", "saturation"),
                limiter,
            ],
        );
        let album = setlist::AlbumTrack {
            masters: [serde_json::to_string(&rack).unwrap(), String::new()],
            drive_tenths_db: Some(n as i16 * 5),
            ceiling_tenths_db: Some(-10),
            gap_ms: if n % 2 == 0 { 12 } else { 0 },
            crossfade_ms: if n % 2 == 1 { 38 } else { 0 },
            ..Default::default()
        };
        store
            .execute(SetlistAction::SetEntryMaster {
                setlist: setlist.clone(),
                entry: EntryId(n),
                part: None,
                album,
            })
            .unwrap();
    }
    engine
        .album_command(&render::AlbumCommand::Prepare {
            setlist: setlist.0,
            reference: None,
        })
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while engine.album.read().preparing {
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    let report = engine.album.read();
    assert_eq!(report.error, None);
    assert_eq!(report.measured.len(), 10);
    assert!(
        report
            .measured
            .iter()
            .all(|m| m.chain.len() == 4 && m.loudness.true_peak_dbtp <= -1.)
    );
    assert!(report.album.unwrap().true_peak_dbtp <= -1.);
    let audio = engine.album.prepared().unwrap();
    engine.album.play(Some(1), 0., false).unwrap();
    let mut live = Vec::new();
    engine.render_into((audio.samples().len() / 2) as u64, &mut live).unwrap();
    assert_eq!(live.len(), audio.samples().len());
    assert_eq!(live.iter().zip(audio.samples()).position(|(x, y)| x != y), None);
    let reports = crate::delivery::export_album(&audio, root.path(), "Album", "Artist", -1.).unwrap();
    let program = reports.iter().find(|r| r.bits == 24 && r.tags.track == 0).unwrap();
    assert_eq!(program.gain_db, 0.);
    let mut wav = hound::WavReader::open(&program.path).unwrap();
    assert_eq!(wav.len() as usize, live.len());
    for (sample, code) in live.iter().zip(wav.samples::<i32>()) {
        // The only residual allowed is TPDF dither plus rounding.
        assert!((f64::from(*sample) * 8388608. - f64::from(code.unwrap())).abs() <= 1.5);
    }
}

#[test]
fn album_keeps_an_unavailable_insert_in_the_session_graph() {
    let engine = engine();
    let mut copy = engine.mixdown.as_it_is();
    let owner = effect_chains::Owner::Master;
    let mut block = signal::Block::signal("7", "eq");
    block.unloaded = true;
    let chain = signal::Chain::serial("master", vec![block]);
    copy.state.effects = effect_chains::EffectChains::from_parts(
        [effect_chains::OwnedChain {
            owner,
            chain: chain.clone(),
        }],
        |_| true,
    );
    let (make, why) = copy.split_album().unwrap();
    assert!(why.is_some());
    assert_eq!(copy.state.effects.chain(owner), Some(&chain));
    assert!(make(&Default::default()).unwrap().process.is_none());
}

#[test]
fn monitor_controls_leave_render_bounce_freeze_and_album_samples_unchanged() {
    use serde_json::json;
    fn outputs(monitor: Option<(&str, &str)>) -> (Vec<u8>, Vec<f32>, Vec<f32>, Vec<f32>) {
        let root = tempfile::tempdir().unwrap();
        let folders = Folders {
            songs: root.path().join("Songs"),
            setlists: root.path().join("Setlists"),
        };
        let engine = engine();
        let folder = make_song(&engine, &folders.songs, 1);
        engine
            .project
            .execute_all(vec![project::ProjectAction::Track(track::TrackAction::AddTrack {
                track: track::Track::new(track::TrackId(2), "Empty"),
            })])
            .unwrap();
        let run = |body| engine.run(request(body)).unwrap();
        if let Some((mode, solo)) = monitor {
            run(
                json!({"action":"audio_output.set_monitor","mode":mode,"cut":true,"dim":true,"dim_db":-30,"reference_db":-42,"level_db":-60}),
            );
            run(json!({"action":"audio_output.toggle_monitor","control":"reference"}));
            assert_eq!(engine.device_settings().output.monitor.level_db, -42);
            run(json!({"action":"mixer.set_solo_mode","mode":solo}));
            run(json!({"action":"mixer.set_solo","id":2,"soloed":true}));
        }
        engine.save().unwrap();
        let render = engine.render_song_wav().unwrap().0;
        let floats = |path: &Path| {
            hound::WavReader::open(path)
                .unwrap()
                .into_samples::<f32>()
                .map(Result::unwrap)
                .collect::<Vec<_>>()
        };
        let item::ItemAction::AddItem { item } = engine.freeze_in(track::TrackId(1), 0., &folder).unwrap() else {
            panic!()
        };
        let frozen = floats(&folder.join(audio_item::AudioItem::from_data(&item.data).unwrap().source.0));
        run(json!({"action":"listen.start_bounce","sample":"float32","tail_ms":200,"tail_until_db":null}));
        engine.bounces.wait();
        let report = engine.bounces.read(None).unwrap();
        let bounced = floats(Path::new(&report.songs[0].files[0].path));
        engine.open_setlists(folders);
        let store = engine.setlist_store().unwrap();
        let id = SetlistId("album".into());
        store
            .execute(SetlistAction::CreateSetlist {
                id: id.clone(),
                name: "Album".into(),
                details: Details::default(),
            })
            .unwrap();
        store
            .execute(SetlistAction::AddEntry {
                setlist: id,
                piece: Piece::song(SongId("song-1".into()), "Song 1"),
                at: None,
            })
            .unwrap();
        run(json!({"action":"listen.album","command":{"op":"prepare","setlist":"album"}}));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while engine.album.read().preparing {
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        let audio = engine.album.prepared().unwrap();
        let reports = crate::delivery::export_album(&audio, root.path(), "Album", "Artist", -1.).unwrap();
        let program = reports.iter().find(|r| r.bits == 24 && r.tags.track == 0).unwrap();
        let wav = hound::WavReader::open(&program.path).unwrap();
        assert_eq!(wav.len() as usize, audio.samples().len());
        for (sample, code) in audio.samples().iter().zip(wav.into_samples::<i32>()) {
            assert!((f64::from(*sample) * 8388608. - f64::from(code.unwrap())).abs() <= 1.5);
        }
        for samples in [&frozen[..], &bounced[..], audio.samples()] {
            assert!(samples.iter().any(|x| x.abs() > 0.01));
        }
        (render, frozen, bounced, audio.samples().to_vec())
    }
    let baseline = outputs(None);
    for setting in [("mono", "pfl"), ("difference", "afl"), ("left", "pfl"), ("right", "afl")] {
        let heard = outputs(Some(setting));
        assert!(baseline.0 == heard.0, "render {setting:?}");
        assert!(baseline.1 == heard.1, "freeze {setting:?}");
        assert!(baseline.2 == heard.2, "bounce {setting:?}");
        assert!(baseline.3 == heard.3, "album {setting:?}");
    }
}

#[test]
fn album_readings_require_the_same_song_recording_and_order() {
    let root = tempfile::tempdir().unwrap();
    let folders = Folders {
        songs: root.path().join("Songs"),
        setlists: root.path().join("Setlists"),
    };
    let engine = engine();
    let folder = make_song(&engine, &folders.songs, 1);
    engine.open_setlists(folders);
    let store = engine.setlist_store().unwrap();
    let id = SetlistId("remembered".into());
    store
        .execute(SetlistAction::CreateSetlist {
            id: id.clone(),
            name: "Album".into(),
            details: Details::default(),
        })
        .unwrap();
    store
        .execute(SetlistAction::AddEntry {
            setlist: id.clone(),
            piece: Piece::song(SongId("song-1".into()), "Song 1"),
            at: None,
        })
        .unwrap();
    let run = |body| engine.run(request(body)).unwrap();
    run(serde_json::json!({"action":"listen.album","command":{"op":"prepare","setlist":"remembered"}}));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let old = loop {
        if let Some(saved) = engine.previous_album("remembered") {
            break saved;
        }
        assert!(std::time::Instant::now() < deadline, "{:?}", engine.album.read().error);
        std::thread::yield_now();
    };
    assert_eq!(old.measured.len(), 1);
    let wav = folder.join("Media/song1.wav");
    write_wav(&wav, 0.5, SONG);
    assert!(engine.previous_album("remembered").is_none());
    write_wav(&wav, 0.125, SONG);
    assert!(engine.previous_album("remembered").is_some());
    run(serde_json::json!({"action":"item.set_rate","id":1,"rate":0.85}));
    assert!(engine.previous_album("remembered").is_none());
}
