//! The tail a panel is told of ([`crate::tail`]) is the tail that plays:
//! each profile's decay time per frequency, worked out from its loop,
//! against the decay measured in the same bands of its impulse response.
//!
//! `cargo test --release -p reverb-dsp tail -- --nocapture` prints the
//! table.

use dsp_core::audio::biquad::{Biquad, FilterType};
use dsp_core::audio::{AudioConfig, Processor as _};
use reverb::AlgorithmType;
use reverb::profiles::{PROFILES, Profile};

use crate::ReverbChain;
use crate::algorithm::DecayBand;
use crate::primitives::loop_eq::{biquad_response, parallel_t60, unit_delay};
use crate::spectra::bin_hz;
use crate::tail::{Tail, measured_overall, measured_t60};

const RATE: f64 = 48_000.0;
const BANDS_HZ: [f64; 8] = [63.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0];

fn chain(profile: &Profile, set: impl Fn(&mut ReverbChain)) -> ReverbChain {
    let mut chain = ReverbChain::new();
    chain.set_algorithm_variant(profile.algorithm, profile.variant);
    chain.mix = 1.0;
    // Where it is measured, its LFOs barely move.
    chain.params.modulation = 0.2;
    if profile.algorithm == AlgorithmType::Magneto {
        // Its pre-delay is its feedback.
        chain.predelay_ms = 80.0;
    }
    set(&mut chain);
    chain.update(AudioConfig {
        sample_rate: RATE,
        max_buffer_size: 512,
    });
    chain.reset();
    chain
}

/// `chain`'s response to an impulse (`seconds` long). Swell needs a sound to
/// swell on: a second of noise, the tail taken from its end.
fn response(chain: &mut ReverbChain, seconds: f64) -> [Vec<f64>; 2] {
    let n = dsp_core::num::f64_to_index(seconds * RATE);
    let lead = if chain.algorithm_type() == AlgorithmType::Swell {
        48_000
    } else {
        1
    };
    let mut noise = dsp_core::audio::prng::XorShift32::new(0x1234_5678);
    let mut left: Vec<f64> = (0..n + lead)
        .map(|k| match k {
            0 if lead == 1 => 1.0,
            k if lead > 1 && k < lead => noise.next_bipolar(),
            _ => 0.0,
        })
        .collect();
    let mut right = left.clone();
    for (l, r) in left.chunks_mut(512).zip(right.chunks_mut(512)) {
        chain.process(l, r);
    }
    [left.split_off(lead - 1), right.split_off(lead - 1)]
}

struct Row {
    errors: Vec<(f64, f64, f64)>,
    overall: (f64, f64),
}

fn compare(profile: &Profile, set: impl Fn(&mut ReverbChain)) -> Row {
    let mut chain = chain(profile, set);
    let tail = chain.tail();
    let longest = tail.seconds.iter().fold(0.0_f32, |t, s| t.max(*s));
    let [left, right] = response(&mut chain, f64::from(longest.clamp(1.0, 40.0)) * 0.9 + 0.5);
    let errors = BANDS_HZ
        .iter()
        .filter_map(|&hz| Some((hz, read_like_a_band(&tail, hz), measured_t60(&left, &right, RATE, hz)?)))
        .collect();
    Row {
        errors,
        overall: (f64::from(tail.overall), measured_overall(&left, &right, RATE).unwrap_or(f64::NAN)),
    }
}

/// What the measurement would read around `hz` if every frequency rang for
/// exactly what the curve says: a band-pass lets its neighbours through,
/// and where they ring longer they are what is left.
fn read_like_a_band(tail: &Tail, hz: f64) -> f64 {
    let mut band = Biquad::new();
    band.set(FilterType::Bandpass, hz, 1.4, RATE);
    parallel_t60(tail.seconds.iter().enumerate().map(|(k, s)| {
        let f = bin_hz(k);
        let through = biquad_response(&band, unit_delay(f, RATE)).norm_sqr();
        // Both passes of the band-pass; an impulse has as much energy in
        // every Hz, and the bins are log-spaced.
        (f64::from(*s), through * through * f)
    }))
}

fn percent(said: f64, played: f64) -> f64 {
    (said / played - 1.0) * 100.0
}

fn print(what: &str, row: &Row) {
    let cells: Vec<String> = row
        .errors
        .iter()
        .map(|(_, said, played)| format!("{said:5.2}/{played:5.2} {:+4.0}%", percent(*said, *played)))
        .collect();
    println!(
        "{what:<28} {}  | all {:5.2}/{:5.2} {:+4.0}%",
        cells.join("  "),
        row.overall.0,
        row.overall.1,
        percent(row.overall.0, row.overall.1)
    );
}

