//! Reference mode through the assembly, offline: two songs, each a muted
//! `Reference` track and a drum track of its own level. In reference mode
//! only each song's reference is heard (the session's mute aside), the
//! drums' files are never loaded, song 1 still rolls into song 2 on the
//! sample, and switching back hears the drums again with no session
//! changed. It's saved with the setlist.

use super::studio_parts;
use std::path::{Path, PathBuf};

use crate::{Config, Engine, EngineAction, Output};
use setlist::{Details, EntryId, Hearing, PerformAction, Piece, SetPerformer, SetlistAction, SetlistId, SetlistStore};
use setlist_files::Folders;
use song::SongId;
use time::SampleRate;
use transport::{Transport as _, TransportAction};

const RATE: u32 = 48_000;
/// Each song is half a second: song 1 ends on frame 24,000.
const SONG: u32 = RATE / 2;

/// Song `n`'s reference, and its drums: one sample value each, all through.
fn reference(n: u32) -> f32 {
    n as f32 / 8.0
}

fn drums(n: u32) -> f32 {
    n as f32 / 32.0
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

/// `Songs/Song <n>/`: a `Reference` track the session mutes and a `Drums`
/// track, each one item of its own media, a section over the song; made
/// and saved through the engine.
fn make_song(engine: &Engine, songs: &Path, n: u32) -> PathBuf {
    let folder = songs.join(format!("Song {n}"));
    engine.new_session(&folder).unwrap();
    write_wav(&folder.join(format!("Media/reference{n}.wav")), reference(n), SONG);
    write_wav(&folder.join(format!("Media/drums{n}.wav")), drums(n), SONG);
    let description = folder.join("song.json");
    std::fs::write(
        &description,
        format!(
            r#"{{"tracks": [{{"id": 1, "name": "Reference"}}, {{"id": 2, "name": "Drums"}}],
                "items": [
                    {{"id": 1, "track": 1, "kind": "audio", "position": 0, "length": 0.5, "data": {{"source": "Media/reference{n}.wav"}}}},
                    {{"id": 2, "track": 2, "kind": "audio", "position": 0, "length": 0.5, "data": {{"source": "Media/drums{n}.wav"}}}}
                ]}}"#
        ),
    )
    .unwrap();
    engine.open(&description).unwrap();
    engine
        .execute(EngineAction::Project(project::ProjectAction::Mixer(mixer::MixerAction::SetMute {
            id: mixer::StripId::Track(track::TrackId(1)),
            muted: true,
        })))
        .unwrap();
    engine.save().unwrap();
    std::fs::remove_file(description).unwrap();
    folder
}

fn session_text(folder: &Path) -> String {
    let name = folder.file_name().unwrap().to_string_lossy().into_owned();
    std::fs::read_to_string(folder.join(format!("{name}.session"))).unwrap()
}

/// The one setlist file under `folder`, as text.
fn setlist_text(folder: &Path) -> String {
    let file = std::fs::read_dir(folder)
        .unwrap()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| path.extension().is_some_and(|ext| ext == "setlist"));
    std::fs::read_to_string(file.expect("a setlist file")).unwrap()
}

/// The left side of frame `n` of interleaved stereo.
fn left(samples: &[f32], n: usize) -> f32 {
    samples[n * 2]
}

/// A block of `frames` rendered from where the song is now; the left side
/// of its last frame (past the declick).
fn heard(engine: &Engine) -> f32 {
    let mut samples = Vec::new();
    engine.render_into(1024, &mut samples).unwrap();
    left(&samples, 1000)
}

/// Song 1 played from its start and rendered a little: what it sounds like.
fn song_1(engine: &Engine, performer: &setlist::SetPerformerRef) -> f32 {
    performer.perform(PerformAction::GoToSong { entry: EntryId(1) }).unwrap();
    engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
    let level = heard(engine);
    performer.perform(PerformAction::StopSetlist).unwrap();
    level
}

fn wait_ready(engine: &Engine) -> crate::Readiness {
    // The songs are made ready on a thread of the engine's: two tiny songs.
    for _ in 0..2_000 {
        if let Some(ready) = engine.setlist_ready().filter(|ready| ready.done) {
            return ready;
        }
        std::thread::yield_now();
        std::thread::park_timeout(std::time::Duration::from_millis(5));
    }
    panic!("the setlist was never made ready");
}

