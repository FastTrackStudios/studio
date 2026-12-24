use crate::{Aim, Corrector, Settings};
use voice::{Part, RATE, Sung, hold, sing, sing_with};

/// The made-up voice the note editor's engine is tested with.
#[path = "../../vocal-tuning-dsp/src/tests/voice.rs"]
mod voice;

fn to_hz(pitch: f64) -> f64 {
    440.0 * 2f64.powf((pitch - 69.0) / 12.0)
}

const EVERY: [bool; 12] = [true; 12];
const C_MAJOR: [bool; 12] = [true, false, true, false, true, true, false, true, false, true, false, true];

const AT_ONCE: Settings = Settings {
    aim: Aim {
        notes: EVERY,
        speed: 0.0,
        humanise: 0.0,
        vibrato: 0.0,
        amount: 1.0,
        reference: 440.0,
    },
    formant: 0.0,
    lowest: 100.0,
    low_latency: false,
};

fn at_speed(speed: f64) -> Settings {
    Settings {
        aim: Aim { speed, ..AT_ONCE.aim },
        ..AT_ONCE
    }
}

/// What comes out, its delay taken off.
fn corrected(settings: Settings, sung: &Sung) -> Vec<f32> {
    let mut corrector = Corrector::new(RATE, settings);
    let late = corrector.latency() as usize;
    let rest = std::iter::repeat_n(&0.0, late);
    let out: Vec<f32> = sung.samples.iter().chain(rest).map(|&x| corrector.process([x, x])[0]).collect();
    out[late..].to_vec()
}

/// The pitch around a moment, near one that's expected: where the sound is
/// most like itself. Nothing of the detector's is used.
fn pitch(samples: &[f32], seconds: f64, near: f64) -> f64 {
    let period = RATE / to_hz(near);
    let (at, half) = ((seconds * RATE) as usize, 960.max(period as usize * 2));
    let like = |lag: usize| {
        let (a, b) = (&samples[at - half..at + half], &samples[at - half + lag..at + half + lag]);
        let sum = |x: &[f32], y: &[f32]| x.iter().zip(y).map(|(x, y)| f64::from(*x) * f64::from(*y)).sum::<f64>();
        sum(a, b) / (sum(a, a) * sum(b, b)).sqrt().max(1e-12)
    };
    let best = ((period * 0.9) as usize..=(period * 1.1) as usize)
        .max_by(|a, b| like(*a).total_cmp(&like(*b)))
        .unwrap();
    let (a, b, c) = (like(best - 1), like(best), like(best + 1));
    let lag = best as f64 + 0.5 * (a - c) / (a - 2.0 * b + c);
    69.0 + 12.0 * (RATE / lag / 440.0).log2()
}

/// The furthest the pitch is from `note` between two moments, in cents.
fn furthest(samples: &[f32], (from, to): (f64, f64), note: f64) -> f64 {
    let steps = ((to - from) / 0.02) as usize;
    (0..=steps)
        .map(|n| (pitch(samples, from + 0.02 * n as f64, note) - note).abs() * 100.0)
        .fold(0.0, f64::max)
}

#[test]
fn a_held_note_lands_on_the_note_whoever_sings() {
    for (note, lowest) in [(41.0, 65.0), (57.0, 100.0), (69.0, 100.0), (81.0, 170.0)] {
        for low_latency in [false, true] {
            let sung = sing(&[Part::Rest { seconds: 0.1 }, hold(note - 0.35, 0.6), Part::Rest { seconds: 0.1 }]);
            let out = corrected(
                Settings {
                    lowest,
                    low_latency,
                    ..AT_ONCE
                },
                &sung,
            );
            let off = furthest(&out, (0.25, 0.6), note);
            assert!(off < 1.0, "{note}, low latency {low_latency}: {off:.2} cents off");
        }
    }
}

#[test]
fn at_once_flattens_a_vibrato_and_slowly_leaves_it() {
    let sung = sing(&[
        Part::Rest { seconds: 0.1 },
        Part::Sing {
            pitch: 57.1,
            vibrato: 0.3,
            drift: 0.0,
            seconds: 1.2,
        },
        Part::Rest { seconds: 0.1 },
    ]);
    let hard = furthest(&corrected(AT_ONCE, &sung), (0.4, 1.1), 57.0);
    assert!(hard < 2.0, "{hard:.1} cents");
    let slow = furthest(&corrected(at_speed(0.3), &sung), (0.4, 1.1), 57.0);
    assert!((20.0..38.0).contains(&slow), "{slow:.1} cents: the singer's 30, about the note");
    let held = Settings {
        aim: Aim {
            humanise: 1.0,
            speed: 0.01,
            ..AT_ONCE.aim
        },
        ..AT_ONCE
    };
    let humanised = furthest(&corrected(held, &sung), (0.6, 1.1), 57.0);
    assert!(humanised > 15.0, "{humanised:.1} cents: a held note keeps its own movement");
}

