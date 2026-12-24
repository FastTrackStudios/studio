//! What a chain's newer fields do to the sound: a block's `wet` mixes its
//! input under it; a bypassed module, a bypassed chain and an unloaded
//! block each pass the input through untouched.

extern crate std;
#[allow(unused_imports)]
use std::{
    borrow::ToOwned,
    boxed::Box,
    eprintln, format, println,
    string::{String, ToString},
    thread_local, vec,
    vec::Vec,
};

use signal::{Block, Chain, Module};

// The program's one global allocator, `offline.rs`'s, counts for `architect::rt`.
use crate::graph::{self, BuildOptions};
use crate::host::NoHost;
use crate::{BlockFactory, BuiltinFactory};

const MAX: usize = 64;

/// A chain of one +6 dB gain block, shaped by `edit`.
fn chain(edit: impl FnOnce(&mut Chain)) -> Chain {
    let mut chain = Chain::serial("Test", vec![Block::signal("up", "gain").param("gain", 6.0)]);
    edit(&mut chain);
    chain
}

/// What a constant 0.5 comes out as, settled.
fn out(chain: &Chain) -> f32 {
    let factories: [&dyn BlockFactory; 1] = [&BuiltinFactory];
    let (g, report) = graph::build(
        chain,
        &BuildOptions {
            sample_rate: 48_000.0,
            max_block: MAX,
            port: None,
            factories: &factories,
            host: &NoHost,
        },
    );
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    let (_controller, mut port) = crate::processor_pair();
    let _ = port.install(g);
    let (mut l, mut r) = (vec![0.0_f32; MAX], vec![0.0_f32; MAX]);
    for piece in 0..200 {
        l.fill(0.5);
        r.fill(0.5);
        port.set_position(piece * MAX as u64);
        port.process(&mut [&mut l, &mut r], 2, MAX, &[], &[]);
    }
    l[MAX - 1]
}

#[test]
fn wet_mixes_the_input_under_the_block() {
    let full = out(&chain(|_| {}));
    assert!((full - 0.5 * 10f32.powf(6.0 / 20.0)).abs() < 1e-3, "{full}");
    let half = out(&chain(|c| c.lanes[0].blocks[0].wet = 0.5));
    assert!((half - (0.5 * full + 0.25)).abs() < 1e-4, "{half}");
    assert!((out(&chain(|c| c.lanes[0].blocks[0].wet = 0.0)) - 0.5).abs() < 1e-6);
}

#[test]
fn an_off_module_chain_or_unloaded_block_passes_the_input_through() {
    let module_off = chain(|c| {
        c.lanes[0].modules.push(Module {
            id: "m".into(),
            name: "M".into(),
            bypass: true,
        });
        c.lanes[0].blocks[0].module = Some("m".into());
    });
    let chain_off = chain(|c| c.bypass = true);
    let unloaded = chain(|c| c.lanes[0].blocks[0].unloaded = true);
    for (what, chain) in [("module", module_off), ("chain", chain_off), ("unloaded", unloaded)] {
        assert!((out(&chain) - 0.5).abs() < 1e-6, "{what}");
    }
}

/// A half-wet block mixes its dry copy under it from buffers made when the
/// chain was built: playing allocates nothing, at every block length.
#[test]
fn a_wet_mix_allocates_nothing_while_it_plays() {
    let wet = chain(|c| c.lanes[0].blocks[0].wet = 0.5);
    let factories: [&dyn BlockFactory; 1] = [&BuiltinFactory];
    let (g, report) = graph::build(
        &wet,
        &BuildOptions {
            sample_rate: 48_000.0,
            max_block: MAX,
            port: None,
            factories: &factories,
            host: &NoHost,
        },
    );
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    let (_controller, mut port) = crate::processor_pair();
    let _ = port.install(g);
    let (mut l, mut r) = (vec![0.0_f32; MAX], vec![0.0_f32; MAX]);
    let mut played = 0.0_f32;
    architect::rt::assert_no_alloc(|| {
        for piece in 0..2_000_u64 {
            let frames = 1 + (piece as usize * 7) % MAX;
            l[..frames].fill(0.5);
            r[..frames].fill(-0.25);
            port.set_position(piece * MAX as u64);
            port.process(&mut [&mut l[..frames], &mut r[..frames]], 2, frames, &[], &[]);
            played = played.max(l[frames - 1].abs());
        }
    });
    assert!(played > 0.5, "the half-wet gain block was heard: {played}");
}
