//! The mixer as one painted widget (old Studio's painted mixer; the
//! arrangement's canvas, `arrangement-canvas`, for strips): every channel
//! strip a page of the look's pack, painted by Frame into one texture of
//! its own, so a scroll or a meter moving repaints this widget alone over
//! the page the window kept.
//!
//! A strip's page is recorded once for all it shows but its meters
//! ([`theme::pages::Values::still_key`]) and its size; the meters are painted
//! over that recording as they move ([`theme::pages::Pages::moving`]), with
//! the fader and the pan of a strip whose envelopes ride them. The meters
//! come through a shared handle ([`Meters`]), set as often as they're
//! measured: a meter moving asks for a frame, never a render or an element.
//! A sideways scroll is the camera's ([`Aim`]), not the window's.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use anyrender::PaintScene as _;
use anyrender::recording::RenderCommand;
use dioxus::prelude::*;
#[cfg(not(target_arch = "wasm32"))]
use dioxus_native_dom::CustomWidgetAttr;
use kurbo::{Affine, Rect};
use theme::pages::{Pages, Values};
use theme::spec::Moving;

mod accessible;
#[cfg(not(target_arch = "wasm32"))]
pub mod readout;

pub use self::accessible::accessible;

/// A strip to draw: its page's fields (every one, the live ones too), a
/// number for all but its meters ([`Values::still_key`]), its strip's id
/// (what its meter is found by), and the folder step over it, if any.
#[derive(Clone)]
pub struct Strip {
    pub guid: String,
    pub values: Values,
    pub key: u64,
    pub step: Option<Step>,
}

/// A folder's step over a strip (`mcp.step`): its fields and their number.
#[derive(Clone)]
pub struct Step {
    pub values: Values,
    pub key: u64,
}

/// Every strip, left to right, each `width` wide; a step is `step_h` tall
/// over its strip.
#[derive(Clone)]
pub struct Strips {
    pub pages: Pages,
    pub ink: peniko::Color,
    pub strips: Vec<Strip>,
    pub width: f64,
    pub step_h: f64,
}

/// The page a strip is drawn by, and its folder step's.
pub const STRIP: &str = "mcp.strip";
pub const STEP: &str = "mcp.step";

impl Strips {
    /// How wide all of them are.
    #[must_use]
    pub fn length(&self) -> f64 {
        self.strips.len() as f64 * self.width
    }

    /// The strips `left..right` (pixels from the first's left) meets, by index.
    #[must_use]
    pub fn between(&self, left: f64, right: f64) -> std::ops::Range<usize> {
        let width = self.width.max(1.0);
        let first = (left / width).floor().max(0.0) as usize;
        let end = ((right / width).ceil().max(0.0) as usize).min(self.strips.len());
        first.min(end)..end
    }
}

/// Where the mixer is looked at from: scrolled `scroll` pixels along, and
/// its box.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Camera {
    pub scroll: f64,
    pub width: f64,
    pub height: f64,
}

/// What each strip's meter reads, mapped to its travel (0 to 1): the
/// spec's `meter.*` fields.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Reading {
    pub left: f64,
    pub right: f64,
    pub hold_left: f64,
    pub hold_right: f64,
    pub peak: f64,
    pub clip: bool,
}

impl Reading {
    /// Its travels on the nearest of `steps`: one that moved less is the same
    /// picture.
    fn in_steps(self, steps: f64) -> Reading {
        let near = |travel: f64| (travel * steps).round() / steps;
        Reading {
            left: near(self.left),
            right: near(self.right),
            hold_left: near(self.hold_left),
            hold_right: near(self.hold_right),
            ..self
        }
    }
}

/// Where a strip's fader, pan and send are played to by their envelopes, over
/// the values it's drawn with: none, its own.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Moved {
    /// The fader's travel (0 to 1), its gain, and how it reads (`-6.0`).
    pub fader: Option<(f64, f64, String)>,
    pub pan: Option<f64>,
    /// The level of the send it shows, and how it reads.
    pub send: Option<(f64, String)>,
}

