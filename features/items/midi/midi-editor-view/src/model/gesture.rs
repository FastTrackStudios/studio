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

use std::collections::{BTreeMap, BTreeSet};

use item::ItemId;
use key_bindings::CursorStep;
use midi_editor::{Asks, Dial, LANE_HEIGHTS, LaneDraw, MidiEditorAction, MidiTool, MidiView, ShownLane};
use midi_item::filter::{NoteFilter, Span, Target};
use midi_item::tools::Scale;
use midi_item::{EventId, MidiItem, MidiItemAction, NewNote, Note, NoteId, TICKS_PER_QUARTER};
use midi_selection::{Likeness, MidiSelection, Pick, SelectionAction};

use super::camera::Camera;
use super::mouse::{Does, MidiBindings, Place};
use super::rows::Folded;
use super::stroke::{self, Dot};
use super::{cursor, grid, step};
use super::{lane_draw, lanes};

/// The velocity a drawn note gets.
pub const VELOCITY: u8 = 100;
/// How close to a note's end a press takes hold of that edge, pixels.
pub const EDGE_PX: f64 = 5.0;
/// How close to a stem or a lane's point a press takes hold of it, pixels.
pub const NEAR_PX: f64 = 6.0;
/// Ids a person's editor gives new notes and events count up from their
/// base, each base this wide: two people adding at once never pick one id.
pub const ID_SPAN: u64 = 1 << 32;

/// The modifiers held (Cmd is Ctrl): what they do is the mouse map's
/// ([`super::mouse`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Mods {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

/// Whether a gesture puts what it moves on the grid (when the editor
/// snaps), or leaves it where the pointer is: the behaviour's (its
/// `_no_snap` twin), decided when it's pressed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Snap {
    #[default]
    Grid,
    Free,
}

impl Snap {
    /// How `does` snaps.
    #[must_use]
    pub fn of(does: Does) -> Snap {
        if does.free() { Snap::Free } else { Snap::Grid }
    }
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
    let edges = |w: f64, _: f64| {
        let edge = EDGE_PX.min(w / 3.0);
        (edge, edge)
    };
    hit_with(content, camera, (x, y), &edges, &|_| false)
}

