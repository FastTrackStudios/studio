//! A frame of the lanes: each page instance recorded once at its size and
//! placed by reference.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Weak};
// `std`'s panics in a browser; the same clock natively.
use web_time::Instant;

use anyrender::PaintScene as _;
use anyrender::recording::RenderCommand;
use kurbo::{Affine, Rect};

use crate::model::{Camera, Hit, Lanes, Shown};

/// A recording, kept by reference.
/// Commands recorded once and drawn by reference (`append_shared`).
pub type Recorded = Arc<Vec<RenderCommand>>;

/// A page at a size: what it depends on, its name, width and height in
/// quarter pixels.
type Sized = (u64, &'static str, u32, u32);

/// A slot: its name, box and ink.
type Slot = (String, Rect, peniko::Color);

/// A recording and the size it was recorded at.
type AtSize = ((f64, f64), Recorded);

/// How many recordings it keeps before it starts again: several screens'
/// worth (a zoom records every visible item at each new width).
const KEPT: usize = 16_384;

/// How many waveforms are known before they start again: more than a song
/// has items, few enough that hours of recording don't add up.
const KNOWN: usize = 65_536;

/// How far outside the view an item cut to the view reaches, pixels: its
/// edge never shows.
const MARGIN: f64 = 64.0;

/// Pages over the lanes narrower than this many pixels, side by side on a
/// row, are drawn as one.
const NARROW: f64 = 4.0;

/// How long a frame may spend recording, seconds; past it, what was
/// recorded at another size stands in stretched (2 ms, old Studio's
/// `FINE_BUDGET`).
const BUDGET: f64 = 0.002;

/// How far an item cut to the view is recorded past it either way, pixels.
const STEP: f64 = 512.0;

/// The canvas's memory between frames: every page instance recorded, by
/// what it depends on.
#[derive(Default)]
pub struct Painter {
    kept: HashMap<(u64, &'static str, u32, u32), Recorded>,
    /// Each page instance's last whole recording and its size: what stands
    /// in, stretched, for one there was no time to record at a new size
    /// (an item zoomed, a row made taller).
    latest: HashMap<(u64, &'static str), AtSize>,
    /// The pages it recorded with: another look starts again.
    pages: Option<theme::pages::Pages>,
    /// The strips' levels, for the heads' meters.
    levels: Option<crate::Levels>,
    /// The pages over the lanes for the people here.
    overlay: Option<crate::Overlay>,
    /// Each row's slot for what moves with time (its curve), at each size
    /// it's been recorded at.
    moving: HashMap<Sized, Slot>,
    /// Each head's meter slot at each height it's been recorded at.
    meters: HashMap<(u64, u32), MeterAt>,
    /// Every item's waveform, kept by level and chunk ([`crate::Waves`]).
    waves: Rc<RefCell<crate::Waves>>,
    /// What each waveform's key knows by its address, for as long as anything
    /// here is kept by that key ([`crate::Wave::known_by_address`]).
    known: HashMap<u64, Vec<Weak<dyn std::any::Any + Send + Sync>>>,
    /// Each item page's drawing as a function of its size, by what it shows:
    /// one for each span of sizes it's been drawn in ([`Fitted`]).
    scaled: HashMap<(u64, &'static str), Vec<Rc<Fitted>>>,
    /// Spans an item's page couldn't be fitted over (its structure changes
    /// inside it however it's split): recorded at its size there, never
    /// tried again.
    unfitted: std::collections::HashSet<(u64, &'static str, u64, u64)>,
    /// When this frame began: what it may spend fitting ([`BUDGET`]).
    started: Option<Instant>,
    /// Whether the view is moving (a scroll or a zoom under way): only then
    /// does a frame leave fits to later frames to keep up. A still view is
    /// drawn whole.
    hurry: bool,
    /// Where the last lanes frame put each head's meter (in the window's
    /// device space, the panel's clip, the slot, the strip): what the moving
    /// layer paints levels into ([`Painter::paint_moving`]).
    meter_spots: Vec<(Affine, MeterAt, String)>,
    /// How many lanes frames have been painted: the moving layer follows.
    pub generation: u64,
    /// The edit cursor and time selection, when the moving layer draws them.
    edits: Option<crate::cursor::Edits>,
    /// Whether rows' items are drawn from chunks recorded once at a zoom
    /// ([`Painter::set_chunked`]).
    chunked: bool,
    /// Rows' items in chunks recorded at one zoom: drawn scaled while a zoom
    /// stays near it, recorded again once it's moved further ([`Chunks`]).
    chunks: Chunks,
    /// The items the chunks are of, and how many lists of them there have
    /// been: what a chunk is known by on its way from a thread.
    chunks_of: Option<Held<Shown>>,
    lists: u64,
    /// The chunks of the zoom before: what stands in, scaled, where the
    /// zoom drawn now has no chunk recorded yet.
    previous: Option<Chunks>,
    /// Every row's items over the whole song, recorded at a zoom that shows
    /// it in one view, as frames have time: what stands in, scaled, where
    /// neither the zoom drawn nor the one before has the row yet (a
    /// browser's low-resolution tiles), so no frame records a row whole.
    overview: Option<Chunks>,
    /// The threads that record chunks, when it has them ([`Painter::record_on`]):
    /// then a frame asks for chunks and never records one while anything
    /// stands in.
    recorders: Option<crate::record::Recorders>,
    /// The lanes as the recording threads have them: for as long as the
    /// items are the ones it holds.
    shared: Option<Arc<Lanes>>,
    /// What this frame wants recorded, by how soon (lower first).
    wanted: Vec<(f64, crate::record::Job)>,
    /// Where items whose pages it can draw go instead of the scene
    /// ([`Painter::draw_instanced`]).
    instanced: Option<Rc<RefCell<crate::instanced::Instanced>>>,
    /// What the instanced items were placed for (the lanes and the view):
    /// the same again, they stand as they are.
    instanced_for: Option<(Held<Shown>, Option<Held<Hit>>, [u64; 6])>,
    /// Items left to the scene last frame (pages it couldn't draw instanced).
    fell_back: usize,
    /// This frame, the instanced items stand as they were: none placed.
    keep_items: bool,
    /// What the instanced heads were placed for (the heads on show and where,
    /// the view's top, the rows' zoom, its height); heads left to the scene
    /// last time.
    heads_for: Option<(u64, [u64; 4], u64)>,
    heads_fell_back: usize,
    /// The threads that fit pages, when it has them ([`Painter::fit_on`]),
    /// and what's been asked of them and not come back (by page and spans).
    fitters: Option<crate::fits::Fitters>,
    asked_fits: std::collections::HashSet<AskedFit>,
    /// How many looks' pages it has drawn: a fit asked under an earlier
    /// one is dropped when it comes back.
    looks: u64,
    /// When it first drew something moving: the clock a selected item
    /// loops its own length on.
    clock: Option<web_time::Instant>,
    /// The frames a second of what it drew moving last time (0: nothing).
    animating: f64,
}

/// What was drawn from a list, to tell it from another. The list itself may
/// be dropped; its place isn't given to a new one while this is held. (Known
/// by its address alone, a list built where a dropped one was would be taken
/// for it, and the picture from before would stay.)
struct Held<T>(Weak<Vec<T>>);

impl<T> Held<T> {
    fn of(list: &Arc<Vec<T>>) -> Held<T> {
        Held(Arc::downgrade(list))
    }
}

impl<T> PartialEq for Held<T> {
    fn eq(&self, other: &Self) -> bool {
        Weak::ptr_eq(&self.0, &other.0)
    }
}

/// The heads of `rows` and where `plan` draws them, as a number.
fn heads_on(lanes: &Lanes, plan: &crate::model::Plan<'_>, rows: std::ops::Range<usize>) -> u64 {
    use std::hash::{DefaultHasher, Hash as _, Hasher as _};
    let mut hasher = DefaultHasher::new();
    for index in rows {
        let (top, height) = plan.span(index);
        let head = lanes.rows[index].head.as_ref().map(|head| (head.page, head.key));
        (index, head, top.to_bits(), height.to_bits()).hash(&mut hasher);
    }
    hasher.finish()
}

/// Each row's items over spans of time, recorded at one zoom: by row,
/// whether its lanes are folded, and the chunk's place; each with the row
/// height it was recorded at.
#[derive(Default)]
struct Chunks {
    /// Which list of items they were recorded from ([`Painter::lists`]).
    list: u64,
    zoom: f64,
    /// Each with the row height it was recorded at and whether it's whole
    /// (an unfinished one, items left for a later frame, is recorded again
    /// when a frame has time).
    kept: HashMap<(usize, bool, i64), (Recorded, f64, bool)>,
}

impl Chunks {
    fn id(&self) -> crate::record::SetId {
        (self.list, self.zoom.to_bits())
    }
}

/// How far a zoom (or a row's height) moves from the chunks' before they're
/// recorded again, as a factor: until then they're drawn scaled. Further
/// in (less detail than the screen could show, briefly) than out (more
/// detail than it can show, which the GPU pays for: a waveform's columns
/// thinner than a pixel).
const CHUNK_STRETCH: (f64, f64) = (0.8, 2.0);

/// How long a frame may spend recording chunks, seconds: past it, the zoom
/// before's stand in (the GPU needs the rest of a 240 Hz frame).
const CHUNK_BUDGET: f64 = 0.001;

/// How many chunks are kept before they start again.
const CHUNKS_KEPT: usize = 32_768;

/// Which chunks a row is drawn from.
#[derive(Clone, Copy, PartialEq)]
enum Set {
    Current,
    Previous,
    Overview,
}

/// How long a frame may spend filling in the overview, seconds, past what
/// it spent on its own chunks.
const OVERVIEW_BUDGET: f64 = 0.0005;

/// A fit asked of the threads: its page's key and its spans (as bits).
type AskedFit = (u64, &'static str, [(u64, u64); 4]);

/// A row as a page is placed on it: its top and height, its share of its
/// laid-out height, and whether its take lanes are folded.
type OnRow = (((f64, f64), f64), bool);

/// How wide a chunk of a row is, pixels at its zoom.
const CHUNK_PX: f64 = 2048.0;

/// Items longer than this, pixels, are drawn each frame (cut to the view)
/// rather than recorded into a chunk.
const LONG_PX: f64 = 4.0 * CHUNK_PX;

/// An item page over a span of sizes: its drawing as a function of its size
/// (Frame's `Scaled`), and where its slots are, the same way.
pub(crate) struct Fitted {
    pub(crate) page: frame::render::canvas::Scaled,
    /// Each slot's box, its edges as functions of the inputs.
    pub(crate) slots: Vec<(String, [Inputs; 4], peniko::Color)>,
    /// The span of each input it was fitted over: width, height, fade in,
    /// fade out (pixels).
    spans: [(f64, f64); 4],
    /// Its page as the instanced renderer's primitives, compiled the first
    /// time it's drawn instanced ([`crate::instanced`]).
    pub(crate) prims: std::cell::OnceCell<Option<Rc<Vec<crate::instanced::Prim>>>>,
}

/// A page fitted, as it's made (on any thread): [`Fitted`] without what's
/// kept with it for drawing.
pub(crate) struct Fit {
    page: frame::render::canvas::Scaled,
    slots: Vec<(String, [Inputs; 4], peniko::Color)>,
    spans: [(f64, f64); 4],
}

impl From<Fit> for Fitted {
    fn from(fit: Fit) -> Fitted {
        Fitted {
            page: fit.page,
            slots: fit.slots,
            spans: fit.spans,
            prims: std::cell::OnceCell::new(),
        }
    }
}

/// `page` fitted over spans holding `inputs`: the spans as asked, then
/// halves of them where the page changes inside (fades first: a page's
/// bends are most often there, a handle kept off an item's edge, then the
/// size). None where it changes however they're split. `tries` counts fits.
pub(crate) fn search(
    lanes: &Lanes,
    page: &'static str,
    values_at: &dyn Fn(&[f64; 4]) -> theme::pages::Values,
    mut spans: [(f64, f64); 4],
    inputs: &[f64; 4],
    tries: &mut usize,
) -> Option<Fit> {
    let order = [2usize, 3, 0, 1];
    for _ in 0..64 {
        *tries += 1;
        if let Some(fit) = fit(lanes, page, values_at, spans, inputs) {
            return Some(fit);
        }
        // The page changes inside: the half holding these inputs.
        let halve = |(low, high): (f64, f64), at: f64| {
            let mid = (low + high) / 2.0;
            if at < mid { (low, mid) } else { (mid, high) }
        };
        // Down to a twentieth of a pixel: a page bends at round sizes (a
        // fade's handle at 2 and 4 px), and a span across one never fits.
        let splittable = |d: usize| spans[d].1 - spans[d].0 > 0.05;
        let Some(d) = order.into_iter().find(|d| splittable(*d)) else {
            if std::env::var_os("ARRANGEMENT_DEBUG_FITS").is_some() {
                // Which input changes the page's structure here.
                let count = |x: &[f64; 4]| {
                    let mut recording = frame::render::canvas::Recording::new();
                    lanes.pages.paint(
                        page,
                        (x[0], x[1]),
                        &values_at(x),
                        &mut recording,
                        Affine::IDENTITY,
                        lanes.ink,
                        &mut |canvas, _| frame::render::canvas::mark_slot(canvas),
                    );
                    let kinds: Vec<String> = recording.cmds.iter().map(|c| format!("{:?}", std::mem::discriminant(c))).collect();
                    (recording.cmds.len(), kinds)
                };
                let base: [f64; 4] = spans.map(|(low, _)| low);
                let (n0, k0) = count(&base);
                for d in 0..4 {
                    let mut x = base;
                    x[d] = spans[d].1;
                    let (n, k) = count(&x);
                    if n != n0 || k != k0 {
                        eprintln!("bend {page} input {d} between {:?} and {:?}: {n0} calls, then {n}", base, x);
                    }
                }
                eprintln!("unfittable {page} at {inputs:?}, spans {spans:?}");
            }
            return None;
        };
        spans[d] = halve(spans[d], inputs[d]);
    }
    None
}

/// A number as a function of an item's inputs (width, height, fades):
/// `a + Σ k·input`.
type Inputs = [f64; 5];

pub(crate) fn value_at(lin: &Inputs, inputs: &[f64; 4]) -> f64 {
    lin[0] + lin[1] * inputs[0] + lin[2] * inputs[1] + lin[3] * inputs[2] + lin[4] * inputs[3]
}

impl Fitted {
    fn covers(&self, inputs: &[f64; 4]) -> bool {
        self.spans.iter().zip(inputs).all(|((low, high), x)| (*low..=*high).contains(x))
    }
}

/// The name a page shared by many items is fitted with; each draws its own.
pub(crate) const STAND_IN: &str = "Item";

/// An item's inputs at `zoom`, drawn `size`: width, height, its fades in pixels.
fn inputs_of(item: &crate::model::Shown, (width, height): (f64, f64), zoom: f64) -> [f64; 4] {
    [width, height, item.fades.0 * zoom, item.fades.1 * zoom]
}

/// The narrowest an item is drawn from a fitted page, pixels: narrower,
/// it's recorded at its size (a few sizes, each laid out once for all).
const FIT_MIN_PX: f64 = 16.0;

/// What [`Painter::fitted_item`] found for an item.
#[derive(Clone)]
enum Fitting {
    /// Its page fitted over a span holding its size (or, out of time, one
    /// it has drawn past its span).
    Yes(Rc<Fitted>),
    /// None to be had here: recorded at its size.
    No,
    /// None yet, and no time left this frame to fit one: a later frame.
    Later,
}

impl PartialEq for Fitting {
    fn eq(&self, other: &Self) -> bool {
        matches!((self, other), (Fitting::No, Fitting::No) | (Fitting::Later, Fitting::Later))
    }
}

/// The span a size is fitted over first: the octave it's in (half as long
/// again either way when that one won't fit), from a pixel up.
fn octave(n: f64) -> (f64, f64) {
    let low = 2f64.powf(n.max(1.0).log2().floor());
    (low, low * 2.0)
}

/// Whether a factor is near enough one to draw chunks scaled by it ([`CHUNK_STRETCH`]).
fn near(factor: f64) -> bool {
    (CHUNK_STRETCH.0..=CHUNK_STRETCH.1).contains(&factor)
}

/// The chunks of row `index` at `zoom` the view reaches: from those whose
/// items can start left of it and still reach into it, to its right edge.
fn chunk_span(lanes: &Lanes, index: usize, zoom: f64, camera: &Camera) -> (i64, i64) {
    let (left_s, right_s) = camera.seconds();
    let runs = lanes.runs_between(index, left_s, right_s);
    let reach = runs
        .iter()
        .map(|run| run.shown.length * zoom)
        .filter(|px| *px <= LONG_PX)
        .fold(0.0, f64::max);
    let across = camera.zoom.max(f64::EPSILON) / zoom;
    let left = camera.scroll * zoom;
    let first = ((left - reach) / CHUNK_PX).floor().max(0.0) as i64;
    (first, ((left + camera.width / across) / CHUNK_PX).floor().max(0.0) as i64)
}

/// `a` mixed `t` of the way to `b`.
fn mix(a: peniko::Color, b: peniko::Color, t: f32) -> peniko::Color {
    let (a, b) = (a.components, b.components);
    peniko::Color::new([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t, a[3]])
}

/// What a frame took: how many instances it placed and how many it had to
/// record.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Painted {
    /// Where the frame's time went, milliseconds: the rows' grounds and the
    /// grid, the take lanes, the items, the heads, the ruler and bands.
    pub sections: [f32; 5],
    /// Candidate item runs examined by the painter.
    pub visited: usize,
    pub placed: usize,
    pub recorded: usize,
    /// Pages placed stretched, to be recorded exactly on a later frame:
    /// another frame is wanted.
    pub pending: usize,
    /// Items a plain block stood in for, their page not fitted yet (among
    /// the pending, not the placed).
    pub stood_in: usize,
    /// Waveform columns read from peaks.
    pub columns: usize,
    /// Runs of items drawn as one.
    pub runs: usize,
    /// Item pages fitted over a new span of sizes (each five recordings).
    pub fitted: usize,
    /// Pages drawn instanced on the GPU ([`Painter::draw_instanced`]), and
    /// heads among them.
    pub instanced: (usize, usize),
}

/// What a hand is writing: the old curve dimmed from where the pass began to
/// the play cursor, and the hand's own line over it, red as a recording is.
fn paint_ride(
    scene: &mut anyrender::Scene,
    at: Affine,
    ride: &crate::overlay::Ride,
    (top, bottom): (f64, f64),
    play: Option<f64>,
    camera: &Camera,
) {
    const INK: peniko::Color = peniko::Color::from_rgba8(0xff, 0x5c, 0x5c, 0xff);
    let Some(&(from, first)) = ride.points.first() else { return };
    let y = |value: f64| top + 2.0 + (1.0 - value.clamp(0.0, 1.0)) * (bottom - top - 4.0).max(0.0);
    let left = camera.x_of(from);
    let last = ride.points.last().map_or(left, |point| camera.x_of(point.0));
    let head = play.unwrap_or(last).max(last);
    let (a, b) = (left.max(0.0), head.min(camera.width));
    if b > a {
        let dim = peniko::Color::from_rgba8(0x0a, 0x0a, 0x0c, 0xc8);
        scene.fill(peniko::Fill::NonZero, at, dim, None, &Rect::new(a, top, b, bottom));
    }
    // What the view has of it, and a value before its left edge.
    let (seen, _) = camera.seconds();
    let start = ride.points.partition_point(|point| point.0 < seen).saturating_sub(1);
    let mut line = kurbo::BezPath::new();
    line.move_to((
        camera.x_of(ride.points[start].0),
        y(ride.points.get(start).map_or(first, |point| point.1)),
    ));
    let mut drawn = camera.x_of(ride.points[start].0);
    for (seconds, value) in &ride.points[start + 1..] {
        let x = camera.x_of(*seconds);
        // A hand says more than the screen has pixels for.
        if x - drawn >= 0.75 {
            line.line_to((x, y(*value)));
            drawn = x;
        }
    }
    line.line_to((last, y(ride.held)));
    line.line_to((head, y(ride.held)));
    scene.stroke(&kurbo::Stroke::new(2.0), at, INK, None, &line);
    scene.fill(peniko::Fill::NonZero, at, INK, None, &kurbo::Circle::new((head, y(ride.held)), 4.0));
}

impl Painter {
    #[must_use]
    pub fn new() -> Painter {
        Painter::default()
    }

    /// Seconds on the clock selected items loop on (from the first ask).
    fn clock_seconds(&mut self) -> f64 {
        self.clock.get_or_insert_with(web_time::Instant::now).elapsed().as_secs_f64()
    }

    /// Whether something was drawn moving last frame: frames go on at
    /// its rate.
    #[must_use]
    pub fn animating(&self) -> bool {
        self.animating > 0.0
    }

    /// Which frame of what moves is due now (0 while nothing moves): a
    /// frame is drawn again when it changes.
    #[must_use]
    pub fn motion_frame(&self) -> u64 {
        match self.clock {
            Some(clock) if self.animating > 0.0 => (clock.elapsed().as_secs_f64() * self.animating).floor() as u64,
            _ => 0,
        }
    }

    /// Paint the heads' meters from `levels` from now on.
    pub fn show_levels(&mut self, levels: crate::Levels) {
        self.levels = Some(levels);
    }

    /// Whether the view is moving now ([`Painter::hurry`]): a moving view's
    /// frames keep to their time and finish what's left on later frames.
    pub fn set_hurry(&mut self, hurry: bool) {
        self.hurry = hurry;
    }

    /// Draw each row's items from chunks of it recorded once at a zoom and
    /// replayed as the view scrolls or plays (old Studio's lanes, recorded
    /// once and replayed under the view): a frame appends what it sees.
    pub fn set_chunked(&mut self, chunked: bool) {
        self.chunked = chunked;
    }

    /// Draw items on the GPU from now on, a primitive an instance
    /// (`instanced`, which the host renders over the scene after it):
    /// those whose pages it can draw; the rest are recorded as before.
    pub fn draw_instanced(&mut self, instanced: Rc<RefCell<crate::instanced::Instanced>>) {
        self.instanced = Some(instanced);
    }

    /// Record rows' chunks on `recorders`' threads from now on: a frame
    /// draws what has come back, the zoom before's or the overview standing
    /// in for the rest, and records one itself only where nothing does.
    pub fn record_on(&mut self, recorders: crate::record::Recorders) {
        self.recorders = Some(recorders);
    }

    /// Forget what was recorded under other pages (another look), and
    /// start again where it has kept too much.
    pub(crate) fn follow_pages(&mut self, lanes: &Lanes) {
        if self.pages.as_ref() != Some(&lanes.pages) {
            self.kept.clear();
            self.latest.clear();
            // Another look: every page fitted under the last is another page.
            self.scaled.clear();
            self.unfitted.clear();
            // And everything else drawn from them: fits still out, chunks,
            // what's placed instanced.
            self.asked_fits.clear();
            self.looks += 1;
            (self.chunks, self.previous, self.overview) = (Chunks::default(), None, None);
            self.chunks_of = None;
            (self.instanced_for, self.heads_for) = (None, None);
            self.moving.clear();
            self.meters.clear();
            self.pages = Some(lanes.pages.clone());
        }
        if self.known.len() > KNOWN {
            // Everything kept by a waveform's key goes with what it's known by.
            self.kept.clear();
            self.latest.clear();
            self.scaled.clear();
            self.unfitted.clear();
            self.asked_fits.clear();
            self.looks += 1;
            self.waves.borrow_mut().forget();
            if let Some(instanced) = &self.instanced {
                instanced.borrow_mut().forget_waves();
                self.instanced_for = None;
            }
            self.known.clear();
        }
        if self.kept.len() > KEPT {
            self.kept.clear();
            self.meters.clear();
            self.moving.clear();
        }
        if self.latest.len() > KEPT {
            self.latest.clear();
        }
        if self.scaled.len() > KEPT {
            self.scaled.clear();
        }
        if self.unfitted.len() > KEPT {
            self.unfitted.clear();
        }
    }

    /// The lanes as the recording threads have them: shared once for each
    /// set of items.
    fn shared_lanes(&mut self, lanes: &Lanes) -> Arc<Lanes> {
        match &self.shared {
            Some(shared) if Arc::ptr_eq(&shared.items, &lanes.items) => shared.clone(),
            _ => {
                let shared = Arc::new(lanes.clone());
                self.shared = Some(shared.clone());
                shared
            }
        }
    }

    /// The chunks the threads have finished, each into its set (those of a
    /// set gone dropped).
    fn take_finished(&mut self) {
        let Some(recorders) = &self.recorders else { return };
        for done in recorders.finished() {
            let sets = [Some(&mut self.chunks), self.previous.as_mut(), self.overview.as_mut()];
            if let Some(set) = sets.into_iter().flatten().find(|set| set.id() == done.set) {
                set.kept.insert(done.key, (done.recorded, done.height, done.whole));
            }
        }
    }

    /// Chunk `key` of `set` wanted from the threads, `soon` its order.
    #[allow(clippy::too_many_arguments)]
    fn want(
        &mut self,
        lanes: &Lanes,
        set: (crate::record::SetId, f64),
        key: crate::record::ChunkKey,
        (height, share): (f64, f64),
        camera: &Camera,
        soon: f64,
    ) {
        let lanes = self.shared_lanes(lanes);
        self.wanted.push((
            soon,
            crate::record::Job {
                set: set.0,
                key,
                lanes,
                zoom: set.1,
                height,
                share,
                camera: *camera,
            },
        ));
    }

    /// What the item pages fitted so far are made of, by kind of call (a
    /// probe for what a GPU instancer must draw).
    #[must_use]
    pub fn census(&self) -> String {
        use frame::render::canvas::Lowered;
        let mut counts: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
        let moving = |t: &[frame::render::canvas::LinN; 6]| t[..4].iter().any(|n| !n.constant());
        for fitted in self.scaled.values().flatten() {
            for call in fitted.page.lowered() {
                let (kind, brush, transform) = match &call {
                    Lowered::Fill {
                        brush, transform, shape, ..
                    } => (format!("fill path ({} els)", shape.elements().len()), Some(*brush), Some(transform)),
                    Lowered::Stroke {
                        brush, transform, shape, ..
                    } => (
                        format!("stroke path ({} els)", shape.elements().len()),
                        Some(*brush),
                        Some(transform),
                    ),
                    Lowered::PushClip { transform, shape, .. } => {
                        (format!("clip path ({} els)", shape.elements().len()), None, Some(transform))
                    }
                    Lowered::PushOpacity { transform, alpha, .. } => (
                        if call.is_slot() {
                            "slot".into()
                        } else {
                            format!("opacity {alpha}")
                        },
                        None,
                        Some(transform),
                    ),
                    Lowered::Pop => ("pop".into(), None, None),
                    Lowered::FillRect { brush, transform, .. } => ("fill rect".into(), Some(*brush), Some(transform)),
                    Lowered::StrokeRect { brush, transform, .. } => ("stroke rect".into(), Some(*brush), Some(transform)),
                    Lowered::PushClipRect { transform, .. } => ("clip rect".into(), None, Some(transform)),
                    Lowered::Text { run, transform, .. } => (
                        format!(
                            "text cut={}",
                            run.cut.as_ref().map_or("-".to_owned(), |cut| format!("{:?}", cut.how))
                        ),
                        None,
                        Some(transform),
                    ),
                    Lowered::Glyphs { transform, .. } => ("glyphs".into(), None, Some(transform)),
                };
                *counts.entry(kind).or_default() += 1;
                if let Some(brush) = brush
                    && !matches!(brush, peniko::Brush::Solid(_))
                {
                    let what = match brush {
                        peniko::Brush::Gradient(g) => format!("  gradient {:?} {} stops", std::mem::discriminant(&g.kind), g.stops.len()),
                        _ => "  image brush".to_owned(),
                    };
                    *counts.entry(what).or_default() += 1;
                    if let peniko::Brush::Gradient(g) = brush {
                        *counts
                            .entry(format!("  gradient {:?}", g.kind).chars().take(60).collect())
                            .or_default() += 1;
                    }
                }
                if transform.is_some_and(moving) {
                    *counts.entry("  transform scales with inputs".into()).or_default() += 1;
                }
            }
        }
        let pages = self.scaled.values().map(Vec::len).sum::<usize>();
        let mut out = format!("{pages} fitted pages, {} looks\n", self.scaled.len());
        for (kind, n) in counts {
            out += &format!("  {n:6} {kind}\n");
        }
        out
    }

    /// Draw the edit cursor and time selection from `edits`, on the moving
    /// layer, from now on (not from the lanes).
    pub fn show_edits(&mut self, edits: crate::cursor::Edits) {
        self.edits = Some(edits);
    }

    /// Paint `overlay`'s pages over the lanes from now on.
    pub fn show_overlay(&mut self, overlay: crate::Overlay) {
        self.overlay = Some(overlay);
    }

    /// The lanes as the camera sees them, at `scale` device pixels a
    /// logical one, into `scene`.
    /// `play` is where the play cursor is drawn now and how long its trail
    /// is, pixels ([`crate::Play::at`]).
    pub fn paint(&mut self, lanes: &Lanes, camera: &Camera, play: Option<(f64, f64)>, scale: f64, scene: &mut anyrender::Scene) -> Painted {
        self.paint_part(Part::Both, lanes, camera, play, scale, scene)
    }

    /// [`Painter::paint`]'s lanes alone (grounds, grid, items, ruler and
    /// bands across): a layer a horizontal scroll or zoom repaints, never
    /// the track panel.
    pub fn paint_lanes(&mut self, lanes: &Lanes, camera: &Camera, scale: f64, scene: &mut anyrender::Scene) -> Painted {
        self.paint_part(Part::Lanes, lanes, camera, None, scale, scene)
    }

    /// [`Painter::paint`]'s track panel alone (the rows' heads, its foot,
    /// its column over the ruler): a layer only a vertical scroll, a rows'
    /// zoom or a head that changed repaints.
    pub fn paint_panel(&mut self, lanes: &Lanes, camera: &Camera, scale: f64, scene: &mut anyrender::Scene) -> Painted {
        self.paint_part(Part::Panel, lanes, camera, None, scale, scene)
    }

    fn paint_part(
        &mut self,
        part: Part,
        lanes: &Lanes,
        camera: &Camera,
        play: Option<(f64, f64)>,
        scale: f64,
        scene: &mut anyrender::Scene,
    ) -> Painted {
        // Instanced only once its pass has run on a GPU (none headless):
        // until then the items go into the scene.
        let parked = if self.instanced.as_ref().is_some_and(|instanced| !instanced.borrow().active()) {
            self.instanced.take()
        } else {
            None
        };
        let painted = self.paint_part_with(part, lanes, camera, play, scale, scene);
        if parked.is_some() {
            self.instanced = parked;
        }
        painted
    }

    fn paint_part_with(
        &mut self,
        part: Part,
        lanes: &Lanes,
        camera: &Camera,
        play: Option<(f64, f64)>,
        scale: f64,
        scene: &mut anyrender::Scene,
    ) -> Painted {
        let (with_lanes, with_panel) = (part != Part::Panel, part != Part::Lanes);
        // Scrolled a whole number of pixels: an item lands on the same
        // pixel whether it's drawn alone or from a chunk recorded once.
        let zoom = camera.zoom.max(f64::EPSILON);
        let camera = &Camera {
            scroll: (camera.scroll * zoom).round() / zoom,
            ..*camera
        };
        self.follow_pages(lanes);
        let fitted_elsewhere = self.take_fits();
        let mut painted = Painted::default();
        painted.fitted += fitted_elsewhere;
        let started = Instant::now();
        let mut mark = started;
        self.started = Some(started);
        if with_lanes && let Some(instanced) = &self.instanced {
            let now = (
                Held::of(&lanes.items),
                // Detection and marker corrections can leave every item unchanged.
                (!lanes.hits.is_empty()).then(|| Held::of(&lanes.hits)),
                [camera.scroll, camera.zoom, camera.top, camera.rows, camera.width, camera.height].map(f64::to_bits),
            );
            // (Not while a fit is out: what stands in for it is placed again
            // when it's back.)
            let same = self.instanced_for.as_ref() == Some(&now)
                && self.fell_back == 0
                && instanced.borrow().pending == 0
                && self.asked_fits.is_empty();
            self.instanced_for = Some(now);
            self.keep_items = same;
            if !same {
                self.fell_back = 0;
            }
            instanced.borrow_mut().begin(!same);
        }
        if self.chunked && with_lanes {
            self.choose_chunks(lanes, camera);
            self.take_finished();
            self.wanted.clear();
        }
        if with_panel {
            self.meter_spots.clear();
        }
        self.generation = self.generation.wrapping_add(1);
        if self.scaled.len() > KEPT {
            self.scaled.clear();
        }
        if self.unfitted.len() > KEPT {
            self.unfitted.clear();
        }
        let window = Affine::scale(scale);
        // The lanes are right of the panel: drawn in their own space, moved.
        let device = window * Affine::translate((lanes.panel, 0.0));
        // The rows start below the ruler and the bands: `y0` is where the
        // first row's top is drawn, scrolled.
        let lanes_h = (camera.height - lanes.top).max(0.0);
        let y0 = lanes.top - camera.top;
        // Where each row is drawn: as laid out, or taller or shorter by a
        // rows' zoom moved since.
        let plan = crate::model::Plan::of(lanes, camera.rows);
        let rows = plan.between(camera.top, camera.top + lanes_h);
        let (left_s, right_s) = camera.seconds();
        if with_lanes {
            scene.push_clip_layer(
                peniko::Fill::NonZero,
                device,
                &Rect::new(0.0, lanes.top, camera.width, camera.height),
            );

            // Each row's ground, at the view's width: it doesn't scroll across.
            for index in rows.clone().filter(|index| lanes.rows[*index].follow.is_none()) {
                let (row, (top, height)) = (&lanes.rows[index], plan.span(index));
                // Instanced, a row without a fill of its own is replayed from its
                // page fitted over heights (no layout at each height of a rows'
                // zoom); still under the grid, in the scene.
                if self.instanced.is_some() && row.fill.is_none() {
                    let inputs = [camera.width, height, 0.0, 0.0];
                    let spans = [(camera.width, camera.width), octave(height), (0.0, 0.0), (0.0, 0.0)];
                    let values = || crate::fits::ValuesOf::Fixed(row.values.clone());
                    if let Fitting::Yes(fitted) =
                        self.fitted_page(lanes, ((row.key, row.page), row.page), (inputs, spans), &values, &mut painted)
                    {
                        let font = lanes.pages.theme_of(row.page).map(|theme| theme.font().clone()).unwrap_or_default();
                        let mut canvas = fts_audio_ui::painting::Painting(frame::theme::runtime::AnyRender(&mut *scene));
                        fitted.page.replay_inputs(
                            &mut canvas,
                            device * Affine::translate((0.0, y0 + top)),
                            &inputs,
                            &font,
                            None,
                            &mut |_, _| {},
                        );
                        painted.placed += 1;
                        continue;
                    }
                }
                let (recorded, fit) = self.fitted(
                    lanes,
                    (row.key, row.key),
                    row.page,
                    (camera.width, height),
                    &row.values,
                    row.fill.as_deref().map(|fill| fill as &crate::model::Paints),
                    (started, false),
                    &mut painted,
                );
                scene.append_shared(&recorded, device * Affine::translate((0.0, y0 + top)) * fit);
                painted.placed += 1;
            }

            // The grid over the grounds, a line each, one recording per kind:
            // bars thinned to 16 px apart, beats where they're 12 apart.
            let ground = (plan.height() - camera.top).min(lanes_h);
            if ground > 0.0 {
                let grid_lines = if lanes.rulers.main == timeline::RulerMode::Bars {
                    grid(&lanes.bars, &lanes.bar_beats, (left_s, right_s), camera.zoom)
                } else {
                    crate::ruler::absolute_ticks(
                        lanes.rulers.main,
                        lanes.rulers.rate,
                        lanes.sample_rate,
                        (left_s, right_s),
                        camera.zoom,
                    )
                    .into_iter()
                    .map(|tick| (tick.at, true))
                    .collect()
                };
                for (at, bar) in grid_lines {
                    let page = if bar { "grid.bar" } else { "grid.beat" };
                    let values = theme::pages::Values::new().flag("tick.bar", bar);
                    let recorded = self.recorded(lanes, u64::from(bar), page, (1.0, ground), &values, None, &mut painted);
                    scene.append_shared(&recorded, device * Affine::translate((camera.x_of(at).floor(), lanes.top)));
                    painted.placed += 1;
                }
            }

            // A row with something that moves with time (an envelope lane and
            // its curve) over the grid: its page recorded once for its size, as
            // any row's, and what moves drawn into its slot for where the view
            // is now, straight into the frame (old Studio's curves, replayed
            // under the view rather than recorded again).
            for index in rows.clone() {
                let (row, (top, height)) = (&lanes.rows[index], plan.span(index));
                let Some(follow) = &row.follow else { continue };
                let size = (camera.width, height);
                let found: Rc<RefCell<Option<(String, Rect, peniko::Color)>>> = Rc::default();
                let noting: Rc<crate::model::Paints> = {
                    let found = found.clone();
                    Rc::new(move |_: &mut dyn theme::pages::Canvas, slot: &theme::pages::SlotAt<'_>| {
                        found
                            .borrow_mut()
                            .get_or_insert_with(|| (slot.name.to_owned(), slot.rect, slot.ink));
                    })
                };
                let (recorded, fit) = self.fitted(
                    lanes,
                    (row.key, row.key),
                    row.page,
                    size,
                    &row.values,
                    Some(&*noting),
                    (started, false),
                    &mut painted,
                );
                let sized = (row.key, row.page, size.0.round() as u32, (size.1 * 4.0).round() as u32);
                if let Some(slot) = found.borrow_mut().take() {
                    self.moving.insert(sized, slot);
                }
                let at = device * Affine::translate((0.0, y0 + top));
                scene.append_shared(&recorded, at * fit);
                painted.placed += 1;
                if let Some((name, rect, ink)) = self.moving.get(&sized) {
                    scene.push_clip_layer(peniko::Fill::NonZero, at, rect);
                    follow(
                        &mut fts_audio_ui::painting::Painting(frame::theme::runtime::AnyRender(scene)),
                        &theme::pages::SlotAt {
                            name,
                            rect: *rect,
                            at,
                            ink: *ink,
                        },
                        camera,
                    );
                    scene.pop_layer();
                }
            }

            painted.sections[0] += mark.elapsed().as_secs_f32() * 1e3;
            mark = Instant::now();
            // Each row's bands (its take lanes), at the view's width; none where
            // they're drawn too thin to read (the row shows what plays).
            for index in rows.clone() {
                let (row, (top, _), share) = (&lanes.rows[index], plan.span(index), plan.share(index));
                if row
                    .layers
                    .first()
                    .is_some_and(|layer| layer.height * share < crate::model::LANE_MIN_PX)
                {
                    continue;
                }
                for layer in &row.layers {
                    let (recorded, fit) = self.fitted(
                        lanes,
                        (layer.key, layer.key),
                        layer.page,
                        (camera.width, layer.height * share),
                        &layer.values,
                        None,
                        (started, false),
                        &mut painted,
                    );
                    scene.append_shared(&recorded, device * Affine::translate((0.0, y0 + top + layer.top * share)) * fit);
                    painted.placed += 1;
                }
            }

            painted.sections[1] += mark.elapsed().as_secs_f32() * 1e3;
            mark = Instant::now();
            // The spans under the items (a comp's areas), then the items over
            // them, culled by row and time.
            for index in rows.clone() {
                if self.keep_items {
                    break;
                }
                let row = (plan.span(index), plan.share(index));
                // A comp's areas, on take lanes drawn wide enough to see.
                let folded_lanes = lanes.rows[index]
                    .layers
                    .first()
                    .is_some_and(|layer| layer.height * row.1 < crate::model::LANE_MIN_PX);
                if !folded_lanes {
                    for shown in &lanes.under[lanes.under_on(index)] {
                        self.place(lanes, shown, (row, false), camera, (device, y0), scene, &mut painted);
                    }
                }
                if lanes.runs.is_empty() {
                    for shown in &lanes.items[lanes.items_on(index)] {
                        self.place(lanes, shown, (row, false), camera, (device, y0), scene, &mut painted);
                    }
                    continue;
                }
                // Its runs: one drawn as one where its items are narrow on
                // average, else each item; what's off screen isn't looked at.
                // Take lanes too thin to read: what plays, the row's height.
                let folded = lanes.rows[index]
                    .layers
                    .first()
                    .is_some_and(|layer| layer.height * row.1 < crate::model::LANE_MIN_PX);
                if self.chunked && !lanes.runs.is_empty() {
                    self.paint_row_chunks(lanes, index, (row, folded), camera, (device, y0), scene, &mut painted);
                    continue;
                }
                for run in lanes.runs_between(index, left_s, right_s) {
                    painted.visited += 1;
                    if folded && !run.shown.plays {
                        continue;
                    }
                    // (Runs are in order of start within each band: past the
                    // view here, another band's may still be in it.)
                    if run.shown.start > right_s {
                        continue;
                    }
                    if run.shown.start + run.shown.length < left_s {
                        continue;
                    }
                    let count = run.items.len();
                    if count > 1 && run.shown.length * camera.zoom / (count as f64) < crate::model::RUN_PX {
                        self.place(lanes, &run.shown, (row, folded), camera, (device, y0), scene, &mut painted);
                        painted.runs += 1;
                    } else {
                        for shown in &lanes.items[run.items.clone()] {
                            self.place(lanes, shown, (row, folded), camera, (device, y0), scene, &mut painted);
                        }
                    }
                }
            }

            // Over the items, each staff's start at the left where its own has
            // scrolled away (a score's continuous view keeps them).
            if !(self.instanced.is_some() && self.keep_items) {
                for (detail, whole) in starts(lanes, camera, (&plan, y0)) {
                    match &self.instanced {
                        Some(instanced) => {
                            let clip = device.transform_rect_bbox(Rect::new(0.0, lanes.top, camera.width, camera.height));
                            instanced.borrow_mut().detail_start(detail, (device, 0.0), whole, camera.zoom, clip);
                        }
                        None => {
                            scene.push_clip_layer(
                                peniko::Fill::NonZero,
                                device,
                                &Rect::new(0.0, lanes.top, camera.width, camera.height),
                            );
                            detail.start(
                                &mut fts_audio_ui::painting::Painting(frame::theme::runtime::AnyRender(scene)),
                                (device, 0.0),
                                whole,
                                camera.zoom,
                            );
                            scene.pop_layer();
                        }
                    }
                }
            }

            if self.chunked && !lanes.runs.is_empty() {
                self.grow_overview(lanes, (&plan, rows.clone()), camera, &mut painted);
                // What this frame wants, soonest first, to the threads; another
                // frame is wanted until it's here.
                if let Some(recorders) = &self.recorders {
                    let mut wanted = std::mem::take(&mut self.wanted);
                    wanted.sort_by(|a, b| a.0.total_cmp(&b.0));
                    if !wanted.is_empty() {
                        painted.pending += 1;
                    }
                    recorders.ask(wanted.into_iter().map(|(_, job)| job));
                }
            }
            if !lanes.overlays.is_empty() && !self.keep_items {
                let bounds = Rect::new(0.0, lanes.top, camera.width, camera.height);
                for index in rows.clone() {
                    let (row_top, height) = plan.span(index);
                    let share = plan.share(index);
                    let folded = lanes.rows[index]
                        .layers
                        .first()
                        .is_some_and(|layer| layer.height * share < crate::model::LANE_MIN_PX);
                    for item in &lanes.items[lanes.items_on(index)] {
                        if (folded && !item.plays) || item.start >= right_s || item.start + item.length <= left_s {
                            continue;
                        }
                        let Some(draw) = lanes.overlays.get(&item.id) else { continue };
                        let (top, tall) = item
                            .band
                            .filter(|_| !folded)
                            .map_or((1., height - 3.), |(top, h)| (top * share, h * share));
                        let y = y0 + row_top + top;
                        let rect = Rect::new(camera.x_of(item.start), y, camera.x_of(item.start + item.length), y + tall).intersect(bounds);
                        if rect.is_zero_area() {
                            continue;
                        }
                        if let Some(instanced) = &self.instanced {
                            instanced
                                .borrow_mut()
                                .item_overlay(draw, device, rect, camera, device.transform_rect_bbox(rect));
                        } else {
                            scene.push_clip_layer(peniko::Fill::NonZero, device, &rect);
                            draw(
                                &mut fts_audio_ui::painting::Painting(frame::theme::runtime::AnyRender(scene)),
                                device,
                                rect,
                                camera,
                            );
                            scene.pop_layer();
                        }
                    }
                }
            }
            if !lanes.hit_strips.is_empty() {
                scene.push_clip_layer(
                    peniko::Fill::NonZero,
                    device,
                    &Rect::new(0., lanes.top, camera.width, camera.height),
                );
                for strip in &lanes.hit_strips {
                    if !rows.contains(&strip.row) || strip.end < left_s || strip.start > right_s {
                        continue;
                    }
                    let (top, height) = plan.span(strip.row);
                    let bottom = y0 + top + height - 1.;
                    let left = camera.x_of(strip.start).max(0.);
                    let right = camera.x_of(strip.end).min(camera.width);
                    let blue = peniko::Color::from_rgb8(89, 166, 255);
                    let amber = peniko::Color::from_rgb8(251, 191, 36);
                    let (ink, h) = match strip.rate {
                        None => ((if strip.warn { amber } else { blue }).multiply_alpha(0.10), height - 1.),
                        Some(rate) => {
                            let colour = if rate <= 0.5 {
                                peniko::Color::from_rgb8(248, 77, 77)
                            } else if rate < 0.85 {
                                amber
                            } else {
                                blue
                            };
                            if height >= 28. && right - left >= 48. {
                                theme::pages::text(
                                    &mut fts_audio_ui::painting::Painting(frame::theme::runtime::AnyRender(scene)),
                                    device,
                                    (left + 4., bottom - 15.),
                                    10.,
                                    colour,
                                    &format!("{rate:.2}×"),
                                );
                            }
                            (colour.multiply_alpha(if rate >= 0.85 { 0.4 } else { 0.85 }), 4_f64.min(height))
                        }
                    };
                    scene.fill(
                        peniko::Fill::NonZero,
                        device,
                        ink,
                        None,
                        &Rect::new(left, bottom - h, right, bottom),
                    );
                }
                scene.pop_layer();
            }
            // The hits over the items (old Studio's hit overlay).
            if !lanes.hits.is_empty() && !self.keep_items {
                self.paint_hits(lanes, (&plan, rows.clone()), camera, (device, y0), scene);
            }
            if !self.keep_items {
                let bounds = Rect::new(0., lanes.top, camera.width, camera.height);
                for index in rows.clone() {
                    let (top, _) = plan.span(index);
                    let share = plan.share(index);
                    for layer in &lanes.rows[index].layers {
                        let height = layer.height * share;
                        if layer.label.is_empty() || height < crate::model::LANE_MIN_PX.max(12.) {
                            continue;
                        }
                        let y = y0 + top + layer.top * share + (height - 13.) * 0.5;
                        let rect = Rect::new(1., y, 9. + layer.label.len() as f64 * 6., y + 13.);
                        if rect.intersect(bounds).is_zero_area() {
                            continue;
                        }
                        let ground = peniko::Color::from_rgba8(21, 23, 27, 232);
                        let ink = peniko::Color::from_rgb8(225, 230, 237);
                        if let Some(instanced) = &self.instanced {
                            let clip = device.transform_rect_bbox(bounds);
                            let mut surface = instanced.borrow_mut();
                            surface.fill_rect(device.transform_rect_bbox(rect), ground.components, clip);
                            surface.lane_label(device, clip, y, ink, &layer.label);
                        } else {
                            scene.push_clip_layer(peniko::Fill::NonZero, device, &bounds);
                            scene.fill(peniko::Fill::NonZero, device, ground, None, &rect);
                            theme::pages::text(
                                &mut fts_audio_ui::painting::Painting(frame::theme::runtime::AnyRender(scene)),
                                device,
                                (5., y + 1.),
                                10.,
                                ink,
                                &layer.label,
                            );
                            scene.pop_layer();
                        }
                    }
                }
            }
            painted.sections[2] += mark.elapsed().as_secs_f32() * 1e3;
            mark = Instant::now();
            for curve in &lanes.curves {
                if !rows.contains(&curve.row) {
                    continue;
                }
                let (top, height) = plan.span(curve.row);
                let first = curve.points.partition_point(|p| f64::from(p.0) < camera.scroll).saturating_sub(1);
                let last = (curve.points.partition_point(|p| camera.x_of(f64::from(p.0)) <= camera.width) + 1).min(curve.points.len());
                let mut path = kurbo::BezPath::new();
                for (n, &(at, value)) in curve.points[first..last].iter().enumerate() {
                    let xy = (
                        camera.x_of(f64::from(at)),
                        y0 + top + 2. + (height - 4.).max(0.) * (1. - f64::from(value.clamp(0., 1.))),
                    );
                    if n == 0 { path.move_to(xy) } else { path.line_to(xy) }
                }
                scene.stroke(
                    &kurbo::Stroke::new(3.0),
                    device,
                    peniko::Color::BLACK.multiply_alpha(0.65),
                    None,
                    &path,
                );
                scene.stroke(&kurbo::Stroke::new(1.5), device, curve.ink, None, &path);
            }
            // Pages at a time on a row (envelope points), over the items.
            for dot in &lanes.dots {
                if !rows.contains(&dot.row) {
                    continue;
                }
                let x = camera.x_of(dot.at);
                if x + dot.size.0 < 0.0 || x - dot.size.0 > camera.width {
                    continue;
                }
                let (top, height) = plan.span(dot.row);
                let recorded = self.recorded(lanes, dot.key, dot.page, dot.size, &dot.values, None, &mut painted);
                let at = (x - dot.size.0 / 2.0, y0 + top + height * dot.down - dot.size.1 / 2.0);
                scene.append_shared(&recorded, device * Affine::translate(at));
                painted.placed += 1;
            }

            // The lines the bands' edges drop through the lanes (old Studio's
            // `lane_lines`), from under their bands.
            for drop in &lanes.drops {
                let x = camera.x_of(drop.at).round();
                if x < 0.0 || x > camera.width {
                    continue;
                }
                let from = lanes.bands.get(drop.band).map_or(lanes.top, |band| band.top + band.height - 2.0);
                scene.fill(
                    peniko::Fill::NonZero,
                    device,
                    drop.colour,
                    None,
                    &Rect::new(x, from, x + 1.0, camera.height),
                );
            }

            // The time selection and the edit cursor, then the play cursor over
            // them (where the audio is reads over where you left off).
            let x_of = |at: f64| camera.x_of(at);
            if self.edits.is_none() {
                crate::cursor::paint_edit(
                    scene,
                    device,
                    lanes.edit,
                    lanes.selection,
                    (lanes.colours.edit, lanes.colours.selection),
                    x_of,
                    lanes.top,
                    camera.height,
                    0.0,
                );
            }
            // The play cursor: here only when no moving layer draws it (and
            // over instanced items, with them).
            if let Some((at, trail)) = play {
                // Lighting items' effects moving (#1144's rule), as the moving
                // layer draws them where there's one.
                let clock = self.clock_seconds();
                let moving = moving_items(lanes, camera, Some((at, trail)), clock, (&plan, y0));
                self.animating = moving.iter().map(|(detail, ..)| detail.moving_fps()).fold(0.0, f64::max);
                for (detail, rect, seconds) in moving {
                    match &self.instanced {
                        Some(instanced) => {
                            let clip = device.transform_rect_bbox(Rect::new(0.0, lanes.top, camera.width, camera.height));
                            instanced.borrow_mut().moving(detail, device, rect, seconds, clip);
                        }
                        None => {
                            let _ = detail.moving(
                                &mut fts_audio_ui::painting::Painting(frame::theme::runtime::AnyRender(&mut *scene)),
                                device,
                                rect,
                                seconds,
                            );
                        }
                    }
                }
                // The notes playing, lit, under the cursor (only while it plays).
                let lit = if trail > 0.0 {
                    playing_boxes(lanes, camera, at, (&plan, y0))
                } else {
                    Vec::new()
                };
                for (rect, values, key) in lit {
                    let size = (rect.width().round().max(1.0), rect.height().round().max(1.0));
                    match &self.instanced {
                        Some(instanced) => {
                            let clip = device.transform_rect_bbox(Rect::new(0.0, lanes.top, camera.width, camera.height));
                            instanced.borrow_mut().page_over(
                                &lanes.pages,
                                (crate::model::PLAYING_PAGE, size, values),
                                device * Affine::translate((rect.x0.round(), rect.y0.round())),
                                lanes.ink,
                                clip,
                            );
                        }
                        None => {
                            let recorded = self.recorded(
                                lanes,
                                key ^ 0x9e37_79b9,
                                crate::model::PLAYING_PAGE,
                                size,
                                values,
                                None,
                                &mut painted,
                            );
                            scene.append_shared(&recorded, device * Affine::translate((rect.x0.round(), rect.y0.round())));
                        }
                    }
                }
                let look = crate::cursor::Look::of(lanes.colours.play);
                match &self.instanced {
                    Some(instanced) => {
                        let clip = device.transform_rect_bbox(Rect::new(0.0, lanes.top, camera.width, camera.height));
                        let (top, bottom) = (
                            device * kurbo::Point::new(0.0, lanes.top),
                            device * kurbo::Point::new(camera.x_of(at), camera.height),
                        );
                        instanced
                            .borrow_mut()
                            .play(look, trail, (bottom.x, top.y, bottom.y), (device.as_coeffs()[0], clip));
                    }
                    None => crate::cursor::paint_play(scene, device, look, trail, camera.x_of(at), lanes.top, camera.height, 0.0),
                }
            }
            scene.pop_layer();
        }

        // The rows' heads in the panel, scrolled down with them, each
        // with its strip's meter; under the last, the panel's foot.
        if with_panel && lanes.panel > 0.0 {
            scene.push_clip_layer(
                peniko::Fill::NonZero,
                window,
                &Rect::new(0.0, lanes.top, lanes.panel, camera.height),
            );
            // Instanced heads stand as they were unless the view moved down,
            // the rows' zoom changed or a head was left to the scene.
            let keep_heads = match &self.instanced {
                Some(instanced) if with_lanes => {
                    let now = (
                        heads_on(lanes, &plan, rows.clone()),
                        [camera.top, camera.rows, camera.height, lanes.panel].map(f64::to_bits),
                        self.turns(),
                    );
                    let same = self.heads_for == Some(now) && self.heads_fell_back == 0 && self.asked_fits.is_empty();
                    self.heads_for = Some(now);
                    self.heads_fell_back = 0;
                    instanced.borrow_mut().begin_panel(!same);
                    same
                }
                _ => false,
            };
            for index in rows.clone() {
                let (row, (top, height)) = (&lanes.rows[index], plan.span(index));
                let Some(head) = &row.head else { continue };
                let held = self.levels.as_ref().and_then(|levels| levels.preview(head));
                let head = held.as_ref().unwrap_or(head);
                // Its meter where its page puts it at this height: noted as
                // it's recorded, kept with the recording.
                let size = (lanes.panel, height - 1.0);
                // Instanced, where its page can be (drawn with the items: one
                // painter drawing both): its meter where the fitted page puts it.
                if with_lanes && let Some(instanced) = self.instanced.clone() {
                    let fitting = self.fitted_head(lanes, head, size, &mut painted);
                    if let Fitting::Yes(fitted) = fitting
                        && instanced.borrow_mut().draws(&fitted)
                    {
                        let at = window * Affine::translate((0.0, y0 + top));
                        let inputs = [size.0, size.1, 0.0, 0.0];
                        if !keep_heads {
                            let font = lanes
                                .pages
                                .theme_of(head.page)
                                .map(|theme| theme.font().clone())
                                .unwrap_or_default();
                            let clip = window.transform_rect_bbox(Rect::new(0.0, lanes.top, lanes.panel, camera.height));
                            instanced.borrow_mut().place(&crate::instanced::Placed {
                                page: fitted.clone(),
                                at,
                                inputs,
                                wave: None,
                                bars: false,
                                rename: None,
                                font,
                                zoom: camera.zoom,
                                clip,
                                fill: None,
                                cut: 0.0,
                                detail: None,
                            });
                        }
                        painted.placed += 1;
                        painted.instanced.1 += 1;
                        if let Some(meter) = &head.meter {
                            let slot = |called: &str| {
                                fitted.slots.iter().find(|(name, ..)| name == called).map(|(_, edges, ink)| {
                                    (
                                        Rect::new(
                                            value_at(&edges[0], &inputs),
                                            value_at(&edges[1], &inputs),
                                            value_at(&edges[2], &inputs),
                                            value_at(&edges[3], &inputs),
                                        ),
                                        *ink,
                                    )
                                })
                            };
                            let found = MeterAt {
                                bar: slot("meter").unwrap_or((meter.rect, meter.ink)),
                                mark: slot("mark"),
                                cap: slot("meter-cap"),
                            };
                            self.meter_spots.push((at, found, meter.strip.clone()));
                        }
                        continue;
                    }
                    self.heads_fell_back += 1;
                }
                let (bar, mark, cap) = (Rc::<NotedSlot>::default(), Rc::<NotedSlot>::default(), Rc::<NotedSlot>::default());
                let noting: Rc<crate::model::Paints> = {
                    let (bar, mark, cap) = (bar.clone(), mark.clone(), cap.clone());
                    Rc::new(move |_: &mut dyn theme::pages::Canvas, slot: &theme::pages::SlotAt<'_>| {
                        let noted = match slot.name {
                            "meter" => &bar,
                            "mark" => &mark,
                            "meter-cap" => &cap,
                            _ => return,
                        };
                        noted.set(Some((slot.rect, slot.ink)));
                    })
                };
                let (recorded, fit) = self.fitted(
                    lanes,
                    (head.key, head.key),
                    head.page,
                    size,
                    &head.values_at(size.1),
                    Some(&*noting),
                    (started, true),
                    &mut painted,
                );
                let at_height = (head.key, (size.1 * 4.0).round() as u32);
                if let Some(bar) = bar.get() {
                    self.meters.insert(
                        at_height,
                        MeterAt {
                            bar,
                            mark: mark.get(),
                            cap: cap.get(),
                        },
                    );
                }
                let at = window * Affine::translate((0.0, y0 + top));
                scene.append_shared(&recorded, at * fit);
                painted.placed += 1;
                if let Some(meter) = &head.meter {
                    let found = self.meters.get(&at_height).copied().unwrap_or(MeterAt {
                        bar: (meter.rect, meter.ink),
                        mark: None,
                        cap: None,
                    });
                    self.meter_spots.push((at, found, meter.strip.clone()));
                }
            }
            if let Some(instanced) = &self.instanced {
                instanced.borrow_mut().end_panel();
            }
            let bottom = y0 + plan.height();
            if let Some(foot) = &lanes.foot
                && bottom < camera.height
            {
                let (recorded, fit) = self.fitted(
                    lanes,
                    (foot.key, foot.key),
                    foot.page,
                    (lanes.panel, (camera.height - bottom).ceil()),
                    &foot.values,
                    None,
                    (started, false),
                    &mut painted,
                );
                scene.append_shared(&recorded, window * Affine::translate((0.0, bottom)) * fit);
                painted.placed += 1;
            }
            scene.pop_layer();
        }

        painted.sections[3] += mark.elapsed().as_secs_f32() * 1e3;
        mark = Instant::now();
        // The ruler over the top: its ground, then its ticks as dense as
        // the zoom leaves room for (old Studio's).
        if with_lanes && lanes.ruler > 0.0 {
            let strip = Rect::new(0.0, 0.0, camera.width, lanes.ruler);
            scene.push_clip_layer(peniko::Fill::NonZero, device, &strip);
            let ground = self.recorded(
                lanes,
                0,
                "ruler",
                (camera.width, lanes.ruler),
                &theme::pages::Values::new(),
                None,
                &mut painted,
            );
            scene.append_shared(&ground, device);
            let marks = &lanes.ruler_marks;
            // Past the project's end, hatched (Logic's), in tiles that
            // scroll with the time.
            if let Some(end) = marks.end {
                let hatch = self.recorded(
                    lanes,
                    0,
                    RULER_END_PAGE,
                    (crate::ruler::HATCH_W, lanes.ruler),
                    &theme::pages::Values::new(),
                    None,
                    &mut painted,
                );
                for left in crate::ruler::hatch_tiles(camera.x_of(end).round(), camera.width) {
                    scene.append_shared(&hatch, device * Affine::translate((left, 0.0)));
                    painted.placed += 1;
                }
            }
            // The loop range behind the numbers: lit while it loops.
            if let Some(cycle) = marks.cycle
                && let Some((left, width)) =
                    crate::ruler::on_screen(camera.x_of(cycle.start).round(), camera.x_of(cycle.end).round(), camera.width)
            {
                let values = theme::pages::Values::new().flag("cycle.on", cycle.on);
                let band = self.recorded(
                    lanes,
                    u64::from(cycle.on),
                    RULER_CYCLE_PAGE,
                    (width, lanes.ruler),
                    &values,
                    None,
                    &mut painted,
                );
                scene.append_shared(&band, device * Affine::translate((left, 0.0)));
                painted.placed += 1;
            }
            let lit = marks.cycle.filter(|cycle| cycle.on);
            // The bar-number row: each bar's line and number, nothing finer
            // (the beats are notches at the ruler's foot, below). A number
            // gives way to a meter's numerator (`ruler::clear_ticks`).
            let signs = crate::ruler::sign_labels(&marks.signs, |at| camera.x_of(at).floor(), camera.width);
            let taken: Vec<(f64, f64)> = signs
                .iter()
                .map(|sign| (sign.left.round(), sign.left.round() + sign.width))
                .collect();
            let row_h = lanes.ruler / lanes.rulers.rows().count() as f64;
            for (index, mode) in lanes.rulers.rows().enumerate() {
                let span = (left_s - 112. / camera.zoom, right_s);
                let musical = mode == timeline::RulerMode::Bars;
                let ticks = if musical {
                    crate::ruler::labels(&lanes.bars, &lanes.bar_beats, span, camera.zoom)
                } else {
                    crate::ruler::absolute_ticks(mode, lanes.rulers.rate, lanes.sample_rate, span, camera.zoom)
                };
                for (x, tick) in crate::ruler::clear_ticks(ticks, |at| camera.x_of(at).floor(), if musical { &taken } else { &[] }) {
                    let label = tick.label.clone().unwrap_or_default();
                    // A number on the lit loop range: dark ink, to read on it.
                    let on_cycle = lit.is_some_and(|cycle| tick.at >= cycle.start - 1e-9 && tick.at < cycle.end - 1e-9);
                    let key = key_of(&(tick.level, &label, on_cycle, musical));
                    let values = theme::pages::Values::new()
                        .num("tick.level", f64::from(tick.level))
                        .text("tick.label", &label)
                        .flag("tick.labelled", tick.label.is_some())
                        .flag("tick.on_cycle", on_cycle);
                    let recorded = self.recorded(
                        lanes,
                        key,
                        "ruler.tick",
                        (if musical { TICK_W } else { 112. }, row_h),
                        &values,
                        None,
                        &mut painted,
                    );
                    scene.append_shared(&recorded, device * Affine::translate((x, index as f64 * row_h)));
                    painted.placed += 1;
                }
            }
            scene.pop_layer();
        }

        // The bands: each one's ground, then what's on it.
        if with_lanes && !lanes.bands.is_empty() {
            let first = lanes.bands.iter().map(|band| band.top).fold(lanes.ruler, f64::min);
            let strip = Rect::new(0.0, first, camera.width, lanes.top);
            scene.push_clip_layer(peniko::Fill::NonZero, device, &strip);
            for band in &lanes.bands {
                let ground = self.recorded(
                    lanes,
                    band.key,
                    "band",
                    (camera.width, band.height),
                    &band.values,
                    None,
                    &mut painted,
                );
                scene.append_shared(&ground, device * Affine::translate((0.0, band.top)));
            }
            // A faint repeat that would meet another mark isn't drawn.
            let drawn = if lanes.marks.iter().any(|mark| mark.yields) {
                super::model::marks_drawn(&lanes.marks, camera.zoom)
            } else {
                Vec::new()
            };
            for (n, mark) in lanes.marks.iter().enumerate() {
                if drawn.get(n) == Some(&false) {
                    continue;
                }
                self.place_mark(lanes, (n, mark, mark.page), camera, (device, &mut *scene), &mut painted);
            }
            // Keep the flag at its time. Its label shares the section's
            // clip and follows the section name when there's room.
            for (n, mark) in lanes.marks.iter().enumerate().filter(|(_, mark)| mark.values.flag_of(HANGS)) {
                let Some(band) = lanes.bands.get(mark.band) else { continue };
                let Some(section) = lanes
                    .marks
                    .iter()
                    .find(|other| other.band == mark.band && other.end.is_some() && (other.start - mark.start).abs() < 0.001)
                else {
                    continue;
                };
                let origin = camera.x_of(mark.start);
                if origin < 0. || origin >= camera.width {
                    continue;
                }
                let left = (origin + section.values.num_of("tag.width").unwrap_or(0.)).round();
                let right = camera
                    .x_of(section.end.unwrap_or(section.start))
                    .min(camera.width)
                    .min(origin + super::model::marker_room(&lanes.marks, n, camera.zoom));
                let width = mark.values.num_of("tag.width").unwrap_or(mark.width).min(right - left - 2.).floor();
                if width < 20. || band.height < TAG_H {
                    continue;
                }
                let top = band.top + (band.height - TAG_H) / 2.;
                let recorded = self.recorded(lanes, mark.key, TAG_PAGE, (width, TAG_H), &mark.values, None, &mut painted);
                scene.append_shared(&recorded, device * Affine::translate((left, top)));
                painted.placed += 1;
            }
            scene.pop_layer();
        }

        // Over the ruler and its bands as one: each meter change stacked
        // across the bar-number row and the first band (its numerator just
        // before the barline, its denominator under it), and the notches
        // along the foot, over the bands' fills (Logic's).
        if with_lanes && lanes.ruler > 0.0 {
            scene.push_clip_layer(
                peniko::Fill::NonZero,
                device,
                &Rect::new(0.0, 0.0, camera.width, lanes.top.max(lanes.ruler)),
            );
            let lit = lanes.ruler_marks.cycle.filter(|cycle| cycle.on);
            if let Some(index) = lanes.rulers.rows().position(|mode| mode == timeline::RulerMode::Bars) {
                let row_h = lanes.ruler / lanes.rulers.rows().count() as f64;
                for sign in crate::ruler::sign_labels(&lanes.ruler_marks.signs, |at| camera.x_of(at).floor(), camera.width) {
                    let on_cycle = lit.is_some_and(|cycle| sign.at > cycle.start && sign.at <= cycle.end);
                    let (numerator, denominator) = sign.lines;
                    let values = theme::pages::Values::new()
                        .text("meter.numerator", numerator)
                        .text("meter.denominator", denominator)
                        .flag("tick.on_cycle", on_cycle);
                    let recorded = self.recorded(
                        lanes,
                        key_of(&(numerator, denominator, on_cycle)),
                        RULER_METER_PAGE,
                        (sign.width, if row_h == lanes.ruler { row_h * 2. } else { row_h }),
                        &values,
                        None,
                        &mut painted,
                    );
                    scene.append_shared(&recorded, device * Affine::translate((sign.left.round(), index as f64 * row_h)));
                    painted.placed += 1;
                }
            }
            if lanes.rulers.main == timeline::RulerMode::Bars {
                let foot = lanes.top.max(lanes.ruler);
                for tick in crate::ruler::ticks(&lanes.bars, &lanes.bar_beats, (left_s - 1.0, right_s), camera.zoom) {
                    let values = theme::pages::Values::new().num("tick.level", f64::from(tick.level));
                    let recorded = self.recorded(
                        lanes,
                        u64::from(tick.level),
                        RULER_NOTCH_PAGE,
                        (1.0, NOTCH_H),
                        &values,
                        None,
                        &mut painted,
                    );
                    scene.append_shared(
                        &recorded,
                        device * Affine::translate((camera.x_of(tick.at).floor(), foot - NOTCH_H)),
                    );
                    painted.placed += 1;
                }
            }
            // The comments on the mix, over all of it.
            let (half, up) = crate::ruler::PIN;
            let middle = lanes.ruler - up;
            for pin in &lanes.ruler_marks.pins {
                let (from, to) = (camera.x_of(pin.at), camera.x_of(pin.until.unwrap_or(pin.at)));
                if to < -half || from > camera.width + half {
                    continue;
                }
                let line = Rect::new(from.max(0.0), middle - 1.0, to.min(camera.width), middle + 1.0);
                scene.fill(peniko::Fill::NonZero, device, pin.ink.multiply_alpha(0.6), None, &line);
                let disc = |half| kurbo::Circle::new((from, middle), half);
                scene.fill(peniko::Fill::NonZero, device, peniko::Color::BLACK, None, &disc(half + 1.0));
                scene.fill(peniko::Fill::NonZero, device, pin.ink, None, &disc(half));
                painted.placed += 1;
            }
            scene.pop_layer();
        }

        painted.sections[4] += mark.elapsed().as_secs_f32() * 1e3;
        // The panel's column over the ruler and bands: the corner, and each
        // band's name.
        if with_panel && lanes.panel > 0.0 {
            scene.push_clip_layer(peniko::Fill::NonZero, window, &Rect::new(0.0, 0.0, lanes.panel, lanes.top));
            if lanes.ruler > 0.0 {
                let corner = self.recorded(
                    lanes,
                    0,
                    "ruler.corner",
                    (lanes.panel, lanes.ruler),
                    &theme::pages::Values::new(),
                    None,
                    &mut painted,
                );
                scene.append_shared(&corner, window);
            }
            for band in &lanes.bands {
                let head = self.recorded(
                    lanes,
                    band.key,
                    "band.head",
                    (lanes.panel, band.height),
                    &band.values,
                    None,
                    &mut painted,
                );
                scene.append_shared(&head, window * Affine::translate((0.0, band.top)));
            }
            scene.pop_layer();
        }
        painted.columns = self.waves.borrow_mut().take_read();
        if let Some(instanced) = &self.instanced {
            painted.pending += instanced.borrow().pending;
        }
        painted
    }

    /// Mark `n` drawn on its band by `page`: a region as far as it's on
    /// screen (named where it shows); a marker or a chip its own width, cut
    /// at the right.
    fn place_mark(
        &mut self,
        lanes: &Lanes,
        (n, mark, page): (usize, &crate::model::BandMark, &'static str),
        camera: &Camera,
        (device, scene): (Affine, &mut anyrender::Scene),
        painted: &mut Painted,
    ) {
        let Some(band) = lanes.bands.get(mark.band) else { return };
        let x0 = camera.x_of(mark.start) + mark.nudge;
        let (left, width) = match mark.end {
            Some(end) => {
                let left = x0.max(0.0);
                (left, camera.x_of(end).min(camera.width) - left)
            }
            None => (x0, super::model::marker_room(&lanes.marks, n, camera.zoom).min(camera.width - x0)),
        };
        if width < 1.0 || left > camera.width {
            return;
        }
        // Its name stays a margin from the view's edge in the narrow style.
        let from = left.min(NAME_FROM).round();
        let named = lanes
            .narrow
            .then(|| (key_of(&(mark.key, from as u32)), mark.values.clone().num("marker.from", from)));
        let (key, values) = named.as_ref().map_or((mark.key, &mark.values), |(key, values)| (*key, values));
        let size = (width.round(), (band.height - 4.0).max(1.0));
        let recorded = self.recorded(lanes, key, page, size, values, None, painted);
        scene.append_shared(&recorded, device * Affine::translate((left.round(), band.top + 2.0)));
        painted.placed += 1;
    }

    /// Track names stay at the left while the song scrolls under them.
    fn paint_names(
        &mut self,
        lanes: &Lanes,
        camera: &Camera,
        (plan, y0): (&crate::model::Plan<'_>, f64),
        (device, scene): (Affine, &mut anyrender::Scene),
        painted: &mut Painted,
    ) {
        let rows = plan.between(camera.top, camera.top + (camera.height - lanes.top).max(0.0));
        for index in rows {
            let (top, height) = plan.span(index);
            let (row, y) = (&lanes.rows[index], (y0 + top).round());
            let Some(head) = row.head.as_ref().filter(|_| height >= NAME_MIN) else {
                continue;
            };
            let size = (camera.width.min(NAME_W), height.min(NAME_H));
            let name = self.recorded(lanes, head.key, crate::model::NAME_PAGE, size, &head.values, None, painted);
            scene.append_shared(&name, device * Affine::translate((0.0, y)));
            painted.placed += 1;
        }
    }

    /// The play cursor's knob above the lanes.
    fn paint_now(
        &mut self,
        lanes: &Lanes,
        camera: &Camera,
        at: f64,
        (device, scene): (Affine, &mut anyrender::Scene),
        painted: &mut Painted,
    ) {
        scene.push_clip_layer(peniko::Fill::NonZero, device, &Rect::new(0.0, 0.0, camera.width, lanes.top));
        let size = (KNOB_W, lanes.top);
        let knob = self.recorded(lanes, 0, crate::model::KNOB_PAGE, size, &theme::pages::Values::new(), None, painted);
        scene.append_shared(&knob, device * Affine::translate((camera.x_of(at) - KNOB_W / 2.0, 0.0)));
        scene.pop_layer();
    }

    /// The hits on the rows in view, as old Studio drew them: a line down the
    /// row in the drum's ink at 0.7 (heavier, and nearer white, placed by
    /// hand; half the row's height, a ghost), a 7 by 5 flag at its top
    /// (outlined while it's not been looked at), a 5 px handle at its foot
    /// on a row taller than 30; a hit closer than 6 px to the one before is
    /// dimmed and has no flag (where they crowd, the zoom shows them as a
    /// shade). One with a strength to show has a tick across its line, as
    /// high as it's strong. Instanced with the items when they are, else into `scene`.
    fn paint_hits(
        &mut self,
        lanes: &Lanes,
        (plan, rows): (&crate::model::Plan<'_>, std::ops::Range<usize>),
        camera: &Camera,
        (device, y0): (Affine, f64),
        scene: &mut anyrender::Scene,
    ) {
        const CLEAR: f64 = 6.0;
        let (left_s, right_s) = camera.seconds();
        let clip = device.transform_rect_bbox(Rect::new(0.0, lanes.top, camera.width, camera.height));
        let instanced = self.instanced.clone();
        for index in rows {
            let (top, height) = plan.span(index);
            let first = lanes
                .hits
                .partition_point(|hit| hit.row < index || (hit.row == index && hit.at < left_s));

            for (offset, hit) in lanes.hits[first..]
                .iter()
                .take_while(|hit| hit.row == index && hit.at <= right_s)
                .enumerate()
            {
                let x = camera.x_of(hit.at);
                let i = first + offset;
                let (dy, height) = hit.band.unwrap_or((0., height));
                let top = top + dy;
                let close = |other: &crate::Hit| other.band == hit.band && other.row == index && (camera.x_of(other.at) - x).abs() < CLEAR;
                let crowded = (i > 0 && close(&lanes.hits[i - 1])) || lanes.hits.get(i + 1).is_some_and(close);
                let (row_top, row_bottom) = (y0 + top, y0 + top + height - 1.0);
                let bottom = if hit.ghost {
                    row_top + (row_bottom - row_top) / 2.0
                } else {
                    row_bottom
                };
                let amber = peniko::Color::from_rgb8(0xfb, 0xbf, 0x24);
                let ink = if hit.unsure {
                    amber
                } else if hit.hand {
                    mix(hit.ink, peniko::Color::WHITE, 0.55)
                } else if hit.quantized {
                    mix(hit.ink, peniko::Color::WHITE, 0.30)
                } else {
                    hit.ink
                };
                let flag_ink = if hit.unsure || hit.hand {
                    amber
                } else if hit.quantized {
                    peniko::Color::WHITE
                } else {
                    ink
                };
                let ink = hit.selected.unwrap_or(ink);
                let flag_ink = hit.selected.unwrap_or(flag_ink);
                let alpha = if hit.quiet {
                    0.28
                } else if crowded {
                    0.45
                } else {
                    0.7
                };
                let line = ink.multiply_alpha(alpha);
                let width = if hit.hand || hit.selected.is_some() { 1.75 } else { 1.0 };
                let flag = dy == 0. && !crowded && height > 10.0;
                let flag_at = [
                    kurbo::Point::new(x, row_top),
                    kurbo::Point::new(x + 7.0, row_top + 2.5),
                    kurbo::Point::new(x, row_top + 5.0),
                ];
                let foot = (dy == 0. && !crowded && !hit.ghost && height > 30.0)
                    .then(|| Rect::new(x - 2.5, row_bottom - 5.0, x + 2.5, row_bottom));
                // Its strength: a tick across the line, as high as it's strong.
                let tick = hit.strength.filter(|_| dy == 0. && !crowded && height > 16.0).map(|strength| {
                    let y = row_bottom - (row_bottom - row_top - 2.0) * strength.clamp(0.0, 1.0);
                    Rect::new(x - 4.0, y - 1.0, x + 4.0, y + 1.0)
                });
                match &instanced {
                    Some(instanced) => {
                        let mut instanced = instanced.borrow_mut();
                        let to_device = |p: kurbo::Point| device * p;
                        instanced.fill_rect(
                            device.transform_rect_bbox(Rect::new(x - width / 2.0, row_top, x + width / 2.0, bottom)),
                            line.components,
                            clip,
                        );
                        if flag {
                            let p = flag_at.map(to_device);
                            if hit.auto {
                                for (a, b) in [(p[0], p[1]), (p[1], p[2])] {
                                    instanced.segment((a, b), device.as_coeffs()[0], flag_ink.components, clip);
                                }
                            } else {
                                instanced.triangle(p, flag_ink.components, clip);
                            }
                        }
                        if let Some(foot) = foot {
                            instanced.fill_rect(device.transform_rect_bbox(foot), ink.multiply_alpha(0.7).components, clip);
                        }
                        if let Some(tick) = tick {
                            instanced.fill_rect(device.transform_rect_bbox(tick), flag_ink.components, clip);
                        }
                    }
                    None => {
                        use anyrender::PaintScene as _;
                        scene.fill(
                            peniko::Fill::NonZero,
                            device,
                            line,
                            None,
                            &Rect::new(x - width / 2.0, row_top, x + width / 2.0, bottom),
                        );
                        if flag {
                            let mut path = kurbo::BezPath::new();
                            path.move_to(flag_at[0]);
                            path.line_to(flag_at[1]);
                            path.line_to(flag_at[2]);
                            if hit.auto {
                                scene.stroke(&kurbo::Stroke::new(1.0), device, flag_ink, None, &path);
                            } else {
                                path.close_path();
                                scene.fill(peniko::Fill::NonZero, device, flag_ink, None, &path);
                            }
                        }
                        if let Some(foot) = foot {
                            scene.fill(peniko::Fill::NonZero, device, ink.multiply_alpha(0.7), None, &foot);
                        }
                        if let Some(tick) = tick {
                            scene.fill(peniko::Fill::NonZero, device, flag_ink, None, &tick);
                        }
                    }
                }
            }
        }
    }

    /// What moves over the lanes, as the last lanes frame laid them out: the
    /// pages for the people here (selections, razor areas, cursors,
    /// gestures, pointers), the play cursor (`play`, [`crate::Play::at`])
    /// and the heads' meters at their levels. Its own layer over the lanes,
    /// painted every frame while any of it moves; the lanes stay as they were.
    pub fn paint_moving(
        &mut self,
        lanes: &Lanes,
        camera: &Camera,
        play: Option<(f64, f64)>,
        scale: f64,
        scene: &mut anyrender::Scene,
    ) -> Painted {
        let mut painted = Painted::default();
        let window = Affine::scale(scale);
        let device = window * Affine::translate((lanes.panel, 0.0));
        let lanes_h = (camera.height - lanes.top).max(0.0);
        let _ = lanes_h;
        let y0 = lanes.top - camera.top;
        let plan = crate::model::Plan::of(lanes, camera.rows);
        scene.push_clip_layer(
            peniko::Fill::NonZero,
            device,
            &Rect::new(0.0, lanes.top, camera.width, camera.height),
        );
        if lanes.narrow {
            self.paint_names(lanes, camera, (&plan, y0), (device, &mut *scene), &mut painted);
        }
        // The pages over the lanes for the people here (their selections,
        // razor areas, cursors, gestures, pointers), by layer; a span longer
        // than the view is cut a margin outside it.
        if let Some(overlay) = self.overlay.clone() {
            let now = web_time::Instant::now();
            let pages = overlay.pages();
            let mut pages = pages.iter().peekable();
            while let Some(over) = pages.next() {
                // Someone's pointer on its way from where it was drawn.
                let (start, over_top) = overlay.placed(over, now);
                let (x0, x1) = if over.full_width {
                    (0.0, camera.width)
                } else {
                    let x0 = camera.x_of(start);
                    let across =
                        |over: &crate::Over, x0: f64| over.end.map_or(x0 + over.width, |end| camera.x_of(end).max(x0 + over.width));
                    let mut x1 = across(over, x0);
                    // Too narrow to tell apart (a kit's slices, the whole
                    // song in view): ones that touch are one box.
                    if x1 - x0 < NARROW {
                        while let Some(next) = pages.next_if(|next| {
                            let from = camera.x_of(next.start);
                            next.like(over) && from >= x0 && from - x1 <= 1.0 && across(next, from) - from < NARROW
                        }) {
                            x1 = across(next, camera.x_of(next.start)).max(x1);
                        }
                    }
                    (x0, x1)
                };
                let (left, right) = (x0.max(-MARGIN), x1.min(camera.width + MARGIN));
                if right <= left || left > camera.width {
                    continue;
                }
                let (top, bottom) = (y0 + plan.y(over_top), y0 + plan.y(over_top + over.height));
                if top > camera.height || bottom < lanes.top {
                    continue;
                }
                let size = ((right - left).round().max(1.0), (bottom - top).max(1.0));
                let recorded = self.recorded(lanes, over.key, over.page, size, &over.values, None, &mut painted);
                scene.append_shared(&recorded, device * Affine::translate((left.round(), top)));
                painted.placed += 1;
            }
        }

        if let Some(overlay) = &self.overlay {
            for ride in overlay.rides().iter() {
                let (top, bottom) = (y0 + plan.y(ride.top), y0 + plan.y(ride.top + ride.height));
                if top < camera.height && bottom > lanes.top {
                    paint_ride(scene, device, ride, (top, bottom), play.map(|(at, _)| camera.x_of(at)), camera);
                }
            }
        }

        // Lighting items' effects moving (#1144's rule).
        let clock = self.clock_seconds();
        let moving = moving_items(lanes, camera, play, clock, (&plan, y0));
        self.animating = moving.iter().map(|(detail, ..)| detail.moving_fps()).fold(0.0, f64::max);
        for (detail, rect, seconds) in moving {
            let _ = detail.moving(
                &mut fts_audio_ui::painting::Painting(frame::theme::runtime::AnyRender(&mut *scene)),
                device,
                rect,
                seconds,
            );
            painted.placed += 1;
        }

        // The notes playing, lit (only while it plays: its trail is its motion).
        if let Some((at, trail)) = play
            && trail > 0.0
        {
            for (rect, values, key) in playing_boxes(lanes, camera, at, (&plan, y0)) {
                let size = (rect.width().round().max(1.0), rect.height().round().max(1.0));
                let recorded = self.recorded(
                    lanes,
                    key ^ 0x9e37_79b9,
                    crate::model::PLAYING_PAGE,
                    size,
                    values,
                    None,
                    &mut painted,
                );
                scene.append_shared(&recorded, device * Affine::translate((rect.x0.round(), rect.y0.round())));
            }
        }
        if let Some(edits) = &self.edits {
            let (edit, selection) = edits.get();
            crate::cursor::paint_edit(
                scene,
                device,
                edit,
                selection,
                (lanes.colours.edit, lanes.colours.selection),
                |at: f64| camera.x_of(at),
                lanes.top,
                camera.height,
                0.0,
            );
        }
        if let Some((at, trail)) = play {
            crate::cursor::paint_play(
                scene,
                device,
                crate::cursor::Look::of(lanes.colours.play),
                trail,
                camera.x_of(at),
                lanes.top,
                camera.height,
                0.0,
            );
        }
        scene.pop_layer();
        if let Some((at, _)) = play.filter(|_| lanes.narrow) {
            self.paint_now(lanes, camera, at, (device, &mut *scene), &mut painted);
        }
        if lanes.panel > 0.0
            && let Some(levels) = &self.levels
        {
            scene.push_clip_layer(
                peniko::Fill::NonZero,
                window,
                &Rect::new(0.0, lanes.top, lanes.panel, camera.height),
            );
            for (at, meter, strip) in &self.meter_spots {
                if let Some(level) = levels.get(strip) {
                    paint_meter(scene, *at, *meter, level);
                }
            }
            scene.pop_layer();
        }
        painted
    }

    /// One span on a row drawn at `row` (its top and height) and `share`
    /// times as tall as laid out (an item, or a span under the items): culled by
    /// time, cut to the view when it's much longer, recorded at its pixel
    /// size. `whole`: at the row's whole height, its band set aside (its
    /// row's take lanes too thin to read).
    #[allow(clippy::too_many_arguments)]
    fn place(
        &mut self,
        lanes: &Lanes,
        item: &crate::model::Shown,
        (((row_top, row_height), share), whole): (((f64, f64), f64), bool),
        camera: &Camera,
        (device, y0): (Affine, f64),
        scene: &mut anyrender::Scene,
        painted: &mut Painted,
    ) {
        let (left_s, right_s) = camera.seconds();
        let end = item.start + item.length;
        if end < left_s || item.start > right_s {
            return;
        }
        let (x0, x1) = (camera.x_of(item.start), camera.x_of(end).max(camera.x_of(item.start) + 2.0));
        let unlabelled;
        let item = if lanes.narrow
            && row_height >= NAME_MIN
            && x0 < NAME_W
            && x1 > 0.0
            && let Some(head) = lanes.rows.get(item.row).and_then(|row| row.head.as_ref())
            && let Some(name) = head.values.text_of("row.name")
            && over_name(&lanes.pages, name, x0, item.band.map_or(0., |(top, _)| top * share))
        {
            unlabelled = crate::model::Shown {
                values: item.values.clone().flag("item.labelled", false).text("item.name", ""),
                key: !item.key,
                look: item.look.map(|key| !key),
                name: "".into(),
                ..item.clone()
            };
            &unlabelled
        } else {
            item
        };
        // Much longer than the view: recorded from a step before the view
        // to a step past it, the step moving in whole steps, so a scroll
        // records it again once a step.
        let (from, to) = if x1 - x0 > camera.width + 2.0 * STEP {
            let skipped = ((-x0 - MARGIN) / STEP).floor().max(0.0) * STEP;
            (x0 + skipped, (x0 + skipped + camera.width + 2.0 * STEP + MARGIN).min(x1))
        } else {
            (x0, x1)
        };
        let width = (to - from).round().max(1.0);
        let (top, height) = item
            .band
            .filter(|_| !whole)
            .map_or((1.0, row_height - 3.0), |(top, height)| (top * share, height * share));
        let height = height.max(1.0);
        let key = if (from, to) == (x0, x1) {
            item.key
        } else {
            item.key ^ (((from - x0).round() as u64) << 32) ^ ((x1 - to).round() as u64)
        };
        // What its waveform is drawn from: recorded again when its peaks arrive.
        let key = item.wave.as_ref().map_or(key, |wave| {
            let drawn_from = wave.key();
            self.known.entry(drawn_from).or_insert_with(|| {
                let mut known = Vec::new();
                wave.known_by_address(&mut |peaks| known.push(peaks));
                known
            });
            key ^ drawn_from.rotate_left(17)
        });
        // What its detail draws now: recorded again once it's ready.
        let key = item.detail.as_ref().map_or(key, |detail| key ^ detail.key().rotate_left(29));
        let at = device * Affine::translate((from.round(), y0 + row_top + top));
        // A whole item whose slots the canvas fills (its waveform): drawn
        // from its page fitted to its size. Narrower than a few pixels it's
        // recorded at its size (few sizes, laid out once for every item).
        // Instanced, every item is drawn from a fitted page, a piece cut to
        // the view or one with a fill of its own too: no size is recorded.
        let whole = (from, to) == (x0, x1) && item.fill.is_none() && item.detail.is_none();
        let fits = (whole && width >= FIT_MIN_PX) || self.instanced.is_some();
        let fitted = if fits {
            self.fitted_item(lanes, item, (width, height), camera.zoom, painted)
        } else {
            Fitting::No
        };
        if fitted == Fitting::Later {
            // Placed again next frame, when it's fitted.
            self.fell_back += 1;
            // No time left this frame to fit it: drawn on a later frame (the
            // window never waits on a whole screen of fits at once), a plain
            // block standing in: a flick never shows a hole where an item is.
            painted.pending += 1;
            painted.stood_in += 1;
            let (block, colour) = (Rect::new(0.0, 0.0, width, height), stand_in_colour(item, lanes.ink));
            if let Some(instanced) = &self.instanced {
                let clip = device.transform_rect_bbox(Rect::new(0.0, lanes.top, camera.width, camera.height));
                instanced
                    .borrow_mut()
                    .fill_rect(at.transform_rect_bbox(block), colour.components, clip);
            } else {
                scene.fill(peniko::Fill::NonZero, at, colour, None, &block);
            }
            return;
        }
        if let Fitting::Yes(fitted) = &fitted
            && let Some(instanced) = &self.instanced
            && instanced.borrow_mut().draws(fitted)
        {
            let font = lanes
                .pages
                .theme_of(item.page)
                .map(|theme| theme.font().clone())
                .unwrap_or_default();
            let clip = device.transform_rect_bbox(Rect::new(0.0, lanes.top, camera.width, camera.height));
            let rename = (item.look.is_some() && !item.name.is_empty()).then(|| (STAND_IN, item.name.clone()));
            let cut = (from - x0) / camera.zoom.max(f64::EPSILON);
            let placed = crate::instanced::Placed {
                page: fitted.clone(),
                at,
                inputs: inputs_of(item, (width, height), camera.zoom),
                wave: item.wave.clone(),
                bars: false,
                rename,
                font,
                zoom: camera.zoom,
                clip,
                fill: item.fill.clone(),
                cut,
                detail: item.detail.clone().map(|detail| (detail, item.length)),
            };
            instanced.borrow_mut().place(&placed);
            painted.placed += 1;
            painted.instanced.0 += 1;
            return;
        }
        if self.instanced.is_some() {
            self.fell_back += 1;
            if std::env::var_os("ARRANGEMENT_DEBUG_FALLBACK").is_some() {
                let why = if (from, to) != (x0, x1) {
                    "cut to the view"
                } else if item.fill.is_some() {
                    "own fill"
                } else if fitted == Fitting::No {
                    "unfitted"
                } else {
                    "not drawable"
                };
                eprintln!("fallback {} {why}", item.page);
            }
        }
        if let Fitting::Yes(fitted) = fitted.clone()
            && whole
        {
            let font = lanes
                .pages
                .theme_of(item.page)
                .map(|theme| theme.font().clone())
                .unwrap_or_default();
            let mut canvas = fts_audio_ui::painting::Painting(frame::theme::runtime::AnyRender(&mut *scene));
            let inputs = inputs_of(item, (width, height), camera.zoom);
            let waves = &self.waves;
            // Drawn with its own name where the page is shared by items alike.
            let rename = (item.look.is_some() && !item.name.is_empty()).then(|| (STAND_IN, &*item.name));
            // Its waveform in its slot, in its place among the page's drawing.
            fitted
                .page
                .replay_inputs(&mut canvas, at, &inputs, &font, rename, &mut |canvas, n| {
                    let (Some(wave), Some((name, rect, ink))) = (&item.wave, fitted.slots.get(n)) else {
                        return;
                    };
                    if name != "peaks" {
                        return;
                    }
                    let rect = kurbo::Rect::new(
                        value_at(&rect[0], &inputs),
                        value_at(&rect[1], &inputs),
                        value_at(&rect[2], &inputs),
                        value_at(&rect[3], &inputs),
                    );
                    let slot = theme::pages::SlotAt { name, rect, at, ink: *ink };
                    waves.borrow_mut().draw(&**wave, canvas, &slot, (0.0, camera.zoom));
                });
            painted.placed += 1;
            return;
        }
        let exact = (key, item.page, width as u32, (height * 4.0).round() as u32);
        // Always at its size, never a recording stretched: a stretched
        // recording stretches the item's name with it (the owner saw it).
        let recorded = if let Some(recorded) = self.kept.get(&exact) {
            recorded.clone()
        } else {
            let values = item
                .values
                .clone()
                .num("item.fade_in", item.fades.0 * camera.zoom)
                .num("item.fade_out", item.fades.1 * camera.zoom);
            // Its waveform from what's kept of it, the part this recording
            // shows (from where it's cut) at this zoom; its other slots its own.
            // Its detail in its slot, the item's whole span at this zoom
            // (from where it's cut); a stand-in drawn until it's ready.
            let stand_in = Rc::new(std::cell::Cell::new(false));
            let fill: Option<Rc<crate::model::Paints>> = match &item.detail {
                Some(detail) => {
                    let (detail, own, length, waiting) = (detail.clone(), item.fill.clone(), item.length, stand_in.clone());
                    let (cut, zoom) = ((from - x0) / camera.zoom.max(f64::EPSILON), camera.zoom);
                    Some(Rc::new(
                        move |canvas: &mut dyn theme::pages::Canvas, slot: &theme::pages::SlotAt<'_>| {
                            if slot.name == detail.slot() {
                                let x0 = slot.rect.x0 - cut * zoom;
                                let whole = Rect::new(x0, slot.rect.y0, x0 + length * zoom - 2.0 * slot.rect.x0.max(0.0), slot.rect.y1);
                                if !detail.paint(canvas, slot, whole, zoom) {
                                    waiting.set(true);
                                }
                            } else if let Some(own) = &own {
                                own(canvas, slot);
                            }
                        },
                    ))
                }
                None => match &item.wave {
                    Some(wave) => {
                        let (wave, waves, own) = (wave.clone(), self.waves.clone(), item.fill.clone());
                        let (cut, zoom) = ((from - x0) / camera.zoom.max(f64::EPSILON), camera.zoom);
                        Some(Rc::new(
                            move |canvas: &mut dyn theme::pages::Canvas, slot: &theme::pages::SlotAt<'_>| {
                                if slot.name == "peaks" {
                                    waves.borrow_mut().draw(&*wave, canvas, slot, (cut, zoom));
                                } else if let Some(own) = &own {
                                    own(canvas, slot);
                                }
                            },
                        ))
                    }
                    None => item.fill.clone().map(|fill| {
                        Rc::new(move |canvas: &mut dyn theme::pages::Canvas, slot: &theme::pages::SlotAt<'_>| fill(canvas, slot))
                            as Rc<crate::model::Paints>
                    }),
                },
            };
            let recorded = self.recorded(lanes, key, item.page, (width, height), &values, fill.as_deref(), painted);
            if stand_in.get() {
                // Drawn again when what it's waiting for arrives (its key
                // changes), and not kept: kept, the next frame would find it
                // and want no frame after, and the arrival would go undrawn.
                self.kept
                    .remove(&(key, item.page, width.round() as u32, (height * 4.0).round() as u32));
                painted.pending += 1;
            }
            recorded
        };
        scene.append_shared(&recorded, at);
        painted.placed += 1;
    }

    /// The chunks a frame at `camera` draws from: those it has while the
    /// view is moving and their zoom is near (drawn scaled); else chunks at
    /// this zoom, begun now, those it had standing in until they're recorded.
    fn choose_chunks(&mut self, lanes: &Lanes, camera: &Camera) {
        let (items, zoom) = (Held::of(&lanes.items), camera.zoom.max(f64::EPSILON));
        if self.chunks_of.as_ref() != Some(&items) {
            self.chunks_of = Some(items);
            self.lists += 1;
            (self.chunks, self.previous) = (
                Chunks {
                    list: self.lists,
                    zoom,
                    kept: HashMap::new(),
                },
                None,
            );
            let end = lanes.runs.iter().map(|run| run.shown.start + run.shown.length).fold(0.0, f64::max);
            self.overview = (end > 0.0).then(|| Chunks {
                list: self.lists,
                zoom: camera.width.max(1.0) / end,
                kept: HashMap::new(),
            });
            return;
        }
        if self.chunks.zoom == zoom {
            return;
        }
        if self.chunks.kept.is_empty() {
            self.chunks.zoom = zoom;
            return;
        }
        if self.hurry && near(zoom / self.chunks.zoom) {
            return;
        }
        let old = std::mem::replace(
            &mut self.chunks,
            Chunks {
                list: self.lists,
                zoom,
                kept: HashMap::new(),
            },
        );
        self.previous = Some(old);
    }

    /// Row `index`'s items from chunks: those of the zoom drawn now, each
    /// recorded the first time it's seen while the frame has time
    /// ([`BUDGET`]); past it, the zoom before's chunks stand in, scaled,
    /// where they cover the row (another frame is wanted); where they
    /// don't, it's recorded now. Items too long for a chunk are drawn this
    /// frame, cut to the view.
    #[allow(clippy::too_many_arguments)]
    fn paint_row_chunks(
        &mut self,
        lanes: &Lanes,
        index: usize,
        (row, folded): (((f64, f64), f64), bool),
        camera: &Camera,
        (device, y0): (Affine, f64),
        scene: &mut anyrender::Scene,
        painted: &mut Painted,
    ) {
        let ((row_top, row_height), share) = row;
        if self.chunks.kept.len() > CHUNKS_KEPT {
            self.chunks.kept.clear();
        }
        let still = !self.hurry;
        // Usable: recorded at this height, or near it while the view moves.
        let usable = |height: f64, stand_in: bool| {
            if still && !stand_in {
                (height - row_height).abs() < 0.5
            } else {
                near(row_height / height.max(f64::EPSILON))
            }
        };
        let needed = |set: &Chunks| chunk_span(lanes, index, set.zoom, camera);
        let (first, last) = needed(&self.chunks);
        let missing: Vec<i64> = (first..=last)
            .filter(|k| {
                !self
                    .chunks
                    .kept
                    .get(&(index, folded, *k))
                    .is_some_and(|(_, height, _)| usable(*height, false))
            })
            .collect();
        let unfinished: Vec<i64> = (first..=last)
            .filter(|k| self.chunks.kept.get(&(index, folded, *k)).is_some_and(|(_, _, whole)| !whole))
            .collect();
        let out_of_time = |painter: &Painter| {
            painter
                .started
                .is_some_and(|started| started.elapsed().as_secs_f64() > CHUNK_BUDGET)
        };
        // Once the frame has no time left to record: the zoom before's
        // chunks where they cover the row, else the overview's.
        let covers = |set: &Option<Chunks>, stand_in: bool| {
            set.as_ref().is_some_and(|set| {
                let (first, last) = needed(set);
                (first..=last).all(|k| {
                    set.kept
                        .get(&(index, folded, k))
                        .is_some_and(|(_, height, _)| !stand_in || usable(*height, true))
                })
            })
        };
        let stand_in = if covers(&self.previous, true) {
            Some(Set::Previous)
        } else if covers(&self.overview, false) {
            Some(Set::Overview)
        } else {
            None
        };
        let mut from = Set::Current;
        if self.recorders.is_some() {
            // Asked of the threads, nearest the view's middle first, a chunk
            // either side of the view after; drawn from here once they're
            // all back.
            let id = (self.chunks.id(), self.chunks.zoom);
            let middle = (camera.scroll + camera.width / camera.zoom.max(f64::EPSILON) / 2.0) * self.chunks.zoom;
            let soon = |k: i64| ((k as f64 + 0.5) * CHUNK_PX - middle).abs();
            for k in missing.iter().chain(&unfinished).copied() {
                self.want(lanes, id, (index, folded, k), (row_height, share), camera, soon(k));
            }
            for k in [first - 1, last + 1] {
                if k >= 0 && !self.chunks.kept.contains_key(&(index, folded, k)) {
                    self.want(lanes, id, (index, folded, k), (row_height, share), camera, 1e7 + soon(k));
                }
            }
            if !missing.is_empty()
                && let Some(set) = stand_in
            {
                from = set;
                painted.pending += 1;
            }
        }
        let missing = if from == Set::Current && self.recorders.is_some() && !missing.is_empty() && stand_in.is_none() {
            // Nothing stands in (the first frames): recorded here.
            missing
        } else if self.recorders.is_some() {
            Vec::new()
        } else {
            missing
        };
        let unfinished = if self.recorders.is_some() { Vec::new() } else { unfinished };
        for k in missing {
            if out_of_time(self)
                && let Some(set) = stand_in
            {
                from = set;
                painted.pending += 1;
                break;
            }
            let (recorded, whole) = self.record_chunk(lanes, index, (row_height, share, folded), self.chunks.zoom, camera, k, painted);
            self.chunks.kept.insert((index, folded, k), (recorded, row_height, whole));
        }
        // Those left unfinished, finished while the frame has time.
        if from == Set::Current {
            for k in unfinished {
                if out_of_time(self) {
                    painted.pending += 1;
                    break;
                }
                let (recorded, whole) = self.record_chunk(lanes, index, (row_height, share, folded), self.chunks.zoom, camera, k, painted);
                self.chunks.kept.insert((index, folded, k), (recorded, row_height, whole));
            }
        }
        let set = match from {
            Set::Current => &self.chunks,
            Set::Previous => self.previous.as_ref().expect("chosen only when there"),
            Set::Overview => self.overview.as_ref().expect("chosen only when there"),
        };
        let (first, last) = needed(set);
        let drawn: Vec<(i64, Recorded, f64)> = (first..=last)
            .filter_map(|k| {
                set.kept
                    .get(&(index, folded, k))
                    .map(|(recorded, height, _)| (k, recorded.clone(), *height))
            })
            .collect();
        let set_zoom = set.zoom;
        // Each chunk where its zoom puts it, scaled to this zoom and this
        // row's height (whole pixels when not scaled across).
        let across = camera.zoom.max(f64::EPSILON) / set_zoom;
        let left = camera.scroll * camera.zoom.max(f64::EPSILON);
        for (k, recorded, height) in drawn {
            let x = (k as f64) * CHUNK_PX * across - left;
            let down = row_height / height.max(f64::EPSILON);
            let x = if across == 1.0 { x.round() } else { x };
            scene.append_shared(
                &recorded,
                device * Affine::translate((x, y0 + row_top)) * Affine::scale_non_uniform(across, down),
            );
            painted.placed += 1;
        }
        // Too long for a chunk at the chunks' zoom: this frame's, cut to the view.
        let (left_s, right_s) = camera.seconds();
        let runs = lanes.runs_between(index, left_s, right_s);
        painted.visited += runs.len();
        for run in runs.iter().filter(|run| {
            (!folded || run.shown.plays)
                && run.shown.length * set_zoom > LONG_PX
                && run.shown.start <= right_s
                && run.shown.start + run.shown.length >= left_s
        }) {
            self.place_run(lanes, run, ((row, folded), camera), (device, y0), scene, painted);
        }
    }

    /// The overview's chunks recorded while the frame has time left (its
    /// own chunks first, then [`OVERVIEW_BUDGET`] more): the rows in view
    /// first, then the rest. Until it's whole, another frame is wanted.
    fn grow_overview(
        &mut self,
        lanes: &Lanes,
        (plan, shown): (&crate::model::Plan<'_>, std::ops::Range<usize>),
        camera: &Camera,
        painted: &mut Painted,
    ) {
        let Some(zoom) = self.overview.as_ref().map(|overview| overview.zoom) else {
            return;
        };
        let end = lanes.runs.iter().map(|run| run.shown.start + run.shown.length).fold(0.0, f64::max);
        let last = (end * zoom / CHUNK_PX).floor() as i64;
        let deadline = CHUNK_BUDGET + OVERVIEW_BUDGET;
        let order = shown.clone().chain((0..lanes.rows.len()).filter(|index| !shown.contains(index)));
        for index in order {
            if lanes.runs_on(index).is_empty() {
                continue;
            }
            let share = plan.share(index);
            let height = plan.span(index).1;
            let folded = lanes.rows[index]
                .layers
                .first()
                .is_some_and(|layer| layer.height * share < crate::model::LANE_MIN_PX);
            for k in 0..=last {
                if self
                    .overview
                    .as_ref()
                    .is_some_and(|overview| overview.kept.contains_key(&(index, folded, k)))
                {
                    continue;
                }
                if let Some(overview) = &self.overview
                    && self.recorders.is_some()
                {
                    let id = (overview.id(), overview.zoom);
                    self.want(lanes, id, (index, folded, k), (height, share), camera, 1e9 + index as f64);
                    continue;
                }
                if self.started.is_some_and(|started| started.elapsed().as_secs_f64() > deadline) {
                    painted.pending += 1;
                    return;
                }
                let (recorded, whole) = self.record_chunk(lanes, index, (height, share, folded), zoom, camera, k, painted);
                if let Some(overview) = &mut self.overview {
                    overview.kept.insert((index, folded, k), (recorded, height, whole));
                }
            }
        }
    }

    /// Chunk `k` of row `index` (its height, share, whether folded) at
    /// `zoom`: its items drawn from its own left edge, the row's top at 0;
    /// and whether it's whole (no item left for a later frame's fit).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn record_chunk(
        &mut self,
        lanes: &Lanes,
        index: usize,
        (row_height, share, folded): (f64, f64, bool),
        zoom: f64,
        camera: &Camera,
        k: i64,
        painted: &mut Painted,
    ) -> (Recorded, bool) {
        let (from, to) = (k as f64 * CHUNK_PX / zoom, (k + 1) as f64 * CHUNK_PX / zoom);
        let local = Camera {
            scroll: from,
            width: f64::MAX / 4.0,
            zoom,
            ..*camera
        };
        let mut chunk = anyrender::Scene::new();
        let pending = painted.pending;
        for run in lanes.runs_between(index, from, to) {
            painted.visited += 1;
            if (folded && !run.shown.plays) || run.shown.length * zoom > LONG_PX || !(from..to).contains(&run.shown.start) {
                continue;
            }
            self.place_run(
                lanes,
                run,
                ((((0.0, row_height), share), folded), &local),
                (Affine::IDENTITY, 0.0),
                &mut chunk,
                painted,
            );
        }
        (Arc::new(chunk.flattened()), painted.pending == pending)
    }

    /// One run on a row: as one where its items are narrow on average,
    /// else each item.
    fn place_run(
        &mut self,
        lanes: &Lanes,
        run: &crate::model::Run,
        ((row, folded), camera): (OnRow, &Camera),
        (device, y0): (Affine, f64),
        scene: &mut anyrender::Scene,
        painted: &mut Painted,
    ) {
        let count = run.items.len();
        if count > 1 && run.shown.length * camera.zoom / (count as f64) < crate::model::RUN_PX {
            self.place(lanes, &run.shown, (row, folded), camera, (device, y0), scene, painted);
            painted.runs += 1;
        } else {
            for shown in &lanes.items[run.items.clone()] {
                self.place(lanes, shown, (row, folded), camera, (device, y0), scene, painted);
            }
        }
    }

    /// `item`'s page fitted over a span of sizes holding `size` (at
    /// `zoom`): one it has; else fitted now, within the frame's time to
    /// record ([`BUDGET`]), the octave of sizes first and halves of it where
    /// the page changes inside it; past that time, one of another span drawn
    /// past its ends (its own is fitted on a later frame). None: the page
    /// can't be fitted around this size (it's recorded at it instead).
    fn fitted_item(&mut self, lanes: &Lanes, item: &crate::model::Shown, size: (f64, f64), zoom: f64, painted: &mut Painted) -> Fitting {
        // Items alike share one fitted page; an item unlike any, its own.
        let key = (item.look.unwrap_or(item.key), item.page);
        let inputs = inputs_of(item, size, zoom);
        // The octave the size is in; a fade from half its length up to the
        // widest the item can be in that octave (a fade of none, none):
        // items alike share it, split smaller only where the page bends.
        let (across, down) = (octave(inputs[0]), octave(inputs[1]));
        // (Never longer than the narrowest the item is in that octave: a
        // page draws a fade no longer than its item.)
        // From the power of two at or under its length (items alike share
        // it, and a page's bends sit at round lengths, a 4 px handle).
        // (Under a pixel, from its own power of two: a span from a pixel up
        // wouldn't hold it, and it'd be fitted again every frame.)
        let fade = |x: f64| {
            if x <= 0.0 {
                (0.0, 0.0)
            } else {
                (2f64.powf(x.log2().floor()), across.0.max(x))
            }
        };
        let spans = [across, down, fade(inputs[2]), fade(inputs[3])];
        let stand_in = item.look.is_some() && !item.name.is_empty();
        let values = || crate::fits::ValuesOf::Item {
            values: item.values.clone(),
            stand_in,
        };
        self.fitted_page(lanes, (key, item.page), (inputs, spans), &values, painted)
    }

    /// Whether the last frame placed the instanced items again.
    #[cfg(test)]
    pub(crate) fn placed_again(&self) -> bool {
        !self.keep_items
    }

    pub(crate) fn turns(&self) -> u64 {
        self.levels.as_ref().map_or(0, crate::Levels::turns)
    }

    /// A head's page fitted over a span of heights holding `size`'s (its
    /// width the panel's): [`Painter::fitted_page`].
    fn fitted_head(&mut self, lanes: &Lanes, head: &crate::model::Head, size: (f64, f64), painted: &mut Painted) -> Fitting {
        let inputs = [size.0, size.1, 0.0, 0.0];
        let spans = [(size.0, size.0), octave(size.1), (0.0, 0.0), (0.0, 0.0)];
        let values = || crate::fits::ValuesOf::Head(head.clone());
        self.fitted_page(lanes, ((head.key, head.page), head.page), (inputs, spans), &values, painted)
    }

    /// `page` (by `key`) fitted over `spans` of its inputs, holding
    /// `inputs`, its values at any inputs from `values_at`: one it has; else
    /// fitted now, within the frame's time to record ([`BUDGET`]), halves of
    /// the spans where the page changes inside them (fades first); past that
    /// time, one of another span drawn past its ends (its own is fitted on a
    /// later frame). None: the page can't be fitted around these inputs.
    fn fitted_page(
        &mut self,
        lanes: &Lanes,
        (key, page): ((u64, &'static str), &'static str),
        (inputs, spans): ([f64; 4], [(f64, f64); 4]),
        values: &dyn Fn() -> crate::fits::ValuesOf,
        painted: &mut Painted,
    ) -> Fitting {
        let held = self.scaled.get(&key);
        if let Some(fitted) = held.and_then(|all| all.iter().find(|fitted| fitted.covers(&inputs))) {
            return Fitting::Yes(fitted.clone());
        }
        let unfitted = (key.0, key.1, spans[0].0.to_bits(), spans[1].0.to_bits());
        if self.unfitted.contains(&unfitted) {
            return Fitting::No;
        }
        let nearest = held.and_then(|all| all.last()).cloned();
        // Threads to fit it: asked for, the nearest standing in meanwhile.
        if self.fitters.is_some() {
            let asked = (key.0, key.1, spans.map(|(low, high)| (low.to_bits(), high.to_bits())));
            if !self.asked_fits.contains(&asked) {
                let job = crate::fits::Job {
                    pages: self.looks,
                    key,
                    page,
                    spans,
                    inputs,
                    values: values(),
                    lanes: self.shared_lanes(lanes),
                };
                if let Some(fitters) = &self.fitters {
                    fitters.ask(job);
                }
                self.asked_fits.insert(asked);
            }
            painted.pending += 1;
            return nearest.map_or(Fitting::Later, Fitting::Yes);
        }
        let out_of_time = self.hurry && self.started.is_some_and(|started| started.elapsed().as_secs_f64() > BUDGET);
        if out_of_time {
            return nearest.map_or(Fitting::Later, Fitting::Yes);
        }
        let values = values();
        let mut tries = 0;
        let found = search(lanes, page, &|x| values.at(x), spans, &inputs, &mut tries);
        painted.fitted += tries;
        match found {
            Some(fit) => {
                let fitted = Rc::new(Fitted::from(fit));
                self.scaled.entry(key).or_default().push(fitted.clone());
                Fitting::Yes(fitted)
            }
            None => {
                self.unfitted.insert(unfitted);
                Fitting::No
            }
        }
    }

    /// Pages the threads have fitted, each kept with its kind (or, where
    /// none would, remembered so it isn't asked for again).
    fn take_fits(&mut self) -> usize {
        let Some(fitters) = &self.fitters else { return 0 };
        let mut tries = 0;
        for done in fitters.finished() {
            tries += done.tries;
            if done.pages != self.looks {
                continue;
            }
            self.asked_fits.remove(&(
                done.key.0,
                done.key.1,
                done.asked.map(|(low, high)| (low.to_bits(), high.to_bits())),
            ));
            match done.fit {
                Some(fit) => self.scaled.entry(done.key).or_default().push(Rc::new(Fitted::from(fit))),
                None => {
                    if std::env::var_os("ARRANGEMENT_DEBUG_FALLBACK").is_some() {
                        eprintln!("unfitted {} spans {:?}", done.key.1, done.asked);
                    }
                    self.unfitted
                        .insert((done.key.0, done.key.1, done.asked[0].0.to_bits(), done.asked[1].0.to_bits()));
                }
            }
        }
        tries
    }

    /// Fit pages on `fitters`' threads from now on ([`crate::fits`]).
    pub fn fit_on(&mut self, fitters: crate::fits::Fitters) {
        self.fitters = Some(fitters);
    }

    /// `page` at `size`, recorded ([`Painter::recorded`], by `key`), and
    /// the identity; or, past this frame's time to record, its last
    /// recording (by `stand_in`, at any size) and how to stretch it to
    /// `size`, counted pending so the exact one is recorded on a later frame.
    /// `crisp`: recorded at its size whatever the time, never stretched (a
    /// track's head: its buttons and name stay crisp through a rows' zoom).
    #[allow(clippy::too_many_arguments)]
    fn fitted(
        &mut self,
        lanes: &Lanes,
        (key, stand_in): (u64, u64),
        page: &'static str,
        size: (f64, f64),
        values: &theme::pages::Values,
        fill: Option<&crate::model::Paints>,
        (started, crisp): (Instant, bool),
        painted: &mut Painted,
    ) -> (Recorded, Affine) {
        let exact = (key, page, size.0.round() as u32, (size.1 * 4.0).round() as u32);
        if !self.kept.contains_key(&exact)
            && !crisp
            && started.elapsed().as_secs_f64() > BUDGET
            && let Some(((width, height), recorded)) = self.latest.get(&(stand_in, page)).cloned()
        {
            painted.pending += 1;
            return (
                recorded,
                Affine::scale_non_uniform(size.0 / width.max(1.0), size.1 / height.max(1.0)),
            );
        }
        let recorded = self.recorded(lanes, key, page, size, values, fill, painted);
        self.latest.insert((stand_in, page), (size, recorded.clone()));
        (recorded, Affine::IDENTITY)
    }

    /// Page `page` at `size` with `values` (`key` naming them), recorded
    /// once.
    #[allow(clippy::too_many_arguments)]
    fn recorded(
        &mut self,
        lanes: &Lanes,
        key: u64,
        page: &'static str,
        size: (f64, f64),
        values: &theme::pages::Values,
        fill: Option<&crate::model::Paints>,
        painted: &mut Painted,
    ) -> Recorded {
        let at = (key, page, size.0.round() as u32, (size.1 * 4.0).round() as u32);
        if let Some(recorded) = self.kept.get(&at) {
            return recorded.clone();
        }
        let mut recording = anyrender::Scene::new();
        lanes.pages.paint(
            page,
            size,
            values,
            &mut fts_audio_ui::painting::Painting(frame::theme::runtime::AnyRender(&mut recording)),
            Affine::IDENTITY,
            lanes.ink,
            &mut |canvas, slot| {
                if let Some(fill) = fill {
                    fill(canvas, slot);
                }
            },
        );
        painted.recorded += 1;
        let recorded = Arc::new(undashed(recording.flattened()));
        self.kept.insert(at, recorded.clone());
        recorded
    }
}

/// The colour of the plain block that stands in for `item` until its page is
/// fitted: its own, about as strong as its page's body is over the row's
/// ground (`ink` for what has none).
fn stand_in_colour(item: &crate::model::Shown, ink: peniko::Color) -> peniko::Color {
    let values = &item.values;
    let body = if item.page == "item.score" || values.flag_of("item.folder") {
        0.17
    } else {
        0.42
    };
    let muted = if values.flag_of("item.muted") { 0.45 } else { 1.0 };
    match values.color_of("item.color") {
        Some(own) => peniko::Color::from_rgba8(own.r, own.g, own.b, own.a).multiply_alpha(body * muted),
        None => ink.multiply_alpha(0.17 * muted),
    }
}

/// `item`'s page fitted over `spans` of its inputs (width, height, fades
/// in pixels), with a stand-in name when items alike share it: recorded at
/// the spans' low ends, each input moved to its high end in turn, checked
/// in the middle of every span and at `inputs`, its own.
fn fit(
    lanes: &Lanes,
    page: &'static str,
    values_at: &dyn Fn(&[f64; 4]) -> theme::pages::Values,
    spans: [(f64, f64); 4],
    inputs: &[f64; 4],
) -> Option<Fit> {
    use frame::render::canvas::{Recording, Scaled};
    type Slots = Vec<(String, kurbo::Rect, peniko::Color)>;
    let record = |x: &[f64; 4]| -> (Recording, Slots) {
        let values = values_at(x);
        let mut recording = Recording::new();
        let mut slots: Slots = Vec::new();
        lanes.pages.paint(
            page,
            (x[0], x[1]),
            &values,
            &mut recording,
            Affine::IDENTITY,
            lanes.ink,
            &mut |canvas, slot| {
                // Its place, for the slot to be drawn into each frame.
                frame::render::canvas::mark_slot(canvas);
                slots.push((slot.name.to_owned(), slot.rect, slot.ink));
            },
        );
        (recording, slots)
    };
    let base: [f64; 4] = spans.map(|(low, _)| low);
    let moved: Vec<[f64; 4]> = (0..4)
        .map(|d| {
            let mut x = base;
            x[d] = spans[d].1;
            x
        })
        .collect();
    let mid: [f64; 4] = spans.map(|(low, high)| (low + high) / 2.0);
    let r0 = record(&base);
    let rs: Vec<(Recording, Slots)> = moved.iter().map(record).collect();
    let moved_refs: Vec<(&[f64], &Recording)> = moved.iter().zip(&rs).map(|(x, r)| (&x[..], &r.0)).collect();
    let (rm, _) = record(&mid);
    let page = Scaled::fit_with((&base, &r0.0), &moved_refs, (&mid, &rm))?;
    // And at this item's own inputs, exactly (a threshold the middle missed).
    let (ri, _) = record(inputs);
    Scaled::fit_with((&base, &r0.0), &moved_refs, (inputs, &ri))?;
    // Its slots: the same in each, their boxes fitted the same way.
    if rs
        .iter()
        .any(|(_, slots)| slots.len() != r0.1.len() || slots.iter().zip(&r0.1).any(|(a, b)| a.0 != b.0))
    {
        return None;
    }
    let slots =
        r0.1.iter()
            .enumerate()
            .map(|(n, (name, rect, ink))| {
                let edge = |f: fn(&kurbo::Rect) -> f64| -> Inputs {
                    let mut lin = [0.0; 5];
                    for d in 0..4 {
                        let step = moved[d][d] - base[d];
                        lin[d + 1] = if step.abs() > f64::EPSILON {
                            (f(&rs[d].1[n].1) - f(rect)) / step
                        } else {
                            0.0
                        };
                    }
                    lin[0] = f(rect) - (0..4).map(|d| lin[d + 1] * base[d]).sum::<f64>();
                    lin
                };
                (name.clone(), [edge(|r| r.x0), edge(|r| r.y0), edge(|r| r.x1), edge(|r| r.y1)], *ink)
            })
            .collect();
    Some(Fit { page, slots, spans })
}

/// `commands` with each dashed stroke cut into its dashes once (a stroke
/// still, its dashes gone): the renderer would cut them again every frame
/// (a take lane's dashed rule across a 5,000 px view, hundreds of them).
fn undashed(commands: Vec<RenderCommand>) -> Vec<RenderCommand> {
    commands
        .into_iter()
        .map(|command| match command {
            RenderCommand::Stroke(mut stroke) if !stroke.style.dash_pattern.is_empty() => {
                let dashes: Vec<f64> = stroke.style.dash_pattern.iter().copied().collect();
                stroke.shape = kurbo::dash(stroke.shape.iter(), stroke.style.dash_offset, &dashes).collect();
                stroke.style.dash_pattern.clear();
                stroke.style.dash_offset = 0.0;
                RenderCommand::Stroke(stroke)
            }
            other => other,
        })
        .collect()
}

/// Which part of the canvas a frame paints.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Both,
    Lanes,
    Panel,
}

/// A slot's box and ink, noted while its page is recorded.
type NotedSlot = std::cell::Cell<Option<(Rect, peniko::Color)>>;

/// Where a head's page has its level: each its slot's box and ink.
#[derive(Clone, Copy)]
struct MeterAt {
    /// What the level fills (`%meter`).
    bar: (Rect, peniko::Color),
    /// What the page draws over it (`%mark`, a fader's place on its line).
    mark: Option<(Rect, peniko::Color)>,
    /// A solid fader cap hides the level beneath it. Its slot supplies the hot end of the gradient.
    cap: Option<(Rect, peniko::Color)>,
}

/// How many times longer than thick a meter's slot is to be a line across.
const LINE: f64 = 4.0;

/// A meter in its slot at `at`: left over right, each a bar from the
/// slot's bottom as high as its level (0 to 1), in the slot's ink. In a line
/// across, one round bar from its left as far as the louder, and the page's
/// mark over it again.
fn paint_meter(
    scene: &mut anyrender::Scene,
    at: Affine,
    MeterAt {
        bar: (rect, ink),
        mark,
        cap,
    }: MeterAt,
    (left, right): (f32, f32),
) {
    if rect.width() > rect.height() * LINE {
        let to = rect.x0 + f64::from(left.max(right).clamp(0.0, 1.0)) * rect.width();
        if to <= rect.x0 {
            return;
        }
        if let Some((cover, hot)) = cap {
            let mut stops = peniko::ColorStops::new();
            for (offset, color) in [(0., ink), (0.75, ink), (1., hot)] {
                stops.push(peniko::ColorStop {
                    offset,
                    color: color.into(),
                });
            }
            let gradient = peniko::Gradient::new_linear((rect.x0, rect.y0), (to, rect.y0)).with_stops(stops);
            for (start, end) in [(rect.x0, to.min(cover.x0)), (cover.x1.max(rect.x0), to)] {
                if end > start {
                    let part = Rect::new(start, rect.y0, end, rect.y1);
                    scene.fill(
                        peniko::Fill::NonZero,
                        at,
                        &gradient,
                        None,
                        &part.to_rounded_rect(rect.height() / 2.),
                    );
                }
            }
            return;
        }
        let mut round = |rect: Rect, ink: peniko::Color| {
            let radius = rect.width().min(rect.height()) / 2.0;
            scene.fill(peniko::Fill::NonZero, at, ink, None, &rect.to_rounded_rect(radius));
        };
        round(Rect::new(rect.x0, rect.y0, to, rect.y1), ink);
        if let Some((mark, ink)) = mark.filter(|(mark, _)| mark.x0 < to) {
            round(mark, ink);
        }
        return;
    }
    let half = (rect.width() / 2.0).max(1.0);
    for (n, level) in [left, right].into_iter().enumerate() {
        let height = f64::from(level.clamp(0.0, 1.0)) * rect.height();
        if height <= 0.0 {
            continue;
        }
        let x0 = rect.x0 + half * n as f64;
        scene.fill(
            peniko::Fill::NonZero,
            at,
            ink,
            None,
            &Rect::new(x0, rect.y1 - height, x0 + half - 0.5, rect.y1),
        );
    }
}

/// How wide a ruler tick's page is laid out: its line and its number.
const TICK_W: f64 = 40.0;
/// The narrow style's ([`Lanes::narrow`]): how far from the view's left edge
/// a section's name stays, how wide and tall a track's name's page is, the
/// lowest row that shows one, and how wide the play cursor's knob is.
const NAME_FROM: f64 = 20.0;
const NAME_W: f64 = 260.0;
const NAME_H: f64 = 24.0;
const NAME_MIN: f64 = 18.0;
const KNOB_W: f64 = 9.0;

/// The same caption bounds keep a second label out and start a panel swipe.
/// The tile and the gap before the text occupy the first 28 pixels.
pub fn over_name(pages: &theme::pages::Pages, name: &str, x: f64, y: f64) -> bool {
    x < NAME_W
        && (0.0..NAME_H).contains(&y)
        && pages
            .theme_of(crate::model::NAME_PAGE)
            .is_some_and(|page| x < 28. + page.font().width_of(&Default::default(), name, 13., 0.))
}

/// The page that hatches the ruler row past the project's end, one tile
/// [`crate::ruler::HATCH_W`] wide.
const RULER_END_PAGE: &str = "ruler.end";
/// The page that draws the loop range across the ruler row.
const RULER_CYCLE_PAGE: &str = "ruler.cycle";
/// The page that draws a meter change, stacked across the bar-number row
/// and the band under it (drawn twice the row's height).
const RULER_METER_PAGE: &str = "ruler.meter";
/// A name beside a section in the condensed ruler (`marker.hangs` on its mark), and
/// how tall it is.
const TAG_PAGE: &str = "band.tag";
const TAG_H: f64 = 14.0;
const HANGS: &str = "marker.hangs";
/// The page that draws a notch at the ruler's foot: a bar's, a beat's, a
/// subdivision's (`tick.level`).
const RULER_NOTCH_PAGE: &str = "ruler.notch";
/// How tall a notch's page is, px (the bar's notch, the tallest).
const NOTCH_H: f64 = 8.0;

/// A number for what a recording depends on.
fn key_of(parts: &impl std::hash::Hash) -> u64 {
    use std::hash::Hasher as _;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    parts.hash(&mut hasher);
    hasher.finish()
}

/// The grid's lines between `from` and `to` seconds at `zoom`: each bar's
/// (thinned so they're 16 px apart), each beat's where beats are 12 apart;
/// true for a bar.
fn grid(bars: &[f64], beats: &[u32], (from, to): (f64, f64), zoom: f64) -> Vec<(f64, bool)> {
    let mut out = Vec::new();
    let first = bars.partition_point(|at| *at < from).saturating_sub(1);
    let length = |i: usize| {
        bars.get(i + 1)
            .map_or_else(|| if i > 0 { bars[i] - bars[i - 1] } else { 2.0 }, |next| next - bars[i])
    };
    let Some(bar_px) = bars.get(first).map(|_| length(first) * zoom) else {
        return out;
    };
    if bar_px < 1.0 {
        return out;
    }
    let lined = crate::ruler::bars_between_lines(bar_px);
    // Each bar in its own meter's beats (six in 6/8), the last carried on.
    let beats_of = |i: usize| beats.get(i).or(beats.last()).copied().unwrap_or(4).max(1);
    for (i, start) in bars.iter().enumerate().skip(first) {
        if *start > to {
            break;
        }
        if i % lined == 0 {
            out.push((*start, true));
        }
        let beats = beats_of(i);
        if length(i) * zoom / f64::from(beats) >= crate::ruler::GRID_BEAT_ROOM {
            out.extend((1..beats).map(|beat| (start + length(i) * f64::from(beat) / f64::from(beats), false)));
        }
    }
    out
}

/// The score items on screen whose start is left of the view, each with
/// its whole span (pixels from the lanes' left; `y0` the rows' top).
fn starts<'l>(lanes: &'l Lanes, camera: &Camera, (plan, y0): (&crate::model::Plan<'_>, f64)) -> Vec<(&'l Arc<dyn crate::Detail>, Rect)> {
    let mut out = Vec::new();
    let (left_s, _) = camera.seconds();
    for index in plan.between(camera.top, camera.top + (camera.height - lanes.top).max(0.0)) {
        let (row_top, row_height) = plan.span(index);
        for shown in &lanes.items[lanes.items_on(index)] {
            let Some(detail) = &shown.detail else { continue };
            if shown.start >= left_s || shown.start + shown.length <= left_s {
                continue;
            }
            let x0 = camera.x_of(shown.start);
            let top = y0 + row_top + 1.0;
            out.push((
                detail,
                Rect::new(x0, top, x0 + shown.length * camera.zoom, top + (row_height - 3.0).max(1.0)),
            ));
        }
    }
    out
}

/// The items on screen drawn moving (#1144's rule): those whose detail
/// moves, under the play cursor while it plays (at its time), then the
/// selected ones (looping their own length on `clock` seconds); at most
/// [`crate::model::MOST_MOVING`]. Each: its detail, where it's drawn (a
/// box at the left of the item's part on screen, under its name; pixels
/// from the lanes' left, `y0` the rows' top on screen), seconds into it.
fn moving_items<'l>(
    lanes: &'l Lanes,
    camera: &Camera,
    play: Option<(f64, f64)>,
    clock: f64,
    (plan, y0): (&crate::model::Plan<'_>, f64),
) -> Vec<(&'l Arc<dyn crate::Detail>, Rect, f64)> {
    let (mut playing, mut selected) = (Vec::new(), Vec::new());
    let (left_s, right_s) = camera.seconds();
    for index in plan.between(camera.top, camera.top + (camera.height - lanes.top).max(0.0)) {
        let (row_top, row_height) = plan.span(index);
        for shown in &lanes.items[lanes.items_on(index)] {
            let Some(detail) = &shown.detail else { continue };
            if detail.moving_fps() <= 0.0 || shown.start > right_s || shown.start + shown.length < left_s {
                continue;
            }
            let Some(rect) = stage_box(camera, shown, (y0 + row_top, row_height)) else {
                continue;
            };
            match play.filter(|(at, trail)| *trail > 0.0 && *at >= shown.start && *at < shown.start + shown.length) {
                Some((at, _)) => playing.push((detail, rect, at - shown.start)),
                None if shown.values.flag_of("item.selected") => selected.push((detail, rect, clock % shown.length.max(1e-3))),
                None => {}
            }
        }
    }
    playing.extend(selected);
    playing.truncate(crate::model::MOST_MOVING);
    playing
}

/// Where an item's motion is drawn: a 16:9 box at the left of its part on
/// screen, under its name (a row taller than 40 px names it), at most 54
/// px tall; none where the item or its row is too small for one.
fn stage_box(camera: &Camera, shown: &crate::Shown, (top, height): (f64, f64)) -> Option<Rect> {
    let (x0, x1) = (
        camera.x_of(shown.start).max(0.0),
        camera.x_of(shown.start + shown.length).min(camera.width),
    );
    let label = if height > 40.0 { 13.0 } else { 2.0 };
    let tall = (height - label - 5.0).min(54.0);
    let wide = tall * 16.0 / 9.0;
    if tall < 12.0 || x1 - x0 < wide + 8.0 {
        return None;
    }
    let (left, top) = (x0 + 3.0, top + 1.0 + label);
    Some(Rect::new(left, top, left + wide, top + tall))
}

/// The notes sounding at `at` on the score items on screen: each
/// notehead's box (pixels from the lanes' left; `y0` the rows' top on
/// screen) with its item's fields and key.
fn playing_boxes<'l>(
    lanes: &'l Lanes,
    camera: &Camera,
    at: f64,
    (plan, y0): (&crate::model::Plan<'_>, f64),
) -> Vec<(Rect, &'l theme::pages::Values, u64)> {
    let mut out = Vec::new();
    let mut boxes = Vec::new();
    let (left_s, right_s) = camera.seconds();
    if at < left_s || at > right_s {
        return out;
    }
    for index in plan.between(camera.top, camera.top + (camera.height - lanes.top).max(0.0)) {
        let (row_top, row_height) = plan.span(index);
        for shown in &lanes.items[lanes.items_on(index)] {
            let Some(detail) = &shown.detail else { continue };
            if at < shown.start || at >= shown.start + shown.length {
                continue;
            }
            let (x0, width) = (camera.x_of(shown.start), shown.length * camera.zoom);
            let (top, height) = (y0 + row_top + 1.0, (row_height - 3.0).max(1.0));
            boxes.clear();
            detail.playing(at - shown.start, camera.zoom, height, &mut boxes);
            for b in &boxes {
                out.push((
                    Rect::new(x0 + b.x0 * width, top + b.y0 * height, x0 + b.x1 * width, top + b.y1 * height),
                    &shown.values,
                    shown.key,
                ));
            }
        }
    }
    out
}
