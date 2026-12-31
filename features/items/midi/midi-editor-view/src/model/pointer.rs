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

use std::{cell::RefCell, collections::BTreeSet, rc::Rc};

use item::ItemId;
use midi_editor::MidiEditorAction;
use midi_item::{Lane, MidiItem, MidiItemAction, Note, NoteId};
use midi_selection::SelectionAction;
use tool::{Geometry, Input, Mark, Out, Tool};

use super::camera::Camera;
use super::gesture::{self, At, Done, Editing, Grab, Mods, Snap};
use super::index::NoteIndex;
use super::lanes;
use super::layout::{BAR_H, KEYS_W, LANE_H, Layout, RULER_H, Spot, VELOCITY_H};
use super::mouse::{Does, MidiMap, Place};

/// The tool's id in a profile.
pub const MIDI: &str = "fts.midi";

/// What the editor asks for: an edit of the item, a selection, or a
/// change to what it shows. Each is one named action.
#[derive(Debug, Clone, PartialEq)]
pub enum Edit {
    Item(MidiItemAction),
    Select(SelectionAction),
    View(MidiEditorAction),
}

/// A gesture's or a key's outcome on `item` as edits, in order: its
/// action, then the selection after when it differs from `shown`. Whoever
/// runs them stops at a refused one, so the selection follows only an
/// action that was taken (or none).
#[must_use]
pub fn done_edits(item: ItemId, shown: &BTreeSet<NoteId>, done: Done) -> Vec<Edit> {
    let selection = done
        .selection
        .filter(|next| next != shown)
        .map(|next| Edit::Select(gesture::selection_action(item, &next)));
    done.action.map(Edit::Item).into_iter().chain(selection).collect()
}

/// [`done_edits`] sent one by one through `send`, which says whether each
/// was taken: what the window does with a key's outcome.
pub fn send_done(item: ItemId, shown: &BTreeSet<NoteId>, done: Done, send: impl FnMut(Edit) -> bool) {
    let _taken = done_edits(item, shown, done)
        .into_iter()
        .map(send)
        .take_while(|taken| *taken)
        .count();
}

/// A tool bar button, as the tool reads it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Button {
    Grid(i64),
    Snap,
    /// Says something; pressed, does nothing.
    Readout,
}

/// How wide a note's start and end are taken hold of, for a note drawn
/// `w` by `h` (the look's `editor.note` page's `@start` and `@end`).
pub type Edges = Rc<dyn Fn(f64, f64) -> (f64, f64)>;

/// What the tool reads: the item and what's selected in it, the grid,
/// the mouse map, where the parts are and where the roll looks.
#[derive(Clone)]
pub struct Scene {
    pub item: ItemId,
    pub content: Rc<MidiItem>,
    pub index: Option<Rc<NoteIndex>>,
    /// The notes selected, those the item has.
    pub selection: BTreeSet<NoteId>,
    pub grid: i64,
    pub snap: bool,
    /// This person's base for new ids.
    pub ids: u64,
    pub mouse: MidiMap,
    /// The editor under its tool bar.
    pub body: Layout,
    pub cam: Camera,
    /// The controller lane shown, if any.
    pub lane: Option<(u8, Lane)>,
    /// Whether the multi-tool's zones are on: over the velocity lane, for
    /// the notes selected.
    pub multi_tool: bool,
    /// The tool bar's buttons and where each is across.
    pub bar: Vec<(Button, (f64, f64))>,
    pub edges: Edges,
}

