//! A song old Studio saved, in the engine: opening it is refused with the
//! import offered and nothing written; `project_file.import_old_session`
//! makes a new session folder from it as one step, saved, and leaves the
//! old song byte for byte as it was. The song is old Studio's one-file
//! layout, written by its own writer (`old-session`'s fixtures, copied).

use super::studio_parts;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::{Config, Engine, OpenError, Output};
use actions::{Action, Refusal, Request};
use project::{HistoryAction, Project as _, ProjectAction, ProjectState};
use serde_json::{Value, json};
use session::{Author, DeviceId, PersonId};

fn offline() -> Engine {
    studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .expect("the offline output always opens")
}

fn run(engine: &Engine, name: &str, mut value: Value) -> Result<Option<Value>, Refusal> {
    value["action"] = json!(name);
    let body: action_call::Value = serde_json::from_value(value.clone()).expect("an object");
    let action = Action::from_value(body).unwrap_or_else(|why| panic!("{name}: {why}: {value}"));
    engine.run(Request {
        by: Author {
            person: PersonId(1),
            device: DeviceId(1),
        },
        action,
    })
}

/// The old song, copied into `dir`: its song folder.
fn old_song(dir: &Path) -> PathBuf {
    let song = dir.join("Old").join("Small Song");
    std::fs::create_dir_all(&song).unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/old-session/Small Song/Small Song.session");
    std::fs::copy(fixture, song.join("Small Song.session")).unwrap();
    song
}

/// Every file under `folder`, with its bytes.
fn contents(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut stack = vec![folder.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else {
                out.insert(path.strip_prefix(folder).unwrap().to_path_buf(), std::fs::read(&path).unwrap());
            }
        }
    }
    out
}

#[test]
fn opening_an_old_song_is_refused_with_the_import_offered_and_nothing_written() {
    let dir = tempfile::tempdir().unwrap();
    let song = old_song(dir.path());
    let before = contents(&song);
    let engine = offline();
    for path in [song.clone(), song.join("Small Song.session")] {
        let refused = engine.open(&path).err();
        assert!(
            matches!(refused, Some(OpenError::OldSession { ref format, .. }) if format == "one_file"),
            "{}: {refused:?}",
            path.display()
        );
        assert!(
            refused
                .map(|why| why.to_string())
                .unwrap_or_default()
                .contains("import_old_session")
        );
    }
    assert!(matches!(engine.new_session(&song), Err(OpenError::OldSession { .. })));
    let opened = run(&engine, "project_file.open_session", json!({ "path": song.display().to_string() }));
    assert!(
        matches!(opened, Err(Refusal::ProjectFile(project_file::ProjectFileError::OldSession { .. }))),
        "{opened:?}"
    );
    assert_eq!(contents(&song), before, "nothing written in the old song");
}

#[test]
fn importing_makes_a_new_session_from_it_as_one_step_and_leaves_it_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let song = old_song(dir.path());
    let before = contents(&song);
    let to = dir.path().join("New").join("Small Song");
    let engine = offline();
    let answer = run(
        &engine,
        "project_file.import_old_session",
        json!({ "from": song.display().to_string(), "to": to.display().to_string() }),
    )
    .expect("it imports")
    .expect("it answers");
    assert_eq!(answer["done"], "imported");
    assert_eq!(answer["format"], "one_file");
    assert_eq!(answer["title"], "Small Song");
    assert_eq!(answer["not_carried"], json!([]));

    // What the importer builds, in a session folder of its own, saved.
    let expected = old_session::open(&song, &to).expect("it opens");
    let built = ProjectState::default().apply_all(&expected.actions).expect("it builds");
    assert_eq!(answer["actions"], json!(expected.actions.len()));
    assert!(engine.project.state() == built, "the engine holds what the old song is");
    assert!(to.join(session_history::HISTORY).is_file());
    assert!(to.join("Small Song.session").is_file());
    assert_eq!(engine.session_folder().as_deref(), Some(to.as_path()));
    let kick = built
        .items
        .all()
        .iter()
        .find(|item| item.track == track::TrackId(2))
        .expect("the kick's item");
    assert_eq!(
        kick.data.get("source"),
        Some(&item::KindValue::Text("../../Old/Small Song/Media/Kick.wav".into())),
        "media found from the new folder"
    );

    // Opened again, the new folder is the same song.
    let again = offline();
    again.open(&to).expect("the new session opens");
    assert!(again.project.state() == built);

    // One undo takes the import back.
    engine
        .project
        .execute_all(vec![ProjectAction::History(HistoryAction::Undo)])
        .expect("undo");
    assert!(engine.project.state().tracks.all().is_empty(), "one step");

    // Importing into a session that's there is refused.
    let twice = run(
        &engine,
        "project_file.import_old_session",
        json!({ "from": song.display().to_string(), "to": to.display().to_string() }),
    );
    assert!(twice.is_err(), "{twice:?}");
    assert_eq!(contents(&song), before, "the old song is byte for byte as it was");
}

