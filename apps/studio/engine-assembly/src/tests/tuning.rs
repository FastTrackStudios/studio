//! A take tuned, in a song: analysed by name, snapped, heard in the
//! render, undone in one step, saved and opened again, and rendered by a
//! copy of the song.

use super::studio_parts;
use std::path::Path;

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
    let path = dir.join("Lead.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&path, spec).unwrap();
    for n in 0..FRAMES {
        let t = f64::from(n) / f64::from(RATE);
        let level = ((n.min(FRAMES - n)) as f64 / 2_400.0).min(1.0);
        let hz = vocal_tuning_dsp::to_hz(SHARP);
        let sample: f64 = (1..12)
            .map(|h| (std::f64::consts::TAU * f64::from(h) * hz * t).sin() / f64::from(h))
            .sum();
        writer.write_sample((0.15 * level * sample) as f32).unwrap();
    }
    writer.finalize().unwrap();
    run(&engine, "track.add_track", json!({ "track": Track::new(TrackId(1), "Lead") })).expect("a track");
    let item = AudioItem::new(path.display().to_string()).item(ItemId(1), TrackId(1), 0.0, 1.5);
    run(&engine, "item.add_item", json!({ "item": item })).expect("an item");
    engine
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
