//! Recording through the engine, with no sound card: the offline device's
//! inputs hear its own output [`ROUND_TRIP`] late (a cable from the outputs
//! back to the inputs), so what's recorded is what was played, and where
//! the take lands says whether the compensation is right, to the sample.
//! The recorder's actions by name, as any front end sends them.

use super::studio_parts;

use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use action_call::Value as Body;
use actions::{Action, Refusal, Request};
use audio_device::Latency;
use item::{ItemAction, ItemId};
use midi_conventions::{Role as MidiRole, TRIGGER_LENGTH, click};
use midi_item::{MidiItem, Note, NoteId, TICKS_PER_QUARTER as Q};
// MIDI recording through a port: tests/midi_record.rs.
use crate::{Config, Engine, Output};
use mixer::{Input, MixerAction, StripId};
use project::{Project, ProjectAction, lanes::Owner};
use serde_json::{Value, json};
use track::{Track, TrackAction, TrackId};
use transport::{Transport, TransportAction};

const BLOCK: u32 = 512;
const RATE: usize = 48_000;
/// What the device reports, and what its loopback delays by: 600 frames.
const ROUND_TRIP: Latency = Latency {
    input_frames: 200,
    output_frames: 400,
};
const DELAY: usize = 600;

/// An offline engine with the loopback, its session (and media) in `folder`.
pub(super) fn engine(folder: &Path) -> Engine {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: BLOCK,
        loopback: Some(ROUND_TRIP),
        ..Config::default()
    })
    .expect("the offline output always opens");
    engine.new_session(folder).expect("a new session");
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    engine
}

fn run(engine: &Engine, name: &str, mut value: Value) -> Result<Option<Value>, Refusal> {
    value["action"] = json!(name);
    let body: Body = serde_json::from_value(value.clone()).expect("an object");
    let action = Action::from_value(body).unwrap_or_else(|why| panic!("{name}: {why}: {value}"));
    engine.run(Request {
        by: session::Author::LOCAL,
        action,
    })
}

/// Track 1: the click, as MIDI, on beats 0 to 3. Track 2: "Mic", armed on
/// input 0, not monitored.
pub(super) fn click_and_mic(engine: &Engine) {
    let mut content = MidiItem::new();
    for beat in 0..4 {
        content
            .notes
            .insert(NoteId(beat as u64), Note::new(beat * Q, TRIGGER_LENGTH, click::BEAT, 127));
    }
    let mut item = content.item(ItemId(1), TrackId(1), 0.0, 2.0);
    MidiRole::Click.write_into(&mut item.data);
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Click"),
            }
            .into(),
            ItemAction::AddItem { item }.into(),
            TrackAction::AddTrack {
                track: Track::new(TrackId(2), "Mic"),
            }
            .into(),
            ProjectAction::Mixer(MixerAction::SetInput {
                id: TrackId(2),
                input: Some(Input::Audio { channel: 0 }),
                port: None,
            }),
            ProjectAction::Mixer(MixerAction::SetRecordArm {
                id: TrackId(2),
                armed: true,
            }),
        ])
        .unwrap();
}

fn left(wav: Vec<u8>) -> Vec<f32> {
    let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).expect("a WAV file");
    reader.samples::<f32>().step_by(2).map(|sample| sample.expect("a sample")).collect()
}

fn read(path: &Path) -> Vec<f32> {
    hound::WavReader::open(path)
        .expect("the take's file")
        .samples::<f32>()
        .map(Result::unwrap)
        .collect()
}

fn frames(seconds: f64) -> i64 {
    (seconds * RATE as f64).round() as i64
}

