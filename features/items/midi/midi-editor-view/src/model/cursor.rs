//! The edit cursor by the keys: moved over the grid, the ruler and the
//! notes, selecting as it goes, and a note written where it is.

use std::collections::BTreeSet;

use key_bindings::CursorStep;
use midi_editor::{EditCursor, MidiEditorAction};
use midi_item::{MidiItemAction, NewNote, Note, NoteId};

use super::gesture::{Done, Editing, VELOCITY, fresh_notes};
use super::grid;

/// Middle C: where writing starts in an item with no notes.
const MIDDLE: u8 = 60;

/// Where the cursor is, on the editor's ticks and rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Here {
    pub at: i64,
    pub row: u8,
    anchor: Option<i64>,
    /// Whether it was ever put there, or only would start there.
    put: bool,
}

/// Where `ed`'s cursor is: the item's start, on its first note's row, until
/// it's been moved.
#[must_use]
pub fn here(ed: &Editing<'_>) -> Here {
    let ahead = ed.ahead();
    match ed.view.cursor_on(ed.item) {
        Some(cursor) => Here {
            at: cursor.at + ahead,
            row: row_near(ed, cursor.pitch),
            anchor: cursor.anchor.map(|anchor| anchor + ahead),
            put: true,
        },
        None => {
            let first = ed.content.notes.values().min_by_key(|note| (note.start, note.pitch));
            Here {
                at: ahead,
                row: first.map_or_else(|| row_near(ed, MIDDLE), |note| note.pitch),
                anchor: None,
                put: false,
            }
        }
    }
}

/// The row a note of `pitch` is on, or the nearest that has notes.
pub(super) fn row_near(ed: &Editing<'_>, pitch: u8) -> u8 {
    let Some(rows) = ed.rows else { return pitch };
    let far = |line: &u8| {
        rows.lines
            .pitch(*line)
            .map_or(i32::MAX, |of| (i32::from(of) - i32::from(pitch)).abs())
    };
    (0..rows.lines.len() as u8).min_by_key(far).unwrap_or(0)
}

/// The pitch of `row`.
pub(super) fn pitch_of(ed: &Editing<'_>, row: u8) -> u8 {
    ed.rows.map_or(Some(row), |rows| rows.lines.pitch(row)).unwrap_or(MIDDLE)
}

/// `by` rows up (down below zero): on named rows past the headers, and past
/// a row of the same pitch, which the cursor couldn't tell apart.
pub(super) fn rows_on(ed: &Editing<'_>, from: u8, by: i32) -> u8 {
    let Some(rows) = ed.rows else {
        return (i32::from(from) + by).clamp(0, 127) as u8;
    };
    let mut row = from;
    for _ in 0..by.unsigned_abs() {
        let past = |to: &u8| rows.lines.pitch(*to).is_some_and(|pitch| Some(pitch) != rows.lines.pitch(row));
        let next = if by > 0 {
            (row + 1..rows.lines.len() as u8).find(past)
        } else {
            (0..row).rev().find(past)
        };
        let Some(next) = next else { break };
        row = next;
    }
    row
}

/// `by` grid lines from `at`: the first is the next one on that side.
fn cells_on(at: i64, by: i32, cell: i64) -> i64 {
    let cell = cell.max(1);
    let line = if by < 0 {
        -(-at).div_euclid(cell) * cell
    } else {
        grid::floor(at, cell)
    };
    line + i64::from(by) * cell
}

/// The cursor put at `at` on `row`, on the item's own ticks and pitches.
pub(super) fn put(ed: &Editing<'_>, at: i64, row: u8, anchor: Option<i64>) -> MidiEditorAction {
    let ahead = ed.ahead();
    let own = |at: i64| (at - ahead).max(0);
    MidiEditorAction::SetMidiCursor {
        cursor: Some(EditCursor {
            item: ed.item,
            at: own(at),
            pitch: pitch_of(ed, row),
            anchor: anchor.map(own),
        }),
    }
}

