//! Frequency-selective sidechain and complementary split around Studio's compressor.
#![forbid(unsafe_code)]
use dsp_core::audio::biquad::{Biquad, FilterType};
use dynamics_dsp::comp::{
    AttackRelease, Compressor, DynamicsCurve, OversampleFactor, PeakRmsDetector, StereoLinkMode, StereoOversampler, Transparent,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    SingleVocal,
    Allround,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Band {
    Wide,
    Split(OversampleFactor),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Monitor {
    Output,
    Detection,
    Listen,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Config {
    pub mode: Mode,
    pub band: Band,
    pub monitor: Monitor,
    pub channel: StereoLinkMode,
    pub external: bool,
    pub threshold_db: f64,
    pub range_db: f64,
    pub high_pass_hz: f64,
    pub low_pass_hz: f64,
    pub split_hz: f64,
    pub lookahead_ms: f64,
    pub link: f64,
    pub output_db: f64,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            mode: Mode::SingleVocal,
            band: Band::Wide,
            monitor: Monitor::Output,
            channel: StereoLinkMode::Stereo,
            external: false,
            threshold_db: -30.,
            range_db: 6.,
            high_pass_hz: 4500.,
            low_pass_hz: 11000.,
            split_hz: 5000.,
            lookahead_ms: 5.,
            link: 1.,
            output_db: 0.,
        }
    }
}
#[derive(Clone, Copy)]
pub struct Prepared {
    config: Config,
    rate: f64,
    ahead: usize,
    factor: OversampleFactor,
    trim: f64,
}
impl Config {
    #[must_use]
    pub fn prepare(self, rate: f64) -> Prepared {
        let rate = if rate.is_finite() { rate.clamp(8000., 768000.) } else { 48000. };
        let factor = match self.band {
            Band::Wide => OversampleFactor::Off,
            Band::Split(f) => f,
        };
        Prepared {
            config: self,
            rate,
            ahead: (rate * self.lookahead_ms.clamp(0., 15.) * 0.001).round() as usize,
            factor,
            trim: 10_f64.powf(self.output_db / 20.),
        }
    }
}
type Cell = Compressor<PeakRmsDetector, DynamicsCurve, AttackRelease, Transparent>;
impl Prepared {
    #[must_use]
    pub fn latency(&self) -> usize {
        self.ahead + self.factor.latency_samples()
    }
    #[must_use]
    pub fn processor(self) -> Processor {
        let rate = self.rate;
        let mut p = Processor {
            target: self,
            current: self.config,
            trim: self.trim,
            remaining: 0,
            memory: vec![[0.; 4]; (rate * 0.015).ceil() as usize + OversampleFactor::X8.latency_samples() + 1],
            cursor: 0,
            cells: std::array::from_fn(|_| {
                Compressor::new(
                    PeakRmsDetector::new(rate, 2., 1., 1.),
                    DynamicsCurve {
                        ratio: 8.,
                        knee_db: 4.,
                        ..Default::default()
                    },
                    AttackRelease::new(rate, 1., 25.),
                    Transparent,
                )
            }),
            hp: Biquad::new(),
            lp: Biquad::new(),
            air: Biquad::new(),
            voice: Default::default(),
            average: 1. - (-1. / (rate * 0.003)).exp(),
            split: Default::default(),
            pole: 0.,
            os: StereoOversampler::new(1, self.factor),
            detection: 0.,
            reduction: 0.,
        };
        p.filters();
        p
    }
}

/// Relative band energy rejects voiced harmonics. Energy above the speech
/// band discounts broadband metallic attacks. A delayed correlation measures
/// periodicity to discount sustained high partials.
#[derive(Default)]
struct Evidence {
    total: f64,
    band: f64,
    air: f64,
    correlation: f64,
    past: f64,
    buffer: [f64; 32],
    cursor: usize,
}
impl Evidence {
    fn weight(&mut self, x: f64, band: f64, air: f64, a: f64, lag: usize) -> f64 {
        let past = self.buffer[(self.cursor + 32 - lag) % 32];
        self.buffer[self.cursor] = band;
        self.cursor = (self.cursor + 1) % 32;
        self.total += a * (x * x - self.total);
        self.band += a * (band * band - self.band);
        self.air += a * (air * air - self.air);
        self.correlation += a * (past * band - self.correlation);
        self.past += a * (past * past - self.past);
        let ratio = self.band / (self.total + 1e-14);
        let periodic = self.correlation.abs() / (self.band * self.past + 1e-28).sqrt();
        let metallic = self.air / (self.band + 1e-14);
        ((ratio - 0.055) * 7.).clamp(0., 1.) * ((0.95 - periodic) * 4.).clamp(0., 1.) * ((0.65 - metallic) * 3.).clamp(0., 1.)
    }
}
pub struct Processor {
    target: Prepared,
    current: Config,
    trim: f64,
    remaining: usize,
    memory: Vec<[f64; 4]>,
    cursor: usize,
    cells: [Cell; 2],
    hp: Biquad,
    lp: Biquad,
    air: Biquad,
    voice: [Evidence; 2],
    average: f64,
    os: StereoOversampler,
    split: [f64; 2],
    pole: f64,
    detection: f64,
    reduction: f64,
}
fn encode([l, r]: [f64; 2], mode: StereoLinkMode) -> [f64; 2] {
    match mode {
        StereoLinkMode::Stereo => [l, r],
        StereoLinkMode::MidOnly => [(l + r) * 0.5, 0.],
        StereoLinkMode::SideOnly => [(l - r) * 0.5, 0.],
    }
}
fn decode([l, r]: [f64; 2], mode: StereoLinkMode) -> [f64; 2] {
    match mode {
        StereoLinkMode::Stereo => [l, r],
        StereoLinkMode::MidOnly => [l, l],
        StereoLinkMode::SideOnly => [l, -l],
    }
}
impl Processor {
    /// Clear the delayed signal and the speech and gain detectors in place.
    pub fn reset(&mut self) {
        self.memory.fill([0.; 4]);
        self.cursor = 0;
        for cell in &mut self.cells {
            cell.reset();
        }
        self.hp.reset();
        self.lp.reset();
        self.air.reset();
        self.voice = Default::default();
        self.split = [0.; 2];
        self.os.reset();
        self.detection = 0.;
        self.reduction = 0.;
    }
    pub fn latency(&self) -> usize {
        self.target.latency()
    }
    pub fn reduction_db(&self) -> f64 {
        self.reduction
    }
    pub fn detection_peak(&self) -> f64 {
        self.detection
    }
    /// Rate changes require a fresh processor. All delay taps and FIR stages
    /// for live edits already exist when the first block arrives.
    pub fn apply(&mut self, config: Config) {
        self.target = config.prepare(self.target.rate);
        self.os.set_factor(self.target.factor);
        self.remaining = (self.target.rate * 0.005) as usize;
    }
    fn filters(&mut self) {
        let c = self.current;
        let rate = self.target.rate;
        let limit = rate * 0.47;
        let low = c.high_pass_hz.min(c.low_pass_hz).clamp(20., limit);
        let high = c.high_pass_hz.max(c.low_pass_hz).clamp(20., limit);
        let q = std::f64::consts::FRAC_1_SQRT_2;
        self.hp.set(FilterType::Highpass, low, q, rate);
        self.lp.set(FilterType::Lowpass, high, q, rate);
        self.air.set(FilterType::Highpass, 14000f64.min(limit), q, rate);
        let k = (std::f64::consts::PI * c.split_hz.clamp(20., limit) / (rate * self.target.factor.ratio() as f64)).tan();
        self.pole = 1. / (1. + k);
    }
    fn smooth(&mut self) {
        if self.remaining == 0 {
            return;
        }
        let n = self.remaining as f64;
        let to = self.target.config;
        let c = &mut self.current;
        c.threshold_db += (to.threshold_db - c.threshold_db) / n;
        c.range_db += (to.range_db - c.range_db) / n;
        c.link += (to.link - c.link) / n;
        c.high_pass_hz += (to.high_pass_hz - c.high_pass_hz) / n;
        c.low_pass_hz += (to.low_pass_hz - c.low_pass_hz) / n;
        c.split_hz += (to.split_hz - c.split_hz) / n;
        self.trim += (self.target.trim - self.trim) / n;
        self.remaining -= 1;
        if self.remaining.is_multiple_of(8) {
            self.filters();
        }
    }
    fn detect(&mut self, key: [f64; 2]) -> ([f64; 2], [f64; 2]) {
        let c = self.target.config;
        let lag = (self.target.rate / 7000.).round().clamp(1., 31.) as usize;
        let mut gains = [0.; 2];
        let mut audition = [0.; 2];
        self.detection = 0.;
        self.reduction = 0.;
        for (i, x) in encode(key, c.channel).into_iter().enumerate() {
            let band = self.lp.tick(self.hp.tick(x, i), i);
            audition[i] = band;
            let signal = match c.mode {
                Mode::Allround => band,
                Mode::SingleVocal => band * self.voice[i].weight(x, band, self.air.tick(x, i), self.average, lag),
            };
            self.detection = self.detection.max(signal.abs());
            let cell = &mut self.cells[i];
            cell.gain_computer.threshold_db = self.current.threshold_db;
            cell.gain_computer.range_db = self.current.range_db;
            gains[i] = cell.process_with_sidechain(1., signal);
            self.reduction = self.reduction.max(cell.gain_reduction_db());
        }
        let linked = gains[0].min(gains[1]);
        (
            decode(audition, c.channel),
            gains.map(|g| 1. - g + self.current.link * (g - linked)),
        )
    }
    fn removed(&mut self, input: [f64; 2], amount: [f64; 2]) -> [f64; 2] {
        let c = self.target.config;
        let [l, r] = encode(input, c.channel);
        let mut left = [l];
        let mut right = [r];
        self.os.process_block(&mut left, &mut right, None, |ls, rs, _| {
            for (i, channel) in [ls, rs].into_iter().enumerate() {
                for sample in channel {
                    if matches!(c.band, Band::Split(_)) {
                        // Complementary bilinear one-pole split. Keep dry intact
                        // and subtract only the attenuated part of the highs.
                        let high = self.pole * (*sample - self.split[i]);
                        self.split[i] = *sample - high + (1. - self.pole) * (*sample - self.split[i]);
                        *sample = high;
                    }
                    *sample *= amount[i];
                }
            }
        });
        decode([left[0], right[0]], c.channel)
    }
    fn tap(&self, delay: usize) -> [f64; 4] {
        self.memory[(self.cursor + self.memory.len() - delay) % self.memory.len()]
    }
    pub fn process(&mut self, input: [f64; 2], external: Option<[f64; 2]>) -> [f64; 2] {
        self.smooth();
        let c = self.target.config;
        let key = if c.external { external.unwrap_or_default() } else { input };
        let (audition, amount) = self.detect(key);
        self.memory[self.cursor] = [input[0], input[1], audition[0], audition[1]];
        let [l, r, _, _] = self.tap(self.target.ahead);
        let [dl, dr, al, ar] = self.tap(self.latency());
        self.cursor = (self.cursor + 1) % self.memory.len();
        let delta = self.removed([l, r], amount);
        match c.monitor {
            Monitor::Detection => [al, ar],
            Monitor::Listen => delta,
            Monitor::Output => [(dl - delta[0]) * self.trim, (dr - delta[1]) * self.trim],
        }
    }
}
#[cfg(test)]
mod tests;
