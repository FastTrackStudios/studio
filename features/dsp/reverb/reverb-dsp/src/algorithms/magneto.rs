//! Magneto reverb — multi-head tape echo with diffusion crossover.
//!
//! Based on Strymon `BigSky` Magneto: simulates a multi-head tape
//! machine where the echoes are progressively diffused, blurring
//! the boundary between delay and reverb.

use dsp_core::num;

use crate::algorithm::{AlgorithmParams, DECAY_BANDS, DecayBand, MagnetoParams, MagnetoSpacing, ReverbAlgorithm};
use crate::primitives::allpass_diffuser::AllpassDiffuser;
use crate::primitives::loop_eq::{self, LoopEq};
use crate::primitives::one_pole::Lp1;
use dsp_core::audio::delay_line::DelayLine;

/// Maximum virtual tape heads (menu: 1 / 2 / 3 / 4 / 6).
const NUM_HEADS: usize = 6;
/// Uneven spacing: irregular head positions as fractions of the
/// last-head delay ("more complex, less overtly rhythmic").
const UNEVEN_POS: [f64; 6] = [0.14, 0.27, 0.43, 0.58, 0.81, 1.0];
/// Per-head output gains (progressively quieter).
const HEAD_GAINS: [f64; 6] = [0.8, 0.6, 0.45, 0.35, 0.28, 0.22];

/// One virtual tape head. Three parallel `[_; NUM_HEADS]` arrays before,
/// all walked by the same index.
struct Head {
    /// Read position on the shared tape, in samples.
    delay: usize,
    /// Output gain (later heads are progressively quieter).
    gain: f64,
    /// Per-head diffusion — later heads blur delay into reverb.
    diffuser: AllpassDiffuser,
}

pub struct Magneto {
    // Main tape delay line (shared by all heads)
    tape_l: DelayLine,
    tape_r: DelayLine,
    // Virtual tape heads, in order along the tape.
    heads: [Head; NUM_HEADS],
    // Feedback path (driven by the PRE-DELAY knob remap).
    feedback: f64,
    /// Active head count (1/2/3/4/6).
    active_heads: usize,
    spacing: MagnetoSpacing,
    /// Last-head delay in seconds (DECAY knob remap, up to 1.5 s).
    last_delay_s: f64,
    fb_damp_l: Lp1,
    fb_damp_r: Lp1,
    fb_state_l: f64,
    fb_state_r: f64,
    /// The feedback set, before the decay rate ([`Self::scale_feedback`]).
    asked_feedback: f64,
    decay_rate: f64,
    /// Frozen: what is on the tape goes round.
    held: bool,
    /// The decay bands in the tape's feedback (left, right).
    decay_eq: LoopEq,
    decay_bands: [DecayBand; DECAY_BANDS],
    // Tape saturation
    saturation: f64,
    // BigSky MX Ping Pong: heads alternate hard L/R (odd heads left,
    // even heads right) — width + center clarity.
    ping_pong: bool,
    sample_rate: f64,
}

impl Magneto {
    #[must_use]
    pub fn new(sample_rate: f64) -> Self {
        let max_delay = num::f64_to_index(sample_rate * 1.5); // 1.5s max tape

        let base_delay = num::f64_to_index(sample_rate * 0.15);
        let heads = std::array::from_fn(|i| {
            let mut diffuser = AllpassDiffuser::with_defaults(sample_rate, num::count_to_f64(i).mul_add(0.2, 0.3));
            diffuser.set_active_stages(2usize.saturating_add(i.saturating_mul(2))); // Progressive diffusion
            diffuser.set_feedback(0.5);
            diffuser.set_modulation(0.5, 4.0, sample_rate);
            Head {
                delay: base_delay.saturating_mul(i.saturating_add(1)),
                gain: HEAD_GAINS.get(i).copied().unwrap_or(0.0),
                diffuser,
            }
        });
        let mut magneto = Self {
            tape_l: DelayLine::new(max_delay.saturating_add(1)),
            tape_r: DelayLine::new(max_delay.saturating_add(1)),
            heads,
            feedback: 0.4,
            asked_feedback: 0.4,
            decay_rate: 1.0,
            held: false,
            active_heads: 4,
            spacing: MagnetoSpacing::Even,
            last_delay_s: 0.6,
            fb_damp_l: Lp1::new(),
            fb_damp_r: Lp1::new(),
            fb_state_l: 0.0,
            fb_state_r: 0.0,
            decay_eq: LoopEq::new(),
            decay_bands: [DecayBand::default(); DECAY_BANDS],
            saturation: 0.3,
            ping_pong: false,
            sample_rate,
        };

        magneto.fb_damp_l.set_freq(4000.0, sample_rate);
        magneto.fb_damp_r.set_freq(4000.0, sample_rate);

        magneto
    }

