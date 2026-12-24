//! A bass or a guitar against the drums.

use super::settle::{Group, Target, groups, settle};
use super::{Move, Note, Settings};

/// How far a note's shift may be from its neighbours' before the match is
/// doubted, as a part of the window.
const ODD: f64 = 0.6;
/// How sure a note on the grid can be: a line is no drummer.
const GRID: f64 = 0.8;

/// Where each of `notes` goes to sit with the drum `hits`: one move for each
/// note, in order of time.
///
/// A note with a hit within the window follows it, and no two take the same
/// one. One without follows the nearest free `grid` line, or keeps its place
/// between its neighbours. A hit on another grid line than the note's own is
/// not the note's, unless the note is nearer to it than to its line. A flam
/// or a grace note moves with its note.
#[must_use]
pub fn against_hits(notes: &[Note], hits: &[Note], grid: Option<&[f64]>, settings: &Settings) -> Vec<Move> {
    let played = groups(notes, settings.least_note);
    let drums = groups(hits, settings.least_note);
    let mut lines: Vec<f64> = grid.unwrap_or_default().iter().copied().filter(|l| l.is_finite()).collect();
    lines.sort_by(f64::total_cmp);

    let belongs = |note: f64, hit: f64| match (nearest(&lines, note), nearest(&lines, hit)) {
        (Some(own), Some(its)) if own != its => (note - hit).abs() <= (note - own).abs(),
        _ => true,
    };
    let onsets: Vec<f64> = drums.iter().map(|d| d.main).collect();
    let taken = pair(&played, &onsets, settings.window, belongs);
    let mut targets: Vec<Option<Target>> = taken
        .iter()
        .enumerate()
        .map(|(i, t)| {
            t.map(|j| Target {
                at: onsets[j],
                sure: sureness(&played, &drums, &taken, i, j, settings.window),
            })
        })
        .collect();
    if !lines.is_empty() {
        follow_lines(&played, &lines, &mut targets, settings);
    }
    settle(&played, &targets, settings)
}

/// How near `distance` is, 1 (there) to 0 (at the window's edge or past it).
fn nearness(distance: f64, window: f64) -> f64 {
    (1.0 - (distance / window.max(1e-9)).powi(2)).max(0.0)
}

/// The nearest of `lines`, which are in order.
fn nearest(lines: &[f64], at: f64) -> Option<f64> {
    let after = lines.partition_point(|&l| l < at);
    [after.checked_sub(1), Some(after)]
        .into_iter()
        .flatten()
        .filter_map(|i| lines.get(i).copied())
        .min_by(|a, b| (a - at).abs().total_cmp(&(b - at).abs()))
}

/// For each of `notes`, which of `targets` it takes: in order, one each, as
/// near as they can all be together.
fn pair(notes: &[Group], targets: &[f64], window: f64, allowed: impl Fn(f64, f64) -> bool) -> Vec<Option<usize>> {
    // best[i * wide + j]: the best worth of the first i notes with the first j targets.
    let wide = targets.len() + 1;
    let mut best = vec![0.0_f32; wide * (notes.len() + 1)];
    for (i, note) in notes.iter().enumerate() {
        for (j, &target) in targets.iter().enumerate() {
            let near = nearness(target - note.main, window) as f32;
            let taking = if near > 0.0 && allowed(note.main, target) {
                best[i * wide + j] + near
            } else {
                0.0
            };
            best[(i + 1) * wide + j + 1] = taking.max(best[i * wide + j + 1]).max(best[(i + 1) * wide + j]);
        }
    }
    let mut out = vec![None; notes.len()];
    let (mut i, mut j) = (notes.len(), targets.len());
    while i > 0 && j > 0 {
        let here = best[i * wide + j];
        if here <= best[(i - 1) * wide + j] {
            i -= 1;
        } else if here <= best[i * wide + j - 1] {
            j -= 1;
        } else {
            out[i - 1] = Some(j - 1);
            i -= 1;
            j -= 1;
        }
    }
    out
}

/// How sure it is that note `i` belongs to hit `j`: near, a clear hit, no
/// other as near, and moving about as far as the notes around it.
fn sureness(notes: &[Group], hits: &[Group], taken: &[Option<usize>], i: usize, j: usize, window: f64) -> f64 {
    let shift = hits[j].main - notes[i].main;
    let mut sure = nearness(shift, window).sqrt() * (0.7 + 0.3 * hits[j].strength.clamp(0.0, 1.0));
    let rival = [j.checked_sub(1), Some(j + 1)]
        .into_iter()
        .flatten()
        .filter_map(|k| hits.get(k))
        .any(|h| (h.main - notes[i].main).abs() < 1.5 * shift.abs());
    if rival {
        sure *= 0.7;
    }
    let mut around: Vec<f64> = (i.saturating_sub(3)..(i + 4).min(notes.len()))
        .filter(|&k| k != i)
        .filter_map(|k| taken[k].map(|t| hits[t].main - notes[k].main))
        .collect();
    around.sort_by(f64::total_cmp);
    if around.len() >= 3 && (shift - around[around.len() / 2]).abs() > ODD * window {
        sure *= 0.5;
    }
    sure
}

/// Give each note without a target the nearest grid line that is free: one
/// that keeps the order and is no nearer than a note to a target already taken.
fn follow_lines(notes: &[Group], lines: &[f64], targets: &mut [Option<Target>], settings: &Settings) {
    let mut from = 0;
    while from < notes.len() {
        if targets[from].is_some() {
            from += 1;
            continue;
        }
        let to = (from..notes.len()).find(|&i| targets[i].is_some()).unwrap_or(notes.len());
        let after = from
            .checked_sub(1)
            .and_then(|i| targets[i])
            .map_or(f64::MIN, |t| t.at + settings.least_note);
        let before = targets.get(to).copied().flatten().map_or(f64::MAX, |t| t.at - settings.least_note);
        let first = lines.partition_point(|&l| l < after);
        let last = lines.partition_point(|&l| l <= before).max(first);
        let free = &lines[first..last];
        for (i, line) in pair(&notes[from..to], free, settings.window, |_, _| true).into_iter().enumerate() {
            targets[from + i] = line.map(|j| Target {
                at: free[j],
                sure: GRID * nearness(free[j] - notes[from + i].main, settings.window).sqrt(),
            });
        }
        from = to;
    }
}
