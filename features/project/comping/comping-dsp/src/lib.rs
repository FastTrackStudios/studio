//! The engine-side rules of comping a group (a kit) from its takes, as
//! pure functions: where its phrases are, where a seam goes so it never
//! cuts through a hit, whether a phrase leaves the main take, where a
//! comp's seams are and how far each may move, and whether a seam is
//! worth moving.
//!
//! The judging itself is `quantize-dsp`'s (`comp::rank`, `comp::step`,
//! `seam::best`); what these choose is done with ordinary `comping`
//! actions. Ported from old Studio's `engine-edit` (`comp_song.rs` and
//! `seams.rs` at `6985ad98f`), the rules and their numbers unchanged; the
//! project reads they were tangled with stay with the engine.
#![forbid(unsafe_code)]

use comping::{Area, CompHolds, LaneId};

/// One section of the song: where it is and how many bars it spans.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Section {
    pub start: f64,
    pub end: f64,
    pub bars: u32,
}

/// The phrases of `start..end`: each section it touches cut into equal
/// stretches of about `bars` bars (at least one bar), clipped to the span;
/// slivers of 50 ms or less dropped (the old `comp_song::phrases`).
pub fn phrases(sections: &[Section], (start, end): (f64, f64), bars: f64) -> Vec<(f64, f64)> {
    let bars = bars.max(1.0);
    sections
        .iter()
        .filter(|section| section.end > start && section.start < end)
        .flat_map(|section| {
            let count = f64::from(section.bars.max(1));
            let parts = (count / bars).ceil().max(1.0);
            let step = (section.end - section.start) / parts;
            (0..parts as usize).map(move |k| (section.start + k as f64 * step, section.start + (k as f64 + 1.0) * step))
        })
        .map(|(a, b)| (a.max(start), b.min(end)))
        .filter(|(a, b)| b - a > 0.05)
        .collect()
}

/// How far either side of a seam it looks for the hits it mustn't cut
/// through, seconds: more than any two takes of one beat are apart.
pub const SEAM_REACH: f64 = 0.06;

/// How far before the earliest of those hits a seam goes, seconds: the
/// stick's approach is in the recording just before the transient.
pub const SEAM_LEAD: f64 = 0.010;

/// A seam at `seam` moved to just before the earliest of `attacks`
/// (sorted, every take's) within [`SEAM_REACH`] of it; where none is, left.
/// Cut on the beat between two takes that don't hit it at the same
/// instant, both attacks would play: a flam.
pub fn clear_seam(seam: f64, attacks: &[f64]) -> f64 {
    let first = attacks.partition_point(|at| *at < seam - SEAM_REACH);
    attacks
        .get(first)
        .filter(|at| **at <= seam + SEAM_REACH)
        .map_or(seam, |earliest| earliest - SEAM_LEAD)
}

/// `phrases` (in order) with each seam where two meet moved clear of
/// `attacks` ([`clear_seam`]), never back past the earlier phrase's start.
pub fn clear_of_hits(phrases: &[(f64, f64)], attacks: &[f64]) -> Vec<(f64, f64)> {
    let mut out = phrases.to_vec();
    for k in 1..out.len() {
        let seam = out[k].0;
        if (out[k - 1].1 - seam).abs() > 1e-6 {
            continue;
        }
        let moved = clear_seam(seam, attacks).max(out[k - 1].0 + 1e-3);
        out[k - 1].1 = moved;
        out[k].0 = moved;
    }
    out
}

/// How much better (in score) a take must play a phrase than the main
/// take to be comped there instead.
pub const CLEARLY_BETTER: f64 = 0.25;

/// How alike to the main take a take must be to stand in for it: the same
/// part, played better, not another part.
pub const STANDS_IN: f64 = 0.8;

/// A take as judged for a phrase: the parts of a ranking stay-or-leave
/// reads. Only judged takes (found hits, not empty) are given.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Judged<'a> {
    pub take: &'a str,
    pub score: f64,
    pub similar: f64,
}

