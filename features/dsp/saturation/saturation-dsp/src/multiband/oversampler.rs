//! Linear-phase polyphase halfband FIR oversampler: 1×, 2×, 4×, 8×, 16× and 32×
//! in both realtime and high-quality offline render modes.
//!
//! Built on the same Kaiser-windowed symmetric halfband architecture as
//! [`crate::halfband`], extended to 5 cascaded 2× stages with exact integer
//! base-rate latency so dry/wet mixing stays phase-coherent to the sample.

use core::f64::consts::PI;

use saturation::OversamplingFactor;

/// Maximum half-length `K` across all stages (Offline HQ outer stage = 64 → 255 taps).
const MAX_K: usize = 64;

/// Maximum possible base-rate latency across all modes (32× Offline HQ = 153 samples).
pub const MAX_OVERSAMPLER_LATENCY: usize = 160;

/// Stage `(K, beta)` tables for realtime and offline HQ modes.
///
/// Stage 0 is lean (`2*K0 - 1` base samples).
/// Stage 1 adds `K1` base samples.
/// Stage 2 adds `K2 / 2` base samples (`K2` must be even).
/// Stage 3 adds `K3 / 4` base samples (`K3` must be divisible by 4).
const RT_SPEC: [(usize, f64); 5] = [(32, 9.5), (10, 9.0), (6, 8.5), (4, 8.0), (8, 8.0)];
const HQ_SPEC: [(usize, f64); 5] = [(64, 12.0), (16, 11.0), (12, 10.5), (8, 10.0), (16, 10.0)];

/// Exact round-trip base-rate sample latency for a given factor and quality mode.
#[must_use]
pub const fn oversampler_latency(factor: OversamplingFactor, high_quality: bool) -> usize {
    let spec = if high_quality { HQ_SPEC } else { RT_SPEC };
    match factor {
        OversamplingFactor::X32 => oversampler_latency(OversamplingFactor::X16, high_quality) + spec[4].0 / 8,
        OversamplingFactor::Off => 0,
        OversamplingFactor::X2 => 2 * spec[0].0 - 1,
        OversamplingFactor::X4 => 2 * spec[0].0 - 1 + spec[1].0,
        OversamplingFactor::X8 => 2 * spec[0].0 - 1 + spec[1].0 + spec[2].0 / 2,
        OversamplingFactor::X16 => 2 * spec[0].0 - 1 + spec[1].0 + spec[2].0 / 2 + spec[3].0 / 4,
    }
}

/// Zeroth-order modified Bessel function by power series.
fn bessel_i0(x: f64) -> f64 {
    let q = 0.25 * x * x;
    let (mut term, mut sum) = (1.0, 1.0);
    for k in 1..64_u32 {
        let kf = f64::from(k);
        term *= q / (kf * kf);
        sum += term;
        if term < 1e-17 * sum {
            break;
        }
    }
    sum
}

/// Design the `K` non-zero off-centre taps of a Kaiser-windowed halfband FIR
/// normalized to exact unity DC gain.
fn design_halfband(k: usize, beta: f64) -> [f64; MAX_K] {
    let mut taps = [0.0; MAX_K];
    let half = dsp_core::num::count_to_f64(k.saturating_mul(2).saturating_sub(1));
    let i0b = bessel_i0(beta);
    let mut sum = 0.0;
    let mut sign = 1.0;
    for (j, tap) in taps.iter_mut().enumerate().take(k) {
        let offset = dsp_core::num::count_to_f64(j.saturating_mul(2).saturating_add(1));
        let r = offset / half;
        let window = bessel_i0(beta * libm::sqrt((1.0 - r * r).max(0.0))) / i0b;
        *tap = sign / (PI * offset) * window;
        sum += *tap;
        sign = -sign;
    }
    let scale = 0.25 / sum;
    for t in &mut taps {
        *t *= scale;
    }
    taps
}

/// Contiguous oldest→newest ring buffer of length `2K`.
#[derive(Clone, Debug)]
struct History {
    buf: [f64; 4 * MAX_K],
    pos: usize,
    len: usize,
}

impl History {
    const fn new(len: usize) -> Self {
        Self {
            buf: [0.0; 4 * MAX_K],
            pos: 0,
            len,
        }
    }

    #[inline]
    fn push(&mut self, sample: f64) {
        let next = self.pos.saturating_add(1);
        self.pos = if next >= self.len { 0 } else { next };
        if let Some(s) = self.buf.get_mut(self.pos) {
            *s = sample;
        }
        if let Some(s) = self.buf.get_mut(self.pos.saturating_add(self.len)) {
            *s = sample;
        }
    }

