//! Multi-tap delay line with seed-based tap positioning.
//!
//! Ported from `CloudSeedCore` MultitapDelay.h (MIT, Ghost Note Audio).
//! Supports both manual tap placement and `CloudSeed`'s randomized
//! tap distribution with phase-randomized gains and exponential decay.

use dsp_core::num;

use dsp_core::audio::db::db_to_linear;
use dsp_core::audio::delay_line::DelayLine;

use super::lcg_random::random_buffer_cross_seed;

/// Maximum number of taps.
pub const MAX_TAPS: usize = 256;
/// Default capacity: 2 seconds at 48kHz. Resized by `set_sample_rate`.
const DEFAULT_SAMPLE_RATE: f64 = 48000.0;
/// Buffer length in seconds.
const BUFFER_SECONDS: f64 = 2.0;

/// A single tap with delay time (in samples) and gain.
#[derive(Clone, Copy)]
pub struct Tap {
    pub delay_samples: usize,
    pub gain: f64,
}

/// One tap's live state. `tap_gains` and `tap_positions`, two parallel
/// `[f64; MAX_TAPS]` arrays walked by the same index, before.
#[derive(Clone, Copy, Default)]
struct TapSlot {
    /// Tap position, scaled by `length_scaler` in `tick`.
    position: f64,
    /// Tap gain, phase included (`CloudSeed` randomizes the sign).
    gain: f64,
    /// Baked from the above and the delay's settings (see `bake`): where
    /// the tap reads, and its decay factor.
    read_offset: usize,
    decay_effective: f64,
}

/// Sign-balance a tap train (Moorer).
///
/// An all-positive spike train has a strong net-positive area, which
/// reads as a subsonic thump in the IR spectrum. Flipping each tap
/// against the running sum keeps the timing and level while cancelling
/// the DC lobe — plain alternation leaves ~0.4 of residual area,
/// because the gains decay.
pub fn sign_balance(taps: &mut [Tap]) {
    let mut sum = 0.0;
    for tap in taps {
        if sum > 0.0 {
            tap.gain = -tap.gain;
        }
        sum += tap.gain;
    }
}

pub struct MultitapDelay {
    buffer: DelayLine,
    taps: [TapSlot; MAX_TAPS],
    seed_values: Vec<f64>,
    seed: u64,
    cross_seed: f64,
    count: usize,
    length_samples: f64,
    decay: f64,
    /// The taps' read offsets and decay factors, and the train's gain,
    /// need recomputing — every tick did it before (an `exp` per tap).
    stale: bool,
    total_gain: f64,
}

impl MultitapDelay {
    #[must_use]
    pub fn new(max_delay: usize) -> Self {
        let default_len = num::f64_to_index(DEFAULT_SAMPLE_RATE * BUFFER_SECONDS);
        let mut mt = Self {
            buffer: DelayLine::new(max_delay.saturating_add(2).max(default_len)),
            taps: [TapSlot::default(); MAX_TAPS],
            seed_values: Vec::new(),
            seed: 0,
            cross_seed: 0.0,
            count: 1,
            length_samples: 1000.0,
            decay: 1.0,
            stale: true,
            total_gain: 0.0,
        };
        mt.update_seeds();
        mt
    }

    /// Resize the buffer for the actual sample rate. Allocates; call from
    /// setup, never from the audio tick.
    pub fn set_sample_rate(&mut self, sample_rate: f64) {
        let len = num::f64_to_index(sample_rate * BUFFER_SECONDS);
        if len > self.buffer.len() {
            self.buffer = DelayLine::new(len);
        }
        self.stale = true;
    }

    pub fn set_seed(&mut self, seed: u64) {
        self.seed = seed;
        self.update_seeds();
    }

    pub fn set_cross_seed(&mut self, cross_seed: f64) {
        self.cross_seed = cross_seed;
        self.update_seeds();
    }

    pub fn set_tap_count(&mut self, count: usize) {
        self.count = count.clamp(1, MAX_TAPS);
        self.stale = true;
        self.update_taps();
    }

    pub fn set_tap_length(&mut self, length_samples: usize) {
        self.length_samples = num::count_to_f64(length_samples).max(10.0);
        self.stale = true;
        self.update_taps();
    }

    pub const fn set_tap_decay(&mut self, decay: f64) {
        self.decay = decay;
        self.stale = true;
    }

    /// Set taps manually from a slice of Tap structs (for Room/Reflections).
    pub fn set_taps(&mut self, taps: &[Tap]) {
        self.count = taps.len().min(MAX_TAPS);
        // Set length_samples = count so that length_scaler = 1.0 in tick(),
        // making tap_positions work as absolute sample offsets.
        self.length_samples = num::count_to_f64(self.count);
        self.decay = 0.0; // Gains are already baked into tap_gains
        self.stale = true;
        // Zipping against the fixed-size slot array is the MAX_TAPS cap.
        for (slot, tap) in self.taps.iter_mut().zip(taps) {
            slot.position = num::count_to_f64(tap.delay_samples);
            slot.gain = tap.gain;
        }
    }

    /// Generate randomized taps with exponential decay (legacy API).
    pub fn set_random_taps(&mut self, count: usize, max_delay: usize, decay: f64, seed: u32) {
        self.seed = u64::from(seed);
        self.count = count.min(MAX_TAPS);
        self.length_samples = num::count_to_f64(max_delay);
        self.decay = decay;
        self.stale = true;
        self.update_seeds();
    }

    /// Write a sample and return the sum of all taps.
    #[inline]
    pub fn tick(&mut self, input: f64) -> f64 {
        if self.stale {
            self.bake();
        }
        self.buffer.write(input);
        let total_gain = self.total_gain;
        let mut output = 0.0;
        for tap in self.taps.iter().take(self.count) {
            output += self.buffer.read(tap.read_offset) * tap.gain * tap.decay_effective * total_gain;
        }
        output
    }

