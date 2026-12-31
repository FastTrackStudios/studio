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
//! The graphics card draws them itself ([`card_canvas`]): as paths they took
//! longer than a frame at 240 Hz lasts.
//! A sideways scroll is the camera's ([`Aim`]), not the window's.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use anyrender::PaintScene as _;
use anyrender::recording::RenderCommand;
use card_canvas::{Card, Picture};
use dioxus::prelude::*;
#[cfg(not(target_arch = "wasm32"))]
use dioxus_native_dom::CustomWidgetAttr;
use kurbo::{Affine, Rect};
use theme::pages::{Pages, Values};
use theme::spec::Moving;

mod accessible;
pub mod overview;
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
    pub correlation: f64,
}

impl Reading {
    /// Its travels on the nearest of `steps`: one that moved less is the same
    /// picture. The peak stays as it is: the scale's marks light up at it.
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

    /// `values` with this reading in them, by the names a strip's page knows.
    fn told(self, values: Values) -> Values {
        values
            .num("meter.left", self.left)
            .num("meter.right", self.right)
            .num("meter.hold_left", self.hold_left)
            .num("meter.hold_right", self.hold_right)
            .num("meter.peak", self.peak)
            .num("meter.correlation", self.correlation)
            .flag("meter.clip", self.clip)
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
    live: HashMap<usize, (u64, Live)>,
    /// (Held, so strips made where dropped ones were aren't taken for them.)
    live_of: Weak<Strips>,
    /// What draws them, where there is a graphics card.
    card: Option<Rc<RefCell<Card>>>,
}

/// A strip's moving parts as last painted: the graphics card's to draw, or,
/// with none or something in them it can't draw, a recording.
#[derive(Clone)]
enum Live {
    Card(Rc<Picture>),
    /// And whether the card was asked and can't draw what is in them: it isn't
    /// asked again for each reading.
    Recorded(Recorded, bool),
}

impl Live {
    /// A strip's moving parts at `size`: on `card`, where it says, when it can
    /// draw all of them and hasn't `refused` this strip's before.
    fn drawn(pages: &Pages, size: (f64, f64), values: &Values, card: Option<(&mut Card, Affine)>, mut refused: bool) -> Live {
        if let Some((card, at)) = card.filter(|_| !refused) {
            let picture = card.picture(|canvas| {
                pages.live(STRIP, size, values, canvas, at);
            });
            if picture.whole() {
                return Live::Card(Rc::new(picture));
            }
            refused = !card.full();
        }
        let mut recording = anyrender::Scene::new();
        pages.live(
            STRIP,
            size,
            values,
            &mut frame::theme::runtime::AnyRender(&mut recording),
            Affine::IDENTITY,
        );
        Live::Recorded(Arc::new(recording.flattened()), refused)
    }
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

    /// The strips' moving parts are `card`'s to draw while it's ready.
    #[cfg(not(target_arch = "wasm32"))]
    fn draw_on(mut self, card: Rc<RefCell<Card>>) -> Painter {
        self.card = Some(card);
        self
    }

    /// `parts` of the strips the camera sees, at `scale` device pixels a
    /// logical one, each strip's live parts with its meter's reading.
    pub fn paint(
        &mut self,
        parts: Parts,
        strips: &Rc<Strips>,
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
        let of = Rc::downgrade(strips);
        if !self.live_of.ptr_eq(&of) {
            self.live.clear();
            self.live_of = of;
        }
        let mut painted = Painted::default();
        let window = Affine::scale(scale);
        let card = self.card.clone().filter(|card| parts.live() && card.borrow().ready());
        let mut card = card.as_ref().map(|card| card.borrow_mut());
        if let Some(card) = &mut card {
            card.clear();
        }
        let clip = |scene: &mut anyrender::Scene| {
            scene.push_clip_layer(peniko::Fill::NonZero, window, &Rect::new(0.0, 0.0, camera.width, camera.height));
        };
        if parts.still() {
            clip(scene);
        }
        // The moving parts vello draws, over the still ones.
        let mut recorded = Vec::new();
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
            // On the card it's painted for where between two pixels its strip
            // is, and moved by whole ones.
            let along = card.as_ref().map(|_| {
                let pixel = (x * scale * 8.0).round() / 8.0;
                (pixel.floor(), pixel - pixel.floor())
            });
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
                    reading.correlation,
                    scale,
                ]
                .map(f64::to_bits),
                reading.clip,
                along.map(|(_, between)| between.to_bits()),
            ));
            let was = self.live.get(&index);
            let refused = matches!(was, Some((_, Live::Recorded(_, true))));
            let kept = was.filter(|(was, _)| *was == live_key).map(|(_, live)| live.clone());
            let held = |live: &Live| match (live, &card) {
                (Live::Card(picture), Some(card)) => card.holds(picture),
                (Live::Card(_), None) => false,
                // Not even one that only found no room in the atlas is tried
                // again: with too much for one atlas that would never end.
                (Live::Recorded(..), _) => true,
            };
            let live = kept.filter(held).unwrap_or_else(|| {
                painted.live += 1;
                let on = along.map(|(_, between)| Affine::translate((between, top * scale)) * window);
                Live::drawn(&pages, size, &reading.told(values), card.as_deref_mut().zip(on), refused)
            });
            self.live.insert(index, (live_key, live.clone()));
            match live {
                Live::Recorded(live, _) => recorded.push((live, at)),
                Live::Card(picture) => {
                    if let (Some(card), Some((pixel, _))) = (&mut card, along) {
                        card.place(&picture, pixel as i32, kurbo::Size::new(camera.width, camera.height) * scale);
                    }
                }
            }
        }
        // With all of them the card's nothing is painted, not even a clip:
        // then there is nothing to render under it either.
        if !parts.still() && !recorded.is_empty() {
            clip(scene);
        }
        for (live, at) in &recorded {
            scene.append_shared(live, *at);
        }
        if parts.still() || !recorded.is_empty() {
            scene.pop_layer();
        }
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
///
/// It keeps its strips, so that others made since are never where these were.
struct Frame {
    strips: Rc<Strips>,
    camera: Camera,
    meters: u64,
    hover: u64,
}

