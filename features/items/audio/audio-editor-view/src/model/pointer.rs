//! The pointer over the lanes, as a tool: what a press, a drag and the
//! wheel do, from what's drawn and where. Pure: it reads the [`Scene`] and
//! says [`Act`]s.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use audio_editor::{Camera, Extent};
use audio_editor_canvas::Aim;
use item::ItemId;
use tool::{Anchor, Button, Geometry, Input, Mark, Out, Pick, Profile, Rect, Tool, Trigger};
use track::TrackId;

use crate::Edit;

/// An item on a lane, where it plays.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Slice {
    pub item: ItemId,
    pub from: f64,
    pub to: f64,
}

/// One lane, as the pointer finds it.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub track: TrackId,
    pub alone: bool,
    /// In time order.
    pub slices: Vec<Slice>,
}

/// What's drawn, as the pointer reads it.
#[derive(Clone, Default)]
pub struct Scene {
    pub aim: Aim,
    /// The lanes' box, under the ruler and the hit rows.
    pub extent: Rc<Cell<Option<Extent>>>,
    /// How far down the lanes begin.
    pub head: f64,
    pub rows: Vec<Row>,
    pub selected: Vec<ItemId>,
}

pub type SceneRef = Rc<RefCell<Scene>>;

#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    /// The camera, moved: the window's own, at once.
    Look(Camera),
    /// The line under the pointer: where, on which lane (none: every one).
    Line(f64, Option<usize>),
    Edit(Edit),
}

/// What a wheel turn does with which keys held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Turn {
    Lanes,
    Time,
    ZoomTime,
    ZoomLanes,
    ZoomWaves,
}

/// The wheel's map: `(ctrl, shift, alt)`, as the MIDI editor's.
pub const WHEEL: [((bool, bool, bool), Turn); 5] = [
    ((false, false, false), Turn::Lanes),
    ((false, true, false), Turn::Time),
    ((true, false, false), Turn::ZoomTime),
    ((false, false, true), Turn::ZoomLanes),
    ((true, true, false), Turn::ZoomWaves),
];

fn turn(held: tool::Held) -> Turn {
    WHEEL
        .iter()
        .find(|(keys, _)| *keys == (held.ctrl || held.meta, held.shift, held.alt))
        .map_or(Turn::ZoomTime, |(_, turn)| *turn)
}

/// The camera after the wheel turns `lines` down and `across` at `(x, y)`
/// in the lanes. With every lane in view there's nothing to scroll down
/// to: the plain wheel zooms.
#[must_use]
pub fn wheeled(camera: Camera, extent: &Extent, (x, y): (f64, f64), (lines, across): (f64, f64), held: tool::Held) -> Camera {
    if across != 0.0 && lines == 0.0 {
        return camera.scrolled(across.signum() * extent.width / 12.0, 0.0, extent);
    }
    let step = 1.25f64.powf(-lines.clamp(-4.0, 4.0));
    let all_in_view = camera.lane * f64::from(extent.lanes) <= extent.height + 0.5;
    match turn(held) {
        Turn::Lanes if all_in_view => camera.zoomed(step, x, extent),
        Turn::Lanes => camera.scrolled(0.0, lines * 60.0, extent),
        Turn::Time => camera.scrolled(lines * extent.width / 12.0, 0.0, extent),
        Turn::ZoomTime => camera.zoomed(step, x, extent),
        Turn::ZoomLanes => camera.lanes_zoomed(step, y, extent),
        Turn::ZoomWaves => camera.gained(step, extent),
    }
}

impl Scene {
    fn camera(&self) -> Option<(Camera, Extent)> {
        Some((self.aim.with(|camera| *camera)?, self.extent.get()?))
    }

    /// The slice playing at `at` on `row`.
    #[must_use]
    pub fn slice_at(&self, row: usize, at: f64) -> Option<Slice> {
        let slices = &self.rows.get(row)?.slices;
        // The later of two crossfading: it's drawn over.
        slices[..slices.partition_point(|slice| slice.from <= at)]
            .iter()
            .rev()
            .find(|slice| at < slice.to)
            .copied()
    }

    /// The rows an edit started on `row` reaches: it alone, or every one
    /// edited together.
    #[must_use]
    pub fn together(&self, row: usize) -> Vec<usize> {
        if self.rows.get(row).is_none_or(|row| row.alone) {
            return vec![row];
        }
        self.rows.iter().enumerate().filter(|(_, row)| !row.alone).map(|(n, _)| n).collect()
    }

