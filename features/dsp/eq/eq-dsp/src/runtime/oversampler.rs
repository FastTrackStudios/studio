//! Linear-phase oversampling via cascaded Kaiser-windowed 2× half-band FIR stages.
//!
//! Each stage has `4K - 1` taps (every other off-centre tap zero, centre `0.5`).
//! A round trip (upsample → high-rate processing → downsample) delays by an exact
//! integer number of base-rate samples:
//! - 1×: 0 samples
//! - 2× (`OUTER_K = 16`, β = 8.0): 31 samples
//! - 4× (`OUTER_K = 16`, `INNER_K = 6`, β = 8.0): 37 samples
//!
//! Stack-allocated, `Copy`, and zero-allocation on the audio thread.

use core::f64::consts::PI;

const MAX_K: usize = 16;

/// Outer stage half-length (base ↔ 2×): flat (±0.001 dB) to 20 kHz @ 48 kHz,
/// ≥ 74 dB stopband rejection.
pub const OUTER_K: usize = 16;
/// Inner stage half-length (2× ↔ 4×): ≥ 75 dB stopband rejection.
pub const INNER_K: usize = 6;

/// Latency in base-rate samples for 2× oversampling.
pub const LATENCY_2X: usize = 2 * OUTER_K - 1;
/// Latency in base-rate samples for 4× oversampling.
pub const LATENCY_4X: usize = 2 * OUTER_K - 1 + INNER_K;

/// Zeroth-order modified Bessel function I₀(x) via power series.
#[must_use]
pub(crate) fn bessel_i0(x: f64) -> f64 {
    let q = 0.25 * x * x;
    let (mut term, mut sum) = (1.0, 1.0);
    for k in 1..60_u32 {
        let kf = f64::from(k);
        term *= q / (kf * kf);
        sum += term;
        if term < 1e-17 * sum {
            break;
        }
    }
    sum
}

