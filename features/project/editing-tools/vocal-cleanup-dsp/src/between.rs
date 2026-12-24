//! What lies between sung phrases.
//!
//! Frames that are plainly sung are marked first, with the consonants that
//! hang on them. Only what is left is looked at closely, so a whole song
//! costs little more than its gaps.

use crate::frames::{FLOOR_DB, HOP, Look, Looker, clean, hop, levels};
use crate::keep::{Range, runs};
use crate::{Found, Kind, Settings};

/// An "h", "f" or "t" this near a sung sound belongs to it, seconds.
const NEAR: f64 = 0.04;
/// Air on a word shorter than this is the word's own, seconds: before it (an
/// "h"), and after it (a "ch", a "t" let go).
const WORD_AIR: (f64, f64) = (0.15, 0.19);
/// A breath's shortest and longest, seconds.
const BREATH: (f64, f64) = (0.08, 0.95);
/// A click's longest, seconds.
const CLICK: f64 = 0.015;
/// Noise shorter than this is left alone, seconds.
const NOISE: f64 = 0.03;

/// What one frame is taken for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    Quiet,
    /// A sung or spoken sound.
    Voice,
    /// An "s", "sh" or "f": most of it over 4 kHz.
    Hiss,
    /// Sound that is none of these.
    Other,
}

/// Breaths, clicks, noise and silence between sung phrases, in order and
/// never over each other. What belongs to a word is in none of them.
#[must_use]
pub fn between_phrases(samples: &[f32], rate: f64, settings: &Settings) -> Vec<Found> {
    if !crate::readable(samples, rate) {
        return Vec::new();
    }
    let levels = levels(samples, rate);
    let Some(range) = Range::of(&levels, settings.threshold_db) else {
        let end = samples.len() as f64 / rate;
        let silence = Found {
            kind: Kind::Silence,
            start: 0.0,
            end,
            peak_db: FLOOR_DB,
            sure: 1.0,
        };
        return if end >= settings.least_silence { vec![silence] } else { Vec::new() };
    };
    let part = Part {
        samples,
        rate,
        hop: hop(rate),
        range,
        settings,
    };
    let looks = looks(samples, rate, &levels, &range);
    let marks = marks(&levels, &looks, &range);
    let sung = sung(&marks, &levels, &looks);
    let mut out = Vec::new();
    for (from, to) in runs(&sung, |s| !*s) {
        part.gap(from, to, &levels, &looks, &marks, &mut out);
    }
    out
}

/// Every frame's look, where its level doesn't already say it is sung or quiet.
fn looks(samples: &[f32], rate: f64, levels: &[f64], range: &Range) -> Vec<Look> {
    let mut looker = Looker::new(samples, rate);
    let mut out = vec![Look::default(); levels.len()];
    let wanted = |f: usize| levels.get(f).is_some_and(|l| *l >= range.open - 6.0 && *l < range.loud - 6.0);
    for f in (0..levels.len()).step_by(2) {
        if wanted(f) || wanted(f + 1) {
            for (at, look) in (f..).zip(looker.two(samples, f)) {
                if let Some(slot) = out.get_mut(at) {
                    *slot = look;
                }
            }
        }
    }
    out
}

fn marks(levels: &[f64], looks: &[Look], range: &Range) -> Vec<Mark> {
    (0..levels.len())
        .map(|f| {
            let (level, look) = (levels[f], &looks[f]);
            if level < range.open - 3.0 {
                Mark::Quiet
            } else if level >= range.loud - 6.0 {
                Mark::Voice
            } else if look.bright > 12.0 && look.centroid > 4_500.0 {
                Mark::Hiss
            } else if level >= range.loud - 32.0 && look.pitched > 0.7 && look.flat < 0.12 {
                Mark::Voice
            } else {
                Mark::Other
            }
        })
        .collect()
}

/// A length in frames.
fn frames(seconds: f64) -> usize {
    (seconds / HOP).round() as usize
}

