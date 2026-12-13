//! Ignition real-time lighting performance benchmark.
//!
//! Measures, on the real recital show (`Out of the Black` on `room138-cbu` with
//! `ignition.ig-profile` and `DeskFromRig`):
//! 1. 40 Hz per-frame DMX evaluation (`ItemLights::evaluate_at`, with and
//!    without `SafetyRules`) across 2,000 frames of the song.
//! 2. Show build & rebuild costs (`ItemLights::build`, `ItemLights::rebuild`).
//! 3. Every busk operation (Hit, Fill, Build, Stop, Stop groove, Blue Out,
//!    Black Out, Walk-in) DURING live real-time show playback:
//!    - control-thread call latency (on / off);
//!    - end-to-end latency to take effect on DMX output;
//!    - end-to-end latency to return to the exact show DMX after release;
//!    - correctness check: returned DMX frame equals untouched show output at
//!      that playhead;
//!    - number of full show rebuilds triggered.
//!
//! Run:
//!   cargo bench -p studio-engine --bench ignition
//!   cargo bench -p studio-engine --bench ignition -- --rounds 10

#[path = "../tests/lighting_support/mod.rs"]
mod support;
#[path = "../tests/studio_parts/mod.rs"]
mod studio_parts;

use std::sync::Arc;
use std::time::{Duration, Instant};

use dmx_outlet::Lights;
use light_safety::SafetyRules;
use show_cook::Stage;
use show_cook::items::lists;
use show_cook::live_items::{ItemLights, PlayingItems};
use show_cook::tick::frame_at;
use studio_engine::{Config, EngineAction, Output};
use support::{
    BuskItems, BuskOp, apply_drives, diff_lights, dmx_energy, engage, import_out_of_the_black, load_show, phone_desk,
    release, synced_busk,
};
use time::SampleRate;
use transport::{Transport as _, TransportAction};

const RATE: u32 = 48_000;
const HZ: u32 = 40;
const POLL_STEP: Duration = Duration::from_micros(50);
const TIMEOUT: Duration = Duration::from_secs(5);

struct Stats {
    p50_ms: f64,
    p95_ms: f64,
    max_ms: f64,
}

impl Stats {
    fn of(samples: &[Duration]) -> Self {
        let mut ms: Vec<f64> = samples.iter().map(|d| d.as_secs_f64() * 1_000.0).collect();
        ms.sort_by(f64::total_cmp);
        let at = |q: f64| -> f64 {
            if ms.is_empty() {
                return 0.0;
            }
            let idx = ((ms.len() - 1) as f64 * q).round() as usize;
            ms[idx.min(ms.len() - 1)]
        };
        Self {
            p50_ms: at(0.50),
            p95_ms: at(0.95),
            max_ms: at(1.00),
        }
    }
}

fn frame_to_lights(frame: &show_cook::live::Frame) -> Lights {
    let mut lights = Lights::default();
    lights.numbers = frame.numbers;
    lights.levels = *frame.levels;
    lights
}

/// Evaluate the untouched show's reference DMX frames for a small window
/// `[k.saturating_sub(2)..=k + 1]` to account for audio-block buffering
/// between transport clock read and outlet publish.
fn matches_reference_near(reference: &mut ItemLights, k: u64, actual: &Lights) -> bool {
    let lo = k.saturating_sub(2);
    let hi = k + 1;
    for candidate in lo..=hi {
        let expected = frame_to_lights(reference.evaluate(candidate));
        if diff_lights(actual, &expected).is_none() {
            return true;
        }
    }
    false
}

/// Build an untouched reference `ItemLights` matching `imported` with safety.
fn build_reference(imported: &show_import::Imported) -> ItemLights {
    let project = &imported.project;
    let rig = show_import::pairing::rig(project);
    let stage = Arc::new(Stage::from_project(&rig.patch, &rig.fixtures, &rig.show));
    let cue_lists = lists(&rig.show.lists);
    let items: Vec<item::Item> = project.items.all().to_vec();
    ItemLights::build(&PlayingItems {
        stage,
        lists: &cue_lists,
        items: &items,
        tempo: &project.tempo,
        rate: SampleRate::constant(RATE),
        hz: HZ,
        hand: None,
    })
    .with_safety(&SafetyRules::default())
}