impl Moved {
    /// What of its strip moves by itself.
    fn moving(&self) -> Moving {
        if self.fader.is_some() || self.pan.is_some() || self.send.is_some() {
            Moving::Ridden
        } else {
            Moving::Meters
        }
    }

    fn over(&self, mut values: Values) -> Values {
        if let Some((travel, gain, label)) = &self.fader {
            let wide = label.chars().count() as f64 * 5.5 + 6.0;
            values = values
                .num("track.fader", *travel)
                .num("track.volume", *gain)
                .text("track.volume_label", label)
                .num("track.volume_label_w", wide);
        }
        if let Some((_, label)) = &self.send {
            values = values.text("track.send_level", label);
        }
        match self.pan {
            Some(pan) => values.num("track.pan", pan),
            None => values,
        }
    }
}

/// Every strip's meter, by its strip's id; shared between whoever feeds
/// them and the canvas, with a count that moves on each change.
#[derive(Clone, Default)]
pub struct Meters {
    by_strip: Rc<RefCell<HashMap<String, Reading>>>,
    moved: Rc<RefCell<HashMap<String, Moved>>>,
    changes: Rc<Cell<u64>>,
    /// How often envelopes began or ceased to ride a strip's controls.
    rides: Rc<Cell<u64>>,
}

impl PartialEq for Meters {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.by_strip, &other.by_strip)
    }
}

impl Meters {
    #[must_use]
    pub fn new() -> Meters {
        Meters::default()
    }

    /// Strip `guid`'s meter now; a change moves [`Self::changes`].
    pub fn set(&self, guid: &str, reading: Reading) {
        let mut by_strip = self.by_strip.borrow_mut();
        if by_strip.get(guid) != Some(&reading) {
            by_strip.insert(guid.to_owned(), reading);
            self.changes.set(self.changes.get().wrapping_add(1));
        }
    }

    /// The strips whose controls their envelopes move, and where to; the
    /// others are drawn at their own. A change moves [`Self::changes`].
    pub fn move_to(&self, moved: HashMap<String, Moved>) {
        if *self.moved.borrow() == moved {
            return;
        }
        let ridden = |moved: &HashMap<String, Moved>| -> HashSet<String> {
            let ridden = moved.iter().filter(|(_, moved)| moved.moving() == Moving::Ridden);
            ridden.map(|(guid, _)| guid.clone()).collect()
        };
        let was = self.moved.replace(moved);
        if ridden(&was) != ridden(&self.moved.borrow()) {
            self.rides.set(self.rides.get().wrapping_add(1));
        }
        self.changes.set(self.changes.get().wrapping_add(1));
    }

    /// Where strip `guid`'s controls are moved to.
    #[must_use]
    pub fn moved(&self, guid: &str) -> Moved {
        self.moved.borrow().get(guid).cloned().unwrap_or_default()
    }

    #[must_use]
    pub fn get(&self, guid: &str) -> Reading {
        self.by_strip.borrow().get(guid).copied().unwrap_or_default()
    }

    #[must_use]
    pub fn changes(&self) -> u64 {
        self.changes.get()
    }
}

/// The strip and the hit area the pointer is over, shared with the surface
/// that sees it: the painter draws that strip with its page's `ui.hover`, and
/// a change asks for a frame, never a render.
#[derive(Clone, Default)]
pub struct Hover {
    over: Rc<RefCell<Option<(String, &'static str)>>>,
    changes: Rc<Cell<u64>>,
}

impl PartialEq for Hover {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.over, &other.over)
    }
}

impl Hover {
    #[must_use]
    pub fn new() -> Hover {
        Hover::default()
    }

    /// Over strip `guid`'s area `area`, or nothing.
    pub fn set(&self, over: Option<(String, &'static str)>) {
        if *self.over.borrow() != over {
            *self.over.borrow_mut() = over;
            self.changes.set(self.changes.get().wrapping_add(1));
        }
    }

    /// The area the pointer is over on strip `guid`.
    #[must_use]
    pub fn on(&self, guid: &str) -> Option<&'static str> {
        self.over.borrow().as_ref().filter(|(over, _)| over == guid).map(|(_, area)| *area)
    }

