//! A setlist's songs are all made ready when it opens (#1158: each song's
//! session, players and lights ahead), but only the song open sounds,
//! moves or lights: playing renders exactly the current song, as it
//! renders alone, and after a switch exactly the new one, from its start.
//! The owner heard every song opened play at once.
//!
//! Each song is a ramp whose samples say which song they are and where
//! (`ramp_wav`), on the offline output: what the setlist renders is nulled
//! against the same song rendered alone by an engine of its own.

use std::path::{Path, PathBuf};

use setlist::{Details, EntryId, PerformAction, Piece, SetPerformer as _, SetlistAction, SetlistId, SetlistStore as _};
use setlist_files::Folders;
use studio_engine::{Config, Engine, EngineAction, Output};
use time::SampleRate;
use transport::{Transport as _, TransportAction};

#[allow(dead_code, reason = "shared with follow.rs: this file uses one of its songs")]
mod follow_support;

const RATE: u32 = 48_000;
/// Rendered at a time: a block that doesn't divide a second.
const CHUNK: u64 = 1_000;

/// A mono 32-bit float WAV of `seconds`, frame `k` being `base + k × 1e-7`.
fn ramp_wav(path: &Path, base: f32, seconds: u32) {
    let spec = hound::WavSpec { channels: 1, sample_rate: RATE, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for k in 0..RATE * seconds {
        writer.write_sample(base + k as f32 * 1e-7).unwrap();
    }
    writer.finalize().unwrap();
}

fn offline() -> Engine {
    let engine = studio_engine::start(Config { output: Output::Offline, block_frames: 256, rate: SampleRate::constant(RATE), ..Config::default() }).unwrap();
    engine.execute(EngineAction::Transport(TransportAction::SetMetronome { on: false })).unwrap();
    engine
}

/// `Songs/Song <n>/`, saved through `engine`: `project` (as JSON), and
/// a ramp from `base` on `track` when there is one.
fn make_song(engine: &Engine, songs: &Path, n: u32, ramp: Option<(f32, u64)>, project: Option<project::ProjectState>) -> PathBuf {
    let folder = songs.join(format!("Song {n}"));
    engine.new_session(&folder).unwrap();
    let description = folder.join("song.json");
    let json = match (ramp, project) {
        (Some((base, track)), None) => {
            ramp_wav(&folder.join("Media/ramp.wav"), base, 10);
            format!(
                r#"{{"tracks": [{{"id": {track}, "name": "Song {n}"}}],
                    "items": [{{"id": 1, "track": {track}, "kind": "audio", "position": 0, "length": 10, "data": {{"source": "Media/ramp.wav"}}}}]}}"#
            )
        }
        (None, Some(project)) => serde_json::to_string(&project).unwrap(),
        _ => unreachable!("a ramp or a project"),
    };
    std::fs::write(&description, json).unwrap();
    engine.open(&description).unwrap();
    engine.save().unwrap();
    std::fs::remove_file(description).unwrap();
    folder
}

