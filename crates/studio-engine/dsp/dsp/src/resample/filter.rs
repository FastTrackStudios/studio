// An altered Rust port of WDL's resample.cpp (`WDL_Resampler_Filter`), by
// FastTrack Studios; not the original software.
// Copyright (C) 2010 and later Cockos Incorporated. Licensed under the zlib
// terms reproduced in full in `mod.rs` (or the LGPL v2 or later).

//! The IIR pre/post filter of the non-sinc modes: `filter_count` cascaded
//! RBJ low-pass biquads per channel, faded in and out as the ratio crosses 1.
// `suboptimal_flops` fires only where `std` provides `mul_add`.
#![allow(clippy::suboptimal_flops, reason = "WDL's sums, kept as written")]

use alloc::vec;
use alloc::vec::Vec;
use core::f64::consts::PI;

use dsp_core::num::{count_to_f64, narrow};

/// `m_state`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// −1: never applied.
    Unset,
    /// 0: passing through (or about to fade in).
    Idle,
    /// 1: filtering.
    Active,
}

/// `WDL_Resampler_Filter`.
#[derive(Clone, Debug)]
pub(super) struct PrePostFilter {
    fpos: f64,
    a1: f64,
    a2: f64,
    b0: f64,
    b1: f64,
    b2: f64,
    /// Four values per stage per channel, channel-major.
    hist: Vec<f64>,
    stages: usize,
    state: State,
}

impl PrePostFilter {
    pub(super) fn new(stages: usize, channels: usize) -> Self {
        Self {
            fpos: -1.0,
            a1: 0.0,
            a2: 0.0,
            b0: 0.0,
            b1: 0.0,
            b2: 0.0,
            hist: vec![0.0; stages.saturating_mul(4).saturating_mul(channels)],
            stages,
            state: State::Unset,
        }
    }

    pub(super) fn reset(&mut self) {
        self.hist.fill(0.0);
        self.state = State::Unset;
    }

    /// `setParms`: `fpos` is the rate ratio the filter guards (1 or above
    /// passes through), `fpos2` the corner as a fraction of it, `q` its Q.
    #[expect(
        clippy::float_cmp,
        reason = "WDL's test: 1.0 exactly is the pass-through"
    )]
    pub(super) fn set_parms(&mut self, fpos: f64, fpos2: f64, q: f64) {
        let fpos = if fpos < 1.0 {
            // If the initial state is close to Nyquist, fade in (in case
            // this resampler was newly activated on varispeed media).
            if self.state == State::Unset && fpos >= 0.97 {
                self.state = State::Idle;
            }
            fpos * fpos2
        } else {
            1.0
        };

        if (fpos - self.fpos).abs() < 0.000_001 {
            return;
        }
        self.fpos = fpos;

        let pos = (if fpos == 1.0 { fpos2 } else { fpos }) * PI;
        let cpos = libm::cos(pos);
        let spos = libm::sin(pos);
        let alpha = spos / (2.0 * q);
        let sc = 1.0 / (1.0 + alpha);
        self.b1 = (1.0 - cpos) * sc;
        self.b0 = self.b1 * 0.5;
        self.b2 = self.b0;
        self.a1 = -2.0 * cpos * sc;
        self.a2 = (1.0 - alpha) * sc;
    }

    /// `ApplyBuffer`: filters `buf` (interleaved, `nch` channels) in place.
    pub(super) fn apply(&mut self, buf: &mut [f32], nch: usize) {
        let frames = buf.len().checked_div(nch).unwrap_or(0);
        if frames == 0 {
            return;
        }
        let dv = 1.0 / count_to_f64(frames);
        let fade = match self.state {
            State::Idle => {
                if self.fpos >= 1.0 {
                    return;
                }
                self.state = State::Active;
                Some((0.0, dv))
            }
            _ if self.fpos >= 1.0 => {
                let was_active = self.state == State::Active;
                self.state = State::Idle;
                if !was_active {
                    return;
                }
                Some((1.0, -dv))
            }
            _ => {
                self.state = State::Active;
                None
            }
        };

        let coeffs = Coeffs {
            b0: self.b0,
            b1: self.b1,
            b2: self.b2,
            a1: self.a1,
            a2: self.a2,
        };
        let mut hists = self.hist.as_chunks_mut::<4>().0.iter_mut();
        for ch in 0..nch {
            for _ in 0..self.stages {
                let Some(hist) = hists.next() else {
                    return;
                };
                let samples = buf.iter_mut().skip(ch).step_by(nch);
                coeffs.run(samples, hist, fade);
            }
        }
    }
}

/// One biquad's coefficients.
#[derive(Clone, Copy)]
struct Coeffs {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

impl Coeffs {
    /// `ApplyIIR`, or `ApplyIIRFade` from `v0` by `dv` a sample: the wet
    /// output crossfaded with the input.
    fn run<'a>(
        self,
        samples: impl Iterator<Item = &'a mut f32>,
        hist: &mut [f64; 4],
        fade: Option<(f64, f64)>,
    ) {
        let [mut x1, mut x2, mut y1, mut y2] = *hist;
        let mut v = fade.map_or(1.0, |(v0, _)| v0);
        let dv = fade.map_or(0.0, |(_, dv)| dv);
        for sample in samples {
            let input = f64::from(*sample);
            let out = input * self.b0 + x1 * self.b1 + x2 * self.b2 - y1 * self.a1 - y2 * self.a2;
            x2 = x1;
            x1 = input;
            y2 = y1;
            y1 = if out.is_subnormal() { 0.0 } else { out };
            *sample = if fade.is_some() {
                narrow(y1 * v + input * (1.0 - v))
            } else {
                narrow(y1)
            };
            v += dv;
        }
        *hist = [x1, x2, y1, y2];
    }
}
