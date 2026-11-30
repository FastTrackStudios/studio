//! The resampler against what WDL's promises: clean conversion, alias
//! rejection, block-split independence, honest latency, linear mode as plain
//! interpolation, and a flush that yields every valid sample.
#![allow(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::arithmetic_side_effects,
    clippy::float_cmp,
    clippy::suboptimal_flops,
    clippy::print_stdout,
    reason = "test arithmetic on known-small values, and the measurements printed"
)]

use alloc::vec;
use alloc::vec::Vec;
use core::f64::consts::TAU;

use super::{Mode, Resampler};

/// A sine at `freq` Hz sampled at `rate`, `len` frames, `nch` channels
/// (the second channel at half amplitude, so channels can't be swapped).
fn sine(freq: f64, rate: f64, len: usize, nch: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(len * nch);
    for n in 0..len {
        let v = (TAU * freq * n as f64 / rate).sin();
        for ch in 0..nch {
            out.push((v * if ch == 0 { 0.5 } else { 0.25 }) as f32);
        }
    }
    out
}

/// Pulls `input` through `rs` in output blocks of the sizes `blocks` cycles
/// through; flushes at the end. Returns the interleaved output.
fn pull(rs: &mut Resampler, input: &[f32], blocks: &[usize]) -> Vec<f32> {
    let nch = rs.channels();
    let mut out = Vec::new();
    let mut read = 0;
    let mut block = vec![0.0; 8192 * nch];
    for &want in blocks.iter().cycle() {
        let slot = rs.prepare(want);
        let asked = slot.len() / nch;
        let have = (input.len() / nch - read).min(asked);
        slot[..have * nch].copy_from_slice(&input[read * nch..(read + have) * nch]);
        read += have;
        // The flush gets room for everything still to come out.
        let room = if have < asked { 8192 } else { want };
        let made = rs.resample_out(&mut block, have, room);
        out.extend_from_slice(&block[..made * nch]);
        if have < asked {
            break;
        }
    }
    out
}

/// One channel of an interleaved buffer.
fn channel(buf: &[f32], nch: usize, ch: usize) -> Vec<f64> {
    buf.iter()
        .skip(ch)
        .step_by(nch)
        .map(|&x| f64::from(x))
        .collect()
}

/// Least-squares fit of `a·sin + b·cos` at `freq`/`rate` over `x[from..to]`:
/// (amplitude, phase in radians, residual RMS).
fn fit(x: &[f64], freq: f64, rate: f64, from: usize, to: usize) -> (f64, f64, f64) {
    let (mut ss, mut cc, mut sc, mut xs, mut xc) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for (n, &v) in x.iter().enumerate().take(to).skip(from) {
        let w = TAU * freq * n as f64 / rate;
        let (s, c) = (w.sin(), w.cos());
        ss += s * s;
        cc += c * c;
        sc += s * c;
        xs += v * s;
        xc += v * c;
    }
    let det = ss * cc - sc * sc;
    let a = (xs * cc - xc * sc) / det;
    let b = (xc * ss - xs * sc) / det;
    let mut err = 0.0;
    for (n, &v) in x.iter().enumerate().take(to).skip(from) {
        let w = TAU * freq * n as f64 / rate;
        let e = v - (a * w.sin() + b * w.cos());
        err += e * e;
    }
    let rms = (err / (to - from) as f64).sqrt();
    (a.hypot(b), b.atan2(a), rms)
}

fn db(x: f64) -> f64 {
    20.0 * x.log10()
}

#[test]
fn converts_44k1_to_48k_cleanly_and_time_aligned() {
    // The floor at 10 kHz is the linear step between the table's 32 phases
    // (WDL's oversize), the same for every kernel length: about 81 dB.
    for (mode, floor) in [(Mode::Sinc64, 70.0), (Mode::Sinc192, 78.0)] {
        for freq in [1_000.0, 10_000.0] {
            let input = sine(freq, 44_100.0, 44_100, 2);
            let mut rs = Resampler::new(mode, 2, 1024, 1.0);
            rs.set_rates(44_100.0, 48_000.0);
            let out = pull(&mut rs, &input, &[512]);
            for (ch, amp) in [(0, 0.5), (1, 0.25)] {
                let x = channel(&out, 2, ch);
                let (got, phase, rms) = fit(&x, freq, 48_000.0, 1_000, 40_000);
                let snr = db(got / core::f64::consts::SQRT_2 / rms);
                std::println!(
                    "{mode:?} {freq} Hz ch{ch}: SNR {snr:.1} dB, gain {:.4} dB, phase {phase:.2e} rad",
                    db(got / amp)
                );
                assert!(snr > floor, "{mode:?} {freq} Hz: SNR {snr:.1} dB");
                assert!(
                    db(got / amp).abs() < 0.01,
                    "{mode:?} gain {} dB",
                    db(got / amp)
                );
                // Time-aligned: a phase lag of 0.01 sample at most.
                let lag = phase.abs() / (TAU * freq / 48_000.0);
                assert!(lag < 0.01, "{mode:?} {freq} Hz lags {lag} samples");
            }
        }
    }
}

