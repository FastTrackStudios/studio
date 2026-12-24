//! What each machine costs, everything at its default but the profile: the
//! nanoseconds one stereo frame takes, the least of many short runs.
//!
//! `cargo run --release -p delay-engine --example delay_costs [parameter=value …]`
//! sets parameters (plain values) on every machine first.

use std::time::Instant;

use audio::Audio;
use delay_engine::{Delay, Values};
use processor::{Format, Rig};
use time::{Block, SampleRate};

const FRAMES: u32 = 512;
const RATE: SampleRate = SampleRate::constant(48_000);
/// A run short enough to be played without the machine turning to something
/// else, so the least of many is the cost, on a busy machine too.
const BLOCKS: usize = 30;
const RUNS: usize = 100;

fn main() {
    let mut values = Values::default();
    for pair in std::env::args().skip(1) {
        let (id, value) = pair.split_once('=').expect("parameter=value");
        values.0[delay::position(id).expect("a delay parameter")] = value.parse().expect("a number");
    }
    let format = Format {
        max_frames: FRAMES,
        channels: 2,
        events: 8,
    };
    for (at, profile) in delay::profiles::PROFILES.iter().enumerate() {
        values.0[0] = at as f64;
        let (_controller, mut delay) = Delay::with_values(values, RATE, FRAMES);
        let mut rig = Rig::new(&delay, &format);
        let mut block = Block::new(0, FRAMES, RATE);
        let mut seed = 1_u32;
        let mut best = f64::MAX;
        for _ in 0..RUNS {
            let start = Instant::now();
            for _ in 0..BLOCKS {
                rig.clear_inputs(FRAMES);
                for channel in 0..2 {
                    for x in rig.input::<Audio>(0).expect("a sound in").channel_mut(channel).iter_mut() {
                        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                        *x = (seed >> 16) as f32 / 65_536.0 * 0.4 - 0.2;
                    }
                }
                rig.run(&mut delay, &block);
                block = block.next();
            }
            best = best.min(start.elapsed().as_secs_f64() * 1e9 / (BLOCKS * FRAMES as usize) as f64);
        }
        println!(
            "{:<14} {best:>7.1} ns/frame  {:>5.2} % of a core at 48 kHz",
            profile.id,
            best * 48_000.0 / 1e7
        );
    }
}
