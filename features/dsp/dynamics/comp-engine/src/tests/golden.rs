//! dynamics-dsp's reference render of the whole chain (moved with it from
//! old Studio, `tests/golden/chain_stereo_lookahead.golden`) played through
//! the engine's processor: the same chain, set up as the reference test
//! sets it up, driven by the same stereo program in blocks of 512 through
//! `process`. The engine hands the chain `f32` and takes `f32` back, so its
//! output is the reference rounded to `f32`: within the golden's tolerance
//! (1e-6 of peak), never bit-exact.

use crate::{Comp, Stage};
use audio::Audio;
use dsp_core::golden::{Golden, signal};
use dynamics_dsp::comp::chain::CompChain;
use processor::{Format, Rig};
use time::{Block, SampleRate};

const BLOCK: u32 = 512;
const LEN: usize = 8192;

/// dynamics-dsp's `tests/golden.rs` `program`, as is.
fn program(len: usize) -> Vec<f64> {
    let hits = signal::transients(len, 48_000.0);
    let bed = signal::sine(len, 110.0, 48_000.0);
    signal::widen(&hits)
        .into_iter()
        .zip(signal::widen(&bed))
        .map(|(hit, tone)| hit.mul_add(0.9, tone * 0.15))
        .collect()
}

#[test]
fn the_full_chains_reference_holds_through_the_engine() {
    let golden = Golden::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../dynamics-dsp"));
    // dynamics-dsp's `the_full_chain_holds_its_reference_in_stereo`, as is.
    let bed = program(LEN);
    let other = signal::widen(&signal::noise(LEN, 0x00C0_FFEE));
    let mut chain = CompChain::new();
    let mut cfg = chain.pro_c_config();
    if let dynamics_dsp::comp::Model::ProC(ref mut c) = cfg.model {
        c.threshold_db = -15.0;
        c.ratio = 4.0;
    }
    chain.apply_pro_c(cfg);
    chain.set_sidechain_freq(120.0);
    chain.set_lookahead(2.0);

    let rate = SampleRate::constant(48_000);
    let (_, mut comp) = Comp::with_stage(Stage::with_chain(chain, rate));
    let format = Format {
        max_frames: BLOCK,
        channels: 2,
        events: 8,
    };
    let mut rig = Rig::new(&comp, &format);
    let mut out = Vec::with_capacity(LEN * 2);
    let mut block = Block::new(0, BLOCK, rate);
    let mut at = 0;
    while at < LEN {
        let frames = (BLOCK as usize).min(LEN - at) as u32;
        block = Block::new(block.start, frames, block.rate);
        rig.clear_inputs(frames);
        let sound = rig.input::<Audio>(0).unwrap();
        for k in 0..frames as usize {
            sound.channel_mut(0)[k] = bed[at + k] as f32;
            sound.channel_mut(1)[k] = other[at + k] as f32;
        }
        rig.run(&mut comp, &block);
        let played = rig.output::<Audio>(0).unwrap();
        for k in 0..frames as usize {
            out.push(f64::from(played.channel(0)[k]));
            out.push(f64::from(played.channel(1)[k]));
        }
        at += frames as usize;
        block = Block::new(block.end(), BLOCK, block.rate);
    }
    if let Err(mismatch) = golden.check("chain_stereo_lookahead", &out) {
        panic!("chain_stereo_lookahead: {mismatch}");
    }
}
