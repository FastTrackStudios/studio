//! With the true-peak switch on, nothing the converter draws between the
//! samples passes the ceiling. Measured by a meter that shares nothing with
//! the limiter's detector: sixteen points a sample, 192 taps, a Kaiser
//! window. Signals whose peaks fall between samples, at three rates.

use std::f64::consts::PI;

use dsp_core::golden;
use dsp_core::golden::Golden;

use crate::limiter::{Limiter, Settings, true_peak};

const FRAMES: usize = 9_600;
const TAPS: usize = 192;
/// How far over the ceiling a peak may read, dB.
const ALLOWED: f64 = 0.1;

fn bessel(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    for k in 1..60 {
        term *= (x / (2.0 * f64::from(k))).powi(2);
        sum += term;
    }
    sum
}

/// The highest point of the curve through `x`, dB.
fn true_peak_db(x: &[f64]) -> f64 {
    let phases: Vec<Vec<f64>> = (1..16)
        .map(|phase| {
            (0..TAPS)
                .map(|tap| {
                    let at = tap as f64 - (TAPS / 2 - 1) as f64 - f64::from(phase) / 16.0;
                    let window = bessel(9.0 * (1.0 - (at / (TAPS / 2) as f64).powi(2)).max(0.0).sqrt()) / bessel(9.0);
                    (PI * at).sin() / (PI * at) * window
                })
                .collect()
        })
        .collect();
    let mut peak = x.iter().fold(0.0_f64, |peak, x| peak.max(x.abs()));
    for window in x.windows(TAPS) {
        for taps in &phases {
            peak = peak.max(taps.iter().zip(window).map(|(tap, x)| tap * x).sum::<f64>().abs());
        }
    }
    20.0 * peak.log10()
}

/// The same noise every time, -1 to 1.
fn noise(frames: usize) -> Vec<f64> {
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    (0..frames)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 11) as f64 / (1_u64 << 52) as f64 - 1.0
        })
        .collect()
}

/// `noise` with nothing above 20 kHz, as a recording has it.
fn recorded_noise(rate: f64) -> Vec<f64> {
    let cutoff = 20_000.0 / rate;
    let taps: Vec<f64> = (0..201)
        .map(|tap| {
            let at = f64::from(tap) - 100.0;
            let window = 0.08_f64.mul_add((PI * at / 50.0).cos(), 0.5_f64.mul_add((PI * at / 100.0).cos(), 0.42));
            window
                * if tap == 100 {
                    2.0 * cutoff
                } else {
                    (2.0 * PI * cutoff * at).sin() / (PI * at)
                }
        })
        .collect();
    noise(FRAMES + 200)
        .windows(201)
        .map(|window| window.iter().zip(&taps).map(|(x, tap)| x * tap).sum())
        .collect()
}

fn signals(rate: f64) -> Vec<(String, Vec<f64>)> {
    let mut all: Vec<(String, Vec<f64>)> = [0.25, 0.2, 0.33, 0.4, 0.1251, 1_000.0 / rate, 19_000.0 / rate]
        .into_iter()
        .map(|pitch| {
            let sine = (0..FRAMES).map(|n| (2.0 * PI).mul_add(pitch * n as f64, PI / 4.0).sin()).collect();
            (format!("a sine at {pitch:.4} of the rate"), sine)
        })
        .collect();
    let bursts = (0..FRAMES)
        .map(|n| match (n / 600 % 2, n % 4) {
            (0, 0 | 1) => 1.0,
            (0, _) => -1.0,
            _ => 0.01,
        })
        .collect();
    all.push(("bursts of pairs".into(), bursts));
    all.push(("white noise".into(), noise(FRAMES)));
    all.push(("noise up to 20 kHz".into(), recorded_noise(rate)));
    all
}

fn limited(sound: &[f64], rate: f64, settings: Settings) -> Vec<f64> {
    let mut limiter = Limiter::new(rate, settings);
    let (mut left, mut right) = (sound.to_vec(), sound.iter().map(|x| -0.5 * x).collect::<Vec<_>>());
    for (left, right) in left.chunks_mut(71).zip(right.chunks_mut(71)) {
        limiter.process(left, right);
    }
    left
}

#[test]
fn no_peak_between_samples_passes_the_ceiling() {
    let over: Vec<String> = std::thread::scope(|scope| {
        let runs: Vec<_> = [44_100.0, 48_000.0, 96_000.0]
            .into_iter()
            .map(|rate| {
                scope.spawn(move || {
                    let mut over = Vec::new();
                    let mut worst = f64::MIN;
                    for (name, sound) in signals(rate) {
                        for (input_db, character) in [(3.0, 0.0), (12.0, 0.4), (12.0, 1.0)] {
                            let ceiling_db = -1.0;
                            let settings = Settings {
                                input_db,
                                ceiling_db,
                                character,
                                true_peak: true,
                                ..Settings::default()
                            };
                            let by = true_peak_db(&limited(&sound, rate, settings)) - ceiling_db;
                            worst = worst.max(by);
                            if by > ALLOWED {
                                over.push(format!("{name}, {rate} Hz, {input_db} dB in, character {character}: {by:+.2} dB"));
                            }
                        }
                    }
                    println!("{rate} Hz: the worst is {worst:+.3} dB from the ceiling");
                    over
                })
            })
            .collect();
        runs.into_iter().flat_map(|run| run.join().expect("it ran")).collect()
    });
    assert!(over.is_empty(), "over the ceiling:\n{}", over.join("\n"));
}

