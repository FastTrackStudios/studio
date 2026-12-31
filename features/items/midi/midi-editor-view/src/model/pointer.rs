//! The MIDI editor's pointer as a tool (`tool::Tool`, id `fts.midi`, run by
//! the tool host): a press on the roll, a stem, the controller lane, a key,
//! a tool bar button; a drag previewed and let go as one action; a double
//! click; the wheel. What a gesture with which keys held does where is the
//! editor's mouse map's ([`super::mouse`]: `midi.note`, `midi.empty`…),
//! read at the press, so `key_bindings.bind_mouse` on a `midi.` place
//! changes it, and a press goes through the same function whoever makes it.
//!
//! What the tool reads is the view's, shared ([`SceneRef`]), as the mixer's
//! and the arrangement's tools share theirs. Points are the editor's own
//! pixels: (0, 0) its top left, the tool bar on top.

use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

use item::ItemId;
use midi_audition::MidiAuditionAction;
use midi_editor::{Dial, MidiEditorAction, MidiTool as Drawn, MidiView, Panel, PitchRange, RowText, ShownLane};
use midi_item::{EventId, MidiItem, MidiItemAction, Note, NoteId};
use midi_selection::SelectionAction;
use note_map::{NoteMapAction, RowKey, Shape};
use tool::{Geometry, Input, Mark, Out, Tool};

use super::bar::{Button, Placed};
use super::beside::{Beside, Ghost};
use super::camera::Camera;
use super::gesture::{self, At, Done, Editing, Grab, Mods, Snap};
use super::index::NoteIndex;
use super::layout::{KEYS_W, Layout, Spot, VELOCITY_H};
use super::mouse::{Does, MidiMap, Place};
use super::rows::{self, Laid, Line, Names};
use super::staff::{Pressed, Strip};
use super::{lane_draw, lanes};

/// The tool's id in a profile.
pub const MIDI: &str = "fts.midi";

/// What the editor asks for: an edit of the item, a selection, or a
/// change to what it shows. Each is one named action.
#[derive(Debug, Clone, PartialEq)]
pub enum Edit {
    Item(MidiItemAction),
    Select(SelectionAction),
    View(MidiEditorAction),
    /// What its rows are called.
    Names(NoteMapAction),
    /// What's heard: live, no edit.
    Hear(MidiAuditionAction),
    /// An item opened in the full editor.
    Open(ItemId),
}

/// What's selected: the item's notes, and its lanes' points.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Selected {
    pub notes: BTreeSet<NoteId>,
    pub points: BTreeSet<EventId>,
    /// The notes selected in the other items open, by their own ids.
    pub more: BTreeMap<ItemId, BTreeSet<NoteId>>,
}

impl Selected {
    /// What this person has selected in `item`, nothing when their
    /// selection is another item's.
    #[must_use]
    pub fn of(selection: &midi_selection::MidiSelection, item: ItemId) -> Selected {
        if selection.item != Some(item) {
            return Selected::default();
        }
        Selected {
            notes: selection.notes.clone(),
            points: selection.events.clone(),
            more: selection.more.clone(),
        }
    }

    /// The notes and points still in `content`: what's drawn selected after
    /// someone else removed one.
    #[must_use]
    pub fn kept(&self, content: &MidiItem) -> Selected {
        Selected {
            notes: self.notes.iter().copied().filter(|id| content.notes.contains_key(id)).collect(),
            points: self.points.iter().copied().filter(|id| content.events.contains_key(id)).collect(),
            more: self.more.clone(),
        }
    }
}

/// A gesture's or a key's outcome on `item` as edits, in order: its
/// action, then the selection after when it differs from `shown`, then
/// what the editor shows. Whoever
/// runs them stops at a refused one, so the selection follows only an
/// action that was taken (or none). Notes and points are selected one at a
/// time: notes chosen let the points go.
#[must_use]
pub fn done_edits(item: ItemId, shown: &Selected, done: Done) -> Vec<Edit> {
    let points = match &done.selection {
        Some(_) if !shown.points.is_empty() => Some(done.points.unwrap_or_default()),
        _ => done.points,
    };
    let notes = done
        .selection
        .filter(|next| *next != shown.notes || (next.is_empty() && points.as_ref().is_some_and(BTreeSet::is_empty)));
    // Selecting nothing lets go of the points as well.
    let all = notes.as_ref().is_some_and(BTreeSet::is_empty);
    let points = points.filter(|next| *next != shown.points && !(all && next.is_empty()));
    let notes = notes.map(|next| Edit::Select(gesture::selection_action(item, &next)));
    let points = points.map(|next| {
        Edit::Select(SelectionAction::SelectEvents {
            item,
            events: next.into_iter().collect(),
            how: midi_selection::Pick::Only,
        })
    });
    let view = done.view.map(Edit::View);
    let action = done.action.map(Edit::Item);
    action.into_iter().chain(notes).chain(points).chain(view).collect()
}

/// `edits` sent one by one through `send`, which says whether each was
/// taken: what the window does with a key's outcome.
pub fn send_edits(edits: Vec<Edit>, send: impl FnMut(Edit) -> bool) {
    let _taken = edits.into_iter().map(send).take_while(|taken| *taken).count();
}

/// How wide a note's start and end are taken hold of, for a note drawn
/// `w` by `h` (the look's `editor.note` page's `@start` and `@end`).
pub type Edges = Rc<dyn Fn(f64, f64) -> (f64, f64)>;

/// Where across a named row `h` tall its mute and its solo are, from and to
/// (the look's `editor.row.named` page's `@mute` and `@solo`).
pub type RowParts = Rc<dyn Fn(f64) -> [(f64, f64); 2]>;