#[test]
fn reference_mode_hears_only_the_references_loads_nothing_else_and_changes_no_song() {
    let root = tempfile::tempdir().unwrap();
    let folders = Folders {
        songs: root.path().join("Songs"),
        setlists: root.path().join("Setlists"),
    };
    let engine = engine();
    let songs: Vec<PathBuf> = (1..=2).map(|n| make_song(&engine, &folders.songs, n)).collect();
    let saved: Vec<String> = songs.iter().map(|folder| session_text(folder)).collect();
    engine.open_setlists(folders.clone());
    let store = engine.setlist_store().unwrap();
    let id = SetlistId("rehearsal".into());
    store
        .execute(SetlistAction::CreateSetlist {
            id: id.clone(),
            name: "Rehearsal".into(),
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
    assert_eq!(
        wait_ready(&engine).loaded,
        4,
        "as each session says: both files of both songs made ready"
    );
    let stems = song_1(&engine, &performer);
    assert!(stems != 0.0, "the drums are heard");

    // Reference mode: the reference alone, heard though the session mutes it.
    engine.hear(Hearing::Reference).unwrap();
    assert_eq!(
        (engine.hearing(), performer.performance().unwrap().hearing),
        (Hearing::Reference, Hearing::Reference)
    );
    assert_eq!(
        wait_ready(&engine).loaded,
        2,
        "made ready again: each song's reference file, nothing else"
    );
    let by_reference = song_1(&engine, &performer);
    assert!(by_reference != 0.0, "the reference is heard");
    assert_eq!(
        by_reference / stems,
        reference(1) / drums(1),
        "the reference alone, the drums left out"
    );
    // Saved with the setlist.
    let setlist = setlist_text(&folders.setlists);
    assert!(setlist.contains("\nhear reference\n"), "{setlist}");

    // Gapless: song 1 rolls into song 2 on its last sample, each heard by its reference.
    performer.perform(PerformAction::GoToSong { entry: EntryId(1) }).unwrap();
    performer.perform(PerformAction::PlaySetlist).unwrap();
    let mut samples = Vec::new();
    for _ in 0..(RATE * 3 / 4 / 1000) {
        engine.render_into(1000, &mut samples).unwrap();
    }
    assert_eq!(performer.performance().unwrap().current, EntryId(2), "song 2 is current");
    // Played from song 1's start at this render's first frame.
    let handover = SONG as usize;
    let (before, after) = (left(&samples, handover - 1), left(&samples, handover));
    assert!(before != 0.0 && after != 0.0, "both sound: {before}, {after}");
    assert_eq!(
        after / before,
        reference(2) / reference(1),
        "song 2's reference from its first frame"
    );
    performer.perform(PerformAction::StopSetlist).unwrap();

    // Off: the drums again, no song changed, and saved so.
    engine.hear(Hearing::Stems).unwrap();
    assert_eq!(song_1(&engine, &performer), stems, "as each session says again");
    let after: Vec<String> = songs.iter().map(|folder| session_text(folder)).collect();
    assert_eq!(after, saved, "no session changed");
    let setlist = setlist_text(&folders.setlists);
    assert!(!setlist.contains("hear "), "{setlist}");
}

#[test]
fn reference_mode_without_a_setlist_is_the_engine_s_and_the_next_setlist_opens_in_it() {
    let root = tempfile::tempdir().unwrap();
    let folders = Folders {
        songs: root.path().join("Songs"),
        setlists: root.path().join("Setlists"),
    };
    let engine = engine();
    make_song(&engine, &folders.songs, 1);
    // The song open, as its session says: the drums.
    engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
    let stems = heard(&engine);
    // The launch flag's way: before any setlist, the song open heard by its reference.
    engine.hear(Hearing::Reference).unwrap();
    assert_eq!(heard(&engine) / stems, reference(1) / drums(1));
    engine.execute(EngineAction::Transport(TransportAction::Stop)).unwrap();
    engine.open_setlists(folders.clone());
    let store = engine.setlist_store().unwrap();
    let id = SetlistId("solo".into());
    store
        .execute(SetlistAction::CreateSetlist {
            id: id.clone(),
            name: "Solo".into(),
            details: Details::default(),
        })
        .unwrap();
    store
        .execute(SetlistAction::AddEntry {
            setlist: id.clone(),
            piece: Piece::song(SongId("song-1".into()), ""),
            at: None,
        })
        .unwrap();
    let performer = engine.performer().unwrap();
    performer.perform(PerformAction::OpenSetlist { setlist: id, from: None }).unwrap();
    assert_eq!(performer.performance().unwrap().hearing, Hearing::Reference);
    assert_eq!(wait_ready(&engine).loaded, 1, "only the reference made ready");
}

/// Another app has the song open and plays it: none of its sound is made
/// here, nor any effect of it, whatever is done to it.
#[test]
fn a_song_another_app_plays_makes_no_sound_here_and_no_effect() {
    let root = tempfile::tempdir().unwrap();
    let plays = engine();
    let song = make_song(&plays, &root.path().join("Songs"), 1);
    let joined = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 256,
        rate: SampleRate::constant(RATE),
        heard_beside: true,
        ..Config::default()
    })
    .unwrap();
    let mut heard = Vec::new();
    for (engine, id) in [(&plays, "1"), (&joined, "2")] {
        engine.open(&song).unwrap();
        let processor = plugin_host::PluginId::parse("fts:delay").unwrap();
        let block = signal::Block::new(id.to_owned(), signal::BlockKind::from_processor(&processor, String::new()));
        let delay = effect_chains::EffectsAction {
            owner: effect_chains::Owner::Track(track::TrackId(2)),
            action: signal::ChainAction::AddBlock {
                layer: signal::MAIN.into(),
                block,
                at: None,
            },
        };
        engine
            .execute(EngineAction::Project(project::ProjectAction::Effects(delay)))
            .unwrap();
        engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
        let mut samples = Vec::new();
        engine.render_into(4_096, &mut samples).unwrap();
        let loudest = samples.iter().fold(0.0f32, |most, sample| most.max(sample.abs()));
        heard.push((loudest > 0.0, engine.effects_made() > 0));
        assert!(engine.transport.sent().playing, "it goes on all the same");
    }
    assert_eq!(
        heard,
        [(true, true), (false, false)],
        "(heard, an effect made): the one that plays, the one beside it"
    );
}