/// How far (±%) the bands from 125 Hz up may be from what is measured, by
/// how well each engine's loop can be worked out; the figures measured are
/// in `spec/decay-over-frequency.md`.
fn within(profile: &Profile) -> f64 {
    match profile.id {
        "hall_concert" | "hall_cathedral" | "swell" | "velvet" | "ir" | "plate_progenitor" | "plate_224" | "magneto" => 10.0,
        "hall_arena" | "bloom" | "plate_classic" => 16.0,
        "random" | "freeverb" | "spring_classic" | "spring_vintage" | "cloud" | "room_chamber" => 22.0,
        // The pitch-shifted ladder is followed as power, not note by note.
        "shimmer" => 42.0,
        _ => 35.0,
    }
}

/// Every band's error is inside [`within`].
fn assert_close(what: &str, profile: &Profile, row: &Row) {
    for (hz, said, played) in row.errors.iter().filter(|(hz, ..)| *hz > 100.0) {
        let off = percent(*said, *played);
        assert!(
            off.abs() <= within(profile),
            "{what} at {hz} Hz: said {said:.2} s, played {played:.2} s ({off:+.0} %)"
        );
    }
}

fn looped() -> impl Iterator<Item = &'static Profile> {
    PROFILES.iter().filter(|p| p.decay_bands())
}

#[test]
fn it_is_what_each_space_measures() {
    for profile in PROFILES {
        for decay in [0.3, 0.5, 0.7] {
            let row = compare(profile, |c| c.params.decay = decay);
            let what = format!("{} {decay}", profile.id);
            print(&what, &row);
            // A window and a handful of reflections have no decay to draw a
            // slope through; their length is what is told.
            if !matches!(profile.algorithm, AlgorithmType::NonLinear | AlgorithmType::Reflections) {
                assert_close(&what, profile, &row);
            }
        }
    }
}

#[test]
fn it_follows_the_decay_bands() {
    let bands = [
        (
            "bell 1k x0.5",
            DecayBand {
                shape: 0,
                freq_hz: 1000.0,
                rate: 0.5,
                q: 1.0,
            },
        ),
        (
            "bell 1k x2",
            DecayBand {
                shape: 0,
                freq_hz: 1000.0,
                rate: 2.0,
                q: 1.0,
            },
        ),
        (
            "low shelf 300 x0.5",
            DecayBand {
                shape: 1,
                freq_hz: 300.0,
                rate: 0.5,
                q: 0.7,
            },
        ),
        (
            "high shelf 2k x2",
            DecayBand {
                shape: 2,
                freq_hz: 2000.0,
                rate: 2.0,
                q: 0.7,
            },
        ),
    ];
    for profile in looped() {
        for (name, band) in bands {
            let row = compare(profile, |c| {
                c.params.decay = 0.5;
                c.params.decay_bands[0] = band;
            });
            let what = format!("{} {name}", profile.id);
            print(&what, &row);
            assert_close(&what, profile, &row);
        }
    }
}

/// Every band at four times the tail, on every looped engine at its longest:
/// it rings, and it never grows.
#[test]
fn the_longest_bands_never_run_away() {
    for profile in looped() {
        let mut chain = chain(profile, |c| {
            c.params.decay = 0.9;
            for (band, hz) in c
                .params
                .decay_bands
                .iter_mut()
                .zip([80.0, 160.0, 320.0, 640.0, 1280.0, 2560.0, 5120.0, 10_240.0])
            {
                *band = DecayBand {
                    shape: 0,
                    freq_hz: hz,
                    rate: 4.0,
                    q: 0.7,
                };
            }
        });
        let mut noise = dsp_core::audio::prng::XorShift32::new(0x51ab_1234);
        let mut power_of = |chain: &mut ReverbChain, seconds: usize, level: f64| -> f64 {
            let mut left: Vec<f64> = (0..seconds * 48_000).map(|_| noise.next_bipolar() * level).collect();
            let mut right = left.clone();
            for (l, r) in left.chunks_mut(512).zip(right.chunks_mut(512)) {
                chain.process(l, r);
            }
            let tail = left.len() - 48_000;
            left.iter().zip(&right).skip(tail).map(|(l, r)| l.mul_add(*l, r * r)).sum::<f64>() / 48_000.0
        };
        power_of(&mut chain, 4, 0.1);
        let early = power_of(&mut chain, 2, 0.0);
        let late = power_of(&mut chain, 10, 0.0);
        println!("{:<18} {early:.2e} -> {late:.2e}", profile.id);
        assert!(
            late.is_finite() && late <= early * 1.05,
            "{} grew from {early:.2e} to {late:.2e}",
            profile.id
        );
    }
}
