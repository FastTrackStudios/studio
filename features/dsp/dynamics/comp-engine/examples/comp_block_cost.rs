//! What a block costs, as the engine calls it, nobody reading its meters:
//! the default, a busy setting, and each other way it can play.
//! `cargo run --release -p comp-engine --example comp_block_cost`

use std::{hint::black_box, time::Instant};

use audio::Audio;
use comp_engine::Comp;
use parameters::{Normalized, ParameterId};
use processor::{Format, Rig};
use time::{Block, SampleRate};

const RATE: SampleRate = SampleRate::constant(48_000);
const FRAMES: u32 = 256;

fn main() {
    let style = |at: usize| at as f64 / (comp::STYLE_LABELS.len() - 1) as f64;
    let measured = comp::profiles::profile_index(comp::profiles::LA2A).expect("the LA-2A") as f64;
    let measured = measured / (comp::profiles::PROFILES.len() - 1) as f64;
    for (name, set) in [
        ("default", &[][..]),
        ("busy", BUSY),
        ("opto", &[("style", style(2))]),
        ("three-band style", &[("style", style(11))]),
        ("measured", &[("profile", measured)]),
        ("oversampled 4x", &[("oversample", 2.0 / 3.0)]),
        ("four bands, minimum phase", &[("bands", 0.6), ("phase", 0.0)]),
        ("four bands, dynamic phase", &[("bands", 0.6), ("phase", 0.5)]),
        ("four bands, linear phase", &[("bands", 0.6), ("phase", 1.0)]),
    ] {
        let (controller, mut processor) = Comp::new(RATE, FRAMES);
        for (id, value) in set {
            controller
                .set(&ParameterId::name(*id), Normalized::new(*value))
                .expect("a parameter");
        }
        let format = Format {
            max_frames: FRAMES,
            channels: 2,
            events: 8,
        };
        let mut rig = Rig::new(&processor, &format);
        let mut block = Block::new(0, FRAMES, RATE);
        let mut costs = [0.0; 121];
        for cost in &mut costs {
            let started = Instant::now();
            for _ in 0..16 {
                rig.clear_inputs(FRAMES);
                for channel in 0..2 {
                    for (i, sample) in rig.input::<Audio>(0).expect("in").channel_mut(channel).iter_mut().enumerate() {
                        *sample = ((block.start as usize + i) as f32 * 0.13).sin() * if i < 60 { 0.6 } else { 0.1 };
                    }
                }
                rig.run(&mut processor, &block);
                black_box(rig.output::<Audio>(0).expect("out").channel(0)[0]);
                block = block.next();
            }
            *cost = started.elapsed().as_secs_f64() * 1e6 / 16.0;
        }
        costs.sort_by(f64::total_cmp);
        // The quickest batches: what it costs with the computer to itself.
        println!(
            "{name}: {:.2} us a block of {FRAMES} (fastest), {:.2} (lower quarter)",
            costs[0], costs[30]
        );
    }
}

/// Side-chain EQ, drive and a lookahead on.
const BUSY: &[(&str, f64)] = &[
    ("threshold", 0.4),
    ("ratio", 0.6),
    ("scgain_1", 0.7),
    ("scgain_2", 0.3),
    ("schp", 0.5),
    ("drive", 0.4),
    ("lookahead", 0.2),
];
