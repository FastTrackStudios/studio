//! The phaser: a chain of first-order allpass filters against the sound that
//! goes into it, their frequency swept evenly in octaves.
//!
//! Every pair of allpasses turns the phase half a turn further, which is one
//! notch. What is fed back goes through the same filters in the same sample
//! (solved, not delayed), so a notch stays where the arithmetic has it at any
//! feedback and any rate, and the picture can draw it from [`warped`] and
//! [`notch`] alone.

#![deny(clippy::disallowed_methods)]

use std::f64::consts::{PI, TAU};

use dsp_core::audio::{AudioConfig, Processor};
use dsp_core::modulation::tempo::TransportInfo;

use crate::chorus::chain::leaning;
use crate::chorus::dsp::Smooth;
use crate::chorus::engine::Moment;

/// The most notches it has.
pub const NOTCHES: usize = 4;
/// How far the sweep goes either way at full depth, octaves.
pub const OCTAVES: f64 = 2.0;
/// The most that is fed back. The peaks it leaves are 8 dB high.
pub const MOST_FED_BACK: f64 = 0.9;
/// The filters' frequency is worked out anew this often, and glides between.
const STEP: usize = 16;

/// How far into the cycle the right side is ahead, at `width`: half a cycle
/// at the most, where one side goes up while the other goes down.
#[must_use]
pub fn apart(width: f64) -> f64 {
    0.5 * width
}

/// The filters' frequency, `phase` cycles into the sweep.
#[must_use]
pub fn swept(centre_hz: f64, depth: f64, phase: f64) -> f64 {
    centre_hz * (OCTAVES * depth * (phase * TAU).sin()).exp2()
}

/// `hz` as the filters have it at `rate`, where the top is squeezed under
/// half the rate.
#[must_use]
pub fn warped(hz: f64, rate: f64) -> f64 {
    (PI * (hz / rate).clamp(1.0e-5, 0.49)).tan()
}

/// Where notch `n` (from 0, the lowest) of `notches` is, Hz, the filters
/// standing at `filters_hz`.
#[must_use]
pub fn notch(n: usize, notches: usize, filters_hz: f64, rate: f64) -> f64 {
    let turn = (2 * n + 1) as f64 * PI / (4 * notches) as f64;
    (warped(filters_hz, rate) * turn.tan()).atan() * rate / PI
}

/// What brings the level back to where it was at `feedback`.
#[must_use]
pub fn makeup(feedback: f64) -> f64 {
    crate::chorus::engine::feedback_makeup(feedback)
}

/// One side's allpasses.
#[derive(Clone, Copy, Default)]
struct Side {
    held: [f64; 2 * NOTCHES],
    /// The filters' coefficient, and how it goes on from sample to sample.
    at: f64,
    glide: f64,
}

impl Side {
    /// Glide to the filters standing at `hz` by the next step.
    fn aim(&mut self, hz: f64, rate: f64) {
        self.glide = (Self::coefficient(hz, rate) - self.at) / STEP as f64;
    }

    fn coefficient(hz: f64, rate: f64) -> f64 {
        let t = warped(hz, rate);
        (t - 1.0) / (t + 1.0)
    }

    /// `x` with its notches in it.
    fn tick(&mut self, x: f64, notches: usize, feedback: f64) -> f64 {
        self.at += self.glide;
        let a = self.at;
        let held = &mut self.held[..2 * notches.min(NOTCHES)];
        // The filters' output is this much of what goes in, and what they
        // hold: solved for what goes in with that output in it.
        let (through, kept) = held
            .iter()
            .fold((1.0, 0.0), |(through, kept), s| (through * a, f64::mul_add(kept, a, *s)));
        let into = (x + feedback * kept) / (1.0 - feedback * through);
        let mut y = into;
        for s in held {
            let out = y.mul_add(a, *s);
            *s = y - a * out;
            y = out;
        }
        0.5 * (into + y)
    }

    fn settle(&mut self) {
        for s in &mut self.held {
            if s.abs() < 1.0e-20 {
                *s = 0.0;
            }
        }
    }
}

/// The stereo phaser.
pub struct PhaserChain {
    pub rate_hz: f64,
    /// How many quarter notes one cycle lasts, in time with the transport;
    /// `None` runs at [`Self::rate_hz`].
    pub cycle_quarters: Option<f64>,
    /// 0 to 1: how far it sweeps, how much comes round again, how far the
    /// sides are apart, how much of it is heard.
    pub depth: f64,
    pub feedback: f64,
    pub width: f64,
    pub mix: f64,
    /// The middle of the sweep.
    pub centre_hz: f64,
    /// 1 to [`NOTCHES`].
    pub notches: usize,

    transport: TransportInfo,
    rate: f64,
    phase: f64,
    /// How many notches there are while [`Self::notches`] is on its way: the
    /// effect goes out, changes, and comes back.
    playing: usize,
    sides: [Side; 2],
    /// Samples until the filters' frequency is worked out anew.
    next: usize,
    makeup: f64,
    glides: Glides,
    primed: bool,
}

