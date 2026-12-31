//! Which beat is bar 1's downbeat, and what meter the song is in.
//!
//! Without a score bar 1 is a guess, and it has been a beat late: so the
//! answer here is a list of candidates with what speaks for each (the
//! backbeat's phase, the kick and bass on the downbeat, the bars where
//! the arrangement changes, the crashes, where the music starts) and what
//! is heard there, for the owner to confirm by ear.

use std::collections::BTreeSet;

use crate::features::{Features, Stem};
use crate::meter::{Layout, Meter};
use crate::phase::{self, Phase};

/// A beat that may be bar 1's downbeat.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Candidate {
    /// The beat's index.
    pub beat: usize,
    pub time: f64,
    /// 0 to 1, a little over after a count; the list is sorted by it.
    pub score: f64,
    /// What the score is made of, each 0 to 1.
    pub backbeat: f64,
    pub low: f64,
    pub changes: f64,
    pub crashes: f64,
    pub start: f64,
    /// The stems sounding in the bar that starts there.
    pub heard: Vec<String>,
    /// The beats with music before it (a pickup, or bars before bar 1).
    pub beats_before: usize,
    /// How many of those are only counted: one voice alone, a hit on each,
    /// before the band comes in here (sticks, a clap, "three, four").
    #[serde(default)]
    pub counted: usize,
}

/// The beats just before beat `at` that only count it in: on each, one
/// stem alone (the same), as short as a count is; and two or more come in
/// at `at`. Eight at most, two bars of four.
fn counted_in(features: &Features, beats: &[f64], at: usize) -> usize {
    let stems: Vec<&Stem> = features
        .stems
        .values()
        .filter(|s| s.name != "Mix" && s.name != "Drums" && s.audible())
        .collect();
    let end = |i: usize| beats.get(i + 1).copied().unwrap_or_else(|| beats[i] + 0.5);
    // What sounds on beat `i`: within 30 dB of the stem's own level.
    let sounding = |i: usize| {
        stems
            .iter()
            .enumerate()
            // Short of the next beat, whose hits begin a hair before it.
            .filter(|(_, s)| 20.0 * (s.rms_between(beats[i], end(i) - 0.05) + 1e-9).log10() > s.rms_db - 30.0)
            .map(|(n, _)| n)
            .collect::<Vec<usize>>()
    };
    if at == 0 || sounding(at).len() < 2 {
        return 0;
    }
    let mut who = None;
    let mut counted = 0;
    for i in (at.saturating_sub(8)..at).rev() {
        let alone = sounding(i);
        let &[one] = alone.as_slice() else { break };
        // On the beat, and gone by the end of it: a count, not a player
        // who starts alone.
        let (from, to) = (beats[i], end(i));
        let half = (from + to) / 2.0;
        let first = stems[one].rms_between(from - 0.05, half);
        let rest = stems[one].rms_between(half, to - 0.05);
        if who.is_some_and(|who| who != one) || first < 4.0 * rest {
            break;
        }
        who = Some(one);
        counted += 1;
    }
    counted
}

/// One number per beat for `stem`: its peak on the beat.
fn on_beat(stem: Option<&Stem>, beats: &[f64]) -> Vec<f64> {
    stem.filter(|s| s.audible()).map_or_else(
        || vec![0.0; beats.len()],
        |s| phase::beat_peaks(s, beats).into_iter().map(f64::from).collect(),
    )
}

/// `values` as z-scores (zeros when they do not vary).
fn standard(values: &[f64]) -> Vec<f64> {
    let n = values.len().max(1) as f64;
    let mean = values.iter().sum::<f64>() / n;
    let sd = (values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / n).sqrt();
    if sd < 1e-12 {
        return vec![0.0; values.len()];
    }
    values.iter().map(|v| (v - mean) / sd).collect()
}

/// `values` stretched to 0..1 (all 0.5 when they are equal).
fn spread(values: &[f64]) -> Vec<f64> {
    let lo = values.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if hi - lo < 1e-9 {
        return vec![0.5; values.len()];
    }
    values.iter().map(|v| (v - lo) / (hi - lo)).collect()
}

/// Each stem's level over each beat, dB (floored at −80), and the sum of
/// the linear levels: how much music there is on the beat.
fn levels(features: &Features, beats: &[f64]) -> (Vec<Vec<f64>>, Vec<f64>) {
    let stems: Vec<&Stem> = features
        .stems
        .values()
        .filter(|s| s.name != "Mix" && s.name != "Drums" && s.audible())
        .collect();
    let mut by_stem = Vec::with_capacity(stems.len());
    let mut total = vec![0.0_f64; beats.len()];
    for stem in stems {
        let mut row = Vec::with_capacity(beats.len());
        for (i, t) in beats.iter().enumerate() {
            let next = beats.get(i + 1).copied().unwrap_or(t + 0.5);
            let rms = stem.rms_between(*t, next);
            total[i] += rms;
            row.push((20.0 * (rms + 1e-9).log10()).max(-80.0));
        }
        by_stem.push(row);
    }
    (by_stem, total)
}

