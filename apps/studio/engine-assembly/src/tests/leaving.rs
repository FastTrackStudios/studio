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
use transport::Transport as _;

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
        claim: Box::new(|_| Ok(())),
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
    // Whichever way it would be left, it isn't.
    let second = project_file(root.path(), "Second");
    assert!(matches!(engine.open(&second), Err(crate::OpenError::Unkept(_))));
    assert!(matches!(
        engine.new_session(&root.path().join("New")),
        Err(crate::OpenError::Unkept(_))
    ));
    assert_eq!(
        (names(&engine), engine.session_folder()),
        (vec!["First".into(), "Added".into()], None)
    );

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

/// What opens is a folder, so a copy saved beside a song opened the song,
/// and said it had opened the copy.
#[test]
fn a_copy_in_a_songs_folder_isnt_opened_as_that_song() {
    let root = tempfile::tempdir().unwrap();
    let (song, next) = (root.path().join("Song"), root.path().join("Next"));
    let engine = bare();
    engine.new_session(&song).unwrap();
    add(&engine, 1, "One");
    let file = engine.save().unwrap();
    let copy = song.join("Song v2.session");
    std::fs::copy(&file, &copy).unwrap();
    engine.new_session(&next).unwrap();

    let refused = engine.open(&copy).unwrap_err();
    assert!(refused.to_string().contains("a folder of its own"), "{refused}");
    let asked = json!({"action": "project_file.open_session", "path": copy.display().to_string()});
    let asked: action_call::Value = serde_json::from_value(asked).unwrap();
    let refused = engine.run(actions::Request::from_value(asked).unwrap());
    assert!(
        matches!(
            refused,
            Err(actions::Refusal::ProjectFile(
                project_file::ProjectFileError::InAnotherSongsFolder { .. }
            ))
        ),
        "{refused:?}"
    );
    assert_eq!(engine.session_folder(), Some(next), "the song open stays");
    engine.open(&file).unwrap();
    assert_eq!(names(&engine), ["One"]);
}

/// The playhead and the loop are places in a song: one opened from a file
/// starts at its beginning, whatever the one before it was left at.
#[test]
fn a_song_opened_starts_at_its_beginning() {
    use transport::TransportAction::{Seek, SetLoopRange, SetLooping};
    let root = tempfile::tempdir().unwrap();
    let (first, second) = (root.path().join("First"), root.path().join("Second"));
    let engine = bare();
    engine.new_session(&first).unwrap();
    add(&engine, 1, "One");
    let file = engine.save().unwrap();
    engine.new_session(&second).unwrap();
    for action in [
        SetLoopRange { start: 33.0, end: 35.0 },
        SetLooping { on: true },
        Seek { seconds: 25.0 },
    ] {
        engine.move_transport(action).unwrap();
    }
    engine.render_wav(4 * u64::from(BLOCK)).unwrap();
    assert!(engine.transport.state().looping, "round a stretch of the second song");

    engine.open_song_file(&file).unwrap();
    engine.render_wav(4 * u64::from(BLOCK)).unwrap();
    let state = engine.transport.state();
    assert_eq!(names(&engine), ["One"]);
    let at = state.position_at(engine.transport.now());
    assert_eq!((state.looping, state.playing, at.0), (false, false, 0));
}

/// Asked to keep a song, and another is open by the time it's done: that
/// one isn't put in the first's folder.
#[test]
fn a_song_kept_too_late_leaves_the_next_one_alone() {
    let root = tempfile::tempdir().unwrap();
    let songs = root.path().join("Songs");
    let (engine, _) = keeping(&songs);
    engine.open(&project_file(root.path(), "First")).unwrap();
    add(&engine, 2, "Added");
    let (document, home) = (engine.document(), engine.untitled_home().unwrap());
    engine.new_session(&root.path().join("Next")).unwrap();
    assert_eq!(engine.keep_untitled_of(document, &songs.join("Late")), Ok(None));
    assert!(!songs.join("Late").exists());
    assert!(engine.session_folder().unwrap().ends_with("Next"));
    assert_eq!(read(&home), ["First", "Added"], "kept as it was left");
}