/// [`hit`], with each note's edges as wide as `edges` says for a note `w`
/// by `h` pixels drawn: `(start, end)`, from the look's `editor.note` page
/// (its `@start` and `@end` hit areas); a note on a row of `marks` is as
/// wide as it's tall, round its start, and has no edges.
pub fn hit_with(
    content: &MidiItem,
    camera: &Camera,
    (x, y): (f64, f64),
    edges: &dyn Fn(f64, f64) -> (f64, f64),
    marks: &dyn Fn(u8) -> bool,
) -> Hit {
    let Some(pitch) = camera.pitch_at(y) else { return Hit::Empty };
    let mark = marks(pitch);
    for (id, note) in content.notes.iter().rev().filter(|(_, note)| note.pitch == pitch) {
        let (left, right) = (camera.x_of(note.start as f64), camera.x_of(note.end() as f64));
        if mark {
            if (x - left).abs() <= camera.row / 2.0 {
                return Hit::Body(*id);
            }
            continue;
        }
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
/// what its editor shows (the grid, whether it snaps, the tool, the panel
/// open), and where this person's new ids start.
#[derive(Debug, Clone, Copy)]
pub struct Editing<'a> {
    pub item: ItemId,
    /// Each note on the row it's drawn on: its pitch, unless `rows` says.
    pub content: &'a MidiItem,
    /// The rows, when they aren't a key each, and the item's own notes.
    pub rows: Option<Folded<'a>>,
    pub selection: &'a BTreeSet<NoteId>,
    /// The lanes' points selected.
    pub points: &'a BTreeSet<EventId>,
    /// The lanes shown.
    pub lanes: &'a [ShownLane],
    pub view: &'a MidiView,
    /// This person's id base (a multiple of [`ID_SPAN`]; 0 alone).
    pub ids: u64,
    /// Where the notes are, when the editor keeps an index of them: a
    /// marquee then reads only the notes it crosses (#899).
    pub index: Option<&'a super::index::NoteIndex>,
    /// What a gesture with which keys held does where: this person's
    /// mouse map.
    pub mouse: &'a MidiBindings,
    /// The ruler, for a key that goes by its bars and beats.
    pub measure: Option<&'a super::measure::Measure>,
}

impl Editing<'_> {
    fn snapping(&self, snap: Snap) -> bool {
        self.view.snap && snap == Snap::Grid
    }

    /// What a gesture on `place` with `mods` does, by this person's map.
    #[must_use]
    pub fn does(&self, place: Place, mods: Mods) -> Option<Does> {
        self.mouse.find(place, mods)
    }

    /// The scale drawn notes are kept to, when they are.
    pub(super) fn drawn_scale(&self) -> Option<Scale> {
        (self.view.dial(Dial::ScaleLock) > 0.0 && self.rows.is_none()).then(|| self.view.scale(self.content))
    }

    /// How many ticks later than the item's own the content's are.
    pub(super) fn ahead(&self) -> i64 {
        self.measure.map_or(0, super::measure::Measure::ticks_ahead)
    }

    fn note(&self, id: NoteId) -> Option<&Note> {
        self.content.notes.get(&id)
    }

    /// The item's own notes, whatever rows they're drawn on.
    #[must_use]
    pub fn real(&self) -> &MidiItem {
        self.rows.map_or(self.content, |rows| rows.real)
    }

    /// The top row: a gesture goes no higher.
    fn top(&self) -> i32 {
        self.rows.map_or(127, |rows| rows.lines.len() as i32 - 1)
    }

    /// What a gesture on the rows asks of the item's own notes.
    pub(super) fn settled(&self, done: Done) -> Done {
        match self.rows {
            Some(rows) => rows.done(self, done),
            None => done,
        }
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
    /// (no move) leaves `on_click` selected; `still`: the map binds no drag
    /// there, so a move is a click too.
    Move {
        notes: Vec<NoteId>,
        from: At,
        anchor: i64,
        copy: bool,
        still: bool,
        on_click: BTreeSet<NoteId>,
    },
    /// A note's edge, following the pointer; the other edge stays.
    Resize { note: NoteId, edge: Edge, start: i64, end: i64 },
    /// Stems in the velocity lane: the grabbed one's top follows the
    /// pointer from `base`; the others in `notes` move by as much.
    Velocity { notes: Vec<NoteId>, base: u8 },
    /// Points in a lane, moved as far as the pointer goes from where it was
    /// pressed; the one taken hold of (at `at`, holding `value`) kept on
    /// the grid.
    Points {
        shown: ShownLane,
        events: BTreeSet<EventId>,
        from: lane_draw::Mark,
        at: i64,
        value: f64,
    },
    /// Empty lane: a point where it's let go.
    NewPoint { shown: ShownLane },
    /// A lane drawn over.
    LaneStroke {
        shown: ShownLane,
        draw: LaneDraw,
        path: Vec<lane_draw::Mark>,
    },
    /// A lane's points over the time dragged, gone.
    LaneErase { shown: ShownLane, from: i64 },
    /// A box over a lane's points.
    LaneBox { shown: ShownLane, from: lane_draw::Mark },
    /// A lane's top edge: as tall as it's dragged from `height`.
    LaneSize { lane: usize, height: f64 },
    /// A tool drawn over the roll: everywhere it's been (`add`: what a
    /// lasso holds joins the selection).
    Stroke { tool: MidiTool, path: Vec<Dot>, add: bool },
    /// The ruler: the notes starting between here and where it's let go.
    Time { from: i64, add: bool },
    /// The ruler: what's under the pointer is heard; nothing changes.
    Scrub,
    /// The keys: every row from this one to where it's let go.
    Rows { from: u8, add: bool },
    /// A row's name, to put another's place.
    NameRow { from: u8 },
}

/// The selection with `id` toggled in or out.
fn toggled(selection: &BTreeSet<NoteId>, id: NoteId) -> BTreeSet<NoteId> {
    let mut next = selection.clone();
    if !next.remove(&id) {
        next.insert(id);
    }
    next
}

/// Where a note drawn from `at` starts, and its pitch: the grid cell's
/// start when snapping, the scale's note when drawing keeps to it.
#[must_use]
pub fn cell_at(ed: &Editing<'_>, at: At, on_grid: bool) -> (i64, u8) {
    let snap = if on_grid { Snap::Grid } else { Snap::Free };
    let start = if ed.snapping(snap) {
        grid::floor(at.ticks, ed.view.grid)
    } else {
        at.ticks
    };
    (start.max(0), stroke::kept_to(ed.drawn_scale().as_ref(), at.pitch))
}

/// What a press on the roll at `at` over `hit` takes hold of, and how it
/// snaps: the mouse map's behaviour there with `mods` (a note's drag and
/// its click are places of their own, so what's moved and what a click
/// leaves selected are each the map's). None when the map binds nothing.
pub fn press(ed: &Editing<'_>, hit: Hit, at: At, mods: Mods) -> Option<(Grab, Snap)> {
    match hit {
        Hit::Empty => {
            let does = ed.does(Place::Empty, mods)?;
            let snap = Snap::of(does);
            Some(match does {
                Does::DrawNote | Does::DrawNoteNoSnap => (
                    {
                        let (start, pitch) = cell_at(ed, at, !does.free());
                        Grab::Draw { start, pitch }
                    },
                    snap,
                ),
                Does::MarqueeAdd => (Grab::Marquee { from: at, add: true }, snap),
                _ => (Grab::Marquee { from: at, add: false }, snap),
            })
        }
        Hit::Body(id) => {
            let note = ed.note(id)?;
            let mut with: BTreeSet<NoteId> = ed.selection.clone();
            with.insert(id);
            let clicked = ed.does(Place::NoteClick, mods);
            let on_click = match clicked {
                Some(Does::ToggleNote) => toggled(ed.selection, id),
                Some(Does::AddNote) => with.clone(),
                Some(Does::SelectNote) => BTreeSet::from([id]),
                _ => ed.selection.clone(),
            };
            // A click that only selects it drags it alone (or the selection
            // it's in); one that adds or toggles drags the selection with it.
            let carried = ed.selection.contains(&id) || matches!(clicked, Some(Does::AddNote | Does::ToggleNote));
            let notes: BTreeSet<NoteId> = if carried { with } else { BTreeSet::from([id]) };
            let dragged = ed.does(Place::Note, mods);
            let copy = matches!(dragged, Some(Does::CopyNote | Does::CopyNoteNoSnap));
            let snap = dragged.map_or(Snap::Grid, Snap::of);
            Some((
                Grab::Move {
                    notes: notes.into_iter().collect(),
                    from: at,
                    anchor: note.start,
                    copy,
                    still: dragged.is_none(),
                    on_click,
                },
                snap,
            ))
        }
        Hit::Edge(id, edge) => {
            let does = ed.does(Place::NoteEdge, mods)?;
            let note = ed.note(id)?;
            Some((
                Grab::Resize {
                    note: id,
                    edge,
                    start: note.start,
                    end: note.end(),
                },
                Snap::of(does),
            ))
        }
    }
}

/// What a gesture comes to: the action to send, if any, and the selection
/// after, if it changes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Done {
    pub action: Option<MidiItemAction>,
    pub selection: Option<BTreeSet<NoteId>>,
    /// The lanes' points selected after, if that changes.
    pub points: Option<BTreeSet<EventId>>,
    /// What the editor shows after, if that changes.
    pub view: Option<MidiEditorAction>,
}

