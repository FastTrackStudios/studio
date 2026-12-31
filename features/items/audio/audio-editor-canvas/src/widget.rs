//! The painting as widgets Blitz composites, and what's shared with
//! whoever moves them between renders.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use audio_editor::Camera;
use dioxus::prelude::*;
#[cfg(not(target_arch = "wasm32"))]
use dioxus_native_dom::CustomWidgetAttr;
use frame::theme::runtime::AnyRender;
use fts_audio_ui::painting::Painting;
use kurbo::Affine;

use crate::paint::{head_height, paint, paint_over};
use crate::sheet::{Live, Sheet};
use crate::trace::Traces;

/// A value shared with a widget that paints it: set between renders, seen
/// at the next frame.
pub struct Held<T>(Rc<(Cell<u64>, RefCell<T>)>);

impl<T> Clone for Held<T> {
    fn clone(&self) -> Self {
        Held(self.0.clone())
    }
}

impl<T> PartialEq for Held<T> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl<T: Default> Default for Held<T> {
    fn default() -> Self {
        Held(Rc::new((Cell::new(0), RefCell::new(T::default()))))
    }
}

impl<T: PartialEq> Held<T> {
    /// Changed by `change`, painted again only if that changed anything.
    pub fn change(&self, change: impl FnOnce(&mut T))
    where
        T: Clone,
    {
        let mut next = self.0.1.borrow().clone();
        change(&mut next);
        if next != *self.0.1.borrow() {
            self.set(next);
        }
    }
}

impl<T> Held<T> {
    pub fn set(&self, value: T) {
        *self.0.1.borrow_mut() = value;
        self.0.0.set(self.0.0.get() + 1);
    }

    pub fn version(&self) -> u64 {
        self.0.0.get()
    }

    pub fn with<R>(&self, read: impl FnOnce(&T) -> R) -> R {
        read(&self.0.1.borrow())
    }
}

/// Where the lanes are looked at from; none before their size is known.
pub type Aim = Held<Option<Camera>>;

/// Counts up as peaks and samples arrive: the lanes are painted again.
#[derive(Clone)]
pub struct Arrived(pub Rc<dyn Fn() -> u64>);

impl PartialEq for Arrived {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// What the lanes cost: whoever reports for the window takes an
/// [`EditorReport`] about once a second.
#[derive(Clone, Default)]
pub struct Meter(Rc<RefCell<Vec<f64>>>);

impl PartialEq for Meter {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// The lanes' frames over a stretch of time.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct EditorReport {
    pub painted: u32,
    pub paint_ms: f64,
    pub paint_max_ms: f64,
}

impl Meter {
    /// What was counted since the last report, and start again.
    #[must_use]
    pub fn report(&self) -> EditorReport {
        let mut took = std::mem::take(&mut *self.0.borrow_mut());
        took.sort_by(f64::total_cmp);
        EditorReport {
            painted: u32::try_from(took.len()).unwrap_or(u32::MAX),
            paint_ms: took.get(took.len() / 2).copied().unwrap_or(0.0),
            paint_max_ms: took.last().copied().unwrap_or(0.0),
        }
    }
}

/// How long after something last changed a frame is asked for at every
/// refresh (the arrangement's).
const KEEP_MOVING: std::time::Duration = std::time::Duration::from_millis(150);

type Told = Rc<RefCell<Option<Rc<dyn Fn()>>>>;

/// A layer painted: its size, the pixels in one of its, onto this.
type Repaint = Box<dyn FnMut((f64, f64), f64, &mut anyrender::Scene)>;

/// One layer: what it's painted from, as a number, and the painting.
struct Layer {
    stamp: Box<dyn Fn() -> u64>,
    paint: Repaint,
    kept: Option<(u64, (u32, u32), anyrender::Scene)>,
    size: Rc<Cell<(f64, f64)>>,
    resized: Told,
    changed: Option<web_time::Instant>,
}

impl blitz_dom::Widget for Layer {
    fn paint(
        &mut self,
        _ctx: &mut dyn anyrender::RenderContext,
        _styles: &blitz_dom::node::ComputedStyles,
        width: u32,
        height: u32,
        scale: f64,
    ) -> anyrender::Scene {
        let logical = (f64::from(width) / scale, f64::from(height) / scale);
        if self.size.replace(logical) != logical
            && let Some(told) = self.resized.borrow().clone()
        {
            told();
        }
        let stamp = (self.stamp)();
        if let Some((from, size, scene)) = &self.kept
            && (*from, *size) == (stamp, (width, height))
        {
            return scene.clone();
        }
        self.changed = Some(web_time::Instant::now());
        let mut scene = anyrender::Scene::new();
        (self.paint)(logical, scale, &mut scene);
        self.kept = Some((stamp, (width, height), scene.clone()));
        scene
    }

