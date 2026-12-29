//! Chains saved before the EQ took the `eq` contract's parameters still
//! play as they did, bit for bit: an `eq` block keyed by the old engine's
//! ids (`band.7.freq`), the channel strip's and the E-Series' faces, a
//! macro on an old id. Each is rendered on a fixed input and its output's
//! bits hashed. The hashes were first taken with the old engine
//! (`plugin-processors`' `eq.canonical@1`, at `d5479c0e5`). Since #1485 a
//! loaded insert starts engaged where the old engine faded each band in
//! from dry over ~5 ms, so the first ~2000 frames of each channel differ
//! (and only those): the hashes and references are the new engine's, taken
//! at `4884cb5d7`. That the rest is still the old engine's, bit for bit, is
//! `plugin-processors`' `eq::legacy` test, which runs the old engine beside
//! the new.
//!
//! What isn't bit for bit, measured the same way: a macro *setting* a
//! continuous old id (a gain from -6 to 6 dB) moves the new parameter
//! through the contract's knob (a skewed taper, where the old was linear),
//! which lands within one `f32` step of the old value: on this input the
//! output was within 3.0e-8 (-150.5 dBFS) of the old, 21 389 of 48 000
//! samples one step off. A stepped one (a shape, an on) is exact: the
//! macro here is one.
//!
//! `RECORD=1 cargo test -p signal-dsp --lib tests::legacy_eq -- --nocapture`
//! prints them again, to take after a change to the EQ that is meant to
//! be heard.
//!
//! **Where it's bit for bit.** The hashes were taken on x86_64 Linux and
//! are checked there. Elsewhere each render is compared with its golden
//! reference (`tests/golden/`, `dsp_core::golden`: bit-exact, else every
//! window and probe within 2.5e-4 of peak, the harness's `f32` tolerance):
//! the blocks' coefficients come from libm (`sin`, `tan`, `powf`, `tanh`,
//! `exp`), which on macOS differs from glibc in the last bit for some
//! inputs, and a filter or a network carries that bit on, so the hashes
//! never matched on a Mac (the parity walk, 2026-12-01). The references
//! were recorded on x86_64 Linux with the hashes, so a Mac checks them
//! within tolerance.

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

// The program's one global allocator, `offline.rs`'s, counts for `architect::rt`.
use crate::graph::{self, BuildOptions};
use crate::host::NoHost;
use crate::{BlockFactory, BuiltinFactory};
use signal::Block as BlockSpec;
use signal::Chain as Preset;
use signal::{Layer, Macro};

const SR: f32 = 48_000.0;
const MAX: usize = 512;
const FRAMES: usize = 24_000;

/// A parametric `eq` block as the old engine's ids saved it: cuts, bells,
/// shelves, a notch, a bypassed band, a fractional slope, the gain scale
/// and the output trim.
fn old_parametric(algorithm: Option<&str>) -> BlockSpec {
    let mut block = BlockSpec::signal("eq", "eq");
    block.algorithm = algorithm.map(str::to_string);
    for (id, value) in [
        ("band.1.used", 1.0),
        ("band.1.shape", 3.0),
        ("band.1.freq", 80.0),
        ("band.1.slope", 3.0),
        ("band.2.used", 1.0),
        ("band.2.freq", 440.0),
        ("band.2.gain", 4.5),
        ("band.2.q", 2.3),
        ("band.3.used", 1.0),
        ("band.3.shape", 1.0),
        ("band.3.freq", 200.0),
        ("band.3.gain", -3.0),
        ("band.5.used", 1.0),
        ("band.5.on", 0.0),
        ("band.5.gain", 12.0),
        ("band.7.used", 1.0),
        ("band.7.shape", 2.0),
        ("band.7.freq", 8_000.0),
        ("band.7.gain", 2.5),
        ("band.7.q", 0.9),
        ("band.9.used", 1.0),
        ("band.9.shape", 5.0),
        ("band.9.freq", 3_150.0),
        ("band.9.q", 7.0),
        ("band.12.used", 1.0),
        ("band.12.shape", 4.0),
        ("band.12.freq", 15_000.0),
        ("band.12.slope", 4.5),
        ("gain_scale", 0.8),
        ("output", -2.5),
    ] {
        block.params.insert(id.into(), value);
    }
    block
}

fn channel_strip() -> BlockSpec {
    let mut block = BlockSpec::signal("eq", "eq");
    block.algorithm = Some("channel".into());
    for (id, value) in [
        ("low_cut", 120.0),
        ("low_freq", 150.0),
        ("low_gain", 3.0),
        ("mid_freq", 900.0),
        ("mid_gain", -4.0),
        ("mid_q", 1.7),
        ("high_gain", 2.0),
        ("high_cut", 12_000.0),
    ] {
        block.params.insert(id.into(), value);
    }
    block
}