/// Every control on its way to where it's set.
struct Glides {
    rate: Smooth,
    depth: Smooth,
    feedback: Smooth,
    width: Smooth,
    /// In octaves, as it is heard.
    centre: Smooth,
    mix: Smooth,
}

impl PhaserChain {
    #[must_use]
    pub fn new() -> Self {
        let mut chain = Self {
            rate_hz: 0.4,
            cycle_quarters: None,
            depth: 0.6,
            feedback: 0.0,
            width: 0.3,
            mix: 1.0,
            centre_hz: 700.0,
            notches: 2,
            transport: TransportInfo::default(),
            rate: 48_000.0,
            phase: 0.0,
            playing: 2,
            sides: [Side::default(); 2],
            next: 0,
            makeup: 1.0,
            glides: Glides {
                rate: Smooth::new(0.4),
                depth: Smooth::new(0.6),
                feedback: Smooth::new(0.0),
                width: Smooth::new(0.3),
                centre: Smooth::new(700.0f64.log2()),
                mix: Smooth::new(1.0),
            },
            primed: false,
        };
        chain.set_times();
        chain
    }

    fn set_times(&mut self) {
        let Glides {
            rate,
            depth,
            feedback,
            width,
            centre,
            mix,
        } = &mut self.glides;
        for glide in [rate, depth, feedback, width, centre] {
            glide.set_time(40.0, self.rate);
        }
        mix.set_time(6.0, self.rate);
    }

    /// Where the transport is on the next block's first frame.
    pub const fn set_transport(&mut self, transport: TransportInfo) {
        self.transport = transport;
    }

    /// Where its sweep stands: the left side's place in the cycle.
    #[must_use]
    pub const fn moment(&self) -> Moment {
        Moment {
            phase: self.phase,
            slow: 0.0,
        }
    }

    /// The filters' frequency on either side `cycles` from now, the controls
    /// where they have got to.
    fn filters_hz(&self, cycles: f64) -> [f64; 2] {
        let at = self.phase + cycles;
        [at, at + apart(self.glides.width.value)].map(|at| swept(self.glides.centre.value.exp2(), self.glides.depth.value, at))
    }
}

impl Default for PhaserChain {
    fn default() -> Self {
        Self::new()
    }
}

impl Processor for PhaserChain {
    fn reset(&mut self) {
        self.sides = [Side::default(); 2];
        self.phase = 0.0;
        self.next = 0;
        self.primed = false;
    }

    fn update(&mut self, config: AudioConfig) {
        self.rate = config.sample_rate.max(1.0);
        self.set_times();
        self.reset();
    }

    fn process(&mut self, left: &mut [f64], right: &mut [f64]) {
        let rate_hz = leaning(self.rate_hz, self.cycle_quarters, self.transport, self.phase).clamp(0.0, 40.0);
        let depth = self.depth.clamp(0.0, 1.0);
        let feedback = self.feedback.clamp(0.0, MOST_FED_BACK);
        let width = self.width.clamp(0.0, 1.0);
        let centre = self.centre_hz.clamp(20.0, 8_000.0).log2();
        let mix = self.mix.clamp(0.0, 1.0);
        let notches = self.notches.clamp(1, NOTCHES);

        if !self.primed {
            // A fresh chain starts where its controls are.
            self.glides.rate.value = rate_hz;
            self.glides.depth.value = depth;
            self.glides.feedback.value = feedback;
            self.glides.width.value = width;
            self.glides.centre.value = centre;
            self.glides.mix.value = mix;
            self.playing = notches;
            let hz = self.filters_hz(0.0);
            for (side, hz) in self.sides.iter_mut().zip(hz) {
                side.at = Side::coefficient(hz, self.rate);
            }
            self.primed = true;
        }

        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            self.glides.depth.tick(depth);
            self.glides.width.tick(width);
            self.glides.centre.tick(centre);
            let feedback = self.glides.feedback.tick(feedback);
            // Another number of notches would step what is heard.
            let wet = self.glides.mix.tick(if self.playing == notches { mix } else { 0.0 });
            if self.playing != notches && wet < 1.0e-3 {
                self.playing = notches;
            }
            let turn = self.glides.rate.tick(rate_hz) / self.rate;
            if self.next == 0 {
                self.next = STEP;
                self.makeup = makeup(feedback);
                let hz = self.filters_hz(turn * STEP as f64);
                for (side, hz) in self.sides.iter_mut().zip(hz) {
                    side.aim(hz, self.rate);
                    side.settle();
                }
            }
            self.next -= 1;
            self.phase += turn;
            self.phase -= self.phase.floor();
            for (side, sample) in self.sides.iter_mut().zip([l, r]) {
                let phased = self.makeup * side.tick(*sample, self.playing, feedback);
                *sample += wet * (phased - *sample);
            }
        }
    }
}

#[cfg(test)]
mod tests;
