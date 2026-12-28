//! Mono low channel. The crossover feeds the detector. The fixed voicing
//! belongs to the low channel even with both cabinet slots off.
use eq_dsp::{BiquadCoefficients as Section, Error, FilterProcessor, PreparedFilter};
use std::f64::consts::{FRAC_1_SQRT_2, PI};

fn polynomial(rate: f64, hz: f64, q: f64) -> [f64; 3] {
    let k = 1. / (PI * hz / rate).tan();
    [1. + k / q + k * k, 2. - 2. * k * k, 1. - k / q + k * k]
}

fn filter(rate: f64, sections: &[Section]) -> Result<FilterProcessor, Error> {
    Ok(FilterProcessor::new(&PreparedFilter::from_coefficients(rate, sections)?))
}

fn voicing(rate: f64) -> Result<FilterProcessor, Error> {
    // Numerator and denominator frequency/Q pairs fitted to the residual
    // after dividing out the variable low-pass. No cabinet impulse data.
    let pairs = [
        (100.00211, 2.56502, 100.00444, 3.97373),
        (867.98911, 0.86324, 183.74423, 0.83575),
        (121.36538, 0.68039, 151.83790, 0.13484),
        (38.61632, 0.36064, 88.79729, 0.95654),
        (410.30149, 0.51054, 1366.78649, 1.24985),
        (2067.71473, 0.55855, 780.08888, 0.18440),
        (31.47564, 0.78928, 69.47904, 0.64353),
    ];
    let gain = 0.72060 / (PI * 28.88686 / rate).tan().powi(2);
    let hp = Section::new([gain, -2. * gain, gain], polynomial(rate, 28.88686, 1.01363))?;
    let mut sections = [hp; 8];
    for (section, (zero, zq, pole, pq)) in sections[1..].iter_mut().zip(pairs) {
        *section = Section::new(polynomial(rate, zero, zq), polynomial(rate, pole, pq))?;
    }
    filter(rate, &sections)
}

fn crossover(rate: f64, hz: f64) -> Result<Section, Error> {
    // A slight departure from the nominal pole at the lower stop.
    let weight = ((100. - hz) / 30.).clamp(0., 1.);
    let (shift, damping) = match rate as u32 {
        44100 => (0.038, 0.0003),
        96000 => (0.044, 0.000612),
        _ => (0.038, 0.000425),
    };
    Section::new([1., 2., 1.], polynomial(rate, hz + shift * weight, 0.85 - damping * weight))
}

// At 44.1 kHz the measured low path has energy before the compensated
// impulse. Four frames of look-ahead let a short phase correction place
// it relative to the upper paths. 96 kHz needs no extra delay.
fn correction(rate: f64) -> &'static [f64] {
    match rate as u32 {
        44100 => &[
            -0.07772699,
            0.16197056,
            -0.29254965,
            0.98119162,
            0.33861981,
            -0.14819912,
            0.10446445,
            -0.06744173,
        ],
        96000 => &[1.47467024, -1.31055275, 1.15878562, -0.32232815],
        _ => &[],
    }
}
pub struct Low {
    history: [f64; 8],
    phase: &'static [f64],
    crossover: FilterProcessor,
    voice: FilterProcessor,
    attack: f64,
    release: f64,
    reduction: f64,
    threshold: f64,
    makeup: f64,
}

impl Low {
    pub fn reset_reduction(&mut self) {
        self.reduction = 0.;
    }
    pub fn new(rate: f64, hz: f64, amount: f64) -> Result<Self, Error> {
        let low = crossover(rate, hz)?;
        Ok(Self {
            history: [0.; 8],
            phase: correction(rate),
            crossover: filter(rate, &[low])?,
            voice: voicing(rate)?,
            attack: 1. - (-1000. / (rate * 16.37833)).exp(),
            release: (-1000. / (rate * 219.09393)).exp(),
            reduction: 0.,
            threshold: -40.34387 * amount,
            makeup: 12. * amount,
        })
    }
    pub fn update(&mut self, rate: f64, hz: f64, amount: f64) {
        self.threshold = -40.34387 * amount;
        self.makeup = 12. * amount;
        if let Ok(section) = crossover(rate, hz)
            && let Ok(filter) = PreparedFilter::from_coefficients(rate, &[section])
        {
            self.crossover.install(&filter);
        }
    }
    pub fn gain_reduction(&self) -> f64 {
        self.reduction
    }
    pub fn process(&mut self, mono: f64) -> f64 {
        let value = self.crossover.process_sample(mono);
        // Ease into compression across a 2.58 dB knee. At its upper edge
        // both the level and slope join the linear over-threshold curve.
        let level = 20. * value.abs().max(1e-12).log10() - self.threshold + 1.57303;
        let over = if level < 1.29 {
            (level + 1.29).max(0.).powi(2) / 5.16
        } else {
            level
        };
        let knee = (1. - over / 3.938).max(0.);
        let target = over * (0.57765 + 0.39428 * over / (47.12325 + over)) * (1. + 0.419 * knee * knee);
        // The detector decays even as it attacks. Bigger excursions
        // approach the target faster, without a discontinuity at onset.
        let delta = (target - self.reduction).max(0.);
        self.reduction = self.release * self.reduction + self.attack * delta * (1. + 15.20817 * delta / (9.09079 + delta));
        let gain = self.makeup - self.reduction - 0.058 * self.reduction.min(1.);
        let output = self.voice.process_sample(value * 10_f64.powf(gain / 20.));
        if self.phase.is_empty() {
            return output;
        }
        self.history.rotate_right(1);
        self.history[0] = output;
        self.phase.iter().zip(self.history).map(|(c, x)| c * x).sum()
    }
}

pub const CENTRES: [f64; 6] = [100., 250., 500., 1000., 1500., 5000.];

pub fn equalizer(rate: f64, gains: [f64; 6]) -> Result<PreparedFilter, Error> {
    let mut sections = [Section::new([1., 0., 0.], [1., 0., 0.])?; 6];
    for (i, (&hz, gain)) in CENTRES.iter().zip(gains).enumerate() {
        let a = 10_f64.powf(gain / 40.);
        let w = 2. * PI * hz / rate;
        let alpha = w.sin() / (2. * FRAC_1_SQRT_2);
        let c = w.cos();
        sections[i] = if i == 0 || i == 5 {
            let side = if i == 0 { 1. } else { -1. };
            let u = a + 1.;
            let v = a - 1.;
            let t = 2. * a.sqrt() * alpha;
            let b = u - side * v * c;
            let d = u + side * v * c;
            Section::new(
                [a * (b + t), 2. * a * (side * v - u * c), a * (b - t)],
                [d + t, -2. * (side * v + u * c), d - t],
            )?
        } else {
            Section::new([1. + alpha * a, -2. * c, 1. - alpha * a], [1. + alpha / a, -2. * c, 1. - alpha / a])?
        };
    }
    PreparedFilter::from_coefficients(rate, &sections)
}