/// Where across an open item's button `w` wide its eye and its lock are
/// (the look's `editor.itemlist` page's `@eye` and `@lock`).
pub type ItemParts = Rc<dyn Fn(f64) -> [(f64, f64); 2]>;

/// What the tool reads: the item and what's selected in it, what the
/// editor shows, the mouse map, where the parts are and where the roll looks.
#[derive(Clone)]
pub struct Scene {
    pub item: ItemId,
    /// Each note on the row it's drawn on.
    pub content: Rc<MidiItem>,
    /// The item's own notes.
    pub real: Rc<MidiItem>,
    /// The rows, when they aren't a key each.
    pub laid: Option<Laid>,
    /// What the rows are called.
    pub names: Names,
    pub index: Option<Rc<NoteIndex>>,
    /// What's selected of what the item has.
    pub selection: Selected,
    /// The grid, the tool in hand, the panel open and its dials.
    pub view: MidiView,
    /// This person's base for new ids.
    pub ids: u64,
    pub mouse: MidiMap,
    /// The editor under its tool bar.
    pub body: Layout,
    pub cam: Camera,
    /// Whether the multi-tool's zones are on: over the velocity lane, for
    /// the notes selected.
    pub multi_tool: bool,
    /// The lanes shown, top first.
    pub lanes: Vec<ShownLane>,
    /// The tool bar's buttons, where each is.
    pub bar: Vec<Placed>,
    pub edges: Edges,
    pub row_parts: RowParts,
    pub item_parts: ItemParts,
    /// The pitches shown, when it's in an item of the arrangement.
    pub inline: Option<PitchRange>,
    /// The staff over the roll, as it's drawn.
    pub staff: Option<Rc<Strip>>,
    /// The other items open, and which of their notes can be pressed.
    pub beside: Beside,
    pub ghosts: Rc<[Ghost]>,
}

impl Default for Scene {
    fn default() -> Scene {
        Scene {
            item: ItemId(0),
            content: Rc::new(MidiItem::new()),
            real: Rc::new(MidiItem::new()),
            laid: None,
            names: Names::default(),
            index: None,
            selection: Selected::default(),
            view: MidiView::default(),
            ids: 0,
            mouse: MidiMap::default(),
            body: Layout {
                width: 0.0,
                height: 0.0,
                keys: KEYS_W,
                bar: super::layout::BAR_H,
                ruler: super::layout::RULER_H,
                velocity: VELOCITY_H,
                bands: 0.0,
                staff: 0.0,
                lanes: Vec::new(),
            },
            cam: Camera::default(),
            lanes: Vec::new(),
            multi_tool: false,
            bar: Vec::new(),
            edges: Rc::new(|w, _| {
                let edge = gesture::EDGE_PX.min(w / 3.0);
                (edge, edge)
            }),
            row_parts: Rc::new(|_| [(0.0, 0.0); 2]),
            item_parts: Rc::new(|_| [(0.0, 0.0); 2]),
            inline: None,
            staff: None,
            beside: Beside::default(),
            ghosts: Rc::new([]),
        }
    }
}

/// The scene shared by the view and its tool.
pub type SceneRef = Rc<RefCell<Scene>>;

/// A drag under way: what letting go now would be.
#[derive(Debug, Clone, PartialEq)]
pub struct Dragging {
    pub grab: Grab,
    /// Where the pointer is, in the roll's units.
    pub at: At,
    /// The value it's at in the lane the grab is in.
    pub value: f64,
    pub snap: Snap,
    /// How far along the keys it is, 0 at their left to 1.
    pub across: f64,
}

/// What the tool asks the editor to do.
#[derive(Debug, Clone, PartialEq)]
#[expect(
    clippy::large_enum_variant,
    reason = "an act is made once per input and applied; boxing the edit would change every match on it (as the mixer's `Act`)"
)]
pub enum Act {
    /// One edit, run in order (a refused one stops the rest).
    Edit(Edit),
    /// A drag, drawn as letting go would leave it (a preview).
    Drag(Dragging),
    /// The notes as the multi-tool would leave them (a preview).
    Shape(MidiItemAction),
    /// A dial turned this far (a preview: set when it's let go).
    Turn(Dial, f64),
}

/// A grab, how it snaps, and where its part's top left is in the editor
/// (so a drag follows the pointer anywhere).
#[derive(Debug, Clone, PartialEq)]
struct Holding {
    grab: Grab,
    snap: Snap,
    origin: (f64, f64),
    /// Taken hold of on the staff: what it started at there.
    staff: Option<Pressed>,
    /// Where it last was there.
    last: Option<At>,
}

/// A dial held: where across it was pressed, what it was at, and where
/// it's turned to.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Turning {
    dial: Dial,
    from: f64,
    was: f64,
    now: f64,
    moved: bool,
}

/// How far across a dial goes from one end to the other, pixels.
const TURN: f64 = 120.0;
/// How far a choice goes to the next word, pixels.
const WORD: f64 = 24.0;

impl Turning {
    /// Turned with the pointer at `x`; `fine` a tenth as far.
    fn to(self, x: f64, fine: bool) -> Turning {
        let spec = self.dial.spec();
        let range = spec.high - spec.low;
        let whole = if spec.words.is_empty() { TURN } else { WORD * range };
        let by = (x - self.from) / whole * range * if fine { 0.1 } else { 1.0 };
        Turning {
            now: spec.held(self.was + by),
            moved: self.moved || (x - self.from).abs() >= 2.0,
            ..self
        }
    }

    /// Where letting go leaves it: a choice only pressed is the next one.
    fn done(self) -> f64 {
        let spec = self.dial.spec();
        if self.moved || spec.words.is_empty() {
            self.now
        } else if self.was >= spec.high {
            spec.low
        } else {
            self.was + spec.step
        }
    }
}

