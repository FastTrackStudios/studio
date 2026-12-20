//! With two paths, render interleaved stereo f32le at 48 kHz. Without, time ten seconds.
use deesser_dsp::{Band, Config, Mode};
use dynamics_dsp::comp::OversampleFactor;
use std::{hint::black_box, time::Instant};
fn main() {
    let args: Vec<_> = std::env::args().collect();
    if let [_, input, output] = args.as_slice() {
        let mut p = Config {
            mode: Mode::Allround,
            band: Band::Split(OversampleFactor::Off),
            threshold_db: -50.,
            range_db: 6.,
            high_pass_hz: 5500.,
            low_pass_hz: 14000.,
            split_hz: 5500.,
            lookahead_ms: 12.,
            output_db: 1.83,
            ..Default::default()
        }
        .prepare(48000.)
        .processor();
        let file = std::fs::read(input).unwrap();
        let frames = file.as_chunks::<8>().0.iter().map(|s| {
            [
                f32::from_le_bytes(s[..4].try_into().unwrap()) as f64,
                f32::from_le_bytes(s[4..].try_into().unwrap()) as f64,
            ]
        });
        let delay = p.latency();
        let audio: Vec<_> = frames
            .chain(std::iter::repeat_n([0.; 2], delay))
            .map(|x| p.process(x, None))
            .skip(delay)
            .flatten()
            .flat_map(|x| (x as f32).to_le_bytes())
            .collect();
        std::fs::write(output, audio).unwrap();
        return;
    }
    let input: Vec<_> = (0..480000)
        .map(|i| [(i as f64 * 0.97).sin() * 0.3, (i as f64 * 1.07).cos() * 0.25])
        .collect();
    for band in [
        Band::Wide,
        Band::Split(OversampleFactor::Off),
        Band::Split(OversampleFactor::X2),
        Band::Split(OversampleFactor::X4),
        Band::Split(OversampleFactor::X8),
    ] {
        let mut p = Config {
            band,
            ..Default::default()
        }
        .prepare(48000.)
        .processor();
        let start = Instant::now();
        for &x in &input {
            black_box(p.process(black_box(x), None));
        }
        println!("{band:?} {:.2} ns/frame", start.elapsed().as_secs_f64() * 1e9 / input.len() as f64);
    }
}
