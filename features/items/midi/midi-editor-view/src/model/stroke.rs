//! What a tool drawn over the roll goes over (#840, #836): the notes a
//! stroke touches, the cells it paints, the line it cuts along, what a
//! lasso holds. A stroke is every point the pointer was at, in the roll's
//! units with their fractions: ticks across, and the pitch line up (60.5 is
//! the middle of 60's row).

use std::collections::BTreeSet;

use midi_editor::MidiTool;
use midi_item::filter::Target;
use midi_item::tools::Scale;
use midi_item::{MidiItem, MidiItemAction, NewNote, Note, NoteId};
use midi_selection::{Pick, SelectionAction};

use super::gesture::{Done, Editing, VELOCITY, fresh_notes, selecting};
use super::grid;

/// A place in the roll: ticks, and the pitch line.
pub type Dot = (f64, f64);

/// How much louder a note gets a row it's dragged up.
const LOUDER_A_ROW: f64 = 4.0;

/// The pitch whose row a pitch line is in.
#[must_use]
pub fn pitch_of(line: f64) -> u8 {
    line.floor().clamp(0.0, 127.0) as u8
}

fn box_of(note: &Note) -> (Dot, Dot) {
    let pitch = f64::from(note.pitch);
    ((note.start as f64, pitch), (note.end() as f64, pitch + 1.0))
}

/// Whether the line from `a` to `b` meets the box from `low` to `high`.
fn meets(a: Dot, b: Dot, (low, high): (Dot, Dot)) -> bool {
    let (mut enters, mut leaves) = (0.0f64, 1.0f64);
    for (from, to, low, high) in [(a.0, b.0, low.0, high.0), (a.1, b.1, low.1, high.1)] {
        let along = to - from;
        if along.abs() < f64::EPSILON {
            if from < low || from >= high {
                return false;
            }
            continue;
        }
        let (one, two) = ((low - from) / along, (high - from) / along);
        enters = enters.max(one.min(two));
        leaves = leaves.min(one.max(two));
    }
    enters <= leaves
}

/// The notes `path` goes over, in id order.
#[must_use]
pub fn touched(content: &MidiItem, path: &[Dot]) -> Vec<NoteId> {
    let Some(first) = path.first() else { return Vec::new() };
    let (low, high) = path.iter().fold((*first, *first), |(low, high), at| {
        ((low.0.min(at.0), low.1.min(at.1)), (high.0.max(at.0), high.1.max(at.1)))
    });
    let near = |((left, bottom), (right, top)): (Dot, Dot)| left <= high.0 && right >= low.0 && bottom <= high.1 && top >= low.1;
    content
        .notes
        .iter()
        .filter(|(_, note)| {
            let note = box_of(note);
            near(note) && (path.len() == 1 && meets(*first, *first, note) || path.windows(2).any(|line| meets(line[0], line[1], note)))
        })
        .map(|(id, _)| *id)
        .collect()
}

/// Whether `at` is inside the shape `path` closes.
fn holds(path: &[Dot], at: Dot) -> bool {
    let mut inside = false;
    for (n, a) in path.iter().enumerate() {
        let b = path[(n + 1) % path.len()];
        if (a.1 > at.1) != (b.1 > at.1) && at.0 < (b.0 - a.0) * (at.1 - a.1) / (b.1 - a.1) + a.0 {
            inside = !inside;
        }
    }
    inside
}

/// The notes a lasso holds or crosses.
#[must_use]
pub fn lassoed(content: &MidiItem, path: &[Dot]) -> Vec<NoteId> {
    let mut found: BTreeSet<NoteId> = touched(content, path).into_iter().collect();
    found.extend(
        content
            .notes
            .iter()
            .filter(|(_, note)| {
                let ((left, bottom), (right, _)) = box_of(note);
                holds(path, (f64::midpoint(left, right), bottom + 0.5))
            })
            .map(|(id, _)| *id),
    );
    found.into_iter().collect()
}

/// `pitch`, or the nearest in the scale drawn notes are kept to.
#[must_use]
pub fn kept_to(scale: Option<&Scale>, pitch: u8) -> u8 {
    let Some(scale) = scale else { return pitch };
    (0..12)
        .flat_map(|away| [i32::from(pitch) - away, i32::from(pitch) + away])
        .find(|near| (0..128).contains(near) && scale.contains(*near))
        .map_or(pitch, |near| near as u8)
}

/// The grid cells `path` goes through: where each starts, and its pitch.
fn cells(path: &[Dot], cell: i64, scale: Option<&Scale>) -> BTreeSet<(i64, u8)> {
    let at = |(ticks, line): Dot| (grid::floor(ticks.floor() as i64, cell), kept_to(scale, pitch_of(line)));
    let mut found: BTreeSet<(i64, u8)> = path.iter().filter(|at| at.0 >= 0.0).map(|dot| at(*dot)).collect();
    for line in path.windows(2) {
        // A quick stroke's points are cells apart: one looked at a cell.
        let steps = ((line[1].0 - line[0].0).abs() / cell.max(1) as f64).ceil().min(4096.0) as i64;
        for n in 1..steps {
            let along = n as f64 / steps as f64;
            let dot = (
                line[0].0 + (line[1].0 - line[0].0) * along,
                line[0].1 + (line[1].1 - line[0].1) * along,
            );
            if dot.0 >= 0.0 {
                found.insert(at(dot));
            }
        }
    }
    found
}