/// The keys as the gestures read them (Cmd is Ctrl).
#[must_use]
pub fn mods_of(held: tool::Held) -> Mods {
    Mods {
        shift: held.shift,
        ctrl: held.ctrl || held.meta,
        alt: held.alt,
    }
}

/// The editor's camera as the view state keeps it, on `item`.
#[must_use]
pub fn kept_camera(item: ItemId, cam: &Camera) -> midi_editor::Camera {
    midi_editor::Camera {
        item,
        zoom: cam.zoom,
        row: cam.row,
        left: cam.left,
        top: cam.top,
    }
}

/// A point in the roll as a tick and a pitch (a pitch past the keyboard is its end).
fn roll_at(cam: &Camera, (x, y): (f64, f64)) -> At {
    At {
        ticks: cam.ticks_at(x).round() as i64,
        pitch: cam.row_near(y),
    }
}

/// A point in the roll in its units, with their fractions.
fn dot_at(cam: &Camera, (x, y): (f64, f64)) -> super::stroke::Dot {
    (cam.ticks_at(x), cam.top - y / cam.row)
}

/// The value at `y` in the lane `grab` is in (a velocity, a controller's
/// value); how far down, for a lane's top.
fn value_in(grab: &Grab, y: f64) -> f64 {
    match grab {
        Grab::Velocity { .. } => lanes::value_at(None, y, VELOCITY_H),
        Grab::Points { shown, .. }
        | Grab::NewPoint { shown }
        | Grab::LaneStroke { shown, .. }
        | Grab::LaneErase { shown, .. }
        | Grab::LaneBox { shown, .. } => lanes::value_at(Some(shown.lane), y, shown.height),
        Grab::LaneSize { .. } => y,
        _ => 0.0,
    }
}

impl Scene {
    /// The gestures' view of it, with the mouse map `mouse`.
    fn editing<'a>(&'a self, mouse: &'a super::mouse::MidiBindings) -> Editing<'a> {
        Editing {
            item: self.item,
            content: &self.content,
            rows: self.laid.as_ref().map(|laid| laid.beside(&self.real)),
            selection: &self.selection.notes,
            points: &self.selection.points,
            lanes: &self.lanes,
            view: &self.view,
            ids: self.ids,
            index: self.index.as_deref(),
            mouse,
            measure: None,
        }
    }

