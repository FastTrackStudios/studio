//! delay-dsp's reference renders of the stereo chain (moved with it from
//! old Studio, `tests/golden`, the `chain_*` vectors: the ones made through
//! `process`) played through the engine's processor: each chain set up as
//! the reference test sets it up, driven by the same program in blocks of
//! 512 through `process`. The engine hands the chain `f32` and takes `f32`
//! back, so its output is the reference rounded to `f32`: within the
//! golden's tolerance (1e-6 of peak), never bit-exact. (The `engine_*`,
//! `modulated_*` and `tick_at_*` vectors drive one `DelayEngine` sample by
//! sample, below anything the processor calls.)

use audio::Audio;
use delay_dsp::chain::{DelayChain, StereoMode};
use delay_engine::Delay;
use dsp_core::audio::{AudioConfig, Processor as _};
use dsp_core::golden::{Golden, signal};
use processor::{Format, Rig};
use time::{Block, SampleRate};

const BLOCK: u32 = 512;
const LEN: usize = 24_000;
const GENERATOR_RATE: f32 = 48_000.0;

/// delay-dsp's `tests/golden.rs` `program`, as is.
fn program(len: usize) -> Vec<f64> {
    let hits = signal::widen(&signal::transients(len, GENERATOR_RATE));
    let tone = signal::widen(&signal::sine(len, 220.0, GENERATOR_RATE));
    hits.into_iter().zip(tone).map(|(hit, t)| hit.mul_add(0.8, t * 0.1)).collect()
}

/// delay-dsp's `chain_variants`, as is.
type Variant = (&'static str, Box<dyn Fn(&mut DelayChain)>);

fn variants() -> Vec<Variant> {
    vec![
        ("plain", Box::new(|_: &mut DelayChain| {})),
        (
            "pingpong",
            Box::new(|c: &mut DelayChain| {
                c.stereo_mode = StereoMode::PingPong;
                c.pingpong_feedback = 0.8;
            }),
        ),
        ("mono", Box::new(|c: &mut DelayChain| c.stereo_mode = StereoMode::Mono)),
        ("frozen", Box::new(|c: &mut DelayChain| c.freeze = true)),
        ("lr_offset", Box::new(|c: &mut DelayChain| c.lr_offset_ms = 12.0)),
        (
            "diffused",
            Box::new(|c: &mut DelayChain| {
                c.diffusion_enabled = true;
                c.diffusion_size = 0.7;
                c.diffusion_smear = 0.6;
            }),
        ),
        (
            "ducked",
            Box::new(|c: &mut DelayChain| {
                c.ducking_enabled = true;
                c.ducker.amount = 0.8;
                c.ducker.threshold = 0.05;
            }),
        ),
        ("wide", Box::new(|c: &mut DelayChain| c.width = 2.0)),
    ]
}

/// delay-dsp's `the_stereo_chain_holds_its_reference` set-up, as is.
fn chain(setup: &dyn Fn(&mut DelayChain)) -> DelayChain {
    let mut chain = DelayChain::new();
    chain.delay_l.time_ms = 150.0;
    chain.delay_r.time_ms = 190.0;
    chain.delay_l.feedback = 0.45;
    chain.delay_r.feedback = 0.45;
    chain.mix = 0.6;
    setup(&mut chain);
    chain.reset();
    chain.update(AudioConfig {
        sample_rate: 48_000.0,
        max_buffer_size: BLOCK as usize,
    });
    chain
}

/// The program on the left, noise on the right, through the engine's
/// processor; interleaved, as the reference is.
fn through_the_engine(chain: DelayChain) -> Vec<f64> {
    let (_, mut delay) = Delay::with_chain(chain, SampleRate::constant(48_000), BLOCK);
    let format = Format {
        max_frames: BLOCK,
        channels: 2,
        events: 8,
    };
    let mut rig = Rig::new(&delay, &format);
    let left = program(LEN);
    let right = signal::widen(&signal::noise(LEN, 0x00D1_5EA5));
    let mut out = Vec::with_capacity(LEN * 2);
    let mut block = Block::new(0, BLOCK, SampleRate::constant(48_000));
    let mut at = 0;
    while at < LEN {
        let frames = (BLOCK as usize).min(LEN - at) as u32;
        block = Block::new(block.start, frames, block.rate);
        rig.clear_inputs(frames);
        let sound = rig.input::<Audio>(0).unwrap();
        for k in 0..frames as usize {
            sound.channel_mut(0)[k] = left[at + k] as f32;
            sound.channel_mut(1)[k] = right[at + k] as f32;
        }
        rig.run(&mut delay, &block);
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
fn the_reference_chain_renders_hold_through_the_engine() {
    let golden = Golden::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../delay-dsp"));
    for (name, setup) in variants() {
        let out = through_the_engine(chain(&*setup));
        if let Err(mismatch) = golden.check(&format!("chain_{name}"), &out) {
            panic!("chain_{name}: {mismatch}");
        }
    }
}