    #[must_use]
    pub fn changes(&self) -> u64 {
        self.changes.get()
    }
}

/// What the mixer's canvas costs, measured on every frame (the guide's
/// `observability/screens.md`): whoever reports for the window takes a
/// [`MixerReport`] about once a second. Plain counts, not reactive state.
#[derive(Clone, Default)]
pub struct Meter(Rc<RefCell<MeterCounts>>);

impl PartialEq for Meter {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Default)]
struct MeterCounts {
    reused: u32,
    paint_ms: Vec<f64>,
    recorded: u64,
}

/// The mixer's frames over a stretch of time.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MixerReport {
    /// Frames drawn as the last was (nothing moved), and frames painted.
    pub reused: u32,
    pub painted: u32,
    /// How long painting usually took, and the longest, milliseconds.
    pub paint_ms: f64,
    pub paint_max_ms: f64,
    /// Pages recorded (a strip new on screen, or changed).
    pub recorded: u64,
}

impl Meter {
    #[must_use]
    pub fn new() -> Meter {
        Meter::default()
    }

    fn reused(&self) {
        self.0.borrow_mut().reused += 1;
    }

    fn painted(&self, painted: Painted, took: std::time::Duration) {
        let mut counts = self.0.borrow_mut();
        counts.paint_ms.push(took.as_secs_f64() * 1e3);
        counts.recorded += painted.recorded as u64;
    }

    /// What was counted since the last report, and start again.
    #[must_use]
    pub fn report(&self) -> MixerReport {
        let mut counts = std::mem::take(&mut *self.0.borrow_mut());
        counts.paint_ms.sort_by(f64::total_cmp);
        let painted = counts.paint_ms.len();
        MixerReport {
            reused: counts.reused,
            painted: u32::try_from(painted).unwrap_or(u32::MAX),
            paint_ms: counts.paint_ms.get(painted / 2).copied().unwrap_or(0.0),
            paint_max_ms: counts.paint_ms.last().copied().unwrap_or(0.0),
            recorded: counts.recorded,
        }
    }
}

/// The strips to draw, shared with whoever builds them: set during their
/// render, read by the widget at its next paint (no render of its own in
/// between, so what a render shows is what the next frame paints).
#[derive(Clone, Default)]
pub struct Shown(Rc<RefCell<Option<Rc<Strips>>>>);

impl PartialEq for Shown {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Shown {
    #[must_use]
    pub fn new() -> Shown {
        Shown::default()
    }

    /// Draw `strips` from the next frame on.
    pub fn set(&self, strips: Rc<Strips>) {
        *self.0.borrow_mut() = Some(strips);
    }
}

/// Where the mixer is, shared with whatever scrolls it between renders.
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

    pub fn set(&self, camera: Camera) {
        self.0.set(Some(camera));
    }

    #[must_use]
    pub fn get(&self) -> Option<Camera> {
        self.0.get()
    }
}

/// A recording, kept by reference.
type Recorded = Arc<Vec<RenderCommand>>;

/// How many recordings the painter keeps before it lets go of those that
/// aren't on screen.
const KEPT: usize = 1_024;

/// The painter's memory between frames: every page's still parts, recorded.
#[derive(Default)]
pub struct Painter {
    /// With the frame each was last used in.
    kept: HashMap<(u64, &'static str, u32, u32), (u64, Recorded)>,
    frames: u64,
    pages: Option<Pages>,
    /// Each strip's moving parts as last painted, by its index, and what they
    /// were painted from (its other fields, their readings, its size): painted
    /// again only when that changes. For one set of strips ([`Self::live_of`]).
    live: HashMap<usize, (u64, Recorded)>,
    live_of: usize,
}

/// What a frame did: pages placed, and recorded; strips whose live parts
/// were painted again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Painted {
    pub placed: usize,
    pub recorded: usize,
    pub live: usize,
}

/// Which of the strips' parts are painted. In a window the still ones and
/// the live ones are layers over each other: a meter moves sixty times a
/// second, and what it stands on doesn't.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Parts {
    All,
    /// All but the live ones.
    Still,
    /// The meters, and what envelopes ride.
    Live,
}

