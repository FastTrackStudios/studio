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

/// The beat a note at `at` is beamed in: seven or five eighths are beamed in
/// twos, the last three together.
fn group(at: Ticks, (beats, value): (u8, u8)) -> Ticks {
    if value == 8 && beats % 2 == 1 && beats % 3 != 0 {
        (at / QUARTER).min(Ticks::from(beats / 2) - 1)
    } else {
        at / beat((beats, value))
    }
}

/// Each note's `<beam>`s, the eighths' first. `stands` says which may have
/// one: a note that's drawn with a stem.
pub(crate) fn beams(notes: &[Written], meter: (u8, u8), stands: impl Fn(&Written) -> bool) -> Vec<Vec<&'static str>> {
    let level = |at: Option<usize>| {
        at.and_then(|at| notes.get(at))
            .filter(|note| stands(note))
            .map_or(0, |note| flags(note.value))
    };
    (0..notes.len())
        .map(|at| {
            let own = level(Some(at));
            let beside = |other: Option<usize>| {
                other.filter(|other| {
                    notes
                        .get(*other)
                        .is_some_and(|note| group(note.start, meter) == group(notes[at].start, meter))
                })
            };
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
