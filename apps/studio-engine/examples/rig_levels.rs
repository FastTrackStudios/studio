//! Each scene of the worship bass profile heard offline: a riff (made up,
//! `view_fixtures::live`, an octave down for a bass) through every scene,
//! its peak and RMS level, and each switch's largest step against the
//! scene's own (a click stands out above the music's).
//!
//! cargo run --profile release-fast -p studio-engine --example rig_levels

use studio_engine::{Config, Output};
use transport::{Transport as _, TransportAction};

const RATE: u32 = 48_000;

fn db(x: f32) -> f64 {
    20.0 * f64::from(x.max(1e-9)).log10()
}

fn main() {
    let engine = studio_engine::start(Config {
        output: Output::Offline,
        block_frames: 128,
        ..Config::default()
    })
    .expect("offline");
    engine.transport.execute(TransportAction::SetMetronome { on: false }).expect("metronome off");
    // The guitar riff an octave down (every other sample twice: half the
    // pitch), looped by the offline inputs.
    // `--sine`: a steady 55 Hz (a bass A) instead, where a click stands far
    // above the music's own steps.
    let riff: Vec<Vec<f32>> = if std::env::args().any(|a| a == "--sine") {
        let sine: Vec<f32> = (0..RATE * 4).map(|n| 0.3 * (std::f32::consts::TAU * 55.0 * n as f32 / RATE as f32).sin()).collect();
        vec![sine.clone(), sine]
    } else {
        view_fixtures::live::guitar(RATE).into_iter().map(|channel| channel.iter().flat_map(|s| [*s, *s]).collect()).collect()
    };
    engine.play_at_inputs(riff).expect("offline inputs");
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
    let left = |samples: &[f32]| samples.iter().step_by(2).copied().collect::<Vec<f32>>();
    let mut out = Vec::new();
    engine.render_into(u64::from(RATE), &mut out).expect("render");
    let dry = left(&out);
    println!("input (through Clean): peak {:.1} dBFS", db(dry.iter().fold(0.0f32, |m, s| m.max(s.abs()))));
    for id in control.patches() {
        control.play(&id);
        let mut heard = Vec::new();
        engine.render_into(u64::from(RATE) * 2, &mut heard).expect("render");
        let heard = left(&heard);
        // The switch: its first 20 ms; the scene: the rest.
        let cut = (RATE / 50) as usize;
        let step = |s: &[f32]| s.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
        let scene = &heard[cut..];
        let peak = scene.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        let rms = (scene.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / scene.len() as f64).sqrt() as f32;
        println!(
            "{id:<14} peak {:>6.1} dBFS, rms {:>6.1} dBFS; largest step at the switch {:.4}, in the scene {:.4}",
            db(peak),
            db(rms),
            step(&heard[..cut]),
            step(scene)
        );
    }
}
