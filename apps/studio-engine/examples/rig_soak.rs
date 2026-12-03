//! The rig on a real sound card for a while: every patch of the worship
//! bass profile built, a switch every few seconds through all of them, the
//! device's missed blocks, round trip and dropped input read each period.
//!
//! cargo run --profile release-fast -p studio-engine --example rig_soak -- \
//!     --device "Audio Bridge 2-A" --block 128 --seconds 1200 --every 5

use std::time::{Duration, Instant};

use studio_engine::{Config, Output};
use transport::{Transport as _, TransportAction};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let value = |flag: &str| args.iter().position(|a| a == flag).and_then(|at| args.get(at + 1)).cloned();
    let device = value("--device").unwrap_or_default();
    let block: u32 = value("--block").and_then(|v| v.parse().ok()).unwrap_or(128);
    let seconds: u64 = value("--seconds").and_then(|v| v.parse().ok()).unwrap_or(60);
    let every: u64 = value("--every").and_then(|v| v.parse().ok()).unwrap_or(5);
    let input: u16 = value("--input").and_then(|v| v.parse().ok()).unwrap_or(1);
    let choice: &'static sound_card::Choice = Box::leak(Box::new(sound_card::Choice {
        output: device.clone(),
        input: String::new(),
        input_from: input.saturating_sub(1),
        output_at: 0,
    }));
    let engine = studio_engine::start(Config {
        output: Output::SoundCard,
        block_frames: block,
        inputs: 2,
        sound_card: Some(choice),
        ..Config::default()
    })
    .expect("the sound card opens");
    engine.transport.execute(TransportAction::SetMetronome { on: false }).expect("the metronome off");
    let folder = std::env::temp_dir().join(format!("rig-soak-{}", std::process::id()));
    engine.new_session(&folder).expect("a session");
    let profile = signal_performance::worship_bass();
    let patches = studio_engine::rig::Patches {
        patches: profile
            .stacks
            .iter()
            .flat_map(|stack| stack.patches.iter().map(move |patch| (format!("{}/{}", stack.id.0, patch.id.0), patch.chain.clone())))
            .collect(),
        playing: String::new(),
    };
    let control = engine.start_rig(&patches, 0).expect("the rig builds");
    let ids = control.patches();
    let start = Instant::now();
    let first = engine.device_status();
    let rate = 48_000.0;
    println!(
        "device {:?} (asked {device:?}), block {block}; patches {ids:?}",
        engine.device_name()
    );
    let mut switched = 0usize;
    while start.elapsed() < Duration::from_secs(seconds) {
        std::thread::sleep(Duration::from_secs(every));
        switched += 1;
        control.play(&ids[switched % ids.len()]);
        let status = engine.device_status();
        let round = f64::from(status.latency.input_frames + status.latency.output_frames) / rate * 1000.0;
        println!(
            "{:>5.0} s: missed {} (since start {}), round trip {:.1} ms (in {} + out {} frames), input dropped {}, rig blocks {}, peak {:.3}, playing {}",
            start.elapsed().as_secs_f64(),
            status.xruns,
            status.xruns - first.xruns,
            round,
            status.latency.input_frames,
            status.latency.output_frames,
            status.input_dropped,
            control.blocks(),
            control.take_peak(),
            control.playing()
        );
    }
    let _ = std::fs::remove_dir_all(&folder);
}
