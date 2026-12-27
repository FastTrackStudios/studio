//! Downward expander. Opening and closing sweeps converge to the same
//! steady curve. Two falling peaks give a level-dependent hold and the
//! brief extra attenuation after a large drop.
use dynamics_dsp::comp::components::{AttackRelease, Envelope};

pub struct Gate {
    window: usize,
    count: usize,
    energy: f64,
    detector: AttackRelease,
    milliseconds: f64,
    peak: f64,
    slow: f64,
    target: f64,
    open: f64,
    sample_ms: f64,
    closing: f64,
    pub gain: f64,
}
impl Gate {
    pub fn window(rate: f64) -> usize {
        (rate / 4000.).round().max(1.) as usize
    }

    pub fn new(rate: f64) -> Self {
        let window = Self::window(rate);
        let coefficient = |ms: f64| (-1000. / (rate * ms)).exp();
        Self {
            window,
            count: 0,
            energy: 0.,
            detector: AttackRelease::new(rate / window as f64, 12.0666, 11.148),
            milliseconds: 1000. * window as f64 / rate,
            peak: -180.,
            slow: -180.,
            target: 0.,
            open: coefficient(0.05),
            sample_ms: 1000. / rate,
            closing: coefficient(1.833),
            gain: 0.,
        }
    }

    fn attenuation(&mut self, threshold: f64) -> f64 {
        let envelope = self.detector.reduction_db((2. * self.energy / self.window as f64).powf(0.961616));
        let level = (10. / 0.961616) * envelope.max(1e-24).log10();
        self.slow = level.max(self.slow - 0.24204 * self.milliseconds);
        // Fast changes between notes and a decaying tail need different
        // release times. Interpolate the time constants once per window.
        let tail = ((self.slow - level - 2.538) / 9.81174).clamp(0., 1.);
        self.closing = (-self.sample_ms / (1.833 + tail * (16.833 - 1.833))).exp();
        let decay = 0.97976 - tail * (0.97976 - 0.25358);
        self.peak = level.max(self.peak - decay * self.milliseconds);
        // Above about -29 dB the threshold and expansion ratio both
        // climb faster. A second knee steepens the last part of the fade.
        let hot = (threshold + 28.68).max(0.);
        let offset = threshold + 60.;
        let below = (0.60056 * threshold - 12.8225 + hot * 0.23718 - self.peak).max(0.);
        let slope = 1.034 + offset * 0.002973 + hot * 0.01778;
        let extra = 0.436 + offset * 0.006258 - hot * 0.00348;
        let loss = below * slope + extra * (below - 15.55).max(0.);
        let floor = if threshold > -23. {
            400.
        } else {
            76.4 + offset * (1.229 + offset * 0.0029) + hot * 1.48
        };
        let mix = ((-self.peak - 77.68) / 2.4).clamp(0., 1.);
        let transient = ((self.slow - level - 5.329) * 3.7068).clamp(0., 25.);
        loss + mix * (floor - loss) + transient * (below / 11.462).min(1.)
    }

    pub fn tick(&mut self, input: f64, threshold: f64) {
        self.energy += input * input;
        self.count += 1;
        if self.count == self.window {
            self.target = 10_f64.powf(-self.attenuation(threshold) / 20.);
            self.count = 0;
            self.energy = 0.;
        }
        let follow = if self.target < self.gain { self.closing } else { self.open };
        self.gain = follow.mul_add(self.gain - self.target, self.target);
    }
}
