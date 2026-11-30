// An altered Rust port of WDL's resample.cpp (`BuildLowPass` and the
// `SincSample*` kernels), by FastTrack Studios; not the original software.
// Copyright (C) 2010 and later Cockos Incorporated. Licensed under the zlib
// terms reproduced in full in `mod.rs` (or the LGPL v2 or later).

//! The windowed-sinc table (`BuildLowPass`) and the kernels that read it.
//!
//! The table holds `oversize + 1` phases of a `size`-point Blackman-Harris ×
//! sinc low-pass, power-normalised; half is computed and the rest mirrored.
//! When the rates allow an exact phase count no larger than twice `oversize`
//! (an integer ratio, or the GCD of two integer rates), that "ideal" table is
//! used instead and every position snaps to one of its phases.
//!
//! The sums are WDL's, in its order: no fused multiply-add, which `no_std`
//! cannot reach and which is a library call on a CPU without FMA.
// `suboptimal_flops` fires only where `std` provides `mul_add`.
#![allow(
    clippy::suboptimal_flops,
    reason = "WDL's sums, kept as written: see above"
)]

use alloc::vec;
use alloc::vec::Vec;
use core::f64::consts::PI;

use dsp_core::num::{count_to_f64, f64_to_index, f64_to_u64, narrow, u64_to_f64};

use super::Rates;

/// `m_sinc_ideal_calced`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ideal {
    /// −1: not worked out since the rates (or a reset) changed.
    Uncalced,
    /// −2: an ideal table exists but the start position is fractional.
    Fractional,
    /// 0: no ideal table for these rates.
    None,
    /// The ideal phase count.
    Phases(usize),
}

/// The table and the state that decides when to rebuild it.
#[derive(Clone, Debug)]
pub(super) struct LowPass {
    /// Preallocated for the largest table this size can need.
    coeffs: Vec<f32>,
    /// `m_sincsize`: the length wanted.
    want_size: usize,
    /// `m_sincoversize`: the phases wanted.
    want_oversize: usize,
    /// `m_filter_coeffs_size`: the length built (0 until built).
    size: usize,
    /// `m_lp_oversize`: the phases built.
    oversize: usize,
    /// `m_filter_ratio`: the cutoff built.
    ratio: f64,
    /// How far (relative) the cutoff may move before the table is rebuilt:
    /// 0, WDL's exact comparison, unless the caller says otherwise.
    tolerance: f64,
    ideal: Ideal,
}

/// A built table, borrowed for one output loop.
pub(super) struct Kernel<'a> {
    coeffs: &'a [f32],
    pub(super) size: usize,
    oversize: usize,
}

impl LowPass {
    pub(super) fn new(size: usize, oversize: usize) -> Self {
        // An ideal table may have up to twice the phases.
        let largest = size.saturating_mul(oversize.saturating_mul(2).saturating_add(1));
        Self {
            coeffs: vec![0.0; largest],
            want_size: size,
            want_oversize: oversize,
            size: 0,
            oversize: 1,
            ratio: -1.0,
            tolerance: 0.0,
            ideal: Ideal::Uncalced,
        }
    }

    /// `Reset`: a fractional start no longer rules the ideal table out.
    pub(super) fn reset(&mut self) {
        if self.ideal == Ideal::Fractional {
            self.ideal = Ideal::Uncalced;
        }
    }

    /// `SetRates` changed the rates.
    pub(super) const fn rates_changed(&mut self) {
        self.ideal = Ideal::Uncalced;
    }

    /// See [`super::Resampler::set_cutoff_tolerance`].
    pub(super) const fn set_tolerance(&mut self, relative: f64) {
        self.tolerance = relative;
    }