/// How much the arrangement changes at each beat: the stems' levels over
/// the two bars after it against the two before.
fn change(by_stem: &[Vec<f64>], beats: usize, pulses: usize) -> Vec<f64> {
    let reach = 2 * pulses.max(1);
    let mean = |row: &[f64], a: usize, b: usize| {
        if b > a {
            row[a..b].iter().sum::<f64>() / (b - a) as f64
        } else {
            -80.0
        }
    };
    (0..beats)
        .map(|i| {
            by_stem
                .iter()
                .map(|row| {
                    let before = mean(row, i.saturating_sub(reach), i);
                    let after = mean(row, i, (i + reach).min(beats));
                    (after - before).abs().min(30.0)
                })
                .sum::<f64>()
        })
        .collect()
}

/// What the band says of bar 1 being on one beat.
#[derive(Clone, Copy)]
struct Cues {
    backbeat: f64,
    low: f64,
    changes: f64,
    crashes: f64,
}

impl Cues {
    /// Those that are only more or less than each other's, made 0 to 1.
    fn spread(mut all: Vec<Self>) -> Vec<Self> {
        for of in [
            (|cues| &mut cues.low) as fn(&mut Self) -> &mut f64,
            |cues| &mut cues.changes,
            |cues| &mut cues.crashes,
        ] {
            let values: Vec<f64> = all.iter_mut().map(|cues| *of(cues)).collect();
            for (cues, value) in all.iter_mut().zip(spread(&values)) {
                *of(cues) = value;
            }
        }
        all
    }
}

/// The candidates for bar 1's downbeat among `beats`, best first: the bars
/// from it as `layout` has them.
#[must_use]
pub fn candidates(features: &Features, beats: &[f64], layout: &Layout) -> Vec<Candidate> {
    let meter = layout.meter;
    let pulses = meter.pulses().max(1);
    if beats.len() < 4 * pulses {
        return Vec::new();
    }
    let back: Vec<f32> = phase::backbeat_stem(features, beats)
        .map(|s| phase::beat_peaks(s, beats))
        .unwrap_or_default();
    let kick = standard(&on_beat(features.stem("Kick"), beats));
    let bass: Vec<f64> = features.stem("Bass").filter(|s| s.envelope.is_some()).map_or_else(
        || vec![0.0; beats.len()],
        |s| {
            beats
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    let next = beats.get(i + 1).copied().unwrap_or(t + 0.5);
                    f64::from(s.onset_between(t - 0.04, t + 0.3 * (next - t)))
                })
                .collect()
        },
    );
    let bass = standard(&bass);
    let crash = standard(&on_beat(features.stem("Cymbals"), beats));
    let (by_stem, total) = levels(features, beats);
    let changes = change(&by_stem, beats.len(), pulses);

    // The beats where the arrangement changes most: one for every four
    // bars or so.
    let mut order: Vec<usize> = (0..beats.len()).collect();
    order.sort_by(|a, b| changes[*b].total_cmp(&changes[*a]));
    let mut top: Vec<usize> = Vec::new();
    for i in order {
        if top.len() >= (beats.len() / (4 * pulses)).max(2) {
            break;
        }
        // One per bar: a change shows on the beats around it too.
        if top.iter().all(|t| t.abs_diff(i) >= pulses) {
            top.push(i);
        }
    }
    // How well each cue says "bar 1 is on beat `from`", its bars after it
    // as `layout` has them.
    let cues = |from: usize, layout: &Layout| {
        let read = if back.is_empty() {
            Vec::new()
        } else {
            phase::phases(&back, layout, from)
        };
        let on = read.iter().filter(|(_, p)| *p == Phase::On).count();
        let said = read.iter().filter(|(_, p)| matches!(p, Phase::On | Phase::Turned(_))).count();
        let backbeat = if said == 0 { 0.5 } else { on as f64 / said as f64 };
        let firsts: BTreeSet<usize> = layout.bars(beats.len() - from).iter().map(|bar| from + bar.start).collect();
        let mean = |values: &[f64]| firsts.iter().map(|i| values[*i]).sum::<f64>() / firsts.len().max(1) as f64;
        Cues {
            backbeat,
            low: mean(&kick) + mean(&bass),
            changes: top.iter().filter(|i| firsts.contains(i)).count() as f64 / top.len().max(1) as f64,
            crashes: mean(&crash),
        }
    };
    // One meter throughout: each offset in the bar is one way to count.
    let plain = Layout::new(meter, Vec::new());
    let by_offset = Cues::spread((0..pulses).map(|offset| cues(offset, &plain)).collect());

    // Where the music starts: the first beat with a tenth of the song's
    // usual level that holds for a bar.
    let mut sorted = total.clone();
    sorted.sort_by(f64::total_cmp);
    let usual = sorted[sorted.len() / 2];
    let loud = |i: usize| total[i] > 0.1 * usual;
    let start = (0..beats.len())
        .find(|i| (*i..(*i + pulses).min(beats.len())).all(loud))
        .unwrap_or(0);

    let mut out = Vec::new();
    let (mut said, mut placings) = (Vec::new(), Vec::new());
    for offset in 0..pulses {
        // The downbeats at this offset around the start: the one before
        // it, the first at or after it, and the next (a pickup).
        let first = start + (offset + pulses - start % pulses) % pulses;
        // One two bars on only where a long count puts it.
        let around = [
            first.checked_sub(pulses),
            Some(first),
            Some(first + pulses),
            Some(first + 2 * pulses),
        ];
        for (k, beat) in around.into_iter().enumerate() {
            let Some(beat) = beat.filter(|b| b + pulses <= beats.len()) else {
                continue;
            };
            // The first downbeat with music is the likeliest; one with
            // less than a bar of music before it is a pickup's. A count
            // before it is the surest: it says where the band comes in.
            let before = (0..beat).filter(|i| loud(*i)).count();
            let counted = counted_in(features, beats, beat);
            if k == 3 && counted < 2 {
                continue;
            }
            let placed: f64 = match k {
                _ if counted >= 2 && counted + 1 >= before => 1.4,
                1 if before == 0 => 1.0,
                1 => 0.85,
                2 if before < 2 * pulses => 0.6,
                0 => 0.35,
                _ => 0.3,
            };
            let end = beats.get(beat + pulses).copied().unwrap_or(beats[beat] + 2.0);
            let heard: Vec<String> = features
                .stems
                .values()
                .filter(|s| s.name != "Mix" && s.name != "Drums")
                .filter(|s| 20.0 * (s.rms_between(beats[beat], end) + 1e-9).log10() > -50.0)
                .map(|s| s.name.clone())
                .collect();
            placings.push(placed);
            out.push(Candidate {
                beat,
                time: beats[beat],
                score: 0.0,
                backbeat: 0.0,
                low: 0.0,
                changes: 0.0,
                crashes: 0.0,
                start: placed.min(1.0),
                heard,
                beats_before: before,
                counted,
            });
            said.push(by_offset[offset]);
        }
    }
    // Its meter changes: the bars after each place are its own.
    if !layout.changes.is_empty() {
        said = Cues::spread(out.iter().map(|place| cues(place.beat, layout)).collect());
    }
    for ((place, cues), placed) in out.iter_mut().zip(said).zip(placings) {
        place.score = 0.35 * cues.backbeat + 0.15 * cues.low + 0.2 * cues.changes + 0.05 * cues.crashes + 0.25 * placed;
        (place.backbeat, place.low, place.changes, place.crashes) = (cues.backbeat, cues.low, cues.changes, cues.crashes);
    }
    out.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.beat.cmp(&b.beat)));
    out
}

