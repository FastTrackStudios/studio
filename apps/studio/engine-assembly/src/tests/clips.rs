//! Clips launched from the song's grid, offline: they start, go round and
//! stop on the bar to the sample, as if somebody had laid them there, and
//! the song stays as it is.

use super::recording::{click_and_mic, engine as recording_engine};

use action_call::Value as Body;
use actions::{Action, Refusal, Request};
use clip_grid::{ClipLaunchAction, Plays, SceneId};
use item::{Item, ItemAction, ItemId};
use midi_conventions::{Role, TRIGGER_LENGTH, click};
use midi_item::{MidiItem, Note, NoteId, TICKS_PER_QUARTER as Q};
use project::Project as _;
use serde_json::{Value, json};
use track::{Track, TrackAction, TrackId};
use transport::{Transport as _, TransportAction};

use crate::Engine;

/// A beat at 120, in frames, and how often the engine looks at the song.
const BEAT: u64 = 24_000;
const DRUMS: TrackId = TrackId(1);

fn run(engine: &Engine, name: &str, mut value: Value) -> Result<Option<Value>, Refusal> {
    value["action"] = json!(name);
    let body: Body = serde_json::from_value(value.clone()).expect("an object");
    let action = Action::from_value(body).unwrap_or_else(|why| panic!("{name}: {why}: {value}"));
    engine.run(Request {
        by: session::Author::LOCAL,
        action,
    })
}

/// Clicks on `beats` of an item that starts at the beat `at`.
fn clicks(id: u64, at: f64, length: f64, beats: &[f64]) -> Item {
    let mut content = MidiItem::new();
    for (id, beat) in (0..).zip(beats) {
        let start = (beat * Q as f64) as _;
        content.notes.insert(NoteId(id), Note::new(start, TRIGGER_LENGTH, click::BEAT, 127));
    }
    let mut item = content.item(ItemId(id), DRUMS, at / 2.0, length / 2.0);
    Role::Click.write_into(&mut item.data);
    item
}

fn every_beat(from: u32, to: u32) -> Vec<f64> {
    (from..to).map(f64::from).collect()
}

fn song(folder: &std::path::Path, items: Vec<Item>) -> Engine {
    let engine = recording_engine(folder);
    let track = Track::new(DRUMS, "Drums");
    let items = items.into_iter().map(|item| ItemAction::AddItem { item }.into());
    let actions = std::iter::once(TrackAction::AddTrack { track }.into()).chain(items);
    engine.project.execute_all(actions.collect()).unwrap();
    engine
}

/// The clip's item lies at beat 100 of a song of 64.
fn with_a_clip(folder: &std::path::Path) -> Engine {
    let engine = song(
        folder,
        vec![clicks(1, 0.0, 64.0, &every_beat(0, 64)), clicks(2, 100.0, 4.0, &[0.0, 1.5, 3.25])],
    );
    run(&engine, "clip_grid.add_scene", json!({"id": 1})).unwrap();
    run(&engine, "clip_grid.set_clip", json!({"track": 1, "scene": 1, "item": 2})).unwrap();
    engine
}

/// The song played on for `beats`, looked at every half beat as the window's
/// loop does more often.
fn heard(engine: &Engine, beats: u64) -> Vec<f32> {
    let mut out = Vec::new();
    for _ in 0..beats * 2 {
        engine.link_tick(0);
        let wav = engine.render_wav(BEAT / 2).unwrap();
        let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).expect("a WAV file");
        out.extend(reader.samples::<f32>().map(|sample| sample.expect("a sample")));
    }
    out
}

fn first_difference(a: &[f32], b: &[f32]) -> Option<f64> {
    assert_eq!(a.len(), b.len());
    let at = a.iter().zip(b).position(|(a, b)| a.to_bits() != b.to_bits())?;
    Some(at as f64 / 2.0 / BEAT as f64)
}

