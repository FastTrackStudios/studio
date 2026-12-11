//! saturation-dsp's reference renders of the preamp (moved with it from old
//! Studio, `tests/golden`, `preamp_<shaper>`) played through the engine's
//! processor: the same preamp, set up as the reference test sets it up,
//! driven by the same stereo signal in blocks of 512 through `process`.
//! The engine's flat emphasis is a wire and its mix at 1 is the preamp's
//! own, so these hold to the bit; the engine plays them as late as it
//! declares (a preamp: not at all), so the first that many frames out are
//! its silence.
//!
//! The other goldens there pin stages the engine never plays alone: the
//! memoryless `Saturator` (not on the engine: the profiles run the
//! preamp), and the quantiser and the emphasis pair, which the engine only
//! ever runs around a preamp.

use audio::Audio;
use dsp_core::golden::{Golden, signal};
use processor::{Format, Rig};
use saturation::SideShaper;
use saturation_dsp::preamp::Makeup;
use saturation_engine::{Saturation, Stage};
use time::{Block, SampleRate};

const RATE: SampleRate = SampleRate::constant(48_000);
const BLOCK: u32 = 512;
const LEN: usize = 4096;

const SHAPERS: [(&str, SideShaper); 6] = [
    ("clean", SideShaper::Clean),
    ("opamp", SideShaper::OpAmp),
    ("tube", SideShaper::Tube),
    ("transformer", SideShaper::Transformer),
    ("diode", SideShaper::Diode),
    ("hard", SideShaper::Hard),
];

/// saturation-dsp's `tests/golden.rs` preamp, as is, in a stage.
fn stage(shaper: SideShaper) -> Stage {
    let mut stage = Stage::new(RATE);
    for pre in &mut stage.pre {
        pre.drive = 4.0;
        pre.positive = shaper;
        pre.negative = SideShaper::Tube;
        pre.q_point = 0.15;
        pre.sag = 0.5;
        pre.mix = 1.0;
        pre.makeup = Makeup::InverseDrive;
        pre.set_tilt_db(6.0);
        pre.refresh_makeup();
    }
    stage
}

/// The reference's signal (a sweep left, noise right) through the engine's
/// processor, interleaved as the reference is, its latency taken off.
fn through_the_engine(stage: Stage) -> Vec<f32> {
    let (_, mut saturation) = Saturation::with_stage(stage, BLOCK);
    let latency = processor::Processor::latency(&saturation) as usize;
    let format = Format {
        max_frames: BLOCK,
        channels: 2,
        events: 8,
    };
    let mut rig = Rig::new(&saturation, &format);
    let left = signal::log_sweep(LEN, 30.0, 12_000.0, 48_000.0);
    let right = signal::noise(LEN, 0xBEEF);
    let total = LEN + latency;
    let mut out = Vec::with_capacity(total * 2);
    let mut block = Block::new(0, BLOCK, RATE);
    let mut at = 0;
    while at < total {
        let frames = (BLOCK as usize).min(total - at) as u32;
        block = Block::new(block.start, frames, block.rate);
        rig.clear_inputs(frames);
        let sound = rig.input::<Audio>(0).unwrap();
        for k in 0..frames as usize {
            sound.channel_mut(0)[k] = left.get(at + k).copied().unwrap_or(0.0);
            sound.channel_mut(1)[k] = right.get(at + k).copied().unwrap_or(0.0);
        }
        rig.run(&mut saturation, &block);
        let played = rig.output::<Audio>(0).unwrap();
        for k in 0..frames as usize {
            out.push(played.channel(0)[k]);
            out.push(played.channel(1)[k]);
        }
        at += frames as usize;
        block = Block::new(block.end(), BLOCK, block.rate);
    }
    assert!(out[..latency * 2].iter().all(|s| *s == 0.0), "nothing before its latency");
    out.split_off(latency * 2)
}

#[test]
fn the_preamps_reference_renders_hold_through_the_engine() {
    let golden = Golden::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../saturation-dsp"));
    for (name, shaper) in SHAPERS {
        let out = through_the_engine(stage(shaper));
        if let Err(mismatch) = golden.check(&format!("preamp_{name}"), &out) {
            panic!("preamp_{name}: {mismatch}");
        }
    }
}