    /// A press at `(x, y)` (the editor's pixels): what it takes hold of,
    /// and what it does at once.
    fn press(&self, (x, y): (f64, f64), mods: Mods, clicks: u8) -> (Option<Holding>, Vec<Edit>) {
        let bar = self.body.bar;
        // In an item its buttons lie over the roll.
        if y < bar || (self.inline.is_some() && self.button_at((x, y)).is_some()) {
            return (None, self.press_bar((x, y), clicks));
        }
        let Some(spot) = self.body.locate(x, y - bar) else {
            return (None, Vec::new());
        };
        let mouse = self.mouse.0.borrow();
        let ed = self.editing(&mouse.1);
        let local = match spot {
            Spot::Roll { x, y } | Spot::Staff { x, y } | Spot::Velocity { x, y } | Spot::Lane { x, y, .. } => (x, y),
            Spot::Keys { y } => (0.0, y),
            Spot::Ruler { x } => (x, 0.0),
            // From where it's pressed.
            Spot::LaneTop { .. } => (0.0, 0.0),
            Spot::LaneName { .. } | Spot::Gutter => (x, y - bar),
        };
        let origin = (x - local.0, y - local.1);
        let hold = |grab: Option<(Grab, Snap)>| {
            (
                grab.map(|(grab, snap)| Holding {
                    grab,
                    snap,
                    origin,
                    staff: None,
                    last: None,
                }),
                Vec::new(),
            )
        };
        let done = |done: Done| (None, self.sent(done_edits(self.item, &self.selection, done)));
        let cam = self.cam;
        match spot {
            Spot::Roll { x, y } => {
                let hit = gesture::hit_with(&self.content, &cam, (x, y), &*self.edges, &|line| {
                    self.laid.as_ref().is_some_and(|laid| laid.lines().hits(line))
                });
                match self.view.tool_now() {
                    Drawn::Pointer => {}
                    // Its second press is a second note, never the pointer's double click.
                    _ if clicks >= 2 => return (None, Vec::new()),
                    Drawn::Draw if hit == gesture::Hit::Empty => {
                        let (start, pitch) = gesture::cell_at(&ed, roll_at(&cam, (x, y)), !mods.shift);
                        let snap = if mods.shift { Snap::Free } else { Snap::Grid };
                        return hold(Some((Grab::Draw { start, pitch }, snap)));
                    }
                    Drawn::Draw => {}
                    tool => {
                        let snap = if mods.shift { Snap::Free } else { Snap::Grid };
                        let path = vec![dot_at(&cam, (x, y))];
                        return hold(Some((
                            Grab::Stroke {
                                tool,
                                path,
                                add: mods.shift,
                            },
                            snap,
                        )));
                    }
                }
                // A note behind, pressed with no key held: its item in front.
                if hit == gesture::Hit::Empty
                    && mods == Mods::default()
                    && let Some(ghost) = self.ghost_at(&cam, (x, y))
                {
                    return (None, self.beside.focus(ghost.item, &cam));
                }
                if clicks >= 2 {
                    return done(gesture::double_click(&ed, hit, roll_at(&cam, (x, y)), mods));
                }
                // With no velocity lane there, a note is made louder itself.
                let louder = self.inline.is_some() && ed.does(Place::InlineNote, mods) == Some(Does::Louder);
                if louder && matches!(hit, gesture::Hit::Body(_)) {
                    let (tool, path) = (Drawn::Loudness, vec![dot_at(&cam, (x, y))]);
                    return hold(Some((Grab::Stroke { tool, path, add: false }, Snap::Free)));
                }
                hold(gesture::press(&ed, hit, roll_at(&cam, (x, y)), mods))
            }
            Spot::Staff { x, y } => {
                let (held, act) = self.press_staff(&ed, (x, y), mods, clicks);
                match held {
                    Some((grab, snap, from)) => {
                        let staff = Some(from);
                        (
                            Some(Holding {
                                grab,
                                snap,
                                origin,
                                staff,
                                last: None,
                            }),
                            Vec::new(),
                        )
                    }
                    None => done(act),
                }
            }
            Spot::Velocity { x, .. } if clicks == 1 && ed.does(Place::Velocity, mods) == Some(Does::PaintVelocity) => {
                let grab = lanes::stem_at(&self.content, &cam, x, &self.selection.notes)
                    .and_then(|note| lanes::press_stem(&self.content, note, &self.selection.notes));
                hold(grab.map(|grab| (grab, Snap::Grid)))
            }
            Spot::Lane { lane, x, y } => {
                let Some(shown) = self.lanes.get(lane).copied() else {
                    return (None, Vec::new());
                };
                if clicks >= 2 {
                    let erased = (ed.does(Place::ControllerDoubleClick, mods) == Some(Does::EraseController))
                        .then(|| lanes::point_at(&self.content, &shown, &self.selection.notes, &cam, (x, y)))
                        .flatten();
                    return done(Done {
                        action: erased.map(|point| gesture::remove_point(self.item, point.id)),
                        points: erased.map(|_| BTreeSet::new()),
                        ..Done::default()
                    });
                }
                let snap = ed.does(Place::Controller, mods).map_or(Snap::Grid, Snap::of);
                hold(lane_draw::press(&ed, shown, &cam, (x, y), mods).map(|grab| (grab, snap)))
            }
            Spot::LaneTop { lane } if clicks == 1 => {
                let height = self.lanes.get(lane).map(|shown| shown.height);
                hold(height.map(|height| (Grab::LaneSize { lane, height }, Snap::Free)))
            }
            // A lane's name opens the choice of lanes; so does the bar.
            Spot::LaneName { .. } if clicks == 1 => {
                let panel = (self.view.panel != Some(Panel::Lanes)).then_some(Panel::Lanes);
                (None, vec![Edit::View(MidiEditorAction::SetMidiPanel { panel })])
            }
            // The rows its notes fit in again.
            Spot::Keys { .. } if clicks >= 2 && self.inline.is_some() => {
                (None, vec![Edit::View(MidiEditorAction::SetMidiInlineRows { rows: None })])
            }
            Spot::Keys { y } if clicks >= 2 => {
                // Its name, typed.
                let row = cam.pitch_at(y).and_then(|line| self.key_at(line));
                let edits = row.map(|row| {
                    let text = Some(RowText::Name);
                    let panel = Some(Panel::Rows);
                    use MidiEditorAction as A;
                    [
                        A::SetMidiPanel { panel },
                        A::ChooseMidiRow { row: Some(row) },
                        A::TypeMidiRow { text },
                    ]
                    .map(Edit::View)
                });
                (None, edits.into_iter().flatten().collect())
            }
            Spot::Keys { y } => {
                if let Some((line, laid)) = cam.pitch_at(y).zip(self.laid.as_ref()) {
                    if let Some(Line::Group { name, folded }) = laid.lines().get(line) {
                        let (group, folded) = (name.clone(), Some(!folded));
                        return (None, vec![Edit::View(MidiEditorAction::FoldMidiRows { group, folded })]);
                    }
                    let [mute, solo] = (self.row_parts)(cam.row).map(|(from, to)| (from..to).contains(&x));
                    if mute {
                        return done(rows::mute(&ed, line));
                    }
                    if solo {
                        return done(rows::solo(&ed, line));
                    }
                }
                if self.view.panel == Some(Panel::Rows) {
                    return hold(cam.pitch_at(y).map(|from| (Grab::NameRow { from }, Snap::Grid)));
                }
                let grab = cam.pitch_at(y).and_then(|pitch| gesture::press_key(&ed, pitch, mods));
                hold(grab.map(|grab| (grab, Snap::Grid)))
            }
            Spot::Ruler { x } if clicks == 1 => {
                let at = roll_at(&cam, (x, 0.0)).ticks;
                hold(gesture::press_ruler(&ed, at, mods).map(|grab| (grab, Snap::Grid)))
            }
            Spot::Velocity { .. } | Spot::Ruler { .. } | Spot::LaneTop { .. } | Spot::LaneName { .. } | Spot::Gutter => (None, Vec::new()),
        }
    }

    /// A press on the staff at `(x, y)`: the roll's, on the note whose head
    /// is there, or on the time and pitch written there.
    fn press_staff(&self, ed: &Editing<'_>, at: (f64, f64), mods: Mods, clicks: u8) -> (Option<(Grab, Snap, Pressed)>, Done) {
        let nothing = (None, Done::default());
        let Some(strip) = &self.staff else { return nothing };
        let head = strip.head_at(at);
        let real = head.and_then(|id| Some((id, *self.real.notes.get(&id)?)));
        let from = strip.pressed(at, real);
        let Some(here) = strip.dragged(&from, at, &self.cam).and_then(|here| self.on_row(here)) else {
            return nothing;
        };
        let hit = head.map_or(gesture::Hit::Empty, gesture::Hit::Body);
        let snap = if mods.shift { Snap::Free } else { Snap::Grid };
        let held = |grab: Grab, snap: Snap| (Some((grab, snap, from)), Done::default());
        match (self.view.tool_now(), hit) {
            (Drawn::Pointer, _) | (Drawn::Draw, gesture::Hit::Body(_) | gesture::Hit::Edge(..)) => {}
            _ if clicks >= 2 => return nothing,
            (Drawn::Draw, gesture::Hit::Empty) => {
                let (start, pitch) = gesture::cell_at(ed, here, !mods.shift);
                return held(Grab::Draw { start, pitch }, snap);
            }
            // A tool drawn over notes is on the one pressed.
            (tool, gesture::Hit::Body(id) | gesture::Hit::Edge(id, _)) => {
                let Some(note) = self.content.notes.get(&id) else { return nothing };
                let middle = note.start as f64 + note.length as f64 / 2.0;
                let path = vec![(middle, f64::from(note.pitch) + 0.5)];
                return held(
                    Grab::Stroke {
                        tool,
                        path,
                        add: mods.shift,
                    },
                    snap,
                );
            }
            (_, gesture::Hit::Empty) => return nothing,
        }
        if clicks >= 2 {
            return (None, gesture::double_click(ed, hit, here, mods));
        }
        match gesture::press(ed, hit, here, mods) {
            Some((grab, snap)) => held(grab, snap),
            None => nothing,
        }
    }

