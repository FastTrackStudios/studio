//! A layer's low and high cut, gliding to where they are set.

use dsp_core::audio::biquad::{Biquad, FilterType};

/// Flat until the corner: no bump.
const Q: f64 = std::f64::consts::FRAC_1_SQRT_2;

/// Frames between two steps of a glide.
const STEP: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Side {
    /// Cuts what is below.
    Low,
    /// Cuts what is above.
    High,
}

/// One filter, 12 dB an octave, on one stereo mic.
pub(crate) struct Tone {
    side: Side,
    filter: Biquad,
    rate: f64,
    /// Where it is, and where it is going; `None`: off.
    hz: f64,
    to: Option<f64>,
    running: bool,
}

impl Tone {
    pub(crate) fn new(side: Side, rate: f64) -> Tone {
        Tone {
            side,
            filter: Biquad::new(),
            rate,
            hz: 0.0,
            to: None,
            running: false,
        }
    }

    /// Where it cuts nothing that is heard.
    fn open(&self) -> f64 {
        match self.side {
            Side::Low => 10.0,
            Side::High => self.highest(),
        }
    }

    fn highest(&self) -> f64 {
        self.rate * 0.49
    }

    /// Go to `to`; at once when nothing sounds yet.
    pub(crate) fn set(&mut self, to: Option<f64>, at_once: bool) {
        self.to = to.map(|hz| hz.min(self.highest()));
        if !self.running && self.to.is_some() {
            self.running = true;
            self.filter.reset();
            self.tune(self.open());
        }
        if at_once {
            match self.to {
                Some(hz) => self.tune(hz),
                None => self.running = false,
            }
        }
    }

    fn tune(&mut self, hz: f64) {
        self.hz = hz;
        let kind = match self.side {
            Side::Low => FilterType::Highpass,
            Side::High => FilterType::Lowpass,
        };
        self.filter.set(kind, hz, Q, self.rate);
    }

    /// One step nearer; off once it is open and should be.
    fn glide(&mut self) {
        let goal = self.to.unwrap_or_else(|| self.open());
        if self.hz == goal {
            self.running = self.to.is_some();
            return;
        }
        let ratio = goal / self.hz;
        let near = (0.99..1.01).contains(&ratio);
        self.tune(if near { goal } else { self.hz * ratio.powf(0.2) });
    }

    /// `sound`, interleaved stereo, in place. Real-time safe.
    pub(crate) fn run(&mut self, sound: &mut [f32]) {
        for step in sound.chunks_mut(STEP * 2) {
            if !self.running {
                return;
            }
            for frame in step.as_chunks_mut::<2>().0 {
                for (side, sample) in frame.iter_mut().enumerate() {
                    *sample = self.filter.tick(f64::from(*sample), side) as f32;
                }
            }
            self.glide();
        }
    }
}
