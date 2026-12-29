//! A NAM block saved with its old trims' ids (`input`, `output`) plays as
//! it did, now that they're the `nam` contract's (`input_db`,
//! `output_db`): rendered on a fixed input through a small capture, its
//! output's bits hashed. The hash was taken before the ids changed (at
//! `d5479c0e5`) and is kept as it came out.
//!
//! **Where it's bit for bit.** The hashes were taken on x86_64 Linux and
//! are checked there. Elsewhere each render is compared with its golden
//! reference (`tests/golden/`, `dsp_core::golden`: bit-exact, else every
//! window and probe within 2.5e-4 of peak, the harness's `f32` tolerance):
//! the blocks' coefficients come from libm (`sin`, `tan`, `powf`, `tanh`,
//! `exp`), which on macOS differs from glibc in the last bit for some
//! inputs, and a filter or a network carries that bit on, so the hashes
//! never matched on a Mac (the parity walk, 2026-12-01). The references
//! were recorded on macOS; on Linux the hash pins the old engine and the
//! references are checked within tolerance of it too.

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

use crate::graph::{self, BuildOptions};
use crate::host::MemoryHost;
use crate::{BlockFactory, BuiltinFactory};
use signal::{AssetRef, Block as BlockSpec, Chain as Preset, Layer};

const SR: f32 = 48_000.0;
const FRAMES: usize = 24_000;

/// A small LSTM capture (`studio-engine`'s `tests/effects.rs` makes the same).
fn capture() -> Vec<u8> {
    const HIDDEN: usize = 3;
    let count = 4 * HIDDEN * (1 + HIDDEN) + 4 * HIDDEN + 2 * HIDDEN + HIDDEN + 1;
    let weights: Vec<String> = (0..count).map(|k| format!("{:.6}", (k as f64 * 0.37).sin() * 0.6)).collect();
    format!(
        r#"{{"version": "0.5.4", "architecture": "LSTM", "sample_rate": 48000, "config": {{"num_layers": 1, "input_size": 1, "hidden_size": {HIDDEN}}}, "weights": [{}]}}"#,
        weights.join(", ")
    )
    .into_bytes()
}

/// Both channels, the left then the right.
fn render(block: BlockSpec) -> Vec<f32> {
    render_seen(block, false).0
}

/// The same, with what its panel draws at the end when one looks at it.
fn render_seen(block: BlockSpec, look: bool) -> (Vec<f32>, Vec<(String, Vec<f64>)>) {
    let preset = Preset {
        name: "nam".into(),
        inputs: 2,
        outputs: 2,
        lanes: vec![Layer {
            name: "Main".into(),
            input: vec![0, 1],
            blocks: vec![block],
            ..Layer::default()
        }],
        macros: Vec::new(),
        bypass: false,
        macro_set: Default::default(),
    };
    let host = MemoryHost::default().with("amp.nam", capture());
    let factories: [&dyn BlockFactory; 1] = [&BuiltinFactory];
    let options = BuildOptions {
        sample_rate: SR,
        max_block: 512,
        port: None,
        factories: &factories,
        host: &host,
    };
    let (graph, report) = graph::build(&preset, &options);
    assert!(report.all_active(), "{:?}", report.blocks);
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    let feeds = graph.feeds();
    let [(id, shown)] = &feeds[..] else {
        panic!("one block, not {}", feeds.len())
    };
    assert_eq!(id, "amp");
    let (mut controller, mut processor) = crate::processor_pair();
    let _ = processor.install(graph);
    let tau = std::f32::consts::TAU;
    let mut left: Vec<f32> = (0..FRAMES).map(|i| 0.4 * (i as f32 / SR * 220.0 * tau).sin()).collect();
    let mut right = left.clone();
    let mut at = 0;
    while at < FRAMES {
        let end = (at + 300).min(FRAMES);
        if look && at % 1500 == 600 {
            drop(shown());
        }
        processor.process(&mut [&mut left[at..end], &mut right[at..end]], 2, end - at, &[], &[]);
        at = end;
    }
    controller.collect();
    left.extend(right);
    (left, if look { shown() } else { Vec::new() })
}

/// FNV-1a over the samples' bits.
fn hash(samples: &[f32]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for sample in samples {
        for byte in sample.to_bits().to_le_bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    hash
}

/// Whether this is where the old engine's hashes were taken.
const HASHES_HOLD: bool = cfg!(all(target_os = "linux", target_arch = "x86_64"));

fn nam(input: (&str, f32), output: (&str, f32)) -> BlockSpec {
    BlockSpec::signal("amp", "nam")
        .asset(AssetRef::path("amp.nam"))
        .param(input.0, input.1)
        .param(output.0, output.1)
}

#[test]
fn an_old_nam_blocks_trims_play_as_before() {
    let samples = render(nam(("input", 6.0), ("output", -4.5)));
    let old = hash(&samples);
    if std::env::var_os("RECORD").is_some() {
        println!("nam: {old:#018x}");
        return;
    }
    dsp_core::assert_golden!(dsp_core::golden!(), "legacy_nam/old_ids", &samples);
    if HASHES_HOLD {
        assert_eq!(old, 0x057a_27f3_f1b5_70e1, "the old ids play as they did");
    }
    // The contract's ids, the same values: the same sound.
    assert_eq!(hash(&render(nam(("input_db", 6.0), ("output_db", -4.5)))), old);
    // And the trims are heard: another value, another sound.
    assert_ne!(hash(&render(nam(("input_db", 0.0), ("output_db", -4.5)))), old);
}

/// Its panel reads the sound before and after it, and looking changes no
/// sample.
#[test]
fn a_panel_that_looks_at_a_capture_changes_no_sample() {
    let block = || nam(("input_db", 6.0), ("output_db", -4.5));
    let (looked, feeds) = render_seen(block(), true);
    assert_eq!(hash(&looked), hash(&render(block())));
    for name in ["spectrum_input", "spectrum"] {
        let (_, levels) = feeds.iter().find(|(feed, _)| feed == name).expect(name);
        assert!(levels.iter().any(|db| *db > -40.0), "{name}: it was heard");
    }
}
