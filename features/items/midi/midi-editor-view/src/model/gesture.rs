//! Every press, drag, click and key in the editor, as the one `midi-item`
//! action it asks for (and the selection after, which is the editor's own).
//!
//! The view says where the pointer is in the document's units ([`At`]:
//! a tick and a pitch, or a lane's value) and what was under it ([`Hit`]);
//! [`press`] decides what was grabbed, [`release`] what letting go asks
//! for. Nothing is sent while the pointer moves: one gesture, one action,
//! one undo step. While it moves, the view draws what [`release`] would
//! send, applied by the contract's own rule (a preview).
//!
//! The editor limits a drag so it's never refused (no note before the
//! content, no pitch past 0 or 127), as the contract asks of a view that
//! wants a clamp; a key that would go past them is sent, and refused.

use std::collections::BTreeSet;

use item::ItemId;
use midi_item::{Body, CurveShape, Event, EventId, Lane, MidiItem, MidiItemAction, NewEvent, NewNote, Note, NoteId, TICKS_PER_QUARTER};
use midi_selection::{Likeness, MidiSelection, Pick, SelectionAction};

use super::camera::Camera;
use super::grid;

/// The velocity a drawn note gets.
pub const VELOCITY: u8 = 100;
/// How close to a note's end a press takes hold of that edge, pixels.
pub const EDGE_PX: f64 = 5.0;
/// How close to a stem or a lane's point a press takes hold of it, pixels.
pub const NEAR_PX: f64 = 6.0;
/// Ids a person's editor gives new notes and events count up from their
/// base, each base this wide: two people adding at once never pick one id.
pub const ID_SPAN: u64 = 1 << 32;

/// The modifiers held.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mods {
    /// No snap while dragging; add to the selection on a click.
    pub shift: bool,
    /// Toggle a note in or out of the selection; copy while dragging.
    pub ctrl: bool,
    /// Copy while dragging a note; draw a note on empty space.
    pub alt: bool,
}

/// Where the pointer is over the roll: a content tick and a pitch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct At {
    pub ticks: i64,
    pub pitch: u8,
}

/// Which edge of a note.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Start,
    End,
}

/// What's under the pointer in the roll.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    Body(NoteId),
    Edge(NoteId, Edge),
    Empty,
}

/// What's under `x`, `y` in the roll seen by `camera`: a note's body or,
/// within [`EDGE_PX`] (a third of a short note), its edge. The note drawn
/// last, on top, wins. The editor asks [`hit_with`] its pack's edges.
pub fn hit(content: &MidiItem, camera: &Camera, x: f64, y: f64) -> Hit {
    hit_with(content, camera, x, y, &|w, _| {
        let edge = EDGE_PX.min(w / 3.0);
        (edge, edge)
    })
}

/// [`hit`], with each note's edges as wide as `edges` says for a note `w`
/// by `h` pixels drawn: `(start, end)`, from the look's `editor.note` page
/// (its `@start` and `@end` hit areas).
pub fn hit_with(content: &MidiItem, camera: &Camera, x: f64, y: f64, edges: &dyn Fn(f64, f64) -> (f64, f64)) -> Hit {
    let Some(pitch) = camera.pitch_at(y) else { return Hit::Empty };
    for (id, note) in content.notes.iter().rev().filter(|(_, note)| note.pitch == pitch) {
        let (left, right) = (camera.x_of(note.start as f64), camera.x_of(note.end() as f64));
        if x < left || x > right {
            continue;
        }
        let (start, end) = edges(right - left, camera.row);
        return if x - left <= start {
            Hit::Edge(*id, Edge::Start)
        } else if right - x <= end {
            Hit::Edge(*id, Edge::End)
        } else {
            Hit::Body(*id)
        };
    }
    Hit::Empty
}

/// What a gesture is made against: the item, its content, the selection,
/// the grid and whether it snaps, and where this person's new ids start.
#[derive(Debug, Clone, Copy)]
pub struct Editing<'a> {
    pub item: ItemId,
    pub content: &'a MidiItem,
    pub selection: &'a BTreeSet<NoteId>,
    pub grid: i64,
    pub snap: bool,
    /// This person's id base (a multiple of [`ID_SPAN`]; 0 alone).
    pub ids: u64,
    /// Where the notes are, when the editor keeps an index of them: a
    /// marquee then reads only the notes it crosses (#899).
    pub index: Option<&'a super::index::NoteIndex>,
}