#[test]
fn a_recorded_click_lines_up_with_the_click_that_was_played_to_the_sample() {
    let folder = tempfile::tempdir().unwrap();
    let engine = engine(folder.path());
    click_and_mic(&engine);
    run(&engine, "recorder.start_recording", json!({})).unwrap();
    assert!(engine.recorder_state().recording());
    let played = left(engine.render_wav(48_000).unwrap());
    let stopped = run(&engine, "recorder.stop_recording", json!({})).unwrap().unwrap();
    assert!(!engine.recorder_state().recording());
    assert_eq!(stopped["media"], json!(["Mic-01.wav"]));
    assert_eq!((stopped["dropped_frames"].as_u64(), stopped["lost"].as_u64()), (Some(0), Some(0)));

    // The file is what the inputs heard: the output, the round trip late.
    let heard = read(&folder.path().join("Mic-01.wav"));
    assert_eq!(heard.len(), 48_000);
    assert!(heard[..DELAY].iter().all(|sample| *sample == 0.0));
    for k in 0..48_000 - DELAY {
        assert_eq!(heard[k + DELAY].to_bits(), played[k].to_bits(), "frame {k}");
    }

    // The take: from 0, its file read from the round trip on, so the click
    // in it sits on the click that was played. On a lane of its own, playing.
    let state = engine.project.state();
    let take: Vec<&item::Item> = state.items.on(TrackId(2)).collect();
    let [take] = take[..] else { panic!("{take:?}") };
    assert_eq!(
        (frames(take.position), frames(take.offset), frames(take.length)),
        (0, DELAY as i64, 48_000)
    );
    let lanes = state.compings.get(Owner::Track(TrackId(2))).expect("the take made a lane");
    assert_eq!(take.lane, Some(lanes.lanes()[0].id));
    assert_eq!(lanes.active(), Some(comping::Choice::Lane(lanes.lanes()[0].id)));

    // Played back alone (the click muted, the mic disarmed), the take's
    // click starts on the same frame as the one played, sample for sample
    // the same shape.
    engine
        .project
        .execute_all(vec![
            ProjectAction::Mixer(MixerAction::SetMute {
                id: StripId::Track(TrackId(1)),
                muted: true,
            }),
            ProjectAction::Mixer(MixerAction::SetRecordArm {
                id: TrackId(2),
                armed: false,
            }),
        ])
        .unwrap();
    // Stopping the recording stopped the transport.
    engine.transport.execute(TransportAction::Seek { seconds: 0.0 }).unwrap();
    engine.transport.execute(TransportAction::Play).unwrap();
    let again = left(engine.render_wav(24_000).unwrap());
    let onset = |samples: &[f32]| samples.iter().position(|sample| sample.abs() > 1e-4);
    assert_eq!(onset(&again), onset(&played), "the recorded click starts where the played one did");
    let peak = (0..24_000).max_by(|a, b| played[*a].abs().total_cmp(&played[*b].abs())).unwrap();
    let gain = again[peak] / played[peak];
    for k in 0..24_000 - DELAY {
        assert!(
            (again[k] - played[k] * gain).abs() < 1e-5,
            "frame {k}: {} against {}",
            again[k],
            played[k] * gain
        );
    }
}

#[test]
fn loop_recording_through_the_engine_goes_round_and_leaves_a_take_a_pass() {
    let folder = tempfile::tempdir().unwrap();
    let engine = engine(folder.path());
    click_and_mic(&engine);
    run(
        &engine,
        "recording.set_record_mode",
        json!({"mode": {"mode": "loop", "start": 0.5, "end": 1.0}}),
    )
    .unwrap();
    let play_from = run(&engine, "recorder.start_recording", json!({})).unwrap().unwrap();
    assert_eq!(play_from, json!(0.5));
    // Three passes and half a fourth.
    engine.render_wav(3 * 24_000 + 12_000).unwrap();
    run(&engine, "recorder.stop_recording", json!({})).unwrap();
    let state = engine.project.state();
    let mut takes: Vec<&item::Item> = state.items.on(TrackId(2)).collect();
    takes.sort_by_key(|item| item.id);
    let spans: Vec<(i64, i64, i64)> = takes
        .iter()
        .map(|take| (frames(take.position), frames(take.length), frames(take.offset)))
        .collect();
    let d = DELAY as i64;
    assert_eq!(
        spans,
        [
            (24_000, 24_000, d),
            (24_000, 24_000, 24_000 + d),
            (24_000, 24_000, 48_000 + d),
            (24_000, 12_000, 72_000 + d)
        ]
    );
    let lanes = state.compings.get(Owner::Track(TrackId(2))).unwrap();
    assert_eq!(lanes.lanes().len(), 4, "a lane a pass: they overlap");
    let Some(comping::Choice::Comp(comp)) = lanes.active() else {
        panic!("{lanes:?}")
    };
    let plays: Vec<_> = lanes.comp(comp).unwrap().areas.iter().map(|area| Some(area.lane)).collect();
    assert_eq!(
        plays,
        [takes[3].lane, takes[2].lane],
        "the last pass plays, then the whole one before it"
    );
    // One step: undone, every take and lane goes.
    run(&engine, "history.undo", json!({})).unwrap();
    assert_eq!(engine.project.state().items.on(TrackId(2)).count(), 0);
}

#[test]
fn the_recorders_refusals_come_back_by_name() {
    let folder = tempfile::tempdir().unwrap();
    let engine = engine(folder.path());
    let nothing = run(&engine, "recorder.start_recording", json!({}));
    assert!(
        matches!(nothing, Err(Refusal::Recording(recording::RecordingError::NothingArmed))),
        "{nothing:?}"
    );
    let idle = run(&engine, "recorder.stop_recording", json!({}));
    assert!(
        matches!(idle, Err(Refusal::Recording(recording::RecordingError::NotRecording))),
        "{idle:?}"
    );
    click_and_mic(&engine);
    run(&engine, "recorder.toggle_recording", json!({})).unwrap();
    assert!(engine.recorder_state().recording());
    engine.render_wav(u64::from(BLOCK)).unwrap();
    run(&engine, "recorder.toggle_recording", json!({})).unwrap();
    assert!(!engine.recorder_state().recording());
}

