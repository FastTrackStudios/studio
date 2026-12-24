//! Editing recorded items by hand, served: `arrange.*` through
//! `Engine::run` on WAV files this test writes. A sung track with breaths
//! between its phrases, and a bass played late against a kick.

use std::path::Path;

use actions::{Action, Refusal, Request};
use audio_item::AudioItem;
use item::{ItemAction, ItemId};
use project::{HistoryAction, Project as _, ProjectAction, ProjectState};
use serde_json::{Value, json};
use track::{Track, TrackAction, TrackId};

use super::studio_parts;
use crate::{Config, Engine, EngineAction, Output};

const RATE: f64 = 48_000.0;
const LENGTH: f64 = 8.0;
/// Where the voice sings, and where it breathes, seconds.
const PHRASES: [(f64, f64); 3] = [(1.0, 2.2), (3.2, 4.4), (5.6, 7.0)];
const BREATHS: [(f64, f64); 2] = [(2.75, 3.05), (5.1, 5.4)];

fn noise(state: &mut u64) -> f64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    (*state >> 40) as f64 / f64::from(1u32 << 23) - 1.0
}

/// Rises and falls over 20 ms at each end of `span`.
fn shaped(t: f64, (start, end): (f64, f64)) -> f64 {
    ((t - start) / 0.02).clamp(0.0, 1.0) * ((end - t) / 0.02).clamp(0.0, 1.0)
}

fn voice() -> Vec<f32> {
    let mut state = 7;
    let mut last = 0.0;
    (0..(LENGTH * RATE) as usize)
        .map(|n| {
            let t = n as f64 / RATE;
            let sung: f64 = PHRASES.iter().map(|span| shaped(t, *span)).sum();
            let breath: f64 = BREATHS
                .iter()
                .map(|(a, b)| {
                    if (*a..*b).contains(&t) {
                        ((t - a) / (b - a) * std::f64::consts::PI).sin()
                    } else {
                        0.0
                    }
                })
                .sum();
            // Air, not rumble: the noise's differences.
            let white = noise(&mut state);
            let air = white - last;
            last = white;
            let tone: f64 = (1..=6)
                .map(|h| (std::f64::consts::TAU * 220.0 * f64::from(h) * t).sin() / f64::from(h))
                .sum();
            (sung * tone * 0.25 + breath * air * 0.02 + white * 1e-5) as f32
        })
        .collect()
}

/// Plucked notes at `at`.
fn struck(at: &[f64], hz: f64) -> Vec<f32> {
    let mut state = 11;
    let mut out: Vec<f32> = (0..(LENGTH * RATE) as usize).map(|_| (noise(&mut state) * 1e-5) as f32).collect();
    for at in at {
        let start = (at * RATE) as usize;
        for (n, out) in out[start..].iter_mut().take((RATE * 0.4) as usize).enumerate() {
            let t = n as f64 / RATE;
            *out += ((t / 0.001).min(1.0) * (-9.0 * t).exp() * (std::f64::consts::TAU * hz * t).sin() * 0.6) as f32;
        }
    }
    out
}

fn put(engine: &Engine, dir: &Path, id: u64, name: &str, samples: &[f32]) {
    let path = dir.join(format!("{name}.wav"));
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE as u32,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&path, spec).unwrap();
    samples.iter().for_each(|s| writer.write_sample(*s).unwrap());
    writer.finalize().unwrap();
    let item = AudioItem::new(path.display().to_string()).item(ItemId(id), TrackId(id), 0.0, LENGTH);
    for action in [
        ProjectAction::Track(TrackAction::AddTrack {
            track: Track::new(TrackId(id), name),
        }),
        ProjectAction::Item(ItemAction::AddItem { item }),
    ] {
        engine.execute(EngineAction::Project(action)).unwrap();
    }
}

/// The kick on every half second; the bass 12 to 25 ms behind it.
fn kicks() -> Vec<f64> {
    (2..14).map(|n| f64::from(n) * 0.5).collect()
}

fn song(dir: &Path) -> Engine {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .unwrap();
    put(&engine, dir, 1, "Voice", &voice());
    put(&engine, dir, 2, "Kick", &struck(&kicks(), 60.0));
    let late: Vec<f64> = kicks().iter().enumerate().map(|(n, at)| at + 0.012 + 0.001 * n as f64).collect();
    put(&engine, dir, 3, "Bass", &struck(&late, 110.0));
    engine
}

fn run(engine: &Engine, name: &str, mut value: Value) -> Result<Value, Refusal> {
    value["action"] = json!(name);
    let action = Action::from_value(serde_json::from_value(value).unwrap()).unwrap();
    engine
        .run(Request {
            by: session::Author::LOCAL,
            action,
        })
        .map(Option::unwrap_or_default)
}

fn undone(engine: &Engine, before: &ProjectState) {
    engine
        .execute(EngineAction::Project(ProjectAction::History(HistoryAction::Undo)))
        .unwrap();
    assert!(engine.project.state() == *before, "one undo step puts everything back");
}

fn on(track: u64) -> Value {
    json!({"tracks": [track]})
}