impl PartialEq for Frame {
    fn eq(&self, other: &Frame) -> bool {
        Rc::ptr_eq(&self.strips, &other.strips) && (self.camera, self.meters, self.hover) == (other.camera, other.meters, other.hover)
    }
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
    fn destroy_surfaces(&mut self) {
        if let Some(card) = &self.painter.card {
            card.borrow_mut().leave_device();
        }
    }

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
        if self.painted.as_ref().is_none_or(|was| was.camera.scroll != camera.scroll) {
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
        let reused = self.painted.as_ref() == Some(&frame);
        self.painted = Some(frame);
        if let Some(meter) = &self.meter {
            if reused {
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
            || self.painted.as_ref().is_some_and(|was| {
                let strips = self.strips.borrow();
                let camera = Camera {
                    scroll: self.aim.get().map_or(was.camera.scroll, |aim| aim.scroll),
                    ..was.camera
                };
                strips.as_ref().is_none_or(|strips| self.frame(strips, camera) != *was)
            })
    }
}

impl Widget {
    fn frame(&self, strips: &Rc<Strips>, camera: Camera) -> Frame {
        Frame {
            strips: strips.clone(),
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
    let widget = |parts: Parts, painter: Painter| {
        let live = parts.live();
        Widget {
            parts,
            strips: strips.0.clone(),
            aim: aim.clone(),
            meters: meters.clone(),
            hover: hover.clone(),
            // What the mixer costs is the layer's that keeps moving.
            meter: meter.clone().filter(|_| live),
            painter,
            painted: None,
            // The still one is measured: they are the same size.
            size: if parts.still() { size.clone() } else { Rc::default() },
            resized: if parts.still() { resized.clone() } else { Rc::default() },
            moved: None,
        }
    };
    #[cfg(not(target_arch = "wasm32"))]
    let [still, live] = use_hook(|| {
        use fts_audio_ui::widget::Rasterized;
        let card = Rc::new(RefCell::new(Card::default()));
        let live = widget(Parts::Live, Painter::new().draw_on(card.clone()));
        // Made for each window's device the layer is drawn on.
        let on_device: fts_audio_ui::widget::PostPasses = Rc::new(move || {
            card.borrow_mut().enter_device();
            let card = card.clone();
            Box::new(move |device, queue, target, format, size| card.borrow_mut().draw(device, queue, target, format, size))
        });
        [
            CustomWidgetAttr::new(Rasterized::new(widget(Parts::Still, Painter::new()))),
            CustomWidgetAttr::new(Rasterized::new(live).with_post_pass(on_device)),
        ]
    });
    // In a browser, in a canvas of its own (`web_canvas`), painted on the CPU.
    #[cfg(target_arch = "wasm32")]
    let widget = use_hook(|| web_canvas::Hosted::new(widget(Parts::All, Painter::new())));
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

    /// CPU cost of recording one live layer. Feed every strip a new peak every frame.
    #[test]
    #[ignore = "timing run: use --ignored --nocapture"]
    fn sixty_moving_meters() {
        let mut shown = strips(60);
        if let Some(pack) = std::env::var_os("METER_PACK") {
            shown.pages = theme::Look::open(std::path::Path::new(&pack), None, None).unwrap().pages;
        }
        for strip in &mut shown.strips {
            strip.values = strip.values.clone().num("track.fader", 0.7).num("track.number", 1.);
        }
        let shown = Rc::new(shown);
        let camera = Camera {
            scroll: 0.,
            width: 5160.,
            height: 600.,
        };
        let meters = Meters::new();
        let mut painter = Painter::new();
        let mut times = Vec::new();
        for frame in 0..420 {
            for (i, strip) in shown.strips.iter().enumerate() {
                let peak = ((i * 13 + frame * 7) % 100) as f64 / 100.;
                meters.set(
                    &strip.guid,
                    Reading {
                        left: peak,
                        right: peak * 0.9,
                        hold_left: peak,
                        hold_right: peak * 0.9,
                        peak,
                        clip: false,
                        correlation: 0.,
                    },
                );
            }
            let start = std::time::Instant::now();
            let mut scene = anyrender::Scene::new();
            let drawn = painter.paint(Parts::Live, &shown, &camera, (Some(&meters), None), 1., &mut scene);
            std::hint::black_box(&scene);
            let elapsed = start.elapsed();
            assert_eq!(drawn.live, 60);
            if frame >= 20 {
                times.push(elapsed);
            }
        }
        times.sort_unstable();
        eprintln!("60 strips, CPU recording: median {:?}, p95 {:?}", times[200], times[379]);
    }

    /// Same twelve visible strips, same meter updates, with and without the band.
    #[test]
    #[ignore = "manual timing, run alone"]
    fn overview_cost() {
        for count in [60, 200] {
            let bank = Rc::new(strips(count));
            let camera = Camera {
                scroll: 0.,
                width: 1032.,
                height: 600.,
            };
            let mut map = overview::Overview::default();
            let meters = Meters::new();
            let mut painters = [Painter::new(), Painter::new()];
            let mut times = [Vec::new(), Vec::new()];
            for frame in 0..420 {
                for (i, strip) in bank.strips.iter().enumerate() {
                    let peak = ((i * 13 + frame * 7) % 100) as f64 / 100.;
                    meters.set(
                        &strip.guid,
                        Reading {
                            left: peak,
                            right: peak,
                            peak,
                            ..Default::default()
                        },
                    );
                }
                for enabled in [frame % 2 == 0, frame % 2 != 0] {
                    let start = std::time::Instant::now();
                    let mut scene = anyrender::Scene::new();
                    let painted = painters[usize::from(enabled)].paint(Parts::Live, &bank, &camera, (Some(&meters), None), 1., &mut scene);
                    assert_eq!(painted.live, 12);
                    let band = enabled.then(|| map.draw(&bank, &meters, camera, (1032., 36., 1.)));
                    std::hint::black_box((&scene, &band));
                    if frame >= 20 {
                        times[usize::from(enabled)].push(start.elapsed());
                    }
                }
            }
            for (enabled, sample) in times.iter_mut().enumerate() {
                sample.sort_unstable();
                eprintln!(
                    "{count} tracks, overview {enabled}, median {:?}, p95 {:?}",
                    sample[200], sample[379]
                );
            }
        }
    }

    /// Strips made where dropped ones were: their moving parts are painted,
    /// not the ones from before.
    #[test]
    fn strips_where_dropped_ones_were_are_painted_again() {
        let camera = Camera {
            scroll: 0.0,
            width: 860.0,
            height: 600.0,
        };
        let mut painter = Painter::new();
        let mut live = |strips: &Rc<Strips>| {
            let scene = &mut anyrender::Scene::new();
            painter.paint(Parts::Live, strips, &camera, (None, None), 1.0, scene).live
        };
        let first = Rc::new(strips(1));
        // Ready beforehand: nothing else takes the freed place.
        let others: Vec<_> = (0..4_096).map(|_| strips(1)).collect();
        let mut placed = Vec::with_capacity(others.len());
        assert_eq!((live(&first), live(&first)), (1, 0));
        let gone = Rc::as_ptr(&first);
        drop(first);
        placed.extend(others.into_iter().map(Rc::new));
        let second = placed.iter().find(|strips| Rc::as_ptr(strips) == gone).unwrap_or(&placed[0]);
        assert_eq!(live(second), 1, "the parts from before stayed");
    }

    #[test]
    fn only_the_strips_on_screen_are_drawn_and_each_is_recorded_once() {
        let strips = Rc::new(strips(100));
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

    /// With a graphics card its strips' moving parts are instances, none of
    /// them vello's; without one, or once it's gone, vello draws them.
    #[test]
    fn a_card_draws_the_moving_parts_of_the_strips_on_screen() {
        let strips = Rc::new(strips(100));
        let card = Rc::new(RefCell::new(Card::default()));
        let mut painter = Painter::new().draw_on(card.clone());
        let meters = Meters::new();
        let mut paint = |parts, scroll: f64, scale: f64| {
            let camera = Camera {
                scroll,
                width: 860.0,
                height: 371.0,
            };
            let mut scene = anyrender::Scene::new();
            let painted = painter.paint(parts, &strips, &camera, (Some(&meters), None), scale, &mut scene);
            (painted.live, scene.flattened().len(), card.borrow().len())
        };
        let (_, vellos, cards) = paint(Parts::Live, 0.0, 1.0);
        assert!(vellos > 0 && cards == 0, "no device yet");
        card.borrow_mut().enter_device();
        let (live, vellos, all) = paint(Parts::Live, 0.0, 1.0);
        assert_eq!((live, vellos), (10, 0));
        assert_eq!(all % 10, 0, "ten strips alike");
        assert_eq!(paint(Parts::Live, 0.0, 1.0), (0, 0, all), "nothing moved");
        meters.set(
            "3",
            Reading {
                left: 0.8,
                ..Reading::default()
            },
        );
        assert_eq!(paint(Parts::Live, 0.0, 1.0).0, 1, "one meter did");
        assert_eq!(paint(Parts::Live, 43.0, 1.0).0, 1, "half a strip along: one more on screen");
        assert_eq!(paint(Parts::Live, 43.25, 1.0).0, 11, "a quarter pixel on, all are smoothed anew");
        assert_eq!(paint(Parts::Live, 43.0, 1.5).0, 11, "on another screen as well");
        card.borrow_mut().leave_device();
        let (live, vellos, cards) = paint(Parts::Live, 43.0, 1.5);
        assert!(live == 11 && vellos > 0 && cards == 0, "its device is gone");
    }

    /// The scale's marks light up at a peak of just as much, and what the card
    /// can't draw is painted for it once, not at every reading.
    #[test]
    fn a_peak_stays_as_it_is_and_a_refused_strip_is_not_asked_again() {
        let peak = 56.0 / 68.0;
        let reading = Reading {
            left: 0.500_1,
            peak,
            ..Reading::default()
        };
        assert_eq!(reading.in_steps(742.0).left, 0.5);
        assert_eq!(reading.in_steps(742.0).peak.to_bits(), peak.to_bits());
        // Use the same live layer as Painter when no automation is playing.
        let (pages, mut card) = (Pages::fts().moving(Moving::Meters), Card::default());
        let mut drawn = |at, refused| {
            let values = reading.told(Values::new());
            Live::drawn(&pages, (86.0, 371.0), &values, Some((&mut card, at)), refused)
        };
        assert!(matches!(drawn(Affine::IDENTITY, false), Live::Card(_)));
        assert!(matches!(drawn(Affine::rotate(0.1), false), Live::Recorded(_, true)));
        assert!(matches!(drawn(Affine::IDENTITY, true), Live::Recorded(_, true)));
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
        // Strips made anew are never where the painted ones were.
        layers.iter().for_each(|layer| layer.aim.set(Camera::default()));
        assert_eq!(wants(&layers), [false, false]);
        let painted = Rc::downgrade(&shown);
        drop(shown);
        for layer in &layers {
            layer.strips.replace(Some(Rc::new(strips(4))));
        }
        assert!(painted.upgrade().is_some(), "kept while they are the ones shown");
        assert_eq!(wants(&layers), [true, true]);
    }

    #[test]
    fn a_meter_is_painted_without_the_controls_beside_it() {
        let strips = Rc::new(strips(1));
        let camera = Camera {
            scroll: 0.0,
            width: 86.0,
            height: 600.0,
        };
        let meters = Meters::new();
        let mut painter = Painter::new();
        let mut paint = |parts, strips: &Rc<Strips>, meters: &Meters| {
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
        reading.correlation = -1.;
        meters.set("0", reading);
        assert_eq!(paint(Parts::Live, &strips, &meters).0.live, 1, "phase alone moves the meter");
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
    fn viewport_binding_depends_on_width_not_song_size() {
        let camera = Camera {
            scroll: 43.,
            width: 860.,
            height: 600.,
        };
        for count in [128, 256] {
            let tracks = strips(count);
            let start = std::time::Instant::now();
            let visible = accessible(&tracks, &camera);
            let elapsed = start.elapsed();
            let bound = visible.iter().filter(|c| c.role == "group").count();
            eprintln!("{count} strips: {bound} bound in {elapsed:?}");
            assert_eq!(bound, 11);
        }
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