#[test]
fn rendering_while_recording_allocates_nothing_with_every_core_busy() {
    let folder = tempfile::tempdir().unwrap();
    let engine = engine(folder.path());
    click_and_mic(&engine);
    run(&engine, "recorder.start_recording", json!({})).unwrap();
    let mut samples = Vec::with_capacity(2 * 600 * BLOCK as usize);
    // One block first: what the control side sets up once (its first lock
    // of each mutex) isn't the audio thread's.
    engine.render_into(u64::from(BLOCK), &mut samples).unwrap();
    samples.clear();
    let stop = Arc::new(AtomicBool::new(false));
    let spinning: Vec<_> = (0..std::thread::available_parallelism().map_or(2, |n| n.get()).max(2))
        .map(|_| {
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || {
                let mut x = 0u64;
                while !stop.load(Ordering::Relaxed) {
                    x = std::hint::black_box(x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1));
                }
            })
        })
        .collect();
    for _ in 0..20 {
        architect::rt::assert_no_alloc(|| engine.render_into(30 * u64::from(BLOCK), &mut samples).unwrap());
        samples.clear();
    }
    stop.store(true, Ordering::Relaxed);
    spinning.into_iter().for_each(|spinning| spinning.join().unwrap());
    let stopped = run(&engine, "recorder.stop_recording", json!({})).unwrap().unwrap();
    assert_eq!(stopped["lost"], 0);
}

#[test]
fn the_transports_stop_ends_a_recording_with_its_takes_in() {
    let folder = tempfile::tempdir().unwrap();
    let engine = engine(folder.path());
    click_and_mic(&engine);
    run(&engine, "recorder.start_recording", json!({})).unwrap();
    engine.render_wav(4 * u64::from(BLOCK)).unwrap();
    run(&engine, "transport.stop", json!({})).unwrap();
    assert!(!engine.recorder_state().recording());
    assert_eq!(engine.project.state().items.on(TrackId(2)).count(), 1, "the take is in");
}

/// A punch with a post-roll plays on past its end by the post-roll, then
/// stops by itself with the take in; before then a tick leaves it running.
#[test]
fn a_punch_stops_by_itself_once_its_post_roll_has_played() {
    let folder = tempfile::tempdir().unwrap();
    let engine = engine(folder.path());
    click_and_mic(&engine);
    run(
        &engine,
        "recording.set_record_mode",
        json!({"mode": {"mode": "punch", "start": 0.25, "end": 0.5}}),
    )
    .unwrap();
    // A quarter of a measure: half a second at the default 120 in 4/4.
    run(&engine, "recording.set_post_roll", json!({"measures": 0.25})).unwrap();
    run(&engine, "recording.set_post_roll_on", json!({"on": true})).unwrap();
    // Played from the punch's start (no pre-roll): 0.25 s on is 0.75 s.
    run(&engine, "recorder.start_recording", json!({})).unwrap();
    engine.render_wav(24_000).unwrap();
    engine.link_tick(engine.midi_now_us());
    assert!(engine.recorder_state().recording(), "punched out, still in the post-roll");
    engine.render_wav(24_000).unwrap();
    engine.link_tick(engine.midi_now_us());
    assert!(!engine.recorder_state().recording(), "the post-roll played: stopped");
    assert!(!engine.transport.sent().playing);
    let state = engine.project.state();
    let takes: Vec<&item::Item> = state.items.on(TrackId(2)).collect();
    assert_eq!(takes.len(), 1, "the punch's take is in");
    assert_eq!((frames(takes[0].position), frames(takes[0].length)), (12_000, 12_000));
}

/// Arming is enough: a track armed with no input chosen records the sound
/// card's first input (REAPER's default for a new track).
#[test]
fn an_armed_track_with_no_input_records_the_first_input() {
    let folder = tempfile::tempdir().unwrap();
    let engine = engine(folder.path());
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(5), "Vox"),
            }
            .into(),
            ProjectAction::Mixer(MixerAction::SetRecordArm {
                id: TrackId(5),
                armed: true,
            }),
        ])
        .unwrap();
    run(&engine, "recorder.start_recording", json!({})).expect("it records");
    assert!(engine.recorder_state().recording());
    engine.render_wav(u64::from(BLOCK) * 8).unwrap();
    run(&engine, "recorder.stop_recording", json!({})).unwrap();
    use project::Project as _;
    assert!(
        engine.project.state().items.all().iter().any(|item| item.track == TrackId(5)),
        "and a take is on the track"
    );
}

