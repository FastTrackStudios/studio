//! A take tuned, in a song: analysed by name, snapped, heard in the
//! render, undone in one step, saved and opened again, and rendered by a
//! copy of the song.

use super::studio_parts;
use std::{path::Path, sync::Arc};

use crate::{Config, Engine, Output};
use actions::{Action, Refusal, Request};
use audio_item::AudioItem;
use item::ItemId;
use project::Project as _;
use serde_json::{Value, json};
use session::Author;
use track::{Track, TrackId};
use transport::Transport as _;
use vocal_tuning::{TunerError, TuningError};
use vocal_tuning_dsp::Heard;

const RATE: u32 = 48_000;
/// The take: a second and a half, A3 sung 40 cents sharp.
const FRAMES: u32 = 72_000;
const SHARP: f64 = 57.4;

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
    engine.run(Request { by: Author::LOCAL, action })
}

/// The song `Song` in `dir`, one vocal in it.
fn song(dir: &Path) -> Engine {
    let engine = offline();
    engine.new_session(&dir.join("Song")).expect("a session");
    // As in a song opened from its file: the take alone is heard.
    run(&engine, "transport.set_metronome", json!({ "on": false })).expect("no clicks");
    let path = dir.join("Lead.wav");
    sing(&path, SHARP);
    run(&engine, "track.add_track", json!({ "track": Track::new(TrackId(1), "Lead") })).expect("a track");
    let item = AudioItem::new(path.display().to_string()).item(ItemId(1), TrackId(1), 0.0, 1.5);
    run(&engine, "item.add_item", json!({ "item": item })).expect("an item");
    engine
}

/// The take written to `path`, sung at `pitch`.
fn sing(path: &Path, pitch: f64) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for n in 0..FRAMES {
        let t = f64::from(n) / f64::from(RATE);
        let level = ((n.min(FRAMES - n)) as f64 / 2_400.0).min(1.0);
        let hz = vocal_tuning_dsp::to_hz(pitch);
        let sample: f64 = (1..12)
            .map(|h| (std::f64::consts::TAU * f64::from(h) * hz * t).sin() / f64::from(h))
            .sum();
        writer.write_sample((0.15 * level * sample) as f32).unwrap();
    }
    writer.finalize().unwrap();
}

/// The left side of the song from its start, and the pitch heard in it.
fn render(engine: &Engine) -> (Vec<f32>, f64) {
    if engine.transport.state().playing {
        run(engine, "transport.stop", json!({})).unwrap();
    }
    run(engine, "transport.seek_now", json!({ "seconds": 0.0 })).unwrap();
    run(engine, "transport.play", json!({})).unwrap();
    let wav = engine.render_wav(u64::from(FRAMES)).expect("it renders");
    left(&wav)
}

/// [`render`], after one thrown away: a fresh engine's first render differs
/// from every later one in the take's first samples (by 0.0044 at most), with
/// nothing tuned.
fn settled(engine: &Engine) -> (Vec<f32>, f64) {
    render(engine);
    render(engine)
}

fn left(wav: &[u8]) -> (Vec<f32>, f64) {
    let samples: Vec<f32> = hound::WavReader::new(wav)
        .unwrap()
        .into_samples::<f32>()
        .step_by(2)
        .map(Result::unwrap)
        .collect();
    let sung = Heard::listen(&samples, f64::from(RATE)).centre(0.3, 1.2).expect("it's sung");
    (samples, sung)
}