    #[inline]
    fn window(&self) -> &[f64] {
        let from = self.pos.saturating_add(1);
        self.buf.get(from..from.saturating_add(self.len)).unwrap_or(&[])
    }

    fn clear(&mut self) {
        self.buf.fill(0.0);
        self.pos = 0;
    }
}

#[inline]
fn fold(taps: &[f64], w: &[f64]) -> f64 {
    let k = taps.len();
    let (lo, hi) = w.split_at(k.min(w.len()));
    taps.iter().zip(lo.iter().rev()).zip(hi.iter()).map(|((h, a), b)| h * (a + b)).sum()
}

/// One 2× halfband interpolator/decimator stage (mono).
#[derive(Clone, Debug)]
struct HalfbandStage {
    taps: [f64; MAX_K],
    k: usize,
    lean: bool,
    up: History,
    down_odd: History,
    down_even: [f64; MAX_K + 1],
    even_pos: usize,
}

impl HalfbandStage {
    fn new(k: usize, beta: f64, lean: bool) -> Self {
        let k = k.clamp(1, MAX_K);
        let span = k.saturating_mul(2);
        Self {
            taps: design_halfband(k, beta),
            k,
            lean,
            up: History::new(span),
            down_odd: History::new(span),
            down_even: [0.0; MAX_K + 1],
            even_pos: 0,
        }
    }

    #[inline]
    fn taps(&self) -> &[f64] {
        self.taps.get(..self.k).unwrap_or(&[])
    }

    #[inline]
    fn up(&mut self, sample: f64) -> [f64; 2] {
        self.up.push(sample);
        let window = self.up.window();
        let centre = window.get(self.k.saturating_sub(1)).copied().unwrap_or(0.0);
        [centre, 2.0 * fold(self.taps(), window)]
    }

    #[inline]
    fn down(&mut self, [even, odd]: [f64; 2]) -> f64 {
        let len = if self.lean { self.k } else { self.k.saturating_add(1) };
        let next = self.even_pos.saturating_add(1);
        self.even_pos = if next >= len { 0 } else { next };
        if let Some(s) = self.down_even.get_mut(self.even_pos) {
            *s = even;
        }
        let after = self.even_pos.saturating_add(1);
        let oldest = if after >= len { 0 } else { after };
        let centre = self.down_even.get(oldest).copied().unwrap_or(0.0);
        if self.lean {
            self.down_odd.push(odd);
            0.5 * centre + fold(self.taps(), self.down_odd.window())
        } else {
            let y = 0.5 * centre + fold(self.taps(), self.down_odd.window());
            self.down_odd.push(odd);
            y
        }
    }

    fn reset(&mut self) {
        self.up.clear();
        self.down_odd.clear();
        self.down_even.fill(0.0);
        self.even_pos = 0;
    }
}

/// Mono 1×/2×/4×/8×/16×/32× linear-phase oversampler with zero heap allocation.
#[derive(Clone, Debug)]
pub struct MonoOversampler {
    factor: OversamplingFactor,
    high_quality: bool,
    stages: [HalfbandStage; 5],
}

impl MonoOversampler {
    #[must_use]
    pub fn new(factor: OversamplingFactor, high_quality: bool) -> Self {
        let spec = if high_quality { HQ_SPEC } else { RT_SPEC };
        Self {
            factor,
            high_quality,
            stages: [
                HalfbandStage::new(spec[0].0, spec[0].1, true),
                HalfbandStage::new(spec[1].0, spec[1].1, false),
                HalfbandStage::new(spec[2].0, spec[2].1, false),
                HalfbandStage::new(spec[3].0, spec[3].1, false),
                HalfbandStage::new(spec[4].0, spec[4].1, false),
            ],
        }
    }

    /// Reconfigure factor and/or quality without allocating. Resets filter
    /// history only when quality or factor actually changes.
    pub fn reconfigure(&mut self, factor: OversamplingFactor, high_quality: bool) {
        if self.high_quality != high_quality {
            *self = Self::new(factor, high_quality);
        } else if self.factor != factor {
            self.factor = factor;
            self.reset();
        }
    }

    #[must_use]
    pub const fn factor(&self) -> OversamplingFactor {
        self.factor
    }

    #[must_use]
    pub const fn high_quality(&self) -> bool {
        self.high_quality
    }

    #[must_use]
    pub const fn latency(&self) -> usize {
        oversampler_latency(self.factor, self.high_quality)
    }

    pub fn reset(&mut self) {
        for stage in &mut self.stages {
            stage.reset();
        }
    }