impl Parts {
    const fn still(self) -> bool {
        matches!(self, Parts::All | Parts::Still)
    }

    const fn live(self) -> bool {
        matches!(self, Parts::All | Parts::Live)
    }
}

impl Painter {
    #[must_use]
    pub fn new() -> Painter {
        Painter::default()
    }

    /// `parts` of the strips the camera sees, at `scale` device pixels a
    /// logical one, each strip's live parts with its meter's reading.
    pub fn paint(
        &mut self,
        parts: Parts,
        strips: &Strips,
        camera: &Camera,
        (meters, hover): (Option<&Meters>, Option<&Hover>),
        scale: f64,
        scene: &mut anyrender::Scene,
    ) -> Painted {
        if self.pages.as_ref() != Some(&strips.pages) {
            self.kept.clear();
            self.live.clear();
            self.pages = Some(strips.pages.clone());
        }
        if self.kept.len() > KEPT {
            let last = self.frames;
            self.kept.retain(|_, (used, _)| *used == last);
        }
        self.frames += 1;
        // Other strips (a render: their values may have changed): every
        // strip's live parts are painted again.
        let of = std::ptr::from_ref(strips) as usize;
        if self.live_of != of {
            self.live.clear();
            self.live_of = of;
        }
        let mut painted = Painted::default();
        let window = Affine::scale(scale);
        scene.push_clip_layer(peniko::Fill::NonZero, window, &Rect::new(0.0, 0.0, camera.width, camera.height));
        for index in strips.between(camera.scroll, camera.scroll + camera.width) {
            let strip = &strips.strips[index];
            let x = index as f64 * strips.width - camera.scroll;
            let mut top = 0.0;
            if let Some(step) = &strip.step {
                if parts.still() {
                    let size = (strips.width, strips.step_h);
                    let recorded = self.recorded((&strips.pages, strips.ink), step.key, STEP, size, &step.values, &mut painted);
                    scene.append_shared(&recorded, window * Affine::translate((x, 0.0)));
                }
                top = strips.step_h;
            }
            let size = (strips.width, (camera.height - top).max(1.0));
            let at = window * Affine::translate((x, top));
            // The pointer over one of its areas: its page's hover look (a
            // field it's recorded with: this strip alone is recorded again).
            let over = hover.and_then(|hover| hover.on(&strip.guid));
            let moved = meters.map(|meters| meters.moved(&strip.guid)).unwrap_or_default();
            let moving = moved.moving();
            let pages = strips.pages.moving(moving);
            let mut values = moved.over(strip.values.clone());
            if let Some(area) = over {
                values = values.text("ui.hover", area);
            }
            let key = number(&(strip.key, over, moving == Moving::Ridden));
            painted.placed += 1;
            if parts.still() {
                let recorded = self.recorded((&pages, strips.ink), key, STRIP, size, &values, &mut painted);
                scene.append_shared(&recorded, at);
            }
            if !parts.live() {
                continue;
            }
            // Half a pixel of the strip is less than its meter can show.
            let reading = meters
                .map(|meters| meters.get(&strip.guid))
                .unwrap_or_default()
                .in_steps(size.1 * scale * 2.0);
            // Its moving parts: as last painted while what they're drawn from
            // is the same (a silent strip's).
            let live_key = number(&(
                key,
                moved.fader.as_ref().map(|(travel, gain, _)| (travel.to_bits(), gain.to_bits())),
                moved.pan.map(f64::to_bits),
                moved.send.as_ref().map(|(gain, _)| gain.to_bits()),
                [
                    size.0,
                    size.1,
                    reading.left,
                    reading.right,
                    reading.hold_left,
                    reading.hold_right,
                    reading.peak,
                ]
                .map(f64::to_bits),
                reading.clip,
            ));
            let live = match self.live.get(&index) {
                Some((was, live)) if *was == live_key => live.clone(),
                _ => {
                    let values = values
                        .num("meter.left", reading.left)
                        .num("meter.right", reading.right)
                        .num("meter.hold_left", reading.hold_left)
                        .num("meter.hold_right", reading.hold_right)
                        .num("meter.peak", reading.peak)
                        .flag("meter.clip", reading.clip);
                    let mut recording = anyrender::Scene::new();
                    pages.live(
                        STRIP,
                        size,
                        &values,
                        &mut frame::theme::runtime::AnyRender(&mut recording),
                        Affine::IDENTITY,
                    );
                    let live = Arc::new(recording.flattened());
                    self.live.insert(index, (live_key, live.clone()));
                    painted.live += 1;
                    live
                }
            };
            scene.append_shared(&live, at);
        }
        scene.pop_layer();
        painted
    }