/// Armed to play through only (monitor-only, REAPER's "record: disable"):
/// its input is heard, and a recording writes nothing for it: no take, no
/// file. Another track armed beside it records as ever.
#[test]
fn an_armed_track_monitor_only_is_heard_and_records_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let engine = engine(folder.path());
    click_and_mic(&engine);
    engine
        .project
        .execute_all(vec![
            ProjectAction::Mixer(MixerAction::SetMonitoring {
                id: TrackId(2),
                monitoring: mixer::Monitoring::On,
            }),
            ProjectAction::Mixer(MixerAction::SetRecord {
                id: TrackId(2),
                record: mixer::Record::MonitorOnly,
            }),
            TrackAction::AddTrack {
                track: Track::new(TrackId(3), "Vox"),
            }
            .into(),
            ProjectAction::Mixer(MixerAction::SetInput {
                id: TrackId(3),
                input: Some(Input::Audio { channel: 0 }),
                port: None,
            }),
            ProjectAction::Mixer(MixerAction::SetRecordArm {
                id: TrackId(3),
                armed: true,
            }),
        ])
        .unwrap();
    run(&engine, "recorder.start_recording", json!({})).expect("it records (Vox)");
    let heard = left(engine.render_wav(48_000).unwrap());
    run(&engine, "recorder.stop_recording", json!({})).unwrap();
    use project::Project as _;
    let state = engine.project.state();
    assert_eq!(state.items.on(TrackId(2)).count(), 0, "monitor-only: no take");
    assert_eq!(state.items.on(TrackId(3)).count(), 1, "Vox, recording its input: a take");
    let files: Vec<String> = walk(folder.path())
        .into_iter()
        .filter(|path| path.extension().is_some_and(|e| e == "wav"))
        .map(|path| path.display().to_string())
        .collect();
    assert_eq!(files.len(), 1, "one file, Vox's: {files:?}");
    assert!(!files[0].contains("Mic"), "none for the monitor-only track: {files:?}");
    // Heard: the click comes back through the mic, 600 frames late, at
    // the mic's level (and Vox, not monitored, adds nothing).
    let echoes = heard.windows(2).skip(600).any(|w| w[1] != 0.0);
    assert!(echoes, "the mic's input is heard");
}

/// Every file under `dir`.
fn walk(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(walk(&path))
        } else {
            found.push(path)
        }
    }
    found
}

/// Stop pressed on the set, or the set closed, stopped the playhead and left
/// the recorder on: the next Play recorded over the next song.
#[test]
fn a_recording_ends_with_the_set_stopped_or_closed() {
    use setlist::{PerformAction, SetlistAction, SetlistId, SetlistStore as _};
    use song::SongId;
    let root = tempfile::tempdir().unwrap();
    let folders = setlist_files::Folders {
        songs: root.path().join("Songs"),
        setlists: root.path().join("Setlists"),
    };
    let engine = engine(&folders.songs.join("First"));
    click_and_mic(&engine);
    engine.save().unwrap();
    engine.open_setlists(folders);
    let store = engine.setlist_store().unwrap();
    let id = SetlistId("gig".into());
    store
        .execute(SetlistAction::CreateSetlist {
            id: id.clone(),
            name: "Gig".into(),
            details: setlist::Details::default(),
        })
        .unwrap();
    store
        .execute(SetlistAction::AddEntry {
            setlist: id.clone(),
            piece: setlist::Piece::song(SongId("first".into()), ""),
            at: None,
        })
        .unwrap();
    engine.perform(PerformAction::OpenSetlist { setlist: id, from: None }).unwrap();
    for (takes, ends) in [(1, PerformAction::StopSetlist), (2, PerformAction::CloseSetlist)] {
        run(&engine, "transport.seek", json!({ "seconds": 0.0 })).unwrap();
        run(&engine, "recorder.start_recording", json!({})).unwrap();
        engine.render_wav(8 * u64::from(BLOCK)).unwrap();
        engine.perform(ends).unwrap();
        assert!(!engine.recorder_state().recording());
        let written = walk(root.path())
            .into_iter()
            .filter(|path| path.extension().is_some_and(|extension| extension == "wav"))
            .count();
        assert_eq!(written, takes, "its take is kept");
        assert!(engine.project.state().items.on(TrackId(2)).count() > 0, "in the song");
    }
}

