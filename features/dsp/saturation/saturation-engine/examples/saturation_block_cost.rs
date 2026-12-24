//! What a block costs, as the engine calls it: the default and a busy
//! setting, nobody reading its meters.
//! `cargo run --release -p saturation-engine --example saturation_block_cost`

use std::{hint::black_box, time::Instant};

use audio::Audio;
use parameters::{Normalized, ParameterId};
use processor::{Format, Rig};
use saturation_engine::Saturation;
use time::{Block, SampleRate};

const RATE: SampleRate = SampleRate::constant(48_000);
const FRAMES: u32 = 256;

fn main() {
    for (name, set) in [("default", &[][..]), ("busy", BUSY)] {
        let (controller, mut processor) = Saturation::new(RATE, FRAMES);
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
        let mut costs = [0.0; 61];
        for cost in &mut costs {
            let started = Instant::now();
            for _ in 0..64 {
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
            *cost = started.elapsed().as_secs_f64() * 1e6 / 64.0;
        }
        costs.sort_by(f64::total_cmp);
        // The quickest batches: what it costs with the computer to itself.
        println!(
            "{name}: {:.2} us a block of {FRAMES} (fastest), {:.2} (lower quarter)",
            costs[0], costs[15]
        );
    }
}

/// Four bands, driven.
const BUSY: &[(&str, f64)] = &[
    ("mb_enabled", 1.0),
    ("mb_band_count", 0.6),
    ("mb_drive_1", 0.5),
    ("mb_drive_2", 0.5),
    ("mb_drive_3", 0.5),
    ("mb_drive_4", 0.5),
    ("mb_dynamics_2", 0.7),
];