/// A session joined and left again: a copy of theirs, kept only once it's
/// edited here.
#[test]
fn a_session_left_is_kept_only_once_its_edited_here() {
    let root = tempfile::tempdir().unwrap();
    let (engine, _) = keeping(&root.path().join("Songs"));
    engine.open(&project_file(root.path(), "Mine")).unwrap();
    engine.connect(&carrier::ConnectionAction::Share).unwrap_err();
    // As joining leaves it: theirs came in.
    engine.is_theirs();
    add(&engine, 2, "Theirs");
    assert!(!engine.is_unkept());
    engine.opened_untitled(None);
    assert!(!engine.is_unkept());
    add(&engine, 3, "Mine since");
    assert!(engine.is_unkept());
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

/// A set of `songs` songs under `root`, each a track named as its song,
/// opened at the first; and the folder they're in.
fn a_set(root: &Path, songs: u32) -> (Engine, PathBuf) {
    let folders = setlist_files::Folders {
        songs: root.join("Songs"),
        setlists: root.join("Setlists"),
    };
    let engine = bare();
    for n in 1..=songs {
        engine.new_session(&folders.songs.join(format!("Song {n}"))).unwrap();
        add(&engine, 1, &format!("Song {n}"));
        engine.save().unwrap();
    }
    engine.open_setlists(folders.clone());
    let store = engine.setlist_store().unwrap();
    let id = SetlistId("gig".into());
    let create = SetlistAction::CreateSetlist {
        id: id.clone(),
        name: "Gig".into(),
        details: Details::default(),
    };
    store.execute(create).unwrap();
    for n in 1..=songs {
        let add = SetlistAction::AddEntry {
            setlist: id.clone(),
            piece: Piece::song(SongId(format!("song-{n}")), ""),
            at: None,
        };
        store.execute(add).unwrap();
    }
    engine.perform(PerformAction::OpenSetlist { setlist: id, from: None }).unwrap();
    assert_eq!(names(&engine), ["Song 1"]);
    (engine, folders.songs)
}

/// Another song opened by hand while a set plays its first: going to the
/// first again opens it, rather than playing the one opened by hand.
#[test]
fn a_sets_song_is_opened_again_after_another_was_opened_by_hand() {
    let root = tempfile::tempdir().unwrap();
    let (engine, songs) = a_set(root.path(), 2);
    engine.open(&songs.join("Song 2")).unwrap();
    engine.perform(PerformAction::GoToSong { entry: EntryId(1) }).unwrap();
    assert!(engine.session_folder().unwrap().ends_with("Song 1"));
    assert_eq!(names(&engine), ["Song 1"]);
}

/// Kept by the window while it's open, then another imported: that one goes
/// in a song of its own, not over the one just kept.
#[test]
fn an_import_after_the_song_before_was_kept_doesnt_go_over_it() {
    let root = tempfile::tempdir().unwrap();
    let songs = root.path().join("Songs");
    let (engine, _) = keeping(&songs);
    engine.open(&project_file(root.path(), "First")).unwrap();
    add(&engine, 2, "Added");
    let home = engine.untitled_home().unwrap();
    engine.keep_untitled(&home).unwrap();
    engine.open(&project_file(root.path(), "Second")).unwrap();
    assert_eq!((names(&engine), engine.session_folder()), (vec!["Second".into()], None));
    assert!(!engine.is_unkept());
    assert_eq!(read(&home), ["First", "Added"]);
}

/// Somebody else's session joined is theirs: edited here, it's not saved as
/// a song of one's own.
#[test]
fn a_session_joined_is_never_kept_as_ones_own() {
    let root = tempfile::tempdir().unwrap();
    let (engine, _) = keeping(&root.path().join("Songs"));
    engine.open(&project_file(root.path(), "First")).unwrap();
    let network = carrier_fake::FakeNetwork::new();
    engine.session_host().attach(
        Arc::new(network.join(carrier::PeerId(1))),
        carrier::Connection::Joined {
            invite: carrier::Invite::loopback(4100),
        },
    );
    add(&engine, 2, "Theirs");
    assert!(!engine.is_unkept());
    assert_eq!(engine.untitled_home(), None);
}

/// Frames both ways until none is left, and the engines' own upkeep.
fn meet(engines: &[&Engine]) {
    for _ in 0..64 {
        let mut frames = 0;
        for engine in engines {
            let host = engine.session_host();
            host.heartbeat(0.0);
            host.announce();
            frames += host.receive(0.0).frames;
            engine.link_tick(engine.midi_now_us());
        }
        if frames == 0 {
            return;
        }
    }
}

/// Who shared the session is gone: what's done from then on is only here,
/// so it's kept; what was done with them there is theirs.
#[test]
fn what_is_done_once_the_others_are_gone_is_kept() {
    use carrier::ConnectionAction;
    let root = tempfile::tempdir().unwrap();
    let songs = root.path().join("Songs");
    let (host, _) = keeping(&root.path().join("Theirs"));
    let (guest, _) = keeping(&songs);
    let network = Arc::new(carrier_fake::FakeNetwork::new());
    for engine in [&host, &guest] {
        engine.set_session_network(network.clone());
    }
    host.open(&project_file(root.path(), "First")).unwrap();
    // Only looked at: theirs takes its place, and nothing is kept.
    guest.open(&project_file(root.path(), "Looked at")).unwrap();
    host.connect(&ConnectionAction::Share).unwrap();
    guest
        .connect(&ConnectionAction::Connect {
            invite: carrier::Invite::loopback(4100),
        })
        .unwrap();
    meet(&[&host, &guest]);
    assert_eq!(names(&guest), ["First"]);
    add(&guest, 2, "With them");
    meet(&[&host, &guest]);
    assert_eq!(names(&host), ["First", "With them"]);
    assert!(!guest.is_unkept());

    host.connect(&ConnectionAction::Disconnect).unwrap();
    meet(&[&guest]);
    assert!(!guest.is_unkept(), "a copy of theirs, and nothing of ours in it");
    add(&guest, 3, "Alone");
    assert!(guest.is_unkept());
    guest.open(&project_file(root.path(), "Second")).unwrap();
    assert_eq!(read(&songs.join("Untitled")), ["First", "With them", "Alone"]);
    assert_eq!(std::fs::read_dir(&songs).unwrap().count(), 1);
}

/// Recorded into with no folder yet: it's given one first, so the takes and
/// their log are in it from the start; and it's never moved meanwhile.
#[test]
fn a_song_with_no_folder_is_given_one_before_its_recorded_into() {
    let root = tempfile::tempdir().unwrap();
    let songs = root.path().join("Songs");
    let (engine, said) = keeping(&songs);
    engine.open(&project_file(root.path(), "First")).unwrap();
    engine
        .project
        .execute(ProjectAction::Track(TrackAction::RemoveTrack { id: TrackId(1) }))
        .unwrap();
    record(&engine);
    let home = songs.join("First");
    assert_eq!(engine.session_folder(), Some(home.clone()));
    assert_eq!(*said.lock().unwrap(), std::slice::from_ref(&home));
    engine.open(&project_file(root.path(), "Second")).unwrap();
    assert!(!engine.recorder_state().recording());
    assert_eq!(names(&engine), ["Second"]);
    let again = bare();
    again.open(&home).unwrap();
    let state = again.project.state();
    let takes: Vec<_> = state.items.on(TrackId(1)).collect();
    assert_eq!(takes.len(), 1);
    let files: Vec<String> = audio_item::sources(state.items.all()).map(ToOwned::to_owned).collect();
    assert_eq!(files.len(), 1);
    assert!(home.join(&files[0]).is_file(), "{files:?} beside the song");
}

#[test]
fn what_happened_is_said_in_turn_and_once() {
    let engine = bare();
    engine.tell("one".into());
    engine.tell("two".into());
    engine.tell("one".into());
    assert_eq!(engine.take_told().as_deref(), Some("one"));
    assert_eq!(engine.take_told().as_deref(), Some("two"));
    assert_eq!(engine.take_told(), None);
    // Nobody to say it to: the oldest go.
    for n in 0..40 {
        engine.tell(n.to_string());
    }
    assert_eq!(engine.take_told().as_deref(), Some("24"));
}

/// Where the song's items look for their media.
fn sources(engine: &Engine) -> Vec<String> {
    audio_item::sources(engine.project.state().items.all()).map(str::to_owned).collect()
}

/// An opened project plays its media from where it was; saved in a folder of
/// its own it goes on doing so, whatever is undone.
#[test]
fn no_undo_silences_a_song_brought_into_a_folder_of_its_own() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("Old.json");
    let items = [(1, "Media/One.wav"), (2, "Media/Two.wav"), (3, "Media/Nowhere.wav")]
        .map(|(id, source)| audio_item::AudioItem::new(source).item(item::ItemId(id), TrackId(1), id as f64, 1.0));
    let song = json!({ "tracks": [{ "id": 1, "name": "Mic" }], "items": items });
    std::fs::write(&file, song.to_string()).unwrap();
    std::fs::create_dir_all(root.path().join("Media")).unwrap();
    for name in ["One.wav", "Two.wav"] {
        std::fs::write(root.path().join("Media").join(name), "").unwrap();
    }
    let (engine, _) = keeping(&root.path().join("Songs"));
    engine.open(&file).unwrap();
    let step = |action: ProjectAction| {
        engine.project.execute(action).unwrap();
        engine.link_tick(engine.midi_now_us());
    };
    step(item::ItemAction::RemoveItem { id: item::ItemId(1) }.into());
    step(
        TrackAction::AddTrack {
            track: Track::new(TrackId(2), "Added"),
        }
        .into(),
    );
    let home = engine.untitled_home().unwrap();
    engine.keep_untitled(&home).unwrap();
    let whole = |name: &str| root.path().join("Media").join(name).display().to_string();
    assert_eq!(sources(&engine), [whole("Two.wav"), whole("Nowhere.wav")]);
    // The first undo takes back the last edit, not where the media is.
    step(ProjectAction::History(project::HistoryAction::Undo));
    assert_eq!(names(&engine), ["Mic"]);
    assert_eq!(sources(&engine), [whole("Two.wav"), whole("Nowhere.wav")]);
    // The item deleted before the song was saved is back, and is heard.
    step(ProjectAction::History(project::HistoryAction::Undo));
    assert_eq!(sources(&engine), [whole("One.wav"), whole("Two.wav"), whole("Nowhere.wav")]);
    // And looking after it left everything to do again.
    step(ProjectAction::History(project::HistoryAction::Redo));
    assert_eq!(sources(&engine), [whole("Two.wav"), whole("Nowhere.wav")]);
}

