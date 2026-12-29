//! The mixer's pointer as a tool (`tool::Tool`, run by the tool host): a
//! press on a strip's hit area ([`crate::hit::press`]), a fader, pan or
//! knob held and dragged, let go as one edit, a double click, a folder's
//! step. What a drag or a double click with which keys held does there is
//! the value controls' mouse map's (`value_drag`: `mixer.fader`,
//! `mixer.pan`, `mixer.knob`), so fine adjust and reset are rebindable
//! with `key_bindings.bind_mouse`, and a press anywhere goes through the
//! same function whoever makes it.
//!
//! The strips it reads are the view's, shared ([`SceneRef`]), as the
//! arrangement's tools share their scene.

use std::{cell::RefCell, rc::Rc};

use tool::{Geometry, Held, Input, Mark, Out, Tool};
use value_drag::{Does, Place, ValueBindings};

use crate::gesture::{self, Feel};
use crate::hit::{self, Control, Drag, Entry, Press};
use crate::{Edit, Strip};

/// The tool's id in a profile.
pub const MIXER: &str = "fts.mixer";

/// What the mixer's tool reads: the strips shown, and the value map.
#[derive(Debug, Clone)]
pub struct Scene {
    pub strips: Vec<Strip>,
    pub values: ValueBindings,
    pub feel: Feel,
}

impl Default for Scene {
    fn default() -> Scene {
        Scene {
            strips: Vec::new(),
            values: ValueBindings::default(),
            feel: Feel::DEFAULT,
        }
    }
}

/// The scene shared by the view and its tool.
pub type SceneRef = Rc<RefCell<Scene>>;

/// What the tool asks the mixer to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    /// One edit: a button, a folder shut or opened with the timeline. Its
    /// group goes along ([`crate::gang`]).
    Edit(Edit),
    /// A control put back to where it starts, by `edit`; the other selected
    /// strips' too ([`crate::gang::put_back`]).
    Reset {
        guid: String,
        drag: Drag,
        edit: Edit,
    },
    /// Every strip's clip lamp out.
    ClearClips,
    Select {
        track: track::TrackId,
        range: bool,
        toggle: bool,
    },
    /// One edit of its strip alone, its group left: a button pressed with
    /// Alt ([`pressed_alone`]).
    EditAlone(Edit),
    /// A held control at `value`: drawn so while held (a preview), written
    /// once let go (a commit); its strip's `alone`, or its group's too.
    Set {
        guid: String,
        drag: Drag,
        value: f64,
        alone: bool,
    },
    /// A folder's own fold, for a mixer with no timeline to keep it.
    Fold {
        guid: String,
    },
    /// A strip's input list, opened.
    OpenInput {
        guid: String,
    },
    /// One of a strip's lists, opened: its sends ([`crate::sends::menu`]),
    /// its groups, its output, its modes, its effects.
    Open {
        guid: String,
        menu: hit::Menu,
    },
    /// A value typed over a strip's control: the host opens a field there,
    /// and what's typed is [`crate::entry::typed`]'s.
    Type {
        guid: String,
        entry: Entry,
    },
}

/// Whether a button pressed with `held` is its strip's alone: with Alt, as
/// the value map's factory has a fader dragged alone.
#[must_use]
pub fn pressed_alone(held: value_drag::Held) -> bool {
    held.alt
}

/// What typing over a held control's value is: its fader's level, its
/// pan, its trim (a width has no typed entry).
#[must_use]
pub fn entry_of(drag: Drag) -> Option<Entry> {
    match drag {
        Drag::Volume => Some(Entry::Volume),
        Drag::Pan => Some(Entry::Pan),
        Drag::Trim => Some(Entry::Trim),
        Drag::Send(id) => Some(Entry::Send(id)),
        Drag::Width => None,
    }
}

