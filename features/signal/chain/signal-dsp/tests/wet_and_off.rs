//! What a chain's newer fields do to the sound: a block's `wet` mixes its
//! input under it; a bypassed module, a bypassed chain and an unloaded
//! block each pass the input through untouched.

use signal::{Block, Chain, Module};
use signal_dsp::graph::{self, BuildOptions};
use signal_dsp::host::NoHost;
use signal_dsp::{BlockFactory, BuiltinFactory};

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
    let (_controller, mut port) = signal_dsp::processor_pair();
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
        c.lanes[0].modules.push(Module { id: "m".into(), name: "M".into(), bypass: true });
        c.lanes[0].blocks[0].module = Some("m".into());
    });
    let chain_off = chain(|c| c.bypass = true);
    let unloaded = chain(|c| c.lanes[0].blocks[0].unloaded = true);
    for (what, chain) in [("module", module_off), ("chain", chain_off), ("unloaded", unloaded)] {
        assert!((out(&chain) - 0.5).abs() < 1e-6, "{what}");
    }
}
