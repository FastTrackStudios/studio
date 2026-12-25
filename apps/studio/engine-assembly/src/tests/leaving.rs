//! What a song keeps as it's left for another or as the app ends: a song
//! with no folder of its own (imported) gets one once it's edited, a
//! recording is stopped and in its song, and what the engine did by itself
//! is said.

use super::studio_parts;

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use crate::{Config, Engine, Output, UntitledHome};
use mixer::{Input, MixerAction};
use project::{Project as _, ProjectAction};
use serde_json::{Value, json};
use setlist::{Details, EntryId, PerformAction, Piece, SetlistAction, SetlistId, SetlistStore as _};
use song::SongId;
use track::{Track, TrackAction, TrackId};

const BLOCK: u32 = 512;

fn bare() -> Engine {
    studio_parts::start(Config {
        output: Output::Offline,
        block_frames: BLOCK,
        loopback: Some(audio_device::Latency {
            input_frames: 200,
            output_frames: 400,
        }),
        ..Config::default()
    })
    .expect("the offline output always opens")
}

/// An engine that keeps songs with no folder in `songs`, and the folders it
/// said it kept.
fn keeping(songs: &Path) -> (Engine, Arc<Mutex<Vec<PathBuf>>>) {
    let engine = bare();
    let said = Arc::new(Mutex::new(Vec::new()));
    let (songs, says) = (songs.to_path_buf(), said.clone());
    engine.keep_untitled_in(UntitledHome {
        folder: Box::new(move |name| songs.join(name.unwrap_or("Untitled"))),
        saved: Box::new(move |folder| says.lock().unwrap().push(folder.to_path_buf())),
    });
    (engine, said)
}

