//! How hard a chart is played: its dynamics, its hairpins and its accents.
//! A level is a MIDI velocity with *mf* at 80, as notation programs have it.

use std::collections::BTreeMap;

use chord_chart::Chart;
use chord_chart::chart::commands::Command;
use chord_chart::chart::notations::{DynamicLevel, HairpinKind};

use crate::{quarters, written_bars};

/// The level where no dynamic says: *mf*.
pub const UNMARKED: f64 = 80.0;
/// How much further a hairpin goes with no dynamic at its end: one step.
const STEP: f64 = 16.0;
const LEAST: f64 = 16.0;
const MOST: f64 = 126.0;

/// A written chart's level, from its first bar on: a dynamic holds until the
/// next, a hairpin leads to the dynamic at its end (or one step further).
#[derive(Debug, Clone, Default)]
pub struct Loudness {
    /// Where each written bar starts, by section and place in it, in quarter
    /// notes: a bar played again is as loud as it is written.
    bars: BTreeMap<(usize, usize), f64>,
    /// Points to go between, in quarter notes; two at one place are a step.
    points: Vec<(f64, f64)>,
}

/// What a dynamic is, and what it is from the next beat on.
fn level(dynamic: DynamicLevel) -> (f64, Option<f64>) {
    match dynamic {
        DynamicLevel::Ppp => (LEAST, None),
        DynamicLevel::Pp => (33.0, None),
        DynamicLevel::P => (49.0, None),
        DynamicLevel::Mp => (64.0, None),
        DynamicLevel::Mf => (UNMARKED, None),
        DynamicLevel::F => (96.0, None),
        DynamicLevel::Ff => (112.0, None),
        DynamicLevel::Fff => (MOST, None),
        // One stroke's, and then what it was.
        DynamicLevel::Sf | DynamicLevel::Sfz => (112.0, Some(f64::NAN)),
        DynamicLevel::Fp => (96.0, Some(49.0)),
    }
}

impl Loudness {
    #[must_use]
    pub fn of(chart: &Chart) -> Loudness {
        let placed = written_bars(chart);
        let measure = |n: usize| {
            placed
                .get(n)
                .and_then(|bar| chart.sections.get(bar.section)?.measures().get(bar.index))
        };
        let key = |at: f64| (at * 960.0).round() as i64;
        let mut set: BTreeMap<i64, f64> = BTreeMap::new();
        let mut hairpins = Vec::new();
        for (n, bar) in placed.iter().enumerate() {
            let Some(here) = measure(n) else { continue };
            let beat = 4.0 / f64::from(here.time_signature.1.max(1));
            for dynamic in &here.classical_dynamics {
                let at = bar.at + f64::from(dynamic.beat.max(1) - 1) * beat;
                let (now, then) = level(dynamic.level);
                let before = set.range(..=key(at)).next_back().map_or(UNMARKED, |(_, level)| *level);
                set.insert(key(at), now);
                if let Some(then) = then {
                    set.entry(key(at + beat)).or_insert(if then.is_nan() { before } else { then });
                }
            }
            for hairpin in &here.hairpins {
                let start = bar.at + f64::from(hairpin.start_beat.max(1) - 1) * beat;
                let last = (n + usize::from(hairpin.end_measure_offset)).min(placed.len() - 1);
                // To the end of its last beat, or its last bar's.
                let ends = measure(last).map_or(start, |bar| {
                    placed[last].at
                        + (f64::from(hairpin.end_beat) * 4.0 / f64::from(bar.time_signature.1.max(1))).min(quarters(bar.time_signature))
                });
                hairpins.push((
                    key(start),
                    key(ends.max(start + beat)),
                    if hairpin.kind == HairpinKind::Crescendo { STEP } else { -STEP },
                ));
            }
        }
        let mut ramps = Vec::new();
        for (start, end, step) in hairpins {
            let from = set.range(..=start).next_back().map_or(UNMARKED, |(_, level)| *level);
            let to = set.range(start + 1..=end).next().map(|(at, level)| (*at, *level));
            let (end, to) = to.unwrap_or((end, (from + step).clamp(LEAST, MOST)));
            set.insert(start, from);
            set.insert(end, to);
            ramps.push((start, end));
        }
        let mut points: Vec<(i64, f64)> = Vec::new();
        for (&at, &to) in &set {
            match points.last() {
                // Held to here, then set.
                Some(&(before, held)) if !ramps.contains(&(before, at)) => points.push((at, held)),
                None if at > 0 => points.extend([(0, UNMARKED), (at, UNMARKED)]),
                _ => {}
            }
            points.push((at, to));
        }
        Loudness {
            bars: placed.iter().map(|bar| ((bar.section, bar.index), bar.at)).collect(),
            points: points.into_iter().map(|(at, level)| (at as f64 / 960.0, level)).collect(),
        }
    }

    /// The level `into` quarter notes of section `section`'s bar `index`.
    #[must_use]
    pub fn at(&self, section: usize, index: usize, into: f64) -> f64 {
        let at = self.bars.get(&(section, index)).copied().unwrap_or(0.0) + into;
        let next = self.points.partition_point(|(from, _)| *from <= at + 1e-6);
        let (from, was) = next.checked_sub(1).map_or((0.0, UNMARKED), |last| self.points[last]);
        match self.points.get(next) {
            Some(&(to, level)) if to > from => was + (level - was) * (at - from).max(0.0) / (to - from),
            _ => was,
        }
    }
}

/// How much louder than the level its marks make a note.
#[must_use]
pub fn louder(marcato: bool, accent: bool) -> f64 {
    if marcato {
        24.0
    } else if accent {
        14.0
    } else {
        0.0
    }
}

/// [`louder`], for a chord.
#[must_use]
pub fn chord_louder(marks: &[Command]) -> f64 {
    louder(
        marks.contains(&Command::Marcato),
        marks.contains(&Command::Accent) || marks.contains(&Command::AccentOnPush),
    )
}

/// `level` as a velocity in the chart's own MIDI, where a note nothing marks
/// is struck at the convention's velocity.
#[must_use]
pub fn struck(level: f64) -> u8 {
    let unmarked = f64::from(midi_conventions::chart::VELOCITY);
    let velocity = if level <= UNMARKED {
        level * unmarked / UNMARKED
    } else {
        unmarked + (level - UNMARKED) * (127.0 - unmarked) / (MOST - UNMARKED)
    };
    velocity.round().clamp(1.0, 127.0) as u8
}