fn e_series() -> BlockSpec {
    let mut block = BlockSpec::signal("eq", "eq");
    block.algorithm = Some("ssl-e".into());
    for (id, value) in [
        ("hpf", 60.0),
        ("lf_gain", 4.0),
        ("lf_bell", 1.0),
        ("lmf_gain", -5.0),
        ("lmf_q", 1.6),
        ("hmf_gain", 3.0),
        ("hf_gain", -2.0),
    ] {
        block.params.insert(id.into(), value);
    }
    block
}

fn chain(block: BlockSpec, macros: Vec<Macro>) -> Preset {
    Preset {
        name: "legacy".into(),
        inputs: 2,
        outputs: 2,
        lanes: vec![Layer {
            name: "Main".into(),
            input: vec![0, 1],
            output: 0,
            blocks: vec![block],
            ..Layer::default()
        }],
        macros,
        bypass: false,
        macro_set: Default::default(),
    }
}

/// A macro setting an old id: band 7's shape, across Bell to High Shelf.
fn old_macro() -> Macro {
    serde_json::from_value(serde_json::json!({
        "name": "Shape",
        "targets": [{"lane": "Main", "block": "eq", "param": "band.7.shape", "mode": "set", "min": 0.0, "max": 2.0}],
        "value": 0.75,
    }))
    .expect("a macro")
}

/// The fixed input: two sines and a noise, different left and right.
fn input() -> (Vec<f32>, Vec<f32>) {
    let mut seed = 0x2545_f491_u32;
    let mut noise = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed as f32 / u32::MAX as f32) - 0.5
    };
    let tau = std::f32::consts::TAU;
    (0..FRAMES)
        .map(|i| {
            let t = i as f32 / SR;
            let l = 0.3 * (t * 110.0 * tau).sin() + 0.2 * (t * 3_150.0 * tau).sin() + 0.2 * noise();
            let r = 0.25 * (t * 440.0 * tau).sin() + 0.25 * noise();
            (l, r)
        })
        .unzip()
}

