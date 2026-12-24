//! The engines that used to rebuild themselves on a parameter (Hall, Room
//! and Random on `size`; Convolution on `size` and `decay`; Reflections on
//! everything) now change in place, within buffers sized at construction
//! for the largest setting. The rule: the sound of a setting doesn't
//! change.
//!
//! - A fresh chain at a setting renders what it rendered before the
//!   change. Bit for bit on x86_64 Linux, where each render's hash in
//!   `golden/in_place.txt` was recorded with the old code
//!   (`RECORD_IN_PLACE=1` writes it again). Everywhere, within the golden
//!   harness's tolerance (`dsp_core::golden`: 1e-6 of peak for `f64`) of
//!   its reference (`golden/in_place__<engine>_<setting>.golden`): the
//!   engines' coefficients come from libm (`powf`, `sin`, `exp`, `tanh`…),
//!   which on macOS differs from glibc in the last bit for some inputs, and
//!   a feedback network carries that bit into every later sample, so the
//!   hashes never matched on a Mac (the parity walk, 2026-12-01). The
//!   references were recorded on macOS; on Linux the hash pins the old
//!   code and the references are within tolerance of it, so a Mac's render
//!   within tolerance of them is within twice that of the old code.
//! - A chain moved to a setting while it plays, then reset, renders what
//!   a fresh chain at that setting renders: the network changed in place
//!   is the network a fresh chain builds.

use std::fmt::Write as _;

use crate::algorithm::ReverbVoice;
use crate::chain::ReverbChain;
use dsp_core::audio::{AudioConfig, Processor};
use dsp_core::golden::measure_alloc;
use reverb::AlgorithmType;

// The counting allocator is installed once for the crate's tests, in `src/tests.rs`.

const SR: f64 = 48_000.0;
const BLOCK: usize = 256;
/// A quarter second: well into every engine's late field.
const LEN: usize = 12_000;
const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/in_place.txt");

/// Every engine that changes in place, with its variant and voice.
const ENGINES: [(&str, AlgorithmType, usize, ReverbVoice); 13] = [
    ("hall", AlgorithmType::Hall, 0, ReverbVoice::Mx),
    ("hall_cathedral", AlgorithmType::Hall, 1, ReverbVoice::Mx),
    ("hall_arena", AlgorithmType::Hall, 2, ReverbVoice::Mx),
    ("hall_classic", AlgorithmType::Hall, 0, ReverbVoice::Classic),
    ("hall_arena_classic", AlgorithmType::Hall, 2, ReverbVoice::Classic),
    ("room", AlgorithmType::Room, 0, ReverbVoice::Mx),
    ("room_chamber", AlgorithmType::Room, 1, ReverbVoice::Mx),
    ("room_studio", AlgorithmType::Room, 2, ReverbVoice::Mx),
    ("room_classic", AlgorithmType::Room, 0, ReverbVoice::Classic),
    ("room_chamber_classic", AlgorithmType::Room, 1, ReverbVoice::Classic),
    ("random", AlgorithmType::Random, 0, ReverbVoice::Mx),
    ("reflections", AlgorithmType::Reflections, 0, ReverbVoice::Mx),
    ("convolution", AlgorithmType::Convolution, 0, ReverbVoice::Mx),
];

/// The settings each engine is rendered at: size, decay, and `extra_a`
/// (Reflections' source position) and damping.
const SETTINGS: [(f64, f64, f64, f64); 7] = [
    (0.0, 0.25, 0.5, 0.4),
    (0.35, 0.9, 0.5, 0.4),
    (0.5, 0.5, 0.5, 0.4),
    (0.8, 0.25, 0.2, 0.7),
    (1.0, 0.9, 0.9, 0.1),
    (1.0, 0.0, 0.5, 0.4),
    (0.13, 1.0, 0.7, 0.4),
];

fn config() -> AudioConfig {
    AudioConfig {
        sample_rate: SR,
        max_buffer_size: BLOCK,
    }
}

/// Write a setting into `chain`'s parameters.
fn set(chain: &mut ReverbChain, (size, decay, position, damping): (f64, f64, f64, f64)) {
    chain.params.size = size;
    chain.params.decay = decay;
    chain.params.extra_a = position;
    chain.params.damping = damping;
    chain.params.diffusion = 0.7;
    chain.params.modulation = 0.3;
    chain.mix = 1.0;
}

/// A chain made the way `reverb-engine` makes one: the engine, its
/// parameters, the rate, cleared.
fn fresh(algorithm: AlgorithmType, variant: usize, voice: ReverbVoice, setting: (f64, f64, f64, f64)) -> ReverbChain {
    let mut chain = ReverbChain::new();
    chain.voice = voice;
    chain.set_algorithm_variant(algorithm, variant);
    set(&mut chain, setting);
    chain.update_params();
    chain.update(config());
    chain.reset();
    chain
}