    /// `at`'s pitch as the row it's on; none when no row has it.
    fn on_row(&self, at: At) -> Option<At> {
        let Some(laid) = &self.laid else { return Some(at) };
        let lines = laid.lines();
        let line = (0..lines.len() as u8).find(|line| lines.pitch(*line) == Some(at.pitch))?;
        Some(At { pitch: line, ..at })
    }

    /// `edits` of what's shown, as the project's.
    fn sent(&self, edits: Vec<Edit>) -> Vec<Edit> {
        self.beside.sent(edits, &self.view)
    }

    /// The other item's note at `(x, y)` in the roll, the last drawn; none
    /// of an item that's locked.
    fn ghost_at(&self, cam: &Camera, (x, y): (f64, f64)) -> Option<&Ghost> {
        let (at, line) = (cam.ticks_at(x), cam.pitch_at(y)?);
        let on = |ghost: &&Ghost| {
            let note = &ghost.note;
            note.pitch == line && (note.start as f64..note.end() as f64).contains(&at) && !self.view.items.locked.contains(&ghost.item)
        };
        self.ghosts.iter().rev().find(on)
    }

    /// What the row at `line` is called by, or would be.
    fn key_at(&self, line: u8) -> Option<RowKey> {
        match &self.laid {
            Some(laid) => laid.lines().key(line),
            None => {
                let rows = self.names.map.iter().flat_map(|map| &map.rows);
                let named = rows.map(note_map::Row::key).find(|key| key.pitch == line);
                Some(named.unwrap_or(RowKey::of_pitch(line)))
            }
        }
    }

    /// The button at `at` on the tool bar.
    fn button_at(&self, at: (f64, f64)) -> Option<&Placed> {
        self.bar.iter().find(|placed| placed.enabled && placed.holds(at))
    }

    /// The dial at `at`, taken hold of.
    fn dial_at(&self, at: (f64, f64)) -> Option<Turning> {
        match self.button_at(at)?.button {
            Button::Dial(dial) => {
                let was = self.view.dial(dial);
                Some(Turning {
                    dial,
                    from: at.0,
                    was,
                    now: was,
                    moved: false,
                })
            }
            _ => None,
        }
    }

