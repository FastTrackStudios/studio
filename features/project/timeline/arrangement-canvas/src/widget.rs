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
/// camera, the play cursor, the meters' and the overlay's change counts),
/// at what size in device pixels, and the scene.
type Frame = ((usize, Camera, Option<(f64, f64)>, u64, u64), (u32, u32), anyrender::Scene);

struct Widget {
    lanes: Rc<RefCell<Option<Rc<Lanes>>>>,
    aim: Aim,
    painter: Painter,
    kept: Option<Frame>,
    /// Items the last frame placed stretched: another frame records them.
    pending: bool,
    /// The size it was laid out at, logical pixels, and who to tell when it
    /// changes (a window resized: the view's own box follows).
    size: Rc<Cell<(f64, f64)>>,
    resized: Told,
    /// Where the play cursor is, when the view shows one.
    play: Option<crate::cursor::Play>,
    /// The strips' levels, when the heads show meters.
    levels: Option<crate::Levels>,
    /// The pages over the lanes for the people here.
    overlay: Option<crate::Overlay>,
    /// Told of each frame, when someone measures the canvas.
    meter: Option<crate::Meter>,
    /// When the view last moved: frames are asked for at every refresh
    /// for [`KEEP_MOVING`] after.
    moved: Option<web_time::Instant>,
}

/// How long after the view last moved a frame is asked for at every
/// refresh (old Studio's 4 ms ticker, "while anything moves"): asked only
/// when an event changes something, a refresh now and then found no frame
/// waiting, and a scroll ran at about 120 frames a second on a 144 Hz
/// screen. A frame where nothing changed is the kept page and the kept
/// scene, under a millisecond.
const KEEP_MOVING: std::time::Duration = std::time::Duration::from_millis(150);

/// How far a full trail reaches behind the play cursor, pixels.
const TRAIL: f64 = 90.0;

/// Who a widget tells that its size changed (set by its component).
type Told = Rc<RefCell<Option<Rc<dyn Fn()>>>>;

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
        if self.size.replace(logical) != logical
            && let Some(told) = self.resized.borrow().clone()
        {
            told();
        }
        let Some((lanes, camera)) = self.wanted(logical) else { return anyrender::Scene::new() };
        let play = self.play.as_ref().map(|play| play.at(web_time::Instant::now(), camera.zoom, TRAIL));
        let changes = self.levels.as_ref().map_or(0, crate::Levels::changes);
        let over = self.overlay.as_ref().map_or(0, crate::Overlay::changes);
        let drawn = (Rc::as_ptr(&lanes) as usize, camera, play, changes, over);
        if let Some((from, size, scene)) = &self.kept
            && !self.pending
            && *from == drawn
            && *size == (width, height)
        {
            if let Some(meter) = &self.meter {
                meter.reused();
            }
            return scene.clone();
        }
        if self.kept.as_ref().is_none_or(|(from, _, _)| from.1 != drawn.1) {
            self.moved = Some(web_time::Instant::now());
        }
        let mut scene = anyrender::Scene::new();
        let started = web_time::Instant::now();
        let painted = self.painter.paint(&lanes, &camera, play, scale, &mut scene);
        if let Some(meter) = &self.meter {
            meter.painted(&painted, started.elapsed());
        }
        self.pending = painted.pending > 0;
        self.kept = Some((drawn, (width, height), scene.clone()));
        scene
    }

    fn needs_redraw(&self) -> bool {
        // Items still to record exactly, or the view moved since the last
        // frame (a scroll between renders).
        let lanes = self.lanes.borrow().as_ref().map(|lanes| Rc::as_ptr(lanes) as usize);
        self.requires_redraw()
            || self.pending
            || self.moved.is_some_and(|at| at.elapsed() < KEEP_MOVING)
            || self.kept.as_ref().zip(self.aim.get()).is_some_and(|((from, _, _), camera)| {
                // New lanes (an edit), the view moved since the last frame,
                // or a meter moved.
                Some(from.0) != lanes
                    || (from.1.scroll, from.1.zoom, from.1.top, from.1.rows) != (camera.scroll, camera.zoom, camera.top, camera.rows)
                    || self.levels.as_ref().is_some_and(|levels| levels.changes() != from.3)
                    || self.overlay.as_ref().is_some_and(|overlay| overlay.changes() != from.4)
            })
    }

    /// Frames at the display's rate while the play cursor moves (or its
    /// trail catches up after a stop).
    fn requires_redraw(&self) -> bool {
        self.play.as_ref().is_some_and(|play| play.moving(web_time::Instant::now()))
    }
}

