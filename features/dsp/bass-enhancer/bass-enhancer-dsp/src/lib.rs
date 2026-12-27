//! Stereo, parallel low-band harmonic generator. All storage is prepared at construction.
#![forbid(unsafe_code)]
mod curves;
mod filter;
mod resample;
use filter::{Corner, Filter, Mode, pole};

pub type Settings = [f64; 15];

#[derive(Default)]
struct Channel {
    dry: [Filter; 3],
    wet: [Filter; 3],
    memory: [[f64; 2]; 3],
    converter: resample::Resampler,
}

struct Shape {
    weights: [f64; 35],
    poles: [f64; 3],
    twice: bool,
}

impl Shape {
    fn new(rate: f64, amount: f64, twice: bool) -> Self {
        let x = amount.clamp(0., 1.) * 10.;
        let i = (x as usize).min(9);
        let weights = core::array::from_fn(|j| {
            let a = curves::WEIGHTS[i][j];
            a + (x - i as f64) * (curves::WEIGHTS[i + 1][j] - a)
        });
        let scale = if twice { 2. } else { 1. };
        let poles = [80., 240., 720.].map(|hz| (core::f64::consts::PI * hz / (rate * scale)).tan());
        Self { weights, poles, twice }
    }

    fn rectify(&self, x: f64, memory: &mut [[f64; 2]; 3]) -> f64 {
        let mut y = self.weights[0] * x + self.weights[1] * x.abs();
        for (([signal, envelope], g), w) in memory.iter_mut().zip(self.poles).zip(self.weights[2..].chunks_exact(11)) {
            let a = pole(signal, x, g);
            let b = pole(envelope, x.abs(), g);
            let terms = [
                a,
                b,
                a.abs(),
                (x - a).abs(),
                (x.abs() - b).abs(),
                (x - b).abs(),
                (x + b).abs(),
                (a + 0.5 * b).abs(),
                (a - 0.5 * b).abs(),
                (x - 0.5 * a).abs(),
                (x - 1.5 * a).abs(),
            ];
            y += terms.into_iter().zip(w).map(|(v, c)| v * c).sum::<f64>();
        }
        y
    }
}

pub struct Enhancer {
    rate: f64,
    settings: Settings,
    midi: Option<u8>,
    channels: [Channel; 2],
    root: Corner,
    upper: Corner,
    polarity: f64,
    shape: Shape,
    input: f64,
    output: f64,
    boost: f64,
    delay: Vec<[f64; 2]>,
    lag: f64,
    target: f64,
    slew: f64,
    priming: Option<usize>,
    cursor: usize,
    bypass: [[f32; 2]; 3],
}

impl Enhancer {
    /// Forget envelope followers and delayed samples from the previous passage.
    pub fn restart_dynamics(&mut self) {
        self.channels = Default::default();
        self.delay.fill([0.; 2]);
        self.cursor = 0;
        self.bypass = Default::default();
    }
    #[must_use]
    pub fn new(rate: f64) -> Self {
        let root = Corner::new(rate, 80., 2);
        let mut effect = Self {
            rate,
            settings: bass_enhancer::DEFAULTS,
            midi: None,
            channels: Default::default(),
            root,
            upper: root,
            polarity: 1.,
            shape: Shape::new(rate, 0.5, false),
            input: 1.,
            output: 1.,
            boost: 0.,
            delay: vec![[0.; 2]; (rate * 0.1).ceil() as usize + 1],
            lag: 0.,
            target: 0.,
            slew: 1. - (-4.00957372 / rate).exp(),
            priming: None,
            cursor: 0,
            bypass: Default::default(),
        };
        effect.set(effect.settings);
        effect
    }

    pub fn note_on(&mut self, key: u8) {
        if self.settings[9].round() == 2. {
            self.midi = Some(key);
            self.tune();
        }
    }

    fn tune(&mut self) {
        let s = self.settings;
        let note = match s[9].round() as u8 {
            1 => Some(s[10].round() + 21.),
            2 => self.midi.map(f64::from),
            _ => None,
        };
        let hz = note.map_or(s[0], |m| 440. * ((m - 69.) / 12.).exp2()).clamp(20., 320.);
        let rate = if s[7] >= 0.5 { self.rate * 2. } else { self.rate };
        let order = 1 << s[5].round().clamp(0., 2.) as usize;
        self.root = Corner::new(rate, hz, order);
        self.upper = Corner::new(rate, hz * s[4].exp2(), order);
        self.polarity = if order == 1 { -1. } else { 1. };
    }

