//! A struck sound's hits, heard at its sum and at each mic feeding it
//! (`listen_hits`), and how each mic should be moved and turned over so the
//! sum is fullest (`align_mics`). Nothing here names a drum: a "piece" is
//! a sum track and its mics, its hits are times.
//!
//! Each mic (and the sum) is rendered once over every hit, the hits cut out
//! a window each (`pre` before, `post` after) and averaged; the figures are
//! read from those averages. An alignment tries each delay within
//! `max_ms`, turned over or not, on the averages, and scores what the sum
//! gains: its level, its lows (under 150 Hz) and its attack (its first
//! 10 ms), in dB. All-pass sections aren't searched yet: every candidate
//! has none.

use render::{AlignMics, AveragedHit, Bands, Fix, Gains, ListenHits, Spectrum, choose_fix};

/// Mono windows, one per hit, `pre` samples before each.
pub struct Windows {
    pub rate: u32,
    pub pre: usize,
    pub hits: Vec<Vec<f64>>,
}

impl Windows {
    /// Only the hits at `kept`.
    #[must_use]
    pub fn only(&self, kept: &[usize]) -> Windows {
        Windows {
            rate: self.rate,
            pre: self.pre,
            hits: kept.iter().filter_map(|n| self.hits.get(*n).cloned()).collect(),
        }
    }

    /// The hits averaged, sample by sample.
    #[must_use]
    pub fn average(&self) -> Vec<f64> {
        let n = self.hits.iter().map(Vec::len).min().unwrap_or(0);
        (0..n)
            .map(|i| self.hits.iter().map(|h| h[i]).sum::<f64>() / self.hits.len().max(1) as f64)
            .collect()
    }
}

/// Windows of `stereo` (interleaved, starting at `from` seconds) around each
/// of `hits` (seconds), mixed to mono.
#[must_use]
pub fn windows(stereo: &[f32], rate: u32, from: f64, hits: &[f64], pre_s: f64, post_s: f64) -> Windows {
    let r = f64::from(rate);
    let (pre, post) = ((pre_s * r) as usize, (post_s * r) as usize);
    let frame = |i: usize| -> f64 {
        stereo
            .get(2 * i..2 * i + 2)
            .map_or(0.0, |f| (f64::from(f[0]) + f64::from(f[1])) / 2.0)
    };
    Windows {
        rate,
        pre,
        hits: hits
            .iter()
            .map(|at| {
                let start = ((at - from) * r).round() as i64 - pre as i64;
                (0..pre + post)
                    .map(|k| usize::try_from(start + k as i64).map_or(0.0, frame))
                    .collect()
            })
            .collect(),
    }
}

fn db(power: f64) -> f64 {
    if power > 0.0 { 10.0 * power.log10() } else { render::SILENCE }
}

fn power(x: &[f64]) -> f64 {
    if x.is_empty() {
        0.0
    } else {
        x.iter().map(|s| s * s).sum::<f64>() / x.len() as f64
    }
}

fn peak(x: &[f64]) -> f64 {
    x.iter().fold(0.0, |m: f64, s| m.max(s.abs()))
}

/// A band-pass's power (RBJ, 0 dB at its centre).
fn band(x: &[f64], rate: u32, centre: f64, q: f64) -> f64 {
    if centre >= f64::from(rate) * 0.45 || x.is_empty() {
        return 0.0;
    }
    let w = std::f64::consts::TAU * centre / f64::from(rate);
    let alpha = w.sin() / (2.0 * q);
    let a0 = 1.0 + alpha;
    let (b0, b2, a1, a2) = (alpha / a0, -alpha / a0, -2.0 * w.cos() / a0, (1.0 - alpha) / a0);
    let (mut x1, mut x2, mut y1, mut y2, mut sum) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for &s in x {
        let y = b0 * s + b2 * x2 - a1 * y1 - a2 * y2;
        (x2, x1, y2, y1) = (x1, s, y1, y);
        sum += y * y;
    }
    sum / x.len() as f64
}

/// Where a stretch's weight sits, and its octave bands.
fn spectrum(x: &[f64], rate: u32) -> Spectrum {
    let centres = Bands::Octave.centres();
    let powers: Vec<f64> = centres.iter().map(|c| band(x, rate, *c, std::f64::consts::SQRT_2)).collect();
    let total: f64 = powers.iter().sum();
    Spectrum {
        centroid_hz: if total > 0.0 {
            centres.iter().zip(&powers).map(|(c, p)| c * p).sum::<f64>() / total
        } else {
            0.0
        },
        bands_db: powers.into_iter().map(db).collect(),
    }
}

fn spread(values: &[f64]) -> f64 {
    let n = values.len().max(1) as f64;
    let mean = values.iter().sum::<f64>() / n;
    (values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / n).sqrt()
}

