//! Strip silence.

use crate::Settings;
use crate::frames::{FLOOR_DB, hop, levels};

/// How far under the opening level a sound ends, dB.
const HOLD_DB: f64 = 6.0;
/// What hiss alone moves by, dB.
const STEADY_DB: f64 = 10.0;

/// A part's own levels, dB.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Range {
    /// What it is at when somebody does.
    pub(crate) loud: f64,
    /// Where sound starts.
    pub(crate) open: f64,
}

impl Range {
    /// `None` when the part is digital silence throughout.
    pub(crate) fn of(levels: &[f64], threshold: Option<f64>) -> Option<Self> {
        let (loud, quiet) = loud_and_quiet(levels)?;
        let floor = quiet.min(loud - 25.0);
        let open = threshold
            .filter(|t| t.is_finite())
            .unwrap_or_else(|| (floor + 12.0).clamp(loud - 48.0, loud - 14.0).max(-90.0));
        Some(Self { loud, open })
    }
}

/// What a part is at when somebody plays, and what it falls to when nobody
/// does, dB. `None` when it is digital silence throughout.
fn loud_and_quiet(levels: &[f64]) -> Option<(f64, f64)> {
    let mut sorted: Vec<f64> = levels.iter().copied().filter(|l| *l > FLOOR_DB + 5.0).collect();
    if sorted.is_empty() {
        return None;
    }
    sorted.sort_unstable_by(f64::total_cmp);
    let at = |list: &[f64], part: f64| list[((list.len() - 1) as f64 * part) as usize];
    // Loud is measured among what is within 40 dB of the top, so a take
    // that is mostly silence has the same loud as one that isn't.
    let top = at(&sorted, 0.998);
    let playing = &sorted[sorted.partition_point(|l| *l < top - 40.0)..];
    Some((at(playing, 0.7), at(&sorted, 0.05)))
}

/// Which of several parts of one performance, each with its rate, somebody
/// plays on. A microphone nobody hit is its own hiss alone: far under the
/// loudest of them, or well under it and never any louder than it ever is.
#[must_use]
pub fn played(parts: &[(&[f32], f64)]) -> Vec<bool> {
    let measured = parts
        .iter()
        .map(|(samples, rate)| {
            let levels = envelope(samples, *rate);
            playing_levels(&levels)
        })
        .collect::<Vec<_>>();
    played_from(&measured)
}

/// The 5 ms RMS envelope shared by all silence thresholds.
#[must_use]
pub fn envelope(samples: &[f32], rate: f64) -> Vec<f64> {
    if crate::readable(samples, rate) {
        levels(samples, rate)
    } else {
        Vec::new()
    }
}

/// Loud, quiet and highest levels, to compare microphones after analysis.
#[must_use]
pub fn playing_levels(levels: &[f64]) -> Option<(f64, f64, f64)> {
    let (loud, quiet) = loud_and_quiet(levels)?;
    Some((loud, quiet, levels.iter().copied().fold(FLOOR_DB, f64::max)))
}

/// Choose the played parts using only the measurements of each.
#[must_use]
pub fn played_from(measured: &[Option<(f64, f64, f64)>]) -> Vec<bool> {
    let most = |of: fn(&(f64, f64, f64)) -> f64| measured.iter().flatten().map(of).fold(f64::NEG_INFINITY, f64::max);
    let (loudest, highest) = (most(|part| part.0), most(|part| part.2));
    // One stroke in a whole song is no part of how loud it is: its own
    // loudest moment says it was hit.
    let heard = |(loud, quiet, high): (f64, f64, f64)| loudest - loud < 20.0 || (highest - high < 40.0 && high - quiet > STEADY_DB);
    measured.iter().map(|part| part.is_some_and(heard)).collect()
}

/// The stretches worth keeping, seconds, in order and apart: every sound
/// with its quiet start and ending, `before` and `after` around it.
#[must_use]
pub fn sounding(samples: &[f32], rate: f64, settings: &Settings) -> Vec<(f64, f64)> {
    sounding_from(&envelope(samples, rate), rate, samples.len(), settings)
}

/// Apply the threshold and timing choices to an existing 5 ms envelope.
#[must_use]
pub fn sounding_from(levels: &[f64], rate: f64, samples: usize, settings: &Settings) -> Vec<(f64, f64)> {
    if levels.is_empty() {
        return Vec::new();
    }
    let Some(range) = Range::of(levels, settings.threshold_db) else {
        return Vec::new();
    };
    let frame = hop(rate) as f64 / rate;
    let long = samples as f64 / rate;

    // Runs over the closing level that reach the opening one; near ones
    // joined, with how much of each is sound.
    let mut kept: Vec<(f64, f64, f64)> = Vec::new();
    for (from, to) in runs(levels, |l| *l >= range.open - HOLD_DB) {
        if !levels[from..to].iter().any(|l| *l >= range.open) {
            continue;
        }
        let (start, end) = (from as f64 * frame, (to as f64 * frame).min(long));
        match kept.last_mut() {
            Some(last) if start - last.1 < settings.least_silence => {
                last.1 = end;
                last.2 += end - start;
            }
            _ => kept.push((start, end, end - start)),
        }
    }

    let mut out: Vec<(f64, f64)> = Vec::with_capacity(kept.len());
    for (start, end, sound) in kept {
        if sound < settings.least_sound {
            continue;
        }
        let (start, end) = (
            (start - settings.before.max(0.0)).max(0.0),
            (end + settings.after.max(0.0)).min(long),
        );
        match out.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => out.push((start, end)),
        }
    }
    out
}

/// The stretches `[from, to)` of `list` where `is` holds.
pub(crate) fn runs<T>(list: &[T], is: impl Fn(&T) -> bool) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut from = None;
    for (i, item) in list.iter().enumerate() {
        match (is(item), from) {
            (true, None) => from = Some(i),
            (false, Some(start)) => {
                out.push((start, i));
                from = None;
            }
            _ => {}
        }
    }
    if let Some(start) = from {
        out.push((start, list.len()));
    }
    out
}