    /// What a click at `at` on `row` picks: what plays there on every row
    /// edited with it.
    #[must_use]
    pub fn picked(&self, row: usize, at: f64) -> Vec<ItemId> {
        self.together(row)
            .into_iter()
            .filter_map(|row| self.slice_at(row, at))
            .map(|slice| slice.item)
            .collect()
    }
}

/// What the pointer is in the middle of.
#[derive(Debug, Clone, PartialEq)]
enum Holding {
    /// The lanes, held by the middle button: they follow it.
    Pan { from: tool::Point, camera: Camera },
    /// The ruler: the playhead goes where it's let go.
    Seek,
}

/// The one pointer tool.
pub struct Hand {
    scene: SceneRef,
    holding: Option<Holding>,
}

pub const HAND: &str = "fts.audio";
/// The ruler and the hit rows, then the lanes: the two the tool is picked over.
pub const HEAD: &str = "audio-ruler";
pub const LANES: &str = "audio-lanes";

impl Hand {
    #[must_use]
    pub fn new(scene: SceneRef) -> Hand {
        Hand { scene, holding: None }
    }
}

#[must_use]
pub fn profile() -> Profile {
    let pick = |over: &str, on: Trigger| Pick {
        over: over.into(),
        held: None,
        on,
        tool: HAND.into(),
    };
    Profile {
        name: "audio editor".into(),
        picks: [HEAD, LANES]
            .into_iter()
            .flat_map(|over| [pick(over, Trigger::default()), pick(over, Trigger::Wheel)])
            .collect(),
    }
}

/// The two places a press lands in, in a box `width` by `height`.
#[must_use]
pub fn geometry(head: f64, (width, height): (f64, f64)) -> Geometry {
    let at = |id: &str, y: f64, h: f64| {
        Anchor::new(
            id,
            id,
            Rect {
                x: 0.0,
                y,
                w: width,
                h: h.max(0.0),
            },
        )
    };
    Geometry {
        anchors: vec![at(HEAD, 0.0, head), at(LANES, head, height - head)],
        ..Geometry::default()
    }
}

impl Tool for Hand {
    type Action = Act;

    fn id(&self) -> &str {
        HAND
    }

    fn marks(&self, _: &Geometry) -> Vec<Mark> {
        Vec::new()
    }

    fn input(&mut self, _: &Geometry, input: &Input) -> Out<Act> {
        let scene = self.scene.borrow();
        let Some((camera, extent)) = scene.camera() else {
            return Out::Nothing;
        };
        let time = |x: f64| camera.time_at(x).max(0.0);
        match input {
            Input::Press {
                at,
                button: Button::Middle,
                ..
            } => {
                self.holding = Some(Holding::Pan { from: *at, camera });
                Out::Cursor("grabbing".into())
            }
            Input::Press {
                at, button: Button::Left, ..
            } if at.y < scene.head => {
                self.holding = Some(Holding::Seek);
                Out::Preview {
                    actions: vec![Act::Line(time(at.x), None)],
                    readout: None,
                }
            }
            Input::Press {
                at, button: Button::Left, ..
            } => {
                let Some(row) = camera.lane_at(at.y - scene.head) else {
                    return Out::Nothing;
                };
                let items = scene.picked(row, camera.time_at(at.x));
                Out::Commit(vec![Act::Edit(Edit::Seek(time(at.x))), Act::Edit(Edit::Select(items))])
            }
            Input::Press { .. } => Out::Nothing,
            Input::Move { at, .. } => match &self.holding {
                Some(Holding::Pan { from, camera }) => {
                    let next = camera.scrolled(from.x - at.x, from.y - at.y, &extent);
                    Out::Preview {
                        actions: vec![Act::Look(next)],
                        readout: None,
                    }
                }
                Some(Holding::Seek) => Out::Preview {
                    actions: vec![Act::Line(time(at.x), None)],
                    readout: None,
                },
                None => Out::Nothing,
            },
            Input::Release { at, .. } => match self.holding.take() {
                Some(Holding::Seek) => Out::Commit(vec![Act::Edit(Edit::Seek(time(at.x)))]),
                Some(Holding::Pan { .. }) => Out::Commit(Vec::new()),
                None => Out::Nothing,
            },
            Input::Wheel { at, lines, across, held } => Out::Commit(vec![Act::Look(wheeled(
                camera,
                &extent,
                (at.x, at.y - scene.head),
                (*lines, *across),
                *held,
            ))]),
            Input::Cancel => {
                self.holding = None;
                Out::Cancel
            }
            Input::Hover { .. } | Input::Key { .. } => Out::Nothing,
        }
    }
}
