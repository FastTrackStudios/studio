//! A made-up voice whose pitch is known exactly: a pulse at every period
//! through three resonances (the formants of an "ah"), with noise for
//! consonants and silence between.

use std::f64::consts::TAU;

pub const RATE: f64 = 48_000.0;
/// The resonances: frequency and width, in Hz.
pub const FORMANTS: [(f64, f64); 3] = [(700.0, 90.0), (1220.0, 110.0), (2600.0, 160.0)];

/// Something sung or not, for so many seconds.
#[derive(Clone, Copy)]
pub enum Part {
    /// A held pitch (MIDI), with vibrato (semitones either way at 5.5 Hz)
    /// and a drift from flat to sharp over its length (semitones).
    Sing {
        pitch: f64,
        vibrato: f64,
        drift: f64,
        seconds: f64,
    },
    /// From wherever the voice is to a pitch.
    Glide {
        to: f64,
        seconds: f64,
    },
    Hiss {
        seconds: f64,
    },
    Rest {
        seconds: f64,
    },
}

pub fn hold(pitch: f64, seconds: f64) -> Part {
    Part::Sing {
        pitch,
        vibrato: 0.0,
        drift: 0.0,
        seconds,
    }
}

pub struct Sung {
    pub samples: Vec<f32>,
    /// The pitch at every sample; NaN where nothing's sung.
    pub pitch: Vec<f64>,
}

pub fn sing(parts: &[Part]) -> Sung {
    sing_with(parts, 1.0)
}

/// [`sing`] with the formants `size` times as high.
pub fn sing_with(parts: &[Part], size: f64) -> Sung {
    let (mut pulses, mut noise, mut pitch) = (Vec::new(), Vec::new(), Vec::new());
    let (mut phase, mut now, mut seed) = (0.0, 60.0, 1u32);
    let mut hiss = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        f64::from(seed) / f64::from(u32::MAX) - 0.5
    };
    for part in parts {
        let (Part::Sing { seconds, .. } | Part::Glide { seconds, .. } | Part::Hiss { seconds } | Part::Rest { seconds }) = *part;
        let count = (seconds * RATE) as usize;
        let from = now;
        for n in 0..count {
            let along = n as f64 / count as f64;
            let sung = match *part {
                Part::Sing { pitch, vibrato, drift, .. } => {
                    Some(pitch + vibrato * (TAU * 5.5 * n as f64 / RATE).sin() + drift * (along - 0.5))
                }
                Part::Glide { to, .. } => Some(from + (to - from) * along),
                Part::Hiss { .. } | Part::Rest { .. } => None,
            };
            // A pulse between two samples is shared by them, so its place is
            // exact; it's eased in and out over 15 ms.
            let edge = (n.min(count - n) as f64 / (0.015 * RATE)).min(1.0);
            let level = if matches!(part, Part::Sing { .. }) { edge.max(0.3) } else { 1.0 };
            pulses.push(0.0);
            if let Some(sung) = sung {
                now = sung;
                let step = super::to_hz(sung) / RATE;
                phase += step;
                if phase >= 1.0 {
                    phase -= 1.0;
                    let late = phase / step;
                    let last = pulses.len() - 1;
                    pulses[last] += (1.0 - late) * level;
                    if last > 0 {
                        pulses[last - 1] += late * level;
                    }
                }
            }
            noise.push(match part {
                Part::Hiss { .. } => hiss() * 0.15 * edge,
                Part::Rest { .. } | Part::Sing { .. } | Part::Glide { .. } => hiss() * 2e-4,
            });
            pitch.push(sung.unwrap_or(f64::NAN));
        }
    }
    let mut out = pulses;
    for (hz, width) in FORMANTS {
        resonate(&mut out, hz * size, width * size);
    }
    let peak = out.iter().fold(1e-9f64, |peak, x| peak.max(x.abs()));
    let samples = out.iter().zip(&noise).map(|(x, noise)| (x / peak * 0.5 + noise) as f32).collect();
    Sung { samples, pitch }
}

fn resonate(samples: &mut [f64], hz: f64, width: f64) {
    let radius = (-core::f64::consts::PI * width / RATE).exp();
    let (a, b) = (2.0 * radius * (TAU * hz / RATE).cos(), -radius * radius);
    let (mut one, mut two) = (0.0, 0.0);
    for x in samples {
        let y = *x * (1.0 - radius) + a * one + b * two;
        (two, one) = (one, y);
        *x = y;
    }
}
