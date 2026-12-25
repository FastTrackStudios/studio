//! Unison engine — audio-domain voice multiplication.
//!
//! The one engine behind FTS-Unison (double-tracking simulation) and
//! signal's synth unison: N voices, each an independent pitch-shifted
//! copy of the input with its own detune, pan, and decorrelation
//! delay, summed around the (optional) dry center.
//!
//! Voice layout follows the classic super-saw convention: detunes
//! spread symmetrically across ±detune, pans spread across ±spread,
//! delays grow per voice so no two voices comb the same way. Two
//! voices at full spread with a haas-range delay IS the studio
//! doubler; more voices thicken toward ensemble.

use crate::chain::{Algorithm, PitchChain};
use dsp_core::Glide;
use dsp_core::audio::{AudioConfig, Processor};

pub const MAX_VOICES: usize = 8;
/// Per-voice decorrelation delay ceiling (ms) — sized into the rings.
const MAX_DELAY_MS: f64 = 80.0;
/// How far a voice's delay moves in a sample while it's turned: a tape's
/// slide, where a jump would click.
const DELAY_SLEW: f64 = 0.1;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UnisonConfig {
    /// Number of unison voices (2..=MAX_VOICES).
    pub voices: usize,
    /// Detune span in cents: voices sit at symmetric fractions of ±this.
    pub detune_cents: f64,
    /// Stereo spread 0..1: 0 = all voices center, 1 = hard-panned ends.
    pub spread: f64,
    /// Base decorrelation delay (ms); voice k gets `base·(1 + k/2)`.
    pub delay_ms: f64,
    /// Dry (center) level 0..1.
    pub dry_level: f64,
    /// Voices level 0..1.
    pub wet_level: f64,
    /// Shifting engine for the voices.
    pub algorithm: Algorithm,
}

impl Default for UnisonConfig {
    fn default() -> Self {
        Self {
            voices: 2,
            detune_cents: 12.0,
            spread: 1.0,
            delay_ms: 18.0,
            dry_level: 1.0,
            wet_level: 0.8,
            algorithm: Algorithm::Psola,
        }
    }
}

struct Voice {
    chain: PitchChain,
    ring: Vec<f64>,
    ring_pos: usize,
    /// Constant-power pan gains, and on their way to them with its level.
    gain_l: f64,
    gain_r: f64,
    delay_samples: usize,
    /// The delay it plays at, on its way to that.
    delay: f64,
    level_l: Glide,
    level_r: Glide,
    /// It was one of the voices in the last block, or is fading from it.
    sounds: bool,
    /// Mono voice scratch.
    scratch: Vec<f64>,
    scratch_r: Vec<f64>,
}

pub struct UnisonEngine {
    pub config: UnisonConfig,
    voices: Vec<Voice>,
    dry: Glide,
    /// Nothing has played yet: what is set is where it starts.
    fresh: bool,
    sample_rate: f64,
}

impl UnisonEngine {
    pub fn new() -> Self {
        Self {
            config: UnisonConfig::default(),
            voices: Vec::new(),
            dry: Glide::new(48_000.0),
            fresh: true,
            sample_rate: 48_000.0,
        }
    }

    /// Allocate voices/rings. Call from setup, never the audio thread.
    pub fn prepare(&mut self, sample_rate: f64, max_block: usize) {
        self.sample_rate = sample_rate.max(1.0);
        self.dry = Glide::new(self.sample_rate);
        self.fresh = true;
        // The last voice waits longest.
        let longest = MAX_DELAY_MS * later(MAX_VOICES - 1);
        let ring_len = ((longest / 1000.0) * self.sample_rate) as usize + 3;
        self.voices = (0..MAX_VOICES)
            .map(|_| {
                let mut chain = PitchChain::new();
                chain.algorithm = self.config.algorithm;
                chain.semitones = 0.0;
                chain.mix = 1.0;
                chain.update(AudioConfig {
                    sample_rate: self.sample_rate,
                    max_buffer_size: max_block.max(1),
                });
                Voice {
                    chain,
                    ring: vec![0.0; ring_len],
                    ring_pos: 0,
                    gain_l: core::f64::consts::FRAC_1_SQRT_2,
                    gain_r: core::f64::consts::FRAC_1_SQRT_2,
                    delay_samples: 0,
                    delay: 0.0,
                    level_l: Glide::new(self.sample_rate),
                    level_r: Glide::new(self.sample_rate),
                    sounds: false,
                    scratch: vec![0.0; max_block.max(1)],
                    scratch_r: vec![0.0; max_block.max(1)],
                }
            })
            .collect();
        self.update_voicing();
    }

