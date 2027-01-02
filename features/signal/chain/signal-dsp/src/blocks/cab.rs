//! A cabinet IR, by direct FIR convolution: exact and zero-latency.
//!
//! Moved from `sampler::convolver` (the rig's cab): mono in, both sides
//! out; the input history is kept twice, back to back, so the newest
//! `taps` samples are always one slice, and the IR is stored reversed to
//! line up with it, summed in 8 lanes so the loop vectorises. A silent
//! tail is trimmed at load ([`trim_tail`]); IRs longer than [`MAX_TAPS`]
//! are cut.

use alloc::vec;
use alloc::vec::Vec;

use crate::block::{BlockProcessor, Unavailable};
use crate::param::{ParamSpec, Unit};

/// The longest IR kept: 4096 taps, about 85 ms at 48 kHz (as long at a higher rate).
pub const MAX_TAPS: usize = 4096;

pub(super) const PARAMS: &[ParamSpec] = &[ParamSpec::new("level", "Level", Unit::Db, -24.0, 24.0, 0.0).about("Level after the cabinet.")];

pub struct Cab {
    /// Reversed: the last tap lines up with the newest sample.
    ir: Vec<f32>,
    /// The last `taps` inputs, twice.
    hist: Vec<f32>,
    write: usize,
    level: f32,
    /// What it plays at.
    rate: f64,
}

impl Cab {
    /// From a WAV file's bytes (channel 0), brought to `sample_rate`: a
    /// response measured at another rate would be a cabinet of another size.
    ///
    /// # Errors
    ///
    /// When the bytes aren't a WAV this reads, or hold no samples.
    pub fn from_wav(bytes: &[u8], sample_rate: f64) -> Result<Self, Unavailable> {
        let (mut ir, recorded_at) = crate::wav::first_channel(bytes).map_err(|why| Unavailable::Failed {
            why: alloc::format!("cab IR: {why}"),
        })?;
        if ir.is_empty() {
            return Err(Unavailable::Failed {
                why: "cab IR has no samples".into(),
            });
        }
        let recorded_at = f64::from(recorded_at);
        let kept = |rate: f64| dsp_core::f64_to_index(dsp_core::count_to_f64(MAX_TAPS) * (rate / 48_000.0).max(1.0));
        // No more than is kept (a room's file can be long).
        ir.truncate(kept(recorded_at));
        let ir = dsp_core::resample::resample_response(ir, recorded_at, sample_rate);
        Ok(Self::kept(ir, kept(sample_rate), sample_rate))
    }

    /// From an IR in memory, measured at 48 kHz.
    #[must_use]
    pub fn from_ir(ir: Vec<f32>) -> Self {
        Self::kept(ir, MAX_TAPS, 48_000.0)
    }

    /// From no more than `most` taps of `ir`.
    fn kept(mut ir: Vec<f32>, most: usize, rate: f64) -> Self {
        if ir.is_empty() {
            ir.push(1.0);
        }
        ir.truncate(most);
        let taps = trim_tail(&ir);
        ir.truncate(taps);
        ir.reverse();
        let taps = ir.len();
        Self {
            // Make the bounded delay line writable before the first guitar sample.
            hist: vec![core::hint::black_box(0.0); taps.saturating_mul(2)],
            ir,
            write: 0,
            level: 1.0,
            rate,
        }
    }

    #[must_use]
    pub fn taps(&self) -> usize {
        self.ir.len()
    }

    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let taps = self.ir.len();
        let w = self.write;
        if let Some(s) = self.hist.get_mut(w) {
            *s = x;
        }
        if let Some(s) = self.hist.get_mut(w.saturating_add(taps)) {
            *s = x;
        }
        let next = w.saturating_add(1);
        self.write = if next >= taps { 0 } else { next };
        self.hist
            .get(next..next.saturating_add(taps))
            .map_or(0.0, |window| dot(&self.ir, window))
    }
}

/// `a · b`, in 8 independent lanes so it vectorises.
#[inline]
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut lanes = [0.0_f32; 8];
    let mut ac = a.chunks_exact(8);
    let mut bc = b.chunks_exact(8);
    for (x, y) in (&mut ac).zip(&mut bc) {
        for ((lane, xi), yi) in lanes.iter_mut().zip(x).zip(y) {
            *lane += xi * yi;
        }
    }
    let mut acc: f32 = lanes.iter().sum();
    for (x, y) in ac.remainder().iter().zip(bc.remainder()) {
        acc += x * y;
    }
    acc
}

/// How many taps of `ir` matter: where the energy left in the tail falls
/// below −70 dB of the whole, and at least 256 (or all it has).
#[must_use]
pub fn trim_tail(ir: &[f32]) -> usize {
    let total: f64 = ir.iter().map(|x| f64::from(*x) * f64::from(*x)).sum();
    if total <= 0.0 {
        return ir.len();
    }
    let floor = total * 1e-7;
    let mut tail = 0.0_f64;
    let mut keep = ir.len();
    for (i, x) in ir.iter().enumerate().rev() {
        tail += f64::from(*x) * f64::from(*x);
        if tail > floor {
            keep = i.saturating_add(1);
            break;
        }
    }
    keep.max(256.min(ir.len()))
}

impl BlockProcessor for Cab {
    fn params(&self) -> &'static [ParamSpec] {
        PARAMS
    }

    fn impulse(&self) -> Option<(Vec<f32>, f64)> {
        Some((self.ir.iter().rev().copied().collect(), self.rate))
    }

    fn set_param(&mut self, index: usize, value: f32) {
        if index == 0 {
            self.level = crate::util::db_to_gain(value);
        }
    }

    fn reset(&mut self) {
        self.hist.iter_mut().for_each(|s| *s = 0.0);
        self.write = 0;
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let y = self.tick(0.5 * (*l + *r)) * self.level;
            *l = y;
            *r = y;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_response_measured_at_another_rate_lasts_as_long_and_is_as_loud() {
        let ir: Vec<f32> = (0..600u16).map(|i| 0.1 * libm::expf(-f32::from(i) / 100.0)).collect();
        let bytes = crate::wav::write_mono_f32(&ir, 48_000);
        let steady = |rate: f64| {
            let mut cab = Cab::from_wav(&bytes, rate).ok().expect("a cabinet");
            let (mut l, mut r) = (vec![1.0_f32; 2_000], vec![1.0_f32; 2_000]);
            cab.process(&mut l, &mut r);
            (cab.taps(), l.last().copied().unwrap_or(0.0))
        };
        let (taps, level) = steady(48_000.0);
        let (twice, same) = steady(96_000.0);
        assert!(twice.abs_diff(taps * 2) < 40, "{twice} taps at 96 kHz for {taps} at 48");
        assert!((same / level - 1.0).abs() < 0.02, "{same} is not {level}");
    }

    #[test]
    fn an_impulse_comes_out_as_the_ir() {
        let ir: Vec<f32> = (0..300u16).map(|i| 1.0 / f32::from(i + 1)).collect();
        let mut cab = Cab::from_ir(ir.clone());
        let mut l = vec![0.0_f32; 300];
        let mut r = vec![0.0_f32; 300];
        l[0] = 1.0;
        r[0] = 1.0;
        cab.process(&mut l, &mut r);
        for (got, want) in l.iter().zip(&ir) {
            assert!((got - want).abs() < 1e-6, "{got} vs {want}");
        }
    }
}