    /// Whether the table built is for another cutoff than `filtpos`.
    #[expect(
        clippy::float_cmp,
        reason = "WDL's test: only a changed cutoff rebuilds"
    )]
    fn stale(&self, filtpos: f64) -> bool {
        if self.tolerance > 0.0 && self.ratio > 0.0 {
            (self.ratio - filtpos).abs() > self.tolerance * filtpos
        } else {
            self.ratio != filtpos
        }
    }

    /// The phases of the table built.
    pub(super) const fn oversize(&self) -> usize {
        self.oversize
    }

    /// The table built (empty when it has not been).
    pub(super) fn kernel(&self) -> Kernel<'_> {
        let len = self.size.saturating_mul(self.oversize.saturating_add(1));
        Kernel {
            coeffs: self.coeffs.get(..len).unwrap_or_default(),
            size: self.size,
            oversize: self.oversize,
        }
    }

    /// The ideal phase count for these rates, or why there is none.
    fn calc_ideal(&self, rates: Rates, fracpos: f64) -> Ideal {
        let mut ideal = 0_usize;
        if rates.ratio < 1.0 {
            let drat = rates.rate_out / rates.rate_in;
            let irat = f64_to_u64(drat + 0.5);
            if irat > 1 && is_exactly(irat, drat) {
                ideal = usize::try_from(irat).unwrap_or(0);
            }
        } else {
            let irat = f64_to_u64(rates.ratio + 0.5);
            if is_exactly(irat, rates.ratio) {
                // e.g. 96k to 48k: one table is enough.
                ideal = 1;
            }
        }

        if ideal == 0 {
            // Whole integer rates: the GCD gives the phases that repeat.
            let in1 = f64_to_u64(rates.rate_in);
            let out1 = f64_to_u64(rates.rate_out);
            if out1 > 0
                && in1 > 0
                && is_exactly(in1, rates.rate_in)
                && is_exactly(out1, rates.rate_out)
            {
                // Don't bother finding a GCD lower than is useful.
                let want = u64::try_from(self.want_oversize).unwrap_or(u64::MAX);
                let min_cd = out1.checked_div(want.saturating_mul(2)).unwrap_or(0).max(1);
                let (mut n1, mut n2) = (out1, in1);
                while n2 >= min_cd {
                    let tmp = n1;
                    n1 = n2;
                    n2 = tmp.checked_rem(n2).unwrap_or(0);
                }
                if n2 == 0 {
                    ideal = out1
                        .checked_div(n1)
                        .and_then(|phases| usize::try_from(phases).ok())
                        .unwrap_or(0);
                }
            }
        }

        if ideal == 0 {
            Ideal::None
        } else if fracpos != 0.0 {
            // Should maybe see whether `fracpos` maps losslessly onto it.
            Ideal::Fractional
        } else {
            Ideal::Phases(ideal)
        }
    }

    /// `BuildLowPass`: makes sure the table for cutoff `filtpos` (output
    /// rate over input rate; 1 when upsampling) is built. Returns whether it
    /// is the ideal table.
    pub(super) fn build(&mut self, filtpos: f64, rates: Rates, fracpos: f64) -> bool {
        let want_size = self.want_size;
        let mut want_interp = self.want_oversize;

        if self.ideal == Ideal::Uncalced {
            self.ideal = self.calc_ideal(rates, fracpos);
        }
        // The ideal table costs less CPU, even if it takes more memory.
        let ideal_phases = match self.ideal {
            Ideal::Phases(phases) if phases <= want_interp.saturating_mul(2) => Some(phases),
            _ => None,
        };
        if let Some(phases) = ideal_phases {
            want_interp = phases;
        }
        let is_ideal = ideal_phases.is_some();

        if self.stale(filtpos) || self.size != want_size || self.oversize != want_interp {
            self.oversize = want_interp;
            self.ratio = filtpos;
            let alloc = want_size.saturating_mul(want_interp.saturating_add(1));
            if let Some(table) = self.coeffs.get_mut(..alloc) {
                fill_table(table, want_size, want_interp, filtpos);
                self.size = want_size;
            } else {
                self.size = 0;
            }
        }
        is_ideal
    }
}

/// Whether the whole number `n` is exactly `x` (`m_ratio == irat` in WDL).
#[expect(clippy::float_cmp, reason = "the exact comparison is the point")]
fn is_exactly(n: u64, x: f64) -> bool {
    u64_to_f64(n) == x
}

/// The table itself: `table.len()` is `size * (interp + 1)`.
fn fill_table(table: &mut [f32], size: usize, interp: usize, filtpos: f64) {
    let dwindowpos = 2.0 * PI / count_to_f64(size);
    // filtpos is outrate/inrate: 0.5 is going to half rate.
    let dsincpos = PI * filtpos;
    let hsize = size / 2;
    let hinterp = interp / 2;
    let odd = interp % 2 == 1;
    let dinterp = count_to_f64(interp);
    let dhsize = count_to_f64(hsize);

    let mut filtpower = 0.0;
    let mut slots = table.iter_mut();
    for slice in 0..=hinterp {
        let frac = count_to_f64(slice) / dinterp;
        let n = if slice < hinterp || odd { size } else { hsize };
        for x in 0..n {
            let Some(slot) = slots.next() else {
                break;
            };
            if slice == 0 && x == hsize {
                // We know this one is 1.0.
                *slot = 1.0;
            } else {
                let xfrac = frac + count_to_f64(x);
                let windowpos = dwindowpos * xfrac;
                let sincpos = dsincpos * (xfrac - dhsize);
                // Blackman-Harris × sinc.
                let window = 0.35875 - 0.48829 * libm::cos(windowpos)
                    + 0.14128 * libm::cos(2.0 * windowpos)
                    - 0.01168 * libm::cos(3.0 * windowpos);
                let val = window * libm::sin(sincpos) / sincpos;
                filtpower += if slice > 0 { val * 2.0 } else { val };
                *slot = narrow(val);
            }
        }
    }

    let filtpower = dinterp / (filtpower + 1.0);
    let half = table.len() / 2;
    let (low, high) = table.split_at_mut(half);
    for coeff in low.iter_mut() {
        *coeff = narrow(f64::from(*coeff) * filtpower);
    }
    for (dst, src) in high.iter_mut().zip(low.iter().rev()) {
        *dst = *src;
    }
}