/// Non-zero off-centre taps `h[c ± (2j+1)]`, `j = 0..K`, of a Kaiser-windowed
/// half-band FIR normalised to exact unity DC gain.
fn design_halfband(k: usize, beta: f64) -> [f64; MAX_K] {
    let mut taps = [0.0; MAX_K];
    let half = dsp_core::num::count_to_f64(k.saturating_mul(2).saturating_sub(1));
    let i0b = bessel_i0(beta);
    let mut sum = 0.0;
    let mut sign = 1.0;
    for (j, tap) in taps.iter_mut().enumerate().take(k) {
        let offset = dsp_core::num::count_to_f64(j.saturating_mul(2).saturating_add(1));
        let r = offset / half;
        let window = bessel_i0(beta * (1.0 - r * r).max(0.0).sqrt()) / i0b;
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

/// Low-rate history ring with a contiguous oldest→newest window of `2K` samples.
#[derive(Clone, Copy, Debug)]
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

    const fn clear(&mut self) {
        self.buf = [0.0; 4 * MAX_K];
        self.pos = 0;
    }
}

#[inline]
fn fold(taps: &[f64], w: &[f64]) -> f64 {
    let k = taps.len();
    let (lo, hi) = w.split_at(k.min(w.len()));
    taps.iter().zip(lo.iter().rev()).zip(hi.iter()).map(|((h, a), b)| h * (a + b)).sum()
}

/// One 2× half-band stage: interpolator and decimator sharing symmetric taps.
#[derive(Clone, Copy, Debug)]
struct Stage {
    taps: [f64; MAX_K],
    k: usize,
    lean: bool,
    up: History,
    down_odd: History,
    down_even: [f64; MAX_K + 1],
    even_pos: usize,
}

impl Stage {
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

    const fn reset(&mut self) {
        self.up.clear();
        self.down_odd.clear();
        self.down_even = [0.0; MAX_K + 1];
        self.even_pos = 0;
    }
}

/// 1×, 2×, or 4× linear-phase half-band oversampler.
#[derive(Clone, Copy, Debug)]
pub struct Oversampler {
    factor: usize,
    outer: Stage,
    inner: Stage,
}

impl Oversampler {
    /// Construct an oversampler at 1×, 2×, or 4×.
    #[must_use]
    pub fn new(factor: usize) -> Self {
        let factor = match factor {
            0 | 1 => 1,
            2 | 3 => 2,
            _ => 4,
        };
        Self {
            factor,
            outer: Stage::new(OUTER_K, 8.0, true),
            inner: Stage::new(INNER_K, 8.0, false),
        }
    }

    #[must_use]
    pub const fn factor(&self) -> usize {
        self.factor
    }

    /// Exact round-trip delay in base-rate samples.
    #[must_use]
    pub const fn latency(&self) -> usize {
        match self.factor {
            1 => 0,
            2 => LATENCY_2X,
            _ => LATENCY_4X,
        }
    }

    pub const fn reset(&mut self) {
        self.outer.reset();
        self.inner.reset();
    }

    /// Upsample a single base-rate sample into `4` high-rate samples (4× mode).
    #[inline]
    pub fn up_4x(&mut self, sample: f64) -> [f64; 4] {
        let [first, second] = self.outer.up(sample);
        let [a0, a1] = self.inner.up(first);
        let [b0, b1] = self.inner.up(second);
        [a0, a1, b0, b1]
    }

    /// Downsample `4` high-rate samples into a single base-rate sample (4× mode).
    #[inline]
    pub fn down_4x(&mut self, samples: [f64; 4]) -> f64 {
        let lo = self.inner.down([samples[0], samples[1]]);
        let hi = self.inner.down([samples[2], samples[3]]);
        self.outer.down([lo, hi])
    }

    /// Upsample a block at 4× into `dst` (which must have length `src.len() * 4`).
    pub fn upsample_block_4x(&mut self, src: &[f64], dst: &mut [f64]) {
        for (&x, chunk) in src.iter().zip(dst.chunks_exact_mut(4)) {
            let out = self.up_4x(x);
            chunk.copy_from_slice(&out);
        }
    }

    /// Downsample a 4× block `src` back into `dst` (where `src.len() == dst.len() * 4`).
    pub fn downsample_block_4x(&mut self, src: &[f64], dst: &mut [f64]) {
        for (chunk, out) in src.chunks_exact(4).zip(dst.iter_mut()) {
            *out = self.down_4x([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
    }

    /// Run a per-sample nonlinear/linear function `run` at `factor`× the sample rate.
    #[inline]
    pub fn process(&mut self, sample: f64, mut run: impl FnMut(f64) -> f64) -> f64 {
        match self.factor {
            1 => run(sample),
            2 => {
                let [first, second] = self.outer.up(sample);
                let out = [run(first), run(second)];
                self.outer.down(out)
            }
            _ => {
                let up = self.up_4x(sample);
                self.down_4x([run(up[0]), run(up[1]), run(up[2]), run(up[3])])
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn impulse_latency_is_exact_for_2x_and_4x() {
        for (factor, expected) in [(1, 0), (2, LATENCY_2X), (4, LATENCY_4X)] {
            let mut os = Oversampler::new(factor);
            assert_eq!(os.latency(), expected);
            let mut ir = [0.0_f64; 256];
            let mut peak_idx = 0;
            let mut peak_val = 0.0_f64;
            for (i, slot) in ir.iter_mut().enumerate() {
                let x = if i == 0 { 1.0 } else { 0.0 };
                let y = os.process(x, |s| s);
                *slot = y;
                if y.abs() > peak_val {
                    peak_val = y.abs();
                    peak_idx = i;
                }
            }
            assert_eq!(peak_idx, expected, "factor {factor} impulse peak");
            let dc_sum: f64 = ir.iter().sum();
            assert!((dc_sum - 1.0).abs() < 1e-10, "factor {factor} DC gain {dc_sum}");
            // Exact linear-phase symmetry about `expected`.
            for d in 1..=expected.min(ir.len() - 1 - expected) {
                let diff = (ir[expected - d] - ir[expected + d]).abs();
                assert!(diff < 1e-12, "factor {factor} asymmetric at d={d}: diff={diff}");
            }
            // Flat passband gain up to 18 kHz @ 48 kHz (within 0.01 dB).
            for &hz in &[1_000.0_f64, 10_000.0, 18_000.0] {
                let w = core::f64::consts::TAU * hz / 48_000.0;
                let (mut re, mut im) = (0.0, 0.0);
                for (n, &h) in ir.iter().enumerate() {
                    let ang = w * (n as f64);
                    re += h * ang.cos();
                    im -= h * ang.sin();
                }
                let db = 20.0 * re.hypot(im).max(1e-30).log10();
                assert!(db.abs() < 0.01, "factor {factor} @ {hz} Hz passband error {db:.4} dB");
            }
        }
    }
}