#[test]
fn silence_is_taken_out_round_the_phrases_and_comes_back() {
    // The breaths peak about -33 dB: under this, so they go with the silence.
    let dir = tempfile::tempdir().unwrap();
    let engine = song(dir.path());
    let before = engine.project.state();
    let shown = run(
        &engine,
        "arrange_read.preview_edit",
        json!({"request": {"action": "strip_silence", "on": on(1), "threshold_db": -30.0}}),
    )
    .unwrap();
    assert!(engine.project.state() == before, "a preview changes nothing");
    let said = run(&engine, "arrange.strip_silence", json!({"on": on(1), "threshold_db": -30.0})).unwrap();
    assert_eq!(shown["spots"], said["spots"], "what was shown is what's done");
    let state = engine.project.state();
    let mut kept: Vec<(f64, f64)> = state.items.on(TrackId(1)).map(|item| (item.position, item.end())).collect();
    kept.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(kept.len(), 3, "{kept:?}");
    for ((start, end), (from, to)) in kept.iter().zip(PHRASES) {
        assert!(
            *start <= from && from - start < 0.06 && *end >= to && end - to < 0.12,
            "{start}..{end} holds {from}..{to}"
        );
    }
    run(&engine, "arrange.restore_items", json!({"on": on(1)})).unwrap();
    assert_eq!(
        engine.project.state().items.on(TrackId(1)).count(),
        1,
        "the pieces are one item again"
    );
    engine
        .execute(EngineAction::Project(ProjectAction::History(HistoryAction::Undo)))
        .unwrap();
    undone(&engine, &before);
}

#[test]
fn breaths_are_found_turned_down_each_by_itself_and_put_back() {
    let dir = tempfile::tempdir().unwrap();
    let engine = song(dir.path());
    let before = engine.project.state();
    let said = run(
        &engine,
        "arrange.clean_up",
        json!({"on": on(1), "breaths": {"lower": 12.0}, "leave": [5.25]}),
    )
    .unwrap();
    let spots = said["spots"].as_array().unwrap();
    assert_eq!(spots.len(), 1, "one breath of two: the other was left: {said}");
    let found = spots[0]["start"].as_f64().unwrap();
    assert!((found - BREATHS[0].0).abs() < 0.08, "{said}");
    let state = engine.project.state();
    let breath = state
        .items
        .on(TrackId(1))
        .find(|item| item.data.contains_key(item_editing::FOUND))
        .unwrap()
        .clone();
    assert!((item_editing::gain_of(&breath) - 0.251).abs() < 0.001);
    run(
        &engine,
        "arrange.restore_items",
        json!({"on": {"items": state.items.on(TrackId(1)).map(|item| item.id.0).collect::<Vec<_>>()}}),
    )
    .unwrap();
    let back = engine.project.state();
    let item = back.items.on(TrackId(1)).next().unwrap();
    assert_eq!((back.items.on(TrackId(1)).count(), item.length), (1, LENGTH));
    engine
        .execute(EngineAction::Project(ProjectAction::History(HistoryAction::Undo)))
        .unwrap();
    undone(&engine, &before);
}

#[test]
fn a_late_bass_is_tightened_to_the_kick_as_one_step() {
    let dir = tempfile::tempdir().unwrap();
    let engine = song(dir.path());
    let before = engine.project.state();
    for method in ["slice", "stretch"] {
        let said = run(
            &engine,
            "arrange.tighten",
            json!({"on": on(3), "to": {"hits": [2]}, "method": method}),
        )
        .unwrap();
        let tight = &said["tightness"];
        assert_eq!(tight["notes"], json!(12), "{method}: {said}");
        assert!(
            tight["before_ms"].as_f64().unwrap() > 10.0 && tight["after_ms"].as_f64().unwrap() < 1.0,
            "{method}: {tight}"
        );
        // Listened to again, it's on the kick.
        let again = run(
            &engine,
            "arrange_read.preview_edit",
            json!({"request": {"action": "tighten", "on": on(3), "to": {"hits": [2]}}}),
        );
        if method == "slice" {
            let again = again.unwrap();
            assert!(again["tightness"]["before_ms"].as_f64().unwrap() < 1.5, "{method}: {again}");
        }
        undone(&engine, &before);
    }
}

#[test]
fn tab_goes_from_note_to_note_both_ways() {
    let dir = tempfile::tempdir().unwrap();
    let engine = song(dir.path());
    let next = |at: f64, back: bool| {
        run(&engine, "arrange_read.next_attack", json!({"tracks": [2], "at": at, "back": back})).unwrap()["at"]
            .as_f64()
            .unwrap()
    };
    assert!((next(0.2, false) - 1.0).abs() < 0.003, "{}", next(0.2, false));
    assert!((next(1.0, false) - 1.5).abs() < 0.003);
    assert!((next(1.5, true) - 1.0).abs() < 0.003);
    assert_eq!(next(0.5, true), 0.0, "the item's edge");
}

#[test]
fn levels_are_matched_and_notes_split() {
    let dir = tempfile::tempdir().unwrap();
    let engine = song(dir.path());
    run(&engine, "arrange.normalize_items", json!({"on": on(2), "db": -1.0})).unwrap();
    let state = engine.project.state();
    let gain = item_editing::gain_of(state.items.get(ItemId(2)).unwrap());
    let peak = struck(&kicks(), 60.0).iter().fold(0.0_f64, |peak, s| peak.max(f64::from(s.abs())));
    assert!((20.0 * (gain * peak).log10() + 1.0).abs() < 0.05, "{gain}");
    run(&engine, "arrange.split_at_attacks", json!({"on": on(2)})).unwrap();
    assert_eq!(engine.project.state().items.on(TrackId(2)).count(), 13);
}
