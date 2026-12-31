//! The pointer over the lanes, as a tool: what a press, a drag and the
//! wheel do, from what's drawn and where. Pure: it reads the [`Scene`] and
//! says [`Act`]s.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;

use audio_editor::{Camera, EditTool, Extent, Line};
use audio_editor_canvas::{Aim, HIT_ROW, Marquee, RULER};
use automation::{Automation, AutomationAction, PointSet};
use comping::LaneId;
use editing::{ClassLabel, EditGroupId, EventId};
use item::{Item, ItemAction, ItemId, Items};
use tempo_map::TempoMap;
use tool::{Anchor, Button, Geometry, Input, Out, Pick, Profile, Rect, Tool, Trigger};
use track::TrackId;

use super::cuts::{self, Ids};
use super::hits::{Mark, Picked, within};
use super::lines::{self, Comes};
use super::pins;
use crate::Edit;
use slicing_dsp::seams::{self, Edge};

/// How near a hit's line a press takes hold of it, pixels: on its own
/// drum's mics and its row, and on any other's.
const NEAR: (f64, f64) = (7.0, 4.0);
/// How much further a finger may be.
pub const FINGER: f64 = 9.0;
/// How near a slice's edge the pointer takes hold of it, on a slice wide
/// enough to be told from its edges, pixels.
const EDGE: (f64, f64) = (5.0, 30.0);
/// How far the pointer goes before a press is a drag, pixels.
const DRAG: f64 = 3.0;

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
    /// The drum it's on.
    pub class: Option<ClassLabel>,
    /// The kit it's of: what's edited together with it.
    pub kit: Option<EditGroupId>,
    /// A take lane of the track, shown under what it plays: a drag over it
    /// swipes the take into the comp.
    pub take: Option<LaneId>,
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
    pub selected: BTreeSet<ItemId>,
    /// The hit rows, top to bottom.
    pub classes: Vec<ClassLabel>,
    /// The hits, in time order, and those picked.
    pub marks: Rc<[Mark]>,
    pub picked: Picked,
    pub tool: EditTool,
    /// What there is to cut: what plays on each row, and every item (for
    /// ids nobody has). None, the recording's on show: it's never cut.
    pub audio: Option<(Vec<Rc<Vec<Item>>>, Items)>,
    /// The items' envelopes, which of them is shaped, and its points picked.
    pub automation: Automation,
    pub tempo: Rc<TempoMap>,
    pub line: Line,
    pub points: Option<PointSet>,
    /// What each row's edit was cut from; nothing on one that has none.
    pub recorded: Vec<Rc<Vec<Item>>>,
    /// Where every hit was recorded, s, in order.
    pub struck: Vec<f64>,
    /// How long before a hit it's cut, s.
    pub lead: f64,
    /// The pointer is in the middle of something: a press not let go of.
    pub held: bool,
}

/// What Escape lets go of: one thing at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LetGo {
    /// The drag under way; what's picked stays picked.
    Drag,
    Hits,
    Slices,
}

pub type SceneRef = Rc<RefCell<Scene>>;