/// The level written over track 1, if there's an envelope on it.
fn written_at(engine: &Engine, at: f64) -> Option<f64> {
    let volume = automation::Target::Volume(TrackId(1)).address();
    engine.project.state().automation.on(&volume)?.value_at(at)
}

/// A track, its envelopes written in `mode`.
fn in_mode(engine: &Engine, name: &str, mode: automation::Mode) {
    add(engine, 1, name);
    writes_in(engine, mode);
}

/// Track 1's envelopes written in `mode`.
fn writes_in(engine: &Engine, mode: automation::Mode) {
    let owner = automation::ModeOwner::Track(TrackId(1));
    engine
        .project
        .execute(automation::AutomationAction::SetTrackMode { owner, mode }.into())
        .unwrap();
}

fn write(engine: &Engine, action: automation_writing::WritingAction) -> Option<Value> {
    engine
        .run(actions::Request {
            by: session::Author::LOCAL,
            action: actions::Action::AutomationWriting(action),
        })
        .unwrap()
}

/// Playing (a set's next song plays on by itself), track 1's fader ridden
/// from 0.2 s to a quarter at 0.3 s, and still in the hand.
fn ride(engine: &Engine) -> automation_writing::Touch {
    ride_control(engine, automation::Target::Volume(TrackId(1)))
}