    /// Lay the active heads along the tape per the spacing mode; the
    /// last active head always lands at `last_delay_s`.
    fn reposition_heads(&mut self) {
        let n = self.active_heads.clamp(1, NUM_HEADS);
        let last = (self.last_delay_s * self.sample_rate)
            .min(num::count_to_f64(self.tape_l.len().saturating_sub(1)))
            .max(1.0);
        for (i, head) in self.heads.iter_mut().enumerate() {
            let frac = match self.spacing {
                MagnetoSpacing::Even => num::count_to_f64(i.saturating_add(1)) / num::count_to_f64(n),
                MagnetoSpacing::Uneven => {
                    // Take the last n entries of the irregular grid so
                    // the final head stays at the full delay time.
                    let idx = NUM_HEADS
                        .saturating_sub(n)
                        .saturating_add(i.min(n.saturating_sub(1)))
                        .min(NUM_HEADS.saturating_sub(1));
                    UNEVEN_POS.get(idx).copied().unwrap_or(1.0)
                }
            };
            head.delay = num::f64_to_index(last * frac.min(1.0)).max(1);
        }
    }

    /// What the tape loses at `hz` from one pass to the next, dB, without
    /// the Decay Rate EQ: the feedback and its damping against what the
    /// tape's drive gives a quiet signal (and both heads of an uneven
    /// spacing).
    fn natural_loss_db(&self, hz: f64) -> f64 {
        let damped = self.fb_damp_l.response(loop_eq::unit_delay(hz, self.sample_rate)).norm();
        loop_eq::loss_db(self.feedback * self.loop_drive() * damped)
    }

    /// What a quiet signal gains round the tape before the feedback.
    fn loop_drive(&self) -> f64 {
        let drive = if self.saturation < 0.001 {
            1.0
        } else {
            self.saturation.mul_add(2.0, 1.0)
        };
        let heads = if self.spacing == MagnetoSpacing::Uneven && self.active_heads >= 2 {
            std::f64::consts::SQRT_2
        } else {
            1.0
        };
        drive * heads
    }

    /// The feedback, for a tail `decay_rate` times as long: a loop rings
    /// `r` times as long where it loses `1/r` as much. One that already
    /// builds up (the tape's saturation holds it) stays as it is.
    fn scale_feedback(&mut self) {
        /// The most a longer rate raises the loop to.
        const MAX_LOOP: f64 = 0.98;
        self.feedback = self.asked_feedback;
        let drive = self.loop_drive();
        if self.held {
            self.feedback = 1.0;
            self.feedback = loop_eq::holding_gain(self.sample_rate, |hz| self.natural_loss_db(hz));
            return;
        }
        let round = self.asked_feedback * drive;
        if self.decay_rate != 1.0 && round > 0.0 && round < MAX_LOOP {
            self.feedback = round.powf(1.0 / self.decay_rate).min(MAX_LOOP) / drive;
        }
    }

    /// The Decay Rate EQ, from what the tape loses now.
    fn design_decay_eq(&mut self) {
        let mut eq = core::mem::take(&mut self.decay_eq);
        eq.set(&self.decay_bands, self.sample_rate, |hz| self.natural_loss_db(hz));
        self.decay_eq = eq;
    }

    /// Soft tape saturation.
    #[inline]
    fn saturate(x: f64, amount: f64) -> f64 {
        if amount < 0.001 {
            return x;
        }
        let driven = x * amount.mul_add(2.0, 1.0);
        driven / (1.0 + driven.abs())
    }
}

impl ReverbAlgorithm for Magneto {
    fn reset(&mut self) {
        self.tape_l.clear();
        self.tape_r.clear();
        for head in &mut self.heads {
            head.diffuser.reset();
        }
        self.fb_damp_l.reset();
        self.fb_damp_r.reset();
        self.fb_state_l = 0.0;
        self.fb_state_r = 0.0;
        self.decay_eq.reset();
    }

    fn set_sample_rate(&mut self, sample_rate: f64) {
        self.sample_rate = sample_rate;
        *self = Self::new(sample_rate);
    }

    fn tail_t60(&self, hz: f64) -> Option<f64> {
        let n = self.active_heads.clamp(1, NUM_HEADS);
        let loss = self.natural_loss_db(hz) - self.decay_eq.db_at(hz, self.sample_rate);
        if loss <= 1e-6 {
            return Some(f64::INFINITY);
        }
        // Every pass plays the heads' cluster again, quieter by the loss:
        // the energy still to come after each echo, timed like a tail.
        let a_pass = 10.0_f64.powf(-loss / 10.0);
        let heads: Vec<(f64, f64)> = self
            .heads
            .iter()
            .take(n)
            .map(|h| (num::count_to_f64(h.delay.saturating_add(h.diffuser.total_delay())), h.gain * h.gain))
            .collect();
        let cluster: f64 = heads.iter().map(|h| h.1).sum();
        let trip = heads.last()?.0;
        let total = cluster / (1.0 - a_pass);
        let reaches = |db: f64| -> f64 {
            let goal = total * 10.0_f64.powf(-db / 10.0);
            let (mut left, mut start, mut pass) = (total, 0.0, 1.0);
            for _ in 0..100_000 {
                for (at, power) in &heads {
                    left -= power * pass;
                    if left <= goal {
                        return start + at;
                    }
                }
                start += trip;
                pass *= a_pass;
            }
            start
        };
        Some(2.0 * (reaches(35.0) - reaches(5.0)) / self.sample_rate)
    }