/// A false start: thrown away and recorded again from where it began, with
/// one press. The song has the second take alone, one undo away, and the
/// first one's file is put aside, not deleted.
#[test]
fn a_recording_started_again_leaves_the_second_take_alone() {
    let folder = tempfile::tempdir().unwrap();
    let engine = engine(folder.path());
    click_and_mic(&engine);
    let nothing = run(&engine, "recorder.restart_recording", json!({})).unwrap_err();
    assert!(
        matches!(nothing, Refusal::Recording(recording::RecordingError::NotRecording)),
        "{nothing:?}"
    );
    run(&engine, "transport.seek", json!({ "seconds": 0.5 })).unwrap();
    engine.render_wav(u64::from(BLOCK)).unwrap();
    run(&engine, "recorder.start_recording", json!({})).unwrap();
    engine.render_wav(36_000).unwrap();
    let from = run(&engine, "recorder.restart_recording", json!({})).unwrap().unwrap();
    assert_eq!(from, json!(0.5));
    assert!(engine.recorder_state().recording());
    assert_eq!(engine.project.state().items.on(TrackId(2)).count(), 0, "nothing of the first");
    engine.render_wav(24_000).unwrap();
    run(&engine, "recorder.stop_recording", json!({})).unwrap();
    let state = engine.project.state();
    let takes: Vec<_> = state
        .items
        .on(TrackId(2))
        .map(|take| (frames(take.position), frames(take.length)))
        .collect();
    assert_eq!(takes, [(24_000, 24_000)]);
    let lanes = state.compings.get(Owner::Track(TrackId(2))).unwrap();
    assert_eq!(lanes.lanes().len(), 1);
    let waves = |folder: &Path| {
        let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
        files
            .filter(|file| file.path().extension().is_some_and(|extension| extension == "wav"))
            .count()
    };
    assert_eq!((waves(folder.path()), waves(&folder.path().join(media::ASIDE))), (1, 1));
    run(&engine, "history.undo", json!({})).unwrap();
    assert_eq!(engine.project.state().items.on(TrackId(2)).count(), 0);
}

/// The metronome round a recording from 2 s with a bar's pre-roll: which of
/// the bar before it, and the second after it starts, has a click.
#[test]
fn the_click_sounds_only_when_its_wanted_round_a_recording() {
    let folder = tempfile::tempdir().unwrap();
    let engine = engine(folder.path());
    click_and_mic(&engine);
    engine
        .project
        .execute_all(vec![ItemAction::RemoveItem { id: ItemId(1) }.into()])
        .unwrap();
    run(&engine, "transport.set_metronome", json!({ "on": true })).unwrap();
    run(&engine, "recording.set_pre_roll", json!({ "measures": 1.0 })).unwrap();
    run(&engine, "recording.set_pre_roll_on", json!({ "on": true })).unwrap();
    run(&engine, "recording.set_count_in", json!({ "on": true })).unwrap();
    let sounds = |part: &[f32]| part.iter().any(|sample| *sample != 0.0);
    for (when, before, during) in [
        ("always", true, true),
        ("count_in", true, false),
        ("pre_roll", true, false),
        ("recording", false, true),
    ] {
        run(&engine, "recording.set_click_when", json!({ "when": when })).unwrap();
        run(&engine, "transport.seek", json!({ "seconds": 2.0 })).unwrap();
        engine.render_wav(u64::from(BLOCK)).unwrap();
        let play_from = run(&engine, "recorder.start_recording", json!({})).unwrap().unwrap();
        assert_eq!(play_from, json!(0.0), "{when}");
        let heard = left(engine.render_wav(3 * RATE as u64).unwrap());
        run(&engine, "recorder.stop_recording", json!({})).unwrap();
        // The input hears what's played: the take has the clicks on it.
        run(&engine, "history.undo", json!({})).unwrap();
        let said = (sounds(&heard[..2 * RATE]), sounds(&heard[2 * RATE..]));
        assert_eq!(said, (before, during), "{when}");
    }
    run(&engine, "transport.play", json!({})).unwrap();
    let after = left(engine.render_wav(2 * RATE as u64).unwrap());
    assert!(sounds(&after), "played, it clicks as it's set");
}

/// Everything played armed for a pass of the whole band by one action, and
/// one undo; the click isn't played.
#[test]
fn every_track_is_armed_by_one_action() {
    let folder = tempfile::tempdir().unwrap();
    let engine = engine(folder.path());
    click_and_mic(&engine);
    let track = Track::new(TrackId(3), "Bass");
    engine.project.execute_all(vec![TrackAction::AddTrack { track }.into()]).unwrap();
    let armed = || {
        let state = engine.project.state();
        [1, 2, 3].map(|track| state.mixer.strip(TrackId(track)).armed)
    };
    run(&engine, "mixer.arm_all", json!({ "armed": true })).unwrap();
    assert_eq!(armed(), [false, true, true]);
    run(&engine, "history.undo", json!({})).unwrap();
    assert_eq!(armed(), [false, true, false]);
    run(&engine, "mixer.arm_all", json!({ "armed": false })).unwrap();
    assert_eq!(armed(), [false, false, false]);
}

