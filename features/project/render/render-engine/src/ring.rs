//! How a drum's hits ring out, a range at a time ([`render::Fade`]): the
//! drum's low note, its body, its attack.
//!
//! Every hit is read on its own, from its attack until just before the next
//! hit of the drum (or as far as asked), so a long tom is followed all the
//! way and the next hit is never taken for a tail. The figures are the
//! middle one of the hits' (the median): a ghost note or a hit over a loud
//! leak doesn't decide them.

use render::{Fade, FadeChange, HitRange, SILENCE};

/// A hit with less room than this before the next isn't followed, s.
const LEAST_ROOM_S: f64 = 0.060;
/// A range's loudest moment comes within this of the hit, s.
const PEAK_WITHIN_S: f64 = 0.150;
/// The filters run this long before a hit, to have settled at it, s.
pub const SETTLE_S: f64 = 0.100;
/// Levels are read every millisecond.
const STEP_S: f64 = 0.001;
/// Where a drum's note is looked for, Hz.
const NOTES: (f64, f64) = (35.0, 400.0);
/// Steps an octave the note is looked for in.
const NOTE_STEPS: f64 = 24.0;
/// A note this far under the strongest is still the drum's lowest, dB.
const NOTE_WITHIN_DB: f64 = 6.0;
/// A note holds at least this much of the sound, dB.
const NOTE_LEAST_DB: f64 = -20.0;
/// The soft and the loud hits are at least this far apart, dB.
const GROUPS_APART_DB: f64 = 4.0;

fn db(power: f64) -> f64 {
    if power > 0.0 {
        (10.0 * power.log10()).max(SILENCE)
    } else {
        SILENCE
    }
}

/// One hit, mono, with what comes before it (the filters settle on that).
#[derive(Debug, Clone)]
pub struct Tail {
    samples: Vec<f64>,
    /// Where the hit is in them.
    hit: usize,
}

/// Each of `hits` (seconds, in time order) cut out of `stereo`, which
/// begins at `from`: until `reach` after it, or just before the next of
/// `hits` and `others`. None where the next comes too soon to hear a fade.
#[must_use]
pub fn tails(stereo: &[f32], rate: u32, from: f64, hits: &[f64], others: &[f64], reach: f64) -> Vec<Option<Tail>> {
    let frame = |at: f64| (((at - from) * f64::from(rate)).round().max(0.0) as usize).min(stereo.len() / 2);
    hits.iter()
        .map(|at| {
            let room = room(*at, hits, others).min(reach);
            (room >= LEAST_ROOM_S).then(|| {
                let (start, hit, end) = (frame(at - SETTLE_S), frame(*at), frame(at + room));
                Tail {
                    samples: stereo[2 * start..2 * end]
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|f| (f64::from(f[0]) + f64::from(f[1])) / 2.0)
                        .collect(),
                    hit: hit - start,
                }
            })
        })
        .collect()
}

/// How long the hit at `at` has before the next, s.
fn room(at: f64, hits: &[f64], others: &[f64]) -> f64 {
    hits.iter()
        .chain(others)
        // The same hit given twice, a hair apart, is one.
        .filter(|next| **next > at + 0.005)
        .fold(f64::INFINITY, |least, next| least.min(next - at))
        - render::BEFORE_NEXT_HIT_MS / 1000.0
}

// The ranges.