#[test]
fn a_clip_starts_goes_round_and_stops_on_the_bar_as_if_it_was_laid_there() {
    let folders = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
    let engine = with_a_clip(folders[0].path());
    let before = engine.project.state();
    engine.transport.execute(TransportAction::Play).unwrap();
    let mut out = heard(&engine, 1);
    run(&engine, "clip_launch.launch_clip", json!({"track": 1, "scene": 1})).unwrap();
    out.extend(heard(&engine, 1));
    let now = engine.clips_now();
    let drums = now.track(DRUMS).expect("it waits");
    assert_eq!(
        (drums.now, drums.next.map(|next| next.to)),
        (Plays::Arrangement, Some(Plays::Clip { scene: SceneId(1) }))
    );
    // In at beat 4, round and round, out at 16, back at 24.
    out.extend(heard(&engine, 11));
    assert_eq!(engine.clips_now().track(DRUMS).unwrap().now, Plays::Clip { scene: SceneId(1) });
    run(&engine, "clip_launch.stop_track", json!({"track": 1})).unwrap();
    out.extend(heard(&engine, 8));
    assert_eq!(engine.clips_now().track(DRUMS).unwrap().now, Plays::Nothing);
    run(&engine, "clip_launch.back_to_arrangement", json!({})).unwrap();
    out.extend(heard(&engine, 7));
    assert_eq!(
        engine.clips_now(),
        clip_grid::ClipsNow::default(),
        "all of it is the arrangement again"
    );
    assert_eq!(engine.project.state(), before, "nothing of it is in the song");

    let mut laid: Vec<f64> = every_beat(0, 4);
    for round in [4.0, 8.0, 12.0] {
        laid.extend([round, round + 1.5, round + 3.25]);
    }
    laid.extend(every_beat(24, 64));
    let by_hand = song(folders[1].path(), vec![clicks(1, 0.0, 64.0, &laid)]);
    by_hand.transport.execute(TransportAction::Play).unwrap();
    let expected = heard(&by_hand, 28);
    assert!(expected.iter().any(|sample| sample.abs() > 0.01), "it sounds");
    assert_eq!(first_difference(&out, &expected), None, "in beats");
}

#[test]
fn stopped_a_launch_starts_the_song_and_another_song_lets_it_go() {
    let folder = tempfile::tempdir().unwrap();
    let engine = with_a_clip(folder.path());
    run(&engine, "clip_launch.launch_scene", json!({"scene": 1})).unwrap();
    engine.render_wav(BEAT).unwrap();
    assert!(engine.transport.state().playing, "it plays");
    let said = run(&engine, "read.get_clips", json!({})).unwrap().unwrap();
    assert_eq!(
        (&said["tracks"][0]["plays"], &said["tracks"][0]["scene"]),
        (&json!("clip"), &json!(1))
    );

    let other = tempfile::tempdir().unwrap();
    engine.new_session(other.path()).unwrap();
    engine.link_tick(0);
    assert_eq!(engine.clips_now(), clip_grid::ClipsNow::default());
}

#[test]
fn whats_recorded_for_a_slot_fills_it_in_whole_bars_and_is_one_step() {
    let folder = tempfile::tempdir().unwrap();
    let engine = recording_engine(folder.path());
    click_and_mic(&engine);
    run(&engine, "clip_grid.add_scene", json!({"id": 1})).unwrap();
    let slot = json!({"track": 2, "scene": 1});
    run(&engine, "clip_launch.record_clip", slot.clone()).unwrap();
    assert_eq!(engine.clips_now().recording, Some((TrackId(2), SceneId(1))));
    // A bar and a little more.
    engine.render_wav(4 * BEAT + 5_000).unwrap();
    run(&engine, "recorder.stop_recording", json!({})).unwrap();
    let state = engine.project.state();
    let clip = *state.clip_grid.clip(TrackId(2), SceneId(1)).expect("the slot is filled");
    assert_eq!(state.items.get(clip.item).map(|item| item.track), Some(TrackId(2)));
    assert_eq!((clip.start, clip.length), (0.0, Some(4.0)));
    assert_eq!(engine.clips_now().recording, None);
    run(&engine, "clip_launch.record_clip", slot).expect_err("it's filled");
    run(&engine, "history.undo", json!({})).unwrap();
    let state = engine.project.state();
    assert_eq!((state.items.on(TrackId(2)).count(), state.clip_grid.clips().count()), (0, 0));
}

