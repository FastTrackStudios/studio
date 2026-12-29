//! Wow and flutter modulation for tape delay.
//!
//! Wow uses a cosine LFO plus Ornstein-Uhlenbeck stochastic drift (from
//! ChowDSP/ZetaCarinaeModules). Flutter uses three harmonically related
//! oscillators with distinct amplitudes and phase offsets.

use std::f64::consts::PI;

use dsp_core::audio::delay_line::DelayLine;
use dsp_core::audio::envelope::EnvelopeFollower;
use dsp_core::audio::prng::XorShift32;
use dsp_core::num;

/// Wobble/LFO waveform shapes for wow modulation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WobbleShape {
    Sine,
    Triangle,
    Square,
    SampleAndHold,
    Random,
}

impl WobbleShape {
    pub const COUNT: usize = 5;

    #[must_use]
    pub const fn from_index(i: usize) -> Self {
        match i {
            1 => Self::Triangle,
            2 => Self::Square,
            3 => Self::SampleAndHold,
            4 => Self::Random,
            // 0 and anything out of range.
            _ => Self::Sine,
        }
    }

    #[must_use]
    pub const fn to_index(self) -> usize {
        match self {
            Self::Sine => 0,
            Self::Triangle => 1,
            Self::Square => 2,
            Self::SampleAndHold => 3,
            Self::Random => 4,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Sine => "Sine",
            Self::Triangle => "Triangle",
            Self::Square => "Square",
            Self::SampleAndHold => "S&H",
            Self::Random => "Random",
        }
    }
}

// r[impl delay.modulation.flutter]
/// Three-oscillator flutter LFO (from `ChowDSP` `AnalogTapeModel` via qdelay).
///
/// Oscillators at fundamental, 2x, and 3x frequency with distinct amplitudes
/// and phase offsets produce a complex, non-repeating modulation pattern.
pub struct Flutter {
    pub rate: f64,
    pub depth: f64,
    phase: f64,
    /// Pinch-wheel component: quasi-periodic at an INCOMMENSURATE
    /// multiple of the capstan rate (the Echoplex flutter measurements
    /// decompose into capstan + pinch-wheel + drift; two rationally
    /// unrelated rates never repeat, which reads as "mechanical").
    pinch_phase: f64,
    sample_rate: f64,
    amp1: f64,
    amp2: f64,
    amp3: f64,
    amp_pinch: f64,
}

impl Default for Flutter {
    fn default() -> Self {
        Self::new()
    }
}

impl Flutter {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            rate: 0.3,
            depth: 0.0,
            phase: 0.0,
            pinch_phase: 0.0,
            sample_rate: 48000.0,
            amp1: 0.0,
            amp2: 0.0,
            amp3: 0.0,
            amp_pinch: 0.0,
        }
    }

    pub fn set_sample_rate(&mut self, sr: f64) {
        self.sample_rate = sr;
        self.update_amps();
    }

    fn update_amps(&mut self) {
        // Samples at 48 kHz (from qdelay), and as long a time at any rate.
        let scale = self.sample_rate / 48_000.0;
        self.amp1 = -230.0 * 1000.0 / 48_000.0 * scale;
        self.amp2 = -80.0 * 1000.0 / 48_000.0 * scale;
        self.amp3 = -99.0 * 1000.0 / 48_000.0 * scale;
        self.amp_pinch = -60.0 * 1000.0 / 48_000.0 * scale;
    }

    /// Returns modulation offset in samples.
    pub fn tick(&mut self) -> f64 {
        let d2 = self.depth * self.depth; // Squared for nonlinear response
        let phase_inc = 2.0 * PI * self.rate / self.sample_rate;
        self.phase += phase_inc;
        if self.phase > 2.0 * PI {
            self.phase -= 2.0 * PI;
        }

        // Pinch wheel: 2.39486× the capstan rate (irrational-ish ratio
        // — the combined pattern never repeats).
        self.pinch_phase += phase_inc * 2.39486;
        if self.pinch_phase > 2.0 * PI {
            self.pinch_phase -= 2.0 * PI;
        }

        let p = self.phase;
        let lfo = self.amp_pinch.mul_add(
            (self.pinch_phase + PI / 3.0).cos(),
            self.amp3.mul_add(
                (3.0_f64.mul_add(p, -(PI / 10.0))).cos(),
                self.amp2.mul_add((2.0_f64.mul_add(p, 13.0 * PI / 4.0)).cos(), self.amp1 * p.cos()),
            ),
        );

        lfo * d2
    }

    pub const fn reset(&mut self) {
        self.phase = 0.0;
        self.pinch_phase = 0.0;
    }
}