/// The ranges a drum whose low note is `note` is read in, Hz.
#[must_use]
pub fn ranges(note: Option<f64>, rate: u32) -> Vec<(HitRange, f64, f64)> {
    let half_octave = std::f64::consts::SQRT_2;
    let top = f64::from(rate) * 0.45;
    let above = note.map_or(100.0, |note| note * 2.0);
    [
        Some((HitRange::Whole, 0.0, f64::from(rate) / 2.0)),
        note.map(|note| (HitRange::Note, note / half_octave, note * half_octave)),
        Some((HitRange::Body, above, 2_000.0)),
        Some((HitRange::Attack, 2_000.0, 12_000.0_f64.min(top))),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// The drum's lowest strong note, Hz: between 35 and 400 Hz, from 20 ms
/// after each hit (past the stick) for up to 400 ms. None when nothing
/// there stands out of the sound: a cymbal.
#[must_use]
pub fn note(tails: &[Option<Tail>], rate: u32) -> Option<f64> {
    let r = f64::from(rate);
    let steps = ((NOTES.1 / NOTES.0).log2() * NOTE_STEPS) as usize;
    let at = |n: f64| NOTES.0 * 2_f64.powf(n / NOTE_STEPS);
    let mut power = vec![0.0; steps + 1];
    let mut all = 0.0;
    // The first many are the drum as well as all of them.
    for tail in tails.iter().flatten().take(48) {
        let heard = &tail.samples[(tail.hit + (0.020 * r) as usize).min(tail.samples.len())..];
        let heard = &heard[..heard.len().min((0.400 * r) as usize)];
        if heard.is_empty() {
            continue;
        }
        let n = heard.len() as f64;
        all += heard.iter().map(|s| s * s).sum::<f64>() / n;
        // Faded out, not in: a note is strongest where it begins.
        let faded: Vec<f64> = heard
            .iter()
            .enumerate()
            .map(|(i, s)| s * (std::f64::consts::FRAC_PI_2 * i as f64 / n).cos().powi(2))
            .collect();
        for (step, power) in power.iter_mut().enumerate() {
            // (Half of them, for the fade: the window's own sum.)
            *power += strength(&faded, at(step as f64) / r) / (n / 2.0).powi(2) * 2.0;
        }
    }
    let levels: Vec<f64> = power.iter().map(|p| db(*p)).collect();
    let strongest = levels.iter().copied().fold(SILENCE, f64::max);
    if all <= 0.0 || strongest - db(all) < NOTE_LEAST_DB {
        return None;
    }
    (1..steps)
        .find(|n| levels[*n] >= strongest - NOTE_WITHIN_DB && levels[*n] >= levels[n - 1] && levels[*n] > levels[n + 1])
        .map(|n| {
            let (low, here, high) = (levels[n - 1], levels[n], levels[n + 1]);
            let bend = 2.0f64.mul_add(-here, low + high);
            let off = if bend < 0.0 { (low - high) / (2.0 * bend) } else { 0.0 };
            at(n as f64 + off.clamp(-0.5, 0.5))
        })
}

/// How strongly `x` holds `cycles` a sample: its sum against that wave, squared.
fn strength(x: &[f64], cycles: f64) -> f64 {
    let turn = 2.0 * (std::f64::consts::TAU * cycles).cos();
    let (mut one, mut two) = (0.0, 0.0);
    for s in x {
        (two, one) = (one, turn.mul_add(one, s - two));
    }
    one.mul_add(one, two * two) - turn * one * two
}

/// A second-order low- or high-pass at `hz` (RBJ).
fn pass(x: &mut [f64], rate: u32, hz: f64, q: f64, high: bool) {
    let w = std::f64::consts::TAU * hz / f64::from(rate);
    let (alpha, cos) = (w.sin() / (2.0 * q), w.cos());
    let a0 = 1.0 + alpha;
    let edge = if high { 1.0 + cos } else { 1.0 - cos } / 2.0 / a0;
    let middle = if high { -2.0 * edge } else { 2.0 * edge };
    let (a1, a2) = (-2.0 * cos / a0, (1.0 - alpha) / a0);
    let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
    for s in x {
        let y = edge * *s + middle * x1 + edge * x2 - a1 * y1 - a2 * y2;
        (x2, x1, y2, y1) = (x1, *s, y1, y);
        *s = y;
    }
}

/// The Qs of a fourth-order Butterworth's two sections.
const FOURTH: [f64; 2] = [0.541_196_1, 1.306_563];

// A fade.

/// One hit's fade in one range.
struct One {
    peak_db: f64,
    fade_ms: Option<f64>,
    falls_db: f64,
    db_per_second: Option<f64>,
}

fn one(tail: &Tail, rate: u32, (range, low, high): (HitRange, f64, f64)) -> Option<One> {
    let mut x = tail.samples.clone();
    if range != HitRange::Whole {
        for q in FOURTH {
            pass(&mut x, rate, low, q, true);
            if range == HitRange::Body {
                // Again: the note is the loudest thing a drum has, and a
                // body that dies sooner must not be read as the note's ring.
                pass(&mut x, rate, low, q, true);
            }
            pass(&mut x, rate, high, q, false);
        }
    }
    let r = f64::from(rate);
    // Long enough that a low note's own cycles aren't read as its level.
    let cycles = if range == HitRange::Note { 2.0 / (low * high).sqrt() } else { 0.0 };
    let (window, step) = ((cycles.max(0.010) * r) as usize, ((STEP_S * r) as usize).max(1));
    // What's heard just before the hit belongs to the one before.
    let levels: Vec<f64> = {
        let mut sums = Vec::with_capacity(x.len() + 1);
        sums.push(0.0);
        for s in &x {
            sums.push(sums.last().copied().unwrap_or(0.0) + s * s);
        }
        (tail.hit.saturating_sub(5 * step)..=x.len().checked_sub(window)?)
            .step_by(step)
            .map(|i| db((sums[i + window] - sums[i]) / window as f64))
            .collect()
    };
    let early = levels.len().min((PEAK_WITHIN_S / STEP_S) as usize);
    let (at, peak_db) = levels[..early]
        .iter()
        .copied()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)))
        .filter(|(_, level)| *level > SILENCE)?;
    let ms = step as f64 * 1000.0 / r;
    let after = &levels[at..];
    let fallen = after.iter().position(|level| *level <= peak_db - 20.0);
    let (lowest, least) = after
        .iter()
        .copied()
        .enumerate()
        .fold((0, peak_db), |low, here| if here.1 < low.1 { here } else { low });
    let falls_db = peak_db - least;
    Some(One {
        peak_db,
        fade_ms: fallen.map(|n| n as f64 * ms),
        falls_db,
        db_per_second: (falls_db >= 6.0).then(|| -slope(&after[..=fallen.unwrap_or(lowest)]) / (ms / 1000.0)),
    })
}