#[test]
fn a_vibrato_is_kept_while_its_note_is_put_right() {
    let sung = sing(&[
        Part::Rest { seconds: 0.1 },
        Part::Sing {
            pitch: 57.35,
            vibrato: 0.3,
            drift: 0.0,
            seconds: 1.4,
        },
        Part::Rest { seconds: 0.1 },
    ]);
    let kept = Settings {
        aim: Aim {
            vibrato: 1.0,
            ..AT_ONCE.aim
        },
        ..AT_ONCE
    };
    let out = corrected(kept, &sung);
    let places: Vec<f64> = (0..45)
        .map(|n| (pitch(&out, 0.55 + 0.02 * f64::from(n), 57.0) - 57.0) * 100.0)
        .collect();
    let (low, high) = places
        .iter()
        .fold((f64::MAX, f64::MIN), |(low, high), &at| (low.min(at), high.max(at)));
    assert!(
        (48.0..66.0).contains(&(high - low)),
        "{low:.0} to {high:.0} cents: the singer's 60 wide"
    );
    assert!((high + low).abs() / 2.0 < 5.0, "{low:.0} to {high:.0} cents: about the note");
}

#[test]
fn a_melody_goes_to_the_keys_notes() {
    let sung = sing(&[
        hold(60.3, 0.4),
        Part::Glide { to: 63.8, seconds: 0.06 },
        hold(63.8, 0.4),
        Part::Hiss { seconds: 0.1 },
        hold(68.7, 0.4),
        Part::Rest { seconds: 0.1 },
    ]);
    let out = corrected(
        Settings {
            aim: Aim {
                notes: C_MAJOR,
                ..AT_ONCE.aim
            },
            ..AT_ONCE
        },
        &sung,
    );
    for (span, note) in [((0.15, 0.32), 60.0), ((0.6, 0.78), 64.0), ((1.12, 1.28), 69.0)] {
        let off = furthest(&out, span, note);
        assert!(off < 1.5, "{note}: {off:.2} cents off");
    }
}

#[test]
fn what_isnt_sung_goes_through_as_it_is() {
    let sung = sing(&[Part::Hiss { seconds: 0.3 }, Part::Rest { seconds: 0.2 }]);
    for low_latency in [false, true] {
        assert_eq!(corrected(Settings { low_latency, ..AT_ONCE }, &sung), sung.samples);
    }
}

/// A voice's level at one frequency, in dB.
fn level(samples: &[f32], hz: f64) -> f64 {
    let (mut re, mut im) = (0.0, 0.0);
    for (n, x) in samples.iter().enumerate() {
        let window = 0.5 - 0.5 * (std::f64::consts::TAU * n as f64 / samples.len() as f64).cos();
        let (s, c) = (std::f64::consts::TAU * hz * n as f64 / RATE).sin_cos();
        re += f64::from(*x) * window * c;
        im += f64::from(*x) * window * s;
    }
    10.0 * (re * re + im * im).log10()
}

/// How differently two voices on one note are coloured: their partials'
/// levels up to 3 kHz side by side, in dB, all of it louder or softer aside.
fn unlike(a: &[f32], b: &[f32], note: f64) -> f64 {
    let middle = |x: &[f32]| x[(0.3 * RATE) as usize..(0.7 * RATE) as usize].to_vec();
    let (a, b, hz) = (middle(a), middle(b), to_hz(note));
    let apart: Vec<f64> = (1..=(3_000.0 / hz) as usize)
        .map(|n| level(&a, hz * n as f64) - level(&b, hz * n as f64))
        .collect();
    let mean = apart.iter().sum::<f64>() / apart.len() as f64;
    (apart.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / apart.len() as f64).sqrt()
}

#[test]
fn the_voices_colour_stays_and_moves_when_asked() {
    let flat = sing(&[hold(44.6, 0.8)]);
    let (as_is, higher) = (sing(&[hold(45.0, 0.8)]), sing_with(&[hold(45.0, 0.8)], 2f64.powf(3.0 / 12.0)));
    let kept = corrected(Settings { lowest: 65.0, ..AT_ONCE }, &flat);
    let off = unlike(&kept, &as_is.samples, 45.0);
    assert!(off < 1.5, "{off:.1} dB from the same voice on the note");
    let moved = corrected(
        Settings {
            lowest: 65.0,
            formant: 3.0,
            ..AT_ONCE
        },
        &flat,
    );
    let (off, unmoved) = (unlike(&moved, &higher.samples, 45.0), unlike(&kept, &higher.samples, 45.0));
    assert!(off < unmoved / 2.0, "{off:.1} dB from a smaller singer, {unmoved:.1} before");
}

#[test]
fn a_new_setting_while_it_sings_is_heard_without_a_click() {
    let sung = sing(&[hold(56.7, 1.0)]);
    let steepest = |samples: &[f32]| samples.windows(3).map(|w| (w[0] - 2.0 * w[1] + w[2]).abs()).fold(0.0, f32::max);
    let mut corrector = Corrector::new(RATE, AT_ONCE);
    let out: Vec<f32> = sung
        .samples
        .iter()
        .enumerate()
        .map(|(n, &x)| {
            if n % 4_800 == 0 {
                let formant = (n / 4_800 % 3) as f64 - 1.0;
                corrector.set(Settings {
                    aim: Aim {
                        notes: if n % 9_600 == 0 { C_MAJOR } else { EVERY },
                        ..AT_ONCE.aim
                    },
                    formant,
                    ..AT_ONCE
                });
            }
            corrector.process([x, x])[0]
        })
        .collect();
    assert!(
        steepest(&out) < steepest(&sung.samples) * 1.5,
        "{} from {}",
        steepest(&out),
        steepest(&sung.samples)
    );
}