    /// Re-derive per-voice detune/pan/delay from the config. Cheap;
    /// call whenever config changes.
    pub fn update_voicing(&mut self) {
        let n = self.config.voices.clamp(2, MAX_VOICES);
        for (k, v) in self.voices.iter_mut().enumerate().take(n) {
            // Symmetric spread positions in −1..1 (super-saw layout).
            let pos = if n == 1 { 0.0 } else { 2.0 * k as f64 / (n - 1) as f64 - 1.0 };
            if v.chain.algorithm != self.config.algorithm {
                v.chain.algorithm = self.config.algorithm;
                // What this engine last heard is from when it last played.
                v.chain.reset();
            }
            v.chain.semitones = pos * self.config.detune_cents / 100.0;
            // Constant-power pan at `pos·spread`.
            let pan = pos * self.config.spread.clamp(0.0, 1.0);
            let angle = (pan + 1.0) * core::f64::consts::FRAC_PI_4;
            v.gain_l = angle.cos();
            v.gain_r = angle.sin();
            // Decorrelation: later voices wait longer.
            let d_ms = self.config.delay_ms.clamp(0.0, MAX_DELAY_MS) * later(k);
            v.delay_samples = ((d_ms / 1000.0) * self.sample_rate) as usize;
        }
    }

    pub fn latency(&self) -> usize {
        self.voices.first().map(|v| v.chain.latency()).unwrap_or(0)
    }

    /// Process a stereo block in place: dry·level + Σ voices.
    pub fn process(&mut self, left: &mut [f64], right: &mut [f64]) {
        let n_samples = left.len().min(right.len());
        let n_voices = self.config.voices.clamp(2, MAX_VOICES);
        let dry = self.config.dry_level.clamp(0.0, 1.0);
        // Voice gain compensation: constant loudness as voices stack.
        let wet = self.config.wet_level.clamp(0.0, 1.0) / (n_voices as f64).sqrt();

        let fresh = core::mem::take(&mut self.fresh);
        for (k, v) in self.voices.iter_mut().enumerate() {
            let wanted = k < n_voices;
            if !(wanted || v.sounds) {
                continue;
            }
            if !v.sounds {
                v.delay = v.delay_samples as f64;
                v.level_l = Glide::new(self.sample_rate);
                v.level_r = Glide::new(self.sample_rate);
                // Back after a while: from nothing, and nothing of what it
                // last played.
                if !fresh {
                    v.chain.reset();
                    v.ring.fill(0.0);
                    v.level_l.next(0.0);
                    v.level_r.next(0.0);
                }
            }
            // Mono feed (center image into each voice's shifter).
            for i in 0..n_samples {
                v.scratch[i] = 0.5 * (left[i] + right[i]);
                v.scratch_r[i] = v.scratch[i];
            }
            v.chain.process(&mut v.scratch[..n_samples], &mut v.scratch_r[..n_samples]);
        }
        for i in 0..n_samples {
            let dry = self.dry.next(dry);
            let (mut out_l, mut out_r) = (left[i] * dry, right[i] * dry);
            for (k, v) in self.voices.iter_mut().enumerate() {
                let wanted = k < n_voices;
                if !(wanted || v.sounds) {
                    continue;
                }
                let wet = if wanted { wet } else { 0.0 };
                let (level_l, level_r) = (v.level_l.next(v.gain_l * wet), v.level_r.next(v.gain_r * wet));
                let ring_len = v.ring.len();
                v.ring[v.ring_pos] = v.scratch[i];
                v.delay += (v.delay_samples as f64 - v.delay).clamp(-DELAY_SLEW, DELAY_SLEW);
                let whole = (v.delay as usize).min(ring_len - 2);
                let part = v.delay - whole as f64;
                let at = |back: usize| v.ring[(v.ring_pos + ring_len - back) % ring_len];
                let s = if part == 0.0 {
                    at(whole)
                } else {
                    at(whole) * (1.0 - part) + at(whole + 1) * part
                };
                v.ring_pos = (v.ring_pos + 1) % ring_len;
                out_l += s * level_l;
                out_r += s * level_r;
                v.sounds = wanted || level_l != 0.0 || level_r != 0.0;
            }
            left[i] = out_l;
            right[i] = out_r;
        }
    }

    pub fn reset(&mut self) {
        for v in &mut self.voices {
            v.chain.reset();
            v.ring.fill(0.0);
            v.ring_pos = 0;
            v.sounds = false;
        }
        self.dry = Glide::new(self.sample_rate);
        self.fresh = true;
    }
}

/// How much longer than the first voice `k` waits.
fn later(k: usize) -> f64 {
    1.0 + k as f64 * 0.5
}

impl Default for UnisonEngine {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f64 = 48000.0;

    fn run(config: UnisonConfig, freq: f64, n: usize) -> (Vec<f64>, Vec<f64>) {
        let mut u = UnisonEngine::new();
        u.config = config;
        u.prepare(SR, 512);
        u.update_voicing();
        let mut l: Vec<f64> = (0..n)
            .map(|i| 0.3 * (core::f64::consts::TAU * freq * i as f64 / SR).sin())
            .collect();
        let mut r = l.clone();
        for s in (0..n).step_by(512) {
            let e = (s + 512).min(n);
            let (mut a, mut b) = (l[s..e].to_vec(), r[s..e].to_vec());
            u.process(&mut a, &mut b);
            l[s..e].copy_from_slice(&a);
            r[s..e].copy_from_slice(&b);
        }
        (l, r)
    }

