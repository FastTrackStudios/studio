//! What each reverb Studio's songs use costs a 512-frame block, and whether
//! a change moved its output.
//!
//! `cargo run --release -p dsp --features reverb --example reverb_costs --
//! [--seconds S] [--bands] [--moving FRAMES] [--dump FILE | --compare FILE] [ALGORITHM | PROFILE...]`
//!
//! A name is one of the four algorithms below, or a profile's id
//! (`plate_224`); `profiles` is every one of them. The time is the CPU time
//! the thread ran for where the system says it (Linux), so a loaded machine
//! doesn't stretch it.
//!
//! Each algorithm runs as Signal's reverb block sets it up (its parameter
//! defaults, 25 % mix) over a stereo test signal: drum-like hits in bars of
//! playing and bars of silence, so the tail rings out into nothing as it
//! does between a song's sections. It prints the best µs a block of seven
//! runs after a warm-up. `--dump` writes every output (f64 LE); `--compare`
//! nulls a run against such a file: bit for bit, or the largest difference
//! in dB below the output's peak. `--bands` turns every decay band and
//! every post band on, for what a full panel costs, and prints the time one
//! parameter change takes with them. `--moving FRAMES` automates them
//! instead: every decay band's frequency and rate and the overall decay rate
//! move at every block of FRAMES, and it prints the mean and the worst
//! block (`profiles` is then every one that takes decay bands), each block
//! timed as its best of nine identical runs, so what the
//! rest of the machine does isn't in it.
// Ported as it was: style lint newer than the code.
#![allow(clippy::chunks_exact_to_as_chunks)]

use std::io::{Read, Write};
use std::time::Instant;

use dsp_core::audio::{AudioConfig, Processor as _};
use reverb::AlgorithmType;
use reverb_dsp::algorithm::DecayBand;
use reverb_dsp::chain::{PostEqBand, ReverbChain};

const SR: f64 = 48_000.0;
const BLOCK: usize = 512;

/// Hits for two bars, then two bars of silence, at 120 BPM.
fn signal(frames: usize, seed: u32) -> Vec<f64> {
    let mut s = seed;
    let mut noise = move || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        f64::from(s) / f64::from(u32::MAX) * 2.0 - 1.0
    };
    let beat = (SR * 0.5) as usize;
    let mut env = 0.0f64;
    let decay = (-1.0 / (0.06 * SR)).exp();
    (0..frames)
        .map(|i| {
            let bar = i / (4 * beat);
            let playing = bar % 4 < 2;
            if playing && i % (beat / 2) == 0 {
                env = 0.8;
            }
            env *= decay;
            if playing { env * noise() } else { 0.0 }
        })
        .collect()
}

/// Seconds this thread has run, where the system counts them.
fn cpu_seconds() -> Option<f64> {
    let stat = std::fs::read_to_string("/proc/thread-self/schedstat").ok()?;
    let ns: f64 = stat.split_whitespace().next()?.parse().ok()?;
    Some(ns * 1e-9)
}

fn chain((algo, variant): (AlgorithmType, usize), bands: bool) -> ReverbChain {
    let mut c = ReverbChain::new();
    c.set_algorithm_variant(algo, variant);
    c.update(AudioConfig {
        sample_rate: SR,
        max_buffer_size: BLOCK,
    });
    // Signal's reverb block defaults.
    c.params.decay = 0.5;
    c.params.size = 0.5;
    c.params.diffusion = 0.7;
    c.params.damping = 0.4;
    c.params.modulation = 0.2;
    c.params.tone = 0.0;
    c.predelay_ms = 10.0;
    c.mix = 0.25;
    c.width = 1.0;
    c.input_hp_freq = 20.0;
    c.input_lp_freq = 20_000.0;
    c.params.extra_a = 0.5;
    c.params.extra_b = 0.5;
    if bands {
        every_band(&mut c);
    }
    c.update_params();
    c.reset();
    c
}

