//! One frame face, live and touchable: old Signal's `FrameSurface`, cut to
//! what the FX row needs.
//!
//! [`FrameFace`] mounts one face of `rig-faces` (its markup beside its
//! catalog) as a Blitz custom widget: `frame::live::LiveSurface` runs the
//! face's controls from the pointer and paints its vectors into the page
//! (the path the routing grid's previews take too: no GPU texture to
//! manage). Values cross in the face's own units: `values` in, `on_edit`
//! out; what they are on a block is [`super::face_binding`].
//!
//! Cut from the old widget: its GPU texture path, variants by proportion,
//! the pinch, the live streams and texts (nothing here feeds them yet).

use std::{cell::RefCell, rc::Rc};

use anyrender::{RenderContext, Scene};
use blitz_dom::{Widget, node::ComputedStyles};
use blitz_traits::events::{BlitzPointerId, BlitzWheelDelta, Modifiers, UiEvent};
use dioxus::prelude::*;
use frame::live::LiveSurface;

/// Pixels per wheel notch when the wheel reports pixels.
const PX_PER_NOTCH: f64 = 40.0;
/// How often a moving face (an LFO, an echo) is painted again.
const FACE_FPS: u32 = 30;

type Shared = Rc<RefCell<Result<LiveSurface, String>>>;
/// What the face's controls changed, for the component to hand on.
type Edits = Rc<RefCell<Vec<(String, f64)>>>;

fn open(name: &str) -> Result<LiveSurface, String> {
    let dir = super::faces_dir().join("rig-faces");
    let (markup, catalog) = frame::live::face_paths(&dir, name);
    LiveSurface::open(&markup, catalog)
        .map(|mut live| {
            live.set_max_fps(FACE_FPS);
            live
        })
        .inspect_err(|why| tracing::warn!(target: "frame", face = name, error = %why, "face did not open"))
}

/// Whether two value lists are the same, a NaN counting as itself (`!=` on
/// floats calls a NaN different from every NaN, which would apply the list
/// every render and ask for the next).
fn same_values(a: &[(String, f64)], b: &[(String, f64)]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|((na, va), (nb, vb))| na == nb && (va == vb || (va.is_nan() && vb.is_nan())))
}

/// The face `name` (its file under `rig-faces`, without extension), fitted
/// whole in its box. `values` are its controls' values by address
/// (`dly/time`), in the face's units; `on_edit` hears each change the hand
/// makes to one, the same way.
#[component]
pub fn FrameFace(name: String, values: Vec<(String, f64)>, on_edit: EventHandler<(String, f64)>) -> Element {
    // Keyed by the face: another face is a new surface, not the old one kept.
    rsx! {
        for key in [name.clone()] {
            Mounted { key: "{key}", name: name.clone(), values: values.clone(), on_edit }
        }
    }
}

#[component]
fn Mounted(name: String, values: Vec<(String, f64)>, on_edit: EventHandler<(String, f64)>) -> Element {
    let live: Shared = use_hook(|| Rc::new(RefCell::new(open(&name))));
    let edits: Edits = use_hook(|| Rc::new(RefCell::new(Vec::new())));
    let update = use_hook(|| {
        let schedule = dioxus::dioxus_vdom::schedule_update();
        std::sync::Arc::new(move || schedule()) as std::sync::Arc<dyn Fn() + Send + Sync>
    });
    // The block's values, whenever they differ from what was last given (a
    // control being dragged keeps the hand's: the edit it makes comes back
    // as the same value).
    let mut applied: Signal<Vec<(String, f64)>> = use_signal(Vec::new);
    if !same_values(&applied.peek(), &values) {
        if let Ok(face) = live.borrow_mut().as_mut() {
            face.apply_real(values.clone());
        }
        applied.set(values);
    }
    let attr = use_hook(|| {
        dioxus_native_dom::CustomWidgetAttr::new(Widgeted {
            live: Rc::clone(&live),
            edits: Rc::clone(&edits),
            update: update.clone(),
            fingers: Vec::new(),
        })
    });
    // The edits go out from a task, not from inside a render.
    let heard: Vec<(String, f64)> = std::mem::take(&mut *edits.borrow_mut());
    if !heard.is_empty() {
        spawn(async move {
            for edit in heard {
                on_edit.call(edit);
            }
        });
    }
    let error = live.borrow().as_ref().err().cloned();
    rsx! {
        if let Some(why) = error {
            div { style: "width: 100%; height: 100%; color: #e57373; font-size: 11px; padding: 8px;", "{why}" }
        } else {
            object { style: "display: block; width: 100%; height: 100%; touch-action: none;", "data-face": "{name}", data: attr }
        }
    }
}