impl Done {
    pub(super) fn sends(action: MidiItemAction, selection: Option<BTreeSet<NoteId>>) -> Done {
        Done {
            action: Some(action),
            selection,
            ..Done::default()
        }
    }

    pub(super) fn selects(selection: BTreeSet<NoteId>) -> Done {
        Done {
            selection: Some(selection),
            ..Done::default()
        }
    }

    pub(super) fn shows(view: MidiEditorAction) -> Done {
        Done {
            view: Some(view),
            ..Done::default()
        }
    }
}

/// The notes `action` selects, from what's selected now: the selection
/// contract's own rule (`midi-selection`), as a script's would be.
pub(super) fn selecting(ed: &Editing<'_>, action: &SelectionAction) -> Done {
    let now = MidiSelection {
        item: Some(ed.item),
        notes: ed.selection.clone(),
        ..MidiSelection::default()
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

/// The notes `filter` holds for selected, or added.
fn select_where(ed: &Editing<'_>, filter: NoteFilter, add: bool) -> Done {
    let how = if add { Pick::Add } else { Pick::Only };
    selecting(
        ed,
        &SelectionAction::SelectWhere {
            item: ed.item,
            filter,
            how,
        },
    )
}

/// The panel's edit made and the panel put away, or its notes selected.
#[must_use]
pub fn apply_panel(ed: &Editing<'_>) -> Done {
    let notes: Vec<NoteId> = ed.selection.iter().copied().collect();
    // A panel's pitches are the notes' own.
    let own = Editing {
        content: ed.real(),
        rows: None,
        index: None,
        ..*ed
    };
    match ed.view.asks(ed.item, own.content, &notes) {
        Asks::Nothing => Done::default(),
        Asks::Select(filter) => select_where(&own, filter, false),
        Asks::Edit(action) => Done {
            view: Some(MidiEditorAction::SetMidiPanel { panel: None }),
            ..Done::sends(action, None)
        },
    }
}

/// What letting go of `grab` at `at` asks for. `y_value` is the value the
/// pointer is at in a lane (a velocity, a controller's value), when the
/// grab is in one; `snap` how its press said it snaps.
pub fn release(ed: &Editing<'_>, grab: &Grab, at: At, y_value: f64, snap: Snap) -> Done {
    ed.settled(let_go(ed, grab, at, y_value, snap))
}

/// [`release`], on the rows.
fn let_go(ed: &Editing<'_>, grab: &Grab, at: At, y_value: f64, snap: Snap) -> Done {
    let snapping = ed.snapping(snap);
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
        // Heard while it lasted ([`super::heard`]).
        Grab::Scrub => Done::default(),
        Grab::Stroke { tool, path, add } => stroke::release(ed, *tool, path, (*add, snapping)),
        Grab::Time { from, add } => {
            let ends = [*from, at.ticks].map(|ticks| grid::snap(ticks, ed.view.grid, snapping));
            let (low, high) = (ends[0].min(ends[1]), ends[0].max(ends[1]));
            if low == high {
                return Done::default();
            }
            let filter = NoteFilter {
                // The line it ends on starts the next bar's notes, not these.
                time: Some(Span { low, high: high - 1 }),
                ..NoteFilter::default()
            };
            select_where(ed, filter, *add)
        }
        Grab::Rows { from, add } => {
            let filter = NoteFilter {
                pitches: Some(((*from).min(at.pitch)..=(*from).max(at.pitch)).collect()),
                ..NoteFilter::default()
            };
            select_where(ed, filter, *add)
        }
        Grab::Draw { start, pitch } => {
            let end = grid::snap(at.ticks, ed.view.grid, snapping);
            let shortest = if snapping { ed.view.grid } else { 1 };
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
        Grab::Move { still: true, on_click, .. } => Done::selects(on_click.clone()),
        Grab::Move {
            notes,
            from,
            anchor,
            copy,
            on_click,
            ..
        } => {
            let moved: Vec<&Note> = notes.iter().filter_map(|id| ed.note(*id)).collect();
            let mut ticks = at.ticks - from.ticks;
            if snapping {
                ticks = grid::nearest(anchor + ticks, ed.view.grid) - anchor;
            }
            // Never before the content, never off the keyboard.
            let earliest = moved.iter().map(|note| note.start).min().unwrap_or(0);
            ticks = ticks.max(-earliest);
            let (low, high) = moved.iter().fold((127i32, 0i32), |(low, high), note| {
                (low.min(i32::from(note.pitch)), high.max(i32::from(note.pitch)))
            });
            let semitones = (i32::from(at.pitch) - i32::from(from.pitch)).clamp(-low, (ed.top() - high).max(-low));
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
            let to = grid::snap(at.ticks, ed.view.grid, snapping);
            let (s, e) = match edge {
                Edge::Start => (to.clamp(0, end - 1), *end),
                Edge::End => (*start, to.max(start + 1)),
            };
            let selection = (!ed.selection.contains(note)).then(|| BTreeSet::from([*note]));
            if (s, e) == (*start, *end) {
                return Done {
                    selection,
                    ..Done::default()
                };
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
            let velocity = (y_value as i32).clamp(1, 127);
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
        Grab::Points { .. } | Grab::NewPoint { .. } | Grab::LaneStroke { .. } | Grab::LaneErase { .. } | Grab::LaneBox { .. } => {
            lane_draw::release(ed, grab, at, y_value, snapping)
        }
        // The note map's, not the item's: `pointer::Scene::release`.
        Grab::NameRow { .. } => Done::default(),
        Grab::LaneSize { lane, height } => {
            let mut lanes = ed.lanes.to_vec();
            let Some(shown) = lanes.get_mut(*lane) else {
                return Done::default();
            };
            // The top pulled up is taller.
            shown.height = (height - y_value).round().clamp(LANE_HEIGHTS.0, LANE_HEIGHTS.1);
            Done::shows(MidiEditorAction::SetMidiLanes { lanes: Some(lanes) })
        }
    }
}

/// A double-click in the roll, as the mouse map says: on a note, it goes
/// (old Studio's "erase note") or every note on its pitch is selected (the
/// selection contract's "similar", what a script sends too); on empty
/// space, a note a grid cell long in the cell clicked.
pub fn double_click(ed: &Editing<'_>, hit: Hit, at: At, mods: Mods) -> Done {
    match hit {
        Hit::Body(id) | Hit::Edge(id, _) => match ed.does(Place::NoteDoubleClick, mods) {
            Some(Does::SelectSimilar) => selecting(
                ed,
                &SelectionAction::SelectSimilar {
                    item: ed.item,
                    to: id,
                    by: vec![Likeness::Pitch],
                    bar: 4 * TICKS_PER_QUARTER,
                    how: Pick::Only,
                },
            ),
            Some(Does::EraseNote) => Done::sends(
                MidiItemAction::RemoveNotes {
                    id: ed.item,
                    notes: vec![id].into(),
                },
                Some(BTreeSet::new()),
            ),
            _ => Done::default(),
        },
        Hit::Empty => {
            let Some(does) = ed.does(Place::EmptyDoubleClick, mods) else {
                return Done::default();
            };
            let (start, pitch) = cell_at(ed, at, !does.free());
            let id = fresh_notes(ed.content, ed.ids);
            let note = Note::new(start, ed.view.grid.max(1), pitch, VELOCITY);
            ed.settled(Done::sends(
                MidiItemAction::AddNotes {
                    id: ed.item,
                    notes: vec![NewNote { id, note }],
                },
                Some(BTreeSet::from([id])),
            ))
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

/// A press on a key: every note on that row selected (old Studio's
/// "select row"), or added, as the mouse map says; dragged, every row it
/// goes to.
pub fn press_key(ed: &Editing<'_>, pitch: u8, mods: Mods) -> Option<Grab> {
    match ed.does(Place::Keys, mods)? {
        Does::AddRow => Some(Grab::Rows { from: pitch, add: true }),
        Does::SelectRow => Some(Grab::Rows { from: pitch, add: false }),
        _ => None,
    }
}

/// A press on the ruler: the time it's dragged over, selected or added, or
/// heard.
pub fn press_ruler(ed: &Editing<'_>, ticks: i64, mods: Mods) -> Option<Grab> {
    match ed.does(Place::Ruler, mods)? {
        Does::AddTime => Some(Grab::Time { from: ticks, add: true }),
        Does::SelectTime => Some(Grab::Time { from: ticks, add: false }),
        Does::Scrub => Some(Grab::Scrub),
        _ => None,
    }
}

/// What a key asks of the editor: the keymap's MIDI commands
/// (`command.midi_*`), as the window resolves them ([`key`]). The editor
/// decides no key itself: which key asks for which is the keymap's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// Every note selected.
    SelectAll,
    /// Every note that wasn't selected, and none that was.
    InvertSelection,
    /// No note selected.
    SelectNone,
    /// The selected notes removed.
    Delete,
    /// The selected notes this many semitones up (down below zero).
    Transpose(i32),
    /// The selected notes this many grid cells later (earlier below zero),
    /// never before the content.
    Nudge(i32),
    /// The selected notes copied to right after themselves (a grid cell on, at least).
    Duplicate,
    /// The selected notes' starts on the grid.
    Quantize,
    /// The selected notes muted, or unmuted if every one is muted.
    ToggleMute,
    /// The selected notes written again.
    Spell(Spell),
    /// The panel open does what it shows.
    ApplyPanel,
    /// The edit cursor `by` steps on, selecting what it passes with `extend`.
    MoveCursor { to: CursorStep, by: i32, extend: bool },
    /// A note at the cursor, a grid cell long, and the cursor after it.
    Insert,
    /// The cursor a grid cell on, nothing written.
    Rest,
    /// The notes that end at the cursor a grid cell longer.
    Tie,
    /// The last step input wrote taken back.
    StepBack,
    /// The selected notes (every note with none) back where they were
    /// played, when they were recorded to the grid.
    AsPlayed,
    /// The selected notes this many grid cells longer (shorter below zero).
    Lengthen(i32),
    /// The selected notes this much louder (softer below zero).
    Louder(i32),
    /// The selected notes heard, or those under the cursor.
    Hear,
    /// The item edited where it lies in the arrangement, or no longer.
    Inline,
}

/// How [`Key::Spell`] writes the notes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spell {
    Sharps,
    Flats,
    /// As the key's spelling rule writes them.
    ByRule,
}

/// What `key` asks of the selected notes: its action, and the selection after.
pub fn key(ed: &Editing<'_>, key: Key) -> Done {
    let item = ed.item;
    let notes: Vec<NoteId> = ed
        .selection
        .iter()
        .copied()
        .filter(|id| ed.content.notes.contains_key(id))
        .collect();
    let selected = || -> Vec<&Note> { notes.iter().filter_map(|id| ed.note(*id)).collect() };
    match key {
        Key::SelectAll => return Done::selects(ed.content.notes.keys().copied().collect()),
        Key::ApplyPanel => return apply_panel(ed),
        Key::MoveCursor { to, by, extend } => return cursor::moved(ed, to, by, extend),
        Key::Insert => return cursor::written(ed),
        Key::Rest => return step::rested(ed),
        Key::Tie => return step::tied(ed),
        Key::StepBack => return step::back(ed),
        Key::Delete if ed.view.step && notes.is_empty() && ed.points.is_empty() => return step::back(ed),
        Key::AsPlayed => {
            let all = || ed.content.notes.keys().copied().collect();
            return Done::sends(
                MidiItemAction::RestorePlayed {
                    id: item,
                    notes: Target::Notes(if notes.is_empty() { all() } else { notes }),
                },
                None,
            );
        }
        // Heard, not done ([`super::heard`]).
        Key::Hear => return Done::default(),
        Key::Inline => {
            let item = (ed.view.inlined() != Some(item)).then_some(item);
            return Done::shows(MidiEditorAction::EditMidiInline { item });
        }
        // Escape: the panel's preview first, the selection next, and with
        // neither an item edited in the arrangement is left.
        Key::SelectNone if ed.view.panel.is_some() => return Done::shows(MidiEditorAction::SetMidiPanel { panel: None }),
        Key::SelectNone if ed.selection.is_empty() && ed.points.is_empty() && ed.view.inlined() == Some(item) => {
            return Done::shows(MidiEditorAction::EditMidiInline { item: None });
        }
        Key::SelectNone => return Done::selects(BTreeSet::new()),
        Key::InvertSelection => return selecting(ed, &SelectionAction::InvertSelection { item }),
        // With points selected, a key is theirs.
        Key::Delete | Key::Transpose(_) | Key::Nudge(_) if !ed.points.is_empty() => return key_on_points(ed, key),
        // With nothing selected, the arrows are the cursor's.
        Key::Nudge(cells) if notes.is_empty() => return cursor::moved(ed, CursorStep::Grid, cells, false),
        Key::Transpose(rows) if notes.is_empty() => return cursor::moved(ed, CursorStep::Row, rows, false),
        _ if notes.is_empty() => return Done::default(),
        _ => {}
    }
    let action = match key {
        Key::Delete => {
            return Done::sends(
                MidiItemAction::RemoveNotes {
                    id: item,
                    notes: notes.into(),
                },
                Some(BTreeSet::new()),
            );
        }
        Key::Transpose(semitones) => MidiItemAction::TransposeNotes {
            id: item,
            notes: notes.into(),
            semitones,
        },
        Key::Nudge(cells) => {
            let earliest = selected().iter().map(|note| note.start).min().unwrap_or(0);
            let ticks = (i64::from(cells) * ed.view.grid).max(-earliest);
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
        Key::Duplicate => {
            let start = selected().iter().map(|note| note.start).min().unwrap_or(0);
            let end = selected().iter().map(|note| note.end()).max().unwrap_or(0);
            let span = grid::nearest(end - start, ed.view.grid).max(ed.view.grid);
            let first = fresh_notes(ed.content, ed.ids);
            let copies = (0..notes.len() as u64).map(|n| NoteId(first.0 + n)).collect();
            return ed.settled(Done::sends(
                MidiItemAction::CopyNotes {
                    id: item,
                    notes: notes.into(),
                    ticks: span,
                    semitones: 0,
                    first,
                },
                Some(copies),
            ));
        }
        Key::Quantize => MidiItemAction::Quantize {
            id: item,
            notes: notes.into(),
            grid: ed.view.grid,
            offset: 0,
            strength: 1.0,
            ends: false,
        },
        Key::ToggleMute => {
            let muted = !selected().iter().all(|note| note.muted);
            MidiItemAction::SetNotesMuted {
                id: item,
                notes: notes.into(),
                muted,
            }
        }
        Key::Spell(Spell::Sharps) => MidiItemAction::RespellNotes {
            id: item,
            notes: notes.into(),
            sharps: true,
        },
        Key::Spell(Spell::Flats) => MidiItemAction::RespellNotes {
            id: item,
            notes: notes.into(),
            sharps: false,
        },
        Key::Spell(Spell::ByRule) => MidiItemAction::ClearNoteSpelling {
            id: item,
            notes: notes.into(),
        },
        Key::Lengthen(cells) => MidiItemAction::NudgeNoteLength {
            id: item,
            notes: notes.into(),
            by: i64::from(cells) * ed.view.grid,
            least: ed.view.grid,
        },
        Key::Louder(by) => MidiItemAction::NudgeVelocity {
            id: item,
            notes: notes.into(),
            by,
        },
        Key::SelectAll
        | Key::SelectNone
        | Key::InvertSelection
        | Key::ApplyPanel
        | Key::MoveCursor { .. }
        | Key::Insert
        | Key::Rest
        | Key::Tie
        | Key::StepBack
        | Key::AsPlayed
        | Key::Hear
        | Key::Inline => return Done::default(),
    };
    ed.settled(Done::sends(action, None))
}

/// What `key` asks of the lanes' selected points: gone, a step up or down
/// (an octave's worth with a note's bend: a semitone), or a cell along.
fn key_on_points(ed: &Editing<'_>, key: Key) -> Done {
    let events: Vec<EventId> = ed.points.iter().copied().collect();
    let shown = |event: &EventId| {
        ed.lanes.iter().find(|shown| {
            lanes::points(ed.content, shown.lane, &BTreeSet::new())
                .iter()
                .any(|point| point.id == *event)
        })
    };
    let Some(shown) = events.first().and_then(shown).copied() else {
        return Done::default();
    };
    let (low, high) = lanes::range(Some(shown.lane));
    match key {
        Key::Transpose(steps) => {
            // One of 128, or of the 24 semitones a note's bend is drawn over.
            let step = if high - low == 24.0 {
                1.0
            } else {
                ((high - low) / 127.0 * 100.0).round() / 100.0
            };
            lane_draw::moved(ed, shown, ed.points, 0, f64::from(steps) * step)
        }
        Key::Nudge(cells) => lane_draw::moved(ed, shown, ed.points, i64::from(cells) * ed.view.grid, 0.0),
        _ => Done {
            points: Some(BTreeSet::new()),
            ..Done::sends(MidiItemAction::RemoveEvents { id: ed.item, events }, None)
        },
    }
}

/// The key a keymap's command is, when it's one of the MIDI editor's.
pub fn key_of(command: key_bindings::Command) -> Option<Key> {
    use key_bindings::Command as C;
    Some(match command {
        C::MidiSelectAll => Key::SelectAll,
        C::MidiInvertSelection => Key::InvertSelection,
        C::MidiSelectNone => Key::SelectNone,
        C::MidiDeleteNotes => Key::Delete,
        C::MidiTransposeNotes { semitones } => Key::Transpose(semitones),
        C::MidiNudgeNotes { cells } => Key::Nudge(cells),
        C::MidiDuplicateNotes => Key::Duplicate,
        C::MidiQuantizeNotes => Key::Quantize,
        C::MidiMuteNotes => Key::ToggleMute,
        C::MidiSpellSharps => Key::Spell(Spell::Sharps),
        C::MidiSpellFlats => Key::Spell(Spell::Flats),
        C::MidiApplyPanel => Key::ApplyPanel,
        C::MidiSpellByRule => Key::Spell(Spell::ByRule),
        C::MidiMoveCursor { to, by, extend } => Key::MoveCursor { to, by, extend },
        C::MidiInsertNote => Key::Insert,
        C::MidiTieNotes => Key::Tie,
        C::MidiHearNotes => Key::Hear,
        C::MidiEditInline => Key::Inline,
        C::MidiLengthenNotes { cells } => Key::Lengthen(cells),
        C::MidiChangeVelocity { by } => Key::Louder(by),
        _ => return None,
    })
}

/// The selection a gesture leaves, as the `midi_selection` action that
/// makes it: these notes only, or none.
pub fn selection_action(item: ItemId, notes: &BTreeSet<NoteId>) -> SelectionAction {
    if notes.is_empty() {
        return SelectionAction::SelectNone;
    }
    SelectionAction::SelectNotes {
        item,
        notes: notes.iter().copied().collect(),
        how: Pick::Only,
    }
}

/// What [`release`] would leave if let go now: the content with its action
/// applied by the contract's rule, for drawing while the pointer moves.
/// `None` when it changes nothing or would be refused. Only what's [`shown`]
/// is in it.
pub fn preview(ed: &Editing<'_>, grab: &Grab, at: At, y_value: f64, snap: Snap, near: &[NoteId]) -> Option<MidiItem> {
    shown(ed.real(), &release(ed, grab, at, y_value, snap).action?, near)
}

/// What `action` would leave of `real`, for drawing; `None` when it would be
/// refused.
///
/// Only the notes `near` the screen and those the edit names are in it, for
/// the edits that read no others: a drag in an item of 100,000 notes costs
/// what's seen and held, not what's there (#899).
pub fn shown(real: &MidiItem, action: &MidiItemAction, near: &[NoteId]) -> Option<MidiItem> {
    let Some(named) = reads_only(action) else {
        return real.apply(action).ok();
    };
    let some = MidiItem {
        length: real.length,
        notes: near
            .iter()
            .copied()
            .chain(named)
            .filter_map(|id| Some((id, *real.notes.get(&id)?)))
            .collect(),
        events: real.events.clone(),
        notation: BTreeMap::new(),
    };
    some.apply(action).ok()
}

/// The notes `action` reads, when it reads those it names and no others;
/// none when it may read any.
fn reads_only(action: &MidiItemAction) -> Option<Vec<NoteId>> {
    use MidiItemAction as A;
    match action {
        A::MoveNotes {
            notes: Target::Notes(notes),
            ..
        }
        | A::CopyNotes {
            notes: Target::Notes(notes),
            ..
        }
        | A::RemoveNotes {
            notes: Target::Notes(notes),
            ..
        }
        | A::SetVelocity {
            notes: Target::Notes(notes),
            ..
        }
        | A::NudgeVelocity {
            notes: Target::Notes(notes),
            ..
        }
        | A::SetNotesMuted {
            notes: Target::Notes(notes),
            ..
        } => Some(notes.clone()),
        A::ResizeNote { note, .. } | A::SetNote { note, .. } => Some(vec![*note]),
        A::AddNotes { .. } => Some(Vec::new()),
        // The multi-tool's shape: each note given its own value.
        A::Transform {
            target: Target::Notes(notes),
            steps,
            ..
        } => {
            let set = steps.iter().map(|step| match step {
                A::SetNote { note, .. } => Some(*note),
                _ => None,
            });
            notes.iter().copied().map(Some).chain(set).collect()
        }
        _ => None,
    }
}
