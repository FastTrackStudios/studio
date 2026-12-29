//! The brickwall limiter: input gain drives the signal into a gain computer
//! (instant attack, one-pole release), and a Character-blended ceiling
//! stage, a golden-ratio hard clip (`dsp_core`'s `GoldenClip`, ClipOnly2 /
//! ADClip8 lineage) morphing into the `ClipSoftly` sine waveshaper
//! (`sin_clip`), holds every sample under the ceiling.
//!
//! Moved from old Studio's FTS Limiter plug-in shell
//! (`crates/studio-engine/plugins/fx/limiter/src/lib.rs` at `6985ad98f`,
//! its `Channel` and `IspEstimator`), which ran it per channel inside
//! nice-plug's `process`. Gains are worked out in `f64` here where the
//! shell used nice-plug's `f32` `db_to_gain`.
//!
//! With [`Settings::true_peak`] on, a short look-ahead stage after that
//! ([`true_peak`]) holds what a converter draws between the samples under
//! the ceiling as well; without it the limiter has no latency.
//!
//! No allocation anywhere: the state is two channels of a few numbers.

use dsp_core::Glide;
use dsp_core::audio::soft_clip::{GoldenClip, sin_clip};

/// The limiter's controls, in the plug-in's units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// Gain into the limiter, dB.
    pub input_db: f64,
    /// The output ceiling, dB: no sample exceeds it.
    pub ceiling_db: f64,
    /// Gain-reduction recovery time, ms (attack is instant).
    pub release_ms: f64,
    /// The ceiling stage: 0 a transparent hard clip, 1 the sine shaper.
    pub character: f64,
    /// The ceiling holds between the samples too (dBTP), for
    /// [`true_peak::LATENCY`] frames of look-ahead.
    pub true_peak: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            input_db: 0.0,
            ceiling_db: -0.3,
            release_ms: 100.0,
            character: 0.5,
            true_peak: true,
        }
    }
}

/// 4-point Catmull-Rom inter-sample peak estimate over the last four input
/// samples: a cheap, allocation-free stand-in for 4x polyphase upsampling
/// that catches the overwhelming majority of inter-sample peaks.
#[derive(Clone, Copy, Debug, Default)]
struct IspEstimator {
    h: [f64; 4],
}

impl IspEstimator {
    #[inline]
    fn push(&mut self, x: f64) -> f64 {
        self.h.rotate_left(1);
        self.h[3] = x;
        let [a, b, c, d] = self.h;
        // Peak of |interpolated curve| between b and c at t = ¼, ½, ¾.
        let mut peak = b.abs().max(c.abs());
        for &t in &[0.25f64, 0.5, 0.75] {
            let t2 = t * t;
            let t3 = t2 * t;
            let v = 0.5
                * (3.0f64.mul_add(-c, 3.0f64.mul_add(b, -a)) + d).mul_add(
                    t3,
                    (4.0f64.mul_add(c, 2.0f64.mul_add(a, -(5.0 * b))) - d).mul_add(t2, 2.0f64.mul_add(b, (-a + c) * t)),
                );
            peak = peak.max(v.abs());
        }
        peak
    }

    const fn reset(&mut self) {
        self.h = [0.0; 4];
    }
}

/// One channel: the gain-reduction envelope, its hard-clip stage and its
/// inter-sample peak estimate.
struct Channel {
    /// The gain multiplier (1 = untouched).
    envelope: f64,
    clip: GoldenClip,
    isp: IspEstimator,
    true_peak: true_peak::TruePeak,
}

impl Channel {
    fn new() -> Self {
        Self {
            envelope: 1.0,
            clip: GoldenClip::new(),
            isp: IspEstimator::default(),
            true_peak: true_peak::TruePeak::new(),
        }
    }

    fn reset(&mut self) {
        self.envelope = 1.0;
        self.clip.reset();
        self.isp.reset();
        self.true_peak.reset();
    }

    /// One sample already in the ceiling's domain (|1| is the ceiling);
    /// returns one within ±1.
    #[inline]
    fn tick(&mut self, normalized: f64, release_coeff: f64, character: f64, true_peak: bool) -> f64 {
        let level = if true_peak { self.isp.push(normalized) } else { normalized.abs() };
        let target = if level > 1.0 { 1.0 / level } else { 1.0 };
        if target < self.envelope {
            self.envelope = target;
        } else {
            self.envelope = (self.envelope - target).mul_add(release_coeff, target);
        }
        let limited = normalized * self.envelope;
        let hard = self.clip.tick(limited, 0);
        let soft = sin_clip(limited);
        (soft - hard).mul_add(character, hard)
    }
}

/// The limiter, stereo.
pub struct Limiter {
    settings: Settings,
    sample_rate: f64,
    channels: [Channel; 2],
    in_gain: f64,
    ceiling: f64,
    inv_ceiling: f64,
    release_coeff: f64,
    /// The deepest reduction in the last block, dB (positive).
    gain_reduction_db: f64,
    /// Each channel's drive into the ceiling, and the ceiling, on their way
    /// to what is set.
    glides: [[Glide; 2]; 2],
}

/// dB to a gain.
fn gain(db: f64) -> f64 {
    10.0_f64.powf(db / 20.0)
}