impl Editing<'_> {
    fn snapping(&self, mods: Mods) -> bool {
        self.snap && !mods.shift
    }

    fn note(&self, id: NoteId) -> Option<&Note> {
        self.content.notes.get(&id)
    }
}

/// What a press took hold of.
#[derive(Debug, Clone, PartialEq)]
pub enum Grab {
    /// Empty roll: a rectangle from `from`; with `add`, added to the selection.
    Marquee { from: At, add: bool },
    /// Empty roll with alt: a note from `start` on `pitch`, as long as the drag.
    Draw { start: i64, pitch: u8 },
    /// Notes by a body: moved (or copied) as the pointer moves from
    /// `from`, the grabbed note's start `anchor` kept on the grid. A click
    /// (no move) leaves `on_click` selected.
    Move {
        notes: Vec<NoteId>,
        from: At,
        anchor: i64,
        copy: bool,
        on_click: BTreeSet<NoteId>,
    },
    /// A note's edge, following the pointer; the other edge stays.
    Resize { note: NoteId, edge: Edge, start: i64, end: i64 },
    /// Stems in the velocity lane: the grabbed one's top follows the
    /// pointer from `base`; the others in `notes` move by as much.
    Velocity { notes: Vec<NoteId>, base: u8 },
    /// A point in a controller lane: it moves with the pointer from `from`.
    Point { event: EventId, from: i64, at: i64, value: i32 },
    /// Empty controller lane: a point where it's let go.
    NewPoint { channel: u8, lane: Lane },
}

/// The selection with `id` toggled in or out.
fn toggled(selection: &BTreeSet<NoteId>, id: NoteId) -> BTreeSet<NoteId> {
    let mut next = selection.clone();
    if !next.remove(&id) {
        next.insert(id);
    }
    next
}

/// What a press on the roll at `at` over `hit` takes hold of.
///
/// | Over | Plain | Shift | Ctrl | Alt |
/// |---|---|---|---|---|
/// | empty | marquee | marquee, added | marquee | draw a note |
/// | a note | move (click: select it only) | move, no snap (click: add it) | copy (click: toggle it) | copy |
/// | an edge | resize | resize, no snap | resize | resize |
pub fn press(ed: &Editing<'_>, hit: Hit, at: At, mods: Mods) -> Option<Grab> {
    Some(match hit {
        Hit::Empty if mods.alt => Grab::Draw {
            start: if ed.snapping(mods) {
                grid::floor(at.ticks, ed.grid)
            } else {
                at.ticks
            }
            .max(0),
            pitch: at.pitch,
        },
        Hit::Empty => Grab::Marquee { from: at, add: mods.shift },
        Hit::Body(id) => {
            let note = ed.note(id)?;
            let mut with: BTreeSet<NoteId> = ed.selection.clone();
            with.insert(id);
            let notes: BTreeSet<NoteId> = if ed.selection.contains(&id) || mods.ctrl || mods.shift {
                with.clone()
            } else {
                BTreeSet::from([id])
            };
            let on_click = if mods.ctrl {
                toggled(ed.selection, id)
            } else if mods.shift {
                with
            } else {
                BTreeSet::from([id])
            };
            Grab::Move {
                notes: notes.into_iter().collect(),
                from: at,
                anchor: note.start,
                copy: mods.alt || mods.ctrl,
                on_click,
            }
        }
        Hit::Edge(id, edge) => {
            let note = ed.note(id)?;
            Grab::Resize {
                note: id,
                edge,
                start: note.start,
                end: note.end(),
            }
        }
    })
}

/// What a gesture comes to: the action to send, if any, and the selection
/// after, if it changes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Done {
    pub action: Option<MidiItemAction>,
    pub selection: Option<BTreeSet<NoteId>>,
}

impl Done {
    fn sends(action: MidiItemAction, selection: Option<BTreeSet<NoteId>>) -> Done {
        Done {
            action: Some(action),
            selection,
        }
    }

    fn selects(selection: BTreeSet<NoteId>) -> Done {
        Done {
            action: None,
            selection: Some(selection),
        }
    }
}

/// The notes `action` selects, from what's selected now: the selection
/// contract's own rule (`midi-selection`), as a script's would be.
fn selecting(ed: &Editing<'_>, action: &SelectionAction) -> Done {
    let now = MidiSelection {
        item: Some(ed.item),
        notes: ed.selection.clone(),
        events: BTreeSet::new(),
    };
    match now.apply(ed.content, action) {
        Ok(next) => Done::selects(next.notes),
        Err(_) => Done::default(),
    }
}

