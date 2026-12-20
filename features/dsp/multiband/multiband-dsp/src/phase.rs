//! Complementary crossovers. Subtract successive low passes, then take
//! the residual against the time-aligned input for the top band.
use super::MAX_CROSSOVERS;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Minimum,
    Dynamic,
    Linear,
}

pub const LINEAR_DELAY: usize = 1024;
const LENGTH: usize = 2 * LINEAR_DELAY + 4;

#[derive(Clone, Debug, Default)]
pub(super) struct Edge {
    pole: f64,
    memory: [f64; 2],
    radius: usize,
    blend: f64,
}

impl Edge {
    pub fn tune(&mut self, hz: f64, rate: f64) {
        let g = (core::f64::consts::PI * hz / rate).tan();
        self.pole = g / (1.0 + g);
        // A triangular FIR is the convolution of two equal boxcars.
        // Interpolate adjacent widths for continuous control at high frequencies.
        let width = (0.443 * rate / hz).hypot(1.0).min(LINEAR_DELAY as f64);
        self.radius = width as usize;
        self.blend = width.fract();
    }

    fn dynamic(&mut self, x: f64, ch: usize) -> f64 {
        // Complementary bilinear one-poles give a unity transfer at equal
        // gains. Only differences between adjacent gains rotate phase.
        let delta = (x - self.memory[ch]) * self.pole;
        let low = self.memory[ch] + delta;
        self.memory[ch] = low + delta;
        low
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Prefix {
    sum: f64,
    integral: f64,
}

#[derive(Clone, Debug)]
pub(super) struct Complement {
    pub edges: [Edge; MAX_CROSSOVERS],
    history: Vec<[Prefix; 2]>,
    previous: [Prefix; 2],
    cursor: usize,
}

impl Complement {
    pub fn new() -> Self {
        Self {
            edges: Default::default(),
            history: vec![Default::default(); LENGTH],
            previous: Default::default(),
            cursor: 0,
        }
    }
    pub fn reset(&mut self) {
        self.history.fill(Default::default());
        self.cursor = 0;
        self.previous = Default::default();
        for edge in &mut self.edges {
            edge.memory = [0.; 2];
        }
    }
    fn push(&mut self, input: [f64; 2]) {
        self.cursor = (self.cursor + 1) % LENGTH;
        if self.cursor == 0 {
            self.previous = self.history[LENGTH - 1];
        }
        for (ch, x) in input.into_iter().enumerate() {
            let mut p = if self.cursor == 0 {
                Prefix::default()
            } else {
                self.history[self.cursor - 1][ch]
            };
            p.sum += x;
            p.integral += p.sum;
            self.history[self.cursor][ch] = p;
        }
    }
    // Restart both accumulators on each lap to bound roundoff on DC.
    fn prefix(&self, age: usize, ch: usize) -> Prefix {
        if age > self.cursor {
            return self.history[LENGTH + self.cursor - age][ch];
        }
        let i = self.cursor - age;
        let p = self.history[i][ch];
        let last = self.previous[ch];
        Prefix {
            sum: p.sum + last.sum,
            integral: p.integral + last.integral + last.sum * (i + 1) as f64,
        }
    }
    fn triangle(&self, n: usize, ch: usize) -> f64 {
        let mid = LINEAR_DELAY + 1;
        (self.prefix(mid - n, ch).integral - 2. * self.prefix(mid, ch).integral + self.prefix(mid + n, ch).integral) / (n * n) as f64
    }
    pub fn split(&mut self, phase: Phase, n: usize, input: [f64; 2], out: [&mut [f64]; 2]) {
        if phase == Phase::Linear {
            self.push(input);
        }
        for (ch, bands) in out.into_iter().enumerate() {
            let mut last = 0.;
            for (i, y) in bands.iter_mut().take(n).enumerate() {
                let low = if phase == Phase::Linear {
                    let edge = &self.edges[i];
                    let a = self.triangle(edge.radius, ch);
                    a + edge.blend * (self.triangle(edge.radius + 1, ch) - a)
                } else {
                    self.edges[i].dynamic(input[ch], ch)
                };
                *y = low - last;
                last = low;
            }
            let aligned = if phase == Phase::Linear {
                self.prefix(LINEAR_DELAY, ch).sum - self.prefix(LINEAR_DELAY + 1, ch).sum
            } else {
                input[ch]
            };
            bands[n] = aligned - last;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BandSplitter;

    #[test]
    fn all_topologies_reconstruct_stereo_at_every_band_count() {
        for phase in [Phase::Minimum, Phase::Dynamic, Phase::Linear] {
            for n in 1..=5 {
                let mut split = BandSplitter::new(48000.);
                split.set_phase(phase);
                split.set_crossovers(&[30., 120., 1000., 3000., 8000.][..n]);
                let mut impulse = Vec::new();
                for i in 0..16000 {
                    let mut l = [0.; 6];
                    let mut r = [0.; 6];
                    let x = if i == 0 { 1. } else { 0. };
                    split.tick(x, -0.5 * x, &mut l, &mut r);
                    let sum = l.iter().sum::<f64>();
                    assert!((r.iter().sum::<f64>() + 0.5 * sum).abs() < 1e-10);
                    impulse.push(sum);
                    if phase != Phase::Minimum {
                        let delay = if phase == Phase::Linear { LINEAR_DELAY } else { 0 };
                        assert!((sum - if i == delay { 1. } else { 0. }).abs() < 1e-10);
                    }
                }
                for hz in [20., 30., 80., 120., 500., 1000., 3000., 8000., 18000.] {
                    let mut real = 0.;
                    let mut imag = 0.;
                    for (i, x) in impulse.iter().enumerate() {
                        let (s, c) = (core::f64::consts::TAU * hz * i as f64 / 48000.).sin_cos();
                        real += x * c;
                        imag += x * s;
                    }
                    assert!((real.hypot(imag) - 1.).abs() < 1e-7, "{phase:?} {n} {hz}");
                }
            }
        }
    }

    #[test]
    fn linear_low_pass_is_symmetric_across_ring_wraps() {
        let mut split = BandSplitter::new(48000.);
        split.set_phase(Phase::Linear);
        split.set_crossovers(&[30., 3500.]);
        let mut output = Vec::new();
        for i in 0..LENGTH * 3 {
            let mut l = [0.; 3];
            let mut r = [0.; 3];
            split.tick(if i == LENGTH - 80 { 1. } else { 0. }, 0., &mut l, &mut r);
            output.push(l);
        }
        let mid = LENGTH - 80 + LINEAR_DELAY;
        for i in 1..=LINEAR_DELAY {
            for (left, right) in output[mid - i].iter().zip(output[mid + i]) {
                assert!((left - right).abs() < 1e-10);
            }
        }
    }
}
