//! Tape with a soft knee and a parallel, faster saturation path.
//! Filter poles stay fixed. Drive blends the low-bias and high-bias
//! operating points. The envelope follows both crest and average power.
mod calibration;
use calibration::{HIGH, LOW};
use std::f64::consts::PI;

const HZ: [f64; 16] = [
    23., 36., 55., 90., 140., 240., 400., 640., 1000., 1600., 2600., 4000., 6500., 10000., 14500., 18500.,
];
struct Head {
    pre: [f64; 33],
    post: [f64; 33],
    parallel: [f64; 33],
    trim: [f64; 4],
    odd: [f64; 5],
    gain: f64,
    extra_drive: f64,
    attack: f64,
    bias: f64,
    aux_gain: f64,
    crest: f64,
    aux_cubic: f64,
    dry_gain: f64,
    dry_trim: f64,
    crest_squared: f64,
    input: f64,
    output: f64,
}
#[derive(Clone, Copy)]
struct Section {
    k: f64,
    norm: f64,
}
struct Tuning {
    poles: [Section; 16],
    fast: f64,
    slow: f64,
}
#[derive(Default)]
struct Bank {
    states: [[f64; 2]; 16],
}
impl Bank {
    fn process(&mut self, x: f64, t: &Tuning, mix: &[f64; 33]) -> f64 {
        let mut y = x * mix[0];
        for (([a, b], p), c) in self.states.iter_mut().zip(&t.poles).zip(mix[1..].chunks_exact(2)) {
            let band = p.norm * (*a + p.k * (x - *b));
            let low = *b + p.k * band;
            *a = 2. * band - *a;
            *b = 2. * low - *b;
            y += band * c[0] + low * c[1];
        }
        y
    }
}
#[derive(Default)]
struct Path {
    pre: Bank,
    post: Bank,
    parallel: Bank,
    fast: f64,
    slow: f64,
}
impl Path {
    fn tick(&mut self, x: f64, t: &Tuning, head: &Head) -> f64 {
        let v = self.pre.process(x, t, &head.pre);
        let power = v * v;
        self.slow += t.slow * (power - self.slow);
        self.fast += t.fast * (power - self.fast);
        let (primary, parallel) = head.shape(v, self.fast, self.slow);
        let wet = self.post.process(primary, t, &head.post) * head.output + self.parallel.process(parallel, t, &head.parallel);
        let crest = ((self.fast + 1e-6) / (self.slow + 0.0001) - 1.).tanh();
        wet * (1. + crest * (head.crest + head.crest_squared * crest))
    }
}

impl Head {
    fn shape(&self, v: f64, fast: f64, slow: f64) -> (f64, f64) {
        let r = (slow + 1e-8).sqrt();
        let [a, b, c, d] = self.trim;
        let trim = 1. + a * r / (r + 0.006) + b * r / (r + 0.03) + c * r / (r + 0.13) + d * r / (r + 0.5);
        let z = v * self.gain * self.input;
        // Smooth limiting before the odd polynomial keeps it bounded.
        let b = z / (1. + z.powi(8)).sqrt().sqrt().sqrt();
        let h = b * b;
        let [third, fifth, seventh, ninth, eleventh] = self.odd;
        let odd = b * (1. + h * (third + h * (fifth + h * (seventh + h * (ninth + h * eleventh)))));
        let attack = (fast - slow) / (slow + 0.005);
        let primary = odd * (trim + self.attack * attack) / self.input + self.bias * h;
        let c = (z * (1. + self.extra_drive)).tanh();
        let parallel = c * (self.aux_gain + self.aux_cubic * c * c) + v * (self.dry_gain + self.dry_trim * r / (r + 0.07));
        (primary, parallel)
    }
}

fn blend(d: f64, input: f64, run: impl FnOnce(f64) -> [f64; 2]) -> f64 {
    let f = ((d - 0.33) / 0.56).clamp(0., 1.);
    let mix = f * f * (3. - 2. * f);
    let x = input * (1. + 3. * (d - 0.9).max(0.));
    let [a, b] = run(x);
    input + (d / 0.33).min(1.) * (a + mix * (b - a) - input)
}

// Draw the memoryless part at steady power, without spectral coloration.
pub(super) fn transfer(drive: f64, input: f64) -> f64 {
    blend(drive, input, |x| {
        [&LOW, &HIGH].map(|head| {
            let (primary, parallel) = head.shape(x, x * x, x * x);
            primary * head.output + parallel
        })
    })
}

pub(super) struct Tape {
    tuning: Tuning,
    paths: Box<[[Path; 2]; 2]>,
}
impl Tape {
    fn tune(rate: f64) -> Tuning {
        let poles = HZ.map(|hz| {
            let k = (PI * (hz / rate).min(0.45)).tan();
            Section {
                k,
                norm: 1. / (1. + k * (k + 1. / 1.1)),
            }
        });
        let speed = |ms: f64| 1. - (-1000. / (ms * rate)).exp();
        Tuning {
            poles,
            fast: speed(1.7),
            slow: speed(14.),
        }
    }
    pub fn new(rate: f64) -> Self {
        Self {
            tuning: Self::tune(rate),
            paths: Box::default(),
        }
    }
    pub fn retune(&mut self, rate: f64) {
        self.tuning = Self::tune(rate);
        self.reset();
    }
    pub fn reset(&mut self) {
        *self.paths = Default::default();
    }
    pub fn process(&mut self, frame: [f64; 2], drive: [f64; 2]) -> [f64; 2] {
        std::array::from_fn(|i| {
            let [low, high] = &mut self.paths[i];
            blend(drive[i], frame[i], |x| {
                [low.tick(x, &self.tuning, &LOW), high.tick(x, &self.tuning, &HIGH)]
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tape_is_clean_at_zero_and_resets_both_heads() {
        let mut tape = Tape::new(44100.);
        for rate in [32000., 44100., 48000., 192000.] {
            tape.retune(rate);
            assert_eq!(tape.process([0.25, -0.3], [0.; 2]), [0.25, -0.3]);
            tape.reset();
            let first = tape.process([0.5, 0.], [0.5; 2]);
            for n in 0..8192 {
                let [a, b] = tape.process([(n as f64 * 0.2).sin(), 0.], [n as f64 / 8192.; 2]);
                assert!(a.is_finite() && a.abs() < 10.);
                assert_eq!(b, 0.);
            }
            tape.reset();
            assert_eq!(first, tape.process([0.5, 0.], [0.5; 2]));
        }
    }
}
