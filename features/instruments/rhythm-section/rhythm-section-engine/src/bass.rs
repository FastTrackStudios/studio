//! A bass guitar: each note a plucked string's partials, dying away, the
//! higher the faster. How loud each partial is comes from where the string is
//! plucked and where the pickup hears it; a harder pluck is a brighter one.

use std::f64::consts::{PI, TAU};

const PARTIALS: usize = 16;
/// Notes at once: the one sounding and those being damped under it.
const NOTES: usize = 4;
/// Where along the string it's plucked, and where the pickup is.
const PLUCK: f64 = 0.21;
const PICKUP: f64 = 0.13;
/// How long the lowest partial takes to die to a third, seconds.
const RINGS: f64 = 1.7;
/// How long a damped note takes to.
const DAMPED: f64 = 0.025;
/// How loud a full pluck is.
const LEVEL: f32 = 0.42;
/// Quieter than this, a note is over.
const SILENT: f32 = 1e-4;

/// One partial: a point going round and in, and how it's turned each frame.
#[derive(Clone, Copy, Default)]
struct Partial {
    at: (f32, f32),
    turn: (f32, f32),
}

#[derive(Clone, Copy, Default)]
struct Note {
    pitch: u8,
    partials: [Partial; PARTIALS],
    level: f32,
    damped: bool,
    /// Frames until it has rung out.
    left: u32,
}

pub struct Bass {
    rate: f64,
    notes: [Note; NOTES],
    next: usize,
    damping: f32,
}

impl Bass {
    pub fn new(rate: f64) -> Bass {
        Bass {
            rate,
            notes: [Note::default(); NOTES],
            next: 0,
            damping: (-1.0 / (DAMPED * rate)).exp() as f32,
        }
    }

    /// `pitch` plucked; what sounded is damped.
    pub fn pluck(&mut self, pitch: u8, velocity: u8) {
        for note in &mut self.notes {
            note.damped = true;
        }
        let hard = f64::from(velocity) / 127.0;
        let base = 440.0 * ((f64::from(pitch) - 69.0) / 12.0).exp2();
        let mut partials = [Partial::default(); PARTIALS];
        let mut sum = 0.0;
        for (partial, n) in partials.iter_mut().zip(1_u8..) {
            let n = f64::from(n);
            // A real string's are a little sharp.
            let hz = base * n * (1.0 + 0.00012 * n * n).sqrt();
            if hz > self.rate * 0.45 {
                break;
            }
            let loud = (PI * n * PLUCK).sin() * (PI * n * PICKUP).sin() / n * (-(n - 1.0) * (0.3 - 0.2 * hard)).exp();
            sum += loud.abs();
            let dies = (-(1.0 + 0.05 * n * n) / (RINGS * self.rate)).exp();
            let (sin, cos) = (TAU * hz / self.rate).sin_cos();
            *partial = Partial {
                at: (loud as f32, 0.0),
                turn: ((dies * cos) as f32, (dies * sin) as f32),
            };
        }
        self.notes[self.next] = Note {
            pitch,
            partials,
            level: LEVEL * hard as f32 / sum.max(1e-9) as f32,
            damped: false,
            left: (RINGS * 6.0 * self.rate) as u32,
        };
        self.next = (self.next + 1) % NOTES;
    }

    /// `pitch` let go.
    pub fn damp(&mut self, pitch: u8) {
        for note in self.notes.iter_mut().filter(|note| note.pitch == pitch) {
            note.damped = true;
        }
    }

    pub fn next(&mut self) -> f32 {
        let damping = self.damping;
        self.notes
            .iter_mut()
            .filter(|note| note.left > 0)
            .map(|note| {
                let mut sum = 0.0;
                for Partial { at: (x, y), turn } in &mut note.partials {
                    // Heard across the circle: every partial starts at nothing.
                    sum += *y;
                    (*x, *y) = (*x * turn.0 - *y * turn.1, *x * turn.1 + *y * turn.0);
                }
                let heard = sum * note.level;
                note.left -= 1;
                if note.damped {
                    note.level *= damping;
                    if note.level < SILENT {
                        note.left = 0;
                    }
                }
                heard
            })
            .sum()
    }
}