/// Which frames are words: the voice, and the consonants on it.
fn sung(marks: &[Mark], levels: &[f64], looks: &[Look]) -> Vec<bool> {
    // The voice, small holes filled, lone frames dropped.
    let mut sung: Vec<bool> = marks.iter().map(|m| *m == Mark::Voice).collect();
    for (from, to) in runs(&sung, |s| !*s) {
        if from > 0 && to < sung.len() && to - from <= frames(0.025) {
            sung[from..to].fill(true);
        }
    }
    for (from, to) in runs(&sung, |s| *s) {
        if to - from < frames(0.03) {
            sung[from..to].fill(false);
        }
    }
    let voiced = sung.clone();
    let near = frames(NEAR);
    let touches = |sung: &[bool], from: usize, to: usize| {
        let before = sung[from.saturating_sub(near)..from].contains(&true);
        let after = sung[to..(to + near).min(sung.len())].contains(&true);
        (before, after)
    };
    // Consonants, and the ones that hang on those ("sts"): both ways, twice over.
    let sounds = runs(marks, |m| *m != Mark::Quiet);
    for last in [false, false, true] {
        let left: Vec<_> = sounds
            .iter()
            .flat_map(|(from, to)| pieces(marks, &sung, levels, *from, *to))
            .collect();
        for (from, to) in left {
            let long = to - from;
            let (before, after) = touches(&sung, from, to);
            let hiss = marks[from..to].iter().filter(|m| **m == Mark::Hiss).count() * 2 > long;
            let most = if hiss {
                frames(0.35)
            } else {
                frames(if before { WORD_AIR.1 } else { WORD_AIR.0 })
            };
            // A hum on a word is the word: no breath has so plain a spectrum.
            let hum = looks[from..to].iter().map(|l| l.flat).sum::<f64>() / (long as f64) < 0.06;
            let ends = hum || before && dies_away(&levels[from..to]);
            if (before || after) && (long <= most || ends) {
                sung[from..to].fill(true);
            } else if last {
                // Too long for a consonant: only its edge is the word's.
                let edge = near / 2;
                if before {
                    sung[from..from + edge].fill(true);
                }
                if after {
                    sung[to - edge..to].fill(true);
                }
            }
        }
    }
    // What is between two sung sounds that nearly touch is the word too.
    for (from, to) in runs(&sung, |s| !*s) {
        if from > 0 && to < sung.len() && to - from <= near {
            sung[from..to].fill(true);
        }
    }
    // A consonant with no voice left on it was no consonant.
    for (from, to) in runs(&sung, |s| *s) {
        if !voiced[from..to].contains(&true) {
            sung[from..to].fill(false);
        }
    }
    sung
}

/// How far a level falls between a word's ending and the breath after it, dB.
const VALLEY_DB: f64 = 8.0;

/// The stretches of `[from, to)` not yet sung, cut where a hiss starts or
/// ends and at the bottom of every valley between two sounds.
fn pieces(marks: &[Mark], sung: &[bool], levels: &[f64], from: usize, to: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for (from, to) in alike(marks, sung, from, to) {
        // The peak so far, the lowest since, and whether that is a valley.
        let (mut start, mut peak, mut low) = (from, f64::MIN, (from, f64::MAX));
        for f in from..to {
            let level = smooth(levels, f);
            if level < low.1 {
                low = (f, level);
            }
            if peak - low.1 > VALLEY_DB && level - low.1 > VALLEY_DB {
                out.push((start, low.0));
                (start, peak, low) = (low.0, level, (f, level));
            } else if level > peak {
                (peak, low) = (level, (f, level));
            }
        }
        out.push((start, to));
    }
    out.retain(|(a, b)| b > a);
    out
}

/// The level around `frame`, over 25 ms.
fn smooth(levels: &[f64], frame: usize) -> f64 {
    let near = &levels[frame.saturating_sub(2)..(frame + 3).min(levels.len())];
    near.iter().sum::<f64>() / near.len() as f64
}

