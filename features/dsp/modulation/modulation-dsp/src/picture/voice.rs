//! One voice of a delay circuit: where it reads the line, and who hears it.

use std::f64::consts::TAU;

use modulation::profiles::Circuit;
use modulation::{EffectType, EngineType};

use crate::chorus::classic::{drift_hz, sweep, taps};
use crate::chorus::dsp::rounded_tri;
use crate::chorus::engine::{EffectRanges, Frame, JunoVoice, Moment, ORBIT_TURN, juno_start, legacy_depth};
use crate::profiles::Settings;

/// The path a voice's LFO takes.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Path {
    /// A triangle, its corners rounded (0: a sine).
    Rounded(f64),
    /// The Juno's sharp one, from this place in its cycle.
    Triangle(f64),
    /// An ellipse this flat, turning slowly.
    Orbit(f64),
}

/// One voice.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Voice {
    /// How loud each side hears it (the wet, before the mix).
    pub left: f64,
    pub right: f64,
    /// Its place in the LFO's cycle.
    offset: f64,
    centre_ms: f64,
    /// Either way from the centre: ms, or octaves.
    swing: f64,
    octaves: bool,
    /// How much the centre drifts (a share of it), and where in its cycle.
    drift: (f64, f64),
    path: Path,
    /// How often its LFO and its slower movement come round, Hz.
    rates: (f64, f64),
}

/// The voices of `s` at `rate_hz` that can be heard.
pub(super) fn of(s: &Settings, rate_hz: f64) -> Vec<Voice> {
    let Circuit::Delay { engine, effect } = s.circuit else {
        return Vec::new();
    };
    match engine {
        EngineType::Cubic | EngineType::Bbd | EngineType::Tape | EngineType::Orbit | EngineType::Juno => bank(s, engine, effect, rate_hz),
        EngineType::Ce2 | EngineType::Dimension | EngineType::Clone | EngineType::TriChorus | EngineType::Scf | EngineType::Julia => {
            classic(s, engine, effect, rate_hz)
        }
    }
}

fn classic(s: &Settings, engine: EngineType, effect: EffectType, rate_hz: f64) -> Vec<Voice> {
    let frame = Frame {
        rate_hz,
        depth: s.depth,
        feedback: s.feedback,
        color: s.colour,
        width: s.width,
        effect,
        voices: s.voices,
    };
    let sweep = sweep(engine, &frame);
    taps(engine, &frame)
        .into_iter()
        .filter(|tap| tap.left.max(tap.right) > 0.02)
        .map(|tap| Voice {
            left: tap.left,
            right: tap.right,
            offset: tap.offset,
            centre_ms: sweep.centre_ms * tap.centre,
            swing: if sweep.octaves { sweep.swing } else { sweep.swing * 1000.0 },
            octaves: sweep.octaves,
            drift: (tap.drift, tap.drift_offset),
            path: Path::Rounded(sweep.shape_r),
            rates: (rate_hz, if tap.drift > 0.0 { drift_hz(rate_hz) } else { 0.0 }),
        })
        .collect()
}