fn ride_control(engine: &Engine, target: automation::Target) -> automation_writing::Touch {
    use automation_writing::WritingAction::{BeginTouch, TouchValue};
    // As sent: a stop no block has taken up yet is a stop.
    if !transport::Transport::sent(&engine.transport).playing {
        engine.transport.execute(transport::TransportAction::Play).unwrap();
    }
    engine.render_wav(48_000).unwrap();
    let address = target.address();
    let touch = write(engine, BeginTouch { address, at: Some(0.2) }).unwrap();
    let touch = serde_json::from_value(touch).unwrap();
    let (value, at) = (0.25, Some(0.3));
    write(engine, TouchValue { touch, value, at });
    touch
}

/// A new song of `folder` with a track in `mode`, ridden.
fn riding(engine: &Engine, folder: &Path, mode: automation::Mode) {
    engine.new_session(folder).unwrap();
    in_mode(engine, "Ridden", mode);
    ride(engine);
}

/// A fader ridden as another song is opened, a set goes to another or the
/// app ends, in the hand or latched: written in the song it was ridden in,
/// and nothing of it in the next, whether its window collects or not.
#[test]
fn a_ride_going_on_is_in_the_song_it_was_ridden_in() {
    for (mode, collecting) in [(automation::Mode::Touch, false), (automation::Mode::Latch, true)] {
        let root = tempfile::tempdir().unwrap();
        let (first, next) = (root.path().join("First"), root.path().join("Next"));
        let engine = bare();
        engine.new_session(&next).unwrap();
        in_mode(&engine, "Other", mode);

        riding(&engine, &first, mode);
        if collecting {
            assert!(
                engine.take_passes(session::Author::LOCAL).is_empty(),
                "a window that asks each frame"
            );
        }
        engine.open(&next).unwrap();
        // The ticks after, which would have written what was left waiting.
        engine.transport.execute(transport::TransportAction::Stop).unwrap();
        for _ in 0..3 {
            engine.writing_tick();
        }
        assert!(
            engine.take_passes(session::Author::LOCAL).is_empty(),
            "{mode:?}: none for the next song"
        );
        assert_eq!(engine.project.state().automation.envelopes(), [], "{mode:?}: nor in it");
        assert_eq!(engine.take_told(), None, "{mode:?}: nothing was lost");
        engine.open(&first).unwrap();
        assert_eq!(written_at(&engine, 0.3), Some(0.25), "{mode:?}");

        let quit = root.path().join("Quit");
        riding(&engine, &quit, mode);
        engine.finish();
        let again = bare();
        again.open(&quit).unwrap();
        assert_eq!(written_at(&again, 0.3), Some(0.25), "{mode:?}: as the app ended");
    }
}