/// A free note id in this person's span (`base`), past every one used
/// there: the ids after it are free too, for a run of copies.
pub fn fresh_notes(content: &MidiItem, base: u64) -> NoteId {
    let used = content
        .notes
        .keys()
        .map(|id| id.0)
        .filter(|id| (base..base.saturating_add(ID_SPAN)).contains(id))
        .max();
    NoteId(used.map_or(base + 1, |id| id + 1))
}

/// A free event id in this person's span (`base`).
pub fn fresh_event(content: &MidiItem, base: u64) -> EventId {
    let used = content
        .events
        .keys()
        .map(|id| id.0)
        .filter(|id| (base..base.saturating_add(ID_SPAN)).contains(id))
        .max();
    EventId(used.map_or(base + 1, |id| id + 1))
}

/// What letting go of `grab` at `at` asks for. `y_value` is the value the
/// pointer is at in a lane (a velocity, a controller's value), when the
/// grab is in one.
pub fn release(ed: &Editing<'_>, grab: &Grab, at: At, y_value: i32, mods: Mods) -> Done {
    let snapping = ed.snapping(mods);
    let item = ed.item;
    match grab {
        Grab::Marquee { from, add } => {
            if *from == at {
                // A click on empty space: nothing selected (shift: as it was).
                return Done::selects(if *add { ed.selection.clone() } else { BTreeSet::new() });
            }
            let (t0, t1) = (from.ticks.min(at.ticks), from.ticks.max(at.ticks));
            let (p0, p1) = (from.pitch.min(at.pitch), from.pitch.max(at.pitch));
            let inside: Vec<NoteId> = match ed.index {
                Some(index) => index.within((t0, t1), (p0, p1)).0,
                None => ed
                    .content
                    .notes
                    .iter()
                    .filter(|(_, note)| (p0..=p1).contains(&note.pitch) && note.start <= t1 && note.end() >= t0)
                    .map(|(id, _)| *id)
                    .collect(),
            };
            let mut selection = if *add { ed.selection.clone() } else { BTreeSet::new() };
            selection.extend(inside);
            Done::selects(selection)
        }
        Grab::Draw { start, pitch } => {
            let end = grid::snap(at.ticks, ed.grid, snapping);
            let shortest = if snapping { ed.grid } else { 1 };
            let length = (end - start).max(shortest);
            let id = fresh_notes(ed.content, ed.ids);
            let note = Note::new(*start, length, *pitch, VELOCITY);
            Done::sends(
                MidiItemAction::AddNotes {
                    id: item,
                    notes: vec![NewNote { id, note }],
                },
                Some(BTreeSet::from([id])),
            )
        }
        Grab::Move {
            notes,
            from,
            anchor,
            copy,
            on_click,
        } => {
            let moved: Vec<&Note> = notes.iter().filter_map(|id| ed.note(*id)).collect();
            let mut ticks = at.ticks - from.ticks;
            if snapping {
                ticks = grid::nearest(anchor + ticks, ed.grid) - anchor;
            }
            // Never before the content, never off the keyboard.
            let earliest = moved.iter().map(|note| note.start).min().unwrap_or(0);
            ticks = ticks.max(-earliest);
            let (low, high) = moved.iter().fold((127i32, 0i32), |(low, high), note| {
                (low.min(i32::from(note.pitch)), high.max(i32::from(note.pitch)))
            });
            let semitones = (i32::from(at.pitch) - i32::from(from.pitch)).clamp(-low, 127 - high);
            if ticks == 0 && semitones == 0 {
                return Done::selects(on_click.clone());
            }
            if *copy {
                let first = fresh_notes(ed.content, ed.ids);
                let copies = (0..notes.len() as u64).map(|n| NoteId(first.0 + n)).collect();
                Done::sends(
                    MidiItemAction::CopyNotes {
                        id: item,
                        notes: notes.clone().into(),
                        ticks,
                        semitones,
                        first,
                    },
                    Some(copies),
                )
            } else {
                Done::sends(
                    MidiItemAction::MoveNotes {
                        id: item,
                        notes: notes.clone().into(),
                        ticks,
                        semitones,
                    },
                    Some(notes.iter().copied().collect()),
                )
            }
        }
        Grab::Resize { note, edge, start, end } => {
            let to = grid::snap(at.ticks, ed.grid, snapping);
            let (s, e) = match edge {
                Edge::Start => (to.clamp(0, end - 1), *end),
                Edge::End => (*start, to.max(start + 1)),
            };
            let selection = (!ed.selection.contains(note)).then(|| BTreeSet::from([*note]));
            if (s, e) == (*start, *end) {
                return Done { action: None, selection };
            }
            Done::sends(
                MidiItemAction::ResizeNote {
                    id: item,
                    note: *note,
                    start: s,
                    length: e - s,
                },
                selection,
            )
        }
        Grab::Velocity { notes, base } => {
            let velocity = y_value.clamp(1, 127);
            if velocity == i32::from(*base) {
                return Done::default();
            }
            Done::sends(
                match notes.as_slice() {
                    [_] => MidiItemAction::SetVelocity {
                        id: item,
                        notes: notes.clone().into(),
                        velocity: velocity as u8,
                    },
                    _ => MidiItemAction::NudgeVelocity {
                        id: item,
                        notes: notes.clone().into(),
                        by: velocity - i32::from(*base),
                    },
                },
                None,
            )
        }
        Grab::Point {
            event,
            from,
            at: was,
            value,
        } => {
            let Some(old) = ed.content.events.get(event) else {
                return Done::default();
            };
            let Body::Channel { channel, message, shape } = old.body.clone() else {
                return Done::default();
            };
            let moved = grid::snap(was + at.ticks - from, ed.grid, snapping).max(0);
            let Some(message) = message.lane().message(y_value) else {
                return Done::default();
            };
            if moved == *was && message.value() == *value {
                return Done::default();
            }
            Done::sends(
                MidiItemAction::SetEvent {
                    id: item,
                    event: *event,
                    value: Event {
                        at: moved,
                        body: Body::Channel { channel, message, shape },
                    },
                },
                None,
            )
        }
        Grab::NewPoint { channel, lane } => {
            let Some(message) = lane.message(y_value) else {
                return Done::default();
            };
            let at = grid::snap(at.ticks, ed.grid, snapping).max(0);
            let event = Event {
                at,
                body: Body::Channel {
                    channel: *channel,
                    message,
                    shape: CurveShape::Square,
                },
            };
            Done::sends(
                MidiItemAction::AddEvents {
                    id: item,
                    events: vec![NewEvent {
                        id: fresh_event(ed.content, ed.ids),
                        event,
                    }],
                },
                None,
            )
        }
    }
}