/// `<root>/<name>.json`: a project that isn't a session, one track named so.
fn project_file(root: &Path, name: &str) -> PathBuf {
    let file = root.join(format!("{name}.json"));
    std::fs::write(&file, format!(r#"{{"tracks": [{{"id": 1, "name": "{name}"}}], "items": []}}"#)).unwrap();
    file
}

fn add(engine: &Engine, id: u64, name: &str) {
    engine
        .project
        .execute(ProjectAction::Track(TrackAction::AddTrack {
            track: Track::new(TrackId(id), name),
        }))
        .unwrap();
}

fn names(engine: &Engine) -> Vec<String> {
    engine.project.state().tracks.all().iter().map(|track| track.name.clone()).collect()
}

/// The song in `folder`, as another start of the app reads it.
fn read(folder: &Path) -> Vec<String> {
    let engine = bare();
    engine.open(folder).unwrap();
    names(&engine)
}

fn run(engine: &Engine, name: &str, mut value: Value) {
    value["action"] = json!(name);
    let body: action_call::Value = serde_json::from_value(value).expect("an object");
    engine
        .run(actions::Request {
            by: session::Author::LOCAL,
            action: actions::Action::from_value(body).expect("an action"),
        })
        .unwrap_or_else(|why| panic!("{name}: {why}"));
}

/// Track 1, armed on input 0, recording for a few blocks and going on.
fn record(engine: &Engine) {
    add(engine, 1, "Mic");
    engine
        .project
        .execute_all(vec![
            ProjectAction::Mixer(MixerAction::SetInput {
                id: TrackId(1),
                input: Some(Input::Audio { channel: 0 }),
                port: None,
            }),
            ProjectAction::Mixer(MixerAction::SetRecordArm {
                id: TrackId(1),
                armed: true,
            }),
        ])
        .unwrap();
    run(engine, "recorder.start_recording", json!({}));
    engine.render_wav(4 * u64::from(BLOCK)).unwrap();
    assert!(engine.recorder_state().recording());
}

#[test]
fn an_edited_import_is_a_song_of_its_own_once_another_is_imported() {
    let root = tempfile::tempdir().unwrap();
    let songs = root.path().join("Songs");
    let (engine, said) = keeping(&songs);
    engine.open(&project_file(root.path(), "First")).unwrap();
    assert!(!engine.is_unkept(), "only opened");
    assert_eq!(engine.untitled_home(), None);
    add(&engine, 2, "Added");
    assert!(engine.is_unkept());
    assert_eq!(engine.untitled_home(), Some(songs.join("First")));

    engine.open(&project_file(root.path(), "Second")).unwrap();
    assert_eq!(*said.lock().unwrap(), [songs.join("First")]);
    assert_eq!(engine.session_folder(), None, "the second isn't put in the first's folder");
    assert_eq!(names(&engine), ["Second"]);
    assert!(!engine.is_unkept());
    assert_eq!(read(&songs.join("First")), ["First", "Added"]);
}

#[test]
fn an_edited_import_is_kept_when_a_song_opens_and_when_the_app_ends() {
    let root = tempfile::tempdir().unwrap();
    let songs = root.path().join("Songs");
    let saved = root.path().join("Saved");
    let (engine, _) = keeping(&songs);
    engine.new_session(&saved).unwrap();
    engine.save().unwrap();
    drop(engine);

    let (engine, _) = keeping(&songs);
    engine.open(&project_file(root.path(), "Left")).unwrap();
    add(&engine, 2, "Added");
    engine.open(&saved).unwrap();
    assert_eq!(read(&songs.join("Left")), ["Left", "Added"]);
    drop(engine);

    let (engine, _) = keeping(&songs);
    engine.open(&project_file(root.path(), "Quit")).unwrap();
    add(&engine, 2, "Added");
    engine.finish();
    // Read while the engine is still held, as a thread of the app may.
    assert_eq!(read(&songs.join("Quit")), ["Quit", "Added"]);
}

#[test]
fn an_import_only_looked_at_leaves_nothing_behind() {
    let root = tempfile::tempdir().unwrap();
    let songs = root.path().join("Songs");
    let (engine, said) = keeping(&songs);
    engine.open(&project_file(root.path(), "First")).unwrap();
    engine.open(&project_file(root.path(), "Second")).unwrap();
    engine.finish();
    assert!(!songs.exists() && said.lock().unwrap().is_empty());

    // A command that was given no place for them writes none, edited or not.
    let engine = bare();
    engine.open(&project_file(root.path(), "Third")).unwrap();
    add(&engine, 2, "Added");
    engine.finish();
    assert_eq!((engine.is_unkept(), engine.session_folder()), (false, None));
}

#[test]
fn a_song_that_cant_be_kept_stays_open_and_is_kept_at_the_next_try() {
    let root = tempfile::tempdir().unwrap();
    let songs = root.path().join("Songs");
    // A file where the Songs folder would be.
    std::fs::write(&songs, "").unwrap();
    let (engine, said) = keeping(&songs);
    engine.open(&project_file(root.path(), "First")).unwrap();
    add(&engine, 2, "Added");
    let home = engine.untitled_home().unwrap();
    engine.keep_untitled(&home).unwrap_err();
    assert!(engine.is_unkept() && said.lock().unwrap().is_empty());
    assert_eq!(names(&engine), ["First", "Added"]);

    std::fs::remove_file(&songs).unwrap();
    assert_eq!(engine.keep_untitled(&home), Ok(home.clone()));
    assert!(!engine.is_unkept());
    assert_eq!(
        engine.keep_untitled(&songs.join("Elsewhere")),
        Ok(home.clone()),
        "asked for again, it has a folder"
    );
    assert!(!songs.join("Elsewhere").exists());
    engine.finish();
    assert_eq!(read(&home), ["First", "Added"]);
}

/// Quit while it records: stopped, and the take is in the song.
#[test]
fn a_recording_going_on_as_the_app_ends_is_in_its_song() {
    let root = tempfile::tempdir().unwrap();
    let song = root.path().join("Song");
    let engine = bare();
    engine.new_session(&song).unwrap();
    record(&engine);
    engine.finish();
    assert!(!engine.recorder_state().recording());
    let again = bare();
    again.open(&song).unwrap();
    assert_eq!(again.project.state().items.on(TrackId(1)).count(), 1);
}

#[test]
fn a_recording_that_stops_by_itself_is_said_once_and_one_stopped_by_hand_isnt() {
    let root = tempfile::tempdir().unwrap();
    let (first, second) = (root.path().join("First"), root.path().join("Second"));
    let engine = bare();
    engine.new_session(&second).unwrap();
    engine.new_session(&first).unwrap();
    record(&engine);
    run(&engine, "recorder.stop_recording", json!({}));
    engine.link_tick(engine.midi_now_us());
    assert_eq!(engine.take_told(), None);

    run(&engine, "recorder.start_recording", json!({}));
    engine.render_wav(4 * u64::from(BLOCK)).unwrap();
    engine.session.open(&second).unwrap();
    engine.link_tick(engine.midi_now_us());
    let told = engine.take_told().expect("said");
    assert!(told.contains("Recording stopped: another song is open"), "{told}");
    assert_eq!(engine.take_told(), None, "once");
}

/// Another song opened by hand while a set plays its first: going to the
/// first again opens it, rather than playing the one opened by hand.
#[test]
fn a_sets_song_is_opened_again_after_another_was_opened_by_hand() {
    let root = tempfile::tempdir().unwrap();
    let folders = setlist_files::Folders {
        songs: root.path().join("Songs"),
        setlists: root.path().join("Setlists"),
    };
    let engine = bare();
    for n in 1..=2 {
        engine.new_session(&folders.songs.join(format!("Song {n}"))).unwrap();
        add(&engine, 1, &format!("Song {n}"));
        engine.save().unwrap();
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
    store
        .execute(SetlistAction::AddEntry {
            setlist: id.clone(),
            piece: Piece::song(SongId("song-1".into()), ""),
            at: None,
        })
        .unwrap();
    engine.perform(PerformAction::OpenSetlist { setlist: id, from: None }).unwrap();
    assert_eq!(names(&engine), ["Song 1"]);
    engine.open(&folders.songs.join("Song 2")).unwrap();
    engine.perform(PerformAction::GoToSong { entry: EntryId(1) }).unwrap();
    assert!(engine.session_folder().unwrap().ends_with("Song 1"));
    assert_eq!(names(&engine), ["Song 1"]);
}