/// What an averaged hit measures (from its attack: `pre` samples in).
#[must_use]
pub fn averaged(windows: &Windows) -> AveragedHit {
    let avg = windows.average();
    let ms = |samples: usize| samples as f64 * 1000.0 / f64::from(windows.rate);
    let top = peak(&avg);
    let first_over = |level: f64| avg.iter().position(|s| s.abs() >= level);
    let attack_ms = match (first_over(top * 0.1), first_over(top * 0.9)) {
        (Some(a), Some(b)) if b >= a => ms(b - a),
        _ => 0.0,
    };
    let at_peak = first_over(top).unwrap_or(0);
    let hop = (windows.rate as usize / 1000 * 5).max(1);
    let decay_20db_ms = (at_peak..avg.len())
        .step_by(hop)
        .find(|i| peak(&avg[*i..(*i + hop).min(avg.len())]) < top * 0.1)
        .map(|i| ms(i - at_peak));
    let head_end = (windows.pre + windows.rate as usize / 20).min(avg.len());
    let each_peak: Vec<f64> = windows.hits.iter().map(|h| db(peak(h).powi(2))).collect();
    let each_rms: Vec<f64> = windows.hits.iter().map(|h| db(power(h))).collect();
    let each_centroid: Vec<f64> = windows.hits.iter().map(|h| spectrum(h, windows.rate).centroid_hz).collect();
    AveragedHit {
        peak_db: db(top * top),
        rms_db: db(power(&avg)),
        attack_ms,
        decay_20db_ms,
        head: spectrum(&avg[windows.pre.min(avg.len())..head_end], windows.rate),
        tail: spectrum(&avg[head_end..], windows.rate),
        spread: (spread(&each_peak), spread(&each_rms), spread(&each_centroid)),
    }
}

