//! A line of single notes as a melody lane for each bar.

use std::fmt::Write as _;

use spelling::Spelling;

use super::harmony::spelt;
use super::{Grid, Note};
use crate::bars::Bar;

/// The lengths a note is written with, in sixteenths, the longest first.
const VALUES: [(u64, &str); 8] = [(16, "1"), (12, "2."), (8, "2"), (6, "4."), (4, "4"), (3, "8."), (2, "8"), (1, "16")];

/// `notes` as a lane for each bar of `grid` (none for a bar with no notes), or why not.
pub(super) fn lanes(notes: &[Note], grid: &Grid, quarter: u64, bars: &[Bar]) -> Result<Vec<Option<String>>, &'static str> {
    if !quarter.is_multiple_of(4) || grid.bars.iter().any(|span| !(span.to - span.from).is_multiple_of(quarter / 4)) {
        return Err("its notes don't divide into sixteenths");
    }
    let step = quarter / 4;
    let near = |at: u64| (at + step / 2) / step;
    // A note a third of a step or more off the grid is between two: triplets, or played freely.
    let off = notes
        .iter()
        .filter(|note| note.from.abs_diff(near(note.from) * step) * 4 > step)
        .count();
    if off * 10 > notes.len() {
        return Err("its notes aren't on a grid of sixteenths");
    }
    let mut line: Vec<(u64, u64, u8)> = Vec::with_capacity(notes.len());
    let mut together = 0;
    for note in notes {
        let (from, to) = (near(note.from), near(note.to).max(near(note.from) + 1));
        if let Some(last) = line.last_mut() {
            // Two at once are a chord; a note held a little into the next is only joined to it.
            let held = last.1.saturating_sub(from);
            together += usize::from(last.0 == from || held > 1);
            last.1 = last.1.min(from);
            if last.0 == last.1 {
                line.pop();
            }
        }
        line.push((from, to, note.pitch));
    }
    if together * 20 > notes.len() {
        return Err("it plays more than one note at a time");
    }
    let mut fifths = None;
    let mut first = 0;
    Ok(grid
        .bars
        .iter()
        .zip(bars)
        .map(|(span, bar)| {
            fifths = bar.key.as_deref().and_then(super::harmony::fifths_of).or(fifths);
            let (from, to) = (span.from / step, span.to / step);
            while line.get(first).is_some_and(|note| note.1 <= from) {
                first += 1;
            }
            let here: Vec<(u64, u64, u8)> = line[first..].iter().take_while(|note| note.0 < to).copied().collect();
            (!here.is_empty()).then(|| lane(&here, from, to, fifths))
        })
        .collect())
}

/// The notes of one bar, the bar from `from` to `to` in sixteenths.
fn lane(notes: &[(u64, u64, u8)], from: u64, to: u64, fifths: Option<i32>) -> String {
    let mut out = String::from("m{");
    let mut now = from;
    for (start, end, pitch) in notes {
        for value in values(start.max(&from) - now) {
            let _ = write!(out, " r{value}");
        }
        now = (*end).min(to);
        let name = named(*pitch, fifths);
        let values = values(now - start.max(&from));
        let last = values.len().saturating_sub(1);
        for (nth, value) in values.iter().enumerate() {
            let tie = |tied: bool| if tied { "~" } else { "" };
            let _ = write!(
                out,
                " {}{name}{value}{}",
                tie(nth > 0 || *start < from),
                tie(nth < last || *end > to)
            );
        }
    }
    for value in values(to - now) {
        let _ = write!(out, " r{value}");
    }
    out.push_str(" }");
    out
}

/// `length` sixteenths as note values.
fn values(length: u64) -> Vec<&'static str> {
    let mut left = length;
    let mut out = Vec::new();
    for (value, name) in VALUES {
        while left >= value {
            out.push(name);
            left -= value;
        }
    }
    out
}

/// A pitch as a lane writes it, `Bb:4`: middle C is `C:4`.
fn named(pitch: u8, fifths: Option<i32>) -> String {
    let spelling: Spelling = spelt(pitch % 12, fifths);
    // `Cb` is under the C it's named for, `B#` over its B.
    let octave = (i32::from(pitch) - i32::from(spelling.accidental)).div_euclid(12) - 1;
    format!("{spelling}:{}", octave.max(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_are_written_in_note_values_tied_where_one_wont_do() {
        assert_eq!(values(16), ["1"]);
        assert_eq!(values(5), ["4", "16"]);
        assert_eq!(values(0), Vec::<&str>::new());
        assert_eq!(lane(&[(4, 9, 60), (12, 20, 70)], 0, 16, None), "m{ r4 C:44~ ~C:416 r8. Bb:44~ }");
        assert_eq!(lane(&[(12, 20, 70)], 16, 32, None), "m{ ~Bb:44 r2. }");
    }

    #[test]
    fn an_octave_is_its_letters() {
        assert_eq!(named(60, None), "C:4");
        assert_eq!(named(59, Some(-6)), "Cb:4");
        assert_eq!(named(60, Some(7)), "B#:3");
    }
}