impl Kernel<'_> {
    /// The table phase `index` (0 to `oversize`).
    fn phase(&self, index: usize) -> &[f32] {
        let start = index.saturating_mul(self.size);
        self.coeffs
            .get(start..start.saturating_add(self.size))
            .unwrap_or_default()
    }

    /// `SincSample` (and its 1- and 2-channel forms): `window` holds
    /// `size` interleaved frames from the output position's integer input
    /// index; `frac` is the fraction past it. Interpolates linearly between
    /// the two nearest table phases.
    pub(super) fn sample(&self, frame: &mut [f32], window: &[f32], frac: f64) {
        let scaled = frac * count_to_f64(self.oversize);
        let ifpos = f64_to_index(scaled).min(self.oversize.saturating_sub(1));
        let t = scaled - count_to_f64(ifpos);
        let base = self.oversize.saturating_sub(ifpos);
        let lower = self.phase(base);
        let upper = self.phase(base.saturating_sub(1));
        match frame {
            [only] => {
                let (sum, sum2) = dot2(upper, lower, window);
                *only = narrow(sum * t + sum2 * (1.0 - t));
            }
            [left, right] => {
                // WDL's sum, sum2, sumb, sum2b.
                let (mut upper_left, mut upper_right, mut lower_left, mut lower_right) =
                    (0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64);
                for ((&[l, r], &up), &low) in window.as_chunks::<2>().0.iter().zip(upper).zip(lower)
                {
                    let (l, r) = (f64::from(l), f64::from(r));
                    let (up, low) = (f64::from(up), f64::from(low));
                    upper_left += up * l;
                    upper_right += up * r;
                    lower_left += low * l;
                    lower_right += low * r;
                }
                *left = narrow(upper_left * t + lower_left * (1.0 - t));
                *right = narrow(upper_right * t + lower_right * (1.0 - t));
            }
            _ => {
                let nch = frame.len();
                for (ch, sample) in frame.iter_mut().enumerate() {
                    let channel = window.iter().skip(ch).step_by(nch);
                    let (sum, sum2) = upper.iter().zip(lower).zip(channel).fold(
                        (0.0, 0.0),
                        |(a, b), ((&up, &low), &x)| {
                            let x = f64::from(x);
                            (a + f64::from(up) * x, b + f64::from(low) * x)
                        },
                    );
                    *sample = narrow(sum * t + sum2 * (1.0 - t));
                }
            }
        }
    }

    /// `SincSampleN` (and its 1- and 2-channel forms): the ideal table, the
    /// nearest phase only.
    pub(super) fn sample_nearest(&self, frame: &mut [f32], window: &[f32], frac: f64) {
        let ifpos = f64_to_index(frac * count_to_f64(self.oversize) + 0.5).min(self.oversize);
        let phase = self.phase(self.oversize.saturating_sub(ifpos));
        match frame {
            [only] => *only = narrow(dot(phase, window)),
            [left, right] => {
                let (mut l_sum, mut r_sum) = (0.0_f64, 0.0_f64);
                for (&[l, r], &c) in window.as_chunks::<2>().0.iter().zip(phase) {
                    let c = f64::from(c);
                    l_sum += c * f64::from(l);
                    r_sum += c * f64::from(r);
                }
                *left = narrow(l_sum);
                *right = narrow(r_sum);
            }
            _ => {
                let nch = frame.len();
                for (ch, sample) in frame.iter_mut().enumerate() {
                    let channel = window.iter().skip(ch).step_by(nch);
                    let sum = phase
                        .iter()
                        .zip(channel)
                        .fold(0.0, |acc, (&c, &x)| acc + f64::from(c) * f64::from(x));
                    *sample = narrow(sum);
                }
            }
        }
    }
}

/// One phase against a mono window, in `f64`.
fn dot(phase: &[f32], window: &[f32]) -> f64 {
    phase
        .iter()
        .zip(window)
        .fold(0.0, |acc, (&c, &x)| acc + f64::from(c) * f64::from(x))
}

/// Two phases against one mono window, in `f64`.
fn dot2(upper: &[f32], lower: &[f32], window: &[f32]) -> (f64, f64) {
    upper
        .iter()
        .zip(lower)
        .zip(window)
        .fold((0.0, 0.0), |(a, b), ((&up, &low), &x)| {
            let x = f64::from(x);
            (a + f64::from(up) * x, b + f64::from(low) * x)
        })
}