#[test]
fn a_take_analysed_and_snapped_is_heard_tuned_undone_in_one_step_and_there_when_opened_again() {
    let dir = tempfile::tempdir().unwrap();
    let engine = song(dir.path());
    let (recorded, sung) = settled(&engine);
    assert!((sung - SHARP).abs() < 0.03, "{sung}");
    assert_eq!(render(&engine).0, recorded, "a render repeats");

    let analysed = run(&engine, "tuner.analyse_takes", json!({ "items": [1] })).unwrap().unwrap();
    assert_eq!(analysed["analysed"], json!([{ "item": 1, "notes": 1 }]));
    let notes = run(&engine, "tuning_read.list_tuned_notes", json!({ "id": 1 })).unwrap().unwrap();
    assert_eq!(
        (&notes["notes"][0]["name"], notes["notes"][0]["cents"].as_f64().unwrap().round()),
        (&json!("A3"), 40.0)
    );
    assert_eq!(render(&engine).0, recorded, "analysing moves nothing");

    let analysed = engine.project.state();
    // 40 cents off is about as near B flat as A: a doubtful note stays as
    // sung until it's named.
    let snap = json!({ "scale": { "root": 9, "kind": "major" }, "strength": 1.0 });
    run(&engine, "tuning.snap_tuned_notes", json!({ "id": 1, "snap": snap })).unwrap();
    assert_eq!(engine.project.state().items, analysed.items, "a doubtful note is left alone");
    run(&engine, "tuning.snap_tuned_notes", json!({ "id": 1, "notes": [1], "snap": snap })).unwrap();
    let (tuned, now) = render(&engine);
    assert!((now - 57.0).abs() < 0.02, "it's sung at {now}");
    let measured = run(&engine, "tuning_read.measure_tuning", json!({ "id": 1 })).unwrap().unwrap();
    assert!(measured["most"].as_f64().unwrap() < 2.0, "{measured}");

    // The song's own render is a copy's: the same take, as tuned.
    let (bytes, _) = engine.render_song_wav().unwrap();
    assert!((left(&bytes).1 - 57.0).abs() < 0.02);

    run(&engine, "tuning.bypass_tuning", json!({ "id": 1, "bypass": true })).unwrap();
    assert_eq!(render(&engine).0, recorded);
    run(&engine, "history.undo", json!({})).unwrap();
    assert_eq!(render(&engine).0, tuned);

    // Saved, and opened by an engine that never heard it.
    run(&engine, "project_file.save_session", json!({})).unwrap();
    let again = offline();
    again.open(&dir.path().join("Song")).expect("it opens");
    assert_eq!(settled(&again).0, tuned);

    run(&engine, "history.undo", json!({})).unwrap();
    assert_eq!(engine.project.state().items, analysed.items);
    assert_eq!(render(&engine).0, recorded);
}

/// An item with a second take playing: that one is heard, tuned and written
/// down, and the first is left as it was.
#[test]
fn the_take_an_item_plays_is_the_one_tuned() {
    use comping::{CompingAction, Lane, LaneId};
    use item::{ItemAction, Take};
    use project::{ProjectAction, lanes};

    let dir = tempfile::tempdir().unwrap();
    let engine = song(dir.path());
    let id = ItemId(1);
    let sung = engine.project.state().items.get(id).unwrap().data.clone();
    let first = AudioItem::new("Media/First take.wav").to_data();
    let lanes = |action| {
        ProjectAction::Lanes(lanes::LaneAction {
            owner: lanes::Owner::Item(id),
            action,
        })
    };
    let lane = |n, name: &str| CompingAction::AddLane {
        lane: Lane::new(LaneId(n), name),
        at: None,
    };
    let second = ItemAction::SetTake {
        id,
        take: Take::new(LaneId(2), 0.0, sung),
    };
    let actions = vec![
        lanes(lane(1, "1")),
        lanes(lane(2, "2")),
        ProjectAction::Item(second),
        ProjectAction::Item(ItemAction::SetItemData { id, data: first.clone() }),
        lanes(CompingAction::PlayLane { lane: LaneId(2) }),
    ];
    engine.project.execute_all(actions).unwrap();

    let analysed = run(&engine, "tuner.analyse_takes", json!({ "items": [1] })).unwrap().unwrap();
    assert_eq!(analysed, json!({ "analysed": [{ "item": 1, "notes": 1 }] }));
    run(&engine, "tuning.set_tuned_pitch", json!({ "id": 1, "note": 1, "pitch": 57.0 })).unwrap();
    let now = settled(&engine).1;
    assert!((now - 57.0).abs() < 0.02, "it's sung at {now}");
    let measured = run(&engine, "tuning_read.measure_tuning", json!({ "id": 1 })).unwrap().unwrap();
    assert!(measured["most"].as_f64().unwrap() < 2.0, "{measured}");
    assert_eq!(
        engine.project.state().items.get(id).unwrap().data,
        first,
        "the other take is as it was"
    );

    // The first playing, whose file isn't here: it says so.
    engine.project.execute(lanes(CompingAction::PlayLane { lane: LaneId(1) })).unwrap();
    assert!(matches!(
        run(&engine, "tuner.analyse_takes", json!({ "items": [1] })),
        Err(Refusal::Tuner(TunerError::Unreadable { .. }))
    ));
}