    /// Sum one hall reflection train a tap at a time. A tap that reaches
    /// into this block needs the sample loop, since it reads a new write.
    /// Keep the tap order and all three gain multiplications unchanged.
    pub(crate) fn reflections(&mut self, input: &[f64], output: &mut [f64], level: f64) {
        use crate::algorithm::STAGE_BLOCK;
        if self.stale {
            self.bake();
        }
        let n = input.len();
        if n > STAGE_BLOCK || self.taps.iter().take(self.count).any(|tap| tap.read_offset <= n) {
            for (y, &x) in output.iter_mut().zip(input) {
                *y = self.tick(x) * level;
            }
            return;
        }
        let mut samples = [0.; STAGE_BLOCK];
        output.fill(0.);
        for tap in self.taps.iter().take(self.count) {
            // tick reads immediately after writing, so before the write
            // that same sample is one frame closer.
            self.buffer.read_run(tap.read_offset - 1, &mut samples[..n]);
            for (y, x) in output.iter_mut().zip(&samples[..n]) {
                *y += x * tap.gain * tap.decay_effective * self.total_gain;
            }
        }
        for y in output {
            *y *= level;
        }
        self.buffer.write_block(input);
    }

    /// Work out each tap's read offset and decay factor and the train's gain
    /// — what `tick` computed for every tap on every sample. Same math, in
    /// the same order, so the output is bit-identical.
    fn bake(&mut self) {
        let length_scaler = self.length_samples / num::count_to_f64(self.count.max(1));
        self.total_gain = 3.0 / (1.0 + num::count_to_f64(self.count)).sqrt() * self.decay.mul_add(2.0, 1.0);
        let max_offset = self.buffer.len().saturating_sub(2);
        for tap in self.taps.iter_mut().take(self.count) {
            let offset = tap.position * length_scaler;
            tap.decay_effective = (-offset / self.length_samples * 3.3).exp().mul_add(self.decay, 1.0 - self.decay);
            // +1 because the read is relative to the write that just happened:
            // read(1) is the sample written this tick (offset 0 in the old code).
            tap.read_offset = num::f64_to_index(offset).min(max_offset).saturating_add(1);
        }
        self.stale = false;
    }

    pub fn clear(&mut self) {
        self.buffer.clear();
    }

    pub fn reset(&mut self) {
        self.clear();
    }

    /// `CloudSeed` tap generation: seed-based positions with phase-randomized gains.
    fn update_taps(&mut self) {
        self.stale = true;
        // Three seed values per tap: phase sign, gain in dB, position
        // offset. `chunks_exact` is the "enough seeds left" test the
        // nested `get` chain was doing by hand; slots past the end of
        // the seed buffer keep their previous values.
        for (i, (slot, seeds)) in self.taps.iter_mut().zip(self.seed_values.chunks_exact(3)).enumerate() {
            let [seed_phase, seed_gain, seed_pos] = seeds else {
                continue;
            };
            let phase = if *seed_phase < 0.5 { 1.0 } else { -1.0 };
            slot.gain = db_to_linear(seed_gain.mul_add(20.0, -20.0)) * phase;
            slot.position = num::count_to_f64(i) + seed_pos;
        }
    }

    fn update_seeds(&mut self) {
        self.seed_values = random_buffer_cross_seed(self.seed, MAX_TAPS * 3, self.cross_seed);
        self.update_taps();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reflection_runs_null_against_ticks_across_wrap_and_short_taps() {
        let mut reference = MultitapDelay::new(100);
        let mut blocks = MultitapDelay::new(100);
        for delay in [39, 0, 32, 7, 1024] {
            let taps = [
                Tap {
                    delay_samples: delay,
                    gain: -0.7,
                },
                Tap {
                    delay_samples: 411,
                    gain: 0.4,
                },
            ];
            reference.set_taps(&taps);
            blocks.set_taps(&taps);
            for k in 0..1300 {
                let input: [f64; 32] = std::array::from_fn(|i| ((k * 32 + i) as f64 * 0.019).sin());
                let mut output = [0.; 32];
                let n = if k % 3 == 0 { 19 } else { 32 };
                blocks.reflections(&input[..n], &mut output[..n], 0.61);
                for (&x, &y) in input.iter().zip(&output).take(n) {
                    assert_eq!((reference.tick(x) * 0.61).to_bits(), y.to_bits());
                }
            }
        }
    }

    #[test]
    fn manual_taps_arrive_on_time() {
        let mut mt = MultitapDelay::new(48000);
        mt.set_taps(&[
            Tap {
                delay_samples: 100,
                gain: 0.5,
            },
            Tap {
                delay_samples: 250,
                gain: 0.25,
            },
        ]);

        let mut hits = Vec::new();
        for n in 0..400 {
            let x = if n == 0 { 1.0 } else { 0.0 };
            let y = mt.tick(x);
            if y.abs() > 1e-6 {
                hits.push((n, y));
            }
        }
        assert_eq!(hits.len(), 2, "two taps expected: {hits:?}");
        assert_eq!(hits[0].0, 100, "first tap timing");
        assert_eq!(hits[1].0, 250, "second tap timing");
        // total_gain scaling applies on top of the raw tap gain.
        assert!(hits[0].1 > hits[1].1, "earlier tap should be louder");
    }

    #[test]
    fn no_nan() {
        let mut mt = MultitapDelay::new(48000);
        mt.set_random_taps(64, 24000, 0.8, 1234);
        for i in 0..48000 {
            let y = mt.tick((f64::from(i) * 0.1).sin());
            assert!(y.is_finite());
        }
    }
}
