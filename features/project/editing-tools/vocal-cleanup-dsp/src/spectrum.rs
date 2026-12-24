//! A small power spectrum: two real windows through one complex FFT.
//! Tables are made once; [`Spectrum::pair`] allocates nothing.

pub(crate) struct Spectrum {
    size: usize,
    window: Vec<f32>,
    turns: Vec<(f32, f32)>,
    flipped: Vec<usize>,
    work: Vec<(f32, f32)>,
}

impl Spectrum {
    /// `size` is a power of two.
    pub(crate) fn new(size: usize) -> Self {
        let bits = size.trailing_zeros();
        let tau = std::f64::consts::TAU;
        Self {
            size,
            window: (0..size)
                .map(|n| ((0.5 - 0.5 * (tau * (n as f64 + 0.5) / size as f64).cos()) * 4.0 / size as f64) as f32)
                .collect(),
            turns: (0..size / 2)
                .map(|n| {
                    let angle = -tau * n as f64 / size as f64;
                    (angle.cos() as f32, angle.sin() as f32)
                })
                .collect(),
            flipped: (0..size)
                .map(|n| if bits == 0 { 0 } else { n.reverse_bits() >> (usize::BITS - bits) })
                .collect(),
            work: vec![(0.0, 0.0); size],
        }
    }

    /// How many bins a power spectrum has.
    pub(crate) fn bins(&self) -> usize {
        self.size / 2
    }

    /// The power spectra of the windows starting at `a` and `b` (samples off
    /// either end count as silence). A full-scale sine is 1 in its bin.
    pub(crate) fn pair(&mut self, samples: &[f32], a: isize, b: isize, out_a: &mut [f32], out_b: &mut [f32]) {
        let at = |start: isize, n: usize| {
            usize::try_from(start + n as isize)
                .ok()
                .and_then(|i| samples.get(i))
                .copied()
                .unwrap_or(0.0)
        };
        for n in 0..self.size {
            let w = self.window[n];
            self.work[self.flipped[n]] = (at(a, n) * w, at(b, n) * w);
        }
        self.transform();
        for k in 0..self.size / 2 {
            let (xr, xi) = self.work[k];
            let (yr, yi) = self.work[(self.size - k) % self.size];
            let (ar, ai) = (0.5 * (xr + yr), 0.5 * (xi - yi));
            let (br, bi) = (0.5 * (xi + yi), 0.5 * (yr - xr));
            out_a[k] = ar * ar + ai * ai;
            out_b[k] = br * br + bi * bi;
        }
    }

    fn transform(&mut self) {
        let mut half = 1;
        while half < self.size {
            let step = self.size / (2 * half);
            for block in self.work.chunks_exact_mut(2 * half) {
                let (low, high) = block.split_at_mut(half);
                for (k, (l, h)) in low.iter_mut().zip(high).enumerate() {
                    let (c, s) = self.turns[k * step];
                    let (re, im) = (h.0 * c - h.1 * s, h.0 * s + h.1 * c);
                    *h = (l.0 - re, l.1 - im);
                    *l = (l.0 + re, l.1 + im);
                }
            }
            half *= 2;
        }
    }
}