/// The stretches of `[from, to)` not yet sung, cut where a hiss starts or ends.
fn alike(marks: &[Mark], sung: &[bool], from: usize, to: usize) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    for f in from..to {
        if sung[f] {
            continue;
        }
        let hiss = marks[f] == Mark::Hiss;
        match out.last_mut() {
            Some(last) if last.1 == f && (marks[f - 1] == Mark::Hiss) == hiss => last.1 = f + 1,
            _ => out.push((f, f + 1)),
        }
    }
    out
}

/// Whether a sound only gets quieter: a word's ending, not a breath.
fn dies_away(levels: &[f64]) -> bool {
    let third = levels.len() / 3;
    if third == 0 {
        return true;
    }
    let mean = |l: &[f64]| l.iter().sum::<f64>() / l.len() as f64;
    let (a, b, c) = (mean(&levels[..third]), mean(&levels[third..2 * third]), mean(&levels[2 * third..]));
    a > b + 2.0 && b > c + 1.0
}

struct Part<'a> {
    samples: &'a [f32],
    rate: f64,
    hop: usize,
    range: Range,
    settings: &'a Settings,
}

impl Part<'_> {
    fn seconds(&self, frame: usize) -> f64 {
        (frame * self.hop).min(self.samples.len()) as f64 / self.rate
    }

    fn found(&self, kind: Kind, from: usize, to: usize, sure: f64) -> Found {
        let piece = &self.samples[(from * self.hop).min(self.samples.len())..(to * self.hop).min(self.samples.len())];
        Found {
            kind,
            start: self.seconds(from),
            end: self.seconds(to),
            peak_db: peak_db(piece),
            sure: sure.clamp(0.0, 1.0),
        }
    }

    /// Everything in one gap, in order.
    #[expect(clippy::too_many_arguments, reason = "the part's columns, read side by side")]
    fn gap(&self, from: usize, to: usize, levels: &[f64], looks: &[Look], marks: &[Mark], out: &mut Vec<Found>) {
        // Sounds, with the short dips inside a breath or a rustle filled.
        let mut sounds: Vec<(usize, usize)> = Vec::new();
        for (a, b) in runs(&marks[from..to], |m| *m != Mark::Quiet) {
            let (a, b) = (from + a, from + b);
            match sounds.last_mut() {
                Some(last) if a - last.1 <= frames(0.03) => last.1 = b,
                _ => sounds.push((a, b)),
            }
        }
        let mut done = from;
        for (a, b) in sounds {
            let long = (b - a) as f64 * HOP;
            let kind = if (BREATH.0..=BREATH.1).contains(&long) {
                self.breath(a, b, levels, looks, marks)
                    .map(|sure| self.found(Kind::Breath, a, b, sure))
            } else {
                None
            };
            let kind = kind.or_else(|| (long <= 0.05).then(|| self.click(a, b)).flatten());
            let kind = kind.or_else(|| {
                let over = levels[a..b].iter().copied().fold(f64::MIN, f64::max) - self.range.open;
                (long >= NOISE).then(|| self.found(Kind::Noise, a, b, 0.4 + over / 30.0))
            });
            if let Some(found) = kind {
                self.rest(done, a, levels, out);
                out.push(found);
                done = b;
            }
        }
        self.rest(done, to, levels, out);
    }

    /// How sure `[a, b)` is a breath, when it is one.
    fn breath(&self, a: usize, b: usize, levels: &[f64], looks: &[Look], marks: &[Mark]) -> Option<f64> {
        let heard = || (a..b).filter(|f| marks[*f] != Mark::Quiet);
        let count = heard().count().max(1) as f64;
        let mean = |of: &dyn Fn(usize) -> f64| heard().map(of).sum::<f64>() / count;
        let flat = mean(&|f| looks[f].flat);
        let pitched = mean(&|f| if looks[f].pitched > 0.7 { 1.0 } else { 0.0 });
        let centroid = mean(&|f| looks[f].centroid);
        let level = mean(&|f| levels[f]);
        // A knock is loudest at once; a breath swells.
        let peak = (a..b).max_by(|x, y| levels[*x].total_cmp(&levels[*y])).unwrap_or(a);
        let swell = if (peak - a) as f64 * HOP >= 0.015 { 0.1 } else { -0.1 };
        let score = ramp(flat, 0.08, 0.40) * 0.35
            + ramp(centroid, 1_200.0, 3_000.0) * 0.25
            + ramp(-pitched, -0.5, -0.1) * 0.25
            + ramp(self.range.loud - level, 4.0, 14.0) * 0.15
            + swell;
        let least = 0.85 - 0.5 * self.settings.breath_sensitivity.clamp(0.0, 1.0);
        (score >= least && centroid > 1_000.0).then_some(score)
    }

    /// The click in `[a, b)`, to the millisecond, when it is one.
    fn click(&self, a: usize, b: usize) -> Option<Found> {
        let one = ((self.rate * 0.001) as usize).max(1);
        // Its surroundings are 20 ms on each side.
        let reach = frames(0.02);
        let from = a.saturating_sub(reach) * self.hop;
        let to = ((b + reach) * self.hop).min(self.samples.len());
        let mut last = clean(self.samples[from.saturating_sub(1)]);
        // The slope leaves hum and rumble out.
        let peaks: Vec<f64> = self.samples[from..to]
            .chunks(one)
            .map(|piece| {
                piece.iter().fold(0.0, |most: f64, s| {
                    let step = (clean(*s) - last).abs();
                    last = clean(*s);
                    most.max(step)
                })
            })
            .collect();
        let mut sorted = peaks.clone();
        sorted.sort_unstable_by(f64::total_cmp);
        let usual = sorted.get(sorted.len() / 2)?.max(1e-7);
        let top = peaks.iter().copied().fold(0.0, f64::max);
        let out_db = 20.0 * (top / usual).log10();
        let least = 24.0 - 16.0 * self.settings.click_sensitivity.clamp(0.0, 1.0);
        if out_db < least {
            return None;
        }
        let over = (usual * top).sqrt().max(top * 0.1);
        let first = peaks.iter().position(|p| *p >= over)?;
        let end = peaks.iter().rposition(|p| *p >= over)? + 1;
        if (end - first) as f64 * 0.001 > CLICK {
            return None;
        }
        // Whole frames around it, inside the sound it was found in.
        let low = ((from + first * one) as f64 / self.rate).max(self.seconds(a));
        let high = ((from + end * one) as f64 / self.rate).min(self.seconds(b));
        if high <= low {
            return None;
        }
        let piece = &self.samples[(low * self.rate) as usize..((high * self.rate) as usize).min(self.samples.len())];
        Some(Found {
            kind: Kind::Click,
            start: low,
            end: high,
            peak_db: peak_db(piece),
            sure: ramp(out_db, least - 6.0, least + 14.0),
        })
    }

    /// What is left between two finds: silence, or a floor loud enough to hear.
    fn rest(&self, from: usize, to: usize, levels: &[f64], out: &mut Vec<Found>) {
        let start = out.last().map_or(0.0, |f| f.end).max(self.seconds(from));
        let end = self.seconds(to);
        if to <= from || end - start < self.settings.least_silence {
            return;
        }
        let mean = levels[from..to].iter().sum::<f64>() / (to - from) as f64;
        let hum = mean > -60.0 && mean > self.range.loud - 45.0;
        let kind = if hum { Kind::Noise } else { Kind::Silence };
        let sure = if hum { 0.6 } else { ramp(self.range.open - mean, 0.0, 9.0) };
        out.push(Found {
            start,
            end,
            ..self.found(kind, from, to, sure)
        });
    }
}

/// 0 at `from`, 1 at `to`, straight between.
fn ramp(x: f64, from: f64, to: f64) -> f64 {
    ((x - from) / (to - from)).clamp(0.0, 1.0)
}

/// The loudest sample, dBFS.
fn peak_db(samples: &[f32]) -> f64 {
    let peak = samples.iter().map(|s| clean(*s).abs()).fold(0.0, f64::max);
    (20.0 * peak.max(1e-6).log10()).max(FLOOR_DB)
}
