//! `FreeVerb` — Schroeder–Moorer reference architecture.
//!
//! 8 parallel lowpass-feedback comb filters → 4 series allpass filters,
//! per channel. Right channel adds a 23-sample offset to every delay
//! length for stereo decorrelation. Public-domain algorithm by Jezar at
//! Dreampoint (~2000); long-standing reference implementation.
//!
//! References:
//! - <https://github.com/sinshu/freeverb> (mirror of original sources)
//! - <https://ccrma.stanford.edu/~jos/pasp/Freeverb.html> (J. O. Smith)
//!
//! The published constants are tuned for 44.1 kHz. We scale them to the
//! actual sample rate at construction.

use dsp_core::num;

use crate::algorithm::{AlgorithmParams, ReverbAlgorithm};
use crate::primitives::loop_eq::{self, LoopEq};
use dsp_core::audio::dc_blocker::DcBlocker;
use dsp_core::audio::denormal::flush;

const STEREO_SPREAD: usize = 23;

const COMB_TUNINGS: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
const ALLPASS_TUNINGS: [usize; 4] = [556, 441, 341, 225];

struct LpComb {
    buffer: Vec<f64>,
    idx: usize,
    feedback: f64,
    damp1: f64,
    damp2: f64,
    filterstore: f64,
}

impl LpComb {
    fn new(size: usize) -> Self {
        Self {
            buffer: vec![0.0; size.max(1)],
            idx: 0,
            feedback: 0.84,
            damp1: 0.2,
            damp2: 0.8,
            filterstore: 0.0,
        }
    }

    const fn set_feedback(&mut self, fb: f64) {
        self.feedback = fb;
    }

    fn set_damp(&mut self, damp: f64) {
        self.damp1 = damp;
        self.damp2 = 1.0 - damp;
    }

    fn reset(&mut self) {
        self.buffer.fill(0.0);
        self.filterstore = 0.0;
    }

    /// What a trip loses at `hz`, dB, without the Decay Rate EQ.
    fn natural_loss_db(&self, hz: f64, sample_rate: f64) -> f64 {
        let damped = (loop_eq::unit_delay(hz, sample_rate) * -self.damp1 + 1.0).norm();
        loop_eq::loss_db(self.feedback * self.damp2 / damped.max(1e-12))
    }

    /// One sample, the decay bands' `eq` (its `channel`) in the loop.
    #[inline]
    fn tick(&mut self, input: f64, eq: &mut LoopEq, channel: usize) -> f64 {
        let len = self.buffer.len();
        let Some(slot) = self.buffer.get_mut(self.idx) else {
            return 0.0;
        };
        let out = *slot;
        self.filterstore = flush(out.mul_add(self.damp2, self.filterstore * self.damp1));
        *slot = if eq.is_on() {
            input + eq.tick(self.filterstore * self.feedback, channel)
        } else {
            self.filterstore.mul_add(self.feedback, input)
        };
        self.idx = self.idx.saturating_add(1).checked_rem(len).unwrap_or(0);
        out
    }
}

struct AllpassF {
    buffer: Vec<f64>,
    idx: usize,
    feedback: f64,
}

impl AllpassF {
    fn new(size: usize) -> Self {
        Self {
            buffer: vec![0.0; size.max(1)],
            idx: 0,
            feedback: 0.5,
        }
    }

    fn reset(&mut self) {
        self.buffer.fill(0.0);
    }

    #[inline]
    fn tick(&mut self, input: f64) -> f64 {
        let len = self.buffer.len();
        let Some(slot) = self.buffer.get_mut(self.idx) else {
            return -input;
        };
        let bufout = *slot;
        let output = -input + bufout;
        *slot = bufout.mul_add(self.feedback, input);
        self.idx = self.idx.saturating_add(1).checked_rem(len).unwrap_or(0);
        output
    }
}

/// The most a longer decay rate raises the combs' feedback to.
const MAX_FEEDBACK: f64 = 0.995;
/// Theirs while the tail is held, with no damping.
const HELD_FEEDBACK: f64 = 0.999_9;

pub struct FreeVerb {
    // DC blockers on the comb-bank input keep incoming offset
    // out of the 16 recirculating loops.
    dc_in: DcBlocker,
    combs_l: [LpComb; 8],
    combs_r: [LpComb; 8],
    /// The decay bands in each left and right comb pair.
    decay_eq: [LoopEq; 8],
    allpass_l: [AllpassF; 4],
    allpass_r: [AllpassF; 4],
    gain: f64,
    sample_rate: f64,
}