    /// Upsample one base-rate sample, run `f` at `factor×` rate, and decimate back.
    #[inline]
    pub fn process(&mut self, sample: f64, mut run: impl FnMut(f64) -> f64) -> f64 {
        match self.factor {
            OversamplingFactor::Off => run(sample),
            OversamplingFactor::X2 => {
                let [a, b] = self.stages[0].up(sample);
                self.stages[0].down([run(a), run(b)])
            }
            OversamplingFactor::X4 => {
                let s0 = self.stages[0].up(sample);
                let mut d0 = [0.0; 2];
                for i in 0..2 {
                    let s1 = self.stages[1].up(s0[i]);
                    d0[i] = self.stages[1].down([run(s1[0]), run(s1[1])]);
                }
                self.stages[0].down(d0)
            }
            OversamplingFactor::X8 => {
                let s0 = self.stages[0].up(sample);
                let mut d0 = [0.0; 2];
                for i in 0..2 {
                    let s1 = self.stages[1].up(s0[i]);
                    let mut d1 = [0.0; 2];
                    for j in 0..2 {
                        let s2 = self.stages[2].up(s1[j]);
                        d1[j] = self.stages[2].down([run(s2[0]), run(s2[1])]);
                    }
                    d0[i] = self.stages[1].down(d1);
                }
                self.stages[0].down(d0)
            }
            OversamplingFactor::X16 | OversamplingFactor::X32 => {
                let s0 = self.stages[0].up(sample);
                let mut d0 = [0.0; 2];
                for i in 0..2 {
                    let s1 = self.stages[1].up(s0[i]);
                    let mut d1 = [0.0; 2];
                    for j in 0..2 {
                        let s2 = self.stages[2].up(s1[j]);
                        let mut d2 = [0.0; 2];
                        for k in 0..2 {
                            let s3 = self.stages[3].up(s2[k]);
                            let pair = s3.map(|v| {
                                if self.factor == OversamplingFactor::X32 {
                                    let up = self.stages[4].up(v);
                                    self.stages[4].down(up.map(&mut run))
                                } else {
                                    run(v)
                                }
                            });
                            d2[k] = self.stages[3].down(pair);
                        }
                        d1[j] = self.stages[2].down(d2);
                    }
                    d0[i] = self.stages[1].down(d1);
                }
                self.stages[0].down(d0)
            }
        }
    }
}

/// Stereo pair of [`MonoOversampler`]s with synchronized stereo nonlinear invocation.
#[derive(Clone, Debug)]
pub struct StereoOversampler {
    left: MonoOversampler,
    right: MonoOversampler,
}

impl StereoOversampler {
    #[must_use]
    pub fn new(factor: OversamplingFactor, high_quality: bool) -> Self {
        let left = MonoOversampler::new(factor, high_quality);
        let right = left.clone();
        Self { left, right }
    }

    pub fn reconfigure(&mut self, factor: OversamplingFactor, high_quality: bool) {
        self.left.reconfigure(factor, high_quality);
        self.right.reconfigure(factor, high_quality);
    }

    #[must_use]
    pub const fn factor(&self) -> OversamplingFactor {
        self.left.factor()
    }

    #[must_use]
    pub const fn latency(&self) -> usize {
        self.left.latency()
    }

    pub fn reset(&mut self) {
        self.left.reset();
        self.right.reset();
    }