/// A take put aside as unused may be what an undo brings back: the next one
/// isn't given its name, or the undo would play that.
#[test]
fn a_take_isnt_named_as_one_put_aside() {
    let folder = tempfile::tempdir().unwrap();
    let engine = engine(folder.path());
    click_and_mic(&engine);
    let aside = folder.path().join(media::ASIDE).join("Media");
    std::fs::create_dir_all(&aside).unwrap();
    std::fs::write(aside.join("Mic-01.wav"), b"an old take").unwrap();
    run(&engine, "recorder.start_recording", json!({})).unwrap();
    engine.render_wav(4 * u64::from(BLOCK)).unwrap();
    let stopped = run(&engine, "recorder.stop_recording", json!({})).unwrap().unwrap();
    assert_eq!(stopped["media"], json!(["Mic-02.wav"]));
}

/// Another song opened while it records: the takes are the song's they were
/// recorded in, and the one opened has none of them.
#[test]
fn opening_another_song_leaves_the_takes_in_the_one_recorded() {
    let root = tempfile::tempdir().unwrap();
    let (first, second) = (root.path().join("First"), root.path().join("Second"));
    let engine = engine(&second);
    engine.new_session(&first).unwrap();
    click_and_mic(&engine);
    run(&engine, "recorder.start_recording", json!({})).unwrap();
    engine.render_wav(4 * u64::from(BLOCK)).unwrap();
    engine.open(&second).unwrap();
    assert!(!engine.recorder_state().recording(), "stopped with the song left");
    assert_eq!(engine.project.state().items.all().len(), 0, "nothing of it here");
    engine.open(&first).unwrap();
    assert_eq!(
        engine.project.state().items.on(TrackId(2)).count(),
        1,
        "the take is where it was sung"
    );
}

/// The setlist's own way to another song doesn't stop anything first: what
/// was recorded still goes in the song it was recorded in.
#[test]
fn a_song_swapped_in_while_recording_gets_none_of_the_takes() {
    let root = tempfile::tempdir().unwrap();
    let (first, second) = (root.path().join("First"), root.path().join("Second"));
    let engine = engine(&second);
    click_and_mic(&engine);
    engine.new_session(&first).unwrap();
    click_and_mic(&engine);
    run(&engine, "recorder.start_recording", json!({})).unwrap();
    engine.render_wav(4 * u64::from(BLOCK)).unwrap();
    engine.session.open(&second).unwrap();
    engine.link_tick(engine.midi_now_us());
    assert!(!engine.recorder_state().recording(), "the tick stopped it");
    assert_eq!(
        engine.project.state().items.on(TrackId(2)).count(),
        0,
        "the same track here has nothing new"
    );
    engine.open(&first).unwrap();
    assert_eq!(engine.project.state().items.on(TrackId(2)).count(), 1);
}

#[test]
fn a_track_taken_away_while_it_records_comes_back_for_its_take() {
    let folder = tempfile::tempdir().unwrap();
    let engine = engine(folder.path());
    click_and_mic(&engine);
    run(&engine, "recorder.start_recording", json!({})).unwrap();
    engine.render_wav(4 * u64::from(BLOCK)).unwrap();
    engine.project.execute(TrackAction::RemoveTrack { id: TrackId(2) }.into()).unwrap();
    run(&engine, "recorder.stop_recording", json!({})).unwrap();
    let state = engine.project.state();
    assert_eq!(state.tracks.get(TrackId(2)).unwrap().name, "Mic");
    assert_eq!(state.items.on(TrackId(2)).count(), 1);
}

/// The app ends while it records. The song opened again has what was
/// recorded, as one step; opened once more, it isn't put in twice.
#[test]
fn a_recording_the_app_ended_in_is_back_when_the_song_opens() {
    let root = tempfile::tempdir().unwrap();
    let song = root.path().join("Song");
    {
        let engine = engine(&song);
        click_and_mic(&engine);
        engine.save().unwrap();
        run(&engine, "recorder.start_recording", json!({})).unwrap();
        engine.render_wav(48_000).unwrap();
        let log = song.join(".session-recording");
        for _ in 0..4_000 {
            if std::fs::read_to_string(&log).is_ok_and(|log| log.lines().count() >= 2) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        // Nothing stops it: the engine goes as the process would.
    }
    let log = std::fs::read(song.join(".session-recording")).unwrap();
    let again = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: BLOCK,
        ..Config::default()
    })
    .unwrap();
    again.open(&song).unwrap();
    let state = again.project.state();
    let takes: Vec<&item::Item> = state.items.on(TrackId(2)).collect();
    assert_eq!(takes.len(), 1, "back in the song");
    assert!(frames(takes[0].length) >= 12_000, "{}", takes[0].length);
    assert!(recording::is_recovered(takes[0]), "till somebody has looked at it");
    let keep = ItemAction::SetItemData {
        id: takes[0].id,
        data: recording::recovered(&takes[0].data, false),
    };
    again.project.execute_all(vec![keep.into()]).unwrap();
    again.session.flush();
    assert!(!song.join(".session-recording").exists(), "let go once the takes are on disk");
    again.new_session(&root.path().join("Other")).unwrap();
    // As if it had ended again just before the log went.
    std::fs::write(song.join(".session-recording"), log).unwrap();
    again.open(&song).unwrap();
    assert_eq!(again.project.state().items.on(TrackId(2)).count(), 1, "once");
    again.session.flush();
    assert!(!song.join(".session-recording").exists());
}