    fn needs_redraw(&self) -> bool {
        self.changed.is_some_and(|at| at.elapsed() < KEEP_MOVING) || self.kept.as_ref().is_some_and(|(stamp, ..)| *stamp != (self.stamp)())
    }
}

fn hashed(parts: impl std::hash::Hash) -> u64 {
    use std::hash::Hasher as _;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    parts.hash(&mut hasher);
    hasher.finish()
}

/// The lanes `sheet` holds as `aim` looks at them. `media` counts up as
/// peaks and samples arrive; `onsize` is told the size layout gave them.
#[component]
pub fn Lanes(
    sheet: Held<Option<Rc<Sheet>>>,
    aim: Aim,
    media: Arrived,
    #[props(default)] meter: Option<Meter>,
    #[props(default)] onsize: Option<EventHandler<(f64, f64)>>,
) -> Element {
    let (size, resized) = use_measured(onsize);
    let widget = use_hook(move || {
        let (held, looked) = (sheet.clone(), aim.clone());
        let mut traces = Traces::new();
        made(
            true,
            size,
            resized,
            Box::new(move || hashed((held.version(), looked.version(), (media.0)()))),
            Box::new(move |size, scale, scene| {
                let (Some(sheet), Some(camera)) = (sheet.with(Clone::clone), aim.with(|camera| *camera)) else {
                    return;
                };
                let started = web_time::Instant::now();
                paint(
                    &sheet,
                    &camera,
                    &mut traces,
                    size,
                    Affine::scale(scale),
                    &mut Painting(AnyRender(scene)),
                );
                if let Some(meter) = &meter {
                    meter.0.borrow_mut().push(started.elapsed().as_secs_f64() * 1e3);
                }
            }),
        )
    });
    drawn(widget)
}

/// What moves over the lanes.
#[component]
pub fn Over(live: Held<Live>, aim: Aim, classes: Held<usize>) -> Element {
    let (size, resized) = use_measured(None);
    let widget = use_hook(move || {
        let (moving, looked, rows) = (live.clone(), aim.clone(), classes.clone());
        made(
            false,
            size,
            resized,
            Box::new(move || hashed((moving.version(), looked.version(), rows.version()))),
            Box::new(move |size, scale, scene| {
                let Some(camera) = aim.with(|camera| *camera) else { return };
                live.with(|live| {
                    paint_over(
                        live,
                        &camera,
                        head_height(classes.with(|n| *n)),
                        size,
                        Affine::scale(scale),
                        &mut Painting(AnyRender(scene)),
                    )
                });
            }),
        )
    });
    drawn(widget)
}

/// Another editor's painting: `paint` is run again when `stamp` says
/// something else than before.
#[derive(Clone)]
pub struct Painter {
    pub stamp: Rc<dyn Fn() -> u64>,
    /// Its size in logical pixels, its place and scale, the canvas.
    pub paint: Rc<Paints>,
}

/// What a [`Painter`] paints with.
pub type Paints = dyn Fn((f64, f64), Affine, &mut dyn frame::theme::runtime::Canvas);

impl PartialEq for Painter {
    /// A widget keeps the one it was made with.
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// A layer painted by `painter`: `apart`, in a texture of its own, so what
/// changes over it repaints nothing of it.
#[component]
pub fn Layered(
    painter: Painter,
    #[props(default)] apart: bool,
    #[props(default)] meter: Option<Meter>,
    #[props(default)] onsize: Option<EventHandler<(f64, f64)>>,
) -> Element {
    let (size, resized) = use_measured(onsize);
    let widget = use_hook(move || {
        let Painter { stamp, paint } = painter;
        made(
            apart,
            size,
            resized,
            Box::new(move || stamp()),
            Box::new(move |size, scale, scene| {
                let started = web_time::Instant::now();
                paint(size, Affine::scale(scale), &mut Painting(AnyRender(scene)));
                if let Some(meter) = &meter {
                    meter.0.borrow_mut().push(started.elapsed().as_secs_f64() * 1e3);
                }
            }),
        )
    });
    drawn(widget)
}

/// A layer's size as layout gives it, told to `onsize` in a render.
fn use_measured(onsize: Option<EventHandler<(f64, f64)>>) -> (Rc<Cell<(f64, f64)>>, Told) {
    let size = use_hook(|| Rc::new(Cell::new((0.0, 0.0))));
    let resized: Told = use_hook(|| Rc::new(RefCell::new(None::<Rc<dyn Fn()>>)));
    let told = use_hook(|| Rc::new(Cell::new((0.0f64, 0.0f64))));
    let schedule = dioxus::dioxus_vdom::schedule_update_any();
    let scope = dioxus::dioxus_vdom::current_scope_id();
    *resized.borrow_mut() = Some(Rc::new(move || schedule(scope)));
    let now = size.get();
    if now.0 > 0.0
        && told.replace(now) != now
        && let Some(onsize) = onsize
    {
        onsize.call(now);
    }
    (size, resized)
}

type Stamp = Box<dyn Fn() -> u64>;

const STYLE: &str = "display:block; position:absolute; left:0; top:0; right:0; bottom:0; pointer-events:none;";

/// A layer as the host takes it: `apart`, in a texture of its own.
#[cfg(not(target_arch = "wasm32"))]
fn made(apart: bool, size: Rc<Cell<(f64, f64)>>, resized: Told, stamp: Stamp, paint: Repaint) -> CustomWidgetAttr {
    let layer = Layer {
        stamp,
        paint,
        kept: None,
        size,
        resized,
        changed: None,
    };
    if apart {
        CustomWidgetAttr::new(fts_audio_ui::widget::Rasterized::new(layer))
    } else {
        CustomWidgetAttr::new(layer)
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn drawn(widget: CustomWidgetAttr) -> Element {
    rsx! {
        object { "data-audio-canvas": "", data: widget, style: "{STYLE}" }
    }
}

/// In a browser, in a canvas of its own, painted on the CPU.
#[cfg(target_arch = "wasm32")]
fn made(_apart: bool, size: Rc<Cell<(f64, f64)>>, resized: Told, stamp: Stamp, paint: Repaint) -> web_canvas::Hosted {
    web_canvas::Hosted::new(Layer {
        stamp,
        paint,
        kept: None,
        size,
        resized,
        changed: None,
    })
}

#[cfg(target_arch = "wasm32")]
fn drawn(widget: web_canvas::Hosted) -> Element {
    rsx! {
        web_canvas::WidgetCanvas { widget, style: "{STYLE}" }
    }
}
