//! What a drag costs the thread that draws the reverb's panel.
//!
//! `cargo run --release -p reverb-engine --example tail_cost`
//!
//! Twenty steps of a control, 15 a second as a panel is drawn, the panel's
//! feeds read after each: the mean and the worst read, and what working the
//! tail out itself takes ([`ReverbController::tail`], which waits for it).
//!
//! [`ReverbController::tail`]: reverb_engine::ReverbController::tail

use std::time::{Duration, Instant};

use parameters::ParameterId;
use processor::{Format, Rig};
use reverb::{id, profiles::PROFILES};
use reverb_engine::{Reverb, Values};
use time::{Block, SampleRate};

const STEPS: u32 = 20;
const FORMAT: Format = Format {
    max_frames: 512,
    channels: 2,
    events: 8,
};

fn main() {
    let rate = SampleRate::constant(48_000);
    let at = |name: &str| reverb::position(name).expect("a reverb parameter");
    println!(
        "{:<24} {:<6} {:>12} {:>12} {:>12}",
        "profile", "drag", "feeds mean", "feeds worst", "tail"
    );
    for algorithm in ["Hall", "Room", "Swell", "Random", "Convolution"] {
        let Some((n, profile)) = PROFILES.iter().enumerate().find(|(_, p)| format!("{:?}", p.algorithm) == algorithm) else {
            println!("no profile plays {algorithm}");
            continue;
        };
        for control in [id::MIX, id::DECAY] {
            let mut values = Values::default();
            values.0[at(id::PROFILE)] = n as f64;
            let (controller, mut reverb) = Reverb::with_values(values, rate, 512);
            let mut rig = Rig::new(&reverb, &FORMAT);
            let mut block = Block::new(0, FORMAT.max_frames, rate);
            let _ = controller.tail();
            let parameter = &reverb::parameters()[at(control)];
            let mut step = |k: u32| {
                // A block played, for a new chain to have somewhere to go.
                rig.clear_inputs(FORMAT.max_frames);
                rig.run(&mut reverb, &block);
                block = block.next();
                controller.collect();
                let plain = parameter.min + (parameter.max - parameter.min) * (0.3 + 0.02 * f64::from(k));
                controller
                    .set(&ParameterId::name(control), parameter.normalize(plain))
                    .expect("a reverb parameter");
            };
            let (mut total, mut worst) = (Duration::ZERO, Duration::ZERO);
            for k in 0..STEPS {
                step(k);
                let start = Instant::now();
                std::hint::black_box(controller.feeds(1.0 / 15.0));
                let took = start.elapsed();
                total += took;
                worst = worst.max(took);
                std::thread::sleep(Duration::from_millis(66));
            }
            step(STEPS);
            let start = Instant::now();
            std::hint::black_box(controller.tail());
            let tail = start.elapsed();
            let ms = |time: Duration| format!("{:.3} ms", time.as_secs_f64() * 1e3);
            println!(
                "{:<24} {control:<6} {:>12} {:>12} {:>12}",
                profile.id,
                ms(total / STEPS),
                ms(worst),
                ms(tail)
            );
        }
    }
}