/// What the beats say the meter is.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MeterGuess {
    pub meter: Meter,
    /// How strongly the accents repeat every 2, 3 and 4 beats (−1 to 1).
    pub every_two: f64,
    pub every_three: f64,
    pub every_four: f64,
}

/// The correlation of `values` with themselves `lag` beats on.
fn repeats(values: &[f64], lag: usize) -> f64 {
    if values.len() <= lag + 1 {
        return 0.0;
    }
    let z = standard(values);
    let n = z.len() - lag;
    (0..n).map(|i| z[i] * z[i + lag]).sum::<f64>() / n as f64
}

/// Whether the accents of `beats` repeat in threes or in fours: the kick,
/// the backbeat and the bass, each asked how well it repeats every 2, 3
/// and 4 beats. Three is said only when it clearly beats both.
#[must_use]
pub fn guess_meter(features: &Features, beats: &[f64]) -> MeterGuess {
    let mut cues: Vec<Vec<f64>> = Vec::new();
    for name in ["Kick", "Bass"] {
        let values = on_beat(features.stem(name), beats);
        if values.iter().any(|v| *v > 0.0) {
            cues.push(values);
        }
    }
    if let Some(stem) = phase::backbeat_stem(features, beats) {
        cues.push(on_beat(Some(stem), beats));
    }
    let mean = |lag: usize| {
        if cues.is_empty() {
            0.0
        } else {
            cues.iter().map(|c| repeats(c, lag)).sum::<f64>() / cues.len() as f64
        }
    };
    let (two, three, four) = (mean(2), mean(3), mean(4));
    let meter = if three > two.max(four) + 0.1 {
        Meter::new(3, 4)
    } else {
        Meter::COMMON
    };
    MeterGuess {
        meter,
        every_two: two,
        every_three: three,
        every_four: four,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accents_in_threes_repeat_in_threes() {
        let waltz: Vec<f64> = (0..90).map(|i| if i % 3 == 0 { 1.0 } else { 0.1 }).collect();
        assert!(repeats(&waltz, 3) > 0.9);
        assert!(repeats(&waltz, 4) < 0.0);
        let four: Vec<f64> = (0..96).map(|i| if i % 4 == 0 { 1.0 } else { 0.1 }).collect();
        assert!(repeats(&four, 4) > 0.9);
        assert!(repeats(&four, 3) < 0.0);
    }

    #[test]
    fn a_range_spreads_to_unit() {
        assert_eq!(spread(&[2.0, 4.0, 3.0]), vec![0.0, 1.0, 0.5]);
        assert_eq!(spread(&[1.0, 1.0]), vec![0.5, 0.5]);
    }
}