/// A double-click in the roll: on a note, it goes (old Studio's "erase
/// note"); on empty space, a note a grid cell long in the cell clicked.
pub fn double_click(ed: &Editing<'_>, hit: Hit, at: At, mods: Mods) -> Done {
    match hit {
        // Shift: every note on its pitch selected, by the selection
        // contract's "similar" (what a script sends too).
        Hit::Body(id) | Hit::Edge(id, _) if mods.shift => selecting(
            ed,
            &SelectionAction::SelectSimilar {
                item: ed.item,
                to: id,
                by: vec![Likeness::Pitch],
                bar: 4 * TICKS_PER_QUARTER,
                how: Pick::Only,
            },
        ),
        Hit::Body(id) | Hit::Edge(id, _) => Done::sends(
            MidiItemAction::RemoveNotes {
                id: ed.item,
                notes: vec![id].into(),
            },
            Some(BTreeSet::new()),
        ),
        Hit::Empty => {
            let start = if ed.snapping(mods) {
                grid::floor(at.ticks, ed.grid)
            } else {
                at.ticks
            }
            .max(0);
            let id = fresh_notes(ed.content, ed.ids);
            let note = Note::new(start, ed.grid.max(1), at.pitch, VELOCITY);
            Done::sends(
                MidiItemAction::AddNotes {
                    id: ed.item,
                    notes: vec![NewNote { id, note }],
                },
                Some(BTreeSet::from([id])),
            )
        }
    }
}

/// A double-click on a controller lane's point: it goes.
pub fn remove_point(item: ItemId, event: EventId) -> MidiItemAction {
    MidiItemAction::RemoveEvents {
        id: item,
        events: vec![event],
    }
}

/// A click on a key: every note on that row selected (old Studio's
/// "select row"); with shift, added.
pub fn select_row(ed: &Editing<'_>, pitch: u8, mods: Mods) -> Done {
    let mut selection = if mods.shift { ed.selection.clone() } else { BTreeSet::new() };
    selection.extend(ed.content.notes.iter().filter(|(_, note)| note.pitch == pitch).map(|(id, _)| *id));
    Done::selects(selection)
}