/// Of `judged` (best first), the take to comp a phrase from: with a main
/// take there, it stays unless a take alike to it ([`STANDS_IN`]) scores
/// [`CLEARLY_BETTER`]; without, the best. `None` when nothing is judged
/// (the old `stay_or_leave`).
pub fn stay_or_leave<'a>(judged: &[Judged<'a>], main: Option<&str>) -> Option<Judged<'a>> {
    let Some(stay) = main.and_then(|main| judged.iter().find(|take| take.take == main)) else {
        return judged.first().copied();
    };
    let leave = judged
        .iter()
        .filter(|take| take.take != stay.take && take.similar >= STANDS_IN)
        .max_by(|a, b| a.score.total_cmp(&b.score));
    Some(match leave {
        Some(take) if take.score >= stay.score + CLEARLY_BETTER => *take,
        _ => *stay,
    })
}

/// Two areas this close end to start meet at a seam, seconds.
pub const MEETS: f64 = 0.02;

/// The seams of a comp's areas (in time order) within `start..end`: where
/// one area meets the next and their lanes differ.
pub fn seams(areas: &[Area], (start, end): (f64, f64)) -> Vec<(f64, LaneId, LaneId)> {
    areas
        .windows(2)
        .filter(|pair| pair[0].lane != pair[1].lane && pair[1].start - pair[0].end <= MEETS)
        .map(|pair| (pair[1].start, pair[0].lane, pair[1].lane))
        .filter(|(at, _, _)| (start..=end).contains(at))
        .collect()
}

/// How far a seam may move from where it is, seconds: about a beat.
pub const SEARCH: f64 = 0.4;

/// A seam is kept this far from the seams either side of it, seconds.
pub const APART: f64 = 0.05;

/// How near a held stretch's edge a seam is its seam, seconds: a fill
/// comped from a take begins and ends just before the hits at its edges.
pub const FILL_EDGE: f64 = 0.15;

/// Where seam `at` (of `all`, in order) may go: within [`SEARCH`] of it,
/// [`APART`] from its neighbours, and never into a stretch it is the edge
/// of (`held`: the fills, and the kept stretches) further than
/// [`SEARCH`] past that edge (the old `survey` and `allowed_around`).
pub fn allowed(at: f64, all: &[f64], held: &[(f64, f64)]) -> (f64, f64) {
    let i = all.iter().position(|seam| *seam == at);
    let previous = i.and_then(|i| i.checked_sub(1)).map_or(f64::NEG_INFINITY, |p| all[p] + APART);
    let next = i.and_then(|i| all.get(i + 1)).map_or(f64::INFINITY, |n| n - APART);
    let around = ((at - SEARCH).max(previous), (at + SEARCH).min(next));
    held.iter().fold(around, |(lo, hi), &(start, end)| {
        if at <= start + FILL_EDGE && at >= start - SEARCH - FILL_EDGE {
            (lo.max(start - SEARCH), hi.min(at.max(start - SEARCH)))
        } else if at >= end - FILL_EDGE && at <= end + SEARCH + FILL_EDGE {
            (lo.max(at.min(end + SEARCH)), hi.min(end + SEARCH))
        } else {
            (lo, hi)
        }
    })
}

/// `fills` and the kept stretches of `holds`, as the stretches seams keep
/// out of.
pub fn held(fills: &[(f64, f64)], holds: &CompHolds) -> Vec<(f64, f64)> {
    fills
        .iter()
        .copied()
        .chain(holds.kept().iter().map(|kept| (kept.start, kept.end)))
        .collect()
}

/// A seam moved less than this stays where it is, seconds.
pub const STAYS: f64 = 0.001;

/// How much quieter a seam must be somewhere else to move there.
pub const BETTER: f64 = 0.8;

/// Whether a seam at `at`, heard `heard_there`, is enough better at
/// `best_at` (heard `heard_best`) to move: a little quieter isn't worth
/// more of the other take.
pub fn moves(at: f64, heard_there: f64, best_at: f64, heard_best: f64) -> bool {
    (best_at - at).abs() >= STAYS && heard_best < BETTER * heard_there
}

#[cfg(test)]
mod tests;