// r[impl delay.modulation.wow]
// r[impl delay.modulation.wow.ou-process]
/// Wow modulation: cosine LFO + Ornstein-Uhlenbeck stochastic drift.
///
/// The OU process generates slow, continuous random drift that models real
/// tape transport irregularities — partially periodic, partially random.
pub struct Wow {
    pub rate: f64,
    pub depth: f64,
    pub drift: f64,
    /// LFO waveform shape.
    pub shape: WobbleShape,
    /// Phase offset (0.0-1.0) for L/R sync control.
    pub phase_offset: f64,
    phase: f64,
    sample_rate: f64,
    amp: f64,
    ou_state: f64,
    ou_decay: f64,
    rng: XorShift32,
    sh_value: f64,
    sh_triggered: bool,
}

impl Default for Wow {
    fn default() -> Self {
        Self::new()
    }
}

impl Wow {
    #[must_use]
    pub fn new() -> Self {
        Self {
            rate: 0.5,
            depth: 0.0,
            drift: 0.3,
            shape: WobbleShape::Sine,
            phase_offset: 0.0,
            phase: 0.0,
            sample_rate: 48000.0,
            amp: 0.0,
            ou_state: 0.0,
            ou_decay: 0.999,
            rng: XorShift32::new(0xDEAD_BEEF),
            sh_value: 0.0,
            sh_triggered: false,
        }
    }

    pub fn set_sample_rate(&mut self, sr: f64) {
        self.sample_rate = sr;
        // Max wow excursion at depth 1: ~21 samples at 48 kHz (from qdelay),
        // and as long a time at any rate.
        self.amp = 1000.0 * 1000.0 / 48_000.0 * (sr / 48_000.0);
        // OU mean-reversion with a 2-second time constant.
        self.ou_decay = (-1.0 / (2.0 * sr)).exp();
    }

    /// Compute the raw LFO waveform value (-1..1) from the phase.
    fn waveform(&mut self, phase: f64) -> f64 {
        match self.shape {
            WobbleShape::Sine => phase.cos(),
            WobbleShape::Triangle => {
                let t = phase / (2.0 * PI);
                if t < 0.25 {
                    t * 4.0
                } else if t < 0.75 {
                    2.0 - t * 4.0
                } else {
                    t * 4.0 - 4.0
                }
            }
            WobbleShape::Square => {
                if phase < PI {
                    1.0
                } else {
                    -1.0
                }
            }
            WobbleShape::SampleAndHold => {
                let in_first_half = phase < PI;
                if in_first_half && !self.sh_triggered {
                    self.sh_value = self.xorshift_uniform().mul_add(2.0, -1.0);
                    self.sh_triggered = true;
                } else if !in_first_half {
                    self.sh_triggered = false;
                }
                self.sh_value
            }
            WobbleShape::Random => self.ou_state,
        }
    }

