//! The spectra a panel reads: each signal where it is, silence where
//! nobody plays, and nothing taken while nobody looks.

use dsp_core::audio::{AudioConfig, Processor as _};
use dsp_core::num;

use crate::ReverbChain;
use crate::spectra::{BINS, FLOOR_DB, bin_hz, spectra};

const SR: f64 = 48_000.0;
const BLOCK: usize = 512;

fn chain(mix: f64) -> ReverbChain {
    let mut chain = ReverbChain::new();
    chain.mix = mix;
    chain.update(AudioConfig {
        sample_rate: SR,
        max_buffer_size: BLOCK,
    });
    chain.reset();
    chain
}

/// `blocks` of a sine at `hz`, −6 dB, on through `chain`.
fn play(chain: &mut ReverbChain, hz: f64, blocks: usize) {
    for b in 0..blocks {
        let mut left: Vec<f64> = (0..BLOCK)
            .map(|k| 0.5 * (std::f64::consts::TAU * hz * num::count_to_f64(b * BLOCK + k) / SR).sin())
            .collect();
        let mut right = left.clone();
        chain.process(&mut left, &mut right);
    }
}

fn loudest(spectrum: &[f32; BINS]) -> (f64, f32) {
    let (at, db) = spectrum.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap();
    (bin_hz(at), *db)
}

#[test]
fn a_tone_reads_its_level_at_its_frequency_in_every_spectrum() {
    for hz in [60.0, 1_000.0, 9_000.0] {
        let (reader, tap) = spectra(SR);
        let mut chain = chain(0.5);
        assert!(chain.set_spectra(Some(tap)).is_none());
        let _ = reader.read(0.0);
        play(&mut chain, hz, 30);
        let seen = reader.read(0.016);
        let (at, db) = loudest(&seen.input);
        assert!((at / hz).log2().abs() < 0.12, "{hz} Hz seen at {at}");
        assert!((db + 6.02).abs() < 1.5, "{hz} Hz reads {db} dB");
        for heard in [&seen.wet, &seen.output] {
            let (at, _) = loudest(heard);
            assert!((at / hz).log2().abs() < 0.12, "{hz} Hz heard at {at}");
        }
    }
}

#[test]
fn the_wet_alone_leaves_the_dry_out() {
    // Fully dry: the wet still shows, the output is the input.
    let (reader, tap) = spectra(SR);
    let mut chain = chain(0.0);
    chain.set_spectra(Some(tap));
    let _ = reader.read(0.0);
    play(&mut chain, 1_000.0, 40);
    let seen = reader.read(0.016);
    assert_eq!(seen.input, seen.output);
    assert!(loudest(&seen.wet).1 > -60.0);
    assert_ne!(seen.input, seen.wet);
}

#[test]
fn nothing_is_taken_while_nobody_looks() {
    let (reader, tap) = spectra(SR);
    let mut chain = chain(0.5);
    chain.set_spectra(Some(tap));
    // Nobody has looked: a second of sound, and the first look is silence.
    play(&mut chain, 1_000.0, 94);
    assert_eq!(reader.read(0.016).input, [FLOOR_DB; BINS]);
    // Looked at, half a second is taken; then it stops by itself.
    play(&mut chain, 1_000.0, 60);
    let tap = chain.take_spectra().unwrap();
    assert!(!tap.begin(BLOCK));
}

#[test]
fn a_look_changes_no_sample() {
    let mut watched = chain(0.4);
    let (reader, tap) = spectra(SR);
    watched.set_spectra(Some(tap));
    let _ = reader.read(0.0);
    let mut alone = chain(0.4);
    let mut noise = 1_u32;
    for _ in 0..20 {
        let mut left: Vec<f64> = (0..BLOCK)
            .map(|_| {
                noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                f64::from(noise) / f64::from(u32::MAX) - 0.5
            })
            .collect();
        let (mut right, mut l, mut r) = (left.clone(), left.clone(), left.clone());
        watched.process(&mut left, &mut right);
        alone.process(&mut l, &mut r);
        assert_eq!(left, l);
        assert_eq!(right, r);
    }
}

#[test]
fn it_falls_after_the_sound_stops() {
    let (reader, tap) = spectra(SR);
    let mut chain = chain(0.5);
    chain.set_spectra(Some(tap));
    let _ = reader.read(0.0);
    play(&mut chain, 1_000.0, 30);
    let before = loudest(&reader.read(0.016).input).1;
    // Between blocks it holds.
    assert_eq!(loudest(&reader.read(0.016).input).1.to_bits(), before.to_bits());
    let mut after = before;
    for _ in 0..60 {
        after = loudest(&reader.read(0.016).input).1;
    }
    assert!(after < before - 20.0, "{before} fell only to {after}");
}