/// What Enter over `control` on `strip` types into, if anything: a held
/// control's value, or what a press there types (its readout, name, notes).
#[must_use]
pub fn entered(strip: &Strip, control: Control) -> Option<Entry> {
    match hit::press(control, strip) {
        Press::Hold(drag) => entry_of(drag),
        Press::Type(entry) => Some(entry),
        Press::Edit(_) | Press::Fold | Press::Open(_) | Press::ClearClips | Press::Nothing => None,
    }
}

/// The place in the value map a held control is.
#[must_use]
pub fn place_of(drag: Drag) -> Place {
    match drag {
        Drag::Volume => Place::MixerFader,
        Drag::Pan | Drag::Width => Place::MixerPan,
        Drag::Trim | Drag::Send(_) => Place::MixerKnob,
    }
}

/// The keys as the value map holds them (Cmd is Ctrl).
#[must_use]
pub fn keys(held: Held) -> value_drag::Held {
    value_drag::Held {
        ctrl: held.ctrl || held.meta,
        shift: held.shift,
        alt: held.alt,
    }
}

/// Where a press landed, by the anchors under it (topmost first): a
/// strip's hit area (`strip:<guid>@<area>`), its folder step
/// (`step:<guid>`), or the strip alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Spot {
    Area { guid: String, control: Control },
    Step { guid: String },
    Strip { guid: String },
}

/// The spot the first anchor naming one is.
#[must_use]
pub fn spot(anchors: &[String]) -> Option<Spot> {
    anchors.iter().find_map(|id| {
        if let Some(guid) = id.strip_prefix("step:") {
            return Some(Spot::Step { guid: guid.to_owned() });
        }
        let rest = id.strip_prefix("strip:")?;
        Some(match rest.split_once('@') {
            Some((guid, area)) => Spot::Area {
                guid: guid.to_owned(),
                control: Control::named(area)?,
            },
            None => Spot::Strip { guid: rest.to_owned() },
        })
    })
}

/// How far, in pixels, a press moves before it's a drag: a plain click on
/// a fader is no edit.
const A_DRAG: f32 = 2.0;

/// A held control: whose, which, where it was grabbed (its value, the
/// pointer's y), and the last value it reached.
#[derive(Debug, Clone, PartialEq)]
pub struct Grab {
    pub guid: String,
    pub drag: Drag,
    pub from: f64,
    pub from_y: f32,
    pub value: f64,
    /// Where the pointer last was.
    pub y: f32,
    /// Held fine then.
    pub fine: bool,
    /// Moved at all since the press.
    pub moved: bool,
    /// Begun as one of its group moved alone (`drag.adjust_alone`): it
    /// stays so until it's let go, whatever keys are held then.
    pub alone: bool,
}

