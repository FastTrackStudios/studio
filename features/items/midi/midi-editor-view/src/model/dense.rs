//! Far out, notes narrower than a few pixels are drawn as runs (#899): a
//! row's neighbours in one box, as filled as they fill it. What's drawn is
//! then bounded by the screen's pixels, not by the notes under them.

use std::collections::BTreeMap;

use midi_item::{MidiItem, NoteId};

/// A note narrower than this, pixels, may go in a run.
const NARROW: f64 = 3.0;
/// Two such notes this near, pixels, are drawn as one: a gap no wider than
/// they are (how filled the run is says there are gaps).
const NEAR: f64 = NARROW;
/// The widest a run is, pixels: short, so a passage's shape is still seen,
/// and its velocities.
pub const WIDEST: f64 = 8.0;

/// What must be the same of two notes to be drawn as one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Looks {
    pub selected: bool,
    pub muted: bool,
    pub dimmed: bool,
}

/// Neighbours on a row, drawn as one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Run {
    /// Its first note: its row and pitch are the run's.
    pub first: NoteId,
    pub notes: usize,
    pub start: i64,
    pub end: i64,
    /// Its loudest note's.
    pub velocity: u8,
    pub looks: Looks,
    /// Ticks its notes sound, together.
    sounding: i64,
}

impl Run {
    /// How much of it its notes fill, 0 to 1.
    #[must_use]
    pub fn filled(&self) -> f64 {
        (self.sounding as f64 / (self.end - self.start).max(1) as f64).min(1.0)
    }
}

/// `ids` of `content` drawn at `pixels` a tick: those drawn alone, in the
/// order given, and the runs of the rest. `looks` says how a note looks;
/// one it says nothing for is always alone.
#[must_use]
pub fn runs(content: &MidiItem, ids: &[NoteId], pixels: f64, looks: impl Fn(NoteId) -> Option<Looks>) -> (Vec<NoteId>, Vec<Run>) {
    let narrow = |id: &NoteId| {
        let note = content.notes.get(id)?;
        let looks = looks(*id).filter(|_| (note.end() - note.start) as f64 * pixels < NARROW)?;
        Some(((note.pitch, looks), (note.start, *id)))
    };
    // Each row's narrow notes that look alike, in time.
    let mut rows: BTreeMap<(u8, Looks), Vec<(i64, NoteId)>> = BTreeMap::new();
    let mut alone: Vec<NoteId> = Vec::new();
    for id in ids {
        match narrow(id) {
            Some((row, at)) => rows.entry(row).or_default().push(at),
            None => alone.push(*id),
        }
    }
    if rows.is_empty() {
        return (alone, Vec::new());
    }
    let mut found: Vec<Run> = Vec::new();
    for ((_, looks), mut row) in rows {
        row.sort_unstable();
        let mut open: Option<Run> = None;
        for (start, id) in row {
            let Some(note) = content.notes.get(&id) else { continue };
            let end = note.end();
            let joins = |run: &Run| (start - run.end) as f64 * pixels <= NEAR && (end - run.start) as f64 * pixels <= WIDEST;
            match open.as_mut().filter(|run| joins(run)) {
                Some(run) => {
                    run.notes += 1;
                    run.end = run.end.max(end);
                    run.velocity = run.velocity.max(note.velocity);
                    run.sounding += end - start;
                }
                None => found.extend(open.replace(Run {
                    first: id,
                    notes: 1,
                    start,
                    end,
                    velocity: note.velocity,
                    looks,
                    sounding: end - start,
                })),
            }
        }
        found.extend(open);
    }
    let (single, runs): (Vec<Run>, Vec<Run>) = found.into_iter().partition(|run| run.notes == 1);
    if !single.is_empty() {
        alone.extend(single.iter().map(|run| run.first));
        // A later note is drawn over an earlier one.
        alone.sort_unstable();
    }
    (alone, runs)
}

#[cfg(test)]
mod tests {
    use midi_item::Note;

    use super::*;

    /// Sixteenths one after another on one key, `n` of them.
    fn sixteenths(n: u64) -> MidiItem {
        MidiItem {
            notes: (0..n)
                .map(|k| (NoteId(k), Note::new(k as i64 * 240, 240, 60, 40 + (k % 80) as u8)))
                .collect(),
            ..MidiItem::new()
        }
    }

    fn all(content: &MidiItem) -> Vec<NoteId> {
        content.notes.keys().copied().collect()
    }

    const PLAIN: Looks = Looks {
        selected: false,
        muted: false,
        dimmed: false,
    };

    #[test]
    fn near_enough_every_note_is_drawn_itself() {
        let content = sixteenths(64);
        let ids = all(&content);
        assert_eq!(runs(&content, &ids, 20.0 / 960.0, |_| Some(PLAIN)), (ids, Vec::new()));
    }

    #[test]
    fn far_out_neighbours_are_one_and_no_wider_than_a_run_is() {
        // A quarter 4 px: a sixteenth is one.
        let content = sixteenths(64);
        let (alone, runs) = runs(&content, &all(&content), 4.0 / 960.0, |_| Some(PLAIN));
        assert_eq!(alone, []);
        assert_eq!(runs.iter().map(|run| run.notes).collect::<Vec<_>>(), [8; 8]);
        assert_eq!((runs[1].start, runs[1].end, runs[1].velocity), (8 * 240, 16 * 240, 55));
        assert!((runs[0].filled() - 1.0).abs() < 1e-9);
    }

    #[test]
    fn a_run_says_how_much_of_it_sounds() {
        let mut content = sixteenths(8);
        content.notes.values_mut().for_each(|note| note.length = 60);
        let (_, runs) = runs(&content, &all(&content), 4.0 / 960.0, |_| Some(PLAIN));
        assert_eq!(runs.len(), 1);
        assert!((runs[0].filled() - 480.0 / 1740.0).abs() < 1e-9, "{}", runs[0].filled());
    }

    #[test]
    fn the_selected_ones_stay_apart_and_what_has_no_run_stays_itself() {
        let content = sixteenths(8);
        let looks = |id: NoteId| match id.0 {
            2 | 3 => Some(Looks { selected: true, ..PLAIN }),
            7 => None,
            _ => Some(PLAIN),
        };
        let (alone, runs) = runs(&content, &all(&content), 4.0 / 960.0, looks);
        assert_eq!(alone, [NoteId(7)]);
        let notes: usize = runs.iter().map(|run| run.notes).sum();
        assert_eq!(notes, 7);
        assert_eq!(
            runs.iter()
                .filter(|run| run.looks.selected)
                .map(|run| run.notes)
                .collect::<Vec<_>>(),
            [2]
        );
    }

    #[test]
    fn what_a_dense_screen_draws_is_bounded_by_its_pixels() {
        // Eight at a time over five octaves: 100,000 notes across 3,125 px.
        let notes = (0..100_000u64).map(|k| {
            let pitch = 36 + ((k * 7) % 60) as u8;
            (NoteId(k), Note::new((k / 8) as i64 * 240, 240, pitch, 100))
        });
        let content = MidiItem {
            notes: notes.collect(),
            ..MidiItem::new()
        };
        let (alone, runs) = runs(&content, &all(&content), 1.0 / 960.0, |_| Some(PLAIN));
        let pixels = 12_500.0 / 4.0;
        let most = 1.5 * 60.0 * pixels / WIDEST;
        assert!(((alone.len() + runs.len()) as f64) < most, "{} and {}", alone.len(), runs.len());
        assert_eq!(alone.len() + runs.iter().map(|run| run.notes).sum::<usize>(), 100_000);
    }
}