impl Default for Scene {
    fn default() -> Scene {
        Scene {
            item: ItemId(0),
            content: Rc::new(MidiItem::new()),
            index: None,
            selection: BTreeSet::new(),
            grid: midi_editor::GRID,
            snap: true,
            ids: 0,
            mouse: MidiMap::default(),
            body: Layout {
                width: 0.0,
                height: 0.0,
                lane: false,
            },
            cam: Camera::default(),
            lane: None,
            multi_tool: false,
            bar: Vec::new(),
            edges: Rc::new(|w, _| {
                let edge = gesture::EDGE_PX.min(w / 3.0);
                (edge, edge)
            }),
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
    pub value: i32,
    pub snap: Snap,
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
}

/// A grab, how it snaps, and where its part's top left is in the editor
/// (so a drag follows the pointer anywhere).
#[derive(Debug, Clone, PartialEq)]
struct Holding {
    grab: Grab,
    snap: Snap,
    origin: (f64, f64),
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
    let pitch = cam.pitch_at(y).unwrap_or(if y < 0.0 { 127 } else { 0 });
    At {
        ticks: cam.ticks_at(x).round() as i64,
        pitch,
    }
}

/// The value at `y` in the lane `grab` is in (a velocity, a controller's value).
fn value_in(grab: &Grab, lane: Option<(u8, Lane)>, y: f64) -> i32 {
    match grab {
        Grab::Velocity { .. } => lanes::value_at(None, y, VELOCITY_H),
        Grab::Point { .. } | Grab::NewPoint { .. } => lanes::value_at(lane.map(|(_, lane)| lane), y, LANE_H),
        _ => 0,
    }
}

impl Scene {
    /// The gestures' view of it, with the mouse map `mouse`.
    fn editing<'a>(&'a self, mouse: &'a super::mouse::MidiBindings) -> Editing<'a> {
        Editing {
            item: self.item,
            content: &self.content,
            selection: &self.selection,
            grid: self.grid,
            snap: self.snap,
            ids: self.ids,
            index: self.index.as_deref(),
            mouse,
        }
    }

    /// A press at `(x, y)` (the editor's pixels): what it takes hold of,
    /// and what it does at once.
    fn press(&self, (x, y): (f64, f64), mods: Mods, clicks: u8) -> (Option<Holding>, Vec<Edit>) {
        if y < BAR_H {
            return (None, if clicks == 1 { self.button_at(x) } else { Vec::new() });
        }
        let Some(spot) = self.body.locate(x, y - BAR_H) else {
            return (None, Vec::new());
        };
        let mouse = self.mouse.0.borrow();
        let ed = self.editing(&mouse.1);
        let local = match spot {
            Spot::Roll { x, y } | Spot::Velocity { x, y } | Spot::Lane { x, y } => (x, y),
            Spot::Keys { y } => (0.0, y),
            Spot::Ruler { x } => (x, 0.0),
            Spot::Gutter => (x, y - BAR_H),
        };
        let origin = (x - local.0, y - local.1);
        let hold = |grab: Option<(Grab, Snap)>| (grab.map(|(grab, snap)| Holding { grab, snap, origin }), Vec::new());
        let done = |done: Done| (None, done_edits(self.item, &self.selection, done));
        let cam = self.cam;
        match spot {
            Spot::Roll { x, y } => {
                let hit = gesture::hit_with(&self.content, &cam, x, y, &*self.edges);
                if clicks >= 2 {
                    return done(gesture::double_click(&ed, hit, roll_at(&cam, (x, y)), mods));
                }
                hold(gesture::press(&ed, hit, roll_at(&cam, (x, y)), mods))
            }
            Spot::Velocity { x, .. } if clicks == 1 && ed.does(Place::Velocity, mods) == Some(Does::PaintVelocity) => {
                let grab = lanes::stem_at(&self.content, &cam, x, &self.selection)
                    .and_then(|note| lanes::press_stem(&self.content, note, &self.selection));
                hold(grab.map(|grab| (grab, Snap::Grid)))
            }
            Spot::Lane { x, y } => {
                let Some((channel, lane)) = self.lane else {
                    return (None, Vec::new());
                };
                if clicks >= 2 {
                    let erased = (ed.does(Place::ControllerDoubleClick, mods) == Some(Does::EraseController))
                        .then(|| lanes::point_at(&self.content, channel, lane, &cam, x, y, LANE_H))
                        .flatten();
                    return (
                        None,
                        erased
                            .map(|event| Edit::Item(gesture::remove_point(self.item, event)))
                            .into_iter()
                            .collect(),
                    );
                }
                let Some(does) = ed.does(Place::Controller, mods) else {
                    return (None, Vec::new());
                };
                hold(Some((
                    lanes::press_lane(&self.content, channel, lane, &cam, x, y, LANE_H),
                    Snap::of(does),
                )))
            }
            Spot::Keys { y } if clicks == 1 => match cam.pitch_at(y) {
                Some(pitch) => done(gesture::select_row(&ed, pitch, mods)),
                None => (None, Vec::new()),
            },
            // The controller lane's name, in the gutter under the keys: the next lane.
            Spot::Gutter if clicks == 1 && self.lane.is_some() && y - BAR_H >= self.body.height - LANE_H => {
                (None, vec![Edit::View(MidiEditorAction::NextMidiLane)])
            }
            Spot::Velocity { .. } | Spot::Keys { .. } | Spot::Ruler { .. } | Spot::Gutter => (None, Vec::new()),
        }
    }

    /// A tool bar button at `x`: what pressing it asks for.
    fn button_at(&self, x: f64) -> Vec<Edit> {
        let pressed = self
            .bar
            .iter()
            .find(|(_, (left, right))| (*left..*right).contains(&x))
            .map(|(button, _)| *button);
        match pressed {
            Some(Button::Grid(ticks)) => vec![Edit::View(MidiEditorAction::SetMidiGrid { ticks })],
            Some(Button::Snap) => vec![Edit::View(MidiEditorAction::ToggleMidiSnap)],
            Some(Button::Readout) | None => Vec::new(),
        }
    }

    /// Where a held gesture is with the pointer at `(x, y)` (the editor's pixels).
    fn dragging(&self, holding: &Holding, (x, y): (f64, f64)) -> Dragging {
        let local = (x - holding.origin.0, y - holding.origin.1);
        Dragging {
            grab: holding.grab.clone(),
            at: roll_at(&self.cam, local),
            value: value_in(&holding.grab, self.lane, local.1),
            snap: holding.snap,
        }
    }

    /// What letting go of `drag` asks for.
    fn release(&self, drag: &Dragging) -> Vec<Edit> {
        let mouse = self.mouse.0.borrow();
        let ed = self.editing(&mouse.1);
        done_edits(
            self.item,
            &self.selection,
            gesture::release(&ed, &drag.grab, drag.at, drag.value, drag.snap),
        )
    }

    /// The camera the wheel turned `lines` (down is positive) at `(x, y)`
    /// asks for, as the mouse map says with `mods`.
    fn wheel(&self, (x, y): (f64, f64), lines: f64, mods: Mods) -> Option<Camera> {
        let does = self.mouse.0.borrow().1.find(Place::Wheel, mods)?;
        let (_, _, roll_w, roll_h) = self.body.roll();
        let (x, y) = (x - KEYS_W, y - BAR_H - RULER_H);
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
                .iter()
                .filter_map(|id| self.content.notes.get(id))
                .map(|note| note.start)
        };
        let (first, last) = (starts().min()?, starts().max()?);
        let (left, top, _, height) = self.body.velocity();
        let x = |ticks: i64| self.cam.x_of(ticks as f64);
        (last > first).then(|| tool::Rect {
            x: left + x(first),
            y: BAR_H + top,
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
                values: multi_tool::Capture::new(points, (f64::from(low), f64::from(high)))?,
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
}

impl MidiTool {
    #[must_use]
    pub fn new(scene: SceneRef) -> MidiTool {
        MidiTool {
            scene,
            holding: None,
            multi: multi_tool::Gesture::default(),
        }
    }

    #[cfg(test)]
    pub(crate) fn scene(&self) -> &SceneRef {
        &self.scene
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
                let (holding, done) = self.scene.borrow().press((at.x, at.y), mods_of(*held), *clicks);
                self.holding = holding;
                match &self.holding {
                    Some(holding) => Out::Preview {
                        actions: vec![Act::Drag(self.scene.borrow().dragging(holding, (at.x, at.y)))],
                        readout: None,
                    },
                    None => edits(done),
                }
            }
            Input::Press { .. } => Out::Nothing,
            Input::Move { at, .. } => match &self.holding {
                Some(holding) => Out::Preview {
                    actions: vec![Act::Drag(self.scene.borrow().dragging(holding, (at.x, at.y)))],
                    readout: None,
                },
                None => Out::Nothing,
            },
            Input::Release { at, .. } => {
                let Some(holding) = self.holding.take() else { return Out::Nothing };
                let scene = self.scene.borrow();
                let done = scene.release(&scene.dragging(&holding, (at.x, at.y)));
                Out::Commit(done.into_iter().map(Act::Edit).collect())
            }
            Input::Wheel { at, lines, held, .. } => {
                let scene = self.scene.borrow();
                match scene.wheel((at.x, at.y), *lines, mods_of(*held)) {
                    Some(cam) => Out::Commit(vec![Act::Edit(Edit::View(MidiEditorAction::SetMidiCamera {
                        camera: Some(kept_camera(scene.item, &cam)),
                    }))]),
                    None => Out::Nothing,
                }
            }
            Input::Cancel => {
                self.holding = None;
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
