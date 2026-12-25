//! The pointer over the notes, as a tool: what a press, a drag and the wheel
//! do, from what's drawn and where. It reads the [`Scene`] and says [`Act`]s.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use media::MediaId;
use tool::{Anchor, Button, Geometry, Input, Mark, Out, Pick, Point, Profile, Rect, Tool, Trigger};
use vocal_tuning::{Scale, TuningAction};

use crate::gesture::{self, Drag, Part};
use crate::{Blob, Camera, Extent, Key, Picked, Take, TuningTool};

/// How far a press wanders before it's a drag, pixels.
const SLOP: f64 = 3.0;
/// The end of a note that's held as its edge, pixels: at most a quarter of it.
const EDGE: f64 = 7.0;
/// The least a note is found by, up or down from its middle, pixels.
const REACH: f64 = 8.0;

/// What's drawn, as the pointer reads it.
#[derive(Clone, Default)]
pub struct Scene {
    pub camera: Option<Camera>,
    /// The notes' box, under the ruler.
    pub extent: Option<Extent>,
    /// How far down the notes begin.
    pub head: f64,
    pub takes: Rc<Vec<Take>>,
    pub blobs: Rc<Vec<Blob>>,
    pub picked: Picked,
    pub tool: TuningTool,
    /// What a drag up or down lands on; none, anywhere.
    pub snaps: Option<Scale>,
}

pub type SceneRef = Rc<RefCell<Scene>>;

#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    /// The camera, moved: the window's own, at once.
    Look(Camera),
    /// Drawn while it's held; one edit when it's let go.
    Tune(Vec<TuningAction>),
    Pick(Picked),
    /// The box being swept, in the surface's pixels.
    Sweep(Rect),
    Seek(f64),
}

impl Scene {
    /// Where it looks and at what, once both are known.
    #[must_use]
    pub fn looks(&self) -> Option<(Camera, Extent)> {
        Some((self.camera?, self.extent?))
    }

    /// The note under a point of the notes' box, and which part of it. The
    /// nearest in pitch, of two sung at once.
    #[must_use]
    pub fn at(&self, x: f64, y: f64) -> Option<(Blob, Part)> {
        let camera = self.camera?;
        let away = |blob: &Blob| (camera.y_of(blob.note.pitch()) - y).abs();
        let reach = (camera.row * 0.5).max(REACH);
        let found = self
            .blobs
            .iter()
            .filter(|blob| camera.x_of(blob.from) - 2.0 <= x && x <= camera.x_of(blob.to) + 2.0 && away(blob) <= reach)
            .min_by(|a, b| away(a).total_cmp(&away(b)))?;
        let (from, to) = (camera.x_of(found.from), camera.x_of(found.to));
        let edge = EDGE.min((to - from) / 4.0);
        let (left, right) = match self.takes.get(found.take).is_some_and(Take::backwards) {
            true => (Part::End, Part::Start),
            false => (Part::Start, Part::End),
        };
        let part = if x < from + edge {
            left
        } else if x > to - edge {
            right
        } else {
            Part::Body
        };
        Some((*found, part))
    }

    /// The notes a box in the notes' own pixels touches.
    fn within(&self, (x0, y0): (f64, f64), (x1, y1): (f64, f64)) -> Picked {
        let Some(camera) = self.camera else { return Picked::new() };
        let (left, right, top, foot) = (x0.min(x1), x0.max(x1), y0.min(y1), y0.max(y1));
        self.blobs
            .iter()
            .filter(|blob| camera.x_of(blob.to) >= left && camera.x_of(blob.from) <= right)
            .filter(|blob| (top..=foot).contains(&camera.y_of(blob.note.pitch())))
            .map(|blob| blob.key)
            .collect()
    }
}

