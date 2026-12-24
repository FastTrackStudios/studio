//! The jobs board and the engine's own readings, served: `jobs.*` lists and
//! stops the work going on; `read.get_performance` gives the graph's load
//! and each track's from the real-time meters; `read.get_audio_health`
//! gives the blocks since it was last asked.

use super::studio_parts;
use crate::{Config, Engine, Output};
use actions::{Action, ActionError, CATALOG, Refusal, Request};
use audio_item::AudioItem;
use item::ItemId;
use jobs::Jobs as _;
use serde_json::{Value, json};
use track::{Track, TrackId};

const RATE: u32 = 48_000;
const BLOCK: u32 = 512;

fn offline() -> Engine {
    studio_parts::start(Config {
        output: Output::Offline,
        block_frames: BLOCK,
        ..Config::default()
    })
    .expect("the offline output always opens")
}

fn run(engine: &Engine, name: &str, mut value: Value) -> Result<Option<Value>, Refusal> {
    value["action"] = json!(name);
    let body: action_call::Value = serde_json::from_value(value.clone()).expect("an object");
    let action = Action::from_value(body).unwrap_or_else(|why| panic!("{name}: {why}: {value}"));
    engine.run(Request {
        by: session::Author::LOCAL,
        action,
    })
}

/// Two tracks, each a second of tone, the files in `dir`.
fn song(dir: &std::path::Path) -> Engine {
    let engine = offline();
    for (id, hz) in [(1_u64, 220.0), (2, 330.0)] {
        let path = dir.join(format!("tone{id}.wav"));
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: RATE,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut writer = hound::WavWriter::create(&path, spec).unwrap();
        for n in 0..RATE {
            let t = f64::from(n) / f64::from(RATE);
            writer.write_sample(((std::f64::consts::TAU * hz * t).sin() * 0.3) as f32).unwrap();
        }
        writer.finalize().unwrap();
        run(
            &engine,
            "track.add_track",
            json!({"track": Track::new(TrackId(id), format!("Tone {id}"))}),
        )
        .unwrap();
        let item = AudioItem::new(path.display().to_string()).item(ItemId(id), TrackId(id), 0.0, 1.0);
        run(&engine, "item.add_item", json!({"item": item})).unwrap();
    }
    engine
}

fn play_blocks(engine: &Engine, blocks: u32) {
    run(engine, "transport.play", json!({})).unwrap();
    let mut samples = Vec::new();
    engine.render_into(u64::from(blocks * BLOCK), &mut samples).unwrap();
}