    /// Returns modulation offset in samples.
    pub fn tick(&mut self) -> f64 {
        let d2 = self.depth * self.depth;

        // Advance OU process
        let noise = self.gaussian_noise();
        self.ou_state = self
            .ou_state
            .mul_add(self.ou_decay, noise * (self.ou_decay.mul_add(-self.ou_decay, 1.0)).sqrt());

        // Rate modulated by drift
        let freq_adjust = self.rate * (self.ou_state.abs().powf(1.25).mul_add(self.drift, 1.0));
        let phase_inc = 2.0 * PI * freq_adjust / self.sample_rate;
        self.phase += phase_inc;
        if self.phase > 2.0 * PI {
            self.phase -= 2.0 * PI;
        }

        // Apply phase offset and compute waveform
        let offset_phase = ((self.phase_offset * 2.0).mul_add(PI, self.phase)) % (2.0 * PI);
        let lfo = self.waveform(offset_phase);

        self.amp * lfo * d2
    }

    /// Approximate gaussian via Irwin-Hall: sum of 8 uniforms has variance
    /// 8/12, so scale by 0.612 ≈ 1/sqrt(8/12) for unit variance.
    fn gaussian_noise(&mut self) -> f64 {
        let mut sum = 0.0;
        for _ in 0..8 {
            sum += self.xorshift_uniform();
        }
        (sum - 4.0) * 0.612
    }

    /// Uniform sample in [0, 1) from the shared PRNG primitive.
    fn xorshift_uniform(&mut self) -> f64 {
        f64::from(self.rng.next()) / f64::from(u32::MAX)
    }

    pub const fn reset(&mut self) {
        self.phase = 0.0;
        self.ou_state = 0.0;
        self.sh_value = 0.0;
        self.sh_triggered = false;
    }
}

/// Turns the repeats down by how loud the input is, in dB: nothing up to
/// `from_db`, all of `depth_db` from [`delay::DUCK_OVER_DB`] above it, evenly
/// in between. Where [`DuckingFollower`] waits for loud notes, this one
/// follows a voice's words and lets the repeats up between them.
#[derive(Default)]
pub struct LevelDucker {
    pub depth_db: f64,
    pub from_db: f64,
    /// The depth on its way to `depth_db`, so turning it never clicks.
    depth: f64,
    power: f64,
    level: f64,
    /// How much of the way one sample goes: the power's 5 ms (also the
    /// depth's), the level's up and down.
    steps: [f64; 3],
}

impl LevelDucker {
    const POWER_MS: f64 = 5.0;
    const UP_MS: f64 = 40.0;
    const DOWN_MS: f64 = 60.0;

    pub fn set_sample_rate(&mut self, sample_rate: f64) {
        self.steps = [Self::POWER_MS, Self::UP_MS, Self::DOWN_MS].map(|ms| -(-1000.0 / (ms * sample_rate)).exp_m1());
    }

    pub fn reset(&mut self) {
        (self.depth, self.power, self.level) = (self.depth_db, 0.0, 0.0);
    }

    /// Whether it turns anything down, now or in a moment.
    #[must_use]
    pub fn on(&self) -> bool {
        self.depth_db > 0.0 || self.depth > 1e-3
    }

    /// The repeats' gain (0 to 1) as `left` and `right` come in.
    pub fn tick(&mut self, left: f64, right: f64) -> f64 {
        let [quick, up, down] = self.steps;
        self.depth += (self.depth_db - self.depth) * quick;
        self.power += (left.mul_add(left, right * right) * 0.5 - self.power) * quick;
        let now = self.power.max(0.0).sqrt();
        self.level += (now - self.level) * if now > self.level { up } else { down };
        let over = 20.0f64.mul_add(self.level.max(1e-9).log10(), -self.from_db);
        10f64.powf(self.depth * (over / delay::DUCK_OVER_DB).clamp(0.0, 1.0) / -20.0)
    }
}

// r[impl delay.modulation.ducking]
/// Envelope follower for ducking — ducks delay output when dry input is loud.
///
/// Uses adaptive release (from qdelay): larger level drops trigger faster
/// release to prevent pumping.
pub struct DuckingFollower {
    pub attack_ms: f64,
    pub release_ms: f64,
    pub threshold: f64,
    pub amount: f64,
    envelope: EnvelopeFollower,
    attack_coeff: f64,
    release_coeff: f64,
    release_fast_coeff: f64,
    sample_rate: f64,
}