/// `preset` played on the fixed input, its output's bits hashed (FNV-1a).
/// Both channels, the left then the right.
fn render(preset: &Preset) -> Vec<f32> {
    let factories: [&dyn BlockFactory; 1] = [&BuiltinFactory];
    let options = BuildOptions {
        sample_rate: SR,
        max_block: MAX,
        port: None,
        factories: &factories,
        host: &NoHost,
    };
    let (graph, report) = graph::build(preset, &options);
    assert!(report.all_active(), "{:?}", report.blocks);
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    let (mut controller, mut processor) = crate::processor_pair();
    let _ = processor.install(graph);
    let (mut left, mut right) = input();
    let (dry_left, _) = input();
    // Uneven blocks: the last is short.
    let mut at = 0;
    while at < FRAMES {
        let end = (at + 300).min(FRAMES);
        processor.set_position(at as u64);
        processor.process(&mut [&mut left[at..end], &mut right[at..end]], 2, end - at, &[], &[]);
        at = end;
    }
    controller.collect();
    assert_ne!(left, dry_left, "the EQ did something");
    left.extend(right);
    left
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

fn check(name: &str, preset: &Preset, before: u64) {
    let samples = render(preset);
    let now = hash(&samples);
    if std::env::var_os("RECORD").is_some() {
        println!("{name}: {now:#018x}");
        return;
    }
    let reference = format!("legacy_eq/{}", name.replace(|c: char| !c.is_ascii_alphanumeric(), "_"));
    dsp_core::assert_golden!(dsp_core::golden!(), &reference, &samples);
    if HASHES_HOLD {
        assert_eq!(now, before, "{name} renders as it did with the old engine");
    }
}

#[test]
fn an_old_parametric_block_renders_as_before() {
    check(
        "parametric (no algorithm)",
        &chain(old_parametric(None), Vec::new()),
        0x962b_056c_d871_df52,
    );
    check(
        "parametric (named)",
        &chain(old_parametric(Some("parametric")), Vec::new()),
        0x962b_056c_d871_df52,
    );
}

/// A slope turned today is today's: only the ones a song was saved with keep
/// the old curve. The other way round, the old one is really another curve.
#[test]
fn a_slope_set_since_is_the_new_one() {
    let old = old_parametric(None);
    let mut turned = old.clone();
    turned.params.insert("slope_12".into(), 4.5);
    let new = crate::legacy::read_old(old.clone());
    let [old, turned, new] = [old, turned, new].map(|block| render(&chain(block, Vec::new())));
    assert_eq!(hash(&turned), hash(&new));
    let furthest = old.iter().zip(&new).map(|(old, new)| (old - new).abs()).fold(0.0, f32::max);
    assert!(furthest > 0.01, "{furthest}");
}

#[test]
fn a_macro_on_an_old_id_renders_as_before() {
    check(
        "parametric with a macro",
        &chain(old_parametric(None), vec![old_macro()]),
        0x4eb9_e661_cd36_451a,
    );
}

#[test]
fn the_faces_render_as_before() {
    check("channel strip", &chain(channel_strip(), Vec::new()), 0xe744_ea9a_9da1_c5e1);
    check("E-Series", &chain(e_series(), Vec::new()), 0xd262_2b37_bc1c_be56);
}

/// An `eq` block holding no value plays the contract's defaults (two flat
/// shelves), and passes its input through bit for bit, as an old one at the
/// old defaults (every band unused) did: a block saved with nothing in it
/// is the same block read either way.
#[test]
fn an_empty_block_passes_its_input_as_before() {
    let factories: [&dyn BlockFactory; 1] = [&BuiltinFactory];
    let options = BuildOptions {
        sample_rate: SR,
        max_block: MAX,
        port: None,
        factories: &factories,
        host: &NoHost,
    };
    let (graph, report) = graph::build(&chain(BlockSpec::signal("eq", "eq"), Vec::new()), &options);
    assert!(report.all_active());
    let (mut controller, mut processor) = crate::processor_pair();
    let _ = processor.install(graph);
    let (mut left, mut right) = input();
    let (dry_left, dry_right) = input();
    let mut at = 0;
    while at < FRAMES {
        let end = (at + MAX).min(FRAMES);
        processor.process(&mut [&mut left[at..end], &mut right[at..end]], 2, end - at, &[], &[]);
        at = end;
    }
    controller.collect();
    let bits = |x: &[f32]| x.iter().map(|s| s.to_bits()).collect::<Vec<u32>>();
    assert_eq!((bits(&left), bits(&right)), (bits(&dry_left), bits(&dry_right)));
}

/// The kit's one-note band-pass (the snare's fundamental, Q 8), voiced on
/// the old engine, plays as it did.
#[test]
fn the_kits_band_pass_renders_as_before() {
    let kit = crate::kit::drum_kit(&crate::kit::KitPieces::default());
    let lane = kit
        .lanes
        .iter()
        .find(|l| l.name == "Drums/Snare/Sum/Fund")
        .expect("the snare's fundamental");
    let mut block = lane.blocks.iter().find(|b| b.id == "band_pass").expect("its band-pass").clone();
    block.id = "eq".into();
    block.phase = None;
    check("the kit's band-pass", &chain(block, Vec::new()), 0x9f99_b1f3_dd2e_e7ee);
}

/// A macro moving a face's control (read through the old table into the
/// contract's values every time) or an `eq` block's own parameter, every
/// piece: the audio thread allocates nothing.
#[test]
fn moving_an_eq_allocates_nothing_while_it_plays() {
    use crate::engine::{HostParam, HostParamEvent};
    let face = {
        let mut chain = chain(channel_strip(), Vec::new());
        chain.macros = serde_json::from_value(serde_json::json!([{
            "name": "Q", "targets": [{"lane": "Main", "block": "eq", "param": "mid_q", "mode": "set", "min": 0.3, "max": 6.0}],
        }]))
        .expect("a macro");
        chain
    };
    let own = {
        let mut block = BlockSpec::signal("eq", "eq");
        block.params.insert("on_3".into(), 1.0);
        let mut chain = chain(block, Vec::new());
        chain.macros = serde_json::from_value(serde_json::json!([{
            "name": "Q", "targets": [{"lane": "Main", "block": "eq", "param": "q_3", "mode": "set", "min": 0.5, "max": 8.0}],
        }]))
        .expect("a macro");
        chain
    };
    for preset in [face, own] {
        let factories: [&dyn BlockFactory; 1] = [&BuiltinFactory];
        let options = BuildOptions {
            sample_rate: SR,
            max_block: MAX,
            port: None,
            factories: &factories,
            host: &NoHost,
        };
        let (graph, report) = graph::build(&preset, &options);
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        let (_controller, mut processor) = crate::processor_pair();
        let _ = processor.install(graph);
        let (mut l, mut r) = (vec![0.0_f32; MAX], vec![0.0_f32; MAX]);
        architect::rt::assert_no_alloc(|| {
            for piece in 0..500_u32 {
                let frames = 1 + (piece as usize * 7) % MAX;
                l[..frames].fill(0.25);
                r[..frames].fill(-0.25);
                let moved = [HostParamEvent {
                    offset: 0,
                    param: HostParam::Macro(0),
                    value: (piece % 11) as f32 / 10.0,
                }];
                processor.set_position(u64::from(piece) * MAX as u64);
                processor.process(&mut [&mut l[..frames], &mut r[..frames]], 2, frames, &[], &moved);
            }
        });
    }
}
