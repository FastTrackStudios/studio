//! The tuner: old Signal's pitch detection (the guitar rig's `session.rs`,
//! `detect_pitch` and `note_and_cents`), as it was. Normalized
//! autocorrelation down to the instrument's lowest note, an octave-error
//! guard (the shortest lag nearly as strong as the best) and parabolic
//! interpolation; one fix, the octave guard's first lag (see below).
//! Control side: it allocates.

use serde::{Deserialize, Serialize};

/// A five-string bass's low B is 31 Hz: the lowest the bass tuner hears.
pub const BASS_FLOOR_HZ: f32 = 27.0;

/// One reading. `active: false`: no usable signal (too quiet, or no
/// periodicity); the tuner shows it's listening.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct TunerReading {
    /// Signal present and pitch locked.
    pub active: bool,
    /// The fundamental, Hz.
    pub freq_hz: f32,
    /// The nearest note with its octave: "E1", "A#2".
    pub note: String,
    /// Cents from that note, −50..50 (negative: flat).
    pub cents: f32,
}

/// The reading of `samples` (mono, `rate` Hz), listening down to
/// `floor_hz`.
#[must_use]
pub fn read(samples: &[f32], rate: f32, floor_hz: f32) -> TunerReading {
    match detect_pitch(samples, rate, floor_hz) {
        Some(freq_hz) => {
            let (note, cents) = note_and_cents(freq_hz);
            TunerReading {
                active: true,
                freq_hz,
                note,
                cents,
            }
        }
        None => TunerReading::default(),
    }
}

/// The fundamental of `samples` (mono, `rate` Hz) between `floor_hz` and
/// 500 Hz; `None` too quiet or no lock.
#[must_use]
pub fn detect_pitch(samples: &[f32], rate: f32, floor_hz: f32) -> Option<f32> {
    let n = samples.len();
    if n < 2048 || rate <= 0.0 {
        return None;
    }
    let rms = (samples.iter().map(|s| s * s).sum::<f32>() / n as f32).sqrt();
    if rms < 0.003 {
        return None;
    }
    let mean = samples.iter().sum::<f32>() / n as f32;
    let buf: Vec<f32> = samples.iter().map(|s| s - mean).collect();
    let e0: f32 = buf.iter().map(|s| s * s).sum();
    if e0 <= f32::EPSILON {
        return None;
    }
    let min_lag = (rate / 500.0).floor().max(2.0) as usize;
    let max_lag = ((rate / floor_hz).ceil() as usize).min(n / 2);
    // The energy of the first `k` samples: what each lag's two stretches hold.
    // Against the whole window's, longer lags would score less for being
    // shorter, and a low string's peak lean sharp.
    let mut energy = vec![0.0f64; n + 1];
    for (i, s) in buf.iter().enumerate() {
        energy[i + 1] = energy[i] + f64::from(s * s);
    }
    let acf = |lag: usize| -> f32 {
        let both = (energy[n - lag] * (energy[n] - energy[lag])).sqrt() as f32;
        if both <= f32::EPSILON {
            return 0.0;
        }
        let mut ac = 0.0f32;
        for i in 0..(n - lag) {
            ac += buf[i] * buf[i + lag];
        }
        ac / both
    };
    let mut best_lag = 0usize;
    let mut best = 0.0f32;
    let mut norms = vec![0.0f32; max_lag + 2];
    for (lag, slot) in norms.iter_mut().enumerate().take(max_lag).skip(min_lag) {
        let v = acf(lag);
        *slot = v;
        if v > best {
            best = v;
            best_lag = lag;
        }
    }
    if best < 0.5 || best_lag == 0 {
        return None;
    }
    // The true period is the shortest lag nearly as strong as the best
    // (the peaks repeat at every multiple of it); local peaks only, each
    // with both neighbours measured. (Old Signal began at `min_lag`, whose
    // unmeasured neighbour is 0: a low bass note, still correlated there,
    // read four octaves up. Fixed here.)
    let mut lag = best_lag;
    for l in (min_lag + 1)..best_lag {
        if norms[l] >= 0.85 * best && norms[l] >= norms[l - 1] && norms[l] >= norms[l + 1] {
            lag = l;
            break;
        }
    }
    let (ym1, y0, yp1) = (acf(lag - 1), norms[lag].max(acf(lag)), acf(lag + 1));
    let denom = 2.0f32.mul_add(-y0, ym1) + yp1;
    let delta = if denom.abs() > f32::EPSILON {
        (0.5 * (ym1 - yp1) / denom).clamp(-0.5, 0.5)
    } else {
        0.0
    };
    Some(rate / (lag as f32 + delta))
}

/// The nearest note's name with its octave, and the distance in cents.
#[must_use]
pub fn note_and_cents(freq: f32) -> (String, f32) {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    let midi = 12.0f32.mul_add((freq / 440.0).log2(), 69.0);
    let nearest = midi.round();
    let cents = ((midi - nearest) * 100.0).clamp(-50.0, 50.0);
    let n = nearest as i32;
    let name = NAMES[n.rem_euclid(12) as usize];
    let octave = n / 12 - 1;
    (format!("{name}{octave}"), cents)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bass string: a sawtooth-ish tone with harmonics, `hz` at 48 kHz.
    fn string(hz: f32, frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|n| {
                let t = n as f32 / 48_000.0;
                (1..6)
                    .map(|k| (std::f32::consts::TAU * hz * k as f32 * t).sin() * 0.3 / k as f32)
                    .sum()
            })
            .collect()
    }

    #[test]
    fn each_open_string_of_a_five_string_bass_reads_as_its_note() {
        for (hz, note) in [(30.87, "B0"), (41.20, "E1"), (55.0, "A1"), (73.42, "D2"), (98.0, "G2")] {
            let reading = read(&string(hz, 8192), 48_000.0, BASS_FLOOR_HZ);
            assert!(reading.active, "{note}: no lock");
            assert_eq!(reading.note, note, "{hz} Hz read as {}", reading.note);
            assert!(reading.cents.abs() < 3.0, "{note}: {} cents", reading.cents);
        }
    }

    /// A string rung down to little but its fundamental, at either rate.
    #[test]
    fn a_pure_low_string_reads_in_tune() {
        for rate in [44_100.0f32, 48_000.0, 96_000.0] {
            for (hz, note) in [(41.203f32, "E1"), (82.407, "E2"), (110.0, "A2")] {
                let tone: Vec<f32> = (0..8_192)
                    .map(|n| 0.3 * (std::f64::consts::TAU * f64::from(hz) * f64::from(n) / f64::from(rate)).sin() as f32)
                    .collect();
                let reading = read(&tone, rate, BASS_FLOOR_HZ);
                assert!(reading.active, "{hz} Hz at {rate} isn't read");
                assert_eq!(reading.note, note, "{hz} Hz at {rate}");
                assert!(reading.cents.abs() < 1.5, "{hz} Hz at {rate}: {} {}", reading.note, reading.cents);
            }
        }
    }

    #[test]
    fn a_flat_string_reads_flat_and_silence_reads_nothing() {
        let flat = 41.20 * 2f32.powf(-20.0 / 1200.0);
        let reading = read(&string(flat, 8192), 48_000.0, BASS_FLOOR_HZ);
        assert_eq!(reading.note, "E1");
        assert!((reading.cents + 20.0).abs() < 3.0, "{} cents", reading.cents);
        assert!(!read(&vec![0.0; 8192], 48_000.0, BASS_FLOOR_HZ).active);
        assert!(!read(&string(41.2, 1000), 48_000.0, BASS_FLOOR_HZ).active, "too short");
    }
}
