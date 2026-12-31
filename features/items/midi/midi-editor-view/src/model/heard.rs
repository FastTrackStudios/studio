//! What an edit is heard as (#850): the note taken hold of, drawn or moved at
//! the pitch it's on now, a key of the piano beside the roll, what's under
//! the pointer on the ruler. Always all that should sound at this moment, so
//! nothing has to be ended: what isn't here any more is let go of.

use std::collections::BTreeMap;

use item::ItemId;
use midi_audition::{HeardNote, MOST_NOTES, MidiAuditionAction};
use midi_editor::MidiTool;
use midi_item::{MidiItem, Note, NoteId};
use midi_selection::SelectionAction;

use super::beside::Beside;
use super::cursor;
use super::gesture::{Editing, Grab, Key};
use super::pointer::{Dragging, Edit};

/// How long a note stepped or written with a key is heard, milliseconds.
pub const STEP_MS: u32 = 300;
/// How long a chord asked for is heard.
pub const CHORD_MS: u32 = 1_500;

/// All that sounds, by the item whose track plays it.
pub type Heard = BTreeMap<ItemId, Vec<HeardNote>>;

fn heard(note: &Note) -> HeardNote {
    HeardNote {
        pitch: note.pitch.min(127),
        velocity: note.velocity.clamp(1, 127),
        channel: note.channel.min(15),
    }
}

/// How hard a key pressed `across` its width (0 to 1) is struck: softly at
/// its root, hard at the end nearest the player.
fn struck(across: f64) -> u8 {
    (30.0 + 97.0 * across.clamp(0.0, 1.0)).round() as u8
}

/// The notes sounding on `ticks`, muted ones not.
#[must_use]
pub fn under(ed: &Editing<'_>, ticks: i64) -> Vec<NoteId> {
    let on = |id: &NoteId| {
        let note = ed.real().notes.get(id);
        note.is_some_and(|note| !note.muted && (note.start..note.end()).contains(&ticks))
    };
    match ed.index {
        Some(index) => index.within((ticks, ticks + 1), (0, 127)).0.into_iter().filter(on).collect(),
        None => ed.real().notes.keys().copied().filter(on).collect(),
    }
}

/// What a drag under way sounds; `preview` what letting go now would leave.
#[must_use]
pub fn dragged(ed: &Editing<'_>, beside: &Beside, drag: &Dragging, preview: Option<&MidiItem>) -> Heard {
    let was = ed.real();
    let left = preview.unwrap_or(was);
    // The notes a gesture made, in the order it made them.
    let made = || left.notes.iter().filter(|(id, _)| !was.notes.contains_key(id));
    let own = |id: NoteId| left.notes.get(&id).or_else(|| was.notes.get(&id)).map(|note| (Some(id), *note));
    let key = |line: u8| {
        let pitch = ed.rows.map_or(Some(line), |rows| rows.lines.pitch(line))?;
        Some((None, Note::new(0, 1, pitch, struck(drag.across))))
    };
    let notes: Vec<(Option<NoteId>, Note)> = match &drag.grab {
        Grab::Move {
            notes, from, anchor, copy, ..
        } => {
            let held = |id: &&NoteId| {
                let drawn = ed.content.notes.get(id);
                drawn.is_some_and(|note| note.start == *anchor && note.pitch == from.pitch)
            };
            let at = notes.iter().position(|id| held(&id));
            let copied = at.filter(|_| *copy).and_then(|at| made().nth(at)).map(|(_, note)| *note);
            let id = at.map(|at| notes[at]);
            id.and_then(|id| own(id).map(|(id, note)| (id, copied.unwrap_or(note))))
                .into_iter()
                .collect()
        }
        Grab::Resize { note, .. } => own(*note).into_iter().collect(),
        Grab::Draw { .. } => made().next().map(|(_, note)| (None, *note)).into_iter().collect(),
        // The one painted last.
        Grab::Stroke { tool: MidiTool::Paint, .. } => {
            let near = made().min_by_key(|(_, note)| (note.start - drag.at.ticks).abs());
            near.map(|(_, note)| (None, *note)).into_iter().collect()
        }
        Grab::Rows { .. } | Grab::NameRow { .. } => key(drag.at.pitch).into_iter().collect(),
        Grab::Scrub => under(ed, drag.at.ticks).into_iter().filter_map(own).collect(),
        _ => Vec::new(),
    };
    by_item(ed.item, beside, notes)
}