/// A setlist that puts the song recording back in (or whose next song
/// doesn't open) ends the capture: what was recorded is kept, and the
/// recorder doesn't go on saying it records.
#[test]
fn a_recording_cut_with_its_song_still_open_is_stopped() {
    let folder = tempfile::tempdir().unwrap();
    let engine = engine(folder.path());
    click_and_mic(&engine);
    run(&engine, "recorder.start_recording", json!({})).unwrap();
    engine.render_wav(4 * u64::from(BLOCK)).unwrap();
    engine.recorder.cut(None);
    engine.link_tick(engine.midi_now_us());
    assert!(!engine.recorder_state().recording());
    assert_eq!(engine.project.state().items.on(TrackId(2)).count(), 1);
}

/// A folder that isn't a song's doesn't open: the song open still records
/// beside itself.
#[test]
fn a_song_that_doesnt_open_leaves_the_open_ones_media_where_it_was() {
    let root = tempfile::tempdir().unwrap();
    let (song, broken) = (root.path().join("Song"), root.path().join("Broken"));
    let engine = engine(&song);
    std::fs::create_dir(&broken).unwrap();
    std::fs::write(broken.join("Broken.session"), "(not a song").unwrap();
    assert!(engine.open(&broken).is_err());
    click_and_mic(&engine);
    run(&engine, "recorder.start_recording", json!({})).unwrap();
    engine.render_wav(4 * u64::from(BLOCK)).unwrap();
    run(&engine, "recorder.stop_recording", json!({})).unwrap();
    assert!(song.join("Mic-01.wav").exists());
}

#[test]
fn freezing_or_recording_cannot_write_to_a_replacement_drive() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("Song");
    let engine = engine(&folder);
    click_and_mic(&engine);
    let away = root.path().join("Away");
    std::fs::rename(&folder, &away).unwrap();
    let freeze = engine.freeze_track(TrackId(1), 0.0);
    assert!(!folder.exists(), "freeze recreated a missing mount");
    assert!(freeze.unwrap_err().contains("missing or replaced"));
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join(".session-history"), b"another song").unwrap();
    assert!(run(&engine, "recorder.start_recording", json!({})).is_err());
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
    std::fs::rename(&folder, root.path().join("Replacement")).unwrap();
    std::fs::rename(&away, &folder).unwrap();
    run(&engine, "recorder.start_recording", json!({})).unwrap();
    engine.render_wav(4 * u64::from(BLOCK)).unwrap();
    run(&engine, "recorder.stop_recording", json!({})).unwrap();
}

#[test]
fn every_take_format_reopens_on_a_comp_lane_and_export() {
    for (pcm16, pcm24, bits) in [(false, false, 32), (false, true, 24), (true, false, 16)] {
        let song = tempfile::tempdir().unwrap();
        let takes = tempfile::tempdir().unwrap();
        let engine = engine(song.path());
        engine
            .change_settings(device_settings::DeviceAction::Recording(device_settings::RecordingDefaults {
                pcm16,
                pcm24,
                folder: takes.path().display().to_string(),
                pattern: "Live $track".into(),
                ..Default::default()
            }))
            .unwrap();
        click_and_mic(&engine);
        run(&engine, "recorder.start_recording", json!({})).unwrap();
        engine.render_wav(48000).unwrap();
        run(&engine, "recorder.stop_recording", json!({})).unwrap();
        let file = std::fs::read_dir(takes.path()).unwrap().next().unwrap().unwrap().path();
        assert!(file.file_name().unwrap().to_string_lossy().contains("Live"));
        let spec = hound::WavReader::open(&file).unwrap().spec();
        assert_eq!(spec.bits_per_sample, bits);
        engine
            .project
            .execute_all(vec![
                ProjectAction::Mixer(MixerAction::SetMute {
                    id: StripId::Track(TrackId(1)),
                    muted: true,
                }),
                ProjectAction::Mixer(MixerAction::SetRecordArm {
                    id: TrackId(2),
                    armed: false,
                }),
            ])
            .unwrap();
        engine.save().unwrap();
        drop(engine);
        let opened = studio_parts::start(Config {
            output: Output::Offline,
            block_frames: BLOCK,
            ..Default::default()
        })
        .unwrap();
        opened.open_song_file(song.path()).unwrap();
        let state = opened.project.state();
        let take = state.items.on(TrackId(2)).next().unwrap();
        assert_eq!(recording::PassId::of(take), Some(recording::PassId(take.id)));
        let lanes = state.compings.get(Owner::Track(TrackId(2))).unwrap();
        assert_eq!(lanes.active(), Some(comping::Choice::Lane(lanes.lanes()[0].id)));
        use comping::{Area, CompId, CompingAction};
        use render::Listening as _;
        let on = |action| {
            ProjectAction::Lanes(project::lanes::LaneAction {
                owner: Owner::Track(TrackId(2)),
                action,
            })
        };
        let comp = CompId(1);
        opened
            .project
            .execute_all(vec![
                on(CompingAction::CreateComp {
                    id: comp,
                    name: "Chosen".into(),
                }),
                on(CompingAction::AddCompArea {
                    comp,
                    area: Area::new(0., 1., lanes.lanes()[0].id),
                }),
            ])
            .unwrap();
        assert_eq!(
            opened.project.state().compings.get(Owner::Track(TrackId(2))).unwrap().active(),
            Some(comping::Choice::Comp(comp))
        );
        let files = opened
            .listening
            .render_mix(render::RenderMix {
                request: render::RenderRequest {
                    format: render::Format {
                        sample: render::Sample::Int24,
                        ..Default::default()
                    },
                    ..Default::default()
                },
                change: Vec::new(),
                bypass_signal: false,
                exact: true,
                full: false,
            })
            .unwrap();
        let mut output = hound::WavReader::open(song.path().join(&files[0].path)).unwrap();
        assert!(output.samples::<i32>().any(|s| s.unwrap().abs() > 100));
    }
}