/// The lanes, painted by themselves into the box `style` gives them, as
/// `aim` says the view is. `lanes` is compared by identity: hand a new one
/// when what's drawn changes, the same one when only the view moves.
///
/// `moved` is bumped by whoever moves `aim` between renders (a scroll):
/// only this leaf renders again, and the next frame paints the new view.
/// `onsize` is told the size layout gave it, when that changes.
#[component]
pub fn Canvas(
    lanes: ReadSignal<Rc<Lanes>>,
    aim: Aim,
    #[props(default)] moved: Option<ReadSignal<u64>>,
    #[props(default)] onsize: Option<EventHandler<(f64, f64)>>,
    /// Where the play cursor is (fed from the transport); none: no cursor.
    #[props(default)]
    play: Option<crate::cursor::Play>,
    /// The strips' levels, for the heads' meters (fed from the meters).
    #[props(default)]
    levels: Option<crate::Levels>,
    /// The pages over the lanes for the people here (fed by presence).
    #[props(default)]
    overlay: Option<crate::Overlay>,
    /// Told of each frame, for whoever reports what the canvas costs.
    #[props(default)]
    meter: Option<crate::Meter>,
    #[props(default)] style: String,
) -> Element {
    let shared = use_hook(|| Rc::new(RefCell::new(None::<Rc<Lanes>>)));
    let size = use_hook(|| Rc::new(Cell::new((0.0, 0.0))));
    let resized: Told = use_hook(|| Rc::new(RefCell::new(None::<Rc<dyn Fn()>>)));
    // The size, told from paint (outside a render): back through the
    // runtime, so the handler runs as an event would.
    let mut told = use_signal(|| (0.0f64, 0.0f64));
    {
        let schedule = dioxus::dioxus_vdom::schedule_update_any();
        let scope = dioxus::dioxus_vdom::current_scope_id();
        *resized.borrow_mut() = Some(Rc::new(move || schedule(scope)));
        let now = size.get();
        if now != *told.peek() && now.0 > 0.0 {
            told.set(now);
            if let Some(onsize) = onsize {
                onsize.call(now);
            }
        }
    }
    // Read, so a move between renders that wants this leaf drawn again can
    // say so (none does: the widget asks for its own frames).
    let _ = moved.map(|moved| *moved.read());
    // How many times what it draws has changed: the attribute that tells
    // Blitz to paint it again.
    let drawn = use_hook(|| Rc::new(Cell::new(0u64)));
    let lanes = lanes.read().clone();
    if shared.borrow().as_ref().is_none_or(|held| !Rc::ptr_eq(held, &lanes)) {
        *shared.borrow_mut() = Some(lanes);
        drawn.set(drawn.get() + 1);
    }
    let widget = use_hook({
        let (shared, aim, size, resized, play, levels, overlay, meter) = (shared.clone(), aim.clone(), size.clone(), resized.clone(), play.clone(), levels.clone(), overlay.clone(), meter.clone());
        // In a texture of its own: a scroll or a zoom (the aim moved, no
        // element changed) repaints this alone, over the page Blitz kept.
        move || {
            let mut painter = Painter::new();
            if let Some(levels) = &levels {
                painter.show_levels(levels.clone());
            }
            if let Some(overlay) = &overlay {
                painter.show_overlay(overlay.clone());
            }
            CustomWidgetAttr::new(fts_audio_ui::widget::Rasterized::new(Widget { lanes: shared, aim, painter, kept: None, pending: false, size, resized, play, levels, overlay, meter, moved: None }))
        }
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
