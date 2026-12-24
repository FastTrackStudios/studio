//! Where notes and words start.
//!
//! Found from the spectrum (how much louder each band is than a moment ago,
//! so a new note under a ringing one counts and a low string's own wave
//! doesn't), then placed to the sample where the waveform changes.

use crate::frames::{clean, hop, levels};
use crate::keep::Range;
use crate::spectrum::Spectrum;

/// Two attacks are never closer than this, seconds.
const APART: f64 = 0.045;
/// How many frames back a band is compared with.
const BACK: usize = 3;
/// And how many before that: a low string's wave comes round slower than one
/// frame sees (a low E, 24 ms), and each time round isn't a note.
const ROUND: usize = 6;
/// A rise this small may still be a note when it stands [`ALONE`] times over
/// what's usual about it: a new pitch under heavy distortion, as loud as the last.
const SOFT: f64 = 0.06;
const ALONE: f64 = 10.0;
/// How many frames on each side the usual amount of change is taken from.
const AROUND: usize = 20;

/// Where notes and words start, seconds, in order. `sensitivity` 0 finds the
/// plainest only, 1 every small one; 0.5 suits most parts.
#[must_use]
pub fn attacks(samples: &[f32], rate: f64, sensitivity: f64) -> Vec<f64> {
    if !crate::readable(samples, rate) {
        return Vec::new();
    }
    let levels = levels(samples, rate);
    let Some(range) = Range::of(&levels, None) else {
        return Vec::new();
    };
    let quieter = 1.0 - sensitivity.clamp(0.0, 1.0);
    let rise = rises(samples, rate, levels.len(), range.loud);
    // A distorted part changes less at every note than a clean one.
    let mut sorted = rise.clone();
    sorted.sort_unstable_by(f64::total_cmp);
    let big = sorted[(sorted.len() - 1) * 98 / 100];
    let least = (0.10 + 0.50 * quieter).min(big * (0.3 + 0.6 * quieter)).max(0.04);
    let mut close = Close::new(rate);
    let mut found: Vec<(usize, f64)> = Vec::new();
    for f in 0..rise.len() {
        let here = rise[f];
        let near = &rise[f.saturating_sub(4)..(f + 5).min(rise.len())];
        if here < least.min(SOFT) || near.iter().any(|r| *r > here) {
            continue;
        }
        let around = &rise[f.saturating_sub(AROUND)..(f + AROUND).min(rise.len())];
        let usual = around.iter().sum::<f64>() / around.len() as f64;
        if here < least && here < usual * ALONE {
            continue;
        }
        // What it leads to: a note cut off is a change too, to nothing.
        let after = &levels[(f + BACK).min(levels.len())..(f + BACK + 8).min(levels.len())];
        let reached = after.iter().copied().fold(f64::MIN, f64::max);
        if here < usual * (1.2 + quieter) || reached < range.open.max(range.loud - 32.0 + 12.0 * (quieter - 0.5)) {
            continue;
        }
        let at = start(samples, rate, f, &mut close);
        match found.last_mut() {
            Some(last) if (at.saturating_sub(last.0) as f64) < APART * rate => {
                if here > last.1 * 1.5 {
                    *last = (at, here);
                }
            }
            _ => found.push((at, here)),
        }
    }
    found.into_iter().map(|(at, _)| at as f64 / rate).collect()
}

/// How much every frame's bands rose, on average, in nepers.
fn rises(samples: &[f32], rate: f64, frames: usize, loud: f64) -> Vec<f64> {
    let size = ((rate * 0.02) as usize).next_power_of_two().max(16);
    let mut spectrum = Spectrum::new(size);
    let bins = spectrum.bins();
    let edges = edges(rate, bins);
    let bands = edges.len() - 1;
    let quiet = 10_f64.powf((loud - 45.0) / 20.0) as f32;
    let (mut a, mut b) = (vec![0.0; bins], vec![0.0; bins]);
    // The last few frames' bands, round and round.
    let kept = BACK + ROUND + 1;
    let mut past = vec![quiet.ln(); kept * bands];
    let hop = hop(rate) as isize;
    let mut out = Vec::with_capacity(frames + 1);
    for f in (0..frames).step_by(2) {
        let begin = |f: usize| f as isize * hop + hop / 2 - bins as isize;
        spectrum.pair(samples, begin(f), begin(f + 1), &mut a, &mut b);
        for (f, power) in [(f, &a), (f + 1, &b)] {
            let row = |back: usize| ((f + kept - back) % kept) * bands;
            let (now, then) = (row(0), row(BACK));
            let mut sum = 0.0;
            for band in 0..bands {
                let p: f32 = power[edges[band]..edges[band + 1]].iter().sum();
                let level = (p.sqrt() + quiet).ln();
                past[now + band] = level;
                // Against the loudest neighbour, so a slide or vibrato isn't a note.
                let low = band.saturating_sub(1);
                let high = (band + 2).min(bands);
                let was = past[then + low..then + high].iter().copied().fold(f32::MIN, f32::max);
                let was = (BACK + 1..=BACK + ROUND).map(|back| past[row(back) + band]).fold(was, f32::max);
                sum += f64::from((level - was).max(0.0));
            }
            out.push(sum / bands as f64);
        }
    }
    out.truncate(frames);
    out
}

