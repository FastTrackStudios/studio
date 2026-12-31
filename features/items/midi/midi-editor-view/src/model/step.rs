//! Step input (#849): with it on, a MIDI keyboard writes at the edit
//! cursor, a grid cell a step. The keys pressed together are one chord,
//! written when the last is let go; a rest, a tie and taking the last step
//! back are the editor's keys and buttons.

use std::collections::BTreeSet;

use midi_item::{MidiItemAction, NewNote, Note, NoteId};

use super::cursor::{here, put, row_near};
use super::gesture::{Done, Editing, fresh_notes};

/// A key as it was struck: its pitch and how hard.
pub type Struck = (u8, u8);

/// The keys held, and those of the chord they're making.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Keys {
    held: BTreeSet<(u8, u8)>,
    chord: Vec<Struck>,
}

impl Keys {
    /// What `message` finishes: the chord, once every key of it is let go.
    pub fn hear(&mut self, message: &[u8]) -> Option<Vec<Struck>> {
        let &[status, pitch, velocity] = message else { return None };
        let key = (status & 0x0f, pitch);
        match status & 0xf0 {
            0x90 if velocity > 0 => {
                // One a keyboard plays on two ports is one key.
                if self.held.insert(key) && !self.chord.iter().any(|(had, _)| *had == pitch) {
                    self.chord.push((pitch, velocity));
                }
            }
            0x80 | 0x90 => {
                self.held.remove(&key);
            }
            // All sound off, all notes off: a keyboard unplugged.
            0xb0 if matches!(pitch, 120 | 123) => self.held.clear(),
            _ => return None,
        }
        (self.held.is_empty() && !self.chord.is_empty()).then(|| std::mem::take(&mut self.chord))
    }
}

/// Where a step from the cursor ends.
fn cell(ed: &Editing<'_>) -> i64 {
    ed.view.grid.max(1)
}

/// The notes that end at `at`: what the last step wrote, or tied.
fn ending(ed: &Editing<'_>, at: i64) -> Vec<(NoteId, i64)> {
    let ends = ed.content.notes.iter().filter(|(_, note)| note.end() == at);
    ends.map(|(id, note)| (*id, note.length)).collect()
}

/// `chord` written at the cursor, a grid cell long, and the cursor after it.
#[must_use]
pub fn written(ed: &Editing<'_>, chord: &[Struck]) -> Done {
    if chord.is_empty() {
        return Done::default();
    }
    let from = here(ed);
    let first = fresh_notes(ed.content, ed.ids);
    let note = |(n, (pitch, velocity)): (usize, &Struck)| NewNote {
        id: NoteId(first.0 + n as u64),
        note: Note::new(from.at, cell(ed), row_near(ed, *pitch), (*velocity).clamp(1, 127)),
    };
    let added = MidiItemAction::AddNotes {
        id: ed.item,
        notes: chord.iter().enumerate().map(note).collect(),
    };
    Done {
        view: Some(put(ed, from.at + cell(ed), row_near(ed, chord[0].0), None)),
        ..ed.settled(Done::sends(added, Some(BTreeSet::new())))
    }
}

/// Nothing written, the cursor a grid cell on.
#[must_use]
pub fn rested(ed: &Editing<'_>) -> Done {
    let from = here(ed);
    Done {
        view: Some(put(ed, from.at + cell(ed), from.row, None)),
        ..Done::selects(BTreeSet::new())
    }
}

/// The notes that end at the cursor a grid cell longer, and the cursor
/// after them: nothing where none do.
#[must_use]
pub fn tied(ed: &Editing<'_>) -> Done {
    let from = here(ed);
    let notes: Vec<NoteId> = ending(ed, from.at).into_iter().map(|(id, _)| id).collect();
    if notes.is_empty() {
        return Done::default();
    }
    let longer = MidiItemAction::NudgeNoteLength {
        id: ed.item,
        notes: notes.into(),
        by: cell(ed),
        least: 1,
    };
    Done {
        view: Some(put(ed, from.at + cell(ed), from.row, None)),
        ..Done::sends(longer, Some(BTreeSet::new()))
    }
}

/// The last step taken back: the notes it wrote gone, or no longer tied,
/// and the cursor where it started. A rest leaves only the cursor to move.
#[must_use]
pub fn back(ed: &Editing<'_>) -> Done {
    let from = here(ed);
    if from.at <= ed.ahead() {
        return Done::default();
    }
    let was = put(ed, from.at - cell(ed), from.row, None);
    let ending = ending(ed, from.at);
    let ids = |tied: bool| -> Vec<NoteId> {
        let those = ending.iter().filter(|(_, length)| (*length > cell(ed)) == tied);
        those.map(|(id, _)| *id).collect()
    };
    let (tied, stepped) = (ids(true), ids(false));
    let edit = if !tied.is_empty() {
        MidiItemAction::NudgeNoteLength {
            id: ed.item,
            notes: tied.into(),
            by: -cell(ed),
            least: 1,
        }
    } else if !stepped.is_empty() {
        MidiItemAction::RemoveNotes {
            id: ed.item,
            notes: stepped.into(),
        }
    } else {
        return Done {
            view: Some(was),
            ..Done::selects(BTreeSet::new())
        };
    };
    Done {
        view: Some(was),
        ..Done::sends(edit, Some(BTreeSet::new()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(keys: &mut Keys, messages: &[[u8; 3]]) -> Vec<Vec<Struck>> {
        messages.iter().filter_map(|message| keys.hear(message)).collect()
    }

    #[test]
    fn a_chord_is_done_when_its_last_key_is_let_go() {
        let mut keys = Keys::default();
        let down = [[0x90, 60, 90], [0x90, 64, 80], [0x90, 67, 70], [0x80, 64, 0], [0x90, 67, 0]];
        assert!(heard(&mut keys, &down).is_empty(), "one is still held");
        assert_eq!(heard(&mut keys, &[[0x80, 60, 0]]), [[(60, 90), (64, 80), (67, 70)]]);
        assert_eq!(
            heard(&mut keys, &[[0x90, 62, 50], [0x80, 62, 0]]),
            [[(62, 50)]],
            "and the next is its own"
        );
    }

    #[test]
    fn a_pedal_writes_nothing_and_a_keyboard_unplugged_lets_go() {
        let mut keys = Keys::default();
        assert!(heard(&mut keys, &[[0xb0, 64, 127], [0x80, 60, 0], [0xb0, 123, 0]]).is_empty());
        assert_eq!(heard(&mut keys, &[[0x90, 60, 90], [0xb0, 123, 0]]), [[(60, 90)]]);
    }
}