    /// Process one stereo frame at `factor×` rate, passing paired `[l, r]` to `run`.
    #[inline]
    pub fn process_frame(&mut self, [l, r]: [f64; 2], mut run: impl FnMut([f64; 2]) -> [f64; 2]) -> [f64; 2] {
        match self.left.factor {
            OversamplingFactor::Off => run([l, r]),
            OversamplingFactor::X2 => {
                let ul = self.left.stages[0].up(l);
                let ur = self.right.stages[0].up(r);
                let y0 = run([ul[0], ur[0]]);
                let y1 = run([ul[1], ur[1]]);
                [self.left.stages[0].down([y0[0], y1[0]]), self.right.stages[0].down([y0[1], y1[1]])]
            }
            OversamplingFactor::X4 => {
                let ul0 = self.left.stages[0].up(l);
                let ur0 = self.right.stages[0].up(r);
                let mut dl0 = [0.0; 2];
                let mut dr0 = [0.0; 2];
                for i in 0..2 {
                    let ul1 = self.left.stages[1].up(ul0[i]);
                    let ur1 = self.right.stages[1].up(ur0[i]);
                    let y0 = run([ul1[0], ur1[0]]);
                    let y1 = run([ul1[1], ur1[1]]);
                    dl0[i] = self.left.stages[1].down([y0[0], y1[0]]);
                    dr0[i] = self.right.stages[1].down([y0[1], y1[1]]);
                }
                [self.left.stages[0].down(dl0), self.right.stages[0].down(dr0)]
            }
            OversamplingFactor::X8 => {
                let ul0 = self.left.stages[0].up(l);
                let ur0 = self.right.stages[0].up(r);
                let mut dl0 = [0.0; 2];
                let mut dr0 = [0.0; 2];
                for i in 0..2 {
                    let ul1 = self.left.stages[1].up(ul0[i]);
                    let ur1 = self.right.stages[1].up(ur0[i]);
                    let mut dl1 = [0.0; 2];
                    let mut dr1 = [0.0; 2];
                    for j in 0..2 {
                        let ul2 = self.left.stages[2].up(ul1[j]);
                        let ur2 = self.right.stages[2].up(ur1[j]);
                        let y0 = run([ul2[0], ur2[0]]);
                        let y1 = run([ul2[1], ur2[1]]);
                        dl1[j] = self.left.stages[2].down([y0[0], y1[0]]);
                        dr1[j] = self.right.stages[2].down([y0[1], y1[1]]);
                    }
                    dl0[i] = self.left.stages[1].down(dl1);
                    dr0[i] = self.right.stages[1].down(dr1);
                }
                [self.left.stages[0].down(dl0), self.right.stages[0].down(dr0)]
            }
            OversamplingFactor::X16 | OversamplingFactor::X32 => {
                let ul0 = self.left.stages[0].up(l);
                let ur0 = self.right.stages[0].up(r);
                let mut dl0 = [0.0; 2];
                let mut dr0 = [0.0; 2];
                for i in 0..2 {
                    let ul1 = self.left.stages[1].up(ul0[i]);
                    let ur1 = self.right.stages[1].up(ur0[i]);
                    let mut dl1 = [0.0; 2];
                    let mut dr1 = [0.0; 2];
                    for j in 0..2 {
                        let ul2 = self.left.stages[2].up(ul1[j]);
                        let ur2 = self.right.stages[2].up(ur1[j]);
                        let mut dl2 = [0.0; 2];
                        let mut dr2 = [0.0; 2];
                        for k in 0..2 {
                            let ul3 = self.left.stages[3].up(ul2[k]);
                            let ur3 = self.right.stages[3].up(ur2[k]);
                            let [y0, y1] = [0, 1].map(|n| {
                                if self.left.factor != OversamplingFactor::X32 {
                                    return run([ul3[n], ur3[n]]);
                                }
                                let a = self.left.stages[4].up(ul3[n]);
                                let b = self.right.stages[4].up(ur3[n]);
                                let [x, y] = [0, 1].map(|j| run([a[j], b[j]]));
                                [self.left.stages[4].down([x[0], y[0]]), self.right.stages[4].down([x[1], y[1]])]
                            });
                            dl2[k] = self.left.stages[3].down([y0[0], y1[0]]);
                            dr2[k] = self.right.stages[3].down([y0[1], y1[1]]);
                        }
                        dl1[j] = self.left.stages[2].down(dl2);
                        dr1[j] = self.right.stages[2].down(dr2);
                    }
                    dl0[i] = self.left.stages[1].down(dl1);
                    dr0[i] = self.right.stages[1].down(dr1);
                }
                [self.left.stages[0].down(dl0), self.right.stages[0].down(dr0)]
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_oversampling_factor_and_hq_mode_has_exact_symmetric_impulse_latency() {
        let factors = [
            OversamplingFactor::Off,
            OversamplingFactor::X2,
            OversamplingFactor::X4,
            OversamplingFactor::X8,
            OversamplingFactor::X16,
            OversamplingFactor::X32,
        ];
        for hq in [false, true] {
            for factor in factors {
                let mut os = MonoOversampler::new(factor, hq);
                let lat = os.latency();
                let mut h = [0.0_f64; 512];
                for (i, out) in h.iter_mut().enumerate() {
                    *out = os.process(if i == 0 { 1.0 } else { 0.0 }, |v| v);
                }
                let peak = h.iter().enumerate().fold(
                    (0_usize, 0.0_f64),
                    |(bi, bv), (i, &v)| if v.abs() > bv { (i, v.abs()) } else { (bi, bv) },
                );
                assert_eq!(peak.0, lat, "factor={factor:?} hq={hq} peak={} lat={lat}", peak.0);
                for d in 1..lat {
                    let (a, b) = (h[lat - d], h[lat + d]);
                    assert!((a - b).abs() < 1e-11, "factor={factor:?} hq={hq} asymmetric at ±{d}: {a} vs {b}");
                }
                let dc: f64 = h.iter().sum();
                assert!((dc - 1.0).abs() < 1e-9, "factor={factor:?} hq={hq} dc={dc}");
            }
        }
    }
}