/// Band edges in bins, a quarter of an octave apart where the bins allow.
fn edges(rate: f64, bins: usize) -> Vec<usize> {
    let hz = rate / (2 * bins) as f64;
    let mut out = vec![1];
    let mut edge = 60.0;
    while edge < 12_000.0_f64.min(rate * 0.45) {
        let bin = ((edge / hz).round() as usize).min(bins);
        if out.last().is_some_and(|last| bin > *last) {
            out.push(bin);
        }
        edge *= 1.19;
    }
    if out.len() < 2 {
        out.push(bins.max(2));
    }
    out
}

/// The sample the attack in `frame` starts at: where splitting the waveform
/// in two makes each side most like itself (the Akaike picker of
/// seismology), on the slope of the wave so a pick shows over a ringing note.
fn start(samples: &[f32], rate: f64, frame: usize, close: &mut Close) -> usize {
    let middle = frame * hop(rate) + hop(rate) / 2;
    let (before, after) = ((rate * 0.030) as usize, (rate * 0.012) as usize);
    let from = middle.saturating_sub(before).max(1);
    let to = (middle + after).min(samples.len());
    if to <= from + 16 {
        return middle.min(samples.len());
    }
    let slope = |i: usize| (clean(samples[i]) - clean(samples[i - 1])).powi(2);
    // Up to the steepest place: what follows is the note, not its start.
    let (steepest, most) = (from..to).fold((from, 0.0), |best, i| if slope(i) > best.1 { (i, slope(i)) } else { best });
    let to = (steepest + (rate * 0.003) as usize).min(to);
    let all: f64 = (from..to).map(slope).sum();
    let tiny = most * 1e-6 + 1e-16;
    let count = (to - from) as f64;
    let (mut left, mut best) = (0.0, (from, f64::MAX));
    for i in from..to {
        let n = (i - from) as f64;
        if n >= 8.0 && count - n >= 8.0 {
            let cost = n * (left / n + tiny).ln() + (count - n) * ((all - left).max(0.0) / (count - n) + tiny).ln();
            if cost < best.1 {
                best = (i, cost);
            }
        }
        left += slope(i);
    }
    // A note that is no louder than what it follows (heavy distortion) has no
    // such place: then where its spectrum changed.
    let n = best.0 - from;
    let first: f64 = (from..best.0).map(slope).sum::<f64>() / n.max(1) as f64;
    let second = (all - first * n as f64).max(0.0) / (count - n as f64).max(1.0);
    if second < first * 4.0 {
        return close.change(samples, middle.saturating_sub(hop(rate) * BACK / 2));
    }
    // The first sample that moved is the one before the slope.
    best.0 - 1
}

/// How many short windows [`Close`] looks at, and how many bands of each.
const STEPS: usize = 36;
const BANDS: usize = 12;

/// Finds where the spectrum changes, in short windows close together.
struct Close {
    spectrum: Spectrum,
    a: Vec<f32>,
    b: Vec<f32>,
    /// Samples from one window to the next: about a millisecond.
    step: usize,
}

impl Close {
    fn new(rate: f64) -> Self {
        let spectrum = Spectrum::new(((rate * 0.004) as usize).next_power_of_two().max(32));
        let bins = spectrum.bins();
        Self {
            spectrum,
            a: vec![0.0; bins],
            b: vec![0.0; bins],
            step: ((rate * 0.001) as usize).max(1),
        }
    }

    /// The sample near `at` where what is before differs most from what is after.
    fn change(&mut self, samples: &[f32], at: usize) -> usize {
        let mut seen = [[0.0_f64; BANDS]; STEPS];
        let bins = self.spectrum.bins();
        let first = at as isize - (STEPS / 2 * self.step) as isize;
        let begin = |i: usize| first + (i * self.step) as isize - bins as isize;
        for i in (0..STEPS).step_by(2) {
            self.spectrum.pair(samples, begin(i), begin(i + 1), &mut self.a, &mut self.b);
            for (i, power) in [(i, &self.a), (i + 1, &self.b)] {
                for (band, level) in seen[i].iter_mut().enumerate() {
                    // Even steps in the logarithm of frequency.
                    let edge = |b: usize| (bins as f64).powf(b as f64 / BANDS as f64) as usize;
                    let (from, to) = (edge(band), edge(band + 1).max(edge(band) + 1).min(bins));
                    let sum: f32 = power[from.min(to - 1)..to].iter().sum();
                    *level = f64::from(sum + 1e-12).ln();
                }
            }
        }
        let mut all = [0.0; BANDS];
        for row in &seen {
            for (sum, x) in all.iter_mut().zip(row) {
                *sum += x;
            }
        }
        let mut left = [0.0; BANDS];
        let mut best = (STEPS / 2, 0.0);
        for (i, row) in seen.iter().enumerate() {
            if i >= 6 && i + 6 <= STEPS {
                let (n, m) = (i as f64, (STEPS - i) as f64);
                let apart: f64 = left.iter().zip(&all).map(|(l, a)| (l / n - (a - l) / m).powi(2)).sum();
                let score = apart * n * m;
                if score > best.1 {
                    best = (i, score);
                }
            }
            for (sum, x) in left.iter_mut().zip(row) {
                *sum += x;
            }
        }
        usize::try_from(first + (best.0 * self.step) as isize)
            .unwrap_or(0)
            .min(samples.len().saturating_sub(1))
    }
}