#[test]
fn a_sound_under_the_ceiling_is_only_delayed() {
    let settings = Settings {
        character: 0.0,
        ceiling_db: 0.0,
        ..Settings::default()
    };
    let sound: Vec<f64> = noise(8_192).iter().map(|x| 0.2 * x).collect();
    let mut plain = Limiter::new(
        48_000.0,
        Settings {
            true_peak: false,
            ..settings
        },
    );
    let mut expected = sound.clone();
    plain.process(&mut expected, &mut sound.clone());
    let played = limited(&sound, 48_000.0, settings);
    assert_eq!(played[true_peak::LATENCY..], expected[..sound.len() - true_peak::LATENCY]);
    assert!(played[..true_peak::LATENCY].iter().all(|x| *x == 0.0));
}

#[test]
fn a_broken_sample_is_one_silent_sample() {
    let mut sound = vec![0.25; 24_000];
    sound[1_000] = f64::NAN;
    sound[1_500] = f64::INFINITY;
    let played = limited(&sound, 48_000.0, Settings::default());
    assert!(played.iter().all(|x| x.is_finite()));
    assert!(played[20_000..].iter().all(|x| *x > 0.2), "it plays on");
}

#[test]
fn the_switch_moves_the_delay_and_starts_from_silence() {
    let on = Settings::default();
    let off = Settings { true_peak: false, ..on };
    let mut limiter = Limiter::new(48_000.0, on);
    assert_eq!(limiter.latency(), true_peak::LATENCY);
    let (mut left, mut right) = (vec![0.5; 256], vec![0.5; 256]);
    limiter.process(&mut left, &mut right);
    limiter.set_settings(off);
    assert_eq!(limiter.latency(), 0);
    limiter.set_settings(on);
    let (mut left, mut right) = (vec![0.0; 256], vec![0.0; 256]);
    limiter.process(&mut left, &mut right);
    assert!(left.iter().chain(&right).all(|x| *x == 0.0), "an old sound came back");
}

/// Recorded from the limiter before the true-peak stage was there.
#[test]
fn switched_off_it_plays_what_it_always_played() {
    let g: Golden = golden!();
    for (name, character) in [("clip", 0.0), ("blend", 0.4)] {
        let settings = Settings {
            input_db: 9.0,
            ceiling_db: -1.0,
            release_ms: 80.0,
            character,
            true_peak: false,
        };
        let mut limiter = Limiter::new(48_000.0, settings);
        assert_eq!(limiter.latency(), 0);
        let (mut left, mut right) = (recorded_noise(48_000.0), noise(FRAMES));
        limiter.process(&mut left, &mut right);
        let bits = left.iter().chain(&right).fold(0xCBF2_9CE4_8422_2325_u64, |hash, x| {
            (hash ^ x.to_bits()).wrapping_mul(0x0100_0000_01B3)
        });
        println!("{name}: {bits:016x}");
        dsp_core::assert_golden!(g, &format!("limiter_sample_peak_{name}"), &left[..4_096]);
    }
}

/// What it costs. `cargo test -p dynamics-dsp --lib what_the_limiter_costs -- --ignored --nocapture`
#[test]
#[ignore = "manual CPU benchmark"]
fn what_the_limiter_costs() {
    const BLOCK: usize = 128;
    const BLOCKS: usize = 4_000;
    for (name, level) in [("quiet", 0.05), ("loud", 1.0)] {
        let sound: Vec<f64> = recorded_noise(48_000.0).iter().map(|x| x * level).collect();
        for true_peak in [false, true] {
            let mut limiter = Limiter::new(
                48_000.0,
                Settings {
                    input_db: 6.0,
                    true_peak,
                    ..Settings::default()
                },
            );
            let (mut left, mut right) = ([0.0; BLOCK], [0.0; BLOCK]);
            let mut times: Vec<f64> = (0..BLOCKS)
                .map(|n| {
                    let at = n * BLOCK % (FRAMES - 2 * BLOCK);
                    left.copy_from_slice(&sound[at..at + BLOCK]);
                    right.copy_from_slice(&sound[at + BLOCK..at + 2 * BLOCK]);
                    let started = std::time::Instant::now();
                    limiter.process(&mut left, &mut right);
                    std::hint::black_box((&left, &right));
                    started.elapsed().as_secs_f64() * 1e6
                })
                .collect();
            times.sort_by(f64::total_cmp);
            println!(
                "{name}, true peak {true_peak}: median {:.2} µs, 99 % {:.2} µs for {BLOCK} stereo frames",
                times[BLOCKS / 2],
                times[BLOCKS * 99 / 100]
            );
        }
    }
}

/// The panel's meter reads what the reference reads, a little under it at
/// the most, and never less than the samples.
#[test]
fn the_panels_meter_reads_the_peak_between_the_samples() {
    let meter = true_peak::Meter::default();
    for step in [0.25, 0.123, 0.31] {
        let x: Vec<f64> = (0..2_000).map(|n| 0.7 * (2.0 * PI * step * n as f64 + PI / 4.0).sin()).collect();
        let samples: Vec<f32> = x.iter().map(|x| *x as f32).collect();
        let read = f64::from(20.0 * meter.read(&samples).log10());
        assert!((read - true_peak_db(&x)).abs() < 0.15, "{step}: {read}");
    }
    let noisy = noise(2_000);
    let samples: Vec<f32> = noisy.iter().map(|x| *x as f32).collect();
    let read = f64::from(20.0 * meter.read(&samples).log10());
    assert!((read - true_peak_db(&noisy)).abs() < 0.6, "noise: {read}");
    assert_eq!(meter.read(&[0.0; 200]), 0.0);
}