    /// What a press on the tool bar asks for; twice on a dial puts it back.
    fn press_bar(&self, at: (f64, f64), clicks: u8) -> Vec<Edit> {
        use MidiEditorAction as A;
        let Some(placed) = self.button_at(at) else { return Vec::new() };
        let shows = |action: A| vec![Edit::View(action)];
        // A choice made in the row under the bar puts that row away.
        let chosen = |action: A, row: Panel| {
            let mut edits = shows(action);
            if self.view.panel == Some(row) {
                edits.push(Edit::View(A::SetMidiPanel { panel: None }));
            }
            edits
        };
        if clicks >= 2 {
            return match placed.button {
                Button::Dial(dial) => shows(A::SetMidiDial { dial, value: None }),
                _ => Vec::new(),
            };
        }
        let panel = self.view.panel.unwrap_or(Panel::Edits);
        match &placed.button {
            Button::Grid(ticks) => chosen(A::SetMidiGrid { ticks: *ticks }, Panel::Grids),
            Button::Snap => shows(A::ToggleMidiSnap),
            Button::Hear => shows(A::HearMidiEdits { on: None }),
            Button::Solo => shows(A::SoloMidiItems { on: None }),
            Button::Step => shows(A::SetMidiStep { on: None }),
            Button::Rest => self.keyed(gesture::Key::Rest),
            Button::Tie => self.keyed(gesture::Key::Tie),
            Button::StepBack => self.keyed(gesture::Key::StepBack),
            Button::Staff => shows(A::SetMidiStaff { on: None }),
            Button::Voice(voice) => self.written(|id, notes| MidiItemAction::SetNotesVoice { id, notes, voice: *voice }),
            Button::OnStaff(staff) => self.written(|id, notes| MidiItemAction::SetNotesStaff { id, notes, staff: *staff }),
            Button::Written(length) => self.written(|id, notes| MidiItemAction::SetNotesWritten {
                id,
                notes,
                length: *length,
                later: 0,
            }),
            Button::Mark(mark) => self.written(|id, notes| MidiItemAction::MarkNotes {
                id,
                notes,
                mark: *mark,
                on: None,
            }),
            Button::AsPlayed => self.keyed(gesture::Key::AsPlayed),
            Button::Lane(lane) => shows(A::SetMidiLanes {
                lanes: Some(midi_editor::lanes::toggled(&self.lanes, *lane)),
            }),
            Button::Tool(tool) => chosen(A::SetMidiTool { tool: *tool }, Panel::Tools),
            Button::Open(panel) => shows(A::SetMidiPanel {
                panel: (self.view.panel != Some(*panel)).then_some(*panel),
            }),
            Button::Apply => {
                let mouse = self.mouse.0.borrow();
                self.sent(done_edits(
                    self.item,
                    &self.selection,
                    gesture::apply_panel(&self.editing(&mouse.1)),
                ))
            }
            Button::Groove => shows(A::SetMidiGroove {
                groove: self.view.groove.is_none().then(|| self.groove()),
            }),
            Button::Keep => shows(A::KeepMidiPreset { panel, name: None }),
            Button::Recall(name) => shows(A::RecallMidiPreset { panel, name: name.clone() }),
            Button::Forget(name) => shows(A::ForgetMidiPreset { panel, name: name.clone() }),
            Button::Text(text) => shows(A::TypeMidiRow {
                text: (self.view.named.typing != Some(*text)).then_some(*text),
            }),
            Button::Colour(colour) => self.row_changed(|row| row.colour = *colour),
            Button::Hit => self.row_changed(|row| {
                row.shape = match row.shape {
                    Shape::Bar => Shape::Hit,
                    Shape::Hit => Shape::Bar,
                }
            }),
            Button::Starts => {
                let from = self.selection.notes.iter().find_map(|id| self.real.notes.get(id));
                let (length, velocity) = (from.map(|note| note.length), from.map(|note| note.velocity));
                self.row_changed(|row| (row.length, row.velocity) = (length, velocity))
            }
            Button::RemoveRow => {
                let gone = self.view.named.chosen.and_then(|key| self.names.removed(key));
                let mut edits: Vec<Edit> = gone.into_iter().map(Edit::Names).collect();
                edits.push(Edit::View(A::ChooseMidiRow { row: None }));
                edits
            }
            Button::Map(name) => {
                let notes = self.view.dial(Dial::MapsThen) > 0.0;
                let (rewritten, names) = self.names.taken(name, &self.real, self.ids, notes);
                self.sent(names.map(Edit::Names).into_iter().chain(rewritten.map(Edit::Item)).collect())
            }
            Button::NoMap => {
                let owner = self.names.owner;
                owner
                    .map(|owner| Edit::Names(NoteMapAction::ClearNoteNames { owner }))
                    .into_iter()
                    .collect()
            }
            Button::Item(item) => {
                let item = *item;
                let [eye, lock] = (self.item_parts)(placed.w).map(|(from, to)| (from..to).contains(&(at.0 - placed.x)));
                if eye {
                    return shows(A::ShowMidiItem { item, shown: None });
                }
                if lock {
                    return shows(A::LockMidiItem { item, locked: None });
                }
                let notes: Vec<NoteId> = self.selection.notes.iter().copied().collect();
                let first = gesture::fresh_notes(&self.real, self.ids);
                self.beside.pressed(item, &notes, first, &self.view, &self.cam)
            }
            Button::Full(item) => {
                let mut edits = shows(A::EditMidiInline { item: None });
                edits.push(Edit::Open(*item));
                edits
            }
            Button::Leave => shows(A::EditMidiInline { item: None }),
            Button::Dial(_) | Button::Readout => Vec::new(),
        }
    }

    /// The selected notes written as `action` says.
    fn written(&self, action: impl FnOnce(ItemId, midi_item::Target) -> MidiItemAction) -> Vec<Edit> {
        let notes: Vec<NoteId> = self.selection.notes.iter().copied().collect();
        if notes.is_empty() {
            return Vec::new();
        }
        self.sent(vec![Edit::Item(action(self.item, notes.into()))])
    }

    /// What `key` does, for a button that is one.
    fn keyed(&self, key: gesture::Key) -> Vec<Edit> {
        let mouse = self.mouse.0.borrow();
        let done = gesture::key(&self.editing(&mouse.1), key);
        self.sent(done_edits(self.item, &self.selection, done))
    }

    /// The chosen row, changed.
    fn row_changed(&self, change: impl FnOnce(&mut note_map::Row)) -> Vec<Edit> {
        let action = self.view.named.chosen.and_then(|key| self.names.changed(key, change));
        action.map(Edit::Names).into_iter().collect()
    }

    /// The feel of the notes selected, on the grid, a bar long.
    fn groove(&self) -> midi_item::tools::Groove {
        let notes: Vec<_> = self
            .selection
            .notes
            .iter()
            .filter_map(|id| self.content.notes.get(id))
            .map(|note| (note.start, note.length, note.velocity))
            .collect();
        midi_item::tools::Groove::extract("Taken from notes", &notes, 4 * midi_item::TICKS_PER_QUARTER, self.view.grid)
    }

    /// Where a held gesture is with the pointer at `(x, y)` (the editor's pixels).
    fn dragging(&self, holding: &mut Holding, (x, y): (f64, f64)) -> Dragging {
        let local = (x - holding.origin.0, y - holding.origin.1);
        if let Some(from) = &holding.staff {
            let at = self
                .staff
                .as_ref()
                .and_then(|strip| self.on_row(strip.dragged(from, local, &self.cam)?));
            // Off the keyboard, or with the staff gone: where it was.
            let at = at.or(holding.last).unwrap_or(At { ticks: 0, pitch: 60 });
            holding.last = Some(at);
            return Dragging {
                grab: holding.grab.clone(),
                at,
                across: 1.0,
                value: 0.0,
                snap: holding.snap,
            };
        }
        if let Grab::Stroke { path, .. } = &mut holding.grab {
            let dot = dot_at(&self.cam, local);
            if path.last() != Some(&dot) {
                path.push(dot);
            }
        }
        let value = value_in(&holding.grab, local.1);
        if let Grab::LaneStroke { path, .. } = &mut holding.grab {
            let mark = (self.cam.ticks_at(local.0).round() as i64, value);
            if path.last() != Some(&mark) {
                path.push(mark);
            }
        }
        Dragging {
            grab: holding.grab.clone(),
            at: roll_at(&self.cam, local),
            across: x / self.body.keys.max(1.0),
            value,
            snap: holding.snap,
        }
    }