/// Two tracks with a clip each in the scene 1: what a shut folder launches.
fn folder_of_two(folder: &std::path::Path) -> (Engine, [ClipLaunchAction; 2]) {
    let engine = with_a_clip(folder);
    let track = Track::new(TrackId(2), "Shaker");
    let item = Item {
        track: track.id,
        ..clicks(3, 100.0, 4.0, &[0.0])
    };
    engine
        .project
        .execute_all(vec![TrackAction::AddTrack { track }.into(), ItemAction::AddItem { item }.into()])
        .unwrap();
    run(&engine, "clip_grid.set_clip", json!({"track": 2, "scene": 1, "item": 3})).unwrap();
    let launch = |track| ClipLaunchAction::LaunchClip {
        track: TrackId(track),
        scene: SceneId(1),
    };
    (engine, [launch(1), launch(2)])
}

/// What each of the two plays now, and the beats until what's next.
fn both(engine: &Engine) -> [(Plays, bool); 2] {
    let now = engine.clips_now();
    [1, 2].map(|track| {
        now.track(TrackId(track))
            .map_or((Plays::Arrangement, false), |now| (now.now, now.next.is_some()))
    })
}

const PLAYS: (Plays, bool) = (Plays::Clip { scene: SceneId(1) }, false);
const WAITS: (Plays, bool) = (Plays::Arrangement, true);

#[test]
fn a_folders_clips_start_the_stopped_song_together() {
    let folders = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
    // One after another, the first starts the song and the second waits a bar.
    let (engine, launches) = folder_of_two(folders[0].path());
    for launch in &launches {
        engine.launch_clips(std::slice::from_ref(launch), session::Author::LOCAL).unwrap();
    }
    heard(&engine, 1);
    assert_eq!(both(&engine), [PLAYS, WAITS]);

    let (engine, launches) = folder_of_two(folders[1].path());
    engine.launch_clips(&launches, session::Author::LOCAL).unwrap();
    heard(&engine, 1);
    assert_eq!(both(&engine), [PLAYS; 2]);
}

#[test]
fn a_folders_clips_land_on_one_bar_when_its_beat_comes_up_as_theyre_launched() {
    let folder = tempfile::tempdir().unwrap();
    let (engine, launches) = folder_of_two(folder.path());
    engine.transport.execute(TransportAction::Play).unwrap();
    // Just in time for the bar at beat 4; a tenth of a beat on, it isn't.
    engine.render_wav(4 * BEAT - 3_600).unwrap();
    engine.launch_clips(&launches[..1], session::Author::LOCAL).unwrap();
    engine.render_wav(2_400).unwrap();
    engine.launch_clips(&launches[1..], session::Author::LOCAL).unwrap();
    heard(&engine, 1);
    assert_eq!(both(&engine), [PLAYS, WAITS], "apart, a bar lies between them");
    engine.launch_clips(&launches, session::Author::LOCAL).unwrap();
    heard(&engine, 4);
    assert_eq!(both(&engine), [PLAYS; 2]);
}

#[test]
fn a_folder_with_a_clip_that_cant_be_launched_launches_none() {
    let folder = tempfile::tempdir().unwrap();
    let (engine, [first, _]) = folder_of_two(folder.path());
    let gone = ClipLaunchAction::LaunchClip {
        track: TrackId(2),
        scene: SceneId(9),
    };
    engine.launch_clips(&[first, gone], session::Author::LOCAL).unwrap_err();
    assert!(!engine.transport.state().playing);
    assert_eq!(engine.clips_now(), clip_grid::ClipsNow::default());
}

#[test]
fn what_cant_be_launched_is_refused() {
    let folder = tempfile::tempdir().unwrap();
    let engine = with_a_clip(folder.path());
    for (name, value) in [
        ("clip_launch.launch_clip", json!({"track": 1, "scene": 2})),
        ("clip_launch.launch_scene", json!({"scene": 2})),
        ("clip_launch.record_clip", json!({"track": 1, "scene": 1})),
    ] {
        run(&engine, name, value).expect_err(name);
    }
    assert!(!engine.transport.state().playing, "and nothing starts");
    assert_eq!(engine.clips_now(), clip_grid::ClipsNow::default());
}