    /// Plain values in slot order.
    pub fn set(&mut self, s: Settings) {
        if s[5].round() != self.settings[5].round() || (s[7] >= 0.5) != self.shape.twice {
            self.channels = Default::default();
        }
        self.settings = s;
        self.tune();
        self.shape = Shape::new(self.rate, s[1], s[7] >= 0.5);
        let gain = |db: f64| if db <= -96. { 0. } else { 10f64.powf(db / 20.) };
        self.input = gain(s[11]);
        self.output = gain(s[12]);
        let x = s[2].clamp(0., 1.) * 100.;
        let i = (x as usize).min(99);
        self.boost = curves::BOOST[i] + (x - i as f64) * (curves::BOOST[i + 1] - curves::BOOST[i]);
        self.target = s[6].clamp(0., 100.) * self.rate * 0.001;
    }

    #[must_use]
    pub fn latency(&self) -> u32 {
        if self.shape.twice { 3 } else { 0 }
    }

    /// At startup the return begins moving to its delay after the first host block.
    pub fn begin_block(&mut self, frames: usize) {
        self.priming.get_or_insert(frames);
    }

    /// One stereo frame, plus the isolated harmonic return for metering.
    pub fn tick(&mut self, input: [f32; 2]) -> ([f32; 2], [f32; 2]) {
        let s = self.settings;
        let bypassed = if self.shape.twice {
            let first = self.bypass[0];
            self.bypass.rotate_left(1);
            self.bypass[2] = input;
            first
        } else {
            input
        };
        if s[13] < 0.5 || s[14] >= 0.5 {
            return (bypassed, [0.; 2]);
        }
        let mut dry = [0.; 2];
        let mut wet = [0.; 2];
        let mut samples = [[0.; 2]; 2];
        for (i, ch) in self.channels.iter_mut().enumerate() {
            let x = f64::from(input[i]) * self.input;
            samples[i] = if self.shape.twice { ch.converter.up(x) } else { [x, 0.] };
        }
        for (i, ch) in self.channels.iter_mut().enumerate() {
            let mut process = |phase: usize| {
                let x = samples[i][phase];
                // Narrow only the signal feeding the rectifiers. Mixing their
                // outputs would discard the intermodulation between channels.
                let mono = 0.5 * (samples[0][phase] + samples[1][phase]);
                let source = x + s[3] * (mono - x);
                let [a, b, c] = &mut ch.dry;
                let y = self.root.run(a, x, Mode::Phase);
                let y = self.root.run(b, y, Mode::Phase);
                let dry = self.upper.run(c, y, Mode::Phase);
                let [a, b, c] = &mut ch.wet;
                let u = self.polarity * self.root.run(a, source, Mode::Low);
                let v = self.shape.rectify(u, &mut ch.memory);
                let v = self.root.run(b, v, Mode::High);
                [dry, self.upper.run(c, v, Mode::Low)]
            };
            [dry[i], wet[i]] = if self.shape.twice {
                ch.converter.down(process(0), process(1))
            } else {
                process(0)
            };
        }
        let len = self.delay.len();
        self.delay[self.cursor] = wet;
        let remaining = self.priming.get_or_insert(0);
        if *remaining > 0 {
            *remaining -= 1;
        } else {
            self.lag += self.slew * (self.target - self.lag);
        }
        let index = (self.cursor + len - self.lag as usize) % len;
        let now = self.delay[index];
        let previous = self.delay[(index + len - 1) % len];
        let wet: [f64; 2] = core::array::from_fn(|i| now[i] + self.lag.fract() * (previous[i] - now[i]));
        self.cursor = (self.cursor + 1) % len;
        let harmonics = wet.map(|v| v * self.boost);
        let out = core::array::from_fn(|i| {
            let clean = if s[8] >= 0.5 { 0. } else { dry[i] };
            ((clean + harmonics[i]) * self.output) as f32
        });
        (out, harmonics.map(|v| v as f32))
    }
}

#[cfg(test)]
mod tests;