impl Default for DuckingFollower {
    fn default() -> Self {
        Self::new()
    }
}

impl DuckingFollower {
    #[must_use]
    pub fn new() -> Self {
        Self {
            attack_ms: 5.0,
            release_ms: 200.0,
            threshold: 0.0,
            amount: 0.0,
            envelope: EnvelopeFollower::new(0.0),
            attack_coeff: 0.0,
            release_coeff: 0.0,
            release_fast_coeff: 0.0,
            sample_rate: 48000.0,
        }
    }

    pub fn set_sample_rate(&mut self, sr: f64) {
        self.sample_rate = sr;
        self.update_coeffs();
    }

    pub fn update_coeffs(&mut self) {
        // qdelay convention: converge to -14 dB (0.2x) of a step within the
        // specified time — not the usual 1/e time constant, so coefficients
        // are computed here rather than via EnvelopeFollower::coeff.
        let target = 0.2_f64.ln();
        self.attack_coeff = (target / (self.attack_ms * 0.001 * self.sample_rate)).exp();
        self.release_coeff = (target / (self.release_ms * 0.001 * self.sample_rate)).exp();
        // Fast release is 20% of normal release time
        self.release_fast_coeff = (target / (self.release_ms * 0.2 * 0.001 * self.sample_rate)).exp();
    }

    /// Feed the dry input level, returns a gain multiplier for the wet signal (0..1).
    pub fn tick(&mut self, input_abs: f64) -> f64 {
        let level = if input_abs > self.threshold {
            input_abs - self.threshold
        } else {
            0.0
        };

        // Adaptive release: faster when the drop is large (prevents pumping).
        let env = self.envelope.value();
        let release = if level < env && env > 1e-10 {
            let r = (env - level) / env;
            (r * r).mul_add(self.release_fast_coeff - self.release_coeff, self.release_coeff)
        } else {
            self.release_coeff
        };
        self.envelope.set_coeffs(self.attack_coeff, release);
        let env = self.envelope.tick(level);

        // Convert envelope to duck gain
        (1.0 - env * self.amount).clamp(0.0, 1.0)
    }

    /// Current follower envelope (level above threshold, smoothed).
    /// Used by the chain's GATE-mode feedback ducking, which needs
    /// input PRESENCE rather than the amplitude-scaled gain.
    #[must_use]
    pub fn envelope(&self) -> f64 {
        self.envelope.value()
    }

    pub fn reset(&mut self) {
        self.envelope.reset(0.0);
    }
}

// r[impl delay.modulation.diffusion]
/// 8-allpass diffusion network (from Tarons `MiniVerb` via qdelay).
///
/// Cascaded allpass filters create diffuse, reverb-like smearing of the
/// delay output. Size controls delay times, smear controls feedback.
pub struct Diffuser {
    pub size: f64,
    pub smear: f64,
    allpasses: [AllpassFilter; 8],
}

/// Single allpass filter with fractional delay.
///
/// Backed by the shared `DelayLine` with cubic interpolation — the delay
/// is modulated by `size`, and linear interpolation there dulls the top
/// end and steps audibly.
struct AllpassFilter {
    buffer: DelayLine,
    delay: f64,
    feedback: f64,
}

impl AllpassFilter {
    fn new(max_samples: usize) -> Self {
        Self {
            buffer: DelayLine::new(max_samples.saturating_add(8)),
            delay: 1.0,
            feedback: 0.5,
        }
    }

    fn tick(&mut self, input: f64) -> f64 {
        let max_read = num::count_to_f64(self.buffer.len()) - 4.0;
        let delayed = self.buffer.read_cubic(self.delay.clamp(1.0, max_read));

        let output = (-input).mul_add(self.feedback, delayed);
        let write_val = input + delayed * self.feedback;

        self.buffer.write(write_val);

        output
    }