/// The original five: as many voices a side as asked for, the right side's a
/// quarter of a cycle on. A vibrato is one voice to both.
fn bank(s: &Settings, engine: EngineType, effect: EffectType, rate_hz: f64) -> Vec<Voice> {
    let depth = legacy_depth(engine, effect, s.depth, rate_hz);
    let swing = effect.max_depth_ms() * depth;
    let voice = |offset: f64, left: f64, right: f64| {
        let (centre_ms, swing, path) = match engine {
            EngineType::Juno => {
                let line = JunoVoice::DELAY_MS * if effect == EffectType::Flanger { 0.3 } else { 1.0 };
                (0.4 * line, 0.3 * line * depth, Path::Triangle(juno_start(offset)))
            }
            EngineType::Orbit => (effect.base_delay_ms(), 0.7 * swing, Path::Orbit(0.8f64.mul_add(-s.colour, 1.0))),
            _ => (effect.base_delay_ms(), swing, Path::Rounded(0.0)),
        };
        Voice {
            left,
            right,
            offset,
            centre_ms,
            swing,
            octaves: false,
            drift: (0.0, 0.0),
            path,
            rates: (rate_hz, if engine == EngineType::Orbit { ORBIT_TURN * rate_hz } else { 0.0 }),
        }
    };
    if effect == EffectType::Vibrato {
        return vec![voice(0.0, 1.0, 1.0)];
    }
    let count = s.voices.clamp(1, super::LINES / 2);
    let (near, far) = (0.5 * (1.0 + s.width), 0.5 * (1.0 - s.width));
    let loud = (count as f64).sqrt().recip();
    (0..count)
        .map(|i| voice(i as f64 * 0.25, near * loud, far * loud))
        .chain((0..count).map(|i| voice((i as f64).mul_add(0.25, 0.25), far * loud, near * loud)))
        .collect()
}

impl Voice {
    /// Where it stands between the sides, -1 to 1.
    #[must_use]
    pub fn pan(&self) -> f64 {
        (self.right - self.left) / (self.right + self.left).max(1.0e-6)
    }

    /// How loud it is, 0 to 1.
    #[must_use]
    pub fn gain(&self) -> f64 {
        self.left.hypot(self.right).min(1.0)
    }

    /// The delay it reads at, ms.
    #[must_use]
    pub fn delay_ms(&self, at: Moment) -> f64 {
        let lfo = match self.path {
            Path::Rounded(r) => rounded_tri(at.phase + self.offset, r),
            Path::Triangle(start) => {
                let place = (at.phase + start).rem_euclid(1.0);
                if place < 0.5 {
                    place.mul_add(4.0, -1.0)
                } else {
                    place.mul_add(-4.0, 3.0)
                }
            }
            Path::Orbit(flat) => {
                let (y, x) = ((at.phase + self.offset) * TAU).sin_cos();
                let (sin, cos) = (at.slow * TAU).sin_cos();
                y.mul_add(cos, flat * x * sin)
            }
        };
        let (drift, place) = self.drift;
        let centre = self.centre_ms * drift.mul_add(((at.slow + place) * TAU).sin(), 1.0);
        if self.octaves {
            centre * (self.swing * lfo).exp2()
        } else {
            self.swing.mul_add(lfo, centre)
        }
    }

    /// How far its moving delay bends the pitch, in cents: a delay growing
    /// by a share of a second each second plays that share slower.
    #[must_use]
    pub fn cents(&self, at: Moment) -> f64 {
        // This much of an LFO cycle either way, and as long of the slower one.
        const STEP: f64 = 1.0e-4;
        let (rate, slow) = self.rates;
        let near = |step: f64| {
            self.delay_ms(Moment {
                phase: at.phase + step,
                slow: at.slow + step * slow / rate,
            })
        };
        let slope = (near(STEP) - near(-STEP)) / (2.0 * STEP) * rate / 1000.0;
        1200.0 * (1.0 - slope).max(0.2).log2()
    }

    /// The comb's tooth number `tooth` (from 1), Hz: where the voice comes
    /// back in step with the dry sound.
    #[must_use]
    pub fn tooth(&self, tooth: usize, at: Moment) -> f64 {
        1000.0 * tooth as f64 / self.delay_ms(at).max(0.02)
    }

    /// How far either way it swings, ms.
    #[must_use]
    pub fn swing_ms(&self) -> f64 {
        if self.octaves {
            0.5 * self.centre_ms * (self.swing.exp2() - (-self.swing).exp2())
        } else {
            self.swing
        }
    }

    /// The most it bends the pitch over a cycle, cents.
    #[must_use]
    pub fn reach_cents(&self, slow: f64) -> f64 {
        (0..64)
            .map(|i| {
                self.cents(Moment {
                    phase: f64::from(i) / 64.0,
                    slow,
                })
                .abs()
            })
            .fold(0.0, f64::max)
    }
}
