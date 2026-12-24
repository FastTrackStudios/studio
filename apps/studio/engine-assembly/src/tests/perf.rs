//! Step 2's baselines (PERF.md): a generated project of 16 tracks, three
//! minutes long, rendered offline, with every processor's meter printed.
//! Ignored by `just test` (it renders three minutes and writes 8 MB of
//! media); run it on purpose, in the release profile, on a machine doing
//! nothing else:
//!
//! ```sh
//! cargo test --release -p studio-engine --lib perf:: -- --ignored --nocapture
//! ```
//!
//! It's also where "no block over its budget" is claimed: real timings are
//! this machine's speed, so they're asserted here, with the machine named in
//! PERF.md, and never in `cargo test` (where a debug build on a busy machine
//! makes them noise). The rule that counts a block over is tested with given
//! numbers in `tests/graph/meters.rs`.

use super::studio_parts;
use std::time::Instant;

use crate::{Config, EngineAction, Output};
use transport::TransportAction;

const TRACKS: u64 = 16;
const SECONDS: u64 = 180;
/// Every item is two seconds, fading in and out over 10 ms, back to back.
const ITEM_SECONDS: u64 = 2;

#[test]
#[ignore = "a baseline, not a check: renders three minutes"]
fn a_sixteen_track_three_minute_project_renders() {
    let folder = std::env::temp_dir().join(format!("studio-engine-perf-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    // Four pieces of media, two seconds each, stereo.
    for m in 0..4_u32 {
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 48_000,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut writer = hound::WavWriter::create(folder.join(format!("{m}.wav")), spec).unwrap();
        for n in 0..96_000_u32 {
            let sample = ((n * (m + 3)) % 199) as f32 / 199.0 - 0.5;
            writer.write_sample(sample).unwrap();
            writer.write_sample(-sample).unwrap();
        }
        writer.finalize().unwrap();
    }
    let tracks: Vec<_> = (1..=TRACKS)
        .map(|t| serde_json::json!({"id": t, "name": format!("Track {t}"), "gain": 0.25}))
        .collect();
    let items: Vec<_> = (1..=TRACKS)
        .flat_map(|t| (0..SECONDS / ITEM_SECONDS).map(move |n| (t, n)))
        .map(|(t, n)| {
            serde_json::json!({"id": t * 1_000 + n, "track": t, "kind": "audio", "position": (n * ITEM_SECONDS) as f64,
                "length": ITEM_SECONDS as f64, "fade_in": {"seconds": 0.01}, "fade_out": {"seconds": 0.01},
                "data": {"source": format!("{}.wav", (t + n) % 4)}})
        })
        .collect();
    let path = folder.join("song.json");
    std::fs::write(&path, serde_json::json!({"tracks": tracks, "items": items}).to_string()).unwrap();

    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 256,
        ..Config::default()
    })
    .unwrap();
    let opened = Instant::now();
    engine.open(&path).unwrap();
    let open_ms = opened.elapsed().as_secs_f64() * 1e3;
    engine
        .execute(EngineAction::Transport(TransportAction::SetMetronome { on: false }))
        .unwrap();
    engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
    let frames = SECONDS * 48_000;
    let mut samples = Vec::with_capacity(frames as usize * 2);
    let began = Instant::now();
    engine.render_into(frames, &mut samples).unwrap();
    let took = began.elapsed().as_secs_f64();
    assert!(samples.iter().any(|sample| *sample != 0.0));

    println!(
        "{} items on {TRACKS} tracks; opened (document, 4 media decoded, graph built) in {open_ms:.1} ms",
        items.len()
    );
    println!("rendered {SECONDS} s in {:.3} s: {:.0}x real time", took, SECONDS as f64 / took);
    println!(
        "{:<18} {:>8} {:>8} {:>10} {:>10} {:>10} {:>6}",
        "", "load", "peak", "mean", "99% under", "longest", "over"
    );
    let mut seen = std::collections::BTreeMap::<&str, (u32, f64, f64, f64)>::new();
    for meter in engine.meters() {
        let s = meter.stats;
        println!(
            "{:<18} {:>7.3}% {:>7.2}% {:>7.1} µs {:>7.0} µs {:>7.1} µs {:>6}",
            meter.name, s.load_percent, s.peak_load_percent, s.mean_micros, s.p99_micros, s.max_micros, s.over_budget
        );
        let entry = seen.entry(meter.name).or_default();
        *entry = (
            entry.0 + 1,
            entry.1.max(s.load_percent),
            entry.2 + s.mean_micros,
            entry.3.max(s.max_micros),
        );
    }
    // The bound: in the release profile, rendering offline, no processor's
    // block takes longer than the block lasts (PERF.md records the machine).
    if !cfg!(debug_assertions) {
        for meter in engine.meters().iter().filter(|meter| meter.name != "wake-up lateness") {
            assert_eq!(
                meter.stats.over_budget, 0,
                "{} ({:?}) over budget: {:?}",
                meter.name, meter.node, meter.stats
            );
        }
    }
    for (name, (count, load, mean, longest)) in seen.iter().filter(|(_, (count, ..))| *count > 1) {
        println!(
            "{name}: {count} of them, mean {:.2} µs a block each, highest load {load:.3}%, longest {longest:.1} µs",
            mean / f64::from(*count)
        );
    }
    // Ours, made above.
    std::fs::remove_dir_all(&folder).unwrap();
}