    fn reset(&mut self) {
        self.buffer.clear();
    }
}

// Base delay coefficients per channel (from qdelay/Tarons MiniVerb)
const DIFFUSE_DELAYS_L: [f64; 8] = [12.11, 10.49, 8.51, 7.13, 5.37, 4.21, 3.07, 2.11];
const DIFFUSE_DELAYS_R: [f64; 8] = [12.08, 10.47, 8.49, 7.11, 5.35, 4.19, 3.05, 2.09];

impl Diffuser {
    #[must_use]
    pub fn new(sample_rate: f64, is_right: bool) -> Self {
        let mps = sample_rate / 343.0; // Samples per meter (speed of sound)
        let base_distance = mps * 3.75;
        let delays = if is_right { DIFFUSE_DELAYS_R } else { DIFFUSE_DELAYS_L };

        // `array::map` rather than `array::from_fn` with an index: same
        // arithmetic, no indexing for the lint to object to, and no fallible
        // collect-then-convert step (which would need `expect`, denied here).
        let allpasses = delays.map(|delay| {
            let max_delay = num::f64_to_index(base_distance * delay * 2.0).saturating_add(4);
            let mut ap = AllpassFilter::new(max_delay);
            ap.delay = base_distance * delay;
            ap
        });

        Self {
            size: 0.5,
            smear: 0.5,
            allpasses,
        }
    }

    pub fn update(&mut self, sample_rate: f64, is_right: bool) {
        let mps = sample_rate / 343.0; // Samples per meter (speed of sound)
        let base_distance = mps * 3.75;
        let delays = if is_right { DIFFUSE_DELAYS_R } else { DIFFUSE_DELAYS_L };
        let offset = 0.9_f64.mul_add(-self.size, 0.9);

        for (ap, &delay) in self.allpasses.iter_mut().zip(&delays) {
            // Grow the buffer only if a higher sample rate demands it
            // (control path — never called from process()).
            let needed = num::f64_to_index(base_distance * delay * 2.0).saturating_add(8);
            if ap.buffer.len() < needed {
                ap.buffer = DelayLine::new(needed);
            }
            ap.delay = (base_distance * delay * (1.0 - offset)).max(1.0);
            ap.feedback = self.smear.clamp(0.0, 0.9);
        }
    }

    pub fn tick(&mut self, input: f64) -> f64 {
        let mut sample = input;
        for ap in &mut self.allpasses {
            sample = ap.tick(sample);
        }
        sample
    }

    pub fn reset(&mut self) {
        for ap in &mut self.allpasses {
            ap.reset();
        }
    }
}

/// NE570/571-style 2:1 compander half (one-pole full-wave-rectifier averager, τ ≈ 5 ms).
///
/// The 12-bit era stored COMPRESSED audio; the expander at playback modulates the
/// quantization-noise floor with the signal envelope — that breathing is the sound,
/// more than the bit depth itself.
pub struct CompanderEnv {
    env: f64,
    attack: f64,
    release: f64,
}

impl CompanderEnv {
    /// Unity-gain reference level for the 2:1 curve.
    const G0: f64 = 0.3;
    /// Rectifier averager: fast charge (≈1 ms) so musical transients
    /// aren't crushed, ≈5 ms discharge (the NE570 RC ballpark).
    const ATTACK_S: f64 = 0.001;
    const RELEASE_S: f64 = 0.005;

    #[must_use]
    #[expect(clippy::new_without_default, reason = "new() calls configure() which is not const")]
    pub fn new() -> Self {
        let mut c = Self {
            env: Self::G0,
            attack: 0.02,
            release: 0.004,
        };
        c.configure(48000.0);
        c
    }

    pub fn configure(&mut self, sample_rate: f64) {
        self.attack = 1.0 - (-1.0 / (Self::ATTACK_S * sample_rate)).exp();
        self.release = 1.0 - (-1.0 / (Self::RELEASE_S * sample_rate)).exp();
    }