/// An impulse on the left, then a short burst of a ramp on both sides.
fn input(n: usize, channel: usize) -> f64 {
    match n {
        0 if channel == 0 => 1.0,
        2_000..3_000 => ((n * 13 + channel * 7) % 97) as f64 / 97.0 - 0.5,
        _ => 0.0,
    }
}

/// `blocks` of `chain`'s output, from sample `from` of the input.
fn render(chain: &mut ReverbChain, from: usize, len: usize) -> Vec<f64> {
    let mut out = Vec::with_capacity(2 * len);
    for start in (from..from + len).step_by(BLOCK) {
        let mut left: Vec<f64> = (start..start + BLOCK).map(|n| input(n, 0)).collect();
        let mut right: Vec<f64> = (start..start + BLOCK).map(|n| input(n, 1)).collect();
        chain.process(&mut left, &mut right);
        out.extend(left.iter().zip(&right).flat_map(|(l, r)| [*l, *r]));
    }
    out
}

/// FNV-1a over the samples' bits.
fn hash(samples: &[f64]) -> u64 {
    samples.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, s| {
        s.to_bits()
            .to_le_bytes()
            .iter()
            .fold(h, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3))
    })
}

#[test]
fn a_fresh_chain_at_each_setting_plays_what_it_played_before_the_change() {
    let golden = dsp_core::golden!();
    let mut rendered = String::new();
    let mut drifted = Vec::new();
    for (name, algorithm, variant, voice) in ENGINES {
        for (at, setting) in SETTINGS.into_iter().enumerate() {
            let mut chain = fresh(algorithm, variant, voice, setting);
            let out = render(&mut chain, 0, LEN);
            assert!(out.iter().all(|s| s.is_finite()), "{name} {at}: finite");
            writeln!(rendered, "{name} {at} {:016x}", hash(&out)).unwrap();
            if let Err(mismatch) = golden.check(&format!("in_place/{name}_{at}"), &out) {
                drifted.push(mismatch.to_string());
            }
        }
    }
    assert!(
        drifted.is_empty(),
        "renders moved past the tolerance of their references:\n{}",
        drifted.join("\n")
    );
    if !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        // The old code's hashes are x86_64 Linux's (see the module docs).
        return;
    }
    if std::env::var_os("RECORD_IN_PLACE").is_some() {
        std::fs::write(FIXTURE, &rendered).expect("the fixture written");
        return;
    }
    let recorded = std::fs::read_to_string(FIXTURE).expect("the fixture: run once with RECORD_IN_PLACE=1 on the old code");
    let differ: Vec<_> = recorded
        .lines()
        .zip(rendered.lines())
        .filter(|(a, b)| a != b)
        .map(|(a, b)| format!("{a} -> {b}"))
        .collect();
    assert!(
        differ.is_empty() && recorded.lines().count() == rendered.lines().count(),
        "renders changed:\n{}",
        differ.join("\n")
    );
}

#[test]
fn a_chain_moved_to_a_setting_while_it_plays_allocates_nothing_and_once_reset_plays_what_a_fresh_one_plays() {
    let mut allocated = Vec::new();
    for (name, algorithm, variant, voice) in ENGINES {
        for (at, setting) in SETTINGS.into_iter().enumerate() {
            let before = SETTINGS[(at + 3) % SETTINGS.len()];
            let mut chain = fresh(algorithm, variant, voice, before);
            render(&mut chain, 0, 4 * BLOCK);
            // The change, and blocks after it (where the decay ramps): in
            // place, on what the chain was made with.
            let ((), report) = measure_alloc(|| {
                set(&mut chain, setting);
                chain.update_params();
                let mut left = [0.0; BLOCK];
                let mut right = [0.0; BLOCK];
                for n in 0..8 {
                    left.iter_mut()
                        .chain(right.iter_mut())
                        .enumerate()
                        .for_each(|(k, s)| *s = input(n * BLOCK + k % BLOCK, k / BLOCK));
                    chain.process(&mut left, &mut right);
                }
            });
            if !report.is_clean() {
                allocated.push(format!("{name} {at}: {report}"));
            }
            chain.reset();
            let moved = render(&mut chain, 0, LEN);
            let made = render(&mut fresh(algorithm, variant, voice, setting), 0, LEN);
            if let Some(k) = moved.iter().zip(&made).position(|(a, b)| a.to_bits() != b.to_bits()) {
                panic!(
                    "{name} {at}: first difference at sample {}: {} against {}",
                    k / 2,
                    moved[k],
                    made[k]
                );
            }
        }
    }
    assert!(allocated.is_empty(), "{}", allocated.join("\n"));
}