/// What moving the cursor by `by` of `to` asks: where it is after, and with
/// `extend` what it passed selected. By a note or a chord, that's selected.
#[must_use]
pub fn moved(ed: &Editing<'_>, to: CursorStep, by: i32, extend: bool) -> Done {
    let from = here(ed);
    if by == 0 {
        return Done::default();
    }
    let ruled = |bars: bool| {
        let line = ed.measure.and_then(|measure| measure.lines_on(from.at as f64, by, bars));
        line.map_or(from.at, |line| line.round() as i64)
    };
    let (at, row) = match to {
        CursorStep::Row => (from.at, rows_on(ed, from.row, by)),
        CursorStep::Grid => (cells_on(from.at, by, ed.view.grid), from.row),
        CursorStep::Beat => (ruled(false), from.row),
        CursorStep::Bar => (ruled(true), from.row),
        CursorStep::Note | CursorStep::Chord => return to_notes(ed, from, to == CursorStep::Chord, by, extend),
    };
    let at = at.max(ed.ahead());
    if !extend {
        return Done::shows(put(ed, at, row, None));
    }
    let anchor = from.anchor.unwrap_or(from.at);
    let passed = anchor.min(at)..anchor.max(at);
    let selected = ed.content.notes.iter().filter(|(_, note)| passed.contains(&note.start));
    Done {
        view: Some(put(ed, at, row, Some(anchor))),
        ..Done::selects(selected.map(|(id, _)| *id).collect())
    }
}

/// The cursor on the `by`th note after it (before, below zero), or on the
/// notes that start together there: selected, or with `extend` added.
fn to_notes(ed: &Editing<'_>, from: Here, chord: bool, by: i32, extend: bool) -> Done {
    // In the order they're played, a chord's from the bottom; a chord is
    // one place however many it has.
    let place = |note: &Note| (note.start, if chord { 0 } else { note.pitch });
    let mut places: Vec<(i64, u8)> = ed.content.notes.values().map(place).collect();
    places.sort_unstable();
    places.dedup();
    // From the cursor, unless the pointer selected something elsewhere since.
    let chosen = || ed.selection.iter().filter_map(|id| ed.content.notes.get(id)).map(place);
    let cursor = (from.at, if chord { 0 } else { from.row });
    let start = match chosen().count() {
        0 => cursor,
        _ if from.put && chosen().any(|at| at == cursor) => cursor,
        _ if by > 0 => chosen().max().unwrap_or(cursor),
        _ => chosen().min().unwrap_or(cursor),
    };
    // With nothing selected, the one under the cursor is the first.
    let on = chosen().next().is_some();
    let steps = by.unsigned_abs() as usize - 1;
    let next = if by > 0 {
        let first = places.partition_point(|at| if on { *at <= start } else { *at < start });
        places
            .get((first + steps).min(places.len().saturating_sub(1)))
            .filter(|_| first < places.len())
    } else {
        let after = places.partition_point(|at| if on { *at < start } else { *at <= start });
        places[..after].iter().rev().nth(steps).or(places[..after].first())
    };
    let Some(&next) = next else { return Done::default() };
    let there = ed.content.notes.iter().filter(|(_, note)| place(note) == next);
    let mut notes: BTreeSet<NoteId> = there.clone().map(|(id, _)| *id).collect();
    let row = there.map(|(_, note)| note.pitch).max().unwrap_or(from.row);
    if extend {
        notes.extend(ed.selection.iter().copied());
    }
    let anchor = extend.then(|| from.anchor.unwrap_or(start.0));
    Done {
        view: Some(put(ed, next.0, row, anchor)),
        ..Done::selects(notes)
    }
}

/// A note written at the cursor, a grid cell long, and the cursor after it:
/// the next one follows.
#[must_use]
pub fn written(ed: &Editing<'_>) -> Done {
    let from = here(ed);
    let length = ed.view.grid.max(1);
    let id = fresh_notes(ed.content, ed.ids);
    let added = MidiItemAction::AddNotes {
        id: ed.item,
        notes: vec![NewNote {
            id,
            note: Note::new(from.at, length, from.row, VELOCITY),
        }],
    };
    let done = ed.settled(Done::sends(added, Some(BTreeSet::new())));
    Done {
        // A row that takes no notes leaves the cursor where it was.
        view: done.action.is_some().then(|| put(ed, from.at + length, from.row, None)),
        selection: Some(BTreeSet::new()),
        ..done
    }
}
