use super::{Dice, mix};
use crate::{
    Depth,
    code::{MOST_FRAMES, decode, encode, round_to_24},
};

fn there_and_back(samples: &[f32], depth: Depth) -> (Vec<f32>, usize) {
    let mut bytes = Vec::new();
    encode(samples, depth, &mut bytes);
    let back = decode(&bytes, samples.len() / 2).expect("what was coded");
    (back, bytes.len())
}

fn same_bits(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.to_bits() == b.to_bits())
}

#[test]
fn every_float_there_is_comes_back_bit_for_bit() {
    let mut dice = Dice(1);
    // Any bits at all: infinities, NaNs with their payloads, denormals.
    let any: Vec<f32> = (0..2 * 4_096).map(|_| f32::from_bits(dice.roll() as u32)).collect();
    let edges = [
        0.0,
        -0.0,
        f32::MIN,
        f32::MAX,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NAN,
        f32::MIN_POSITIVE,
        1.0,
        -1.0,
        1e-40,
        -1e-40,
    ];
    for samples in [&any[..], &edges[..], &mix(1_000)[..], &[][..], &[0.5, -0.25][..], &any[..2 * 65]] {
        assert!(
            same_bits(&there_and_back(samples, Depth::Float).0, samples),
            "{} samples",
            samples.len()
        );
    }
}

#[test]
fn at_24_bits_it_comes_back_as_it_was_rounded() {
    let loud: Vec<f32> = mix(MOST_FRAMES).iter().map(|sample| sample * 20.0).collect();
    for samples in [&mix(240)[..], &loud[..], &[f32::INFINITY, -0.0][..], &[1e-12, -1e-12][..]] {
        let rounded: Vec<f32> = samples.iter().map(|sample| round_to_24(*sample)).collect();
        assert!(same_bits(&there_and_back(samples, Depth::Bits24).0, &rounded));
        let twice: Vec<f32> = rounded.iter().map(|sample| round_to_24(*sample)).collect();
        assert!(same_bits(&twice, &rounded), "rounding twice is rounding once");
        // Half a step of 24 bits, and what a float can't hold that loud.
        let far = samples
            .iter()
            .zip(&rounded)
            .filter(|(a, _)| a.is_finite())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(far <= 0.5 / 8_388_608.0, "{far}");
    }
}

#[test]
fn a_mix_takes_much_less_than_its_samples_and_silence_one_byte() {
    let whole = 240 * 2 * 4;
    let samples = mix(240);
    let (float, bits24) = (there_and_back(&samples, Depth::Float).1, there_and_back(&samples, Depth::Bits24).1);
    // The noise alone, which nothing can guess, is 49 % of it.
    assert!(bits24 * 100 < whole * 58, "{bits24} of {whole}");
    assert!(float * 100 < whole * 90, "{float} of {whole}");
    assert_eq!(there_and_back(&[0.0; 480], Depth::Float).1, 1);
    // The worst there is costs little more than sending it as it is.
    let mut dice = Dice(3);
    let any: Vec<f32> = (0..480).map(|_| f32::from_bits(dice.roll() as u32)).collect();
    assert!(there_and_back(&any, Depth::Float).1 < whole * 107 / 100);
}

#[test]
fn bytes_nobody_coded_are_refused_or_harmless() {
    let mut good = Vec::new();
    encode(&mix(240), Depth::Bits24, &mut good);
    let mut dice = Dice(5);
    for _ in 0..4_000 {
        let mut bytes = good.clone();
        for _ in 0..=dice.roll() % 4 {
            let at = dice.roll() as usize % bytes.len();
            bytes[at] = dice.roll() as u8;
        }
        bytes.truncate(1 + dice.roll() as usize % good.len());
        let _: Result<_, _> = decode(&bytes, dice.roll() as usize % 9_000);
        let any: Vec<u8> = (0..dice.roll() % 60).map(|_| dice.roll() as u8).collect();
        let _: Result<_, _> = decode(&any, 240);
    }
    assert!(decode(&good, 241).is_err(), "more frames than there are");
    assert!(decode(&good, 100).is_err(), "bytes left over");
    assert!(decode(&[], 0).is_err());
}
