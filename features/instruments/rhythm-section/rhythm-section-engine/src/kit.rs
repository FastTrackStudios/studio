//! A small drum kit, each drum a sound worked out once: a kick and toms (a
//! tone falling to its pitch), a snare (its shell and its wires), a stick on
//! its rim, and cymbals (metal, with everything low taken out).

use std::f64::consts::{PI, TAU};

/// Strokes ringing at once; one more takes the place of the oldest.
const STROKES: usize = 32;
/// The end of every sound, faded, seconds.
const FADE: f64 = 0.005;

/// One drum: its sound, and how much of it goes to each side.
struct Drum {
    /// Its General MIDI note.
    note: u8,
    sound: Box<[f32]>,
    sides: (f32, f32),
}

/// A stroke ringing.
#[derive(Clone, Copy)]
struct Stroke {
    drum: usize,
    at: usize,
    level: f32,
}

pub struct Kit {
    drums: Vec<Drum>,
    strokes: [Option<Stroke>; STROKES],
}

impl Kit {
    pub fn new(rate: f64) -> Kit {
        // `level` at its loudest; `side` from -1, left, to 1, right.
        let drum = |note: u8, level: f64, side: f64, seconds: f64, sound: &mut dyn FnMut(f64) -> f64| {
            let frames = (seconds * rate) as usize;
            let raw: Vec<f64> = (0..frames)
                .map(|n| sound(n as f64 / rate) * ((frames - n) as f64 / (FADE * rate)).min(1.0))
                .collect();
            let peak = raw.iter().fold(1e-9_f64, |peak, sample| peak.max(sample.abs()));
            Drum {
                note,
                sound: raw.iter().map(|sample| (sample / peak) as f32).collect(),
                sides: ((level * (1.0 - side.max(0.0))) as f32, (level * (1.0 + side.min(0.0))) as f32),
            }
        };
        let mut hiss = Noise(0x9e37_79b9);
        let mut click = Noise(0x51f1_5e5d);
        let mut wires = HighPass::new(1_400.0, rate);
        let mut closed = Metal::new(7_000.0, rate);
        let mut ride = Metal::new(4_500.0, rate);
        let mut crash = Metal::new(2_600.0, rate);
        Kit {
            drums: vec![
                drum(36, 0.55, 0.0, 0.4, &mut |t| {
                    falling(t, 48.0, 120.0, 0.022) * dies(t, 0.11) + 0.12 * click.next() * dies(t, 0.003)
                }),
                drum(38, 0.36, 0.0, 0.3, &mut |t| {
                    let shell = (TAU * 186.0 * t).sin() * dies(t, 0.05) + 0.5 * (TAU * 332.0 * t).sin() * dies(t, 0.035);
                    0.7 * shell + wires.next(hiss.next()) * dies(t, 0.07)
                }),
                drum(37, 0.24, 0.0, 0.09, &mut |t| {
                    ((TAU * 1_720.0 * t).sin() + 0.6 * (TAU * 2_510.0 * t).sin()) * dies(t, 0.011) + 0.2 * hiss.next() * dies(t, 0.004)
                }),
                drum(42, 0.13, 0.3, 0.16, &mut |t| closed.next(t) * dies(t, 0.03)),
                drum(51, 0.15, -0.35, 1.1, &mut |t| {
                    ride.next(t) * (0.5 * dies(t, 0.05) + 0.3 * dies(t, 0.32)) + 0.25 * (TAU * 3_170.0 * t).sin() * dies(t, 0.12)
                }),
                drum(49, 0.24, -0.25, 1.9, &mut |t| {
                    crash.next(t) * (0.5 * dies(t, 0.08) + 0.5 * dies(t, 0.5))
                }),
                drum(48, 0.36, 0.2, 0.45, &mut |t| falling(t, 142.0, 60.0, 0.04) * dies(t, 0.13)),
                drum(43, 0.4, -0.2, 0.55, &mut |t| falling(t, 88.0, 45.0, 0.05) * dies(t, 0.17)),
            ],
            strokes: [None; STROKES],
        }
    }