#[test]
fn every_jobs_and_reading_name_is_served() {
    let names: Vec<String> = CATALOG
        .iter()
        .filter(|e| e.name.contract == "jobs" || matches!(e.name.to_string().as_str(), "read.get_performance" | "read.get_audio_health"))
        .map(|e| e.name.to_string())
        .collect();
    assert_eq!(names.len(), 4, "{names:?}");
    let mut problems = Vec::new();
    for name in &names {
        let engine = offline();
        let job = engine.jobs.start("Rendering".into(), 10, true);
        let value = match name.as_str() {
            "jobs.list_jobs" | "read.get_audio_health" => json!({}),
            "jobs.cancel_job" => json!({"id": job.0}),
            "read.get_performance" => json!({"sort": "cpu", "limit": 5}),
            other => {
                problems.push(format!("{other}: no sample: serve it and give it one"));
                continue;
            }
        };
        match run(&engine, name, value) {
            Ok(Some(_)) => {}
            Err(Refusal::Action(ActionError::NotServed { .. })) => problems.push(format!("{name}: not served")),
            other => problems.push(format!("{name}: {other:?}")),
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn work_going_on_is_listed_and_a_cancel_reaches_it() {
    let engine = offline();
    let render = engine.jobs.start("Rendering the mix".into(), 100, true);
    let open = engine.jobs.start("Opening the song".into(), 0, false);
    let listed = run(&engine, "jobs.list_jobs", json!({})).unwrap().unwrap();
    let labels: Vec<&str> = listed["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|job| job["label"].as_str().unwrap())
        .collect();
    assert_eq!(labels, ["Rendering the mix", "Opening the song"], "{listed}");
    assert_eq!(
        run(&engine, "jobs.cancel_job", json!({"id": render.0})).unwrap().unwrap(),
        json!({"cancelled": {"id": render.0}})
    );
    assert!(engine.jobs.is_cancelled(render), "the work sees it");
    let refused = run(&engine, "jobs.cancel_job", json!({"id": open.0}));
    assert!(
        matches!(refused, Err(Refusal::Jobs(jobs::JobError::NotCancellable { .. }))),
        "{refused:?}"
    );
}

#[test]
fn a_finished_render_leaves_no_job_on_the_board() {
    let dir = tempfile::tempdir().unwrap();
    let engine = song(dir.path());
    let (_, frames) = engine.render_song_wav().unwrap();
    assert!(frames > 0);
    assert!(engine.jobs.list().is_empty(), "finished, so off the board");
}

#[test]
fn the_meter_reads_the_graph_and_each_track_from_the_blocks_played() {
    let dir = tempfile::tempdir().unwrap();
    let engine = song(dir.path());
    play_blocks(&engine, 50);
    let meter = run(&engine, "read.get_performance", json!({})).unwrap().unwrap();
    let names: Vec<&str> = meter["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Tone 1", "Tone 2"], "the song's order: {meter}");
    assert!(meter["rt_cpu_pct"].as_f64().unwrap() > 0.0, "the graph ran: {meter}");
    assert!(
        meter["tracks"][0]["media_cpu_pct"].as_f64().unwrap() > 0.0,
        "its player and fader ran: {meter}"
    );
    let block_ms = f64::from(BLOCK) / f64::from(RATE) * 1_000.0;
    assert!((meter["block_ms"].as_f64().unwrap() - block_ms).abs() < 1e-9);
    let again = run(&engine, "read.get_performance", json!({"sort": "media", "limit": 1}))
        .unwrap()
        .unwrap();
    assert!(again["version"].as_u64() > meter["version"].as_u64(), "a new reading");
    assert_eq!(again["tracks"].as_array().unwrap().len(), 1, "the limit");
}

#[test]
fn the_audio_health_is_of_the_blocks_since_it_was_last_asked() {
    let engine = offline();
    assert_eq!(
        run(&engine, "read.get_audio_health", json!({})).unwrap(),
        Some(Value::Null),
        "no block yet"
    );
    play_blocks(&engine, 100);
    let health = run(&engine, "read.get_audio_health", json!({})).unwrap().unwrap();
    assert_eq!(health["blocks"], json!(100), "{health}");
    assert_eq!(health["frames"], json!(BLOCK));
    assert!(
        health["mean_ms"].as_f64().unwrap() > 0.0 && health["mean_ms"].as_f64() <= health["peak_ms"].as_f64(),
        "{health}"
    );
    let mut samples = Vec::new();
    engine.render_into(u64::from(10 * BLOCK), &mut samples).unwrap();
    let next = run(&engine, "read.get_audio_health", json!({})).unwrap().unwrap();
    assert_eq!(next["blocks"], json!(10), "only the blocks since: {next}");
}

/// The graph's workers are in the audio health: how many, the priority
/// they were given (real-time asked: on macOS the time-constraint policy,
/// elsewhere real-time or why not, never unsaid), the audio thread's, and
/// the blocks the real-time thread waited for them. Offline, nobody asks.
#[test]
fn the_audio_health_says_what_priority_the_workers_run_at_and_what_they_cost() {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: BLOCK,
        workers: Some(3),
        realtime_workers: Some(true),
        ..Config::default()
    })
    .unwrap();
    play_blocks(&engine, 50);
    let health = run(&engine, "read.get_audio_health", json!({})).unwrap().unwrap();
    assert_eq!(health["workers"], json!(3), "{health}");
    let priority = health["worker_priority"].as_str().unwrap();
    #[cfg(target_os = "macos")]
    assert_eq!(priority, "time-constraint ×3");
    #[cfg(not(target_os = "macos"))]
    assert!(
        priority.starts_with("SCHED_") || priority.starts_with("normal (") && !priority.contains("not asked"),
        "{priority}"
    );
    assert_eq!(health["audio_priority"], json!("offline (no real-time thread)"));
    assert!(health["worker_waits"].as_u64().unwrap() <= 50, "{health}");
    assert!(health["worker_wait_max_ms"].as_f64().unwrap() >= 0.0);

    let unasked = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: BLOCK,
        workers: Some(2),
        ..Config::default()
    })
    .unwrap();
    play_blocks(&unasked, 5);
    let health = run(&unasked, "read.get_audio_health", json!({})).unwrap().unwrap();
    assert_eq!(health["worker_priority"], json!("normal (not asked) ×2"), "offline: {health}");
}
