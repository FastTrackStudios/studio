//! A model that runs at one sample rate, played at another: a neural amp
//! learned at 48 kHz is another amp at 96. The sound is brought to the
//! model's rate and back as it streams, a fixed [`RateMatch::latency`] late.

use alloc::vec;
use alloc::vec::Vec;

use crate::num::{count_to_f64, f64_to_index};

/// Zero crossings of the sinc kept each side.
const CROSSINGS: f64 = 16.0;
/// Points of the sinc kept for each sample of its width.
const FINE: usize = 256;

/// The way to the model's rate and back. Made off the audio thread;
/// [`process`](Self::process) is real-time safe.
pub struct RateMatch {
    there: Stretch,
    back: Stretch,
    into_model: Vec<f64>,
    from_model: Vec<f64>,
    /// Sound ready to go out, oldest first.
    ready: Vec<f64>,
    held: usize,
    latency: usize,
}

impl RateMatch {
    /// For a model that runs at `inner` Hz in sound at `outer`, played in
    /// blocks of up to `most` frames. `None` when they're the same rate.
    #[must_use]
    pub fn new(outer: f64, inner: f64, most: usize) -> Option<RateMatch> {
        let sound = |rate: f64| rate.is_finite() && rate > 0.0;
        if !sound(outer) || !sound(inner) || (outer - inner).abs() <= 1.0 {
            return None;
        }
        let there = Stretch::new(outer, inner, most);
        let inside = there.most_out(most);
        let back = Stretch::new(inner, outer, inside);
        // What the two hold back, so there is always a block ready.
        let behind = 1.0 + count_to_f64(there.half) + (1.0 + count_to_f64(back.half)) * outer / inner;
        let latency = f64_to_index(libm::ceil(behind)) + 1;
        let room = latency + most + back.most_out(inside);
        Some(RateMatch {
            there,
            back,
            into_model: vec![0.0; inside],
            from_model: vec![0.0; inside],
            ready: vec![0.0; room],
            held: latency,
            latency,
        })
    }

    /// The longest block the model is given.
    #[must_use]
    pub fn inner_block(&self) -> usize {
        self.into_model.len()
    }

    /// How many frames late the sound comes out.
    #[must_use]
    pub fn latency(&self) -> usize {
        self.latency
    }

    /// Nothing heard yet.
    pub fn reset(&mut self) {
        self.there.reset();
        self.back.reset();
        self.ready.fill(0.0);
        self.held = self.latency;
    }

    /// `input` through `model` (which fills its second slice from its first,
    /// at its own rate) into `output`, as long, no longer than was said.
    pub fn process(&mut self, input: &[f64], output: &mut [f64], model: impl FnOnce(&[f64], &mut [f64])) {
        let inside = self.there.push(input, &mut self.into_model);
        model(&self.into_model[..inside], &mut self.from_model[..inside]);
        self.held += self.back.push(&self.from_model[..inside], &mut self.ready[self.held..]);
        let frames = output.len().min(self.held);
        output[..frames].copy_from_slice(&self.ready[..frames]);
        output[frames..].fill(0.0);
        self.ready.copy_within(frames..self.held, 0);
        self.held -= frames;
    }
}

/// A stream at one rate, as at another: sample `k` out is the sound at the
/// moment `k` of the new rate, by a windowed sinc.
struct Stretch {
    /// Samples in for each out.
    step: f64,
    /// The sinc's half width, samples in.
    half: usize,
    /// One side of the sinc, [`FINE`] points a sample.
    kernel: Vec<f64>,
    /// The sound still needed, and how much of it there is.
    recent: Vec<f64>,
    held: usize,
    /// Where in it the next sample out is.
    next: f64,
}

impl Stretch {
    fn new(from: f64, to: f64, most: usize) -> Stretch {
        // The band both rates hold.
        let cutoff = (to / from).min(1.0);
        let half = f64_to_index(libm::ceil(CROSSINGS / cutoff));
        let kernel = (0..=half * FINE + 1)
            .map(|k| {
                let x = count_to_f64(k) / count_to_f64(FINE);
                let (turn, along) = (core::f64::consts::PI * x, x / count_to_f64(half));
                if k == 0 {
                    cutoff
                } else if along >= 1.0 {
                    0.0
                } else {
                    let window = 0.42 + 0.5 * libm::cos(core::f64::consts::PI * along) + 0.08 * libm::cos(core::f64::consts::TAU * along);
                    libm::sin(turn * cutoff) / turn * window
                }
            })
            .collect();
        Stretch {
            step: from / to,
            half,
            kernel,
            recent: vec![0.0; 3 * half + most + 4],
            held: half,
            next: count_to_f64(half),
        }
    }