/// Listening takes a while: what was tuned meanwhile is kept, and a take
/// playing another recording by then isn't given the old one's notes.
#[test]
fn what_was_heard_isnt_written_over_what_changed_meanwhile() {
    use vocal_tuning::{Note, NoteEdit, NoteId, Tuning, TuningAction};

    let note = Note {
        id: NoteId(1),
        start: 0.0,
        end: 1.0,
        sung: 57.4,
        confidence: 0.9,
        edit: NoteEdit::NONE,
    };
    let heard = |n| TuningAction::SetTunedNotes {
        id: ItemId(n),
        notes: vec![note],
    };
    let tuned = Tuning {
        notes: vec![note],
        bypass: false,
    };
    let state = |second, third: &str| {
        let item = |n, data| item::Item {
            data,
            ..AudioItem::new("Media/a.wav").item(ItemId(n), TrackId(1), n as f64, 1.0)
        };
        let audio = |source: &str| AudioItem::new(source).to_data();
        project::ProjectState::from_parts(
            [Track::new(TrackId(1), "Lead")],
            [item(1, audio("Media/a.wav")), item(2, second), item(3, audio(third))],
        )
    };
    let untuned = AudioItem::new("Media/a.wav").to_data();
    let before = state(untuned.clone(), "Media/a.wav");
    let now = state(tuned.write_into(&untuned), "Media/other.wav");
    let mut actions = vec![heard(1), heard(2), heard(3)];
    let changed = crate::parts::project::drop_changed(&mut actions, &before, &now);
    assert_eq!((actions, changed), (vec![heard(1)], vec![ItemId(2), ItemId(3)]));
}

/// The engine's tuner, with the song `next` opened by the time it has heard
/// what it's asked to.
struct SongChangesMeanwhile {
    tuner: vocal_tuning::TunerRef,
    session: session_history::SessionHistory,
    next: std::path::PathBuf,
}

impl vocal_tuning::Tuner for SongChangesMeanwhile {
    fn request(&self, items: item::Items, request: vocal_tuning::TuningRequest) -> Result<Vec<vocal_tuning::TuningAction>, TunerError> {
        let heard = self.tuner.request(items, request);
        self.session.open(&self.next).expect("the next song opens");
        heard
    }
    fn answer(&self, items: item::Items, query: vocal_tuning::TuningQuery) -> Result<vocal_tuning::TuningAnswer, TunerError> {
        self.tuner.answer(items, query)
    }
    fn take(&self, source: media::MediaId, tuning: vocal_tuning::Tuning, rate: u32) -> Option<Arc<dyn vocal_tuning::TunedTake>> {
        self.tuner.take(source, tuning, rate)
    }
    fn take_ahead(
        &self,
        folder: String,
        source: media::MediaId,
        tuning: vocal_tuning::Tuning,
        rate: u32,
    ) -> Option<Arc<dyn vocal_tuning::TunedTake>> {
        self.tuner.take_ahead(folder, source, tuning, rate)
    }
    fn on_heard(&self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.tuner.on_heard(wake);
    }
    fn pending(&self) -> usize {
        self.tuner.pending()
    }
    fn ended(&self) -> u64 {
        self.tuner.ended()
    }
    fn wait_heard(&self, most: std::time::Duration) -> bool {
        self.tuner.wait_heard(most)
    }
    fn set_folder(&self, folder: String) {
        self.tuner.set_folder(folder);
    }
}

/// A setlist's songs are often made from one template: the same items, by
/// number, playing files of the same names.
#[test]
fn what_was_heard_in_one_song_isnt_written_into_the_next() {
    let dir = tempfile::tempdir().unwrap();
    let mut engine = song(dir.path());
    engine.save().expect("saved");
    let (track, item) = {
        let state = engine.project.state();
        (Track::new(TrackId(1), "Lead"), state.items.get(ItemId(1)).unwrap().clone())
    };
    let next = dir.path().join("Next");
    engine.new_session(&next).expect("a session");
    run(&engine, "track.add_track", json!({ "track": track })).expect("a track");
    run(&engine, "item.add_item", json!({ "item": item })).expect("an item");
    engine.save().expect("saved");
    engine.open(&dir.path().join("Song")).expect("it opens");

    engine.tuner = Arc::new(SongChangesMeanwhile {
        tuner: engine.tuner.clone(),
        session: engine.session.clone(),
        next: next.clone(),
    });
    let answer = run(&engine, "tuner.analyse_takes", json!({ "items": [1] })).unwrap().unwrap();
    assert_eq!(answer, json!({ "analysed": [], "another_song": true }));
    assert!(engine.session.folder().is_some_and(|folder| folder.ends_with("Next")));
    assert_eq!(engine.project.state().items.get(ItemId(1)).unwrap().data, item.data);
}

#[test]
fn a_take_is_refused_by_its_own_rules_and_written_to_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let engine = song(dir.path());
    let unheard = run(&engine, "tuning.set_tuned_pitch", json!({ "id": 1, "note": 1, "pitch": 57.0 }));
    assert_eq!(unheard, Err(Refusal::Tuning(TuningError::NotAnalysed { id: ItemId(1) })));
    assert_eq!(
        run(&engine, "tuner.analyse_takes", json!({ "items": [7] })),
        Err(Refusal::Tuning(TuningError::NoSuchItem { id: ItemId(7) }))
    );
    run(&engine, "tuner.analyse_takes", json!({ "items": [1] })).unwrap();
    run(&engine, "tuning.set_tuned_pitch", json!({ "id": 1, "note": 1, "pitch": 59.0 })).unwrap();
    let file = dir.path().join("Lead tuned.wav");
    run(&engine, "tuner.render_tuned_take", json!({ "id": 1, "file": file })).unwrap();
    let written: Vec<f32> = hound::WavReader::open(&file)
        .unwrap()
        .into_samples::<f32>()
        .map(Result::unwrap)
        .collect();
    assert!((Heard::listen(&written, f64::from(RATE)).centre(0.3, 1.2).unwrap() - 59.0).abs() < 0.02);
    assert!(matches!(
        run(&engine, "tuner.render_tuned_take", json!({ "id": 1, "file": file })),
        Err(Refusal::Tuner(TunerError::Unwritten { .. }))
    ));
}