    /// What letting go of `drag` asks for.
    fn release(&self, drag: &Dragging) -> Vec<Edit> {
        if let Grab::NameRow { from } = &drag.grab {
            let Some(row) = self.key_at(*from) else { return Vec::new() };
            if drag.at.pitch == *from {
                let row = (self.view.named.chosen != Some(row)).then_some(row);
                return vec![Edit::View(MidiEditorAction::ChooseMidiRow { row })];
            }
            let moved = self.key_at(drag.at.pitch).and_then(|other| self.names.moved(row, other));
            return moved.map(Edit::Names).into_iter().collect();
        }
        let mouse = self.mouse.0.borrow();
        let ed = self.editing(&mouse.1);
        self.sent(done_edits(
            self.item,
            &self.selection,
            gesture::release(&ed, &drag.grab, drag.at, drag.value, drag.snap),
        ))
    }

    /// What the wheel turned `lines` over an item's keys in the arrangement
    /// asks for.
    fn wheel_keys(&self, x: f64, lines: f64, mods: Mods) -> Option<Edit> {
        let rows = self.inline.filter(|_| x < self.body.keys && self.laid.is_none())?;
        let zooms = match self.mouse.0.borrow().1.find(Place::Wheel, mods)? {
            Does::ScrollRows => false,
            Does::ZoomRows => true,
            _ => return None,
        };
        let rows = Some(super::inline::turned(rows, lines, zooms));
        Some(Edit::View(MidiEditorAction::SetMidiInlineRows { rows }))
    }

    /// The camera the wheel turned `lines` (down is positive) at `(x, y)`
    /// asks for, as the mouse map says with `mods`.
    fn wheel(&self, (x, y): (f64, f64), lines: f64, mods: Mods) -> Option<Camera> {
        let does = self.mouse.0.borrow().1.find(Place::Wheel, mods)?;
        let (_, _, roll_w, roll_h) = self.body.roll();
        let (x, y) = (x - self.body.keys, y - self.body.bar - self.body.over_roll());
        let step = if lines < 0.0 { 1.25 } else { 0.8 };
        let cam = self.cam;
        Some(match does {
            Does::ZoomTime => cam.zoom_around(step, x),
            Does::ZoomRows => cam.rows_around(step, y, roll_h),
            Does::ScrollTime => cam.scrolled(lines.signum() * roll_w / 8.0, 0.0, roll_h),
            _ => cam.scrolled(0.0, lines.signum() * cam.row * 3.0, roll_h),
        })
    }
}

/// The multi-tool over the velocity lane: a note's start is the point's
/// time, its velocity the value.
impl Scene {
    /// The notes selected in time order: the points the zones work on.
    fn chosen(&self) -> Vec<(NoteId, Note)> {
        let mut notes: Vec<_> = self
            .selection
            .notes
            .iter()
            .filter_map(|id| Some((*id, *self.content.notes.get(id)?)))
            .collect();
        notes.sort_by_key(|(id, note)| (note.start, *id));
        notes
    }

    /// The zones' box: from the first note's stem to the last one's, the
    /// velocity lane's height. Off, or under two starts: none.
    fn zones(&self) -> Option<tool::Rect> {
        if !self.multi_tool {
            return None;
        }
        let starts = || {
            self.selection
                .notes
                .iter()
                .filter_map(|id| self.content.notes.get(id))
                .map(|note| note.start)
        };
        let (first, last) = (starts().min()?, starts().max()?);
        let (left, top, _, height) = self.body.velocity();
        let x = |ticks: i64| self.cam.x_of(ticks as f64);
        (last > first).then(|| tool::Rect {
            x: left + x(first),
            y: self.body.bar + top,
            w: x(last) - x(first),
            h: height,
        })
    }

    /// The zones where the lane shows them, so a selection longer than the
    /// screen still has its handles.
    fn zone_marks(&self) -> Vec<Mark> {
        let (left, _, width, _) = self.body.velocity();
        self.zones()
            .map(|zones| {
                let x = zones.x.max(left);
                let right = (zones.x + zones.w).min(left + width);
                multi_tool::marks(self.item.0, tool::Rect { x, w: right - x, ..zones })
            })
            .unwrap_or_default()
    }

    fn multi_selection(&self) -> Option<(multi_tool::Selection, tool::Rect)> {
        let points = self
            .chosen()
            .iter()
            .map(|(_, note)| multi_tool::Pt {
                t: note.start as f64,
                value: f64::from(note.velocity),
            })
            .collect();
        let (low, high) = lanes::range(None);
        Some((
            multi_tool::Selection {
                owner: self.item.0,
                values: multi_tool::Capture::new(points, (low, high))?,
            },
            self.zones()?,
        ))
    }

    /// The notes chosen as `zone` left their points: one edit. A stretch
    /// takes the notes' lengths along.
    fn shaped(&self, zone: multi_tool::Zone, points: &[multi_tool::Pt]) -> Option<MidiItemAction> {
        use multi_tool::Zone;
        let chosen = self.chosen();
        let longer = match zone {
            Zone::StretchLeft | Zone::StretchRight => {
                let was = chosen.last()?.1.start - chosen.first()?.1.start;
                (points.last()?.t - points.first()?.t) / was as f64
            }
            _ => 1.0,
        };
        let steps = chosen
            .iter()
            .zip(points)
            .map(|((id, note), point)| MidiItemAction::SetNote {
                id: self.item,
                note: *id,
                value: Note {
                    start: point.t.round() as i64,
                    length: ((note.length as f64 * longer).round() as i64).max(1),
                    velocity: point.value.round() as u8,
                    ..*note
                },
            })
            .collect();
        Some(MidiItemAction::Transform {
            id: self.item,
            target: chosen.iter().map(|(id, _)| *id).collect::<Vec<_>>().into(),
            steps,
        })
    }
}

