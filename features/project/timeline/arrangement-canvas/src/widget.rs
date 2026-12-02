//! The canvas in a window: a Blitz custom widget on an `<object>`, painting
//! [`Lanes`] as the [`Camera`] sees them each time Blitz asks.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use dioxus_native_dom::CustomWidgetAttr;

use crate::model::{Camera, Lanes};
use crate::paint::Painter;

/// Where the view is, shared with whatever moves it: a scroll sets it
/// between renders, and the next frame paints from it (no render needed).
#[derive(Clone, Default)]
pub struct Aim(Rc<Cell<Option<Camera>>>);

impl PartialEq for Aim {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Aim {
    #[must_use]
    pub fn new() -> Aim {
        Aim::default()
    }

    /// The view now.
    pub fn set(&self, camera: Camera) {
        self.0.set(Some(camera));
    }

    /// The view, when it's been set.
    #[must_use]
    pub fn get(&self) -> Option<Camera> {
        self.0.get()
    }
}

/// A frame painted: what it was drawn from (the lanes by identity, the
/// camera), at what size in device pixels, and the scene.
type Frame = ((usize, Camera), (u32, u32), anyrender::Scene);

struct Widget {
    lanes: Rc<RefCell<Option<Rc<Lanes>>>>,
    aim: Aim,
    painter: Painter,
    kept: Option<Frame>,
    /// Items the last frame placed stretched: another frame records them.
    pending: bool,
}

impl Widget {
    /// What the next frame would be drawn from, at `size` logical pixels.
    fn wanted(&self, size: (f64, f64)) -> Option<(Rc<Lanes>, Camera)> {
        let lanes = self.lanes.borrow().clone()?;
        let camera = self.aim.get()?;
        let width = (size.0 - lanes.panel).max(0.0);
        Some((lanes, Camera { width, height: size.1, ..camera }))
    }
}

impl blitz_dom::Widget for Widget {
    fn paint(&mut self, _ctx: &mut dyn anyrender::RenderContext, _styles: &blitz_dom::node::ComputedStyles, width: u32, height: u32, scale: f64) -> anyrender::Scene {
        let logical = (f64::from(width) / scale, f64::from(height) / scale);
        let Some((lanes, camera)) = self.wanted(logical) else { return anyrender::Scene::new() };
        let drawn = (Rc::as_ptr(&lanes) as usize, camera);
        if let Some((from, size, scene)) = &self.kept
            && !self.pending
            && *from == drawn
            && *size == (width, height)
        {
            return scene.clone();
        }
        let mut scene = anyrender::Scene::new();
        self.pending = self.painter.paint(&lanes, &camera, scale, &mut scene).pending > 0;
        self.kept = Some((drawn, (width, height), scene.clone()));
        scene
    }

    fn needs_redraw(&self) -> bool {
        // Items still to record exactly, or the view moved since the last
        // frame (a scroll between renders).
        self.pending || self.kept.as_ref().zip(self.aim.get()).is_some_and(|((from, _, _), camera)| (from.1.scroll, from.1.zoom, from.1.top) != (camera.scroll, camera.zoom, camera.top))
    }
}

/// The lanes, painted by themselves into the box `style` gives them, as
/// `aim` says the view is. `lanes` is compared by identity: hand a new one
/// when what's drawn changes, the same one when only the view moves.
#[component]
pub fn Canvas(lanes: ReadSignal<Rc<Lanes>>, aim: Aim, #[props(default)] style: String) -> Element {
    let shared = use_hook(|| Rc::new(RefCell::new(None::<Rc<Lanes>>)));
    // How many times what it draws has changed: the attribute that tells
    // Blitz to paint it again.
    let drawn = use_hook(|| Rc::new(Cell::new(0u64)));
    let lanes = lanes.read().clone();
    if shared.borrow().as_ref().is_none_or(|held| !Rc::ptr_eq(held, &lanes)) {
        *shared.borrow_mut() = Some(lanes);
        drawn.set(drawn.get() + 1);
    }
    let camera = aim.get().map(|camera| (camera.scroll, camera.zoom, camera.top));
    let widget = use_hook({
        let (shared, aim) = (shared.clone(), aim.clone());
        move || CustomWidgetAttr::new(Widget { lanes: shared, aim, painter: Painter::new(), kept: None, pending: false })
    });
    rsx! {
        object {
            "data-drawn": "{drawn.get()}:{camera:?}",
            "data-lanes-canvas": "",
            data: widget,
            style: "display:block; pointer-events:none; {style}",
        }
    }
}