/// The line through `levels`, a step.
fn slope(levels: &[f64]) -> f64 {
    let n = levels.len() as f64;
    let (mid, mean) = ((n - 1.0) / 2.0, levels.iter().sum::<f64>() / n);
    let (mut over, mut under) = (0.0, 0.0);
    for (i, level) in levels.iter().enumerate() {
        let x = i as f64 - mid;
        over += x * (level - mean);
        under += x * x;
    }
    if under > 0.0 { over / under } else { 0.0 }
}

/// The middle of `values`, those that have none counted as the longest.
fn middle(values: impl Iterator<Item = Option<f64>>) -> Option<f64> {
    let mut values: Vec<f64> = values.map(|v| v.unwrap_or(f64::INFINITY)).collect();
    values.sort_by(f64::total_cmp);
    let half = values.len() / 2;
    let middle = match values.len() {
        0 => return None,
        n if n.is_multiple_of(2) => (values[half - 1] + values[half]) / 2.0,
        _ => values[half],
    };
    middle.is_finite().then_some(middle)
}

/// How each of `ranges` fades over `tails`.
#[must_use]
pub fn fades<'a>(tails: impl Iterator<Item = &'a Tail> + Clone, rate: u32, ranges: &[(HitRange, f64, f64)]) -> Vec<Fade> {
    ranges
        .iter()
        .filter_map(|range| {
            let hits: Vec<One> = tails.clone().filter_map(|tail| one(tail, rate, *range)).collect();
            Some(Fade {
                range: range.0,
                from_hz: range.1,
                to_hz: range.2,
                peak_db: middle(hits.iter().map(|hit| Some(hit.peak_db)))?,
                fade_20db_ms: middle(hits.iter().map(|hit| hit.fade_ms)),
                falls_db: middle(hits.iter().map(|hit| Some(hit.falls_db)))?,
                db_per_second: middle(hits.iter().map(|hit| hit.db_per_second)),
            })
        })
        .collect()
}

/// What changed from `before` to `after`, with `level` (dB) taken out.
#[must_use]
pub fn changed(before: &[Fade], after: &[Fade], level: f64) -> Vec<FadeChange> {
    before
        .iter()
        .filter_map(|was| {
            let is = after.iter().find(|is| is.range == was.range)?;
            let less = |a: Option<f64>, b: Option<f64>| Some(a? - b?);
            Some(FadeChange {
                range: was.range,
                level_db: is.peak_db - was.peak_db - level,
                fade_20db_ms: less(is.fade_20db_ms, was.fade_20db_ms),
                db_per_second: less(is.db_per_second, was.db_per_second),
            })
        })
        .collect()
}

/// The soft hits and the loud ones, by each hit's own peak (dB): split
/// where the two groups are each most alike. None when they're all about as
/// loud, or too few to say.
#[must_use]
pub fn soft_and_loud(peaks: &[f64]) -> Option<(Vec<usize>, Vec<usize>)> {
    let mut order: Vec<usize> = (0..peaks.len()).filter(|n| peaks[*n] > SILENCE).collect();
    order.sort_by(|a, b| peaks[*a].total_cmp(&peaks[*b]));
    let mean = |of: &[usize]| of.iter().map(|n| peaks[*n]).sum::<f64>() / of.len() as f64;
    let apart = |of: &[usize]| {
        let mean = mean(of);
        of.iter().map(|n| (peaks[*n] - mean).powi(2)).sum::<f64>()
    };
    let at = (2..order.len().saturating_sub(1)).min_by(|a, b| {
        let both = |at: usize| apart(&order[..at]) + apart(&order[at..]);
        both(*a).total_cmp(&both(*b))
    })?;
    let (soft, loud) = order.split_at(at);
    (mean(loud) - mean(soft) >= GROUPS_APART_DB).then(|| {
        let in_time = |of: &[usize]| {
            let mut of = of.to_vec();
            of.sort_unstable();
            of
        };
        (in_time(soft), in_time(loud))
    })
}