    /// `note`'s drum struck; nothing for a note no drum has.
    pub fn strike(&mut self, note: u8, velocity: u8) {
        let Some(drum) = self.drums.iter().position(|drum| drum.note == note) else {
            return;
        };
        let level = (f32::from(velocity) / 127.0).powf(1.5);
        let oldest = |stroke: &Option<Stroke>| stroke.map_or(usize::MAX, |stroke| stroke.at);
        if let Some(slot) = self.strokes.iter_mut().max_by_key(|stroke| oldest(stroke)) {
            *slot = Some(Stroke { drum, at: 0, level });
        }
    }

    pub fn next(&mut self) -> (f32, f32) {
        let mut out = (0.0, 0.0);
        for slot in &mut self.strokes {
            let Some(stroke) = slot else { continue };
            let drum = &self.drums[stroke.drum];
            if let Some(sample) = drum.sound.get(stroke.at) {
                out.0 += sample * stroke.level * drum.sides.0;
                out.1 += sample * stroke.level * drum.sides.1;
                stroke.at += 1;
            } else {
                *slot = None;
            }
        }
        out
    }
}

/// What is left at `t` of what dies to a third in `seconds`.
fn dies(t: f64, seconds: f64) -> f64 {
    (-t / seconds).exp()
}

/// A tone at `t` that starts `above` over `hz` and falls to it.
fn falling(t: f64, hz: f64, above: f64, seconds: f64) -> f64 {
    (TAU * (hz * t + above * seconds * (1.0 - dies(t, seconds)))).sin()
}

/// Noise, the same every time.
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        f64::from(self.0) / f64::from(u32::MAX) * 2.0 - 1.0
    }
}

/// Everything under a pitch taken out, twelve decibels an octave.
struct HighPass {
    b: f64,
    a: (f64, f64, f64),
    x: (f64, f64),
    y: (f64, f64),
}

impl HighPass {
    fn new(hz: f64, rate: f64) -> HighPass {
        let (sin, cos) = (TAU * hz.min(rate * 0.4) / rate).sin_cos();
        let alpha = sin / 2.0_f64.sqrt();
        HighPass {
            b: (1.0 + cos) / 2.0,
            a: (1.0 + alpha, -2.0 * cos, 1.0 - alpha),
            x: (0.0, 0.0),
            y: (0.0, 0.0),
        }
    }

    fn next(&mut self, x: f64) -> f64 {
        let y = (self.b * (x - 2.0 * self.x.0 + self.x.1) - self.a.1 * self.y.0 - self.a.2 * self.y.1) / self.a.0;
        self.x = (x, self.x.0);
        self.y = (y, self.y.0);
        y
    }
}

/// A cymbal's ring: tones that agree on nothing, and hiss, thinned twice.
struct Metal {
    noise: Noise,
    thin: (HighPass, HighPass),
}

impl Metal {
    /// The tones of a struck plate, hertz: no two in tune.
    const TONES: [f64; 7] = [2_051.0, 3_044.0, 3_697.0, 5_223.0, 5_401.0, 7_990.0, 9_437.0];

    fn new(hz: f64, rate: f64) -> Metal {
        Metal {
            noise: Noise(0x2545_f491),
            thin: (HighPass::new(hz, rate), HighPass::new(hz, rate)),
        }
    }

    fn next(&mut self, t: f64) -> f64 {
        // Each tone wobbled by its neighbour, which fills in what is between.
        let ring: f64 = Self::TONES
            .iter()
            .zip(Self::TONES.iter().skip(1))
            .map(|(hz, by)| (TAU * hz * t + 1.8 * (TAU * by * 0.731 * t + PI / 3.0).sin()).sin())
            .sum();
        let heard = 0.22 * ring + 0.8 * self.noise.next();
        self.thin.1.next(self.thin.0.next(heard))
    }
}