/// What key `name` (`"Delete"`, `"ArrowUp"`, `"q"`, `"#"`) asks of the
/// selected notes.
///
/// | Key | Does |
/// |---|---|
/// | Delete, Backspace | remove them |
/// | ↑ ↓ (shift: an octave) | transpose by a semitone |
/// | ← → | move by a grid cell (never before the content) |
/// | ctrl+D | copy them to right after themselves (a grid cell on, at least) |
/// | Q | quantize their starts to the grid |
/// | M | mute them, or unmute if every one is muted |
/// | # / B | write them with sharps / with flats |
/// | N | let the spelling rule write them again |
/// | ctrl+A | select every note |
/// | ctrl+I | select every note that wasn't, and none that was |
/// | Escape | select none |
pub fn key(ed: &Editing<'_>, name: &str, mods: Mods) -> Done {
    let item = ed.item;
    let notes: Vec<NoteId> = ed
        .selection
        .iter()
        .copied()
        .filter(|id| ed.content.notes.contains_key(id))
        .collect();
    let selected = || -> Vec<&Note> { notes.iter().filter_map(|id| ed.note(*id)).collect() };
    let lower = name.to_ascii_lowercase();
    if lower == "a" && mods.ctrl {
        return Done::selects(ed.content.notes.keys().copied().collect());
    }
    if name == "Escape" {
        return Done::selects(BTreeSet::new());
    }
    if lower == "i" && mods.ctrl {
        return selecting(ed, &SelectionAction::InvertSelection { item });
    }
    if notes.is_empty() {
        return Done::default();
    }
    let action = match lower.as_str() {
        "delete" | "backspace" => {
            return Done::sends(
                MidiItemAction::RemoveNotes {
                    id: item,
                    notes: notes.into(),
                },
                Some(BTreeSet::new()),
            );
        }
        "arrowup" | "arrowdown" => {
            let by = if mods.shift { 12 } else { 1 };
            MidiItemAction::TransposeNotes {
                id: item,
                notes: notes.into(),
                semitones: if lower == "arrowup" { by } else { -by },
            }
        }
        "arrowleft" | "arrowright" => {
            let earliest = selected().iter().map(|note| note.start).min().unwrap_or(0);
            let ticks = if lower == "arrowleft" { -ed.grid.min(earliest) } else { ed.grid };
            if ticks == 0 {
                return Done::default();
            }
            MidiItemAction::MoveNotes {
                id: item,
                notes: notes.into(),
                ticks,
                semitones: 0,
            }
        }
        "d" if mods.ctrl => {
            let start = selected().iter().map(|note| note.start).min().unwrap_or(0);
            let end = selected().iter().map(|note| note.end()).max().unwrap_or(0);
            let span = grid::nearest(end - start, ed.grid).max(ed.grid);
            let first = fresh_notes(ed.content, ed.ids);
            let copies = (0..notes.len() as u64).map(|n| NoteId(first.0 + n)).collect();
            return Done::sends(
                MidiItemAction::CopyNotes {
                    id: item,
                    notes: notes.into(),
                    ticks: span,
                    semitones: 0,
                    first,
                },
                Some(copies),
            );
        }
        "q" if !mods.ctrl => MidiItemAction::Quantize {
            id: item,
            notes: notes.into(),
            grid: ed.grid,
            offset: 0,
            strength: 1.0,
            ends: false,
        },
        "m" if !mods.ctrl => {
            let muted = !selected().iter().all(|note| note.muted);
            MidiItemAction::SetNotesMuted {
                id: item,
                notes: notes.into(),
                muted,
            }
        }
        "#" => MidiItemAction::RespellNotes {
            id: item,
            notes: notes.into(),
            sharps: true,
        },
        "b" if !mods.ctrl => MidiItemAction::RespellNotes {
            id: item,
            notes: notes.into(),
            sharps: false,
        },
        "n" if !mods.ctrl => MidiItemAction::ClearNoteSpelling {
            id: item,
            notes: notes.into(),
        },
        _ => return Done::default(),
    };
    Done::sends(action, None)
}

/// What [`release`] would leave if let go now: the content with its action
/// applied by the contract's rule, for drawing while the pointer moves.
/// `None` when it changes nothing or would be refused.
pub fn preview(ed: &Editing<'_>, grab: &Grab, at: At, y_value: i32, mods: Mods) -> Option<MidiItem> {
    let action = release(ed, grab, at, y_value, mods).action?;
    ed.content.apply(&action).ok()
}