/// What a wheel turn does with which keys held, as the other editors' do.
#[must_use]
pub fn wheeled(camera: Camera, extent: &Extent, (x, y): (f64, f64), (lines, across): (f64, f64), held: tool::Held) -> Camera {
    if across != 0.0 && lines == 0.0 {
        return camera.scrolled(across.signum() * extent.width / 12.0, 0.0, extent);
    }
    let step = 1.25f64.powf(-lines.clamp(-4.0, 4.0));
    match (held.ctrl || held.meta, held.shift, held.alt) {
        (false, false, false) => camera.scrolled(0.0, lines * 48.0, extent),
        (false, true, false) => camera.scrolled(lines * extent.width / 12.0, 0.0, extent),
        (false, false, true) => camera.rows_zoomed(step, y, extent),
        _ => camera.zoomed(step, x, extent),
    }
}

/// Which way a drag of a note goes: decided once, by where it first goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    Undecided,
    Pitch,
    Time,
}

/// What the pointer is in the middle of.
#[derive(Debug, Clone, PartialEq)]
enum Holding {
    /// The view, held by the middle button.
    Pan { from: Point, camera: Camera },
    /// The ruler.
    Seek,
    Note {
        from: Point,
        blob: Blob,
        part: Part,
        picked: Picked,
        way: Way,
        /// What each picked item's take plays: another take playing by the
        /// time it's let go has other notes by the same numbers.
        sources: Sources,
    },
    /// Swept over nothing: the notes it touches, on top of those kept.
    Sweep { from: Point, kept: Picked },
    /// Done with on the press.
    Spent,
}

/// What each item played as its notes were picked up.
type Sources = BTreeMap<item::ItemId, MediaId>;

/// The one pointer tool.
pub struct Hand {
    scene: SceneRef,
    holding: Option<Holding>,
}

pub const HAND: &str = "fts.tuning";
/// The ruler and waveform, then the notes: the two it's picked over.
pub const HEAD: &str = "tuning-ruler";
pub const NOTES: &str = "tuning-notes";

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
        name: "note editor".into(),
        picks: [HEAD, NOTES]
            .into_iter()
            .flat_map(|over| {
                let middle = Trigger::Press {
                    button: Button::Middle,
                    clicks: None,
                };
                [Trigger::default(), middle, Trigger::Wheel].map(|on| pick(over, on))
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
        anchors: vec![at(HEAD, 0.0, head), at(NOTES, head, height - head)],
        ..Geometry::default()
    }
}

/// The notes a press on `key` works on: all that are picked when it's one of
/// them, else it alone; `more` adds it to them, or takes it out.
fn pressed(picked: &Picked, key: Key, more: bool) -> Picked {
    let mut out = picked.clone();
    match (more, picked.contains(&key)) {
        (true, true) => {
            out.remove(&key);
        }
        (true, false) => {
            out.insert(key);
        }
        (false, true) => {}
        (false, false) => out = Picked::from([key]),
    }
    out
}

/// The recording the take of a note's item plays.
fn playing(scene: &Scene, key: Key) -> Option<MediaId> {
    let take = scene.takes.iter().find(|take| take.item == key.item)?;
    Some(take.source.clone())
}

/// The note `pressed`, as it is now: undone, or changed by somebody else, as
/// it's held, a drag goes on from there. In the piece of its item nearest
/// where it was. None once it's gone, or its item plays another recording
/// than it did (`sources`).
fn held_now(scene: &Scene, pressed: &Blob, sources: &Sources) -> Option<Blob> {
    if playing(scene, pressed.key).as_ref() != sources.get(&pressed.key.item) {
        return None;
    }
    let away = |blob: &Blob| (blob.from - pressed.from).abs();
    let pieces = scene.blobs.iter().filter(|blob| blob.key == pressed.key);
    pieces.min_by(|a, b| away(a).total_cmp(&away(b))).copied()
}

/// `picked` and the note held, which a press that lets go of it has out of
/// them.
fn with_held(picked: &Picked, held: Key) -> Picked {
    picked.iter().copied().chain([held]).collect()
}

/// What each of the items of `picked` plays.
fn sources(scene: &Scene, picked: &Picked) -> Sources {
    picked.iter().filter_map(|key| Some((key.item, playing(scene, *key)?))).collect()
}