/// A set goes on to its next song under a hand: the ride is in the one it
/// was ridden in. Asked for a next song at its last, it stays where it is,
/// and so does the hand.
#[test]
fn a_ride_ends_with_its_song_in_a_set_and_goes_on_while_it_plays() {
    use automation_writing::WritingAction::{EndTouch, TouchValue};
    let root = tempfile::tempdir().unwrap();
    let (engine, _) = a_set(root.path(), 2);
    writes_in(&engine, automation::Mode::Touch);
    ride(&engine);
    engine.perform(PerformAction::NextSong).unwrap();
    assert_eq!(names(&engine), ["Song 2"]);
    engine.writing_tick();
    assert_eq!(engine.project.state().automation.envelopes(), []);
    assert_eq!(engine.take_told(), None);

    writes_in(&engine, automation::Mode::Touch);
    let touch = ride(&engine);
    engine.perform(PerformAction::NextSong).unwrap_err();
    let (value, at) = (0.75, Some(0.4));
    write(&engine, TouchValue { touch, value, at });
    write(&engine, EndTouch { touch, at: Some(0.5) });
    assert_eq!((written_at(&engine, 0.3), written_at(&engine, 0.4)), (Some(0.25), Some(0.75)));

    engine.perform(PerformAction::PreviousSong).unwrap();
    assert_eq!(names(&engine), ["Song 1"]);
    assert_eq!(written_at(&engine, 0.3), Some(0.25));
}

#[test]
fn an_armed_track_ride_is_one_undo_step_in_each_writing_mode() {
    check_ride_undo(false);
}

#[test]
fn master_volume_ride_is_one_undo_step_in_each_writing_mode() {
    check_ride_undo(true);
}

fn check_ride_undo(master: bool) {
    use automation::{AutomationAction, Envelope, EnvelopeId, Mode, Target};
    for mode in [Mode::Touch, Mode::Latch, Mode::Write] {
        let engine = bare();
        in_mode(&engine, "Ridden", mode);
        let target = if master {
            engine
                .project
                .execute(
                    AutomationAction::SetTrackMode {
                        owner: automation::ModeOwner::Master,
                        mode,
                    }
                    .into(),
                )
                .unwrap();
            Target::MasterVolume
        } else {
            Target::Volume(TrackId(1))
        };
        let envelope = Envelope {
            armed: true,
            points: vec![curve::Point::new(0.0, 1.0)],
            ..Envelope::new(EnvelopeId(1), target.clone())
        };
        engine.project.execute(AutomationAction::AddEnvelope { envelope }.into()).unwrap();
        let before = engine.project.state().automation.clone();
        let touch = ride_control(&engine, target);
        write(&engine, automation_writing::WritingAction::EndTouch { touch, at: Some(0.4) });
        engine.transport.execute(transport::TransportAction::Stop).unwrap();
        engine.render_wav(u64::from(BLOCK)).unwrap();
        engine.writing_tick();
        let after = engine.project.state();
        assert!(
            after
                .automation
                .get(EnvelopeId(1))
                .unwrap()
                .points
                .iter()
                .any(|point| point.value == 0.25),
            "{mode:?}"
        );
        assert_eq!(after.mixer.master.gain, 1.0);
        assert_eq!(after.mixer.strip(TrackId(1)).gain, 1.0);
        engine
            .project
            .execute(ProjectAction::History(project::HistoryAction::Undo))
            .unwrap();
        assert_eq!(engine.project.state().automation, before, "{mode:?}");
    }
}

