//! Two songs that each have a recording of the same relative name
//! (`Media/take.wav`) with another sound in it: from the first block after
//! the second opens, only its own is heard. However it opens: by hand, by
//! the session's action, or as a set's next song that wasn't made ready.

use super::studio_parts;
use std::path::{Path, PathBuf};

use crate::{Config, Engine, Output};
use setlist::{Details, EntryId, PerformAction, Piece, SetPerformer, SetlistAction, SetlistId, SetlistStore};
use setlist_files::Folders;
use song::SongId;
use time::SampleRate;
use transport::{Transport as _, TransportAction};

const RATE: u32 = 48_000;
/// Long enough that it's streamed, not held whole.
const SECONDS: u32 = 31;
const LOUD: f32 = 0.8;
const QUIET: f32 = 0.1;

fn engine() -> Engine {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 256,
        rate: SampleRate::constant(RATE),
        prepare_set: false,
        ..Config::default()
    })
    .unwrap();
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    engine
}

/// `Songs/<name>/`, one item over `Media/take.wav`, every frame at `level`.
fn make_song(engine: &Engine, songs: &Path, name: &str, level: f32) -> PathBuf {
    let folder = songs.join(name);
    engine.new_session(&folder).unwrap();
    std::fs::create_dir_all(folder.join("Media")).unwrap();
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(folder.join("Media/take.wav"), spec).unwrap();
    for _ in 0..RATE * SECONDS {
        writer.write_sample(level).unwrap();
    }
    writer.finalize().unwrap();
    let description = folder.join("song.json");
    std::fs::write(
        &description,
        format!(
            r#"{{"tracks": [{{"id": 1, "name": "Take"}}],
                "items": [{{"id": 1, "track": 1, "kind": "audio", "position": 0, "length": {SECONDS}, "data": {{"source": "Media/take.wav"}}}}]}}"#
        ),
    )
    .unwrap();
    engine.open(&description).unwrap();
    engine.save().unwrap();
    std::fs::remove_file(description).unwrap();
    folder
}

/// Two songs made and closed: an engine of its own opens them.
fn songs(songs: &Path) -> (PathBuf, PathBuf) {
    let maker = engine();
    (make_song(&maker, songs, "Song 1", LOUD), make_song(&maker, songs, "Song 2", QUIET))
}

/// The loudest and the last of the next 8,192 frames.
fn heard(engine: &Engine) -> (f32, f32) {
    let mut samples = Vec::new();
    engine.render_into(8_192, &mut samples).unwrap();
    let loudest = samples.iter().fold(0.0_f32, |most, sample| most.max(sample.abs()));
    (loudest, samples[samples.len() - 2].abs())
}

/// Only song 2 from here on: never louder than it, and heard.
fn only_the_quiet_one(engine: &Engine, how: &str) {
    let (loudest, last) = heard(engine);
    assert!(loudest <= QUIET * 1.01, "{how}: the first song's recording is heard, at {loudest}");
    assert!(last > QUIET / 2.0, "{how}: its own recording isn't heard ({last})");
}

#[test]
fn a_song_opened_plays_its_own_recording_of_the_same_name() {
    let root = tempfile::tempdir().unwrap();
    let (loud, quiet) = songs(root.path());
    let by_hand = |engine: &Engine, folder: &Path| {
        engine.open(folder).unwrap();
    };
    let by_action = |engine: &Engine, folder: &Path| {
        let body: action_call::Value = serde_json::from_value(serde_json::json!({
            "action": "project_file.open_session",
            "path": folder.display().to_string(),
        }))
        .unwrap();
        engine.run(actions::Request::from_value(body).unwrap()).unwrap();
    };
    type Open = fn(&Engine, &Path);
    let ways: [(&str, Open); 2] = [("by hand", by_hand), ("by the action", by_action)];
    for (how, open) in ways {
        let engine = engine();
        open(&engine, &loud);
        engine.transport.execute(TransportAction::Play).unwrap();
        assert!(heard(&engine).1 > QUIET * 3.0, "{how}: the first song plays");
        open(&engine, &quiet);
        only_the_quiet_one(&engine, how);
        // One that doesn't open leaves the song open, and heard.
        assert!(engine.open(&root.path().join("song.rpp")).is_err());
        only_the_quiet_one(&engine, how);
    }
}

#[test]
fn a_sets_song_not_made_ready_plays_its_own_recording_of_the_same_name() {
    let root = tempfile::tempdir().unwrap();
    let folders = Folders {
        songs: root.path().join("Songs"),
        setlists: root.path().join("Setlists"),
    };
    songs(&folders.songs);
    let engine = engine();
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
    let performer = engine.performer().unwrap();
    performer.perform(PerformAction::OpenSetlist { setlist: id, from: None }).unwrap();
    performer.perform(PerformAction::PlaySetlist).unwrap();
    assert!(heard(&engine).1 > QUIET * 3.0, "the first song plays");
    performer.perform(PerformAction::GoToSong { entry: EntryId(2) }).unwrap();
    only_the_quiet_one(&engine, "in a set");
}