    /// The most samples out for `frames` in.
    fn most_out(&self, frames: usize) -> usize {
        f64_to_index(count_to_f64(frames) / self.step) + 2
    }

    fn reset(&mut self) {
        self.recent.fill(0.0);
        (self.held, self.next) = (self.half, count_to_f64(self.half));
    }

    /// Take `input`; what is ready goes to `out`: how many samples.
    fn push(&mut self, input: &[f64], out: &mut [f64]) -> usize {
        let end = self.held + input.len();
        self.recent[self.held..end].copy_from_slice(input);
        self.held = end;
        let mut made = 0;
        while made < out.len() {
            let whole = f64_to_index(self.next);
            // The whole sinc round it, or it waits.
            if whole + self.half + 1 > self.held {
                break;
            }
            out[made] = self.at(whole, self.next - count_to_f64(whole));
            made += 1;
            self.next += self.step;
        }
        // Keep what the next one reaches back to.
        let done = f64_to_index(self.next).saturating_sub(self.half).min(self.held);
        self.recent.copy_within(done..self.held, 0);
        self.held -= done;
        self.next -= count_to_f64(done);
        made
    }

    /// The sound `past` (0 to 1) after sample `whole`.
    fn at(&self, whole: usize, past: f64) -> f64 {
        let first = (whole + 1).saturating_sub(self.half);
        let near = &self.recent[first..whole + self.half + 1];
        let fine = count_to_f64(FINE);
        near.iter()
            .enumerate()
            .map(|(k, sample)| {
                let x = (count_to_f64(first + k) - count_to_f64(whole) - past).abs() * fine;
                let point = f64_to_index(x);
                let (a, b) = match (self.kernel.get(point), self.kernel.get(point + 1)) {
                    (Some(a), Some(b)) => (*a, *b),
                    _ => return 0.0,
                };
                sample * (a + (b - a) * (x - count_to_f64(point)))
            })
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATES: [(f64, f64); 3] = [(96_000.0, 48_000.0), (44_100.0, 48_000.0), (48_000.0, 44_100.0)];

    fn tone(rate: f64, frames: usize) -> Vec<f64> {
        (0..frames)
            .map(|n| libm::sin(core::f64::consts::TAU * 1_000.0 * count_to_f64(n) / rate))
            .collect()
    }

    /// A tone through nothing at the inner rate comes back as it went in,
    /// `latency` late, however the blocks fall.
    #[test]
    fn it_comes_back_as_it_went_in_and_as_late_as_it_says() {
        for (outer, inner) in RATES {
            let mut matched = RateMatch::new(outer, inner, 256).expect("two rates");
            let sound = tone(outer, 40_000);
            let mut heard = Vec::new();
            let mut at = 0;
            for frames in [256, 1, 37, 128, 64, 200].into_iter().cycle() {
                let end = (at + frames).min(sound.len());
                let mut out = vec![0.0; end - at];
                matched.process(&sound[at..end], &mut out, |from, to| {
                    assert!(from.len() <= 256 * 2 + 2);
                    to.copy_from_slice(from);
                });
                heard.extend(out);
                at = end;
                if at == sound.len() {
                    break;
                }
            }
            let late = matched.latency();
            for n in 1_000..sound.len() - late {
                let (got, want) = (heard[n + late], sound[n]);
                assert!((got - want).abs() < 2e-3, "{outer} by {inner}, frame {n}: {got} is not {want}");
            }
        }
    }

    /// The model hears its own rate: what it makes of a tone is what it
    /// makes of it there.
    #[test]
    fn the_model_hears_the_tone_at_its_own_rate() {
        let mut matched = RateMatch::new(96_000.0, 48_000.0, 512).expect("two rates");
        let sound = tone(96_000.0, 96_000);
        let (mut frames, mut turns, mut before) = (0, 0, 0.0);
        let mut out = vec![0.0; 512];
        for block in sound.chunks_exact(512) {
            matched.process(block, &mut out, |from, to| {
                frames += from.len();
                for sample in from {
                    turns += usize::from(before < 0.0 && *sample >= 0.0);
                    before = *sample;
                }
                to.copy_from_slice(from);
            });
        }
        assert!(frames.abs_diff(48_000) < 600, "{frames} frames of a second");
        assert!(turns.abs_diff(1_000) < 15, "{turns} turns of a 1 kHz tone");
        assert!(RateMatch::new(48_000.0, 48_000.0, 512).is_none());
    }
}
