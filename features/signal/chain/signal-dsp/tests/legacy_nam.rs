//! A NAM block saved with its old trims' ids (`input`, `output`) plays as
//! it did, now that they're the `nam` contract's (`input_db`,
//! `output_db`): rendered on a fixed input through a small capture, its
//! output's bits hashed. The hash was taken before the ids changed (at
//! `d5479c0e5`) and is kept as it came out.

use signal::{AssetRef, Block as BlockSpec, Chain as Preset, Layer};
use signal_dsp::graph::{self, BuildOptions};
use signal_dsp::host::MemoryHost;
use signal_dsp::{BlockFactory, BuiltinFactory};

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

fn render(block: BlockSpec) -> u64 {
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
    let (mut controller, mut processor) = signal_dsp::processor_pair();
    let _ = processor.install(graph);
    let tau = std::f32::consts::TAU;
    let mut left: Vec<f32> = (0..FRAMES).map(|i| 0.4 * (i as f32 / SR * 220.0 * tau).sin()).collect();
    let mut right = left.clone();
    let mut at = 0;
    while at < FRAMES {
        let end = (at + 300).min(FRAMES);
        processor.process(&mut [&mut left[at..end], &mut right[at..end]], 2, end - at, &[], &[]);
        at = end;
    }
    controller.collect();
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for sample in left.iter().chain(&right) {
        for byte in sample.to_bits().to_le_bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    hash
}

fn nam(input: (&str, f32), output: (&str, f32)) -> BlockSpec {
    BlockSpec::signal("amp", "nam")
        .asset(AssetRef::path("amp.nam"))
        .param(input.0, input.1)
        .param(output.0, output.1)
}

#[test]
fn an_old_nam_blocks_trims_play_as_before() {
    let old = render(nam(("input", 6.0), ("output", -4.5)));
    if std::env::var_os("RECORD").is_some() {
        println!("nam: {old:#018x}");
        return;
    }
    assert_eq!(old, 0x057a_27f3_f1b5_70e1, "the old ids play as they did");
    // The contract's ids, the same values: the same sound.
    assert_eq!(render(nam(("input_db", 6.0), ("output_db", -4.5))), old);
    // And the trims are heard: another value, another sound.
    assert_ne!(render(nam(("input_db", 0.0), ("output_db", -4.5))), old);
}
