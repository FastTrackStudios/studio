//! What two drums ask of one moment, settled. Each drum's strokes are
//! fitted to lines on their own (`fit_lines`), so two drums' neighbours
//! can be sent to one line, or past each other. The group is cut as one:
//! what was played 40 ms apart can't be brought together, nor its order
//! changed. For each such pair, in order:
//!
//! - played at least [`APART_IN_STEPS`] of a sixteenth apart, they were two
//!   strokes: the one it costs least goes to the line beside, when that is
//!   free (never one on its written note for one that isn't);
//! - else they were one gesture, played loosely: the lesser rides the
//!   leader as far from it as it was played.
//!
//! A flam between two drums (under [`FLAM_IN_STEPS`] of a sixteenth) sent a
//! whole sixteenth apart is one gesture too, when neither is on a written
//! note: the one nearer its line leads.
//!
//! Either way it is a doubt: a person's to hear.

use std::collections::BTreeMap;

use editing::plan::{PlayedEvent, Reason};

use super::{Beats, Fate, Fit, lead_shift};
use crate::preset::PlanPreset;

/// The closest two moments may land, s: a cut's lead and crossfade before
/// an attack must not reach the attack before.
const ROOM: f64 = 0.014;
/// Played this much of a sixteenth apart, two strokes are two lines'.
const APART_IN_STEPS: f64 = 0.55;
/// Played nearer than this much of a sixteenth, two drums' strokes are a
/// flam: not two lines', unless the part writes one.
pub(super) const FLAM_IN_STEPS: f64 = 0.45;
/// Two strokes this close are one moment and move as one, s.
pub(super) const MOMENT: f64 = 0.015;
/// How often the strokes are gone through: a settled pair can meet its next.
const ROUNDS: usize = 6;

/// The strokes and what is known of them so far.
pub(super) struct Settling<'a> {
    pub hits: &'a [&'a PlayedEvent],
    pub beats: &'a Beats<'a>,
    pub triplet: &'a BTreeMap<i64, u32>,
    pub lean_at: &'a dyn Fn(f64) -> f64,
    pub preset: &'a PlanPreset,
}

/// Whoever a stroke moves with in the end, itself when it leads.
fn leader(fate: &[Fate], mut i: usize) -> usize {
    for _ in 0..8 {
        match &fate[i] {
            Fate::Rides(next, _) => i = *next,
            _ => break,
        }
    }
    i
}