/// What a press does on `strip` at `control`, `clicks` in a row with
/// `held`: the grab it starts (a drag the map binds), and what it says.
#[must_use]
pub fn press(
    strip: &Strip,
    control: Control,
    at_y: f32,
    held: value_drag::Held,
    clicks: u8,
    values: &ValueBindings,
) -> (Option<Grab>, Out<Act>) {
    let pressed = hit::press(control, strip);
    if let (Press::Type(Entry::Name), mixer::StripId::Track(track)) = (&pressed, strip.id) {
        return (
            None,
            Out::Commit(vec![if clicks >= 2 {
                Act::Type {
                    guid: strip.guid.clone(),
                    entry: Entry::Name,
                }
            } else {
                Act::Select {
                    track,
                    range: held.shift,
                    toggle: held.ctrl,
                }
            }]),
        );
    }
    if clicks >= 2 {
        let Press::Hold(drag) = pressed else { return (None, Out::Nothing) };
        let out = match values.double_click(place_of(drag), held) {
            Some(Does::Reset) => gesture::reset(drag, strip).map_or(Out::Nothing, |edit| {
                Out::Commit(vec![Act::Reset {
                    guid: strip.guid.clone(),
                    drag,
                    edit,
                }])
            }),
            Some(Does::TypeValue) => entry_of(drag).map_or(Out::Nothing, |entry| {
                Out::Commit(vec![Act::Type {
                    guid: strip.guid.clone(),
                    entry,
                }])
            }),
            Some(Does::Adjust | Does::AdjustFine | Does::AdjustAlone) | None => Out::Nothing,
        };
        return (None, out);
    }
    match pressed {
        Press::Edit(edit) if pressed_alone(held) => (None, Out::Commit(vec![Act::EditAlone(edit)])),
        Press::Edit(edit) => (None, Out::Commit(vec![Act::Edit(edit)])),
        Press::ClearClips => (None, Out::Commit(vec![Act::ClearClips])),
        Press::Hold(drag) if values.drag(place_of(drag), held).is_some() => {
            let from = gesture::grabbed(drag, strip);
            let alone = values.drag(place_of(drag), held) == Some(Does::AdjustAlone);
            let grab = Grab {
                guid: strip.guid.clone(),
                drag,
                from,
                from_y: at_y,
                value: from,
                y: at_y,
                fine: values.drag(place_of(drag), held) == Some(Does::AdjustFine),
                moved: false,
                alone,
            };
            (Some(grab), Out::Cursor("ns-resize".into()))
        }
        Press::Fold => (None, Out::Commit(vec![Act::Fold { guid: strip.guid.clone() }])),
        Press::Open(hit::Menu::Input) => (None, Out::Commit(vec![Act::OpenInput { guid: strip.guid.clone() }])),
        Press::Open(hit::Menu::Sends | hit::Menu::Group | hit::Menu::Output) if !strip.is_track() => (None, Out::Nothing),
        // Icons: their list lands with #856.
        Press::Open(hit::Menu::Icon) => (None, Out::Nothing),
        Press::Open(menu) => (
            None,
            Out::Commit(vec![Act::Open {
                guid: strip.guid.clone(),
                menu,
            }]),
        ),
        // Its readout, its name, its notes: typed over.
        Press::Type(entry) => (
            None,
            Out::Commit(vec![Act::Type {
                guid: strip.guid.clone(),
                entry,
            }]),
        ),
        Press::Hold(_) | Press::Nothing => (None, Out::Nothing),
    }
}

impl Grab {
    /// Taken to `y` with `held` now: fine where the map says (keys it binds
    /// to nothing keep a plain drag). The keys may change while it's held:
    /// it goes on at the new pace from where it is. Whether it's a drag yet.
    pub fn to(&mut self, y: f32, held: value_drag::Held, values: &ValueBindings, feel: Feel) -> bool {
        self.moved |= (y - self.from_y).abs() >= A_DRAG;
        if !self.moved {
            return false;
        }
        let fine = values.drag(place_of(self.drag), held) == Some(Does::AdjustFine);
        if fine != self.fine {
            (self.from, self.from_y, self.fine) = (self.value, self.y, fine);
        }
        self.value = gesture::dragged(self.drag, self.from, self.from_y, y, fine, feel);
        self.y = y;
        true
    }
}

/// The mixer's tool. Armed (the mixer's only tool), it hears the keys:
/// Enter over a control types its value.
pub struct MixerTool {
    scene: SceneRef,
    grab: Option<Grab>,
    /// The strip and control the pointer is over, as the last hover found.
    over: Option<(String, Control)>,
}

impl MixerTool {
    #[must_use]
    pub fn new(scene: SceneRef) -> MixerTool {
        MixerTool {
            scene,
            grab: None,
            over: None,
        }
    }

    fn strip(&self, guid: &str) -> Option<Strip> {
        self.scene.borrow().strips.iter().find(|strip| strip.guid == guid).cloned()
    }
}

impl Tool for MixerTool {
    type Action = Act;

    fn id(&self) -> &str {
        MIXER
    }

    fn marks(&self, _: &Geometry) -> Vec<Mark> {
        Vec::new()
    }