/// The MIDI editor's tool.
pub struct MidiTool {
    scene: SceneRef,
    holding: Option<Holding>,
    multi: multi_tool::Gesture,
    turning: Option<Turning>,
}

impl MidiTool {
    #[must_use]
    pub fn new(scene: SceneRef) -> MidiTool {
        MidiTool {
            scene,
            holding: None,
            turning: None,
            multi: multi_tool::Gesture::default(),
        }
    }

    #[cfg(test)]
    pub(crate) fn scene(&self) -> &SceneRef {
        &self.scene
    }
}

/// A dial's turn so far, as a preview.
fn turned(turning: Turning) -> Out<Act> {
    Out::Preview {
        actions: vec![Act::Turn(turning.dial, turning.now)],
        readout: None,
    }
}

fn edits(edits: Vec<Edit>) -> Out<Act> {
    if edits.is_empty() {
        Out::Nothing
    } else {
        Out::Commit(edits.into_iter().map(Act::Edit).collect())
    }
}

impl Tool for MidiTool {
    type Action = Act;

    fn id(&self) -> &str {
        MIDI
    }

    fn marks(&self, _: &Geometry) -> Vec<Mark> {
        self.scene.borrow().zone_marks()
    }

    fn input(&mut self, _: &Geometry, input: &Input) -> Out<Act> {
        let multi = self.multi.input(input, |_| self.scene.borrow().multi_selection());
        match multi {
            Some(multi_tool::Step::Held) => {
                return Out::Preview {
                    actions: Vec::new(),
                    readout: None,
                };
            }
            Some(multi_tool::Step::Cancel) => return Out::Cancel,
            Some(multi_tool::Step::Shape {
                zone,
                points,
                readout,
                done,
            }) => {
                let shape = self.scene.borrow().shaped(zone, &points).into_iter();
                return if done {
                    Out::Commit(shape.map(|action| Act::Edit(Edit::Item(action))).collect())
                } else {
                    Out::Preview {
                        actions: shape.map(Act::Shape).collect(),
                        readout: Some(readout),
                    }
                };
            }
            None => {}
        }
        match input {
            Input::Press {
                at,
                held,
                button: tool::Button::Left,
                clicks,
                ..
            } => {
                if *clicks == 1 && at.y < self.scene.borrow().body.bar {
                    self.turning = self.scene.borrow().dial_at((at.x, at.y));
                    if let Some(turning) = self.turning {
                        return turned(turning);
                    }
                }
                let (holding, done) = self.scene.borrow().press((at.x, at.y), mods_of(*held), *clicks);
                self.holding = holding;
                match &mut self.holding {
                    Some(holding) => Out::Preview {
                        actions: vec![Act::Drag(self.scene.borrow().dragging(holding, (at.x, at.y)))],
                        readout: None,
                    },
                    None => edits(done),
                }
            }
            Input::Press { .. } => Out::Nothing,
            Input::Move { at, held } if self.turning.is_some() => {
                let turning = self.turning.map(|turning| turning.to(at.x, held.shift));
                self.turning = turning;
                turning.map_or(Out::Nothing, turned)
            }
            Input::Move { at, .. } => match &mut self.holding {
                Some(holding) => Out::Preview {
                    actions: vec![Act::Drag(self.scene.borrow().dragging(holding, (at.x, at.y)))],
                    readout: None,
                },
                None => Out::Nothing,
            },
            Input::Release { at, .. } => {
                if let Some(turning) = self.turning.take() {
                    let (dial, value) = (turning.dial, Some(turning.done()));
                    return Out::Commit(vec![Act::Edit(Edit::View(MidiEditorAction::SetMidiDial { dial, value }))]);
                }
                let Some(mut holding) = self.holding.take() else {
                    return Out::Nothing;
                };
                let scene = self.scene.borrow();
                let done = scene.release(&scene.dragging(&mut holding, (at.x, at.y)));
                Out::Commit(done.into_iter().map(Act::Edit).collect())
            }
            Input::Wheel { at, lines, held, .. } => {
                let scene = self.scene.borrow();
                if scene.inline.is_some() {
                    return edits(scene.wheel_keys(at.x, *lines, mods_of(*held)).into_iter().collect());
                }
                match scene.wheel((at.x, at.y), *lines, mods_of(*held)) {
                    Some(cam) => {
                        let camera = Some(kept_camera(scene.item, &cam));
                        edits(scene.sent(vec![Edit::View(MidiEditorAction::SetMidiCamera { camera })]))
                    }
                    None => Out::Nothing,
                }
            }
            Input::Cancel => {
                self.holding = None;
                self.turning = None;
                Out::Cancel
            }
            Input::Hover { .. } | Input::Key { .. } => Out::Nothing,
        }
    }
}

/// The anchor kind the whole editor is published as: what the profile
/// picks the tool over.
pub const SURFACE: &str = "midi-editor";

/// The profile that gives the MIDI editor's tool every press and the
/// wheel anywhere over the editor.
#[must_use]
pub fn profile() -> tool::Profile {
    let pick = |on: tool::Trigger| tool::Pick {
        over: SURFACE.into(),
        held: None,
        on,
        tool: MIDI.into(),
    };
    tool::Profile {
        name: "midi editor".into(),
        picks: vec![pick(tool::Trigger::default()), pick(tool::Trigger::Wheel)],
    }
}
