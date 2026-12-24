//! Which short notes are joined by a beam: those side by side in one beat.

use crate::rhythm::{QUARTER, Ticks, Written};
use crate::score::beat;

/// How many flags a value has, so how many beams.
fn flags(value: &str) -> usize {
    match value {
        "eighth" => 1,
        "16th" => 2,
        "32nd" => 3,
        "64th" => 4,
        _ => 0,
    }
}

/// The beat a note at `at` is beamed in, as the page beams it: three eighths
/// together, five as three and two, seven in twos with the last three
/// together.
fn group(at: Ticks, (beats, value): (u8, u8)) -> Ticks {
    match (beats, value) {
        (3 | 5, 8) => at / (QUARTER * 3 / 2),
        (_, 8) if beats % 2 == 1 && beats % 3 != 0 => (at / QUARTER).min(Ticks::from(beats / 2) - 1),
        meter => at / beat(meter),
    }
}

/// Each note's `<beam>`s, the eighths' first. `by_hand` are those written in
/// place of the meter's own, the first and last note of each; `stands` says
/// which may have one: a note that's drawn with a stem.
pub(crate) fn beams(
    notes: &[Written],
    meter: (u8, u8),
    by_hand: &[(usize, usize)],
    stands: impl Fn(&Written) -> bool,
) -> Vec<Vec<&'static str>> {
    let level = |at: Option<usize>| {
        at.and_then(|at| notes.get(at))
            .filter(|note| stands(note))
            .map_or(0, |note| flags(note.value))
    };
    // Which beam a note is in: one written by hand, else its beat's.
    let beam_of = |at: usize| {
        let written = by_hand.iter().position(|&(first, last)| (first..=last).contains(&at));
        (written, written.is_none().then(|| group(notes[at].start, meter)))
    };
    (0..notes.len())
        .map(|at| {
            let own = level(Some(at));
            let beside = |other: Option<usize>| other.filter(|other| *other < notes.len() && beam_of(*other) == beam_of(at));
            let (before, after) = (level(beside(at.checked_sub(1))), level(beside(Some(at + 1))));
            if before == 0 && after == 0 {
                return Vec::new();
            }
            (1..=own)
                .map(|beam| match (before >= beam, after >= beam) {
                    (true, true) => "continue",
                    (true, false) => "end",
                    (false, true) => "begin",
                    (false, false) if before > 0 => "backward hook",
                    (false, false) => "forward hook",
                })
                .collect()
        })
        .collect()
}