#[test]
fn rejects_what_lies_above_the_new_nyquist() {
    // 96k to 48k: 30 kHz would alias to 18 kHz.
    let input = sine(30_000.0, 96_000.0, 96_000, 1);
    for (mode, floor) in [(Mode::Sinc64, 60.0), (Mode::Sinc192, 90.0)] {
        let mut rs = Resampler::new(mode, 1, 1024, 2.0);
        rs.set_rates(96_000.0, 48_000.0);
        let out = pull(&mut rs, &input, &[480]);
        let x = channel(&out, 1, 0);
        let rms = (x[1_000..40_000].iter().map(|v| v * v).sum::<f64>() / 39_000.0).sqrt();
        let rejection = db(0.5 / core::f64::consts::SQRT_2 / rms);
        std::println!("{mode:?}: 30 kHz down {rejection:.1} dB");
        assert!(rejection > floor, "{mode:?}: only {rejection:.1} dB");
    }
}

#[test]
fn passes_what_lies_below_it() {
    // And 10 kHz, well inside, comes through at unity.
    let input = sine(10_000.0, 96_000.0, 96_000, 1);
    let mut rs = Resampler::new(Mode::Sinc64, 1, 1024, 2.0);
    rs.set_rates(96_000.0, 48_000.0);
    let out = pull(&mut rs, &input, &[480]);
    let (amp, _, rms) = fit(&channel(&out, 1, 0), 10_000.0, 48_000.0, 1_000, 40_000);
    assert!(db(amp / 0.5).abs() < 0.01, "gain {} dB", db(amp / 0.5));
    assert!(db(amp / core::f64::consts::SQRT_2 / rms) > 70.0);
}

/// Random block sizes, from a fixed seed.
fn blocks(seed: u64, count: usize, max: usize) -> Vec<usize> {
    let mut state = seed;
    (0..count)
        .map(|_| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            1 + (state >> 33) as usize % max
        })
        .collect()
}

#[test]
fn the_block_split_does_not_change_the_output() {
    let input = sine(1_234.5, 48_000.0, 20_000, 2);
    for mode in Mode::ALL {
        // Exactly representable ratios step exactly: bit-identical output.
        for (rate_in, rate_out) in [
            (48_000.0, 96_000.0),
            (96_000.0, 48_000.0),
            (48_000.0, 64_000.0),
        ] {
            let run = |split: &[usize]| {
                let mut rs = Resampler::new(mode, 2, 1024, 2.0);
                rs.set_rates(rate_in, rate_out);
                pull(&mut rs, &input, split)
            };
            let whole = run(&[1024]);
            for seed in 1..4 {
                let split = run(&blocks(seed, 64, 1024));
                assert_eq!(whole.len(), split.len(), "{mode:?} {rate_in}->{rate_out}");
                assert!(
                    whole
                        .iter()
                        .zip(&split)
                        .all(|(a, b)| a.to_bits() == b.to_bits()),
                    "{mode:?} {rate_in}->{rate_out}: output depends on the split"
                );
            }
        }
        // 44.1k to 48k steps by an inexact ratio, so the position carried
        // between blocks rounds differently: the output still agrees to
        // far below audibility.
        let run = |split: &[usize]| {
            let mut rs = Resampler::new(mode, 2, 1024, 2.0);
            rs.set_rates(44_100.0, 48_000.0);
            pull(&mut rs, &input, split)
        };
        let whole = run(&[1024]);
        let split = run(&blocks(7, 64, 1024));
        let n = whole.len().min(split.len());
        assert!(whole.len().abs_diff(split.len()) <= 1, "{mode:?}");
        if mode == Mode::Point {
            // Point sampling picks a whole sample: a position rounded the
            // other way at a block edge picks its neighbour. Rarely.
            let flipped = whole[..n]
                .iter()
                .zip(&split[..n])
                .filter(|(a, b)| a != b)
                .count();
            std::println!("Point 44.1k->48k: {flipped} of {n} samples picked differently");
            assert!(flipped * 1000 < n, "Point: {flipped} of {n} differ");
            continue;
        }
        let worst = whole[..n]
            .iter()
            .zip(&split[..n])
            .map(|(a, b)| (a - b).abs())
            .fold(0.0_f32, f32::max);
        std::println!("{mode:?} 44.1k->48k: blocks differ by at most {worst:e}");
        assert!(worst < 1e-5, "{mode:?}: blocks differ by {worst}");
    }
}

