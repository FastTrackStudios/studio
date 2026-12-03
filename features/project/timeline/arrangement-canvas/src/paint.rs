//! A frame of the lanes: each page instance recorded once at its size and
//! placed by reference.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use anyrender::PaintScene as _;
use anyrender::recording::RenderCommand;
use kurbo::{Affine, Rect};

use crate::model::{Camera, Fill, Lanes};

/// A recording, kept by reference.
type Recorded = Arc<Vec<RenderCommand>>;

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

/// How far outside the view an item cut to the view reaches, pixels: its
/// edge never shows.
const MARGIN: f64 = 64.0;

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
    meters: HashMap<(u64, u32), (Rect, peniko::Color)>,
    /// Every item's waveform, kept by level and chunk ([`crate::Waves`]).
    waves: Rc<RefCell<crate::Waves>>,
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
    /// device space, the panel's clip, the slot, its ink, the strip): what
    /// the moving layer paints levels into ([`Painter::paint_moving`]).
    meter_spots: Vec<(Affine, Rect, peniko::Color, String)>,
    /// How many lanes frames have been painted: the moving layer follows.
    pub generation: u64,
    /// The edit cursor and time selection, when the moving layer draws them.
    edits: Option<crate::cursor::Edits>,
}

/// An item page over a span of sizes: its drawing as a function of its size
/// (Frame's `Scaled`), and where its slots are, the same way.
struct Fitted {
    page: frame::render::canvas::Scaled,
    /// Each slot's box, its edges as functions of the inputs.
    slots: Vec<(String, [Inputs; 4], peniko::Color)>,
    /// The span of each input it was fitted over: width, height, fade in,
    /// fade out (pixels).
    spans: [(f64, f64); 4],
}

/// A number as a function of an item's inputs (width, height, fades):
/// `a + Σ k·input`.
type Inputs = [f64; 5];

fn value_at(lin: &Inputs, inputs: &[f64; 4]) -> f64 {
    lin[0] + lin[1] * inputs[0] + lin[2] * inputs[1] + lin[3] * inputs[2] + lin[4] * inputs[3]
}

impl Fitted {
    fn covers(&self, inputs: &[f64; 4]) -> bool {
        self.spans.iter().zip(inputs).all(|((low, high), x)| (*low..=*high).contains(x))
    }
}

/// The name a page shared by many items is fitted with; each draws its own.
const STAND_IN: &str = "Item";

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

/// What a frame took: how many instances it placed and how many it had to
/// record.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Painted {
    pub placed: usize,
    pub recorded: usize,
    /// Pages placed stretched, to be recorded exactly on a later frame:
    /// another frame is wanted.
    pub pending: usize,
    /// Waveform columns read from peaks.
    pub columns: usize,
    /// Runs of items drawn as one.
    pub runs: usize,
    /// Item pages fitted over a new span of sizes (each five recordings).
    pub fitted: usize,
}