#[test]
fn preview_holds_without_writing_then_one_punch_takes_one_undo() {
    use automation::{AutomationAction, Envelope, EnvelopeId, Mode, Target};
    use automation_writing::WritingAction::{EndTouch, PunchPreview};
    for existing in [false, true] {
        let engine = bare();
        in_mode(&engine, "Preview", Mode::LatchPreview);
        let target = Target::Volume(TrackId(1));
        if existing {
            let envelope = Envelope {
                armed: true,
                points: vec![curve::Point::new(0., 1.), curve::Point::new(3., 0.75)],
                ..Envelope::new(EnvelopeId(1), target.clone())
            };
            engine.project.execute(AutomationAction::AddEnvelope { envelope }.into()).unwrap();
        }
        let before = engine.project.state().automation.clone();
        let touch = ride(&engine);
        write(&engine, EndTouch { touch, at: Some(0.4) });
        assert_eq!(engine.project.state().automation, before);
        write(
            &engine,
            PunchPreview {
                address: target.address(),
                at: Some(1.),
            },
        );
        engine.transport.execute(transport::TransportAction::Stop).unwrap();
        engine.render_wav(u64::from(BLOCK)).unwrap();
        engine.writing_tick();
        let after = engine.project.state();
        let env = after.automation.on(&target.address()).expect("punched");
        // Pinning the line at the punch splits its interpolation into
        // two intervals. Allow one rounding step before the seam.
        let original = before.on(&target.address()).and_then(|old| old.value_at(0.9)).unwrap_or(1.);
        assert!((env.value_at(0.9).unwrap() - original).abs() <= f64::EPSILON);
        assert_eq!(env.value_at(1.1), Some(0.25));
        if existing {
            assert_eq!(env.value_at(3.1), Some(0.75));
        }
        engine
            .project
            .execute(ProjectAction::History(project::HistoryAction::Undo))
            .unwrap();
        assert_eq!(engine.project.state().automation, before);
    }
}

/// Ignition makes its Realtime show only where there's nobody's song.
#[test]
fn a_song_opened_imported_or_joined_is_somebodys_and_the_one_started_with_isnt() {
    let root = tempfile::tempdir().unwrap();
    let engine = bare();
    assert!(!engine.has_a_song(), "as it starts");
    add(&engine, 1, "Lights");
    assert!(!engine.has_a_song(), "its own show, made in it");

    let imported = bare();
    imported.open(&project_file(root.path(), "Demo")).unwrap();
    assert!(imported.has_a_song(), "with no folder of its own");

    let folder = root.path().join("Song");
    engine.new_session(&folder).unwrap();
    assert!(engine.has_a_song());
    let again = bare();
    again.open(&folder).unwrap();
    assert!(again.has_a_song());

    // Ignition started on a song Session has open joins Session's.
    use carrier::ConnectionAction;
    let network = Arc::new(carrier_fake::FakeNetwork::new());
    let joins = bare();
    for engine in [&again, &joins] {
        engine.set_session_network(network.clone());
    }
    again.connect(&ConnectionAction::Share).unwrap();
    joins
        .connect(&ConnectionAction::Connect {
            invite: carrier::Invite::loopback(4100),
        })
        .unwrap();
    assert!(joins.has_a_song(), "before any of it has arrived");
    joins.connect(&ConnectionAction::Disconnect).unwrap();
    assert!(joins.has_a_song(), "a copy of theirs");
}

#[test]
fn a_loop_in_a_set_ends_with_its_song() {
    use transport::TransportAction::{SetLoopRange, SetLooping};
    let root = tempfile::tempdir().unwrap();
    let (engine, _) = a_set(root.path(), 2);
    engine.move_transport(SetLoopRange { start: 1.0, end: 3.0 }).unwrap();
    engine.move_transport(SetLooping { on: true }).unwrap();
    assert!(engine.transport.sent().looping);
    engine.perform(PerformAction::GoToSong { entry: EntryId(2) }).unwrap();
    assert_eq!(names(&engine), ["Song 2"]);
    assert!(!engine.transport.sent().looping);
    engine.perform(PerformAction::GoToSong { entry: EntryId(1) }).unwrap();
    assert_eq!(names(&engine), ["Song 1"]);
    assert!(!engine.transport.sent().looping);
}