    /// `blocks` of 480 samples of `input`, `turn` called before each.
    fn turned(u: &mut UnisonEngine, blocks: usize, input: impl Fn(usize) -> f64, turn: impl Fn(&mut UnisonConfig, usize)) -> Vec<f64> {
        let mut heard = Vec::new();
        for block in 0..blocks {
            turn(&mut u.config, block);
            u.update_voicing();
            let mut l: Vec<f64> = (0..480).map(|i| input(block * 480 + i)).collect();
            let mut r = l.clone();
            u.process(&mut l, &mut r);
            heard.extend(l);
        }
        heard
    }

    /// Voices taken away while a chord rang and back in the silence after
    /// it don't play what they last heard.
    #[test]
    fn a_voice_that_comes_back_has_forgotten() {
        let mut u = UnisonEngine::new();
        u.config.voices = 4;
        u.config.delay_ms = 80.0;
        u.prepare(SR, 480);
        let heard = turned(
            &mut u,
            200,
            |at| if at < 48_000 { 0.5 * (at as f64 * 0.06).sin() } else { 0.0 },
            |config, block| config.voices = if (50..150).contains(&block) { 2 } else { 4 },
        );
        let after = heard[150 * 480..].iter().fold(0.0_f64, |most, x| most.max(x.abs()));
        assert!(after < 1e-6, "{after} out of silence");
    }

    /// Turned while a low note plays, nothing steps.
    #[test]
    fn its_levels_and_delay_glide() {
        let note = |at: usize| 0.5 * (at as f64 * 0.01).sin();
        let mut u = UnisonEngine::new();
        u.prepare(SR, 480);
        let still = turned(&mut u, 100, note, |_, _| {});
        let mut u = UnisonEngine::new();
        u.prepare(SR, 480);
        let moved = turned(&mut u, 100, note, |config, block| {
            let up = block % 20 < 10;
            config.dry_level = if up { 1.0 } else { 0.5 };
            config.wet_level = if up { 0.8 } else { 0.2 };
            config.delay_ms = if up { 18.0 } else { 23.0 };
        });
        let most = |heard: &[f64]| heard.windows(2).skip(9_600).fold(0.0_f64, |most, w| most.max((w[1] - w[0]).abs()));
        assert!(most(&moved) < most(&still) + 0.01, "{} against {}", most(&moved), most(&still));
    }

    /// The last voice waits as long as it's asked to, at the longest delay.
    #[test]
    fn every_voice_has_room_for_its_delay() {
        let mut u = UnisonEngine::new();
        u.config.voices = MAX_VOICES;
        u.config.delay_ms = MAX_DELAY_MS;
        u.prepare(SR, 480);
        assert!(u.voices.iter().all(|v| v.delay_samples + 1 < v.ring.len()));
    }

    fn tone(buf: &[f64], freq: f64) -> f64 {
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, &x) in buf.iter().enumerate() {
            let ph = core::f64::consts::TAU * freq * i as f64 / SR;
            re += x * ph.cos();
            im += x * ph.sin();
        }
        (re * re + im * im).sqrt() / buf.len() as f64
    }

    #[test]
    fn detuned_voices_widen_the_line() {
        // 440 Hz, 2 voices at ±25 cents: energy appears at ~433.7 and
        // ~446.4 Hz, panned opposite — the doubled line.
        let cfg = UnisonConfig {
            voices: 2,
            detune_cents: 25.0,
            spread: 1.0,
            delay_ms: 0.0,
            dry_level: 0.0,
            wet_level: 1.0,
            ..Default::default()
        };
        let n = 96_000;
        let (l, r) = run(cfg, 440.0, n);
        let late_l = &l[n / 2..];
        let late_r = &r[n / 2..];
        let down = 440.0 * 2.0f64.powf(-25.0 / 1200.0);
        let up = 440.0 * 2.0f64.powf(25.0 / 1200.0);
        // Left carries the down-detuned voice, right the up-detuned.
        assert!(
            tone(late_l, down) > tone(late_l, up) * 1.5,
            "left is the flat voice: down={:.5} up={:.5}",
            tone(late_l, down),
            tone(late_l, up)
        );
        assert!(tone(late_r, up) > tone(late_r, down) * 1.5, "right is the sharp voice");
    }

    #[test]
    fn dry_center_survives_and_wet_scales() {
        let cfg = UnisonConfig {
            voices: 4,
            detune_cents: 15.0,
            spread: 0.8,
            delay_ms: 12.0,
            dry_level: 1.0,
            wet_level: 0.8,
            ..Default::default()
        };
        let n = 96_000;
        let (l, _) = run(cfg, 300.0, n);
        let late = &l[n / 2..];
        // Dry fundamental still present.
        assert!(tone(late, 300.0) > 0.02, "dry center survives");
        // Output remains bounded (voice compensation works).
        let peak = late.iter().cloned().fold(0.0f64, |a, b| a.max(b.abs()));
        assert!(peak < 1.5, "stacked voices stay bounded: {peak:.2}");
    }
}