#[test]
fn importing_into_its_own_folder_converts_it_there_and_keeps_the_old_in_backups() {
    let dir = tempfile::tempdir().unwrap();
    let song = old_song(dir.path());
    std::fs::write(song.join("Small Song.session-wal"), b"wal").unwrap();
    let before = contents(&song);
    let engine = offline();
    let answer = run(
        &engine,
        "project_file.import_old_session",
        json!({ "from": song.display().to_string(), "to": song.display().to_string() }),
    )
    .expect("it converts")
    .expect("it answers");
    assert_eq!(answer["done"], "imported");

    // The old files, byte for byte, in Backups/; the new session where they were.
    let kept: BTreeMap<PathBuf, Vec<u8>> = before
        .into_iter()
        .map(|(path, bytes)| (Path::new("Backups").join(path), bytes))
        .collect();
    let after = contents(&song);
    assert!(
        kept.iter().all(|(path, bytes)| after.get(path) == Some(bytes)),
        "the old song kept in Backups/"
    );
    assert!(song.join(session_history::HISTORY).is_file());
    assert!(
        !std::fs::read(song.join("Small Song.session"))
            .unwrap()
            .starts_with(b"SQLite format 3"),
        "the session is text now"
    );
    let built = engine.project.state();
    let kick = built
        .items
        .all()
        .iter()
        .find(|item| item.track == track::TrackId(2))
        .expect("the kick's item");
    assert_eq!(
        kick.data.get("source"),
        Some(&item::KindValue::Text("Media/Kick.wav".into())),
        "media paths as they were"
    );

    // It opens again as a session, no longer an old song.
    let again = offline();
    again.open(&song).expect("the converted song opens");
    assert!(again.project.state() == built);
}

#[test]
fn the_old_songs_media_is_copied_when_asked_and_played_from_the_new_folder() {
    let dir = tempfile::tempdir().unwrap();
    let song = old_song(dir.path());
    std::fs::create_dir(song.join("Media")).unwrap();
    std::fs::write(song.join("Media/Kick.wav"), b"kick").unwrap();
    std::fs::write(song.join("Media/Snare.wav"), b"snare").unwrap();
    let before = contents(&song);
    let engine = offline();
    let to = dir.path().join("New").join("Small Song");
    let answer = run(
        &engine,
        "project_file.import_old_session",
        json!({ "from": song.display().to_string(), "to": to.display().to_string(), "copy_media": true }),
    )
    .expect("it imports")
    .expect("it answers");
    assert_eq!(answer["media_copied"], json!(["Media/Kick.wav", "Media/Snare.wav"]));
    let not_copied: Vec<&str> = answer["media_not_copied"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| file["path"].as_str().unwrap().rsplit('/').next().unwrap())
        .collect();
    assert_eq!(
        not_copied,
        ["Kick 2.wav", "Vocal 1.wav", "Vocal 2.wav"],
        "the ones that aren't there"
    );
    assert_eq!(std::fs::read(to.join("Media/Kick.wav")).unwrap(), b"kick");
    assert_eq!(contents(&song), before, "the old song as it was");
    let state = engine.project.state();
    let played: std::collections::BTreeSet<&str> = audio_item::sources(state.items.all()).collect();
    assert!(
        played.contains("Media/Kick.wav") && played.contains("Media/Snare.wav"),
        "{played:?}"
    );

    // One undo still takes the whole import back.
    engine
        .project
        .execute_all(vec![ProjectAction::History(HistoryAction::Undo)])
        .expect("undo");
    assert!(engine.project.state().tracks.all().is_empty());
}