    fn set_params(&mut self, params: &AlgorithmParams) {
        // Knob remap (manual): DECAY -> delay time of the LAST head, up
        // to 1500 ms. Feedback comes from MagnetoParams (the PRE-DELAY
        // remap), not from decay.
        // Held, they stay where they are: moving one would cut the loop.
        if !params.held() {
            self.last_delay_s = params.decay.mul_add(1.4, 0.1);
            self.reposition_heads();
        }

        // Diffusion -> how much each head is diffused
        for (i, head) in self.heads.iter_mut().enumerate() {
            let diff = &mut head.diffuser;
            let stages = num::f64_to_index(params.diffusion * num::count_to_f64(i).mul_add(2.0, 2.0)).min(8);
            diff.set_active_stages(stages);
            diff.set_feedback(params.diffusion.mul_add(0.3, 0.4));
        }

        // Damping
        let freq = (1.0 - params.damping).mul_add(8000.0, 2000.0);
        self.fb_damp_l.set_freq(freq, self.sample_rate);
        self.fb_damp_r.set_freq(freq, self.sample_rate);

        // Modulation
        for (i, head) in self.heads.iter_mut().enumerate() {
            head.diffuser
                .set_modulation(num::count_to_f64(i).mul_add(0.2, 0.3), params.modulation * 8.0, self.sample_rate);
        }

        // Saturation (extra_a)
        self.saturation = params.extra_a;

        self.decay_rate = params.decay_rate;
        self.held = params.held();
        self.scale_feedback();
        self.decay_bands = params.decay_bands;
        self.design_decay_eq();
    }

    fn set_magneto_params(&mut self, params: &MagnetoParams) -> bool {
        self.ping_pong = params.ping_pong;
        self.active_heads = params.heads.count();
        self.spacing = params.spacing;
        self.asked_feedback = params.feedback.clamp(0.0, 1.0) * 0.85;
        self.scale_feedback();
        self.reposition_heads();
        self.design_decay_eq();
        true
    }

    #[inline]
    fn tick(&mut self, left: f64, right: f64) -> (f64, f64) {
        // Write input + feedback to tape
        let in_l = Self::saturate(self.fb_state_l.mul_add(self.feedback, left), self.saturation);
        let in_r = Self::saturate(self.fb_state_r.mul_add(self.feedback, right), self.saturation);
        self.tape_l.write(in_l);
        self.tape_r.write(in_r);

        // Read from each active head with progressive diffusion
        let mut out_l = 0.0;
        let mut out_r = 0.0;
        let mut fb_l = 0.0;
        let mut fb_r = 0.0;
        let n = self.active_heads.clamp(1, NUM_HEADS);
        for (i, head) in self.heads.iter_mut().enumerate().take(n) {
            let raw_l = self.tape_l.read(head.delay);
            let raw_r = self.tape_r.read(head.delay);

            // Later heads get more diffusion (blurring delay→reverb)
            let diff_l = head.diffuser.tick(raw_l);
            // Re-use same diffuser for R (slightly different phase from L input)
            let diff_r = head.diffuser.tick(raw_r);

            if self.ping_pong {
                // Alternate taps hard L/R: mono-sum the head, then pan
                // it fully to one side (√2 keeps perceived level ≈ the
                // centered dual-channel sum).
                let mono = (diff_l + diff_r) * 0.5 * std::f64::consts::SQRT_2;
                if i % 2 == 0 {
                    out_l += mono * head.gain;
                } else {
                    out_r += mono * head.gain;
                }
            } else {
                out_l += diff_l * head.gain;
                out_r += diff_r * head.gain;
            }

            // Feedback tap: last head with Even spacing, last TWO
            // heads with Uneven (the manual's spacing side-effect).
            let takes_fb = i.saturating_add(1) == n || (self.spacing == MagnetoSpacing::Uneven && n >= 2 && i.saturating_add(2) == n);
            if takes_fb {
                fb_l += diff_l;
                fb_r += diff_r;
            }
        }

        self.fb_state_l = self.decay_eq.tick(self.fb_damp_l.tick(fb_l), 0);
        self.fb_state_r = self.decay_eq.tick(self.fb_damp_r.tick(fb_r), 1);

        (out_l * 0.5, out_r * 0.5)
    }
}