#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    /// The camera, moved: the window's own, at once.
    Look(Camera),
    /// The line under the pointer: where, on which lane (none: every one).
    Line(f64, Option<usize>),
    /// The rubber band, as it's drawn.
    Band(Marquee),
    /// The hits picked now: the window's own, at once.
    Pick(Picked),
    /// The audio drawn as these would leave it.
    Cut(Vec<ItemAction>),
    /// The picked hits drawn this many seconds later.
    Carry(f64),
    /// The picked hits moved this many seconds later.
    Carried(f64),
    /// A hit of this drum, here.
    Add(ClassLabel, f64),
    Remove(Picked),
    /// An item's line drawn as this would leave it.
    Ride(AutomationAction),
    /// The points of a line picked now: the window's own, at once.
    Points(Option<PointSet>),
    /// A stretch of a take lane, being swiped into the comp.
    Swipe(usize, f64, f64),
    /// What the drag comes to, in words, here.
    Said(f64, f64, String),
    /// The menu asked for here, over a hit or not.
    Menu(tool::Point),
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

    #[must_use]
    pub fn lets_go(&self) -> LetGo {
        if self.held {
            LetGo::Drag
        } else if self.picked.is_empty() {
            LetGo::Slices
        } else {
            LetGo::Hits
        }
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
        let Some(own) = self.rows.get(row).filter(|row| !row.alone) else {
            return vec![row];
        };
        let with_it = |(_, row): &(usize, &Row)| !row.alone && row.kit == own.kit;
        self.rows.iter().enumerate().filter(with_it).map(|(n, _)| n).collect()
    }

    /// The drum under `y`: its hit row's, or its mic's.
    #[must_use]
    pub fn class_at(&self, y: f64) -> Option<&ClassLabel> {
        if y < self.head {
            return (y >= RULER).then(|| self.classes.get(((y - RULER) / HIT_ROW) as usize)).flatten();
        }
        let camera = self.aim.with(|camera| *camera)?;
        self.rows.get(camera.lane_at(y - self.head)?)?.class.as_ref()
    }

    /// The hit whose line is under the pointer: the nearest of the drum it's
    /// over, else of any other's; `slack` pixels further than a mouse reaches.
    #[must_use]
    pub fn hit_at(&self, at: tool::Point, slack: f64) -> Option<&Mark> {
        let camera = self.aim.with(|camera| *camera)?;
        let class = self.class_at(at.y);
        // In a hit row only that row's are there to press.
        let any = at.y >= self.head;
        let first = self.marks.partition_point(|mark| camera.x_of(mark.at) < at.x - NEAR.0 - slack);
        self.marks[first..]
            .iter()
            .take_while(|mark| camera.x_of(mark.at) <= at.x + NEAR.0 + slack)
            .filter_map(|mark| {
                let far = (camera.x_of(mark.at) - at.x).abs();
                let own = class == Some(&mark.class);
                (far <= slack + if own { NEAR.0 } else { NEAR.1 } && (own || any)).then_some((!own, far, mark))
            })
            .min_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)))
            .map(|(_, _, mark)| mark)
    }

    /// What plays on each mic edited with `row`.
    fn mics(&self, row: usize) -> Vec<&[Item]> {
        let Some((plays, _)) = &self.audio else { return Vec::new() };
        self.together(row)
            .into_iter()
            .filter_map(|row| plays.get(row))
            .map(|items| items.as_slice())
            .collect()
    }

    /// The slice playing at `at` taken out of the mics edited with `row`.
    #[must_use]
    pub fn taken_out(&self, row: usize, at: f64) -> Vec<ItemAction> {
        let Some((_, items)) = &self.audio else { return Vec::new() };
        cuts::taken_out(&self.mics(row), items, at)
    }

    /// Where a cut at `x` goes: a little before the hit it's near, or there.
    #[must_use]
    pub fn cut_at(&self, x: f64, free: bool) -> Option<f64> {
        let camera = self.aim.with(|camera| *camera)?;
        let first = self.marks.partition_point(|mark| camera.x_of(mark.at) < x - NEAR.0);
        let far = |mark: &Mark| (camera.x_of(mark.at) - x).abs();
        let hit = self.marks[first..]
            .iter()
            .take_while(|mark| camera.x_of(mark.at) <= x + NEAR.0)
            .min_by(|a, b| far(a).total_cmp(&far(b)));
        Some(hit.filter(|_| !free).map_or(camera.time_at(x), |mark| mark.at - self.lead).max(0.0))
    }

    /// The mics edited with `row`, cut at `moments`.
    #[must_use]
    pub fn sliced(&self, row: usize, moments: &[f64]) -> Vec<ItemAction> {
        let Some((_, items)) = &self.audio else { return Vec::new() };
        cuts::sliced(&self.mics(row), moments, &mut Ids::after(items))
    }

    /// The gaps the edit left between slices filled, on the mics edited with
    /// `row`: never a stop of the recording's own.
    #[must_use]
    pub fn filled(&self, row: usize, span: (f64, f64)) -> Vec<ItemAction> {
        let Some((_, items)) = &self.audio else { return Vec::new() };
        let hits: Vec<f64> = self.marks.iter().map(|mark| mark.at).collect();
        // What's drawn out keeps in phase with one that hears the whole kit.
        let hears_all = |n: &usize| {
            self.rows
                .get(*n)
                .is_some_and(|row| row.class.as_ref().is_none_or(|class| class.0 == "Other"))
        };
        let leads = self.together(row).iter().position(hears_all).unwrap_or(0);
        let (edits, mut ids) = (self.mics(row), Ids::after(items));
        let sources = self
            .together(row)
            .into_iter()
            .map(|row| self.recorded.get(row).map(|items| items.as_slice()).unwrap_or_default());
        let mics: Vec<seams::Mic> = edits
            .iter()
            .zip(sources)
            .map(|(edit, source)| seams::Mic { edit, source })
            .collect();
        let open = cuts::left_open(&mics, items, span);
        // None said is everywhere, to the engine.
        if open.is_empty() {
            return Vec::new();
        }
        let (actions, _) = seams::gaps_filled(&mics, &open, (&hits, &self.struck), leads, &mut || ids.take());
        cuts::on_whole(&edits, items, actions)
    }

    /// The edge under the pointer, near enough to take hold of.
    fn edge_at(&self, at: tool::Point) -> Option<(usize, Edge)> {
        let camera = self.aim.with(|camera| *camera)?;
        let row = camera.lane_at(at.y - self.head).filter(|_| at.y >= self.head)?;
        // A step in from the edge, so a press on it finds the slice.
        let near = |x: f64| self.edge_of(row, camera.time_at(x));
        let slice = |x: f64| {
            self.slice_at(row, camera.time_at(x))
                .filter(|slice| (slice.to - slice.from) * camera.zoom >= EDGE.1)
        };
        [0.0, -EDGE.0, EDGE.0]
            .into_iter()
            .filter_map(|step| slice(at.x + step).and_then(|_| near(at.x + step)))
            .find(|edge| (camera.x_of(edge.at()) - at.x).abs() <= EDGE.0)
            .map(|edge| (row, edge))
    }

    /// The edge nearest `at` on `row`: none where a comp goes from one take
    /// to the next, which is no item's edge.
    fn edge_of(&self, row: usize, at: f64) -> Option<Edge> {
        let (plays, items) = self.audio.as_ref()?;
        let edge = cuts::edge(plays.get(row)?, at)?;
        let whole = |on: &&[Item]| {
            let (left, right) = edge.sides(on);
            left.into_iter().chain(right).all(|piece| cuts::whole(items, piece))
        };
        self.mics(row).iter().all(whole).then_some(edge)
    }

    /// What `held`, dragged to `x` as `camera` looks, does to the audio.
    fn cutting(&self, held: &Cutting, x: f64, camera: &Camera) -> Vec<ItemAction> {
        let Some((_, items)) = &self.audio else { return Vec::new() };
        let mics = self.mics(held.row);
        let to = camera.time_at(x);
        let actions = match held.does {
            Does::Slip => cuts::slipped(&mics, camera.time_at(held.from), (x - held.from) / camera.zoom),
            Does::Trim(edge) => cuts::trimmed(&mics, edge, edge.at() + (x - held.from) / camera.zoom),
            // Both sides of a seam; from the end of one that meets no other.
            Does::Fade(
                edge @ Edge {
                    ends: Some(_),
                    starts: Some(_),
                },
            ) => cuts::faded(&mics, edge, 2.0 * (to - edge.at()).abs()),
            Does::Fade(edge) => cuts::faded(&mics, edge, (to - edge.at()).abs()),
        };
        cuts::on_whole(&mics, items, actions)
    }

    /// What the lines of the items are read from.
    fn song<'a>(&'a self, items: &'a Items) -> lines::Song<'a> {
        lines::Song {
            items,
            automation: &self.automation,
            tempo: &self.tempo,
        }
    }

    /// The items playing at `at` on the rows edited with `row`, whole.
    fn items_at(&self, row: usize, at: f64) -> Vec<&Item> {
        let Some((_, items)) = &self.audio else { return Vec::new() };
        self.picked(row, at).into_iter().filter_map(|id| items.get(id)).collect()
    }

    /// What `held`, dragged to `at`, does to the line it's on.
    fn riding(&self, held: &lines::Grab, row: usize, at: tool::Point, camera: &Camera) -> Comes {
        let Some((_, items)) = &self.audio else { return Comes::Nothing };
        let to = (camera.time_at(at.x), lines::height(at.y, self.head + camera.y_of(row), camera));
        let together = self.items_at(row, held.at.0);
        lines::dragged(self.song(items), self.line, held, &together, self.points.as_ref(), to)
    }

    /// What `comes` is drawn as, and what it says at `at`.
    fn drawn(&self, comes: Comes, at: tool::Point, camera: &Camera) -> Vec<Act> {
        let Some((_, items)) = &self.audio else { return Vec::new() };
        let said = lines::said(self.song(items), self.line, &comes).map(|said| Act::Said(camera.time_at(at.x), at.y, said));
        let act = match comes {
            Comes::Ride(action) => Act::Ride(action),
            Comes::Gain(actions) => Act::Cut(actions),
            Comes::Pick(points) => Act::Points(points),
            Comes::Nothing => return Vec::new(),
        };
        [act].into_iter().chain(said).collect()
    }

    /// The sound of the mics edited with `row` pinned, or taken from `note`
    /// to `to`.
    fn pulling(&self, row: usize, note: f64, to: f64, moved: bool) -> Vec<ItemAction> {
        let Some((_, items)) = &self.audio else { return Vec::new() };
        let mics = self.mics(row);
        let actions = if moved {
            pins::pulled(&mics, note, to)
        } else {
            pins::pinned(&mics, note)
        };
        cuts::on_whole(&mics, items, actions)
    }

    /// The hits in a band from `a` to `b`: those of the drums it goes over,
    /// or of every one, over mics that hear them all.
    #[must_use]
    pub fn banded(&self, a: tool::Point, b: tool::Point, camera: &Camera) -> Picked {
        let (top, bottom) = (a.y.min(b.y), a.y.max(b.y));
        let rows = self.classes.iter().enumerate().filter(|(n, _)| {
            let y = RULER + *n as f64 * HIT_ROW;
            y < bottom.min(self.head) && y + HIT_ROW > top
        });
        let mut wanted: Vec<&ClassLabel> = rows.map(|(_, class)| class).collect();
        let mut all = false;
        for (n, row) in self.rows.iter().enumerate() {
            let y = self.head + camera.y_of(n);
            if y < bottom && y + camera.lane > top.max(self.head) {
                wanted.extend(&row.class);
                all |= row.class.is_none();
            }
        }
        within(&self.marks, (camera.time_at(a.x), camera.time_at(b.x)), |class| {
            all || wanted.contains(&class)
        })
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

/// The audio taken hold of on `row`, `from` pixels across.
#[derive(Debug, Clone, PartialEq)]
struct Cutting {
    row: usize,
    from: f64,
    does: Does,
    moved: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Does {
    Slip,
    Trim(Edge),
    Fade(Edge),
}

/// What the pointer is in the middle of.
#[derive(Debug, Clone, PartialEq)]
enum Holding {
    /// The lanes, held by the middle button: they follow it.
    Pan {
        from: tool::Point,
        camera: Camera,
    },
    /// The ruler: the playhead goes where it's let go.
    Seek,
    /// Picked hits, taken hold of here; `one` alone is picked if it's let go
    /// where it was pressed.
    Carry {
        from: tool::Point,
        one: EventId,
        moved: bool,
    },
    Cut(Cutting),
    /// An item's line on `row`.
    Ride {
        row: usize,
        from: tool::Point,
        grab: lines::Grab,
        moved: bool,
    },
    /// The sound at `note` on `row`, pinned already or about to be.
    Pull {
        row: usize,
        from: f64,
        note: f64,
        pinned: bool,
        moved: bool,
    },
    /// A take lane, from this second of it.
    Swipe {
        row: usize,
        from: tool::Point,
        at: f64,
        moved: bool,
    },
    /// A rubber band from here, adding to `kept`; let go where it was
    /// pressed, a click.
    Band {
        from: tool::Point,
        kept: Picked,
        moved: bool,
    },
}

impl Holding {
    /// Held where it was in the song, once the camera goes from `was` to
    /// `now` with the pointer at `at`.
    fn carried(&mut self, was: &Camera, now: &Camera, head: f64, at: tool::Point) {
        let across = |x: f64| now.x_of(was.time_at(x));
        let down = |y: f64| {
            if y < head {
                y
            } else {
                head + (y - head + was.top) / was.lane * now.lane - now.top
            }
        };
        match self {
            Holding::Pan { from, camera } => (*from, *camera) = (at, *now),
            Holding::Seek => {}
            Holding::Carry { from, .. } => from.x = across(from.x),
            Holding::Cut(cutting) => cutting.from = across(cutting.from),
            Holding::Pull { from, .. } => *from = across(*from),
            Holding::Ride { from, .. } | Holding::Swipe { from, .. } => (from.x, from.y) = (across(from.x), down(from.y)),
            Holding::Band { from, .. } => (from.x, from.y) = (across(from.x), down(from.y)),
        }
    }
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

    #[cfg(test)]
    pub fn scene(&self) -> SceneRef {
        self.scene.clone()
    }

    /// The pointer over the lanes, nothing pressed: where the slice tool
    /// would cut, and an edge it would take hold of.
    fn hovered(&self, at: tool::Point) -> Out<Act> {
        let scene = self.scene.borrow();
        let on = scene.audio.is_some() && at.y >= scene.head;
        let row = scene
            .aim
            .with(|camera| *camera)
            .and_then(|camera| camera.lane_at(at.y - scene.head))
            .filter(|row| on && *row < scene.rows.len());
        let row = row.filter(|row| scene.rows[*row].take.is_none());
        let line = match (scene.tool, row) {
            (EditTool::Slice, Some(row)) => scene
                .cut_at(at.x, false)
                .map(|cut| Act::Line(cut, scene.rows[row].alone.then_some(row))),
            (EditTool::Pointer, Some(row)) if scene.hit_at(at, 0.0).is_none() => scene
                .edge_at(at)
                .map(|(_, edge)| Act::Line(edge.at(), scene.rows[row].alone.then_some(row))),
            _ => None,
        };
        Out::Preview {
            actions: line.into_iter().collect(),
            readout: None,
        }
    }

    /// The left button down on the lanes or the hit rows.
    fn pressed(&mut self, at: tool::Point, held: tool::Held, clicks: u8) -> Out<Act> {
        let scene = self.scene.borrow();
        let Some((camera, extent)) = scene.camera() else {
            return Out::Nothing;
        };
        if scene.tool == EditTool::Pointer
            && at.y >= scene.head
            && let Some(row) = camera.lane_at(at.y - scene.head)
            && let Some(slice) = scene.slice_at(row, camera.time_at(at.x))
            && scene.selected.contains(&slice.item)
            && let Some((x, y, right, bottom)) = audio_editor_canvas::fx_badge(&camera, extent.width, slice.from, slice.to)
            && (x..right).contains(&at.x)
            && (y..bottom).contains(&(at.y - scene.head - camera.y_of(row)))
        {
            return Out::Commit(vec![Act::Edit(Edit::ItemEffects(slice.item))]);
        }
        let row = camera
            .lane_at(at.y - scene.head)
            .filter(|row| at.y >= scene.head && *row < scene.rows.len());
        let time = camera.time_at(at.x);
        if let Some(row) = row.filter(|row| scene.rows[*row].take.is_some()) {
            // The second press of two: the first chose the take.
            if clicks == 1 {
                self.holding = Some(Holding::Swipe {
                    row,
                    from: at,
                    at: time,
                    moved: false,
                });
            }
            return Out::Nothing;
        }
        if let Some(row) = row.filter(|_| scene.tool.is_on_the_line())
            && let Some((_, items)) = &scene.audio
        {
            let Some(item) = scene.slice_at(row, time).and_then(|slice| items.get(slice.item)) else {
                return Out::Commit(vec![Act::Points(None)]);
            };
            let place = (time, lines::height(at.y, scene.head + camera.y_of(row), &camera));
            let took = if scene.tool == EditTool::Draw {
                if clicks > 1 {
                    return Out::Nothing;
                }
                Ok(lines::Grab {
                    item: item.id,
                    at: place,
                    does: lines::Does::Path(vec![place]),
                })
            } else {
                lines::pressed(scene.song(items), scene.line, item, place, &camera, held, clicks)
            };
            return match took {
                Ok(grab) => {
                    // A press on a point that isn't picked lets the others go.
                    let lets_go = match (&grab.does, &scene.points) {
                        (lines::Does::Point(point), Some(set)) => !set.ids.contains(point),
                        (_, points) => points.is_some(),
                    };
                    self.holding = Some(Holding::Ride {
                        row,
                        from: at,
                        grab,
                        moved: false,
                    });
                    Out::Preview {
                        actions: if lets_go { vec![Act::Points(None)] } else { Vec::new() },
                        readout: None,
                    }
                }
                Err(Comes::Ride(action)) => Out::Commit(vec![Act::Edit(Edit::Envelope(action))]),
                Err(Comes::Gain(_)) => {
                    let together = scene.items_at(row, time);
                    let actions = lines::gain_reset(&together);
                    if actions.is_empty() {
                        Out::Nothing
                    } else {
                        Out::Commit(vec![Act::Edit(Edit::Items(actions))])
                    }
                }
                Err(_) => Out::Nothing,
            };
        }
        if let Some(row) = row.filter(|_| scene.tool == EditTool::Stretch && scene.audio.is_some()) {
            let mics = scene.mics(row);
            let marker = pins::near(&mics, time, lines::NEAR / camera.zoom);
            if let (Some(marker), true) = (marker, held.alt) {
                return Out::Commit(vec![Act::Edit(Edit::Items(pins::taken_out(&mics, marker)))]);
            }
            if clicks == 1 && scene.slice_at(row, time).is_some() {
                self.holding = Some(Holding::Pull {
                    row,
                    from: at.x,
                    note: marker.unwrap_or(time),
                    pinned: marker.is_some(),
                    moved: false,
                });
            }
            return Out::Nothing;
        }
        let adds = held.shift || held.ctrl || held.meta;
        let taken = || self.taken(&scene, &camera, at, held).filter(|_| clicks == 1);
        // A cutting tool has the lanes to itself: a hit is taken by its row.
        let cut = if scene.tool == EditTool::Pointer { None } else { taken() };
        if let Some(mark) = scene.hit_at(at, 0.0).filter(|_| cut.is_none()) {
            let one = mark.id.clone();
            // The second press of two: the first did what there is to do.
            if clicks > 1 {
                return Out::Nothing;
            }
            if held.alt {
                return Out::Commit(vec![Act::Remove([one].into())]);
            }
            let mut picked = scene.picked.clone();
            if adds {
                if !picked.remove(&one) {
                    picked.insert(one);
                }
                return Out::Commit(vec![Act::Pick(picked)]);
            }
            if !picked.contains(&one) {
                picked = [one.clone()].into();
            }
            self.holding = Some(Holding::Carry {
                from: at,
                one,
                moved: false,
            });
            return Out::Preview {
                actions: vec![Act::Pick(picked)],
                readout: None,
            };
        }
        if let Some(out) = cut.or_else(taken) {
            return match out {
                Taken::Cut(actions) => Out::Commit(vec![Act::Edit(Edit::Items(actions))]),
                Taken::Held(cutting) => {
                    self.holding = Some(Holding::Cut(cutting));
                    Out::Nothing
                }
            };
        }
        if clicks > 1 {
            // Alt took a hit away with the first of them.
            return match scene.class_at(at.y).filter(|_| !held.alt) {
                Some(class) => Out::Commit(vec![Act::Add(class.clone(), camera.time_at(at.x).max(0.0))]),
                None => Out::Nothing,
            };
        }
        let kept = if adds { scene.picked.clone() } else { Picked::new() };
        self.holding = Some(Holding::Band {
            from: at,
            kept,
            moved: false,
        });
        Out::Nothing
    }

    /// What the tool in hand does to the audio pressed at `at`; the
    /// pointer, only on an edge.
    fn taken(&self, scene: &Scene, camera: &Camera, at: tool::Point, held: tool::Held) -> Option<Taken> {
        scene.audio.as_ref()?;
        let row = camera
            .lane_at(at.y - scene.head)
            .filter(|row| at.y >= scene.head && *row < scene.rows.len())?;
        let hold = |row: usize, does: Does| {
            Taken::Held(Cutting {
                row,
                from: at.x,
                does,
                moved: false,
            })
        };
        let time = camera.time_at(at.x);
        match scene.tool {
            EditTool::Pointer => scene.edge_at(at).map(|(row, edge)| hold(row, Does::Trim(edge))),
            EditTool::Slice => {
                let actions = scene.sliced(row, &[scene.cut_at(at.x, held.alt)?]);
                (!actions.is_empty()).then_some(Taken::Cut(actions))
            }
            EditTool::Slip => scene.slice_at(row, time).map(|_| hold(row, Does::Slip)),
            EditTool::Trim => scene.edge_of(row, time).map(|edge| hold(row, Does::Trim(edge))),
            EditTool::Fade => scene.edge_of(row, time).map(|edge| hold(row, Does::Fade(edge))),
            // Taken before this: they have the lanes to themselves.
            EditTool::Level | EditTool::Draw | EditTool::Stretch => None,
        }
    }

    /// The pointer at `at` as `camera` looks, with the left button down on
    /// hits or lanes.
    fn dragged(&mut self, at: tool::Point, camera: &Camera) -> Out<Act> {
        let scene = self.scene.borrow();
        match &mut self.holding {
            Some(Holding::Carry { from, moved, .. }) => {
                *moved |= (at.x - from.x).abs() >= DRAG;
                let by = (at.x - from.x) / camera.zoom;
                if *moved {
                    Out::Preview {
                        actions: vec![Act::Carry(by)],
                        readout: None,
                    }
                } else {
                    Out::Nothing
                }
            }
            Some(Holding::Cut(cutting)) => {
                cutting.moved |= (at.x - cutting.from).abs() >= DRAG;
                if cutting.moved {
                    Out::Preview {
                        actions: vec![Act::Cut(scene.cutting(cutting, at.x, camera))],
                        readout: None,
                    }
                } else {
                    Out::Nothing
                }
            }
            Some(Holding::Ride { row, from, grab, moved }) => {
                *moved |= (at.x - from.x).hypot(at.y - from.y) >= DRAG;
                let place = (camera.time_at(at.x), lines::height(at.y, scene.head + camera.y_of(*row), camera));
                if let lines::Does::Path(path) = &mut grab.does {
                    lines::drawn_on(path, place);
                }
                if !*moved {
                    return Out::Nothing;
                }
                let mut actions = scene.drawn(scene.riding(grab, *row, at, camera), at, camera);
                if grab.does == lines::Does::Band {
                    actions.push(Act::Band(Marquee {
                        from: grab.at.0,
                        to: camera.time_at(at.x),
                        top: from.y,
                        bottom: at.y,
                    }));
                }
                Out::Preview { actions, readout: None }
            }
            Some(Holding::Pull {
                row, from, note, moved, ..
            }) => {
                *moved |= (at.x - *from).abs() >= DRAG;
                if !*moved {
                    return Out::Nothing;
                }
                let to = *note + (at.x - *from) / camera.zoom;
                Out::Preview {
                    actions: vec![Act::Cut(scene.pulling(*row, *note, to, true))],
                    readout: None,
                }
            }
            Some(Holding::Swipe {
                row,
                from,
                at: began,
                moved,
            }) => {
                *moved |= (at.x - from.x).abs() >= DRAG;
                if !*moved {
                    return Out::Nothing;
                }
                Out::Preview {
                    actions: vec![Act::Swipe(*row, *began, camera.time_at(at.x))],
                    readout: None,
                }
            }
            Some(Holding::Band { from, kept, moved }) => {
                *moved |= (at.x - from.x).hypot(at.y - from.y) >= DRAG;
                if !*moved {
                    return Out::Nothing;
                }
                let band = Marquee {
                    from: camera.time_at(from.x),
                    to: camera.time_at(at.x),
                    top: from.y,
                    bottom: at.y,
                };
                let picked = kept.union(&scene.banded(*from, at, camera)).cloned().collect();
                Out::Preview {
                    actions: vec![Act::Band(band), Act::Pick(picked)],
                    readout: None,
                }
            }
            _ => Out::Nothing,
        }
    }

    /// The wheel turned. In the middle of a drag, the drag goes on, held
    /// where it was in the song.
    fn wheeled(&mut self, at: tool::Point, turned: (f64, f64), held: tool::Held) -> Out<Act> {
        let (head, looks) = {
            let scene = self.scene.borrow();
            (scene.head, scene.camera())
        };
        let Some((camera, extent)) = looks else { return Out::Nothing };
        let now = wheeled(camera, &extent, (at.x, at.y - head), turned, held);
        let mut actions = vec![Act::Look(now)];
        let Some(holding) = &mut self.holding else {
            return Out::Commit(actions);
        };
        holding.carried(&camera, &now, head, at);
        if matches!(holding, Holding::Seek) {
            actions.push(Act::Line(now.time_at(at.x).max(0.0), None));
        } else if let Out::Preview { actions: drawn, .. } = self.dragged(at, &now) {
            actions.extend(drawn);
        }
        Out::Preview { actions, readout: None }
    }

    fn answer(&mut self, input: &Input) -> Out<Act> {
        let Some((camera, extent)) = self.scene.borrow().camera() else {
            return Out::Nothing;
        };
        if let Input::Press { button, .. } = input {
            // The menu waits until what's held is let go of.
            if *button == Button::Right && self.holding.is_some() {
                return Out::Nothing;
            }
            self.holding = None;
        }
        let time = |x: f64| camera.time_at(x).max(0.0);
        let line = |x: f64| Out::Preview {
            actions: vec![Act::Line(time(x), None)],
            readout: None,
        };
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
            } if at.y < RULER => {
                self.holding = Some(Holding::Seek);
                line(at.x)
            }
            Input::Press {
                at,
                button: Button::Left,
                held,
                clicks,
                ..
            } => self.pressed(*at, *held, *clicks),
            Input::Press {
                at, button: Button::Right, ..
            } if at.y >= RULER => {
                let scene = self.scene.borrow();
                // On a hit that isn't picked, it alone is.
                let picks = scene
                    .hit_at(*at, 0.0)
                    .filter(|mark| !scene.picked.contains(&mark.id))
                    .map(|mark| Act::Pick([mark.id.clone()].into()));
                Out::Commit(picks.into_iter().chain([Act::Menu(*at)]).collect())
            }
            Input::Press { .. } => Out::Nothing,
            Input::Move { at, .. } => match &self.holding {
                Some(Holding::Pan { from, camera }) => Out::Preview {
                    actions: vec![Act::Look(camera.scrolled(from.x - at.x, from.y - at.y, &extent))],
                    readout: None,
                },
                Some(Holding::Seek) => line(at.x),
                Some(_) => self.dragged(*at, &camera),
                None => Out::Nothing,
            },
            Input::Release { at, .. } => {
                // Whether it was dragged at all, said for where it's let go.
                let _ = self.dragged(*at, &camera);
                let scene = self.scene.borrow();
                Out::Commit(match self.holding.take() {
                    Some(Holding::Seek) => vec![Act::Edit(Edit::Seek(time(at.x)))],
                    Some(Holding::Carry { from, moved: true, .. }) => vec![Act::Carried((at.x - from.x) / camera.zoom)],
                    Some(Holding::Carry { one, .. }) => vec![Act::Pick([one].into())],
                    Some(Holding::Band { from, kept, moved: true }) => {
                        vec![Act::Pick(kept.union(&scene.banded(from, *at, &camera)).cloned().collect())]
                    }
                    Some(Holding::Cut(cutting)) if cutting.moved => {
                        let actions = scene.cutting(&cutting, at.x, &camera);
                        if actions.is_empty() {
                            Vec::new()
                        } else {
                            vec![Act::Edit(if cutting.does == Does::Slip {
                                Edit::Slipped(actions)
                            } else {
                                Edit::Items(actions)
                            })]
                        }
                    }
                    Some(Holding::Ride {
                        row, grab, moved: true, ..
                    }) => match scene.riding(&grab, row, *at, &camera) {
                        Comes::Ride(action) => vec![Act::Edit(Edit::Envelope(action))],
                        Comes::Gain(actions) => vec![Act::Edit(Edit::Items(actions))],
                        Comes::Pick(points) => vec![Act::Points(points)],
                        Comes::Nothing => Vec::new(),
                    },
                    Some(Holding::Ride { grab, .. }) => vec![Act::Edit(Edit::Select(vec![grab.item]))],
                    Some(Holding::Pull {
                        row,
                        from,
                        note,
                        pinned,
                        moved,
                    }) => {
                        let to = note + (at.x - from) / camera.zoom;
                        let actions = if moved || !pinned {
                            scene.pulling(row, note, to, moved)
                        } else {
                            Vec::new()
                        };
                        if actions.is_empty() {
                            Vec::new()
                        } else {
                            vec![Act::Edit(Edit::Items(actions))]
                        }
                    }
                    Some(Holding::Swipe { row, at: began, moved, .. }) => {
                        let row = &scene.rows[row];
                        let to = if moved { camera.time_at(at.x) } else { began };
                        row.take
                            .map(|lane| {
                                Act::Edit(Edit::Swipe {
                                    track: row.track,
                                    lane,
                                    from: began.max(0.0),
                                    to: to.max(0.0),
                                })
                            })
                            .into_iter()
                            .collect()
                    }
                    Some(Holding::Cut(_)) => clicked(&scene, &camera, *at, Picked::new()),
                    Some(Holding::Band { kept, .. }) => clicked(&scene, &camera, *at, kept),
                    Some(Holding::Pan { .. }) => Vec::new(),
                    None => return Out::Nothing,
                })
            }
            Input::Wheel { at, lines, across, held } => self.wheeled(*at, (*lines, *across), *held),
            Input::Cancel => {
                self.holding = None;
                Out::Cancel
            }
            Input::Hover { at, .. } => self.hovered(*at),
            Input::Key { .. } => Out::Nothing,
        }
    }
}

enum Taken {
    Cut(Vec<ItemAction>),
    Held(Cutting),
}

/// What a click at `at`, on no hit, comes to: the playhead there, and what
/// plays there picked.
fn clicked(scene: &Scene, camera: &Camera, at: tool::Point, kept: Picked) -> Vec<Act> {
    let time = camera.time_at(at.x);
    let mut acts = vec![Act::Pick(kept), Act::Edit(Edit::Seek(time.max(0.0)))];
    if let Some(row) = camera.lane_at(at.y - scene.head).filter(|_| at.y >= scene.head) {
        acts.push(Act::Edit(Edit::Select(scene.picked(row, time))));
    }
    acts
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
            .flat_map(|over| {
                [
                    pick(over, Trigger::default()),
                    pick(over, Trigger::Wheel),
                    pick(over, Trigger::press(Button::Right, 1)),
                    pick(over, Trigger::press(Button::Middle, 1)),
                ]
            })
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

    fn marks(&self, _: &Geometry) -> Vec<tool::Mark> {
        Vec::new()
    }

    fn input(&mut self, _: &Geometry, input: &Input) -> Out<Act> {
        let out = self.answer(input);
        self.scene.borrow_mut().held = self.holding.is_some();
        out
    }
}