/// Two songs of a setlist, each with a `Media/Lead.wav` of its own, tuned: the
/// second, made ready while the first is open, is heard tuned from its first
/// frame, by its own notes, and so is the first when it's gone back to.
#[test]
fn a_setlists_songs_are_each_heard_tuned_by_their_own_notes() {
    use setlist::{Details, EntryId, PerformAction, Piece, SetPerformer as _, SetlistAction, SetlistId, SetlistStore as _};
    let root = tempfile::tempdir().unwrap();
    let folders = setlist_files::Folders {
        songs: root.path().join("Songs"),
        setlists: root.path().join("Setlists"),
    };
    let engine = offline();
    // The second sung four semitones up.
    for (n, sung) in [(1, SHARP), (2, SHARP + 4.0)] {
        let folder = folders.songs.join(format!("Song {n}"));
        engine.new_session(&folder).expect("a session");
        std::fs::create_dir_all(folder.join("Media")).unwrap();
        sing(&folder.join("Media/Lead.wav"), sung);
        run(&engine, "track.add_track", json!({ "track": Track::new(TrackId(1), "Lead") })).expect("a track");
        let item = AudioItem::new("Media/Lead.wav").item(ItemId(1), TrackId(1), 0.0, 1.5);
        run(&engine, "item.add_item", json!({ "item": item })).expect("an item");
        run(&engine, "tuner.analyse_takes", json!({ "items": [1] })).expect("analysed");
        run(&engine, "tuning.move_tuned_notes", json!({ "id": 1, "semitones": 2.0 })).expect("tuned");
        engine.save().expect("saved");
    }
    run(&engine, "transport.set_metronome", json!({ "on": false })).unwrap();
    engine.open_setlists(folders);
    let store = engine.setlist_store().unwrap();
    let id = SetlistId("gig".into());
    let create = SetlistAction::CreateSetlist {
        id: id.clone(),
        name: "Gig".into(),
        details: Details::default(),
    };
    store.execute(create).unwrap();
    for n in 1..=2 {
        let piece = Piece::song(song::SongId(format!("song-{n}")), "");
        let setlist = id.clone();
        store.execute(SetlistAction::AddEntry { setlist, piece, at: None }).unwrap();
    }
    let performer = engine.performer().unwrap();
    performer.perform(PerformAction::OpenSetlist { setlist: id, from: None }).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !engine.setlist_ready().unwrap().done {
        assert!(std::time::Instant::now() < deadline, "made ready: {:?}", engine.setlist_ready());
        std::thread::yield_now();
    }
    // Clip analysis also uses the song's Peaks folder. A pitch file
    // there (including a nested absolute path) belongs to another song.
    fn pitch_files(folder: &Path) -> Vec<std::path::PathBuf> {
        let mut found = Vec::new();
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                found.extend(pitch_files(&path));
            } else if path.extension().is_some_and(|ext| ext == "sessionpitch") {
                found.push(path);
            }
        }
        found
    }
    for song in ["Song 1", "Song 2"] {
        let folder = root.path().join("Songs").join(song);
        assert_eq!(pitch_files(&folder), [folder.join("Media/Peaks/Lead.wav.sessionpitch")]);
    }
    // Whatever the first asked for has been answered by now.
    engine.render_into(512, &mut Vec::new()).unwrap();
    for (entry, sung) in [(2, SHARP + 4.0), (1, SHARP), (2, SHARP + 4.0)] {
        performer.perform(PerformAction::GoToSong { entry: EntryId(entry) }).unwrap();
        if !engine.transport.sent().playing {
            run(&engine, "transport.play", json!({})).unwrap();
        }
        // All in one: between two, a render waits for takes asked for since.
        let mut samples = Vec::new();
        engine.render_into(48_000, &mut samples).unwrap();
        let left: Vec<f32> = samples.iter().step_by(2).copied().collect();
        let heard = Heard::listen(&left, f64::from(RATE)).centre(0.05, 0.4).expect("it's sung");
        assert!((heard - sung - 2.0).abs() < 0.1, "song {entry}: {heard}, sung at {sung}");
    }
}
