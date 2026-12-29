//! What a panel draws of how the sound is bent: the curve every sample goes
//! through, how far along it the sound reaches now, and the harmonics that
//! makes. Worked out on the panel's thread from what the audio thread says
//! it plays.

use saturation::profiles::{Controls, Engine, PROFILES};
use saturation::{MAX_BANDS, STYLES};
use saturation_dsp::digital::DigitalStage;
use saturation_dsp::multiband::evaluate_style_transfer;
use saturation_dsp::preamp::ClassAPreamp;
use saturation_dsp::profiles::{apply, bluebox_params, deluxe_params};
use saturation_dsp::{bluebox, deluxe};
use std::f32::consts::TAU;

/// Points along a drawn curve, evenly from an input of -1 to 1.
pub const TRANSFER_POINTS: usize = 65;
/// The harmonics told: the second to the eighth.
pub const HARMONICS: usize = 7;
/// A harmonic this far under the tone reads as none, dB.
const HARMONIC_FLOOR_DB: f32 = -60.0;
/// Points kept of a curve, closer together towards silence.
const KEPT: usize = 257;
/// Points of the tone the harmonics are measured on.
const TONE: usize = 128;

/// One curve now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shape {
    /// Where an input of -1 to 1 comes out, evenly across. The furthest is 1:
    /// how much it is bent, not how loud it is.
    pub transfer: [f32; TRANSFER_POINTS],
    /// How far the sound reaches, 0 to 1, and where its lowest and highest
    /// come out on `transfer`.
    pub reach: [f32; 3],
    /// How loud each harmonic is beside the tone it's of, 0 (60 dB under it,
    /// or less) to 1.
    pub harmonics: [f32; HARMONICS],
}

impl Shape {
    /// Of nothing: straight, and silent.
    pub(crate) fn straight() -> Self {
        Self {
            transfer: std::array::from_fn(across),
            reach: [0.0; 3],
            harmonics: [0.0; HARMONICS],
        }
    }
}

/// The input at point `at` of a [`Shape::transfer`].
fn across(at: usize) -> f32 {
    2.0 * at as f32 / (TRANSFER_POINTS - 1) as f32 - 1.0
}

/// What decides a curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Law {
    /// The one circuit: its profile's number and its knobs.
    Circuit(usize, [f32; 7]),
    /// A band: its style's number, and its drive as its dynamics leave it.
    Band(usize, f32),
}

/// A law's curve, sampled, and kept until the law changes.
struct Curve {
    law: Option<Law>,
    kept: [f32; KEPT],
}

/// The input at kept point `at`.
fn warped(at: usize) -> f32 {
    let along = 2.0 * at as f32 / (KEPT - 1) as f32 - 1.0;
    along * along.abs()
}

impl Curve {
    fn follow(&mut self, law: Law) {
        if self.law == Some(law) {
            return;
        }
        self.kept = sampled(law);
        let furthest = self.kept.iter().fold(0.0_f32, |far, y| far.max(y.abs()));
        for y in &mut self.kept {
            *y = if furthest > 1e-9 { *y / furthest } else { 0.0 };
        }
        self.law = Some(law);
    }

    /// Where `x`, -1 to 1, comes out.
    fn at(&self, x: f32) -> f32 {
        let along = x.abs().min(1.0).sqrt().copysign(x);
        let at = (along + 1.0) * 0.5 * (KEPT - 1) as f32;
        let low = (at as usize).min(KEPT - 2);
        let (a, b) = (self.kept[low], self.kept[low + 1]);
        (at - low as f32).mul_add(b - a, a)
    }

    fn harmonics(&self, reach: f32) -> [f32; HARMONICS] {
        let turn = |at: usize| TAU * at as f32 / TONE as f32;
        let out: [f32; TONE] = std::array::from_fn(|at| self.at(reach * turn(at).sin()));
        let loud = |number: usize| {
            let (sin, cos) = out.iter().enumerate().fold((0.0, 0.0), |(sin, cos), (at, y)| {
                let (s, c) = turn(number * at % TONE).sin_cos();
                (y.mul_add(s, sin), y.mul_add(c, cos))
            });
            sin.hypot(cos)
        };
        let tone = loud(1);
        if tone < 1e-6 {
            return [0.0; HARMONICS];
        }
        std::array::from_fn(|at| {
            let db = 20.0 * (loud(at + 2) / tone).max(1e-9).log10();
            (1.0 - db / HARMONIC_FLOOR_DB).clamp(0.0, 1.0)
        })
    }
}

/// The curve `law` is, at each kept point.
fn sampled(law: Law) -> [f32; KEPT] {
    let each = |curve: &dyn Fn(f32) -> f32| {
        std::array::from_fn(|at| {
            let y = curve(warped(at));
            if y.is_finite() { y } else { 0.0 }
        })
    };
    match law {
        Law::Band(style, drive) => {
            let style = &STYLES[style.min(STYLES.len() - 1)];
            each(&|x| evaluate_style_transfer(style, drive, x))
        }
        Law::Circuit(profile, knobs) => {
            let profile = &PROFILES[profile.min(PROFILES.len() - 1)];
            let [drive, bias, sag, tilt, character_a, character_b, mix] = knobs;
            let controls = Controls {
                drive,
                bias,
                sag,
                tilt,
                character_a,
                character_b,
                mix,
            };
            match profile.engine {
                Engine::Preamp => {
                    // The curve has no memory: any rate gives the same one.
                    let (mut pre, mut digital) = (ClassAPreamp::new(48_000.0), DigitalStage::new());
                    apply(profile, &controls, &mut pre, &mut digital);
                    each(&|x| pre.transfer(x))
                }
                Engine::Deluxe | Engine::DeluxeParallel => {
                    let set = deluxe_params(&controls);
                    each(&|x| deluxe::static_curve(&set, f64::from(x)) as f32)
                }
                Engine::Bluebox { sat_freq, alt_tube } => {
                    let set = bluebox_params(&controls, sat_freq, alt_tube);
                    each(&|x| bluebox::static_curve(&set, f64::from(x)) as f32)
                }
            }
        }
    }
}

/// The circuit's curve and each band's, as last asked for.
pub(crate) struct Shapes([Curve; 1 + MAX_BANDS]);

impl Shapes {
    pub(crate) fn new() -> Self {
        Self(std::array::from_fn(|_| Curve {
            law: None,
            kept: [0.0; KEPT],
        }))
    }

    /// Curve number `at` as `law`, the sound reaching `reach` (linear).
    pub(crate) fn shape(&mut self, at: usize, law: Law, reach: f32) -> Shape {
        let curve = &mut self.0[at];
        curve.follow(law);
        let reach = if reach.is_finite() { reach.clamp(0.0, 1.0) } else { 1.0 };
        Shape {
            transfer: std::array::from_fn(|at| curve.at(across(at))),
            reach: [reach, curve.at(-reach), curve.at(reach)],
            harmonics: curve.harmonics(reach),
        }
    }
}