impl Settling<'_> {
    /// The line one step of its beat's grid before (`by` -1) or after `line`.
    fn beside(&self, line: f64, by: f64) -> f64 {
        let beat = self.beats.beat_of(line);
        // A line on the beat borders the grid of the beat before it.
        let inside = if by < 0.0 { beat - 0.01 } else { beat + 0.01 };
        let grid = self.triplet.get(&(inside.floor() as i64)).copied().unwrap_or(16);
        let step = self.beats.step(self.beats.in_bar(beat).0, grid);
        self.beats.time_of(((beat / step).round() + by) * step)
    }

    fn sixteenth(&self, t: f64) -> f64 {
        let bar = self.beats.bar_index(t);
        self.beats.step(bar, 16) * self.beats.bars[bar].beat
    }

    /// Every pair of neighbours brought into what a cut can do.
    pub fn settle(&self, fate: &mut [Fate], target: &mut [Option<Fit>]) {
        let order: Vec<usize> = (0..self.hits.len()).filter(|i| !matches!(fate[*i], Fate::Removed)).collect();
        for _ in 0..ROUNDS {
            let mut changed = false;
            for k in 1..order.len() {
                changed |= self.pair(&order, k, fate, target);
            }
            if !changed {
                break;
            }
        }
    }

    fn lands(&self, i: usize, fate: &[Fate], target: &[Option<Fit>]) -> f64 {
        self.hits[i].time + lead_shift(i, self.hits, fate, target)
    }

    /// The pair `order[k - 1], order[k]`, settled if it needs it.
    fn pair(&self, order: &[usize], k: usize, fate: &mut [Fate], target: &mut [Option<Fit>]) -> bool {
        let (a, b) = (order[k - 1], order[k]);
        let (lead_a, lead_b) = (leader(fate, a), leader(fate, b));
        if lead_a == lead_b {
            return false;
        }
        let played = self.hits[b].time - self.hits[a].time;
        let lands = self.lands(b, fate, target) - self.lands(a, fate, target);
        let one_moment = played <= MOMENT;
        let both_lead = lead_a == a && lead_b == b && target[a].is_some() && target[b].is_some();
        let sixteenth = self.sixteenth(self.hits[b].time);
        let written = |i: usize| target[i].as_ref().is_some_and(|fit| fit.reason == Reason::Midi);
        let spread = both_lead
            && self.hits[a].class != self.hits[b].class
            && played < FLAM_IN_STEPS * sixteenth
            && lands > 0.9 * sixteenth
            && !written(a)
            && !written(b);
        if !spread && (one_moment && (lands - played).abs() < 0.001 || !one_moment && lands >= ROOM.min(played)) {
            return false;
        }
        if both_lead && played >= APART_IN_STEPS * sixteenth {
            let before = if k >= 2 {
                self.lands(order[k - 2], fate, target)
            } else {
                f64::NEG_INFINITY
            };
            let after = order.get(k + 1).map_or(f64::INFINITY, |n| self.lands(*n, fate, target));
            if let Some((moved, line)) = self.line_beside((a, b), (before, after), target) {
                let was = target[moved].as_ref().map_or(line, |fit| fit.line);
                target[moved] = Some(Fit {
                    line,
                    reason: Reason::Grid,
                    confidence: 0.3,
                    near: was,
                    doubt: Some((was, "two drums on one line: this one to the line beside".to_owned())),
                });
                return true;
            }
        }
        let (lead, rider) = if spread {
            let off = |i: usize| {
                let from = self.hits[i].time - (self.lean_at)(self.hits[i].time);
                target[i].as_ref().map_or(f64::INFINITY, |fit| (fit.line - from).abs())
            };
            if off(a) <= off(b) { (a, b) } else { (b, a) }
        } else {
            self.leads(lead_a, lead_b, fate, target)
        };
        fate[rider] = Fate::Rides(lead, Reason::Rides(self.hits[lead].id.clone()));
        target[rider] = None;
        true
    }

    /// Which of the two goes to the line beside, and which line: the
    /// cheaper that leaves room for its neighbours.
    fn line_beside(&self, (a, b): (usize, usize), (before, after): (f64, f64), target: &[Option<Fit>]) -> Option<(usize, f64)> {
        let line = |i: usize| target[i].as_ref().map(|fit| fit.line);
        let (line_a, line_b) = (line(a)?, line(b)?);
        let cost = |i: usize, line: f64| (line - (self.hits[i].time - (self.lean_at)(self.hits[i].time))).abs();
        let earlier = self.beside(line_b.min(line_a), -1.0);
        let later = self.beside(line_a.max(line_b), 1.0);
        let written = |i: usize| target[i].as_ref().is_some_and(|fit| fit.reason == Reason::Midi);
        let (holds_a, holds_b) = (written(a) && !written(b), written(b) && !written(a));
        let options = [
            (!holds_a && earlier - before >= ROOM && line_b - earlier >= ROOM).then(|| (a, earlier, cost(a, earlier) + cost(b, line_b))),
            (!holds_b && after - later >= ROOM && later - line_a >= ROOM).then(|| (b, later, cost(a, line_a) + cost(b, later))),
        ];
        options
            .into_iter()
            .flatten()
            .min_by(|x, y| x.2.total_cmp(&y.2))
            .map(|(i, line, _)| (i, line))
    }

    /// Who leads and who rides: a stroke left as played leads, then the
    /// preset's order, then one on its written note, then the louder.
    fn leads(&self, a: usize, b: usize, fate: &[Fate], target: &[Option<Fit>]) -> (usize, usize) {
        let rank = |i: usize| {
            let fixed = matches!(fate[i], Fate::Kept) || target[i].is_none();
            let written = target[i].as_ref().is_some_and(|fit| fit.reason == Reason::Midi);
            (
                !fixed,
                self.preset.rank(&self.hits[i].class),
                !written,
                -(self.hits[i].peak_db * 10.0) as i64,
            )
        };
        if rank(b) < rank(a) { (b, a) } else { (a, b) }
    }
}
