//! The canvas in a window: a Blitz custom widget on an `<object>`, painting
//! [`Lanes`] as the [`Camera`] sees them each time Blitz asks.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use dioxus_native_dom::CustomWidgetAttr;

use crate::model::{Camera, Lanes};
use crate::paint::Painter;

/// What the widget draws, set by its component each render.
struct Shared {
    lanes: Rc<Lanes>,
    camera: Camera,
}

/// A frame painted: what it was drawn from (the lanes by identity, the
/// camera), at what size in device pixels, and the scene.
type Frame = ((usize, Camera), (u32, u32), anyrender::Scene);

struct Widget {
    shared: Rc<RefCell<Option<Shared>>>,
    painter: Painter,
    /// The last frame: what it was drawn from, at what size and scale.
    kept: Option<Frame>,
    /// Told the size it was laid out at, logical pixels.
    size: Rc<Cell<(f64, f64)>>,
    /// Items the last frame placed stretched: another frame records them.
    pending: bool,
}

impl blitz_dom::Widget for Widget {
    fn paint(&mut self, _ctx: &mut dyn anyrender::RenderContext, _styles: &blitz_dom::node::ComputedStyles, width: u32, height: u32, scale: f64) -> anyrender::Scene {
        let held = self.shared.borrow();
        let Some(shared) = held.as_ref() else { return anyrender::Scene::new() };
        let logical = (f64::from(width) / scale, f64::from(height) / scale);
        self.size.set(logical);
        let camera = Camera { width: logical.0, height: logical.1, ..shared.camera };
        let drawn = (Rc::as_ptr(&shared.lanes) as usize, camera);
        if let Some((from, size, scene)) = &self.kept
            && !self.pending
            && *from == drawn
            && *size == (width, height)
        {
            return scene.clone();
        }
        let mut scene = anyrender::Scene::new();
        self.pending = self.painter.paint(&shared.lanes, &camera, scale, &mut scene).pending > 0;
        self.kept = Some((drawn, (width, height), scene.clone()));
        scene
    }

    fn needs_redraw(&self) -> bool {
        self.pending
    }
}

/// The lanes, painted by themselves into the box `style` gives them.
/// `lanes` is compared by identity: hand a new one when what's drawn
/// changes, the same one when only the camera moves.
#[component]
pub fn Canvas(lanes: ReadSignal<Rc<Lanes>>, camera: Camera, #[props(default)] style: String) -> Element {
    let shared = use_hook(|| Rc::new(RefCell::new(None::<Shared>)));
    let size = use_hook(|| Rc::new(Cell::new((0.0, 0.0))));
    // How many times what it draws has changed: the attribute that tells
    // Blitz to paint it again.
    let drawn = use_hook(|| Rc::new(Cell::new(0u64)));
    let lanes = lanes.read().clone();
    let changed = shared.borrow().as_ref().is_none_or(|held| !Rc::ptr_eq(&held.lanes, &lanes) || held.camera != camera);
    if changed {
        *shared.borrow_mut() = Some(Shared { lanes, camera });
        drawn.set(drawn.get() + 1);
    }
    let widget = use_hook({
        let (shared, size) = (shared.clone(), size.clone());
        move || CustomWidgetAttr::new(Widget { shared, painter: Painter::new(), kept: None, size, pending: false })
    });
    rsx! {
        object {
            "data-drawn": "{drawn.get()}",
            "data-lanes-canvas": "",
            data: widget,
            style: "display:block; pointer-events:none; {style}",
        }
    }
}