    fn input(&mut self, _: &Geometry, input: &Input) -> Out<Act> {
        match input {
            Input::Press {
                at,
                anchors,
                held,
                clicks,
                button,
                ..
            } => {
                self.grab = None;
                let Some(spot) = spot(anchors) else { return Out::Nothing };
                // A right press anywhere on a strip: all it has, in a list.
                if *button == tool::Button::Right {
                    let menu = match &spot {
                        Spot::Area { control, .. } if crate::passes::parameter(*control).is_some() => hit::Menu::Envelope(*control),
                        _ => hit::Menu::Strip,
                    };
                    let (Spot::Step { guid } | Spot::Strip { guid } | Spot::Area { guid, .. }) = spot;
                    return if self.strip(&guid).is_some() {
                        Out::Commit(vec![Act::Open { guid, menu }])
                    } else {
                        Out::Nothing
                    };
                }
                match spot {
                    Spot::Step { guid } => match self.strip(&guid) {
                        Some(strip) if strip.is_folder && *clicks < 2 => Out::Commit(vec![Act::Fold { guid }]),
                        Some(_) | None => Out::Nothing,
                    },
                    Spot::Strip { .. } => Out::Nothing,
                    Spot::Area { guid, control } => {
                        let Some(strip) = self.strip(&guid) else { return Out::Nothing };
                        let values = self.scene.borrow().values.clone();
                        let (grab, out) = press(&strip, control, at.y as f32, keys(*held), *clicks, &values);
                        self.grab = grab;
                        out
                    }
                }
            }
            Input::Move { at, held } => {
                let scene = self.scene.borrow();
                let Some(grab) = &mut self.grab else { return Out::Nothing };
                if !grab.to(at.y as f32, keys(*held), &scene.values, scene.feel) {
                    return Out::Nothing;
                }
                Out::Preview {
                    actions: vec![Act::Set {
                        guid: grab.guid.clone(),
                        drag: grab.drag,
                        value: grab.value,
                        alone: grab.alone,
                    }],
                    readout: None,
                }
            }
            Input::Release { at, held } => {
                let scene = self.scene.borrow();
                let Some(mut grab) = self.grab.take() else { return Out::Nothing };
                // Clicked, not dragged: as it was.
                if !grab.to(at.y as f32, keys(*held), &scene.values, scene.feel) {
                    return Out::Cancel;
                }
                Out::Commit(vec![Act::Set {
                    guid: grab.guid,
                    drag: grab.drag,
                    value: grab.value,
                    alone: grab.alone,
                }])
            }
            Input::Cancel => {
                self.grab = None;
                Out::Cancel
            }
            Input::Hover { anchors, .. } => {
                self.over = match spot(anchors) {
                    Some(Spot::Area { guid, control }) => Some((guid, control)),
                    Some(Spot::Step { .. } | Spot::Strip { .. }) | None => None,
                };
                Out::Nothing
            }
            Input::Key { name, .. } if name == "Enter" => {
                let Some((guid, control)) = self.over.clone() else {
                    return Out::Pass;
                };
                let Some(strip) = self.strip(&guid) else { return Out::Pass };
                entered(&strip, control).map_or(Out::Pass, |entry| Out::Commit(vec![Act::Type { guid, entry }]))
            }
            Input::Wheel { .. } | Input::Key { .. } => Out::Nothing,
        }
    }
}

/// The profile that gives the mixer's tool every left and right press on a
/// strip or its step.
#[must_use]
pub fn profile() -> tool::Profile {
    let pick = |over: &str, button| tool::Pick {
        over: over.into(),
        held: None,
        on: tool::Trigger::Press { button, clicks: None },
        tool: MIXER.into(),
    };
    let buttons = [tool::Button::Left, tool::Button::Right];
    tool::Profile {
        name: "mixer".into(),
        picks: buttons
            .into_iter()
            .flat_map(|button| [pick("step", button), pick("strip", button)])
            .collect(),
    }
}