impl FreeVerb {
    #[must_use]
    pub fn new(sample_rate: f64) -> Self {
        let scale = sample_rate / 44100.0;
        let comb_l = COMB_TUNINGS.map(|t| LpComb::new(num::f64_to_index(num::count_to_f64(t) * scale)));
        let comb_r = COMB_TUNINGS.map(|t| LpComb::new(num::f64_to_index(num::count_to_f64(t.saturating_add(STEREO_SPREAD)) * scale)));
        let ap_l = ALLPASS_TUNINGS.map(|t| AllpassF::new(num::f64_to_index(num::count_to_f64(t) * scale)));
        let ap_r = ALLPASS_TUNINGS.map(|t| AllpassF::new(num::f64_to_index(num::count_to_f64(t.saturating_add(STEREO_SPREAD)) * scale)));
        Self {
            dc_in: DcBlocker::new(),
            combs_l: comb_l,
            combs_r: comb_r,
            decay_eq: core::array::from_fn(|_| LoopEq::new()),
            allpass_l: ap_l,
            allpass_r: ap_r,
            gain: 0.015, // Jezar's "fixed gain"
            sample_rate,
        }
    }
}

impl ReverbAlgorithm for FreeVerb {
    fn reset(&mut self) {
        self.dc_in.reset();
        for eq in &mut self.decay_eq {
            eq.reset();
        }
        for c in &mut self.combs_l {
            c.reset();
        }
        for c in &mut self.combs_r {
            c.reset();
        }
        for a in &mut self.allpass_l {
            a.reset();
        }
        for a in &mut self.allpass_r {
            a.reset();
        }
    }

    fn set_sample_rate(&mut self, sample_rate: f64) {
        *self = Self::new(sample_rate);
    }

    fn tail_t60(&self, hz: f64) -> Option<f64> {
        let ([comb, ..], [eq, ..]) = (&self.combs_l, &self.decay_eq);
        let loss = comb.natural_loss_db(hz, self.sample_rate) - eq.db_at(hz, self.sample_rate);
        let combs = self.combs_l.iter().chain(&self.combs_r);
        Some(loop_eq::parallel_t60(combs.map(|c| {
            (loop_eq::loop_t60(num::count_to_f64(c.buffer.len()) / self.sample_rate, loss), 1.0)
        })))
    }

    fn set_params(&mut self, params: &AlgorithmParams) {
        // Room size (Jezar): 0.28..1.00 mapped from size.
        let room_size = params.size.mul_add(0.28, 0.7);
        // Damping: 0..0.4.
        let damp = params.damping * 0.4;
        // Decay multiplier
        let decay_boost = params.decay.mul_add(0.29, 0.7); // 0.7..0.99

        let mut feedback = room_size * decay_boost;
        if params.decay_rate != 1.0 {
            // A loop rings `r` times as long where it loses `1/r` as much.
            feedback = feedback.powf(1.0 / params.decay_rate).min(MAX_FEEDBACK);
        }
        let (feedback, damp) = if params.held() { (HELD_FEEDBACK, 0.0) } else { (feedback, damp) };
        for c in &mut self.combs_l {
            c.set_feedback(feedback);
            c.set_damp(damp);
        }
        for c in &mut self.combs_r {
            c.set_feedback(feedback);
            c.set_damp(damp);
        }

        // Decay Rate EQ: every comb loses the same a trip, so one design
        // serves them all.
        let sample_rate = self.sample_rate;
        let ([comb, ..], [first, rest @ ..]) = (&self.combs_l, &mut self.decay_eq);
        first.set(&params.decay_bands, sample_rate, |hz| comb.natural_loss_db(hz, sample_rate));
        for eq in rest {
            eq.follow(first);
        }
    }

    #[inline]
    fn tick(&mut self, left: f64, right: f64) -> (f64, f64) {
        let input = self.dc_in.tick((left + right) * self.gain);

        let mut out_l = 0.0;
        let mut out_r = 0.0;

        for (c, eq) in self.combs_l.iter_mut().zip(&mut self.decay_eq) {
            out_l += c.tick(input, eq, 0);
        }
        for (c, eq) in self.combs_r.iter_mut().zip(&mut self.decay_eq) {
            out_r += c.tick(input, eq, 1);
        }
        for a in &mut self.allpass_l {
            out_l = a.tick(out_l);
        }
        for a in &mut self.allpass_r {
            out_r = a.tick(out_r);
        }

        (out_l, out_r)
    }
}
