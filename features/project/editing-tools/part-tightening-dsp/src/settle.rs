//! From what each note follows to where it goes: the half that a part
//! against drums and a double against its lead have in common.

use super::{Move, Note, Settings};

/// A longer silence than this between two notes starts a new phrase, whose
/// notes learn nothing from the one before, seconds.
const PHRASE: f64 = 1.0;
/// What a note placed between its neighbours is worth of their certainty.
const BETWEEN: f64 = 0.8;

/// Notes that move as one: a note with its flam or grace notes.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Group {
    /// The onsets, in order.
    pub onsets: Vec<f64>,
    /// The onset of the loudest, which is the one that is placed.
    pub main: f64,
    /// How loud that one is.
    pub strength: f64,
}

/// What a group follows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Target {
    pub at: f64,
    pub sure: f64,
}

/// `notes` in order of time, those within `least` of a group's first joined to it.
pub(super) fn groups(notes: &[Note], least: f64) -> Vec<Group> {
    let mut sorted: Vec<Note> = notes.iter().filter(|n| n.at.is_finite()).copied().collect();
    sorted.sort_by(|a, b| a.at.total_cmp(&b.at));
    let mut out: Vec<Group> = Vec::new();
    for note in sorted {
        match out.last_mut() {
            Some(g) if note.at - g.onsets[0] < least => {
                g.onsets.push(note.at);
                if note.strength > g.strength {
                    g.main = note.at;
                    g.strength = note.strength;
                }
            }
            _ => out.push(Group {
                onsets: vec![note.at],
                main: note.at,
                strength: note.strength,
            }),
        }
    }
    out
}

/// One move for each onset of `groups`, which follow `targets` (one each).
///
/// A group with no target keeps its place between the nearest ones of its
/// phrase that have one. Order is kept, and no two groups come closer than
/// they were, or than `least_note`.
pub(super) fn settle(groups: &[Group], targets: &[Option<Target>], settings: &Settings) -> Vec<Move> {
    let strength = settings.strength.clamp(0.0, 1.0);
    let still = |shift: f64| if shift.abs() <= settings.leave { 0.0 } else { shift };
    let known: Vec<Option<(f64, f64)>> = groups
        .iter()
        .zip(targets)
        .map(|(g, t)| t.map(|t| (still(t.at - g.main) * strength, t.sure)))
        .collect();

    let mut out: Vec<Move> = Vec::new();
    let mut before: Option<(f64, f64)> = None;
    for (i, group) in groups.iter().enumerate() {
        let (mut shift, sure) = known[i].unwrap_or_else(|| {
            let (shift, sure) = between(groups, &known, i);
            (still(shift), sure)
        });
        if let Some((from, to)) = before {
            let least = settings.least_note.min(group.onsets[0] - from);
            shift = shift.max(to + least - group.onsets[0]);
        }
        let distance = targets[i].map(|t| t.at - group.main);
        out.extend(group.onsets.iter().map(|&from| Move {
            from,
            to: from + shift,
            against: distance.map(|d| from + d),
            sure,
        }));
        before = out.last().map(|m| (m.from, m.to));
    }
    out
}

/// The shift, and its certainty, of group `i` from the nearest groups of its
/// phrase with one of their own: in proportion between two, the same as one.
fn between(groups: &[Group], known: &[Option<(f64, f64)>], i: usize) -> (f64, f64) {
    let joined = |a: usize, b: usize| groups[b].main - groups[a].main <= PHRASE;
    let left = (0..i)
        .rev()
        .take_while(|&j| joined(j, j + 1))
        .find_map(|j| known[j].map(|k| (groups[j].main, k)));
    let right = (i + 1..groups.len())
        .take_while(|&j| joined(j - 1, j))
        .find_map(|j| known[j].map(|k| (groups[j].main, k)));
    match (left, right) {
        (Some((a, (from, x))), Some((b, (to, y)))) => {
            let along = (groups[i].main - a) / (b - a).max(1e-9);
            (from + (to - from) * along, BETWEEN * x.min(y))
        }
        (Some((_, (shift, sure))), None) | (None, Some((_, (shift, sure)))) => (shift, BETWEEN * sure),
        (None, None) => (0.0, 0.0),
    }
}