    #[inline]
    fn track(&mut self, level: f64) {
        let coeff = if level > self.env { self.attack } else { self.release };
        self.env += (level - self.env) * coeff;
    }

    /// Feedback compressor (measures its own output): y = x / g.
    #[inline]
    pub fn compress(&mut self, x: f64) -> f64 {
        let g = (self.env / Self::G0).max(1e-3);
        let y = x / g;
        self.track(y.abs());
        y
    }

    /// Feedforward expander (measures its input): y = x · g.
    #[inline]
    pub fn expand(&mut self, x: f64) -> f64 {
        let g = (self.env / Self::G0).max(1e-3);
        self.track(x.abs());
        x * g
    }

    pub const fn reset(&mut self) {
        self.env = Self::G0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f64 = 48000.0;

    /// The wobble is as long a time, so as deep a bend, at any rate.
    #[test]
    fn a_tape_wobbles_as_far_at_96k() {
        let widest = |tick: &mut dyn FnMut() -> f64, rate: usize| (0..rate * 4).map(|_| tick().abs()).fold(0.0, f64::max);
        let [at_48, at_96] = [48_000usize, 96_000].map(|rate| {
            let (mut wow, mut flutter) = (Wow::new(), Flutter::new());
            wow.set_sample_rate(rate as f64);
            flutter.set_sample_rate(rate as f64);
            (wow.rate, wow.depth, wow.drift) = (1.0, 1.0, 0.0);
            (flutter.rate, flutter.depth) = (5.0, 1.0);
            [widest(&mut || wow.tick(), rate), widest(&mut || flutter.tick(), rate)]
        });
        for (at_48, at_96) in at_48.into_iter().zip(at_96) {
            assert!((at_96 / at_48 - 2.0).abs() < 0.01, "{at_48} samples at 48 kHz, {at_96} at 96");
        }
    }

    #[test]
    fn flutter_no_nan() {
        let mut f = Flutter::new();
        f.set_sample_rate(SR);
        f.depth = 0.5;
        f.rate = 5.0;
        for _ in 0..48000 {
            let v = f.tick();
            assert!(v.is_finite(), "Flutter produced NaN/Inf");
        }
    }

    #[test]
    fn flutter_zero_depth_is_zero() {
        let mut f = Flutter::new();
        f.set_sample_rate(SR);
        f.depth = 0.0;
        for _ in 0..1000 {
            assert_eq!(f.tick().abs().to_bits(), 0.0_f64.to_bits());
        }
    }

    #[test]
    fn wow_no_nan() {
        let mut w = Wow::new();
        w.set_sample_rate(SR);
        w.depth = 0.8;
        w.drift = 1.0;
        for _ in 0..96000 {
            let v = w.tick();
            assert!(v.is_finite(), "Wow produced NaN/Inf");
        }
    }

    #[test]
    fn wow_zero_depth_is_zero() {
        let mut w = Wow::new();
        w.set_sample_rate(SR);
        w.depth = 0.0;
        for _ in 0..1000 {
            assert_eq!(w.tick().abs().to_bits(), 0.0_f64.to_bits());
        }
    }

    #[test]
    fn wow_has_variation() {
        let mut w = Wow::new();
        w.set_sample_rate(SR);
        w.depth = 0.5;
        w.drift = 0.5;
        let mut min = f64::MAX;
        let mut max = f64::MIN;
        for _ in 0..48000 {
            let v = w.tick();
            min = min.min(v);
            max = max.max(v);
        }
        assert!(max - min > 0.1, "Wow should produce variation: range={}", max - min);
    }

    #[test]
    fn the_level_ducker_follows_the_input_in_decibels() {
        let mut d = LevelDucker {
            depth_db: 12.0,
            from_db: -48.0,
            ..LevelDucker::default()
        };
        d.set_sample_rate(48_000.0);
        d.reset();
        let mut after = |peak: f64, seconds: f64| {
            let mut gain = 1.0;
            for n in 0..(seconds * 48_000.0) as usize {
                let x = peak * (n as f64 * 0.13).sin();
                gain = d.tick(x, x);
            }
            20.0 * gain.log10()
        };
        let peak = |rms_db: f64| 10f64.powf(rms_db / 20.0) * 2f64.sqrt();
        assert_eq!(after(peak(-60.0), 0.5), 0.0, "under where it starts: as they are");
        let half = after(peak(-36.0), 0.5);
        assert!((half + 6.0).abs() < 0.3, "halfway: half as far down, {half}");
        let all = after(peak(-10.0), 0.5);
        assert!((all + 12.0).abs() < 0.01, "loud: all the way, {all}");
        let soon = after(0.0, 0.05);
        assert!(soon < -6.0, "not let go at once, {soon}");
        assert_eq!(after(0.0, 0.5), 0.0, "and up again in the pause");
        d.depth_db = 0.0;
        for _ in 0..4_800 {
            d.tick(0.5, 0.5);
        }
        assert!(!d.on(), "turned off, it rests");
    }

    #[test]
    fn ducking_follower_ducks_on_loud() {
        let mut d = DuckingFollower::new();
        d.set_sample_rate(SR);
        d.amount = 1.0;
        d.threshold = 0.1;
        d.attack_ms = 1.0;
        d.update_coeffs();

        // Feed silence — gain should be ~1
        for _ in 0..1000 {
            let g = d.tick(0.0);
            assert!(g > 0.9, "Should not duck during silence: {g}");
        }

        // Feed loud signal — gain should drop
        let mut min_gain: f64 = 1.0;
        for _ in 0..4800 {
            let g = d.tick(0.8);
            min_gain = min_gain.min(g);
        }
        assert!(min_gain < 0.5, "Should duck on loud input: min_gain={min_gain}");
    }

    #[test]
    fn diffuser_no_nan() {
        let mut d = Diffuser::new(SR, false);
        d.update(SR, false);
        for i in 0..48000 {
            let input = if i == 0 { 1.0 } else { 0.0 };
            let v = d.tick(input);
            assert!(v.is_finite(), "Diffuser produced NaN/Inf at sample {i}");
        }
    }

    #[test]
    fn wow_shapes_no_nan() {
        for i in 0..WobbleShape::COUNT {
            let mut w = Wow::new();
            w.set_sample_rate(SR);
            w.depth = 0.5;
            w.drift = 0.5;
            w.shape = WobbleShape::from_index(i);
            for _ in 0..48000 {
                let v = w.tick();
                assert!(v.is_finite(), "{:?} shape produced NaN/Inf", w.shape);
            }
        }
    }

    #[test]
    fn wow_phase_offset_shifts_output() {
        let mut w1 = Wow::new();
        w1.set_sample_rate(SR);
        w1.depth = 0.5;
        w1.phase_offset = 0.0;

        let mut w2 = Wow::new();
        w2.set_sample_rate(SR);
        w2.depth = 0.5;
        w2.phase_offset = 0.5; // Half cycle offset

        // With same drift=0 (deterministic), outputs should differ
        w1.drift = 0.0;
        w2.drift = 0.0;

        let mut diff = 0.0;
        for _ in 0..4800 {
            diff += (w1.tick() - w2.tick()).abs();
        }
        assert!(diff > 0.1, "Phase offset should shift output: diff={diff}");
    }

    #[test]
    fn diffuser_spreads_impulse() {
        let mut d = Diffuser::new(SR, false);
        d.smear = 0.7;
        d.update(SR, false);

        let mut nonzero_count = 0;
        for i in 0..48000 {
            let input = if i == 0 { 1.0 } else { 0.0 };
            let v = d.tick(input);
            if v.abs() > 1e-6 {
                nonzero_count += 1;
            }
        }
        assert!(
            nonzero_count > 100,
            "Diffuser should spread impulse over many samples: got {nonzero_count}"
        );
    }
}
