//! One shared splitter feeding up to six instances of the ordinary compressor.
//! Internal detectors hear their band. An external detector gets the full
//! external bus, through its own high- and low-pass filters.
mod dynamic;
#[cfg(test)]
mod low_key_tests;
use super::{CompressorConfig, CompressorProcessor, Glide, MeterSnapshot, Model, Parallel, ProCControls, ProcessSpec, SidechainSource};
use multiband_dsp::BandSplitter;
use multiband_dsp::{LINEAR_DELAY, Phase};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompressionBand {
    pub controls: ProCControls,
    pub solo: bool,
    pub mute: bool,
    pub bypass: bool,
    pub mix: f64,
}

impl Default for CompressionBand {
    fn default() -> Self {
        Self {
            controls: ProCControls::default(),
            solo: false,
            mute: false,
            bypass: false,
            mix: 1.,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MultibandConfig {
    pub count: usize,
    pub phase: Phase,
    pub edges: [f64; 5],
    pub bands: [CompressionBand; 6],
    pub mix: f64,
    pub output_db: f64,
    pub lookahead_ms: f64,
    /// Where every band's wet signal sits, and the dry one beside it.
    pub parallel: Parallel,
}

impl Default for MultibandConfig {
    fn default() -> Self {
        Self {
            count: 3,
            phase: Phase::Dynamic,
            edges: comp::CROSSOVERS,
            bands: [CompressionBand::default(); 6],
            mix: 1.,
            output_db: 0.,
            lookahead_ms: 0.,
            parallel: Parallel::NONE,
        }
    }
}

pub struct MultiBandCompressor {
    spec: ProcessSpec,
    config: MultibandConfig,
    splitter: BandSplitter,
    processors: Vec<CompressorProcessor>,
    target: [f64; 6],
    level: [f64; 6],
    gain: f64,
    output: f64,
    smooth: f64,
    shelves: [dynamic::Shelf; 5],
    blend: [f64; 6],
    delay: Vec<[f64; 2]>,
    cursor: usize,
    key_delay: Vec<[f64; 2]>,
    key_cursor: usize,
    use_shelves: bool,
    /// How much of what's heard the shelves make, the summed bands the
    /// rest: all or nothing, but for a moment after a change.
    shelved: Glide,
    played: bool,
    pub reduction: [f64; 6],
    pub meter: MeterSnapshot,
}

/// An open-bottom external key should pass fundamentals up to the
/// cutoff without the droop of two coincident real poles. Use the
/// shared EQ's two Butterworth sections for a fourth-order low pass.
fn prepare_low_key(c: &mut ProCControls) -> bool {
    let hz = c.sidechain_lp_hz;
    if c.sc_source != SidechainSource::External
        || c.sidechain_hp_hz > 20.0
        || hz <= 20.0
        || hz >= 19_500.0
        || c.sc_eq.iter().any(super::SidechainBand::is_active)
        || c.style != comp::CompressionStyle::Clean
        || c.mode != super::DynamicsMode::DownwardComp
        || c.auto_release
    {
        return false;
    }
    c.sidechain_lp_hz = 20.0; // Bypass the ordinary low pass.
    // Pole pairs of the fourth-order Butterworth prototype, Q = 1 / (2 cos θ).
    const SECTION_Q: [f64; 2] = [0.541_196_100_146_197, 1.306_562_964_876_377];
    for (band, q) in c.sc_eq.iter_mut().zip(SECTION_Q) {
        *band = super::SidechainBand {
            shape: 4,
            freq_hz: hz,
            q,
            ..super::SidechainBand::default()
        };
    }
    // Hold for two cycles at the corner so slower fundamentals do not
    // repeatedly open the envelope. Cap the added hold at 20 ms.
    c.hold_ms = c.hold_ms.max((2000.0 / hz).min(20.0));
    true
}

impl MultiBandCompressor {
    #[must_use]
    pub fn new(rate: f64) -> Self {
        let spec = ProcessSpec::new(rate, 1).expect("valid compressor rate");
        let prepared = CompressorConfig::new(Model::ProC(ProCControls::default()))
            .prepare(spec)
            .expect("valid defaults");
        let mut bank = Self {
            spec,
            config: MultibandConfig {
                count: 0,
                ..Default::default()
            },
            splitter: BandSplitter::new(rate),
            processors: (0..6).map(|_| prepared.processor()).collect(),
            target: [1.; 6],
            level: [1.; 6],
            gain: 1.,
            output: 1.,
            shelves: Default::default(),
            blend: [1.; 6],
            delay: vec![[0.; 2]; (rate * 0.020).ceil() as usize + 1],
            cursor: 0,
            key_delay: vec![[0.; 2]; LINEAR_DELAY],
            key_cursor: 0,
            use_shelves: false,
            shelved: Glide::resting_at(0.),
            played: false,
            smooth: 1. - (-1. / (0.005 * rate)).exp(),
            reduction: [0.; 6],
            meter: MeterSnapshot::default(),
        };
        bank.apply(MultibandConfig::default());
        bank
    }

    pub fn apply(&mut self, mut cfg: MultibandConfig) {
        cfg.count = cfg.count.clamp(2, 6);
        let mut previous = 20. / 1.07;
        for (i, hz) in cfg.edges.iter_mut().take(cfg.count - 1).enumerate() {
            let max = (0.45 * self.spec.sample_rate()).min(20000.) / 1.07_f64.powi((cfg.count - 2 - i) as i32);
            *hz = hz.clamp((previous * 1.07_f64).min(max), max);
            previous = *hz;
        }
        let topology = cfg.count != self.config.count || cfg.phase != self.config.phase;
        if topology || cfg.edges != self.config.edges {
            for (s, hz) in self.shelves.iter_mut().zip(cfg.edges) {
                s.tune(hz, self.spec.sample_rate());
            }
            self.splitter.set_phase(cfg.phase);
            self.splitter.set_crossovers(&cfg.edges[..cfg.count - 1]);
        }
        // Solo/mute require isolated audio. TTM also has its own parallel
        // reference so it must retain its actual audio output.
        // So does a dry signal beside the bands. Past 100 % a band's gain
        // can cross zero, which no shelf's can.
        self.use_shelves = cfg.phase == Phase::Dynamic
            && cfg.parallel.is_none()
            && cfg.bands[..cfg.count].iter().all(|b| {
                !b.mute
                    && !b.solo
                    && b.controls.style != comp::CompressionStyle::Ttm
                    && b.controls.drive == 0.
                    && b.controls.output_gain_db == 0.
                    && !b.controls.auto_makeup
                    && cfg.mix * b.mix <= 1.
            });
        let enter = self.use_shelves && self.shelved.rests_at(0.);
        self.shelved.aim(if self.use_shelves { 1. } else { 0. }, self.spec.sample_rate());
        let solo = cfg.bands[..cfg.count].iter().any(|b| b.solo);
        for (i, b) in cfg.bands.iter().take(cfg.count).enumerate() {
            let mut c = b.controls;
            c.lookahead_ms = cfg.lookahead_ms;
            c.oversampling = super::OversampleFactor::Off;
            let sustained = i == 0 && prepare_low_key(&mut c);
            let mut model = CompressorConfig::new(Model::ProC(c));
            model.mix = if b.bypass { 0. } else { cfg.mix * b.mix };
            model.parallel = cfg.parallel;
            if let Ok(prepared) = model.prepare(self.spec) {
                let _ = self.processors[i].apply(&prepared);
                self.processors[i].use_sustained_recovery(sustained);
            }
            self.target[i] = if b.mute || (solo && !b.solo) { 0. } else { 1. };
        }
        self.output = 10_f64.powf(cfg.output_db / 20.);
        self.config = cfg;
        if enter {
            self.enter_shelves();
        }
        if topology {
            self.reset();
        }
        if !self.played {
            self.shelved.snap();
        }
    }

    /// See [`CompressorProcessor::come_back`].
    pub fn come_back(&mut self) {
        for processor in &mut self.processors {
            processor.come_back();
        }
    }

    /// The shelves start from nothing, at the gains as set: what they held
    /// is from when they were last heard.
    fn enter_shelves(&mut self) {
        for shelf in &mut self.shelves {
            shelf.reset();
        }
        self.blend = self
            .config
            .bands
            .map(|b| if b.bypass { 0. } else { (b.mix * self.config.mix).min(1.) });
    }

    /// Each band hears its own key on a rolling seek.
    pub fn land(&mut self) {
        for processor in &mut self.processors {
            processor.land();
        }
    }

    pub fn reset(&mut self) {
        self.splitter.reset();
        for processor in &mut self.processors {
            processor.reset();
        }
        self.enter_shelves();
        self.shelved.snap();
        self.delay.fill([0.; 2]);
        self.key_delay.fill([0.; 2]);
        self.level = self.target;
        self.gain = self.output;
        self.reduction = [0.; 6];
        self.meter = MeterSnapshot::default();
    }

    #[must_use]
    pub fn latency(&self) -> usize {
        self.processors[0].latency_samples() + if self.config.phase == Phase::Linear { LINEAR_DELAY } else { 0 }
    }

    pub fn process_frame(&mut self, input: [f64; 2], key: [f64; 2]) -> [f64; 2] {
        self.played = true;
        let key = if self.config.phase == Phase::Linear {
            let delayed = core::mem::replace(&mut self.key_delay[self.key_cursor], key);
            self.key_cursor = (self.key_cursor + 1) % LINEAR_DELAY;
            delayed
        } else {
            key
        };
        let mut left = [0.; 6];
        let mut right = [0.; 6];
        self.splitter.tick(input[0], input[1], &mut left, &mut right);
        let mut out = [0.; 2];
        let mut gr = 0_f64;
        let mut raw = [0.; 6];
        for i in 0..self.config.count {
            let audio = [left[i], right[i]];
            let b = &self.config.bands[i];
            let cell = &mut self.processors[i];
            let wet = if b.controls.sc_source == SidechainSource::External {
                cell.process_frame_with_sidechain(audio, key)
            } else {
                cell.process_frame(audio)
            };
            self.level[i] += self.smooth * (self.target[i] - self.level[i]);
            for ch in 0..2 {
                out[ch] += wet[ch] * self.level[i];
            }
            let [l, r] = cell.gain_reduction_db();
            raw[i] = if l.abs() > r.abs() { l } else { r };
            self.reduction[i] = if b.bypass { 0. } else { raw[i] };
            if self.reduction[i].abs() > gr.abs() {
                gr = self.reduction[i];
            }
        }
        self.delay[self.cursor] = input;
        let at = (self.cursor + self.delay.len() - self.processors[0].lookahead_samples()) % self.delay.len();
        self.cursor = (self.cursor + 1) % self.delay.len();
        if self.shelved.rests_at(1.) {
            out = self.dynamic_output(self.delay[at], raw);
        } else if !self.shelved.rests_at(0.) {
            let shelved = self.dynamic_output(self.delay[at], raw);
            let much = self.shelved.step();
            out = core::array::from_fn(|ch| much.mul_add(shelved[ch] - out[ch], out[ch]));
        }
        self.gain += self.smooth * (self.output - self.gain);
        let out = out.map(|x| x * self.gain);
        let db = |x: f64| 20. * x.abs().max(1e-6).log10();
        self.meter = MeterSnapshot {
            input_db: input.map(db),
            output_db: out.map(db),
            reduction_db: [gr; 2],
        };
        out
    }

    fn dynamic_output(&mut self, mut audio: [f64; 2], raw: [f64; 6]) -> [f64; 2] {
        let mut higher = 1.;
        for i in (0..self.config.count).rev() {
            let b = self.config.bands[i];
            let target = if b.bypass { 0. } else { (b.mix * self.config.mix).min(1.) };
            self.blend[i] += self.smooth * (target - self.blend[i]);
            let gain = 1. + self.blend[i] * (10_f64.powf(-raw[i] / 20.) - 1.);
            if i == self.config.count - 1 {
                audio = audio.map(|x| x * gain);
            } else {
                self.shelves[i].process(&mut audio, gain / higher);
            }
            higher = gain;
        }
        audio
    }
}

/// Hann-windowed Goertzel measurements on the display thread.
#[must_use]
pub fn spectrum(window: &[f32], rate: f64) -> Vec<f32> {
    let size = window.len() as f64;
    let samples: Vec<_> = window
        .iter()
        .enumerate()
        .map(|(i, x)| f64::from(*x) * (1. - (core::f64::consts::TAU * i as f64 / size).cos()))
        .collect();
    (0..96)
        .map(|i| {
            let hz = 20. * 1000_f64.powf(f64::from(i) / 95.);
            let c = 2. * (core::f64::consts::TAU * hz / rate).cos();
            let (a, b) = samples.iter().fold((0., 0.), |(a, b), x| (x + c * a - b, a));
            let power = (a * a + b * b - c * a * b) * 4. / (size * size);
            (10. * power.max(1e-12).log10()) as f32
        })
        .collect()
}
