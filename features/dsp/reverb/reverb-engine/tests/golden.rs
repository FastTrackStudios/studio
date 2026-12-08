//! reverb-dsp's reference renders (moved with it from old Studio, `tests/golden`)
//! played through the engine's processor: the same chain, set up as the
//! reference test sets it up, driven by the same impulse in blocks of 512
//! through `process`. The engine hands the chain `f32` and takes `f32`
//! back, so its output is the reference rounded to `f32`: within the
//! golden's tolerance (1e-6 of peak), never bit-exact.

use audio::Audio;
use dsp_core::audio::{AudioConfig, Processor as _};
use dsp_core::golden::{Golden, signal};
use processor::{Format, Rig};
use reverb::AlgorithmType;
use reverb_dsp::ReverbChain;
use reverb_engine::Reverb;
use time::{Block, SampleRate};

const BLOCK: u32 = 512;
const LEN: usize = 24_000;

/// reverb-dsp's `tests/golden.rs` `chain`, as is.
fn chain(algorithm: AlgorithmType, decay: f64) -> ReverbChain {
    let mut c = ReverbChain::new();
    c.set_algorithm(algorithm);
    c.params.decay = decay;
    c.params.size = 0.6;
    c.params.diffusion = 0.7;
    c.params.damping = 0.4;
    c.params.modulation = 0.3;
    c.mix = 1.0;
    c.predelay_ms = 12.0;
    c.reset();
    c.update(AudioConfig {
        sample_rate: 48_000.0,
        max_buffer_size: BLOCK as usize,
    });
    c
}

/// An impulse on the left at frame 0 and on the right at frame 1, through
/// the engine's processor; interleaved, as the reference is.
fn through_the_engine(chain: ReverbChain) -> Vec<f64> {
    let (_, mut reverb) = Reverb::with_chain(chain, SampleRate::constant(48_000), BLOCK);
    let format = Format {
        max_frames: BLOCK,
        channels: 2,
        events: 8,
    };
    let mut rig = Rig::new(&reverb, &format);
    let left = signal::impulse(LEN);
    let mut out = Vec::with_capacity(LEN * 2);
    let mut block = Block::new(0, BLOCK, SampleRate::constant(48_000));
    let mut at = 0;
    while at < LEN {
        let frames = (BLOCK as usize).min(LEN - at) as u32;
        block = Block::new(block.start, frames, block.rate);
        rig.clear_inputs(frames);
        let sound = rig.input::<Audio>(0).unwrap();
        for k in 0..frames as usize {
            sound.channel_mut(0)[k] = left[at + k];
            sound.channel_mut(1)[k] = if at + k == 1 { 1.0 } else { 0.0 };
        }
        rig.run(&mut reverb, &block);
        let played = rig.output::<Audio>(0).unwrap();
        for k in 0..frames as usize {
            out.push(f64::from(played.channel(0)[k]));
            out.push(f64::from(played.channel(1)[k]));
        }
        at += frames as usize;
        block = Block::new(block.end(), BLOCK, block.rate);
    }
    out
}

#[test]
fn the_reference_impulse_responses_hold_through_the_engine() {
    let golden = Golden::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../reverb-dsp"));
    for (name, algorithm) in [
        ("room", AlgorithmType::Room),
        ("hall", AlgorithmType::Hall),
        ("plate", AlgorithmType::Plate),
        ("spring", AlgorithmType::Spring),
    ] {
        for (tag, decay) in [("short", 0.2_f64), ("long", 0.85)] {
            let out = through_the_engine(chain(algorithm, decay));
            if let Err(mismatch) = golden.check(&format!("ir_{name}_{tag}"), &out) {
                panic!("ir_{name}_{tag}: {mismatch}");
            }
        }
    }
}