#[test]
fn reports_the_input_not_yet_converted() {
    for mode in [Mode::Linear, Mode::Sinc64, Mode::Sinc768] {
        let mut rs = Resampler::new(mode, 1, 4096, 2.0);
        rs.set_feed_mode(true);
        rs.set_rates(44_100.0, 48_000.0);
        assert!(rs.current_latency().abs() < f64::EPSILON);
        let input = sine(440.0, 44_100.0, 10_000, 1);
        let mut out = vec![0.0; 8192];
        let (mut fed, mut made) = (0_usize, 0_usize);
        for chunk in input.chunks(700) {
            let slot = rs.prepare(chunk.len());
            assert_eq!(slot.len(), chunk.len());
            slot.copy_from_slice(chunk);
            made += rs.resample_out(&mut out, chunk.len(), 8192);
            fed += chunk.len();
            let unconverted = fed as f64 - made as f64 * rs.ratio();
            let reported = rs.current_latency() * 44_100.0;
            assert!(
                (reported - unconverted).abs() <= 1.0,
                "{mode:?}: reports {reported} frames, {unconverted} unconverted"
            );
        }
        // Sinc holds back about half its kernel (the loop stops a kernel
        // plus one short of the end, less the half-kernel pre-fill);
        // linear, a sample or two.
        let reported = rs.current_latency() * 44_100.0;
        let half = mode.settings().sinc_size as f64 / 2.0;
        std::println!("{mode:?}: {reported:.1} frames held");
        assert!(reported <= half + 3.0, "{mode:?}: {reported}");
    }
}

#[test]
fn linear_mode_is_plain_interpolation() {
    let input: Vec<f32> = (0..5_000)
        .map(|n| ((n * 7919) % 1000) as f32 / 1000.0 - 0.5)
        .collect();
    let mut rs = Resampler::new(Mode::Linear, 1, 8192, 2.0);
    rs.set_rates(44_100.0, 48_000.0);
    let ratio = rs.ratio();
    let slot = rs.prepare(4_000);
    let asked = slot.len();
    slot.copy_from_slice(&input[..asked]);
    let mut out = vec![0.0; 4_000];
    let made = rs.resample_out(&mut out, asked, 4_000);
    assert_eq!(made, 4_000);
    let mut pos = 0.0_f64;
    for (n, &got) in out.iter().enumerate() {
        let i = pos as usize;
        let f = pos - i as f64;
        let want = f64::from(input[i]) * (1.0 - f) + f64::from(input[i + 1]) * f;
        assert_eq!(got, want as f32, "frame {n}");
        pos += ratio;
    }
}

#[test]
fn point_mode_takes_the_earlier_sample() {
    let input: Vec<f32> = (0..1_000).map(|n| n as f32).collect();
    let mut rs = Resampler::new(Mode::Point, 1, 1024, 2.0);
    rs.set_rates(3.0, 4.0);
    let slot = rs.prepare(600);
    let asked = slot.len();
    slot.copy_from_slice(&input[..asked]);
    let mut out = vec![0.0; 600];
    assert_eq!(rs.resample_out(&mut out, asked, 600), 600);
    for (n, &got) in out.iter().enumerate() {
        assert_eq!(got, (n * 3 / 4) as f32);
    }
}

#[test]
fn a_flush_yields_every_valid_sample() {
    for mode in [
        Mode::Point,
        Mode::Linear,
        Mode::FastIir,
        Mode::Sinc16,
        Mode::Sinc64,
        Mode::Sinc512,
    ] {
        for (rate_in, rate_out) in [
            (44_100.0, 48_000.0),
            (48_000.0, 44_100.0),
            (48_000.0, 96_000.0),
        ] {
            let len = 10_007;
            let input = sine(997.0, rate_in, len, 2);
            let mut rs = Resampler::new(mode, 2, 1024, 2.0);
            rs.set_rates(rate_in, rate_out);
            let out = pull(&mut rs, &input, &[1024]);
            let frames = out.len() / 2;
            // Output n is the input at n × ratio: those before the input's
            // end are valid.
            let valid = (len as f64 / rs.ratio()).ceil() as usize;
            std::println!("{mode:?} {rate_in}->{rate_out}: {frames} of {valid}");
            assert!(
                frames.abs_diff(valid) <= 1,
                "{mode:?} {rate_in}->{rate_out}: {frames} of {valid}"
            );
            // And the last ones are still the sine, not the padding.
            if mode != Mode::Point && mode != Mode::FastIir {
                let x = channel(&out, 2, 0);
                let tail = frames - 200;
                let (amp, _, _) = fit(&x, 997.0, rate_out, tail - 2_000, tail);
                assert!(
                    db(amp / 0.5).abs() < 0.1,
                    "{mode:?}: tail gain {} dB",
                    db(amp / 0.5)
                );
            }
        }
    }
}

