//! A recording brought to another sample rate as it is loaded, by windowed
//! sinc: a cabinet's impulse response, a one-shot. Control side: it allocates.

use alloc::vec::Vec;

use crate::num::{count_to_f64, f64_to_index, narrow};

/// Zero crossings of the sinc kept each side.
const CROSSINGS: f64 = 24.0;

/// `samples` recorded at `from` Hz, as recorded at `to`: the same sound, as
/// long, at the same level. Itself when the rates are equal (or make no sense).
#[must_use]
pub fn resample(samples: Vec<f32>, from: f64, to: f64) -> Vec<f32> {
    if !differ(from, to) || samples.is_empty() {
        return samples;
    }
    let frames = f64_to_index(libm::ceil(count_to_f64(samples.len()) * to / from));
    (0..frames)
        .map(|n| narrow(value_at(&samples, count_to_f64(n) * from / to, cutoff(from, to))))
        .collect()
}

/// An impulse response measured at `from` Hz, for convolving at `to`: the
/// same filter, so the level is scaled by the rates (more taps, each
/// smaller), and nothing is delayed. What the sinc rings before the
/// response's first sample goes on that sample: dropped, a response that
/// starts at once would lose level (as it is, it gains under 1 dB at 10 kHz).
#[must_use]
pub fn resample_response(response: Vec<f32>, from: f64, to: f64) -> Vec<f32> {
    if !differ(from, to) || response.is_empty() {
        return response;
    }
    let cutoff = cutoff(from, to);
    let early: f64 = (1..=f64_to_index(libm::ceil(CROSSINGS / cutoff * to / from)))
        .map(|n| value_at(&response, -count_to_f64(n) * from / to, cutoff))
        .sum();
    let mut out = resample(response, from, to);
    if let Some(first) = out.first_mut() {
        *first += narrow(early);
    }
    let scale = narrow(from / to);
    out.iter_mut().for_each(|tap| *tap *= scale);
    out
}

fn differ(from: f64, to: f64) -> bool {
    from > 0.0 && to > 0.0 && from.is_finite() && to.is_finite() && (from - to).abs() > 0.5
}

/// The band kept, of the recording's own: all of it going up, what the new
/// rate holds going down.
fn cutoff(from: f64, to: f64) -> f64 {
    (to / from).min(1.0)
}

/// The recording between its samples, `at` (in samples, maybe before the first).
fn value_at(samples: &[f32], at: f64, cutoff: f64) -> f64 {
    let half = CROSSINGS / cutoff;
    let first = f64_to_index(libm::ceil(at - half).max(0.0));
    let end = f64_to_index((libm::floor(at + half) + 1.0).max(0.0)).min(samples.len());
    samples.get(first..end).map_or(0.0, |near| {
        near.iter()
            .enumerate()
            .map(|(i, sample)| f64::from(*sample) * kernel(at - count_to_f64(first.saturating_add(i)), cutoff, half))
            .sum()
    })
}

/// The sinc at `x` samples from its middle, under a Blackman window.
fn kernel(x: f64, cutoff: f64, half: f64) -> f64 {
    let turn = core::f64::consts::PI * x;
    let sinc = if x.abs() < 1e-9 { cutoff } else { libm::sin(turn * cutoff) / turn };
    let along = turn / half;
    sinc * (0.42 + 0.5 * libm::cos(along) + 0.08 * libm::cos(2.0 * along))
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    /// The response's level at `hz`, run at `rate`.
    fn level(response: &[f32], hz: f64, rate: f64) -> f64 {
        let (mut re, mut im) = (0.0, 0.0);
        for (n, tap) in response.iter().enumerate() {
            let turn = core::f64::consts::TAU * hz * count_to_f64(n) / rate;
            re += f64::from(*tap) * libm::cos(turn);
            im -= f64::from(*tap) * libm::sin(turn);
        }
        20.0 * libm::log10(libm::hypot(re, im))
    }

    /// A low-pass that starts at once, ringing at 2.5 kHz: a cabinet's shape.
    fn cabinet(rate: f64) -> Vec<f32> {
        (0..f64_to_index(rate * 0.02))
            .map(|n| {
                let t = count_to_f64(n) / rate;
                narrow(libm::exp(-t * 900.0) * libm::cos(core::f64::consts::TAU * 2_500.0 * t) * 9_000.0 / rate)
            })
            .collect()
    }

    #[test]
    fn a_response_is_the_same_filter_at_every_rate() {
        for (from, to) in [
            (44_100.0, 48_000.0),
            (48_000.0, 96_000.0),
            (96_000.0, 48_000.0),
            (48_000.0, 44_100.0),
        ] {
            let before = cabinet(from);
            let after = resample_response(before.clone(), from, to);
            for hz in [100.0, 400.0, 1_000.0, 2_500.0, 5_000.0, 10_000.0] {
                let (was, is) = (level(&before, hz, from), level(&after, hz, to));
                // One that starts at its loudest, as here, is off by the most.
                assert!((was - is).abs() < 1.0, "{from} to {to} at {hz} Hz: {was:.2} dB, then {is:.2}");
            }
        }
    }

    #[test]
    fn a_sound_keeps_its_pitch_and_level_and_equal_rates_change_nothing() {
        let sine = |rate: f64| -> Vec<f32> {
            (0..f64_to_index(rate / 10.0))
                .map(|n| narrow(libm::sin(core::f64::consts::TAU * 1_000.0 * count_to_f64(n) / rate)))
                .collect()
        };
        let there = resample(sine(44_100.0), 44_100.0, 48_000.0);
        assert_eq!(there.len(), 4_800);
        for (got, want) in there.iter().zip(sine(48_000.0)).skip(100).take(4_600) {
            assert!((got - want).abs() < 2e-3, "{got} is not {want}");
        }
        assert_eq!(resample(vec![1.0, 0.5], 48_000.0, 48_000.0), [1.0, 0.5]);
        assert_eq!(resample_response(vec![1.0, 0.5], 48_000.0, 48_000.0), [1.0, 0.5]);
    }
}