    fn recorded(
        &mut self,
        (pages, ink): (&Pages, peniko::Color),
        key: u64,
        page: &'static str,
        size: (f64, f64),
        values: &Values,
        painted: &mut Painted,
    ) -> Recorded {
        let at = (key, page, size.0.round() as u32, (size.1 * 4.0).round() as u32);
        if let Some((used, recorded)) = self.kept.get_mut(&at) {
            *used = self.frames;
            return recorded.clone();
        }
        let mut recording = anyrender::Scene::new();
        pages.record(
            page,
            size,
            values,
            &mut frame::theme::runtime::AnyRender(&mut recording),
            Affine::IDENTITY,
            ink,
            &mut |_, _| {},
        );
        painted.recorded += 1;
        let recorded = Arc::new(recording.flattened());
        self.kept.insert(at, (self.frames, recorded.clone()));
        recorded
    }
}

/// `what` as one number.
fn number(what: &impl std::hash::Hash) -> u64 {
    use std::hash::Hasher as _;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    what.hash(&mut hasher);
    hasher.finish()
}

/// How long after the mixer last moved a frame is asked for at every
/// refresh (the arrangement's, old Studio's "while anything moves").
const KEEP_MOVING: std::time::Duration = std::time::Duration::from_millis(150);

/// What a frame was painted from: the strips by identity, the camera, and
/// how often what is drawn of the meters and the hover changed.
#[derive(Clone, Copy, PartialEq)]
struct Frame {
    strips: usize,
    camera: Camera,
    meters: u64,
    hover: u64,
}

struct Widget {
    parts: Parts,
    strips: Rc<RefCell<Option<Rc<Strips>>>>,
    aim: Aim,
    meters: Option<Meters>,
    hover: Option<Hover>,
    meter: Option<Meter>,
    painter: Painter,
    painted: Option<Frame>,
    size: Rc<Cell<(f64, f64)>>,
    resized: Told,
    moved: Option<web_time::Instant>,
}

/// Who a widget tells that its size changed (set by its component).
type Told = Rc<RefCell<Option<Rc<dyn Fn()>>>>;

impl blitz_dom::Widget for Widget {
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
        let Some(strips) = self.strips.borrow().clone() else {
            return anyrender::Scene::new();
        };
        let camera = Camera {
            width: logical.0,
            height: logical.1,
            ..self.aim.get().unwrap_or_default()
        };
        let frame = self.frame(&strips, camera);
        if self.painted.is_none_or(|was| was.camera.scroll != camera.scroll) {
            self.moved = Some(web_time::Instant::now());
        }
        let mut scene = anyrender::Scene::new();
        let started = web_time::Instant::now();
        let span = tracing::info_span!(
            "mixer.paint",
            placed = tracing::field::Empty,
            recorded = tracing::field::Empty,
            live = tracing::field::Empty
        );
        let _painting = span.enter();
        let painted = self.painter.paint(
            self.parts,
            &strips,
            &camera,
            (self.meters.as_ref(), self.hover.as_ref()),
            scale,
            &mut scene,
        );
        span.record("placed", painted.placed);
        span.record("recorded", painted.recorded);
        span.record("live", painted.live);
        let was = self.painted.replace(frame);
        if let Some(meter) = &self.meter {
            if was == Some(frame) {
                meter.reused();
            } else {
                meter.painted(painted, started.elapsed());
            }
        }
        scene
    }

    fn accessible_children(&self) -> Vec<blitz_dom::AccessibleChild> {
        // The still layer speaks for both.
        if !self.parts.still() {
            return Vec::new();
        }
        let Some(strips) = self.strips.borrow().clone() else {
            return Vec::new();
        };
        let (width, height) = self.size.get();
        accessible(
            &strips,
            &Camera {
                width,
                height,
                ..self.aim.get().unwrap_or_default()
            },
        )
    }

    fn needs_redraw(&self) -> bool {
        self.moved.is_some_and(|at| at.elapsed() < KEEP_MOVING)
            || self.painted.is_some_and(|was| {
                let strips = self.strips.borrow();
                let camera = Camera {
                    scroll: self.aim.get().map_or(was.camera.scroll, |aim| aim.scroll),
                    ..was.camera
                };
                strips.as_ref().is_none_or(|strips| self.frame(strips, camera) != was)
            })
    }
}