impl Limiter {
    /// A limiter at `sample_rate` with `settings`.
    #[must_use]
    pub fn new(sample_rate: f64, settings: Settings) -> Limiter {
        let mut limiter = Limiter {
            settings,
            sample_rate: sample_rate.max(1.0),
            channels: [Channel::new(), Channel::new()],
            in_gain: 1.0,
            ceiling: 1.0,
            inv_ceiling: 1.0,
            release_coeff: 0.0,
            gain_reduction_db: 0.0,
            glides: [[Glide::new(sample_rate); 2]; 2],
        };
        limiter.set_settings(settings);
        limiter
    }

    /// How many frames it delays the sound by with the settings as set.
    #[must_use]
    pub const fn latency(&self) -> usize {
        if self.settings.true_peak { true_peak::LATENCY } else { 0 }
    }

    /// The settings as set.
    #[must_use]
    pub const fn settings(&self) -> Settings {
        self.settings
    }

    /// Take `settings` from the next sample on.
    pub fn set_settings(&mut self, settings: Settings) {
        if settings.true_peak != self.settings.true_peak {
            // What it held when it was last switched off is long gone.
            for channel in &mut self.channels {
                channel.true_peak.reset();
            }
        }
        self.settings = settings;
        self.in_gain = gain(settings.input_db);
        self.ceiling = gain(settings.ceiling_db);
        self.inv_ceiling = 1.0 / self.ceiling.max(1e-6);
        let release_s = (settings.release_ms / 1_000.0).max(1e-4);
        self.release_coeff = (-1.0 / (self.sample_rate * release_s)).exp();
    }

    /// Clear the envelopes and the clip stages, keeping the settings.
    pub fn reset(&mut self) {
        for channel in &mut self.channels {
            channel.reset();
        }
        self.gain_reduction_db = 0.0;
    }

    /// The deepest gain reduction of the last block, dB (0 = not limiting).
    #[must_use]
    pub const fn gain_reduction_db(&self) -> f64 {
        self.gain_reduction_db
    }

    /// Limit a stereo block in place.
    pub fn process(&mut self, left: &mut [f64], right: &mut [f64]) {
        let Settings { character, true_peak, .. } = self.settings;
        let mut deepest = 1.0_f64;
        let channels = self.channels.iter_mut().zip(&mut self.glides);
        for ((channel, [drives, ceilings]), samples) in channels.zip([left, right]) {
            for sample in samples.iter_mut() {
                let (in_gain, inv_ceiling) = (drives.next(self.in_gain), ceilings.next(self.inv_ceiling));
                let normalized = *sample * in_gain * inv_ceiling;
                let ceiling = if inv_ceiling == self.inv_ceiling {
                    self.ceiling
                } else {
                    1.0 / inv_ceiling
                };
                let mut played = channel.tick(normalized, self.release_coeff, character, true_peak);
                deepest = deepest.min(channel.envelope);
                if true_peak {
                    let (held, gain) = channel.true_peak.tick(played, self.release_coeff);
                    played = held;
                    deepest = deepest.min(channel.envelope * gain);
                }
                *sample = played * ceiling;
            }
        }
        self.gain_reduction_db = if deepest > 0.0 { -20.0 * deepest.log10() } else { 0.0 };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loud(n: usize) -> Vec<f64> {
        (0..n)
            .map(|i| 1.8 * (i as f64 * 0.031).sin() + if i % 997 == 0 { 2.5 } else { 0.0 })
            .collect()
    }

    #[test]
    fn no_sample_exceeds_the_ceiling_at_any_character() {
        for character in [0.0, 0.5, 1.0] {
            for true_peak in [false, true] {
                let settings = Settings {
                    input_db: 12.0,
                    ceiling_db: -1.0,
                    character,
                    true_peak,
                    ..Settings::default()
                };
                let mut limiter = Limiter::new(48_000.0, settings);
                let (mut l, mut r) = (loud(48_000), loud(48_000));
                limiter.process(&mut l, &mut r);
                let ceiling = gain(-1.0);
                let peak = l.iter().chain(&r).fold(0.0_f64, |p, s| p.max(s.abs()));
                assert!(peak <= ceiling + 1e-12, "{character} {true_peak}: {peak} over {ceiling}");
                assert!(limiter.gain_reduction_db() > 0.0);
            }
        }
    }

    #[test]
    fn quiet_sound_passes_untouched_by_the_hard_clip() {
        let settings = Settings {
            character: 0.0,
            true_peak: false,
            ceiling_db: 0.0,
            ..Settings::default()
        };
        let mut limiter = Limiter::new(48_000.0, settings);
        let input: Vec<f64> = (0..4096).map(|i| 0.25 * (i as f64 * 0.05).sin()).collect();
        let (mut l, mut r) = (input.clone(), input.clone());
        limiter.process(&mut l, &mut r);
        for (a, b) in l.iter().zip(&input) {
            assert!((a - b).abs() < 1e-12);
        }
        assert_eq!(limiter.gain_reduction_db(), 0.0);
    }

    #[test]
    fn a_reset_limiter_plays_as_a_new_one() {
        let mut warm = Limiter::new(48_000.0, Settings::default());
        let (mut l, mut r) = (loud(4096), loud(4096));
        warm.process(&mut l, &mut r);
        warm.reset();
        let mut fresh = Limiter::new(48_000.0, Settings::default());
        let (mut a, mut b) = (loud(4096), loud(4096));
        let (mut c, mut d) = (a.clone(), b.clone());
        warm.process(&mut a, &mut b);
        fresh.process(&mut c, &mut d);
        assert_eq!(a, c);
        assert_eq!(b, d);
    }
}
pub mod master;
pub mod true_peak;