/// `notes`, each on its own item's track (one that's in none yet on
/// `front`'s).
fn by_item(front: ItemId, beside: &Beside, notes: Vec<(Option<NoteId>, Note)>) -> Heard {
    let mut all = Heard::new();
    for (id, note) in notes.into_iter().take(MOST_NOTES) {
        let item = id.and_then(|id| beside.own(id)).map_or(front, |(item, _)| item);
        let on = all.entry(item).or_default();
        let note = heard(&note);
        if !on.contains(&note) {
            on.push(note);
        }
    }
    all
}

/// What takes what sounded `before` to `now`: each item's notes that differ.
#[must_use]
pub fn changed(before: &Heard, now: &Heard) -> Vec<MidiAuditionAction> {
    let items = before.keys().chain(now.keys().filter(|item| !before.contains_key(item)));
    items
        .filter(|item| before.get(item) != now.get(item))
        .map(|item| MidiAuditionAction::HearNotes {
            item: *item,
            notes: now.get(item).cloned().unwrap_or_default(),
            ms: None,
        })
        .collect()
}

/// `notes` heard for a moment, by themselves.
#[must_use]
pub fn for_a_moment(ed: &Editing<'_>, beside: &Beside, notes: impl IntoIterator<Item = NoteId>, ms: u32) -> Vec<Edit> {
    let content = ed.real();
    let notes = notes.into_iter().filter_map(|id| Some((Some(id), *content.notes.get(&id)?)));
    sounded(by_item(ed.item, beside, notes.collect()), ms)
}

fn sounded(heard: Heard, ms: u32) -> Vec<Edit> {
    let ask = |(item, notes)| Edit::Hear(MidiAuditionAction::HearNotes { item, notes, ms: Some(ms) });
    heard.into_iter().map(ask).collect()
}

/// What `key` is heard as, `done` what it does: the chord asked for, the
/// notes the cursor came to, those written or put on another pitch.
#[must_use]
pub fn keyed(ed: &Editing<'_>, beside: &Beside, key: Key, done: &[Edit]) -> Vec<Edit> {
    if key == Key::Hear {
        let chosen: Vec<NoteId> = ed.selection.iter().copied().collect();
        let notes = if chosen.is_empty() {
            under(ed, cursor::here(ed).at)
        } else {
            chosen
        };
        return for_a_moment(ed, beside, notes, CHORD_MS);
    }
    if !ed.view.hears {
        return Vec::new();
    }
    let mut heard = Vec::new();
    for edit in done {
        match edit {
            Edit::Item(action) => heard.extend(stepped(ed, beside, action)),
            Edit::Select(SelectionAction::SelectNotes { notes, .. }) if matches!(key, Key::MoveCursor { .. }) => {
                heard.extend(for_a_moment(ed, beside, notes.iter().copied(), STEP_MS));
            }
            _ => {}
        }
    }
    heard
}

/// What a key's edit left is heard as: the notes it wrote, and those it put
/// on another pitch.
fn stepped(ed: &Editing<'_>, beside: &Beside, action: &midi_item::MidiItemAction) -> Vec<Edit> {
    use midi_item::MidiItemAction as A;
    if !matches!(action, A::AddNotes { .. } | A::TransposeNotes { .. } | A::MoveNotes { .. }) {
        return Vec::new();
    }
    let was = ed.real();
    let Ok(now) = was.apply(action) else { return Vec::new() };
    let new = now
        .notes
        .iter()
        .filter(|(id, note)| was.notes.get(id).is_none_or(|before| before.pitch != note.pitch));
    let notes = new.map(|(id, note)| (was.notes.contains_key(id).then_some(*id), *note));
    sounded(by_item(ed.item, beside, notes.collect()), STEP_MS)
}