fn parse_rounds() -> usize {
    let args: Vec<String> = std::env::args().collect();
    for pair in args.windows(2) {
        if pair[0] == "--rounds" {
            return pair[1].parse().expect("--rounds N");
        }
    }
    5
}

fn main() {
    let rounds = parse_rounds();
    println!("=== Ignition Realtime Performance Benchmark (Out of the Black / room138-cbu) ===");
    println!("rounds per busk op: {rounds}\n");

    let t_import = Instant::now();
    let imported = import_out_of_the_black();
    println!(
        "imported Out of the Black in {:.1} ms ({} items, {} cues, {} effects, {} hits)",
        t_import.elapsed().as_secs_f64() * 1_000.0,
        imported.project.items.all().len(),
        imported.translation.counts.cues,
        imported.translation.counts.effects,
        imported.translation.counts.hits,
    );

    // -------------------------------------------------------------------------
    // 1. Build & steady-state 40 Hz per-frame DMX evaluation
    // -------------------------------------------------------------------------
    let project = &imported.project;
    let rig = show_import::pairing::rig(project);
    let stage = Arc::new(Stage::from_project(&rig.patch, &rig.fixtures, &rig.show));
    let cue_lists = lists(&rig.show.lists);
    let all_items: Vec<item::Item> = project.items.all().to_vec();
    let playing = PlayingItems {
        stage: stage.clone(),
        lists: &cue_lists,
        items: &all_items,
        tempo: &project.tempo,
        rate: SampleRate::constant(RATE),
        hz: HZ,
        hand: None,
    };

    let t_build = Instant::now();
    let mut lights_plain = ItemLights::build(&playing);
    let build_ms = t_build.elapsed().as_secs_f64() * 1_000.0;

    let t_rebuild = Instant::now();
    let mut lights_safe = ItemLights::rebuild(&playing, lights_plain.working_memory()).with_safety(&SafetyRules::default());
    let rebuild_ms = t_rebuild.elapsed().as_secs_f64() * 1_000.0;

    println!("\n--- 1. Show Build & 40 Hz Frame Evaluation (2,000 frames = 50 s) ---");
    println!("  ItemLights::build (cold)   : {build_ms:8.2} ms (arena {} KiB)", lights_plain.room() / 1024);
    println!("  ItemLights::rebuild + safe : {rebuild_ms:8.2} ms");

    // Warm up a handful of frames, then time 2,000 frames (20s..70s = frames 800..2800).
    let start_k = 800u64;
    let count_k = 2_000u64;
    lights_plain.evaluate(start_k - 1);
    lights_safe.evaluate(start_k - 1);

    let mut plain_times = Vec::with_capacity(count_k as usize);
    for k in start_k..(start_k + count_k) {
        let t = Instant::now();
        let f = lights_plain.evaluate(k);
        std::hint::black_box(f);
        plain_times.push(t.elapsed());
    }
    let mut safe_times = Vec::with_capacity(count_k as usize);
    for k in start_k..(start_k + count_k) {
        let t = Instant::now();
        let f = lights_safe.evaluate(k);
        std::hint::black_box(f);
        safe_times.push(t.elapsed());
    }

    let sp = Stats::of(&plain_times);
    let ss = Stats::of(&safe_times);
    println!(
        "  evaluate_at (plain)        : p50 {:6.1} µs | p95 {:6.1} µs | max {:6.1} µs  (budget 25,000 µs)",
        sp.p50_ms * 1_000.0,
        sp.p95_ms * 1_000.0,
        sp.max_ms * 1_000.0
    );
    println!(
        "  evaluate_at (+safety)      : p50 {:6.1} µs | p95 {:6.1} µs | max {:6.1} µs  (budget 25,000 µs)",
        ss.p50_ms * 1_000.0,
        ss.p95_ms * 1_000.0,
        ss.max_ms * 1_000.0
    );

    // -------------------------------------------------------------------------
    // 2. Every busk operation DURING live real-time show playback
    // -------------------------------------------------------------------------
    println!("\n--- 2. Busk Operations DURING Live Show Playback (NullDevice 48kHz / 256f + Tick thread) ---");
    println!(
        "  {:<13} | {:>15} | {:>15} | {:>15} | {:>15} | {:>6} | {}",
        "Operation", "Ctrl On (ms)", "Take Effect", "Ctrl Off (ms)", "Return Show", "Builds", "Exact"
    );
    println!(
        "  {:-<13}-+-{:-<15}-+-{:-<15}-+-{:-<15}-+-{:-<15}-+-{:-<6}-+-{:-<5}",
        "", "", "", "", "", "", ""
    );

    let effects_dir = tempfile::tempdir().expect("effects tempdir");
    let engine = studio_parts::start(Config {
        output: Output::Null,
        block_frames: 256,
        ..Config::default()
    })
    .expect("start realtime NullDevice engine");
    load_show(&engine, &imported, effects_dir.path(), false);

    let mut reference = build_reference(&imported);
    let desk = phone_desk(&engine);
    let items = BuskItems::pick(&desk);

    // Seek to 30s (lit chorus) and start live playback.
    let seek_to = |secs: i64| {
        engine
            .execute(EngineAction::Transport(TransportAction::SeekNow {
                seconds: secs as f64,
            }))
            .expect("seek");
    };
    seek_to(30);
    engine
        .execute(EngineAction::Transport(TransportAction::Play))
        .expect("play");

    // Wait until the live engine outputs a lit frame matching the reference show.
    let warm_deadline = Instant::now() + TIMEOUT;
    loop {
        if let Some(now_lights) = engine.lights()
            && dmx_energy(&now_lights) > 0
        {
            let pos = engine.transport.state().position_at(engine.transport.now()).0;
            let k = frame_at(pos, RATE, HZ);
            if matches_reference_near(&mut reference, k, &now_lights) {
                break;
            }
        }
        assert!(Instant::now() < warm_deadline, "live show did not produce lit reference frame");
        std::thread::sleep(Duration::from_millis(5));
    }

    let mut all_ok = true;
    for op in BuskOp::ALL {
        let mut ctrl_on_samples = Vec::with_capacity(rounds);
        let mut effect_samples = Vec::with_capacity(rounds);
        let mut ctrl_off_samples = Vec::with_capacity(rounds);
        let mut return_samples = Vec::with_capacity(rounds);
        let mut builds_delta = 0u64;
        let mut op_ok = true;

        for round in 0..rounds {
            // Keep playhead in the busy lit body of the song (30s..90s).
            let pos_sec = engine.transport.state().position_at(engine.transport.now()).0 / i64::from(RATE);
            if !(25..95).contains(&pos_sec) {
                seek_to(30);
                std::thread::sleep(Duration::from_millis(60));
            }
            // Wait until the live output is settled on the reference show before pressing.
            let settle_deadline = Instant::now() + TIMEOUT;
            loop {
                if let Some(l) = engine.lights() {
                    let pos = engine.transport.state().position_at(engine.transport.now()).0;
                    let k = frame_at(pos, RATE, HZ);
                    if dmx_energy(&l) > 0 && matches_reference_near(&mut reference, k, &l) {
                        break;
                    }
                }
                assert!(Instant::now() < settle_deadline, "pre-round settle timed out for {}", op.name());
                std::thread::sleep(POLL_STEP);
            }

            let mut busk = synced_busk();
            let now_ms = 30_000.0 + round as f64 * 1_000.0;
            let builds_before = engine.lighting_builds();

            // --- ENGAGE ---
            let t0 = Instant::now();
            let mut drives = engage(&mut busk, &items, op, now_ms);
            // Stop groove starts at level 1.0 (frozen current frame); apply one
            // decay tick immediately so the freeze is measurably distinct on the
            // very first frame without waiting for the show to change underneath.
            if op == BuskOp::StopGroove {
                drives.extend(busk.tick(now_ms + 200.0));
            }
            apply_drives(&engine, &desk, drives);
            ctrl_on_samples.push(t0.elapsed());

            // Wait until DMX output visibly differs from the untouched show.
            let effect_deadline = t0 + TIMEOUT;
            loop {
                if let Some(l) = engine.lights() {
                    let pos = engine.transport.state().position_at(engine.transport.now()).0;
                    let k = frame_at(pos, RATE, HZ);
                    if !matches_reference_near(&mut reference, k, &l) {
                        effect_samples.push(t0.elapsed());
                        break;
                    }
                }
                if Instant::now() >= effect_deadline {
                    eprintln!("  [FAIL] {} round {round}: timed out waiting to take effect", op.name());
                    op_ok = false;
                    effect_samples.push(TIMEOUT);
                    break;
                }
                std::thread::sleep(POLL_STEP);
            }

            // Hold briefly (1-2 DMX frames) so the effect is cleanly active.
            std::thread::sleep(Duration::from_millis(40));

            // For Stop, also drive its settle tick (hit off + Freeze(STOP_LOW))
            // before releasing so both phases are exercised.
            if op == BuskOp::Stop {
                let tick_drives = busk.tick(now_ms + 700.0);
                apply_drives(&engine, &desk, tick_drives);
                std::thread::sleep(Duration::from_millis(30));
            }

            // --- RELEASE ---
            let t1 = Instant::now();
            let end_drives = release(&mut busk, op, now_ms + 800.0);
            apply_drives(&engine, &desk, end_drives);
            ctrl_off_samples.push(t1.elapsed());

            // Wait until DMX output matches the exact untouched show at current playhead.
            let return_deadline = t1 + TIMEOUT;
            loop {
                if let Some(l) = engine.lights() {
                    let pos = engine.transport.state().position_at(engine.transport.now()).0;
                    let k = frame_at(pos, RATE, HZ);
                    if matches_reference_near(&mut reference, k, &l) {
                        return_samples.push(t1.elapsed());
                        break;
                    }
                }
                if Instant::now() >= return_deadline {
                    eprintln!("  [FAIL] {} round {round}: DMX did NOT return to exact show output!", op.name());
                    op_ok = false;
                    return_samples.push(TIMEOUT);
                    break;
                }
                std::thread::sleep(POLL_STEP);
            }

            builds_delta += engine.lighting_builds().saturating_sub(builds_before);
        }

        all_ok &= op_ok;
        let co = Stats::of(&ctrl_on_samples);
        let ef = Stats::of(&effect_samples);
        let cf = Stats::of(&ctrl_off_samples);
        let rt = Stats::of(&return_samples);
        println!(
            "  {:<13} | {:5.2}/{:5.2}/{:5.2} | {:5.2}/{:5.2}/{:5.2} | {:5.2}/{:5.2}/{:5.2} | {:5.2}/{:5.2}/{:5.2} | {:>6} | {}",
            op.name(),
            co.p50_ms,
            co.p95_ms,
            co.max_ms,
            ef.p50_ms,
            ef.p95_ms,
            ef.max_ms,
            cf.p50_ms,
            cf.p95_ms,
            cf.max_ms,
            rt.p50_ms,
            rt.p95_ms,
            rt.max_ms,
            builds_delta,
            if op_ok { "PASS" } else { "FAIL" }
        );
    }

    println!("\n(Columns show p50/p95/max in ms; Builds = total full show rebuilds across {rounds} rounds)");
    assert!(all_ok, "one or more busk operations failed exact DMX return check!");
}
