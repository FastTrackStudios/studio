//! Parallel resonators around two asymmetric clipping stages. Each supplies a
//! band-pass and a low-pass from the same state. Drive changes the gain before
//! clipping and trims the output, leaving the poles and history alone.
use crate::weights::{CROSSOVER, HIGH, HIGH_TONE, MID, MID_TONE};

use std::f64::consts::PI;

#[allow(
    clippy::approx_constant,
    reason = "The fitted filter uses this exact Q. Rounding it differently changes the audio."
)]
const CUTOFF_Q: f64 = 0.7071;

const HZ: [f64; 18] = [
    65., 90., 120., 155., 210., 315., 460., 630., 800., 1050., 1400., 1900., 2600., 3600., 5000., 7200., 11000., 16000.,
];
// Each section mixes the direct input, band-pass and low-pass outputs.
pub(super) type Model = [f64; 99];

#[derive(Clone, Copy, Default)]
pub(super) struct Pole {
    k: f64,
    norm: f64,
    a: f64,
    b: f64,
}
impl Pole {
    pub(super) fn tune(&mut self, hz: f64, rate: f64, q: f64) {
        self.k = (PI * (hz / rate).min(0.45)).tan();
        self.norm = 1. / (1. + self.k * (self.k + 1. / q));
    }
    pub(super) fn tick(&mut self, x: f64) -> (f64, f64) {
        let band = self.norm * (self.a + self.k * (x - self.b));
        let low = self.b + self.k * band;
        self.a = 2. * band - self.a;
        self.b = 2. * low - self.b;
        (band, low)
    }
}
struct Bank<const N: usize> {
    poles: [Pole; N],
    cut: Pole,
}
impl<const N: usize> Bank<N> {
    fn new(rate: f64, hz: f64, stride: usize) -> Self {
        let mut poles = [Pole::default(); N];
        for (i, p) in poles.iter_mut().enumerate() {
            p.tune(HZ[i * stride], rate, 1.5);
        }
        let mut cut = Pole::default();
        cut.tune(hz, rate, CUTOFF_Q);
        Self { poles, cut }
    }
    fn process(&mut self, x: f64, mix: &[f64]) -> f64 {
        let (band, low) = self.cut.tick(x);
        let input = x - low - band / CUTOFF_Q;
        let mut sum = input * mix[0];
        for (pole, pair) in self.poles.iter_mut().zip(mix[1..].chunks_exact(2)) {
            let (band, low) = pole.tick(input);
            sum += band * pair[0] + low * pair[1];
        }
        sum
    }
}

// An offset changes the positive and negative knees. The even term
// controls the second harmonic independently. The following high-pass
// removes the DC component, including the transient after a level step.
fn clip(x: f64, shape: &[f64]) -> f64 {
    let z = (x + shape[0]).tanh();
    z * (1. + shape[1] * (1. - z * z)) + shape[2] * z * z
}

pub struct Drive {
    pre: Bank<18>,
    coupling: Bank<9>,
    post: Bank<18>,
    model: Model,
    history: [f64; 12],
    tone: [f64; 7],
    zero: [f64; 2],
    pub(super) dynamic: bool,
    primed: bool,
    stages: [crate::dynamic::Stage; 2],
    high: bool,
    rate: f64,
}
impl Drive {
    pub fn new(rate: f64, high: bool) -> Self {
        Self {
            pre: Bank::new(rate, 400., 1),
            coupling: Bank::new(rate, 22., 2),
            post: Bank::new(rate, 110., 1),
            model: [0.; 99],
            history: [0.; 12],
            tone: [0.; 7],
            zero: [0.; 2],
            high,
            dynamic: false,
            primed: false,
            stages: Default::default(),
            rate,
        }
    }
    pub fn update(&mut self, amount: f64, hz: f64, input_db: f64) {
        self.pre.cut.tune(hz, self.rate, CUTOFF_Q);
        // The two models are calibrated at half drive. Input gain is
        // linear in dB. Output trim tapers towards the end of the dial.
        let span = if self.high { 45. } else { 50. };
        let gain = 10_f64.powf(span * (amount - 0.5) / 20.);
        let trim = 10_f64.powf((7. * (1. - amount).powf(3.5_f64.log2()) - 2.) / 20.);
        // Fit the residual tilt of the two clipping stages independently.
        // The first four terms are a cubic in effective drive. Two linear
        // segments cover the change in slope below the first knee.
        let d = (amount + input_db / span).clamp(-0.35, 1.1);
        let x = (d - 0.4) * 1.4;
        let basis = [1., x, 2. * x * x - 1., x * (4. * x * x - 3.), (-d).max(0.), (0.24 - d).max(0.)];
        let surface = if self.high { &HIGH_TONE } else { &MID_TONE };
        self.tone = std::array::from_fn(|i| surface.iter().zip(basis).map(|(row, v)| row[i] * v).sum());
        // Moving the high-pass changes how much low-frequency energy
        // drives the shaper. Correct the resulting tilt around 800 Hz.
        if self.high {
            let h = (hz / 800.).log2() * 0.5;
            for (row, factor) in CROSSOVER.iter().zip([h, h * x, h * x * x, h * h]) {
                for (tap, weight) in self.tone.iter_mut().zip(row) {
                    *tap += weight * factor;
                }
            }
        }
        self.tone[0] += 1.;
        let shelf = if self.high {
            0.069 - 0.032 * amount
        } else {
            0.084 - 0.108 * amount
        };
        self.tone[1] -= 2. * shelf * (self.rate / 48000.).powi(2).min(4.);
        self.model = if self.dynamic {
            crate::dynamic::MODELS[usize::from(self.high)]
        } else if self.high {
            HIGH
        } else {
            MID
        };
        for value in &mut self.model[..37] {
            *value *= gain;
        }
        for value in &mut self.model[37..74] {
            *value *= trim;
        }
        if self.dynamic && !self.primed {
            let b = &crate::dynamic::KNEES[usize::from(self.high)];
            self.stages[0].prime(&self.model[96..], &b[0], self.rate);
            self.stages[1].prime(&self.model[93..96], &b[1], self.rate);
        }
        self.primed = self.dynamic;
        self.zero = [clip(0., &self.model[96..]), clip(0., &self.model[93..96])];
    }
    pub fn process(&mut self, input: f64) -> f64 {
        let p = &self.model;
        let mut shape = |i: usize, x: f64, k: &[f64]| {
            if self.dynamic {
                self.stages[i].tick(x, k, &crate::dynamic::KNEES[usize::from(self.high)][i], self.rate)
            } else {
                clip(x, k) - self.zero[i]
            }
        };
        let x = shape(0, self.pre.process(input, &p[..37]), &p[96..]);
        let y = shape(1, self.coupling.process(x, &p[74..93]), &p[93..96]);
        let z = self.post.process(y, &p[37..74]);
        // Six frames of delay keep the filter linear phase.
        let centre = self.history[6];
        self.history.rotate_left(1);
        let oldest = std::mem::replace(&mut self.history[11], z);
        let mut output = self.tone[0] * centre;
        for k in 1..=6 {
            let past = if k == 6 { oldest } else { self.history[5 - k] };
            output += self.tone[k] * (0.5 * (past + self.history[5 + k]) - centre);
        }
        output
    }
}