/// Every decay band and every post band shaping, with 48 dB cuts at the ends.
fn every_band(c: &mut ReverbChain) {
    for (band, freq_hz) in c.params.decay_bands.iter_mut().zip([60.0, 125.0, 250.0, 500.0, 1e3, 2e3, 4e3, 8e3]) {
        *band = DecayBand {
            shape: 0,
            freq_hz,
            rate: 0.8,
            q: 1.0,
        };
    }
    let post = [(3, 80.0), (0, 200.0), (0, 600.0), (0, 1500.0), (0, 4000.0), (4, 12_000.0)];
    for (band, (shape, freq_hz)) in c.post_eq.iter_mut().zip(post) {
        *band = PostEqBand {
            shape,
            freq_hz,
            gain_db: -3.0,
            slope_db: 48,
            ..PostEqBand::default()
        };
    }
}

/// Best µs of a parameter change (a decay band's rate moving) of 200.
fn change_us(c: &mut ReverbChain) -> f64 {
    (0..200)
        .map(|i| {
            c.params.decay_bands[3].rate = if i % 2 == 0 { 0.7 } else { 0.8 };
            let start = Instant::now();
            c.update_params();
            start.elapsed().as_secs_f64() * 1e6
        })
        .fold(f64::INFINITY, f64::min)
}

/// Seconds of automation `moving` plays.
const MOVING_S: f64 = 4.0;

/// Every decay band's frequency and rate (a third to three times) and the
/// overall rate, where they are at `t` seconds.
fn automate(c: &mut ReverbChain, t: f64) {
    let swing = |hz: f64, phase: f64| (std::f64::consts::TAU * (hz * t + phase)).sin();
    for (k, band) in c.params.decay_bands.iter_mut().enumerate() {
        let k = k as f64;
        band.shape = if k == 0.0 {
            1
        } else if k == 7.0 {
            2
        } else {
            0
        };
        band.freq_hz = 60.0 * 2.0f64.powf(k + 0.5 * swing(0.7 + 0.1 * k, 0.1 * k));
        band.rate = 3.0f64.powf(swing(0.9 + 0.13 * k, 0.07 * k));
        band.q = 1.0;
    }
    c.decay_rate = 2.0f64.powf(swing(0.5, 0.0));
}

/// The mean and the worst block, µs, with everything about the decay moving
/// at every block.
fn moving_us(algo: (AlgorithmType, usize), block: usize, in_l: &[f64], in_r: &[f64]) -> (f64, f64) {
    let blocks = (MOVING_S * SR) as usize / block;
    let mut best = vec![f64::INFINITY; blocks];
    for _ in 0..9 {
        let mut c = chain(algo, true);
        for (k, best) in best.iter_mut().enumerate() {
            let at = k * block;
            let (mut l, mut r) = (in_l[at..at + block].to_vec(), in_r[at..at + block].to_vec());
            let start = Instant::now();
            automate(&mut c, at as f64 / SR);
            c.update_params();
            c.process(&mut l, &mut r);
            *best = best.min(start.elapsed().as_secs_f64() * 1e6);
            std::hint::black_box((l, r));
        }
    }
    (best.iter().sum::<f64>() / blocks as f64, best.iter().copied().fold(0.0, f64::max))
}

fn render(c: &mut ReverbChain, in_l: &[f64], in_r: &[f64]) -> (Vec<f64>, Vec<f64>) {
    let mut out_l = in_l.to_vec();
    let mut out_r = in_r.to_vec();
    for (l, r) in out_l.chunks_mut(BLOCK).zip(out_r.chunks_mut(BLOCK)) {
        c.process(l, r);
    }
    (out_l, out_r)
}