/// The note right after `id` on its pitch and channel.
fn next_on_its_pitch(content: &MidiItem, id: NoteId) -> Option<NoteId> {
    let note = content.notes.get(&id)?;
    content
        .notes
        .iter()
        .filter(|(other, next)| **other != id && (next.pitch, next.channel) == (note.pitch, note.channel) && next.start >= note.start)
        .min_by_key(|(other, next)| (next.start, **other))
        .map(|(other, _)| *other)
}

/// What letting go of a stroke of `tool` asks for: one edit, or a selection.
#[must_use]
pub fn release(ed: &Editing<'_>, tool: MidiTool, path: &[Dot], (add, snapping): (bool, bool)) -> Done {
    let (id, content) = (ed.item, ed.content);
    let Some(first) = path.first() else { return Done::default() };
    let on = || touched(content, path);
    let sends = |action| Done::sends(action, None);
    match tool {
        MidiTool::Pointer | MidiTool::Draw => Done::default(),
        MidiTool::Paint => {
            let scale = ed.drawn_scale();
            let cell = ed.view.grid.max(1);
            let there = |start: i64, pitch: u8| {
                content
                    .notes
                    .values()
                    .any(|note| note.pitch == pitch && note.start < start + cell && note.end() > start)
            };
            let first = fresh_notes(content, ed.ids);
            let notes: Vec<NewNote> = cells(path, cell, scale.as_ref())
                .into_iter()
                .filter(|(start, pitch)| !there(*start, *pitch))
                .enumerate()
                .map(|(n, (start, pitch))| NewNote {
                    id: NoteId(first.0 + n as u64),
                    note: Note::new(start, cell, pitch, VELOCITY),
                })
                .collect();
            if notes.is_empty() {
                return Done::default();
            }
            let painted = notes.iter().map(|note| note.id).collect();
            Done::sends(MidiItemAction::AddNotes { id, notes }, Some(painted))
        }
        MidiTool::Erase => match on() {
            notes if notes.is_empty() => Done::default(),
            notes => sends(MidiItemAction::RemoveNotes { id, notes: notes.into() }),
        },
        MidiTool::Mute => {
            let notes = on();
            let Some(muted) = notes.first().and_then(|id| content.notes.get(id)).map(|note| !note.muted) else {
                return Done::default();
            };
            sends(MidiItemAction::SetNotesMuted {
                id,
                notes: notes.into(),
                muted,
            })
        }
        MidiTool::Split => {
            let at = grid::snap(first.0.round() as i64, ed.view.grid, snapping);
            // A knife's line stands where it was pressed, as tall as the drag.
            let (low, high) = path
                .iter()
                .fold((first.1, first.1), |(low, high), (_, line)| (low.min(*line), high.max(*line)));
            let rows = pitch_of(low)..=pitch_of(high);
            let notes: Vec<NoteId> = content
                .notes
                .iter()
                .filter(|(_, note)| rows.contains(&note.pitch) && note.start < at && note.end() > at)
                .map(|(id, _)| *id)
                .collect();
            if notes.is_empty() {
                return Done::default();
            }
            sends(MidiItemAction::SplitNotesAt {
                id,
                notes: notes.into(),
                at: vec![at],
                first: fresh_notes(content, ed.ids),
            })
        }
        MidiTool::Glue => {
            let mut notes = on();
            if let [one] = notes.as_slice() {
                notes.extend(next_on_its_pitch(content, *one));
            }
            if notes.len() < 2 {
                return Done::default();
            }
            sends(MidiItemAction::GlueNotes {
                id,
                notes: Target::Notes(notes),
                max_gap: content.end().max(1),
            })
        }
        MidiTool::Loudness => {
            let Some(note) = touched(content, &[*first]).last().copied() else {
                return Done::default();
            };
            let last = path.last().unwrap_or(first);
            let by = ((last.1 - first.1) * LOUDER_A_ROW).round() as i32;
            if by == 0 {
                return Done::default();
            }
            let notes: Vec<NoteId> = if ed.selection.contains(&note) {
                ed.selection.iter().copied().collect()
            } else {
                vec![note]
            };
            sends(MidiItemAction::NudgeVelocity {
                id,
                notes: notes.into(),
                by,
            })
        }
        MidiTool::Lasso => selecting(
            ed,
            &SelectionAction::SelectNotes {
                item: id,
                notes: lassoed(content, path),
                how: if add { Pick::Add } else { Pick::Only },
            },
        ),
    }
}