impl Widget {
    fn frame(&self, strips: &Rc<Strips>, camera: Camera) -> Frame {
        Frame {
            strips: Rc::as_ptr(strips) as usize,
            camera,
            // The still layer has the controls until an envelope rides them.
            meters: self
                .meters
                .as_ref()
                .map_or(0, |meters| if self.parts.live() { meters.changes() } else { meters.rides.get() }),
            hover: self.hover.as_ref().map_or(0, Hover::changes),
        }
    }
}

/// The strips `strips` holds, painted by themselves into the box `style`
/// gives them, as `aim` says the mixer is scrolled. `onsize` is told the
/// size layout gave it.
#[component]
pub fn Canvas(
    strips: Shown,
    aim: Aim,
    #[props(default)] meters: Option<Meters>,
    #[props(default)] hover: Option<Hover>,
    /// Told of each frame, for whoever reports what the mixer costs.
    #[props(default)]
    meter: Option<Meter>,
    #[props(default)] onsize: Option<EventHandler<(f64, f64)>>,
    #[props(default)] style: String,
) -> Element {
    let size = use_hook(|| Rc::new(Cell::new((0.0, 0.0))));
    let resized: Told = use_hook(|| Rc::new(RefCell::new(None::<Rc<dyn Fn()>>)));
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
    // New strips reach the widget through the shared cell; it notices and
    // asks for a frame (`needs_redraw`). No attribute changes: an element
    // changing restyles the page, and the window then paints all of it.
    let widget = |parts: Parts| {
        let live = parts.live();
        Widget {
            parts,
            strips: strips.0.clone(),
            aim: aim.clone(),
            meters: meters.clone(),
            hover: hover.clone(),
            // What the mixer costs is the layer's that keeps moving.
            meter: meter.clone().filter(|_| live),
            painter: Painter::new(),
            painted: None,
            // The still one is measured: they are the same size.
            size: if parts.still() { size.clone() } else { Rc::default() },
            resized: if parts.still() { resized.clone() } else { Rc::default() },
            moved: None,
        }
    };
    #[cfg(not(target_arch = "wasm32"))]
    let [still, live] =
        use_hook(|| [Parts::Still, Parts::Live].map(|parts| CustomWidgetAttr::new(fts_audio_ui::widget::Rasterized::new(widget(parts)))));
    // In a browser, in a canvas of its own (`web_canvas`), painted on the CPU.
    #[cfg(target_arch = "wasm32")]
    let widget = use_hook(|| web_canvas::Hosted::new(widget(Parts::All)));
    #[cfg(target_arch = "wasm32")]
    return rsx! {
        web_canvas::WidgetCanvas { widget, style: "display:block; pointer-events:none; {style}" }
    };
    // Side by side in one element: the window paints them in the same frame,
    // so a scroll moves both.
    // The pointer goes through both to the surface under them: a press on a
    // canvas is the canvas's own, and no click is counted there, so the
    // mixer's double click never came.
    #[cfg(not(target_arch = "wasm32"))]
    rsx! {
        div { style: "{style}",
            object { "data-strips-canvas": "", data: still, style: "{LAYER} pointer-events:none;" }
            object { "data-strips-live": "", data: live, style: "{LAYER} pointer-events:none;" }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
const LAYER: &str = "display:block; position:absolute; left:0; top:0; right:0; bottom:0;";

#[cfg(test)]
mod tests {
    use super::*;

    fn strips(count: usize) -> Strips {
        let strip = |n: usize| Strip {
            guid: format!("{n}"),
            values: Values::new().text("track.name", &format!("Track {n}")),
            key: n as u64,
            step: None,
        };
        Strips {
            pages: Pages::fts(),
            ink: peniko::Color::WHITE,
            strips: (0..count).map(strip).collect(),
            width: 86.0,
            step_h: 22.0,
        }
    }

    #[test]
    fn only_the_strips_on_screen_are_drawn_and_each_is_recorded_once() {
        let strips = strips(100);
        let mut painter = Painter::new();
        let camera = Camera {
            scroll: 0.0,
            width: 860.0,
            height: 600.0,
        };
        let first = painter.paint(Parts::All, &strips, &camera, (None, None), 1.0, &mut anyrender::Scene::new());
        assert_eq!((first.placed, first.recorded), (10, 10), "ten strips across 860 px");
        let meters = Meters::new();
        meters.set(
            "3",
            Reading {
                left: 0.8,
                right: 0.6,
                ..Reading::default()
            },
        );
        let again = painter.paint(
            Parts::All,
            &strips,
            &camera,
            (Some(&meters), None),
            1.0,
            &mut anyrender::Scene::new(),
        );
        assert_eq!(
            (again.recorded, again.live),
            (0, 1),
            "a meter moving records nothing: its strip's live parts alone are painted again"
        );
        let still = painter.paint(
            Parts::All,
            &strips,
            &camera,
            (Some(&meters), None),
            1.0,
            &mut anyrender::Scene::new(),
        );
        assert_eq!(still.live, 0, "nothing moved: every strip's live parts as last painted");
        let scrolled = painter.paint(
            Parts::All,
            &strips,
            &Camera { scroll: 43.0, ..camera },
            (Some(&meters), None),
            1.0,
            &mut anyrender::Scene::new(),
        );
        assert_eq!(
            (scrolled.placed, scrolled.recorded),
            (11, 1),
            "half a strip along: one more on screen, recorded once"
        );
    }

    #[test]
    fn a_moving_meter_leaves_the_still_layer_as_it_is() {
        let meters = Meters::new();
        let shown = Rc::new(strips(4));
        let widget = |parts| Widget {
            parts,
            strips: Rc::new(RefCell::new(Some(shown.clone()))),
            aim: Aim::new(),
            meters: Some(meters.clone()),
            hover: None,
            meter: None,
            painter: Painter::new(),
            painted: None,
            size: Rc::default(),
            resized: Rc::default(),
            moved: None,
        };
        let paint = |mut widget: Widget| {
            widget.painted = Some(widget.frame(&shown, Camera::default()));
            widget
        };
        let layers = [Parts::Still, Parts::Live].map(|parts| paint(widget(parts)));
        let wants = |layers: &[Widget; 2]| layers.each_ref().map(blitz_dom::Widget::needs_redraw);
        assert_eq!(wants(&layers), [false, false]);
        let left = 0.8;
        meters.set(
            "3",
            Reading {
                left,
                ..Reading::default()
            },
        );
        assert_eq!(wants(&layers), [false, true], "a meter is the live layer's");
        let layers = layers.map(paint);
        let ride = |pan| {
            let moved = Moved {
                pan: Some(pan),
                ..Moved::default()
            };
            meters.move_to([("2".to_owned(), moved)].into());
        };
        ride(0.5);
        assert_eq!(
            wants(&layers),
            [true, true],
            "a pan an envelope takes hold of leaves the still layer"
        );
        let layers = layers.map(paint);
        ride(0.6);
        assert_eq!(wants(&layers), [false, true], "and then moves without it");
        let layers = layers.map(paint);
        for layer in &layers {
            layer.aim.set(Camera {
                scroll: 5.0,
                ..Camera::default()
            });
        }
        assert_eq!(wants(&layers), [true, true], "a scroll is both's");
    }

    #[test]
    fn a_meter_is_painted_without_the_controls_beside_it() {
        let strips = strips(1);
        let camera = Camera {
            scroll: 0.0,
            width: 86.0,
            height: 600.0,
        };
        let meters = Meters::new();
        let mut painter = Painter::new();
        let mut paint = |parts, strips: &Strips, meters: &Meters| {
            let mut scene = anyrender::Scene::new();
            let painted = painter.paint(parts, strips, &camera, (Some(meters), None), 1.0, &mut scene);
            (painted, scene.flattened().len())
        };
        let (_, still) = paint(Parts::Still, &strips, &meters);
        let mut reading = Reading {
            left: 0.8,
            right: 0.7,
            ..Reading::default()
        };
        meters.set("0", reading);
        let (first, live) = paint(Parts::Live, &strips, &meters);
        assert_eq!(first.live, 1);
        assert!(live * 4 < still, "the meter is {live} commands, the strip {still}");
        reading.left += 0.0001;
        meters.set("0", reading);
        assert_eq!(paint(Parts::Live, &strips, &meters).0.live, 0, "less than a pixel is no change");
        let ride = |travel: f64| {
            let fader = Some((travel, 0.5, "-6.0".to_owned()));
            meters.move_to([("0".to_owned(), Moved { fader, ..Moved::default() })].into());
        };
        ride(0.4);
        let (first, without) = paint(Parts::Still, &strips, &meters);
        assert_eq!(first.recorded, 1);
        assert!(without < still, "a fader an envelope rides isn't drawn with its strip");
        let (_, ridden) = paint(Parts::Live, &strips, &meters);
        assert!(live < ridden, "but with its meter");
        ride(0.5);
        assert_eq!(paint(Parts::Still, &strips, &meters).0.recorded, 0, "it moves over the strip");
        assert_eq!(paint(Parts::Live, &strips, &meters).0.live, 1);
    }

    #[test]
    fn each_strip_on_screen_says_its_controls_where_they_are_drawn() {
        let mut strips = strips(100);
        strips.strips[1].values = strips.strips[1]
            .values
            .clone()
            .flag("track.mute", true)
            .num("track.pan", -0.5)
            .num("track.fader", 0.7)
            .text("track.volume_label", "-3.0");
        let camera = Camera {
            scroll: 43.0,
            width: 860.0,
            height: 600.0,
        };
        let shown = accessible(&strips, &camera);
        let groups: Vec<&str> = shown
            .iter()
            .filter(|child| child.role == "group")
            .map(|child| child.label.as_str())
            .collect();
        assert_eq!(groups.len(), 11, "half a strip along: eleven on screen");
        assert_eq!(groups[0], "Track 0 strip");
        let first = &shown[0];
        assert_eq!(
            (first.bounds.x, first.bounds.width),
            (0.0, 43.0),
            "the first, half scrolled off, cut to the mixer's box"
        );
        let named = |name: &str| {
            shown
                .iter()
                .find(|child| child.name.as_deref() == Some(name))
                .unwrap_or_else(|| panic!("{name} is shown"))
        };
        let mute = named("strip:1@mute");
        assert_eq!(
            (mute.role, mute.label.as_str(), mute.selected),
            ("switch", "Track 1 mute", Some(true))
        );
        assert_eq!(mute.parent, Some(named("strip:1").key), "in its strip");
        assert!(
            mute.bounds.x >= 43.0 && mute.bounds.x + mute.bounds.width <= 129.0,
            "inside Track 1's strip, 43 to 129"
        );
        let fader = named("strip:1@fader");
        assert_eq!((fader.role, fader.value.as_deref()), ("slider", Some("-3.0 dB")));
        assert_eq!(fader.range.map(|range| range.now), Some(0.7));
        assert_eq!(named("strip:1@pan").value.as_deref(), Some("L 50"));
        assert_eq!(named("strip:2@mute").selected, Some(false));
    }
}