fn main() {
    let mut seconds = 20.0f64;
    let mut bands = false;
    let mut moving = None;
    let mut dump = None;
    let mut compare = None;
    let mut names = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--seconds" => seconds = args.next().unwrap().parse().unwrap(),
            "--bands" => bands = true,
            "--moving" => moving = Some(args.next().unwrap().parse::<usize>().unwrap()),
            "--dump" => dump = args.next(),
            "--compare" => compare = args.next(),
            _ => names.push(a.to_lowercase()),
        }
    }
    if names.is_empty() {
        names = ["room", "hall", "plate", "nonlinear"].map(String::from).to_vec();
    }
    if names == ["profiles"] {
        let moves = |p: &&reverb::profiles::Profile| moving.is_none() || p.decay_bands();
        names = reverb::profiles::PROFILES.iter().filter(moves).map(|p| p.id.to_string()).collect();
    }
    if moving.is_some() {
        seconds = MOVING_S;
    }
    let frames = (SR * seconds) as usize;
    let in_l = signal(frames, 1);
    let in_r = signal(frames, 7);
    let reference = compare.map(|p| {
        let mut bytes = Vec::new();
        std::fs::File::open(p).unwrap().read_to_end(&mut bytes).unwrap();
        bytes
            .chunks_exact(8)
            .map(|c| f64::from_le_bytes(c.try_into().unwrap()))
            .collect::<Vec<f64>>()
    });
    let mut dumped = Vec::new();
    let mut offset = 0;
    let blocks = frames.div_ceil(BLOCK) as f64;
    for name in &names {
        let algo = match name.as_str() {
            "room" => (AlgorithmType::Room, 0),
            "hall" => (AlgorithmType::Hall, 0),
            "plate" => (AlgorithmType::Plate, 0),
            other => match reverb::profiles::profile_by_id(other) {
                Some(p) => (p.algorithm, p.variant),
                None => panic!("unknown algorithm or profile {other}"),
            },
        };
        if let Some(block) = moving {
            let (mean, worst) = moving_us(algo, block, &in_l, &in_r);
            let share = 100.0 * worst / (block as f64 / SR * 1e6);
            println!("{name:<17} {mean:>8.1} µs mean {worst:>8.1} µs worst ({share:.0} % of the block's time)");
            continue;
        }
        // The output compared is a fresh chain's.
        let (out_l, out_r) = render(&mut chain(algo, bands), &in_l, &in_r);
        let mut times = Vec::new();
        for _ in 0..7 {
            let mut c = chain(algo, bands);
            let (start, cpu) = (Instant::now(), cpu_seconds());
            let out = render(&mut c, &in_l, &in_r);
            let ran = cpu.zip(cpu_seconds()).map(|(from, to)| to - from);
            times.push(ran.unwrap_or_else(|| start.elapsed().as_secs_f64()));
            std::hint::black_box(out);
        }
        times.sort_by(f64::total_cmp);
        let mut line = format!("{name:<17} {:>8.1} µs a block", times[0] * 1e6 / blocks);
        if bands {
            line += &format!("  {:>8.1} µs a change", change_us(&mut chain(algo, bands)));
        }
        let mine: Vec<f64> = out_l.iter().chain(&out_r).copied().collect();
        if let Some(r) = reference.as_ref() {
            let theirs = &r[offset..offset + mine.len()];
            let peak = theirs.iter().fold(0.0f64, |m, x| m.max(x.abs()));
            let (mut max, mut same) = (0.0f64, true);
            for (a, b) in mine.iter().zip(theirs) {
                same &= a.to_bits() == b.to_bits();
                max = max.max((a - b).abs());
            }
            line += &if same {
                "  bit for bit".to_string()
            } else {
                format!("  max diff {max:.3e} ({:.1} dB re peak)", 20.0 * (max.max(1e-300) / peak).log10())
            };
        }
        println!("{line}");
        offset += mine.len();
        dumped.extend(mine);
    }
    if let Some(p) = dump {
        let mut f = std::fs::File::create(p).unwrap();
        for x in dumped {
            f.write_all(&x.to_le_bytes()).unwrap();
        }
    }
}