struct Widgeted {
    live: Shared,
    edits: Edits,
    /// Re-renders the component, which hands the edits on.
    update: std::sync::Arc<dyn Fn() + Send + Sync>,
    /// The fingers down on it (a face has one hand: the first).
    fingers: Vec<u64>,
}

/// Shift = fine, Ctrl/Cmd = alternate (reset on click), as frame's player.
fn mods(m: Modifiers) -> frame::live::Modifiers {
    frame::live::Modifiers { fine: m.shift(), alt: m.ctrl() || m.meta(), option: m.alt() }
}

fn finger(id: &BlitzPointerId) -> u64 {
    match id {
        BlitzPointerId::Mouse => 0,
        BlitzPointerId::Pen => u64::MAX,
        BlitzPointerId::Finger(n) => n.wrapping_add(1),
    }
}

impl Widgeted {
    fn hand_on(&self, live: &mut LiveSurface) {
        let edits = live.take_edits();
        if edits.is_empty() {
            return;
        }
        self.edits.borrow_mut().extend(edits);
        (self.update)();
    }
}

impl Widget for Widgeted {
    fn handle_event(&mut self, event: &UiEvent) {
        let live = Rc::clone(&self.live);
        let mut guard = live.borrow_mut();
        let Ok(face) = guard.as_mut() else { return };
        match event {
            UiEvent::PointerDown(e) => {
                let id = finger(&e.id);
                if !self.fingers.contains(&id) {
                    self.fingers.push(id);
                }
                if self.fingers.first() == Some(&id) {
                    face.pointer_down(f64::from(e.element.x), f64::from(e.element.y), mods(e.mods));
                }
            }
            UiEvent::PointerMove(e) => {
                if self.fingers.first() == Some(&finger(&e.id)) || self.fingers.is_empty() {
                    face.pointer_move(f64::from(e.element.x), f64::from(e.element.y), mods(e.mods));
                }
            }
            UiEvent::PointerUp(e) => {
                let id = finger(&e.id);
                let first = self.fingers.first() == Some(&id);
                self.fingers.retain(|f| *f != id);
                if first {
                    face.pointer_up();
                }
            }
            UiEvent::PointerCancel(_) => {
                self.fingers.clear();
                face.cancel();
            }
            UiEvent::Wheel(e) => {
                let notches = match e.delta {
                    BlitzWheelDelta::Lines(_, y) => -y,
                    BlitzWheelDelta::Pixels(_, y) => -y / PX_PER_NOTCH,
                };
                face.wheel(f64::from(e.element.x), f64::from(e.element.y), notches, mods(e.mods));
            }
            _ => {}
        }
        self.hand_on(face);
    }

    /// Something new to draw, or still moving: Blitz draws a frame for it
    /// and keeps drawing (paced) while it moves.
    fn needs_redraw(&self) -> bool {
        self.live.try_borrow().is_ok_and(|face| face.as_ref().is_ok_and(LiveSurface::is_moving))
    }

    fn paint(&mut self, _render_ctx: &mut dyn RenderContext, _styles: &ComputedStyles, width: u32, height: u32, scale: f64) -> Scene {
        let mut scene = Scene::new();
        if width < 2 || height < 2 {
            return scene;
        }
        let live = Rc::clone(&self.live);
        let mut guard = live.borrow_mut();
        let Ok(face) = guard.as_mut() else { return scene };
        face.poll_reload();
        face.paint_vectors(&mut scene, width, height, scale);
        self.hand_on(face);
        scene
    }
}