/// A setlist of `songs` (by entry, from 1) opened on `engine`, every song
/// made ready before it returns.
fn open_setlist(engine: &Engine, folders: Folders, songs: u32) -> setlist::SetPerformerRef {
    engine.open_setlists(folders);
    let store = engine.setlist_store().unwrap();
    let id = SetlistId("gig".into());
    store.execute(SetlistAction::CreateSetlist { id: id.clone(), name: "Gig".into(), details: Details::default() }).unwrap();
    for n in 1..=songs {
        store.execute(SetlistAction::AddEntry { setlist: id.clone(), piece: Piece::song(song::SongId(format!("song-{n}")), ""), at: None }).unwrap();
    }
    let performer = engine.performer().unwrap();
    performer.perform(PerformAction::OpenSetlist { setlist: id, from: None }).unwrap();
    let began = std::time::Instant::now();
    while !engine.setlist_ready().unwrap().done {
        assert!(began.elapsed() < std::time::Duration::from_secs(60), "every song made ready");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    performer
}

/// `frames` frames rendered by `engine`, interleaved stereo.
fn render(engine: &Engine, frames: u64) -> Vec<f32> {
    let mut all = Vec::with_capacity(frames as usize * 2);
    let mut chunk = Vec::new();
    for _ in 0..frames / CHUNK {
        engine.render_into(CHUNK, &mut chunk).unwrap();
        all.extend_from_slice(&chunk);
    }
    all
}

/// What the song in `folder` renders alone, from its start, playing:
/// `frames` frames, as an engine of its own opens it.
fn alone(folder: &Path, frames: u64) -> Vec<f32> {
    let engine = offline();
    engine.open(folder).unwrap();
    engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
    render(&engine, frames)
}

/// Where the two differ most, and at which sample (none when they null).
fn worst(heard: &[f32], expected: &[f32]) -> Option<(usize, f32, f32)> {
    assert_eq!(heard.len(), expected.len());
    heard.iter().zip(expected).enumerate().filter(|(_, (a, b))| (*a - *b).abs() > 1e-6).max_by(|x, y| (x.1.0 - x.1.1).abs().total_cmp(&(y.1.0 - y.1.1).abs())).map(|(k, (a, b))| (k, *a, *b))
}

/// The playhead, seconds.
fn playhead(engine: &Engine) -> f64 {
    let state = engine.transport.state();
    state.rate.seconds(state.position_at(engine.transport.now())).0
}

/// Three songs made ready (two on the same track id, one on another):
/// playing renders exactly song 1, 5 s of it, as it renders alone; after
/// going to song 3, exactly song 3 from its start; then song 2 the same.
#[test]
fn only_the_current_song_of_a_set_made_ready_sounds() {
    let root = tempfile::tempdir().unwrap();
    let folders = Folders { songs: root.path().join("Songs"), setlists: root.path().join("Setlists") };
    let engine = offline();
    let songs: Vec<PathBuf> = [(0.1_f32, 1_u64), (0.3, 1), (0.5, 7)].iter().enumerate().map(|(n, ramp)| make_song(&engine, &folders.songs, n as u32 + 1, Some(*ramp), None)).collect();
    let performer = open_setlist(&engine, folders, 3);
    assert_eq!(engine.setlist_ready().unwrap().ready, 3, "all three made ready");

    engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
    let five = u64::from(RATE) * 5;
    let heard = render(&engine, five);
    assert_eq!(worst(&heard, &alone(&songs[0], five)), None, "5 s of song 1, and nothing else: (sample, heard, song 1 alone)");
    assert!((playhead(&engine) - 5.0).abs() < 0.01, "the playhead 5 s on: {}", playhead(&engine));

    // Going to a song made ready: it comes in at its start, alone; the
    // songs not open stood still meanwhile (none of them is 5 s on).
    for (entry, folder) in [(3, &songs[2]), (2, &songs[1])] {
        performer.perform(PerformAction::GoToSong { entry: EntryId(entry) }).unwrap();
        let second = u64::from(RATE);
        let heard = render(&engine, second);
        assert_eq!(worst(&heard, &alone(folder, second)), None, "song {entry} from its start, and nothing else: (sample, heard, song {entry} alone)");
    }
}

/// The lights that leave the engine (what DMX out sends), universe 1.
fn universe(engine: &Engine) -> Vec<u8> {
    engine.lights().and_then(|lights| lights.universe(1).map(|universe| universe.to_vec())).unwrap_or_default()
}

/// The lights of the song in `folder` alone after `frames` frames playing.
fn lights_alone(folder: &Path, frames: u64) -> Vec<u8> {
    let engine = offline();
    engine.open(folder).unwrap();
    engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
    render(&engine, frames);
    universe(&engine)
}

/// Two lit songs (their lights at different places) and an unlit one, all
/// made ready: only the song open's show sends DMX. Song 1's lights as
/// alone; the unlit song's, none lit; song 2's as alone, from its start.
#[test]
fn only_the_current_songs_show_sends_dmx() {
    let root = tempfile::tempdir().unwrap();
    let folders = Folders { songs: root.path().join("Songs"), setlists: root.path().join("Setlists") };
    let engine = offline();
    let unlit = project::ProjectState::from(project::Parts { tracks: vec![track::Track::new(track::TrackId(1), "Nothing").into()], ..project::Parts::default() });
    let songs = [
        make_song(&engine, &folders.songs, 1, None, Some(follow_support::lit_song_from(0.5))),
        make_song(&engine, &folders.songs, 2, None, Some(follow_support::lit_song_from(2.0))),
        make_song(&engine, &folders.songs, 3, None, Some(unlit)),
    ];
    let performer = open_setlist(&engine, folders, 3);
    engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
    let three = u64::from(RATE) * 3;
    render(&engine, three);
    let lit = universe(&engine);
    assert!(lit.iter().any(|v| *v > 0), "song 1 lit 3 s in");
    assert_eq!(lit, lights_alone(&songs[0], three), "song 1's lights, as alone");

    performer.perform(PerformAction::GoToSong { entry: EntryId(3) }).unwrap();
    render(&engine, u64::from(RATE));
    assert!(universe(&engine).iter().all(|v| *v == 0), "the unlit song: nothing lit, {:?}", universe(&engine));

    performer.perform(PerformAction::GoToSong { entry: EntryId(2) }).unwrap();
    render(&engine, three);
    assert_eq!(universe(&engine), lights_alone(&songs[1], three), "song 2's lights from its start, as alone");
}

/// The residual of `heard` against `expected`, dB below `expected`'s RMS
/// (`-inf` when they null exactly), and `expected`'s RMS, dBFS.
fn null_db(heard: &[f32], expected: &[f32]) -> (f64, f64) {
    let rms = |samples: &mut dyn Iterator<Item = f64>| {
        let (sum, n) = samples.fold((0.0, 0usize), |(sum, n), x| (sum + x * x, n + 1));
        (sum / n.max(1) as f64).sqrt()
    };
    let signal = rms(&mut expected.iter().map(|x| f64::from(*x)));
    let residual = rms(&mut heard.iter().zip(expected).map(|(a, b)| f64::from(*a) - f64::from(*b)));
    (20.0 * (residual / signal).log10(), 20.0 * signal.log10())
}

/// The recital (`RECITAL_COPY`: a copy of its data), every song made
/// ready, on the offline output: 5 s after play nulled against the first
/// song alone, then a second after going to the fifth song against it
/// alone. Prints each residual.
#[test]
#[ignore = "needs a copy of the recital's data named by RECITAL_COPY"]
fn recital_plays_only_the_song_open() {
    let root = PathBuf::from(std::env::var("RECITAL_COPY").expect("RECITAL_COPY"));
    let engine = offline();
    engine.open_setlists(Folders { songs: root.join("Songs"), setlists: root.join("Setlists") });
    let performer = engine.performer().unwrap();
    performer.perform(PerformAction::OpenSetlist { setlist: SetlistId("recital".into()), from: None }).unwrap();
    while !engine.setlist_ready().unwrap().done {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    eprintln!("made ready: {:?}", engine.setlist_ready().unwrap());
    let song = |engine: &Engine| engine.session_folder().unwrap();
    engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
    let five = u64::from(RATE) * 5;
    let first = song(&engine);
    let heard = render(&engine, five);
    let (residual, level) = null_db(&heard, &alone(&first, five));
    eprintln!("{}: 5 s after play, against it alone: residual {residual:.1} dB (the song {level:.1} dBFS)", first.display());
    performer.perform(PerformAction::GoToSong { entry: EntryId(5) }).unwrap();
    let fifth = song(&engine);
    let second = u64::from(RATE);
    let heard = render(&engine, second);
    let (residual_5, level_5) = null_db(&heard, &alone(&fifth, second));
    eprintln!("{}: a second after going to it, against it alone: residual {residual_5:.1} dB (the song {level_5:.1} dBFS)", fifth.display());
    // What the residual is: by 100 ms, and against the song left carrying on.
    let expected = alone(&fifth, second);
    let tenth = (RATE / 10) as usize * 2;
    let by_tenth: Vec<String> = heard.chunks(tenth).zip(expected.chunks(tenth)).map(|(h, e)| format!("{:.1}", null_db(h, e).0)).collect();
    eprintln!("  by 100 ms: {}", by_tenth.join(" "));
    let difference: Vec<f32> = heard.iter().zip(&expected).map(|(h, e)| h - e).collect();
    let left_on: Vec<f32> = alone(&first, five + second).split_off(five as usize * 2);
    eprintln!("  the residual against {} carried on from 5 s: {:.1} dB", first.display(), null_db(&difference, &left_on).0);
    let (_, difference_level) = null_db(&vec![0.0; difference.len()], &difference);
    eprintln!("  the residual's own level {difference_level:.1} dBFS");
    assert!(residual < -60.0 && residual_5 < -60.0, "only the song open sounds");
}