#[test]
fn reset_starts_again_from_silence() {
    let input = sine(440.0, 48_000.0, 4_000, 1);
    let mut rs = Resampler::new(Mode::Sinc64, 1, 1024, 2.0);
    rs.set_rates(48_000.0, 44_100.0);
    let first = pull(&mut rs, &input, &[256]);
    rs.reset(0.0);
    let second = pull(&mut rs, &input, &[256]);
    assert_eq!(first, second);
}

#[test]
fn requests_past_the_capacity_are_clamped() {
    let mut rs = Resampler::new(Mode::Sinc64, 2, 256, 1.0);
    rs.set_rates(48_000.0, 24_000.0);
    // Ratio 2 and 10 000 frames is far beyond the 256 at ratio 1 it was
    // made for: the request shrinks instead of growing the buffer.
    let asked = rs.prepare(10_000).len() / 2;
    assert!(asked < 1_000, "{asked}");
    let mut out = vec![0.0; 20_000];
    let made = rs.resample_out(&mut out, asked, 10_000);
    assert!(made > 0 && made < 10_000);
}

#[test]
fn iir_fast_modes_filter_above_the_ratio() {
    // Downsampling 2:1 with the IIR: 20 kHz (aliasing to 4 kHz) is cut well
    // below plain linear interpolation's level.
    let input = sine(20_000.0, 96_000.0, 48_000, 1);
    let level = |mode| {
        let mut rs = Resampler::new(mode, 1, 1024, 2.0);
        rs.set_rates(96_000.0, 48_000.0);
        let x = channel(&pull(&mut rs, &input, &[512]), 1, 0);
        (x[2_000..20_000].iter().map(|v| v * v).sum::<f64>() / 18_000.0).sqrt()
    };
    let (plain, iir, iir2) = (
        level(Mode::Linear),
        level(Mode::FastIir),
        level(Mode::FastIir2),
    );
    std::println!(
        "20 kHz at 96k->48k: linear {:.1} dB, IIR {:.1} dB, IIR2 {:.1} dB",
        db(plain),
        db(iir),
        db(iir2)
    );
    // One RBJ stage at a 0.693 × 24 kHz corner: about 5 dB each at 20 kHz.
    assert!(db(plain) - db(iir) > 4.0 && db(iir) - db(iir2) > 4.0);
}

#[test]
fn pending_input_says_where_the_next_output_plays() {
    // A ramp: each input frame is its own index, so an output's value is
    // the input position it played (linear and sinc alike, away from the
    // ends).
    for mode in [Mode::Linear, Mode::Sinc64] {
        let mut rs = Resampler::new(mode, 1, 512, 2.0);
        rs.set_rates(44_100.0 * 0.83, 44_100.0);
        let mut fed = 0_usize;
        let mut out = vec![0.0; 512];
        for _ in 0..20 {
            let next = fed as f64 - rs.pending_input();
            let slot = rs.prepare(256);
            let n = slot.len();
            for (k, s) in slot.iter_mut().enumerate() {
                *s = (fed + k) as f32;
            }
            fed += n;
            let made = rs.resample_out(&mut out, n, 256);
            assert!(made > 0);
            if next > 64.0 {
                assert!(
                    (f64::from(out[0]) - next).abs() < 0.01,
                    "{mode:?}: {} vs {next}",
                    out[0]
                );
            }
        }
    }
}

#[test]
fn a_cutoff_tolerance_keeps_the_table_through_a_wobble() {
    let input = sine(1_000.0, 48_000.0, 48_000, 1);
    let run = |tolerance: f64| {
        let mut rs = Resampler::new(Mode::Sinc64, 1, 512, 2.0);
        rs.set_cutoff_tolerance(tolerance);
        let mut out = Vec::new();
        let mut buf = vec![0.0; 512];
        let mut read = 0;
        for b in 0..80 {
            // 1.2× with a drift correction's wobble.
            let wobble = if b % 2 == 0 { 1.0 + 1e-6 } else { 1.0 - 1e-6 };
            rs.set_rates(48_000.0 * 1.2 * wobble, 48_000.0);
            let slot = rs.prepare(256);
            let n = slot.len();
            slot.copy_from_slice(&input[read..read + n]);
            read += n;
            let made = rs.resample_out(&mut buf, n, 256);
            out.extend_from_slice(&buf[..made]);
        }
        out
    };
    let (exact, tolerant) = (run(0.0), run(0.001));
    assert_eq!(exact.len(), tolerant.len());
    let worst = exact
        .iter()
        .zip(&tolerant)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);
    std::println!("a 1e-6 wobble's table kept: differs by {worst:e}");
    assert!(worst < 1e-5, "{worst}");
}