/// `x` moved `delay` samples later (earlier when negative), turned over if asked.
fn moved(x: &[f64], delay: i32, invert: bool) -> Vec<f64> {
    let sign = if invert { -1.0 } else { 1.0 };
    (0..x.len())
        .map(|i| {
            usize::try_from(i as i64 - i64::from(delay))
                .ok()
                .and_then(|j| x.get(j))
                .map_or(0.0, |s| s * sign)
        })
        .collect()
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn correlation(a: &[f64], b: &[f64]) -> f64 {
    let d = (dot(a, a) * dot(b, b)).sqrt();
    if d > 0.0 { dot(a, b) / d } else { 0.0 }
}

/// `mic` against `reference` on the attack: the lag (−2 to 30 ms) that
/// lines them up best, whether at the search's edge, turned over, and how
/// alike at that lag.
#[must_use]
pub fn offset(mic: &[f64], reference: &[f64], rate: u32, pre: usize) -> (i32, bool, bool, f64) {
    let r = f64::from(rate);
    let (low, high) = (-(0.002 * r) as i32, (0.030 * r) as i32);
    let attack = |x: &[f64], lag: i32| -> Vec<f64> {
        (pre..(pre + (0.020 * r) as usize).min(x.len()))
            .map(|i| {
                usize::try_from(i as i64 + i64::from(lag))
                    .ok()
                    .and_then(|j| x.get(j))
                    .copied()
                    .unwrap_or(0.0)
            })
            .collect()
    };
    let reference = attack(reference, 0);
    let all: Vec<(i32, f64)> = (low..=high).map(|lag| (lag, correlation(&attack(mic, lag), &reference))).collect();
    let best = all.iter().map(|(_, c)| c.abs()).fold(0.0, f64::max);
    // Within a hair of the best, the smaller move: a ringing tone lines up
    // a whole cycle away almost as well.
    let peak_at = |k: usize| {
        let here = all[k].1.abs();
        k.checked_sub(1).is_none_or(|j| all[j].1.abs() <= here) && all.get(k + 1).is_none_or(|n| n.1.abs() <= here)
    };
    let (lag, c) = (0..all.len())
        .filter(|k| peak_at(*k))
        .map(|k| all[k])
        .filter(|(_, c)| c.abs() >= best - 0.01)
        .min_by_key(|(lag, _)| lag.unsigned_abs())
        .unwrap_or((0, 0.0));
    (lag, lag != low && lag != high, c < 0.0, c)
}

/// Lows: under 150 Hz (a one-pole low-pass, twice).
fn lows(x: &[f64], rate: u32) -> Vec<f64> {
    let k = 1.0 - (-std::f64::consts::TAU * 150.0 / f64::from(rate)).exp();
    let (mut a, mut b) = (0.0, 0.0);
    x.iter()
        .map(|s| {
            a += k * (s - a);
            b += k * (a - b);
            b
        })
        .collect()
}

/// What a sum gains, against another, dB: level, lows, attack, added.
fn gains(sum: &[f64], against: &[f64], rate: u32, pre: usize) -> Gains {
    let attack = |x: &[f64]| power(&x[pre.min(x.len())..(pre + rate as usize / 100).min(x.len())]);
    let level = db(power(sum)) - db(power(against));
    let low = db(power(&lows(sum, rate))) - db(power(&lows(against, rate)));
    let attack = db(attack(sum)) - db(attack(against));
    Gains {
        level,
        low,
        attack,
        score: level + low + attack,
    }
}

fn added(mics: &[Vec<f64>]) -> Vec<f64> {
    let n = mics.iter().map(Vec::len).min().unwrap_or(0);
    (0..n).map(|i| mics.iter().map(|m| m[i]).sum()).collect()
}

/// Each mic's figures against the reference and in the sum: `(offset
/// samples, clear, inverted, correlation, against the rest, without dB,
/// share)`, in the order of `mics`.
#[must_use]
pub fn mic_figures(mics: &[Vec<f64>], reference: usize, rate: u32, pre: usize) -> Vec<(i32, bool, bool, f64, f64, f64, f64)> {
    let sum = added(mics);
    let total = power(&sum);
    (0..mics.len())
        .map(|k| {
            let (lag, clear, inverted, c) = offset(&mics[k], &mics[reference], rate, pre);
            let rest: Vec<f64> = sum.iter().zip(&mics[k]).map(|(s, m)| s - m).collect();
            (
                lag,
                clear,
                inverted,
                c,
                correlation(&mics[k], &rest),
                db(total) - db(power(&rest)),
                if total > 0.0 {
                    dot(&mics[k], &sum) / (total * sum.len() as f64)
                } else {
                    0.0
                },
            )
        })
        .collect()
}

/// One mic's alignment: its place in the order, its fix, the fixes tried, the one chosen.
type Aligned = (usize, Fix, Vec<Fix>, Option<Fix>);

/// The fixes for each mic but the reference (in `order`), each taken in
/// turn against the sum with the fixes before it: `(now, candidates,
/// chosen)`; and the sum's gains with every chosen fix.
#[must_use]
pub fn align(mics: &[Vec<f64>], order: &[usize], rate: u32, pre: usize, request: &AlignMics) -> (Vec<Aligned>, Gains) {
    let reach = (request.max_ms / 1000.0 * f64::from(rate)) as i32;
    let original = added(mics);
    let mut current: Vec<Vec<f64>> = mics.to_vec();
    let mut out = Vec::new();
    for &k in order {
        let others: Vec<f64> = added(&current).iter().zip(&current[k]).map(|(s, m)| s - m).collect();
        let sum_with = |fixed: &[f64]| -> Vec<f64> { others.iter().zip(fixed).map(|(o, f)| o + f).collect() };
        let now_sum = sum_with(&current[k]);
        let now = Fix {
            delay_samples: 0,
            invert: false,
            allpass: Vec::new(),
            gains: Gains::default(),
        };
        let turns: &[bool] = if request.invert { &[false, true] } else { &[false] };
        let mut candidates: Vec<Fix> = (-reach..=reach)
            .flat_map(|delay| turns.iter().map(move |invert| (delay, *invert)))
            .filter(|(delay, invert)| *delay != 0 || *invert)
            .map(|(delay, invert)| Fix {
                delay_samples: delay,
                invert,
                allpass: Vec::new(),
                gains: gains(&sum_with(&moved(&current[k], delay, invert)), &now_sum, rate, pre),
            })
            .collect();
        candidates.sort_by(|a, b| b.gains.score.total_cmp(&a.gains.score));
        candidates.truncate(8);
        let chosen = choose_fix(&candidates).cloned();
        if let Some(fix) = &chosen {
            current[k] = moved(&current[k], fix.delay_samples, fix.invert);
        }
        out.push((k, now, candidates, chosen));
    }
    (out, gains(&added(&current), &original, rate, pre))
}

/// How long after a hit its averaged stretch runs, s: the usual gap to the
/// next hit, at most as asked and 400 ms.
#[must_use]
pub fn post_s(hits: &[f64], window_ms: Option<f64>) -> f64 {
    let most = window_ms.unwrap_or(f64::INFINITY).min(render::MAX_AVERAGED_MS) / 1000.0;
    let mut gaps: Vec<f64> = hits.windows(2).map(|w| (w[1] - w[0]).abs()).filter(|g| *g > 0.0).collect();
    gaps.sort_by(f64::total_cmp);
    gaps.get(gaps.len() / 2).copied().unwrap_or(most).min(most)
}

/// The request's window before each hit, s.
#[must_use]
pub fn pre_s(request: &ListenHits) -> f64 {
    request.window_pre_ms / 1000.0
}