#[test]
fn queued_play_after_sleep_preserves_the_first_click_and_device_clock() {
    let first = |wait: u64| {
        let folder = tempfile::tempdir().unwrap();
        let engine = engine(folder.path());
        click_and_mic(&engine);
        engine.render_into(wait, &mut Vec::new()).unwrap();
        assert_eq!(engine.transport.now(), wait);
        engine.transport.execute(TransportAction::Play).unwrap();
        let mut samples = Vec::new();
        engine.render_into(u64::from(BLOCK), &mut samples).unwrap();
        assert!(engine.transport.state().playing);
        assert_eq!(engine.transport.now(), wait + u64::from(BLOCK));
        assert!(samples.iter().any(|&s| s != 0.));
        samples
    };
    assert_eq!(first(512), first(512 * 200));
}

#[test]
fn a_monitored_input_after_sleep_reaches_the_first_frame() {
    let folder = tempfile::tempdir().unwrap();
    let engine = engine(folder.path());
    click_and_mic(&engine);
    engine
        .project
        .execute(
            MixerAction::SetMonitoring {
                id: TrackId(2),
                monitoring: mixer::Monitoring::On,
            }
            .into(),
        )
        .unwrap();
    engine.render_into(96_000, &mut Vec::new()).unwrap();
    engine
        .play_at_inputs(vec![vec![0.25; BLOCK as usize], vec![0.; BLOCK as usize]])
        .unwrap();
    let mut samples = Vec::new();
    engine.render_into(u64::from(BLOCK), &mut samples).unwrap();
    assert_eq!(samples[0], 0.25);
}

#[test]
fn sound_recovery_leaves_the_writer_and_its_take_in_place() {
    use std::time::{Duration, Instant};
    let folder = tempfile::tempdir().unwrap();
    let engine = Arc::new(
        studio_parts::start(Config {
            output: Output::Null,
            workers: Some(2),
            block_frames: BLOCK,
            ..Config::default()
        })
        .unwrap(),
    );
    engine.new_session(folder.path()).unwrap();
    click_and_mic(&engine);
    run(&engine, "recorder.start_recording", json!({})).unwrap();
    let clock = engine.sound_clock.as_ref().unwrap();
    let advance = || {
        let before = clock.progress().0;
        let start = Instant::now();
        while clock.progress().0 < before + 5 {
            assert!(start.elapsed() < Duration::from_secs(3));
            std::thread::park_timeout(Duration::from_millis(2));
        }
    };
    advance();
    let release = super::playback_position::hold_one_block(&engine);
    engine.keep_device();
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(1850) {
        assert_eq!(engine.sound_source.load(Ordering::Acquire), 0);
        std::thread::park_timeout(Duration::from_millis(10));
    }
    assert!(engine.sound_warning(&[]).is_some());
    assert!(engine.recorder_state().recording());
    release.send(()).unwrap();
    advance();
    let stopped = run(&engine, "recorder.stop_recording", json!({})).unwrap().unwrap();
    assert_eq!(stopped["media"], json!(["Mic-01.wav"]));
    assert_eq!(stopped["lost"], json!(0));
    assert_eq!(engine.project.state().items.on(TrackId(2)).count(), 1);
    assert!(read(&folder.path().join("Mic-01.wav")).len() >= 8 * BLOCK as usize);
}