/// Those of `picked` that are there still, of the recordings they were
/// picked in (`sources`).
fn still_there(scene: &Scene, picked: &Picked, sources: &Sources) -> Picked {
    let is_there = |key: &Key| scene.blobs.iter().any(|blob| blob.key == *key) && playing(scene, *key).as_ref() == sources.get(&key.item);
    picked.iter().copied().filter(is_there).collect()
}

/// The actions a drag of a note comes to now, and what the readout says.
fn dragged(
    scene: &Scene,
    camera: &Camera,
    (from, to): (Point, Point),
    (blob, part): (&Blob, Part),
    picked: &Picked,
    way: Way,
    held: tool::Held,
) -> (Vec<TuningAction>, String) {
    let drag = Drag {
        seconds: (to.x - from.x) / camera.zoom,
        semitones: (from.y - to.y) / camera.row,
        up: from.y - to.y,
    };
    let actions = match (scene.tool, way) {
        (TuningTool::Main, Way::Pitch) => {
            let scale = scene.snaps.filter(|_| !(held.shift || held.alt));
            gesture::pitched(&scene.takes, picked, &blob.note, drag.semitones, scale)
        }
        (TuningTool::Main, Way::Time) => gesture::placed(&scene.takes, picked, blob, part, drag.seconds),
        // A held Shift turns it a tenth as far.
        (tool, _) => gesture::valued(&scene.takes, picked, tool, if held.shift { drag.up / 10.0 } else { drag.up }),
    };
    let after = crate::applied(&scene.takes, &actions).ok();
    let note = after
        .iter()
        .flatten()
        .find(|(item, _)| *item == blob.key.item)
        .and_then(|(_, tuning)| tuning.note(blob.key.note).copied())
        .unwrap_or(blob.note);
    let said = if (scene.tool, way) == (TuningTool::Main, Way::Time) {
        let sung = if part == Part::End { note.edit.end } else { note.edit.start };
        // Played backwards, what's sooner in the recording is later here.
        let is_back = scene.takes.get(blob.take).is_some_and(Take::backwards);
        let moved = if is_back { 0.0 - sung } else { sung };
        format!("{:+.0} ms", moved * 1e3)
    } else {
        gesture::readout(scene.tool, &note)
    };
    (actions, said)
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
        let Some((camera, extent)) = scene.looks() else {
            return Out::Nothing;
        };
        let head = scene.head;
        let time = |x: f64| camera.time_at(x).max(0.0);
        let show = |act: Act, readout: Option<String>| Out::Preview {
            actions: vec![act],
            readout,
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
            } if at.y < head => {
                self.holding = Some(Holding::Seek);
                show(Act::Seek(time(at.x)), None)
            }
            Input::Press {
                at,
                button: Button::Left,
                held,
                clicks,
                ..
            } => {
                let more = held.ctrl || held.meta;
                let Some((blob, part)) = scene.at(at.x, at.y - head) else {
                    let kept = if more || held.shift { scene.picked.clone() } else { Picked::new() };
                    self.holding = Some(Holding::Sweep {
                        from: *at,
                        kept: kept.clone(),
                    });
                    return show(Act::Pick(kept), None);
                };
                if scene.tool == TuningTool::Split {
                    self.holding = Some(Holding::Spent);
                    let cut = gesture::cut(&scene.takes, &blob, camera.time_at(at.x));
                    return Out::Commit(cut.map(|cut| Act::Tune(vec![cut])).into_iter().collect());
                }
                let picked = pressed(&scene.picked, blob.key, more);
                if *clicks > 1 {
                    self.holding = Some(Holding::Spent);
                    let back = gesture::put_back(&scene.takes, &picked, scene.tool, part, &blob);
                    return Out::Commit(vec![Act::Pick(picked), Act::Tune(back)]);
                }
                self.holding = Some(Holding::Note {
                    from: *at,
                    blob,
                    part,
                    picked: picked.clone(),
                    way: Way::Undecided,
                    sources: sources(&scene, &with_held(&picked, blob.key)),
                });
                show(Act::Pick(picked), Some(gesture::readout(scene.tool, &blob.note)))
            }
            Input::Press { .. } => Out::Nothing,
            Input::Move { at, held } => match &mut self.holding {
                Some(Holding::Pan { from, camera }) => show(Act::Look(camera.scrolled(from.x - at.x, from.y - at.y, &extent)), None),
                Some(Holding::Seek) => show(Act::Seek(time(at.x)), None),
                Some(Holding::Sweep { from, kept }) => {
                    let mut picked = scene.within((from.x, from.y - head), (at.x, at.y - head));
                    picked.extend(kept.iter().copied());
                    let swept = Rect {
                        x: from.x.min(at.x),
                        y: from.y.min(at.y),
                        w: (at.x - from.x).abs(),
                        h: (at.y - from.y).abs(),
                    };
                    Out::Preview {
                        actions: vec![Act::Sweep(swept), Act::Pick(picked)],
                        readout: None,
                    }
                }
                Some(Holding::Note {
                    from,
                    blob,
                    part,
                    picked,
                    way,
                    sources,
                }) => {
                    let Some(blob) = held_now(&scene, blob, sources) else {
                        self.holding = Some(Holding::Spent);
                        return Out::Cancel;
                    };
                    let (across, down) = ((at.x - from.x).abs(), (at.y - from.y).abs());
                    if *way == Way::Undecided {
                        if across.max(down) < SLOP {
                            return Out::Nothing;
                        }
                        let time = scene.tool == TuningTool::Main && (*part != Part::Body || across > down);
                        *way = if time { Way::Time } else { Way::Pitch };
                    }
                    let (actions, said) = dragged(
                        &scene,
                        &camera,
                        (*from, *at),
                        (&blob, *part),
                        &still_there(&scene, picked, sources),
                        *way,
                        *held,
                    );
                    show(Act::Tune(actions), Some(said))
                }
                Some(Holding::Spent) | None => Out::Nothing,
            },
            Input::Release { at, held } => match self.holding.take() {
                Some(Holding::Seek) => Out::Commit(vec![Act::Seek(time(at.x))]),
                Some(Holding::Note {
                    from,
                    blob,
                    part,
                    picked,
                    way,
                    sources,
                }) if way != Way::Undecided => {
                    let now = held_now(&scene, &blob, &sources);
                    let picked = still_there(&scene, &picked, &sources);
                    let tune = now.map(|blob| Act::Tune(dragged(&scene, &camera, (from, *at), (&blob, part), &picked, way, *held).0));
                    Out::Commit(tune.into_iter().collect())
                }
                Some(Holding::Sweep { from, kept }) => {
                    let mut picked = Picked::new();
                    if (at.x - from.x).abs().max((at.y - from.y).abs()) >= SLOP {
                        picked = scene.within((from.x, from.y - head), (at.x, at.y - head));
                    }
                    picked.extend(kept);
                    Out::Commit(vec![Act::Pick(picked)])
                }
                Some(_) => Out::Commit(Vec::new()),
                None => Out::Nothing,
            },
            Input::Wheel { at, lines, across, held } => Out::Commit(vec![Act::Look(wheeled(
                camera,
                &extent,
                (at.x, at.y - head),
                (*lines, *across),
                *held,
            ))]),
            Input::Hover { at, .. } => {
                let over = (at.y >= head).then(|| scene.at(at.x, at.y - head)).flatten();
                let cursor = match (over, scene.tool) {
                    (None, _) => "default",
                    (Some(_), TuningTool::Split) => "col-resize",
                    (Some((_, Part::Start | Part::End)), TuningTool::Main) => "ew-resize",
                    (Some(_), _) => "ns-resize",
                };
                Out::Cursor(cursor.into())
            }
            Input::Cancel => {
                self.holding = None;
                Out::Cancel
            }
            Input::Key { .. } => Out::Nothing,
        }
    }
}