impl Painter {
    #[must_use]
    pub fn new() -> Painter {
        Painter::default()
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

    fn paint_part(&mut self, part: Part, lanes: &Lanes, camera: &Camera, play: Option<(f64, f64)>, scale: f64, scene: &mut anyrender::Scene) -> Painted {
        let (with_lanes, with_panel) = (part != Part::Panel, part != Part::Lanes);
        if self.pages.as_ref() != Some(&lanes.pages) {
            self.kept.clear();
            self.latest.clear();
            // Another look: every page fitted under the last is another page.
            self.scaled.clear();
            self.unfitted.clear();
            self.pages = Some(lanes.pages.clone());
        }
        if self.kept.len() > KEPT {
            self.kept.clear();
            self.meters.clear();
            self.moving.clear();
        }
        if self.latest.len() > KEPT {
            self.latest.clear();
        }
        let mut painted = Painted::default();
        let started = Instant::now();
        self.started = Some(started);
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
        scene.push_clip_layer(peniko::Fill::NonZero, device, &Rect::new(0.0, lanes.top, camera.width, camera.height));

        // Each row's ground, at the view's width: it doesn't scroll across.
        for index in rows.clone().filter(|index| lanes.rows[*index].follow.is_none()) {
            let (row, (top, height)) = (&lanes.rows[index], plan.span(index));
            let (recorded, fit) = self.fitted(lanes, (row.key, row.key), row.page, (camera.width, height), &row.values, row.fill.as_ref(), (started, false), &mut painted);
            scene.append_shared(&recorded, device * Affine::translate((0.0, y0 + top)) * fit);
            painted.placed += 1;
        }

        // The grid over the grounds, a line each, one recording per kind:
        // bars thinned to 16 px apart, beats where they're 12 apart.
        let ground = (plan.height() - camera.top).min(lanes_h);
        if ground > 0.0 {
            for (at, bar) in grid(&lanes.bars, lanes.beats_per_bar, (left_s, right_s), camera.zoom) {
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
            let noting: Fill = {
                let found = found.clone();
                Rc::new(move |_: &mut dyn theme::pages::Canvas, slot: &theme::pages::SlotAt<'_>| {
                    found.borrow_mut().get_or_insert_with(|| (slot.name.to_owned(), slot.rect, slot.ink));
                })
            };
            let (recorded, fit) = self.fitted(lanes, (row.key, row.key), row.page, size, &row.values, Some(&noting), (started, false), &mut painted);
            let sized = (row.key, row.page, size.0.round() as u32, (size.1 * 4.0).round() as u32);
            if let Some(slot) = found.borrow_mut().take() {
                self.moving.insert(sized, slot);
            }
            let at = device * Affine::translate((0.0, y0 + top));
            scene.append_shared(&recorded, at * fit);
            painted.placed += 1;
            if let Some((name, rect, ink)) = self.moving.get(&sized) {
                scene.push_clip_layer(peniko::Fill::NonZero, at, rect);
                follow(&mut frame::theme::runtime::AnyRender(scene), &theme::pages::SlotAt { name, rect: *rect, at, ink: *ink }, camera);
                scene.pop_layer();
            }
        }

        // Each row's bands (its take lanes), at the view's width.
        for index in rows.clone() {
            let (row, (top, _), share) = (&lanes.rows[index], plan.span(index), plan.share(index));
            for layer in &row.layers {
                let (recorded, fit) = self.fitted(lanes, (layer.key, layer.key), layer.page, (camera.width, layer.height * share), &layer.values, None, (started, false), &mut painted);
                scene.append_shared(&recorded, device * Affine::translate((0.0, y0 + top + layer.top * share)) * fit);
                painted.placed += 1;
            }
        }

        // The spans under the items (a comp's areas), then the items over
        // them, culled by row and time.
        for index in rows.clone() {
            let row = (plan.span(index), plan.share(index));
            for shown in &lanes.under[lanes.under_on(index)] {
                self.place(lanes, shown, (row, false), camera, (device, y0), scene, &mut painted);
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
            let folded = lanes.rows[index].layers.first().is_some_and(|layer| layer.height * row.1 < crate::model::LANE_MIN_PX);
            for run in &lanes.runs[lanes.runs_on(index)] {
                if folded && !run.shown.plays {
                    continue;
                }
                if run.shown.start > right_s {
                    break;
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
            scene.fill(peniko::Fill::NonZero, device, drop.colour, None, &Rect::new(x, from, x + 1.0, camera.height));
        }

        // The time selection and the edit cursor, then the play cursor over
        // them (where the audio is reads over where you left off).
        let x_of = |at: f64| camera.x_of(at);
        if self.edits.is_none() {
            crate::cursor::paint_edit(scene, device, lanes.edit, lanes.selection, (lanes.colours.edit, lanes.colours.selection), x_of, lanes.top, camera.height, 0.0);
        }
        // The play cursor: here only when no moving layer draws it.
        if let Some((at, trail)) = play {
            crate::cursor::paint_play(scene, device, crate::cursor::Look::of(lanes.colours.play), trail, camera.x_of(at), lanes.top, camera.height, 0.0);
        }
        scene.pop_layer();
        }

        // The rows' heads in the panel, scrolled down with them, each
        // with its strip's meter; under the last, the panel's foot.
        if with_panel && lanes.panel > 0.0 {
            scene.push_clip_layer(peniko::Fill::NonZero, window, &Rect::new(0.0, lanes.top, lanes.panel, camera.height));
            for index in rows.clone() {
                let (row, (top, height)) = (&lanes.rows[index], plan.span(index));
                let Some(head) = &row.head else { continue };
                // Its meter where its page puts it at this height: noted as
                // it's recorded, kept with the recording.
                let size = (lanes.panel, height - 1.0);
                let found: Rc<std::cell::Cell<Option<(Rect, peniko::Color)>>> = Rc::default();
                let noting: Fill = {
                    let found = found.clone();
                    Rc::new(move |_: &mut dyn theme::pages::Canvas, slot: &theme::pages::SlotAt<'_>| {
                        if slot.name == "meter" {
                            found.set(Some((slot.rect, slot.ink)));
                        }
                    })
                };
                let (recorded, fit) = self.fitted(lanes, (head.key, head.key), head.page, size, &head.values, Some(&noting), (started, true), &mut painted);
                let at_height = (head.key, (size.1 * 4.0).round() as u32);
                if let Some(meter) = found.get() {
                    self.meters.insert(at_height, meter);
                }
                let at = window * Affine::translate((0.0, y0 + top));
                scene.append_shared(&recorded, at * fit);
                painted.placed += 1;
                if let Some(meter) = &head.meter {
                    let (rect, ink) = self.meters.get(&at_height).copied().unwrap_or((meter.rect, meter.ink));
                    self.meter_spots.push((at, rect, ink, meter.strip.clone()));
                }
            }
            let bottom = y0 + plan.height();
            if let Some(foot) = &lanes.foot
                && bottom < camera.height
            {
                let (recorded, fit) = self.fitted(lanes, (foot.key, foot.key), foot.page, (lanes.panel, (camera.height - bottom).ceil()), &foot.values, None, (started, false), &mut painted);
                scene.append_shared(&recorded, window * Affine::translate((0.0, bottom)) * fit);
                painted.placed += 1;
            }
            scene.pop_layer();
        }

        // The ruler over the top: its ground, then its ticks as dense as
        // the zoom leaves room for (old Studio's).
        if with_lanes && lanes.ruler > 0.0 {
            let strip = Rect::new(0.0, 0.0, camera.width, lanes.ruler);
            scene.push_clip_layer(peniko::Fill::NonZero, device, &strip);
            let ground = self.recorded(lanes, 0, "ruler", (camera.width, lanes.ruler), &theme::pages::Values::new(), None, &mut painted);
            scene.append_shared(&ground, device);
            for tick in crate::ruler::ticks(&lanes.bars, lanes.beats_per_bar, (left_s - 1.0, right_s), camera.zoom) {
                let label = tick.label.clone().unwrap_or_default();
                let key = key_of(&(tick.level, &label));
                let values = theme::pages::Values::new().num("tick.level", f64::from(tick.level)).text("tick.label", &label).flag("tick.labelled", tick.label.is_some());
                let recorded = self.recorded(lanes, key, "ruler.tick", (TICK_W, lanes.ruler), &values, None, &mut painted);
                scene.append_shared(&recorded, device * Affine::translate((camera.x_of(tick.at).floor(), 0.0)));
                painted.placed += 1;
            }
            scene.pop_layer();
        }

        // The bands: each one's ground, then what's on it.
        if with_lanes && !lanes.bands.is_empty() {
            let strip = Rect::new(0.0, lanes.ruler, camera.width, lanes.top);
            scene.push_clip_layer(peniko::Fill::NonZero, device, &strip);
            for band in &lanes.bands {
                let ground = self.recorded(lanes, band.key, "band", (camera.width, band.height), &band.values, None, &mut painted);
                scene.append_shared(&ground, device * Affine::translate((0.0, band.top)));
            }
            for mark in &lanes.marks {
                let Some(band) = lanes.bands.get(mark.band) else { continue };
                let x0 = camera.x_of(mark.start) + mark.nudge;
                // A region as far as it's on screen (named where it shows);
                // a marker or a chip its own width, cut at the right.
                let (left, width) = match mark.end {
                    Some(end) => {
                        let left = x0.max(0.0);
                        (left, camera.x_of(end).min(camera.width) - left)
                    }
                    None => (x0, mark.width.min(camera.width - x0)),
                };
                if width < 1.0 || left > camera.width {
                    continue;
                }
                let size = (width.round(), (band.height - 4.0).max(1.0));
                let recorded = self.recorded(lanes, mark.key, mark.page, size, &mark.values, None, &mut painted);
                scene.append_shared(&recorded, device * Affine::translate((left.round(), band.top + 2.0)));
                painted.placed += 1;
            }
            scene.pop_layer();
        }

        // The panel's column over the ruler and bands: the corner, and each
        // band's name.
        if with_panel && lanes.panel > 0.0 {
            scene.push_clip_layer(peniko::Fill::NonZero, window, &Rect::new(0.0, 0.0, lanes.panel, lanes.top));
            if lanes.ruler > 0.0 {
                let corner = self.recorded(lanes, 0, "ruler.corner", (lanes.panel, lanes.ruler), &theme::pages::Values::new(), None, &mut painted);
                scene.append_shared(&corner, window);
            }
            for band in &lanes.bands {
                let head = self.recorded(lanes, band.key, "band.head", (lanes.panel, band.height), &band.values, None, &mut painted);
                scene.append_shared(&head, window * Affine::translate((0.0, band.top)));
            }
            scene.pop_layer();
        }
        painted.columns = self.waves.borrow_mut().take_read();
        painted
    }

    /// What moves over the lanes, as the last lanes frame laid them out: the
    /// pages for the people here (selections, razor areas, cursors,
    /// gestures, pointers), the play cursor (`play`, [`crate::Play::at`])
    /// and the heads' meters at their levels. Its own layer over the lanes,
    /// painted every frame while any of it moves; the lanes stay as they were.
    pub fn paint_moving(&mut self, lanes: &Lanes, camera: &Camera, play: Option<(f64, f64)>, scale: f64, scene: &mut anyrender::Scene) -> Painted {
        let mut painted = Painted::default();
        let window = Affine::scale(scale);
        let device = window * Affine::translate((lanes.panel, 0.0));
        let lanes_h = (camera.height - lanes.top).max(0.0);
        let _ = lanes_h;
        let y0 = lanes.top - camera.top;
        let plan = crate::model::Plan::of(lanes, camera.rows);
        scene.push_clip_layer(peniko::Fill::NonZero, device, &Rect::new(0.0, lanes.top, camera.width, camera.height));
        // The pages over the lanes for the people here (their selections,
        // razor areas, cursors, gestures, pointers), by layer; a span longer
        // than the view is cut a margin outside it.
        if let Some(overlay) = &self.overlay {
            for over in overlay.pages() {
                let (x0, x1) = if over.full_width {
                    (0.0, camera.width)
                } else {
                    let x0 = camera.x_of(over.start);
                    (x0, over.end.map_or(x0 + over.width, |end| camera.x_of(end).max(x0 + over.width)))
                };
                let (left, right) = (x0.max(-MARGIN), x1.min(camera.width + MARGIN));
                let (top, bottom) = (y0 + plan.y(over.top), y0 + plan.y(over.top + over.height));
                if right <= left || left > camera.width || top > camera.height || bottom < lanes.top {
                    continue;
                }
                let size = ((right - left).round().max(1.0), (bottom - top).max(1.0));
                let recorded = self.recorded(lanes, over.key, over.page, size, &over.values, None, &mut painted);
                scene.append_shared(&recorded, device * Affine::translate((left.round(), top)));
                painted.placed += 1;
            }
        }

        if let Some(edits) = &self.edits {
            let (edit, selection) = edits.get();
            crate::cursor::paint_edit(scene, device, edit, selection, (lanes.colours.edit, lanes.colours.selection), |at: f64| camera.x_of(at), lanes.top, camera.height, 0.0);
        }
        if let Some((at, trail)) = play {
            crate::cursor::paint_play(scene, device, crate::cursor::Look::of(lanes.colours.play), trail, camera.x_of(at), lanes.top, camera.height, 0.0);
        }
        scene.pop_layer();
        if lanes.panel > 0.0
            && let Some(levels) = &self.levels
        {
            scene.push_clip_layer(peniko::Fill::NonZero, window, &Rect::new(0.0, lanes.top, lanes.panel, camera.height));
            for (at, rect, ink, strip) in &self.meter_spots {
                if let Some(level) = levels.get(strip) {
                    paint_meter(scene, *at, (*rect, *ink), level);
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
    fn place(&mut self, lanes: &Lanes, item: &crate::model::Shown, (((row_top, row_height), share), whole): (((f64, f64), f64), bool), camera: &Camera, (device, y0): (Affine, f64), scene: &mut anyrender::Scene, painted: &mut Painted) {
        let (left_s, right_s) = camera.seconds();
        let end = item.start + item.length;
        if end < left_s || item.start > right_s {
            return;
        }
        let (x0, x1) = (camera.x_of(item.start), camera.x_of(end).max(camera.x_of(item.start) + 2.0));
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
        let (top, height) = item.band.filter(|_| !whole).map_or((1.0, row_height - 3.0), |(top, height)| (top * share, height * share));
        let height = height.max(1.0);
        let key = if (from, to) == (x0, x1) { item.key } else { item.key ^ (((from - x0).round() as u64) << 32) ^ ((x1 - to).round() as u64) };
        // What its waveform is drawn from: recorded again when its peaks arrive.
        let key = item.wave.as_ref().map_or(key, |wave| key ^ wave.key().rotate_left(17));
        let at = device * Affine::translate((from.round(), y0 + row_top + top));
        // A whole item whose slots the canvas fills (its waveform): drawn
        // from its page fitted to its size, no layout or recording at a new
        // size, its waveform and name drawn for this frame.
        // A whole item whose slots the canvas fills (its waveform): drawn
        // from its page fitted to its size. Narrower than a few pixels it's
        // recorded at its size (few sizes, laid out once for every item).
        let fits = (from, to) == (x0, x1) && item.fill.is_none() && width >= FIT_MIN_PX;
        let fitted = if fits { self.fitted_item(lanes, item, (width, height), camera.zoom, painted) } else { Fitting::No };
        if fitted == Fitting::Later {
            // No time left this frame to fit it: drawn on a later frame (the
            // window never waits on a whole screen of fits at once).
            painted.pending += 1;
            return;
        }
        if let Fitting::Yes(fitted) = fitted {
            let font = lanes.pages.theme_of(item.page).map(|theme| theme.font().clone()).unwrap_or_default();
            let mut canvas = frame::theme::runtime::AnyRender(&mut *scene);
            let inputs = inputs_of(item, (width, height), camera.zoom);
            let waves = &self.waves;
            // Drawn with its own name where the page is shared by items alike.
            let rename = (item.look.is_some() && !item.name.is_empty()).then(|| (STAND_IN, &*item.name));
            // Its waveform in its slot, in its place among the page's drawing.
            fitted.page.replay_inputs(&mut canvas, at, &inputs, &font, rename, &mut |canvas, n| {
                let (Some(wave), Some((name, rect, ink))) = (&item.wave, fitted.slots.get(n)) else { return };
                if name != "peaks" {
                    return;
                }
                let rect = kurbo::Rect::new(value_at(&rect[0], &inputs), value_at(&rect[1], &inputs), value_at(&rect[2], &inputs), value_at(&rect[3], &inputs));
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
            let values = item.values.clone().num("item.fade_in", item.fades.0 * camera.zoom).num("item.fade_out", item.fades.1 * camera.zoom);
            // Its waveform from what's kept of it, the part this recording
            // shows (from where it's cut) at this zoom; its other slots its own.
            let fill: Option<Fill> = match &item.wave {
                Some(wave) => {
                    let (wave, waves, own) = (wave.clone(), self.waves.clone(), item.fill.clone());
                    let (cut, zoom) = ((from - x0) / camera.zoom.max(f64::EPSILON), camera.zoom);
                    Some(Rc::new(move |canvas: &mut dyn theme::pages::Canvas, slot: &theme::pages::SlotAt<'_>| {
                        if slot.name == "peaks" {
                            waves.borrow_mut().draw(&*wave, canvas, slot, (cut, zoom));
                        } else if let Some(own) = &own {
                            own(canvas, slot);
                        }
                    }))
                }
                None => item.fill.clone(),
            };
            self.recorded(lanes, key, item.page, (width, height), &values, fill.as_ref(), painted)
        };
        scene.append_shared(&recorded, at);
        painted.placed += 1;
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
        let held = self.scaled.get(&key);
        if let Some(fitted) = held.and_then(|all| all.iter().find(|fitted| fitted.covers(&inputs))) {
            return Fitting::Yes(fitted.clone());
        }
        // The octave the size is in; a fade from half its length up to the
        // widest the item can be in that octave (a fade of none, none):
        // items alike share it, split smaller only where the page bends.
        let (across, down) = (octave(inputs[0]), octave(inputs[1]));
        // (Never longer than the narrowest the item is in that octave: a
        // page draws a fade no longer than its item.)
        // From the power of two at or under its length (items alike share
        // it, and a page's bends sit at round lengths, a 4 px handle).
        let fade = |x: f64| if x <= 0.0 { (0.0, 0.0) } else { (octave(x).0, across.0.max(x)) };
        let mut spans = [across, down, fade(inputs[2]), fade(inputs[3])];
        let unfitted = (key.0, key.1, spans[0].0.to_bits(), spans[1].0.to_bits());
        if self.unfitted.contains(&unfitted) {
            return Fitting::No;
        }
        let out_of_time = self.hurry && self.started.is_some_and(|started| started.elapsed().as_secs_f64() > BUDGET);
        if out_of_time {
            return held.and_then(|all| all.last()).map_or(Fitting::Later, |any| Fitting::Yes(any.clone()));
        }
        // The fades halved first, all the way (a page's bends are most often
        // there: a handle kept off the item's edge), then the size.
        let order = [2usize, 3, 0, 1];
        for _ in 0..24 {
            painted.fitted += 1;
            if let Some(fitted) = fit(lanes, item, spans, &inputs) {
                let fitted = Rc::new(fitted);
                self.scaled.entry(key).or_default().push(fitted.clone());
                return Fitting::Yes(fitted);
            }
            // The page changes inside: the half holding this item's input.
            let halve = |(low, high): (f64, f64), at: f64| {
                let mid = (low + high) / 2.0;
                if at < mid { (low, mid) } else { (mid, high) }
            };
            let splittable = |d: usize| spans[d].1 - spans[d].0 > if d == 1 { 1.0 } else { 2.0 };
            let Some(d) = order.into_iter().find(|d| splittable(*d)) else { break };
            spans[d] = halve(spans[d], inputs[d]);
        }
        self.unfitted.insert(unfitted);
        Fitting::No
    }

    /// `page` at `size`, recorded ([`Painter::recorded`], by `key`), and
    /// the identity; or, past this frame's time to record, its last
    /// recording (by `stand_in`, at any size) and how to stretch it to
    /// `size`, counted pending so the exact one is recorded on a later frame.
    /// `crisp`: recorded at its size whatever the time, never stretched (a
    /// track's head: its buttons and name stay crisp through a rows' zoom).
    #[allow(clippy::too_many_arguments)]
    fn fitted(&mut self, lanes: &Lanes, (key, stand_in): (u64, u64), page: &'static str, size: (f64, f64), values: &theme::pages::Values, fill: Option<&Fill>, (started, crisp): (Instant, bool), painted: &mut Painted) -> (Recorded, Affine) {
        let exact = (key, page, size.0.round() as u32, (size.1 * 4.0).round() as u32);
        if !self.kept.contains_key(&exact)
            && !crisp
            && started.elapsed().as_secs_f64() > BUDGET
            && let Some(((width, height), recorded)) = self.latest.get(&(stand_in, page)).cloned()
        {
            painted.pending += 1;
            return (recorded, Affine::scale_non_uniform(size.0 / width.max(1.0), size.1 / height.max(1.0)));
        }
        let recorded = self.recorded(lanes, key, page, size, values, fill, painted);
        self.latest.insert((stand_in, page), (size, recorded.clone()));
        (recorded, Affine::IDENTITY)
    }

    /// Page `page` at `size` with `values` (`key` naming them), recorded
    /// once.
    #[allow(clippy::too_many_arguments)]
    fn recorded(&mut self, lanes: &Lanes, key: u64, page: &'static str, size: (f64, f64), values: &theme::pages::Values, fill: Option<&Fill>, painted: &mut Painted) -> Recorded {
        let at = (key, page, size.0.round() as u32, (size.1 * 4.0).round() as u32);
        if let Some(recorded) = self.kept.get(&at) {
            return recorded.clone();
        }
        let mut recording = anyrender::Scene::new();
        lanes.pages.paint(page, size, values, &mut frame::theme::runtime::AnyRender(&mut recording), Affine::IDENTITY, lanes.ink, &mut |canvas, slot| {
            if let Some(fill) = fill {
                fill(canvas, slot);
            }
        });
        painted.recorded += 1;
        let recorded = Arc::new(recording.flattened());
        self.kept.insert(at, recorded.clone());
        recorded
    }
}

/// `item`'s page fitted over `spans` of its inputs (width, height, fades
/// in pixels), with a stand-in name when items alike share it: recorded at
/// the spans' low ends, each input moved to its high end in turn, checked
/// in the middle of every span and at `inputs`, its own.
fn fit(lanes: &Lanes, item: &crate::model::Shown, spans: [(f64, f64); 4], inputs: &[f64; 4]) -> Option<Fitted> {
    use frame::render::canvas::{Recording, Scaled};
    type Slots = Vec<(String, kurbo::Rect, peniko::Color)>;
    let shared = item.look.is_some() && !item.name.is_empty();
    let record = |x: &[f64; 4]| -> (Recording, Slots) {
        let mut values = item.values.clone().num("item.fade_in", x[2]).num("item.fade_out", x[3]);
        if shared {
            values = values.text("item.name", STAND_IN);
        }
        let mut recording = Recording::new();
        let mut slots: Slots = Vec::new();
        lanes.pages.paint(item.page, (x[0], x[1]), &values, &mut recording, Affine::IDENTITY, lanes.ink, &mut |canvas, slot| {
            // Its place, for the slot to be drawn into each frame.
            frame::render::canvas::mark_slot(canvas);
            slots.push((slot.name.to_owned(), slot.rect, slot.ink));
        });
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
    if rs.iter().any(|(_, slots)| slots.len() != r0.1.len() || slots.iter().zip(&r0.1).any(|(a, b)| a.0 != b.0)) {
        return None;
    }
    let slots = r0
        .1
        .iter()
        .enumerate()
        .map(|(n, (name, rect, ink))| {
            let edge = |f: fn(&kurbo::Rect) -> f64| -> Inputs {
                let mut lin = [0.0; 5];
                for d in 0..4 {
                    let step = moved[d][d] - base[d];
                    lin[d + 1] = if step.abs() > f64::EPSILON { (f(&rs[d].1[n].1) - f(rect)) / step } else { 0.0 };
                }
                lin[0] = f(rect) - (0..4).map(|d| lin[d + 1] * base[d]).sum::<f64>();
                lin
            };
            (name.clone(), [edge(|r| r.x0), edge(|r| r.y0), edge(|r| r.x1), edge(|r| r.y1)], *ink)
        })
        .collect();
    Some(Fitted { page, slots, spans })
}

/// Which part of the canvas a frame paints.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Both,
    Lanes,
    Panel,
}

/// A meter in its slot at `at`: left over right, each a bar from the
/// slot's bottom as high as its level (0 to 1), in the slot's ink.
fn paint_meter(scene: &mut anyrender::Scene, at: Affine, (rect, ink): (Rect, peniko::Color), (left, right): (f32, f32)) {
    let half = (rect.width() / 2.0).max(1.0);
    for (n, level) in [left, right].into_iter().enumerate() {
        let height = f64::from(level.clamp(0.0, 1.0)) * rect.height();
        if height <= 0.0 {
            continue;
        }
        let x0 = rect.x0 + half * n as f64;
        scene.fill(peniko::Fill::NonZero, at, ink, None, &Rect::new(x0, rect.y1 - height, x0 + half - 0.5, rect.y1));
    }
}

/// How wide a ruler tick's page is laid out: its line and its number.
const TICK_W: f64 = 40.0;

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
fn grid(bars: &[f64], beats: u32, (from, to): (f64, f64), zoom: f64) -> Vec<(f64, bool)> {
    let mut out = Vec::new();
    let first = bars.partition_point(|at| *at < from).saturating_sub(1);
    let length = |i: usize| bars.get(i + 1).map_or_else(|| if i > 0 { bars[i] - bars[i - 1] } else { 2.0 }, |next| next - bars[i]);
    let Some(bar_px) = bars.get(first).map(|_| length(first) * zoom) else { return out };
    if bar_px < 1.0 {
        return out;
    }
    let lined = crate::ruler::bars_between_lines(bar_px);
    let beats = beats.max(1);
    let with_beats = bar_px / f64::from(beats) >= crate::ruler::GRID_BEAT_ROOM;
    for (i, start) in bars.iter().enumerate().skip(first) {
        if *start > to {
            break;
        }
        if i % lined == 0 {
            out.push((*start, true));
        }
        if with_beats {
            out.extend((1..beats).map(|beat| (start + length(i) * f64::from(beat) / f64::from(beats), false)));
        }
    }
    out
}
