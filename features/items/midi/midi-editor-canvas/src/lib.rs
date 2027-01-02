//! The MIDI editor as one painted widget (old Studio's expression editor
//! was a painted roll too; this one is themed in full): its tool bar, keys,
//! ruler, roll, velocity lane and controller lane, every part a page of the
//! look's pack (`editor.*`), painted by Frame into one texture of its own.
//!
//! What's drawn is handed as a [`Sheet`] in the item's own units (ticks
//! across, pitches down) and placed by a [`Camera`] moved between renders
//! ([`Aim`]): a zoom or a scroll paints the next frame from the same sheet,
//! each page recorded once for its fields and its size and culled to the
//! view.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use anyrender::PaintScene as _;
use anyrender::recording::RenderCommand;
use dioxus::prelude::*;
#[cfg(not(target_arch = "wasm32"))]
use dioxus_native_dom::CustomWidgetAttr;
use kurbo::{Affine, Rect};
use theme::pages::{Canvas as Ink, Pages, Values};

/// Where the editor is looked at from: `zoom` pixels a quarter note, rows
/// `row` pixels tall, `left` the tick at the roll's left edge, `top` the
/// pitch (with its fraction) at the roll's top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub zoom: f64,
    pub row: f64,
    pub left: f64,
    pub top: f64,
}

impl Camera {
    /// Where tick `ticks` is across the roll, `tpq` ticks a quarter note.
    #[must_use]
    pub fn x_of(&self, ticks: f64, tpq: f64) -> f64 {
        (ticks - self.left) / tpq * self.zoom
    }

    /// Where pitch `pitch`'s row's top is down the roll.
    #[must_use]
    pub fn y_of(&self, pitch: u8) -> f64 {
        (self.top - f64::from(pitch) - 1.0) * self.row
    }
}

/// The fixed parts' sizes: the keys' width, the tool bar's, the ruler's,
/// and the velocity lane's heights.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sizes {
    pub keys: f64,
    pub bar: f64,
    pub ruler: f64,
    /// Each band's under the ruler.
    pub band: f64,
    pub velocity: f64,
}

/// Which page a tool bar item is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonKind {
    #[default]
    Button,
    Dial,
    /// A colour to take.
    Swatch,
    /// An item open in the editor.
    Item,
}

/// Which page a row's place in the keys is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeyKind {
    #[default]
    Key,
    /// A row with a name of its own.
    Named,
    /// A group's header.
    Group,
}

/// A row: its place in the keys, and its ground across the roll.
#[derive(Clone)]
pub struct Row {
    pub kind: KeyKind,
    /// The key's page's fields, and their number.
    pub key: (Values, u64),
    /// Named however short it is (each C, a name).
    pub always: bool,
    /// The `editor.row` page's fields, and their number.
    pub ground: (Values, u64),
}

/// A tool bar item: where it is across the bar, the top of its row, how
/// wide, and its page's fields: a button's (`button.label`, `button.on`,
/// `button.readout`…) or a dial's (`dial.label`, `dial.value`…).
#[derive(Clone)]
pub struct Button {
    pub x: f64,
    pub row: f64,
    pub width: f64,
    pub kind: ButtonKind,
    pub values: Values,
    pub key: u64,
}

/// What's drawn of a note.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteKind {
    Bar,
    /// A mark where it starts.
    Mark,
    /// Neighbours too narrow to tell apart, in one box as filled as they
    /// fill it (`note.density`).
    Run,
}

/// A note: from `start` to `end` ticks at `pitch` (the row it's on), its page's fields
/// (`note.*`, the name and whether it shows decided when it's placed),
/// where its velocity stem's head is down the velocity lane (0 to 1).
#[derive(Clone)]
pub struct Note {
    pub start: f64,
    pub end: f64,
    pub pitch: u8,
    pub kind: NoteKind,
    /// Another item's, behind this one's: no stem.
    pub ghost: bool,
    /// Its row's name; none: its pitch's.
    pub name: Option<String>,
    pub values: Values,
    pub key: u64,
    pub stem: f64,
}

/// A note someone else has selected: where it's drawn, as [`Note`], and its
/// page's fields (`editor.note.other`).
#[derive(Clone)]
pub struct Held {
    pub start: f64,
    pub end: f64,
    pub pitch: u8,
    pub hit: bool,
    pub values: Values,
}

/// A ruler mark: at `ticks`, a bar's (labelled) or a beat's.
#[derive(Clone)]
pub struct Mark {
    pub ticks: f64,
    pub bar: bool,
    pub label: String,
}

/// A stretch of a band: a chord, a marker or a region.
#[derive(Clone)]
pub struct Stretch {
    pub from: f64,
    pub to: f64,
    /// `band.*`, and their number.
    pub values: Values,
    pub key: u64,
}

/// What of the song is over the roll, a row each.
#[derive(Clone)]
pub enum Band {
    Chords(Vec<Stretch>),
    Markers(Vec<Stretch>),
}

/// A lane shown: its name, how tall it is, its points (at a tick, where
/// down the lane, 0 to 1, and whether it's selected) and the lines between
/// them (from a tick to one, or for good; from down to down).
#[derive(Clone)]
pub struct Lane {
    pub label: String,
    pub height: f64,
    pub points: Vec<(f64, f64, bool)>,
    pub pieces: Vec<(f64, Option<f64>, f64, f64)>,
}

/// Music painted over `(whole, shown)` of the page, at a place.
pub type Music = Rc<dyn Fn(&mut dyn Ink, (Rect, Rect), Affine)>;

/// Bars of the staff drawn as one: from tick to tick, those of them shown,
/// the music itself, and its clef and key where they've scrolled away.
#[derive(Clone)]
pub struct Bars {
    pub whole: (f64, f64),
    pub shown: (f64, f64),
    pub music: Music,
    pub start: Music,
}

/// The staff over the roll: the `editor.staff` page with the music in its
/// `%staff` slot, and a box over each selected note's head (tick-free:
/// left, top, width, height in the slot as drawn at `drawn_at`).
#[derive(Clone)]
pub struct Staff {
    pub height: f64,
    /// `staff.*`, less where the slot starts.
    pub values: Values,
    pub bars: Vec<Bars>,
    /// The camera the heads were placed at.
    pub drawn_at: Camera,
    pub heads: Vec<(f64, f64, f64, f64)>,
}

/// Everything the editor draws, in the item's units.
#[derive(Clone)]
pub struct Sheet {
    pub pages: Pages,
    pub ink: peniko::Color,
    /// Ticks a quarter note.
    pub tpq: f64,
    pub sizes: Sizes,
    pub bar: Vec<Button>,
    /// Every row, the lowest first; whether a key's name shows is decided
    /// by the row's height.
    pub rows: Vec<Row>,
    pub notes: Vec<Note>,
    pub marks: Vec<Mark>,
    pub bands: Vec<Band>,
    pub staff: Option<Staff>,
    /// The keys' rows dimmed from tick to tick, by pitch class (a chord's
    /// other notes).
    pub shades: Vec<(f64, f64, [bool; 12])>,
    /// Where each item shown starts and ends, ticks, and its page's fields.
    pub bounds: Vec<(f64, f64, Values)>,
    /// The grid's step, ticks: lines finer than a beat when far enough apart.
    pub grid: f64,
    /// Where the item's content ends, ticks.
    pub end: f64,
    /// The lanes under the velocities, top first.
    pub lanes: Vec<Lane>,
    /// A box over a lane's points: two corners, a tick and pixels down the lanes.
    pub lane_box: Option<((f64, f64), (f64, f64))>,
    /// Where a tool drawn over the roll has been: ticks, and the pitch line.
    pub trail: Vec<(f64, f64)>,
    /// A marquee being dragged: from tick, to tick, the top pitch and the
    /// bottom one.
    pub marquee: Option<(f64, f64, u8, u8)>,
    /// The notes someone else has selected.
    pub held: Vec<Held>,
    /// Someone else's pointer: at a tick, its page's fields.
    pub pointers: Vec<(f64, Values)>,
    /// The edit cursor: at a tick, on a row.
    pub cursor: Option<(f64, u8)>,
    /// No item to edit: the editor is the `editor.empty` page saying this,
    /// and nothing else.
    pub empty: Option<String>,
}

impl Sheet {
    /// No item to edit: the `editor.empty` page saying `says`.
    #[must_use]
    pub fn saying(pages: Pages, ink: peniko::Color, says: &str) -> Sheet {
        Sheet {
            pages,
            ink,
            tpq: 960.0,
            sizes: Sizes {
                keys: 0.0,
                bar: 0.0,
                ruler: 0.0,
                band: 0.0,
                velocity: 0.0,
            },
            bar: Vec::new(),
            rows: Vec::new(),
            notes: Vec::new(),
            marks: Vec::new(),
            bands: Vec::new(),
            staff: None,
            shades: Vec::new(),
            bounds: Vec::new(),
            grid: 0.0,
            end: 0.0,
            lanes: Vec::new(),
            lane_box: None,
            trail: Vec::new(),
            marquee: None,
            held: Vec::new(),
            pointers: Vec::new(),
            cursor: None,
            empty: Some(says.to_owned()),
        }
    }
}

/// A row of the tool bar, pixels.
const BAR_ROW: f64 = 28.0;
/// How wide a step of a lane's sloped line is, pixels.
const LINE_STEP: f64 = 3.0;
/// How far apart a trail's dots are, pixels.
const TRAIL_STEP: f64 = 5.0;

/// The pages each part is drawn by.
mod accessible;
pub use accessible::accessible;

mod page {
    pub const BAR: &str = "editor.bar";
    pub const BUTTON: &str = "editor.button";
    pub const DIAL: &str = "editor.dial";
    pub const SWATCH: &str = "editor.swatch";
    pub const ITEM: &str = "editor.itemlist";
    pub const STAFF: &str = "editor.staff";
    pub const HEAD: &str = "editor.staff.head";
    pub const CHORDS: &str = "editor.band.chords";
    pub const MARKERS: &str = "editor.band.markers";
    pub const BOUNDS: &str = "editor.item.bounds";
    pub const NAMED: &str = "editor.row.named";
    pub const GROUP: &str = "editor.row.group";
    pub const HIT: &str = "editor.note.hit";
    pub const RUN: &str = "editor.note.density";
    pub const TRAIL: &str = "editor.trail";
    pub const RULER: &str = "editor.ruler";
    pub const TICK: &str = "editor.tick";
    pub const KEYS: &str = "editor.keys";
    pub const KEY: &str = "editor.key";
    pub const ROW: &str = "editor.row";
    pub const GRID: &str = "editor.grid";
    pub const PAST: &str = "editor.past";
    pub const NOTE: &str = "editor.note";
    pub const NOTE_OTHER: &str = "editor.note.other";
    pub const MARQUEE: &str = "editor.marquee";
    pub const POINTER: &str = "editor.pointer";
    pub const CURSOR: &str = "editor.cursor.edit";
    pub const STRIP: &str = "editor.strip";
    pub const STEM: &str = "editor.stem";
    pub const POINT: &str = "editor.point";
    pub const HOLD: &str = "editor.hold";
    pub const EMPTY: &str = "editor.empty";
}

/// The size `page` is drawn at in its pack (its frame's authored size):
/// how tall a tool bar button is, how wide a ruler tick, a stem and a
/// controller point, and the pointer's line. A pack that draws a fatter
/// stem gets a fatter stem, and its hit areas follow (`model::layout`).
#[must_use]
pub fn authored(pages: &Pages, page: &str) -> (f64, f64) {
    pages
        .theme_of(page)
        .and_then(|theme| theme.authored_size(page))
        .unwrap_or((0.0, 0.0))
}

/// The rows of `all` the camera shows in a roll `height` tall, top to bottom.
fn rows<'a>(all: &'a [Row], camera: &'a Camera, height: f64) -> impl Iterator<Item = (u8, &'a Row)> {
    all.iter()
        .enumerate()
        .rev()
        .map(|(line, row)| (line as u8, row))
        .filter(move |(line, _)| {
            let y = camera.y_of(*line);
            y + camera.row >= 0.0 && y <= height
        })
}

/// Dots along `trail`, [`TRAIL_STEP`] apart, where `at` puts them.
fn dots(trail: &[(f64, f64)], at: impl Fn((f64, f64)) -> (f64, f64)) -> Vec<(f64, f64)> {
    let points: Vec<(f64, f64)> = trail.iter().map(|dot| at(*dot)).collect();
    let mut found: Vec<(f64, f64)> = points.first().copied().into_iter().collect();
    for line in points.windows(2) {
        let (dx, dy) = (line[1].0 - line[0].0, line[1].1 - line[0].1);
        let steps = (dx.hypot(dy) / TRAIL_STEP).ceil().clamp(1.0, 2048.0) as u32;
        found.extend((1..=steps).map(|n| {
            let along = f64::from(n) / f64::from(steps);
            (line[0].0 + dx * along, line[0].1 + dy * along)
        }));
    }
    found
}

fn key_of(parts: impl std::hash::Hash) -> u64 {
    use std::hash::Hasher as _;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    parts.hash(&mut hasher);
    hasher.finish()
}

/// A recording, kept by reference.
type Recorded = Arc<Vec<RenderCommand>>;

/// How many recordings the painter keeps before it starts again.
const KEPT: usize = 8_192;

/// The painter's memory between frames: every page instance recorded.
#[derive(Default)]
pub struct Painter {
    kept: HashMap<(u64, &'static str, u32, u32), Recorded>,
    pages: Option<Pages>,
}

/// What a frame did: pages placed, and recorded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Painted {
    pub placed: usize,
    pub recorded: usize,
}

impl Painter {
    #[must_use]
    pub fn new() -> Painter {
        Painter::default()
    }

    /// `sheet` as `camera` sees it in a box `size` logical pixels, at
    /// `scale` device pixels a logical one.
    pub fn paint(&mut self, sheet: &Sheet, camera: &Camera, size: (f64, f64), scale: f64, scene: &mut anyrender::Scene) -> Painted {
        if self.pages.as_ref() != Some(&sheet.pages) {
            self.kept.clear();
            self.pages = Some(sheet.pages.clone());
        }
        if self.kept.len() > KEPT {
            self.kept.clear();
        }
        let mut painted = Painted::default();
        let window = Affine::scale(scale);
        let (width, height) = size;
        let none = Values::new();
        if let Some(says) = &sheet.empty {
            let values = Values::new().text("empty.text", says);
            let recorded = self.recorded(sheet, key_of(says), page::EMPTY, size, &values, &mut painted);
            scene.append_shared(&recorded, window);
            painted.placed += 1;
            return painted;
        }
        let button_h = authored(&sheet.pages, page::BUTTON).1;
        let tick_w = authored(&sheet.pages, page::TICK).0;
        let stem_w = authored(&sheet.pages, page::STEM).0;
        let point = authored(&sheet.pages, page::POINT);
        let s = sheet.sizes;
        let lanes_h = s.velocity + sheet.lanes.iter().map(|lane| lane.height).sum::<f64>();
        let staff_y = s.bar + s.ruler + s.band * sheet.bands.len() as f64;
        let staff_h = sheet.staff.as_ref().map_or(0.0, |staff| staff.height);
        let (roll_x, roll_y) = (s.keys, staff_y + staff_h);
        let (roll_w, roll_h) = ((width - s.keys).max(0.0), (height - roll_y - lanes_h).max(0.0));
        let x_of = |ticks: f64| camera.x_of(ticks, sheet.tpq);
        let (from, to) = (camera.left, camera.left + roll_w * sheet.tpq / camera.zoom.max(f64::EPSILON));
        let mut place = |this: &mut Painter,
                         key: u64,
                         role: &'static str,
                         size: (f64, f64),
                         values: &Values,
                         at: (f64, f64),
                         scene: &mut anyrender::Scene| {
            let recorded = this.recorded(sheet, key, role, size, values, &mut painted);
            scene.append_shared(&recorded, window * Affine::translate(at));
            painted.placed += 1;
        };

        // The ruler: its ground, then a tick a beat (a bar's labelled).
        if s.ruler > 0.0 {
            place(self, 0, page::RULER, (width, s.ruler), &none, (0.0, s.bar), scene);
        }
        scene.push_clip_layer(peniko::Fill::NonZero, window, &Rect::new(roll_x, s.bar, width, s.bar + s.ruler));
        for mark in sheet
            .marks
            .iter()
            .filter(|mark| s.ruler > 0.0 && mark.ticks >= from - sheet.tpq && mark.ticks <= to)
        {
            let values = Values::new()
                .flag("tick.bar", mark.bar)
                .text("tick.label", &mark.label)
                .flag("tick.labelled", mark.bar);
            place(
                self,
                key_of((mark.bar, &mark.label)),
                page::TICK,
                (tick_w, s.ruler),
                &values,
                (roll_x + x_of(mark.ticks).floor(), s.bar),
                scene,
            );
        }
        scene.pop_layer();

        // The song over the roll, a band each: a stretch drawn at its place,
        // one begun off screen with its name still in sight.
        for (n, band) in sheet.bands.iter().enumerate() {
            let y = s.bar + s.ruler + s.band * n as f64;
            place(self, 0, page::RULER, (width, s.band), &none, (0.0, y), scene);
            scene.push_clip_layer(peniko::Fill::NonZero, window, &Rect::new(roll_x, y, width, y + s.band));
            let (role, stretches) = match band {
                Band::Chords(stretches) => (page::CHORDS, stretches),
                Band::Markers(stretches) => (page::MARKERS, stretches),
            };
            for stretch in stretches.iter().filter(|stretch| stretch.to > from && stretch.from < to) {
                let left = x_of(stretch.from).max(0.0).round();
                let w = (x_of(stretch.to).min(roll_w).round() - left).max(1.0);
                place(self, stretch.key, role, (w, s.band), &stretch.values, (roll_x + left, y), scene);
            }
            scene.pop_layer();
        }

        // The staff: its page, the music in its slot; painted from the
        // engraving, as its bars stretch with the zoom.
        if let Some(staff) = &sheet.staff {
            let values = staff.values.clone().num("staff.left", s.keys);
            scene.push_clip_layer(peniko::Fill::NonZero, window, &Rect::new(0.0, staff_y, width, staff_y + staff_h));
            sheet.pages.paint(
                page::STAFF,
                (width, staff_h),
                &values,
                &mut frame::theme::runtime::AnyRender(scene),
                window * Affine::translate((0.0, staff_y)),
                sheet.ink,
                &mut |canvas, slot| {
                    if slot.name != "staff" {
                        return;
                    }
                    let left = slot.rect.x0;
                    let span = |(a, b): (f64, f64)| Rect::new(left + x_of(a), slot.rect.y0, left + x_of(b), slot.rect.y1);
                    for bars in &staff.bars {
                        let shown = span(bars.shown).intersect(slot.rect);
                        if shown.width() > 0.0 {
                            (bars.music)(canvas, (span(bars.whole), shown), slot.at);
                        }
                    }
                    let begun = |bars: &&Bars| x_of(bars.shown.0) < 0.0 && x_of(bars.shown.1) > 0.0;
                    if let Some(bars) = staff.bars.iter().find(begun) {
                        (bars.start)(canvas, (span(bars.whole), slot.rect), slot.at);
                    }
                },
            );
            scene.pop_layer();
            scene.push_clip_layer(peniko::Fill::NonZero, window, &Rect::new(roll_x, staff_y, width, staff_y + staff_h));
            // Placed for the camera of the last render, moved to this one.
            let at = |x: f64| x_of(staff.drawn_at.left + x * sheet.tpq / staff.drawn_at.zoom.max(f64::EPSILON));
            for (x, y, w, h) in &staff.heads {
                let middle = at(x + w / 2.0);
                place(
                    self,
                    0,
                    page::HEAD,
                    (*w, *h),
                    &none,
                    (roll_x + middle - w / 2.0, staff_y + y),
                    scene,
                );
            }
            scene.pop_layer();
        }

        // The keys: their bed, then a key a row, named when there's room.
        scene.push_clip_layer(peniko::Fill::NonZero, window, &Rect::new(0.0, roll_y, roll_x, roll_y + roll_h));
        place(
            self,
            0,
            page::KEYS,
            (s.keys, roll_h),
            &Values::new().flag("key.piano", true),
            (0.0, roll_y),
            scene,
        );
        for (pitch, row) in rows(&sheet.rows, camera, roll_h) {
            let (values, key) = &row.key;
            let labelled = row.always || camera.row >= 14.0;
            place(
                self,
                key ^ u64::from(labelled),
                match row.kind {
                    KeyKind::Key => page::KEY,
                    KeyKind::Named => page::NAMED,
                    KeyKind::Group => page::GROUP,
                },
                (s.keys, camera.row),
                &values.clone().flag("key.labelled", labelled),
                (0.0, roll_y + camera.y_of(pitch)),
                scene,
            );
        }
        scene.pop_layer();

        // The roll: a row a key, the grid, what's past the end, the notes,
        // the marquee, everyone else's pointer.
        scene.push_clip_layer(
            peniko::Fill::NonZero,
            window,
            &Rect::new(roll_x, roll_y, roll_x + roll_w, roll_y + roll_h),
        );
        for (pitch, row) in rows(&sheet.rows, camera, roll_h) {
            place(
                self,
                row.ground.1,
                page::ROW,
                (roll_w, camera.row),
                &row.ground.0,
                (roll_x, roll_y + camera.y_of(pitch)),
                scene,
            );
        }
        for (start, end, off) in sheet.shades.iter().filter(|(start, end, _)| *end > from && *start < to) {
            let left = x_of(*start).max(0.0).round();
            let w = (x_of(*end).min(roll_w).round() - left).max(1.0);
            let dims = |pitch: u8, row: &Row| row.kind == KeyKind::Key && off[usize::from(pitch % 12)];
            for (pitch, row) in rows(&sheet.rows, camera, roll_h).filter(|(pitch, row)| dims(*pitch, row)) {
                place(
                    self,
                    key_of((row.ground.1, "dimmed")),
                    page::ROW,
                    (w, camera.row),
                    &row.ground.0.clone().flag("roll.outside", true),
                    (roll_x + left, roll_y + camera.y_of(pitch)),
                    scene,
                );
            }
        }
        let grid_px = camera.zoom * sheet.grid / sheet.tpq;
        if grid_px >= 8.0 && sheet.grid > 0.0 {
            let mut at = (from / sheet.grid).floor() * sheet.grid;
            let fine = Values::new().num("grid.kind", 0.0);
            while at <= to {
                if at >= from {
                    place(
                        self,
                        0,
                        page::GRID,
                        (1.0, roll_h),
                        &fine,
                        (roll_x + x_of(at).floor(), roll_y),
                        scene,
                    );
                }
                at += sheet.grid;
            }
        }
        for mark in sheet.marks.iter().filter(|mark| mark.ticks >= from && mark.ticks <= to) {
            let kind = if mark.bar { 2.0 } else { 1.0 };
            place(
                self,
                kind as u64,
                page::GRID,
                (1.0, roll_h),
                &Values::new().num("grid.kind", kind),
                (roll_x + x_of(mark.ticks).floor(), roll_y),
                scene,
            );
        }
        let end = x_of(sheet.end);
        if end < roll_w {
            let left = end.max(0.0);
            place(
                self,
                0,
                page::PAST,
                ((roll_w - left).ceil(), roll_h),
                &none,
                (roll_x + left, roll_y),
                scene,
            );
        }
        for (start, end, values) in sheet.bounds.iter().filter(|(start, end, _)| *end >= from && *start <= to) {
            // Its ends off screen stay off screen, however long it is.
            let (x0, x1) = (x_of(*start).max(-8.0).round(), x_of(*end).min(roll_w + 8.0).round());
            place(
                self,
                key_of(values.key()),
                page::BOUNDS,
                ((x1 - x0).max(1.0), roll_h),
                values,
                (roll_x + x0, roll_y),
                scene,
            );
        }
        for note in sheet.notes.iter().filter(|note| note.end >= from && note.start <= to) {
            let y = camera.y_of(note.pitch);
            if y + camera.row < 0.0 || y > roll_h {
                continue;
            }
            let (x0, x1) = (x_of(note.start), x_of(note.end));
            let h = (camera.row - 1.0).max(1.0);
            if note.kind == NoteKind::Mark {
                let at = (roll_x + (x0 - h / 2.0).round(), roll_y + y);
                place(self, note.key, page::HIT, (h, h), &note.values, at, scene);
                continue;
            }
            let w = (x1 - x0).max(2.0).round();
            if note.kind == NoteKind::Run {
                let at = (roll_x + x0.round(), roll_y + y);
                place(self, note.key, page::RUN, (w, h), &note.values, at, scene);
                continue;
            }
            let labelled = w >= 22.0 && camera.row >= 9.0;
            let values = note.values.clone().flag("note.labelled", labelled);
            // A pixel short of its row: rows apart.
            place(
                self,
                note.key ^ u64::from(labelled),
                page::NOTE,
                (w, h),
                &values,
                (roll_x + x0.round(), roll_y + y),
                scene,
            );
        }
        for held in &sheet.held {
            let y = camera.y_of(held.pitch);
            if held.end < from || held.start > to || y + camera.row < 0.0 || y > roll_h {
                continue;
            }
            let (x0, x1) = (x_of(held.start), x_of(held.end));
            let h = (camera.row - 1.0).max(1.0);
            let (left, w) = if held.hit {
                (x0 - h / 2.0, h)
            } else {
                (x0, (x1 - x0).max(2.0).round())
            };
            place(
                self,
                key_of(held.values.key()),
                page::NOTE_OTHER,
                (w, h),
                &held.values,
                (roll_x + left.round(), roll_y + y),
                scene,
            );
        }
        for (x, y) in dots(&sheet.trail, |(ticks, line)| (x_of(ticks), (camera.top - line) * camera.row)) {
            let dot = authored(&sheet.pages, page::TRAIL);
            let at = (roll_x + x - dot.0 / 2.0, roll_y + y - dot.1 / 2.0);
            place(self, 0, page::TRAIL, dot, &none, at, scene);
        }
        if let Some((t0, t1, top, bottom)) = sheet.marquee {
            let (x0, x1) = (x_of(t0.min(t1)), x_of(t0.max(t1)));
            let (y0, y1) = (camera.y_of(top), camera.y_of(bottom) + camera.row);
            place(
                self,
                0,
                page::MARQUEE,
                ((x1 - x0).max(1.0).round(), (y1 - y0).max(1.0).round()),
                &none,
                (roll_x + x0, roll_y + y0),
                scene,
            );
        }
        for (at, values) in &sheet.pointers {
            let x = x_of(*at);
            let w = authored(&sheet.pages, page::POINTER).0;
            place(
                self,
                key_of(values.key()),
                page::POINTER,
                (w, roll_h),
                values,
                (roll_x + x, roll_y),
                scene,
            );
        }
        if let Some((at, row)) = sheet.cursor {
            let values = Values::new().num("cursor.row", camera.y_of(row)).num("cursor.tall", camera.row);
            place(
                self,
                key_of(values.key()),
                page::CURSOR,
                (authored(&sheet.pages, page::CURSOR).0, roll_h),
                &values,
                (roll_x + x_of(at).round(), roll_y),
                scene,
            );
        }
        scene.pop_layer();

        // The velocity lane: a stem a note on screen.
        let velocity_y = roll_y + roll_h;
        if s.velocity > 0.0 {
            place(
                self,
                1,
                page::STRIP,
                (width, s.velocity),
                &Values::new().text("strip.label", "Velocity"),
                (0.0, velocity_y),
                scene,
            );
        }
        scene.push_clip_layer(
            peniko::Fill::NonZero,
            window,
            &Rect::new(roll_x, velocity_y, roll_x + roll_w, velocity_y + s.velocity),
        );
        for note in sheet
            .notes
            .iter()
            .filter(|note| s.velocity > 0.0 && !note.ghost && note.start >= from - sheet.tpq && note.start <= to)
        {
            let top = (note.stem * s.velocity).round();
            place(
                self,
                note.key,
                page::STEM,
                (stem_w, (s.velocity - top).max(1.0)),
                &note.values,
                (roll_x + x_of(note.start).round() - (stem_w / 2.0).floor(), velocity_y + top),
                scene,
            );
        }
        scene.pop_layer();

        // The lanes: the lines, then the points on them.
        let lanes_y = velocity_y + s.velocity;
        let mut lane_y = lanes_y;
        for lane in &sheet.lanes {
            place(
                self,
                key_of(&lane.label),
                page::STRIP,
                (width, lane.height),
                &Values::new().text("strip.label", &lane.label),
                (0.0, lane_y),
                scene,
            );
            scene.push_clip_layer(
                peniko::Fill::NonZero,
                window,
                &Rect::new(roll_x, lane_y, roll_x + roll_w, lane_y + lane.height),
            );
            for (from, until, down, to) in &lane.pieces {
                let (x, end) = (x_of(*from), until.map_or(roll_w, &x_of));
                if end < 0.0 || x > roll_w {
                    continue;
                }
                // A line up or down is steps a few pixels wide, each as
                // tall as it climbs.
                let steps = if down == to {
                    1
                } else {
                    ((end - x) / LINE_STEP).ceil().clamp(1.0, 512.0) as u32
                };
                for n in 0..steps {
                    let at = |n: u32| f64::from(n) / f64::from(steps);
                    let (a, b) = (at(n), at(n + 1));
                    let (left, right) = (x + (end - x) * a, x + (end - x) * b);
                    let (top, bottom) = {
                        let (one, two) = (down + (to - down) * a, down + (to - down) * b);
                        ((one.min(two) * lane.height).round(), (one.max(two) * lane.height).round())
                    };
                    if right < 0.0 || left > roll_w {
                        continue;
                    }
                    place(
                        self,
                        0,
                        page::HOLD,
                        ((right - left).max(1.0).round(), bottom - top + 1.0),
                        &none,
                        (roll_x + left, lane_y + top),
                        scene,
                    );
                }
            }
            for (at, down, selected) in &lane.points {
                let x = x_of(*at);
                if x < -point.0 || x > roll_w + point.0 {
                    continue;
                }
                place(
                    self,
                    u64::from(*selected),
                    page::POINT,
                    point,
                    &Values::new().flag("point.selected", *selected),
                    (
                        roll_x + x - (point.0 / 2.0).floor(),
                        lane_y + down * lane.height - (point.1 / 2.0).floor(),
                    ),
                    scene,
                );
            }
            scene.pop_layer();
            lane_y += lane.height;
        }
        if let Some(((from, y), (to, end))) = sheet.lane_box {
            let (x0, x1) = (x_of(from.min(to)), x_of(from.max(to)));
            place(
                self,
                0,
                page::MARQUEE,
                ((x1 - x0).max(1.0).round(), (y - end).abs().max(1.0).round()),
                &none,
                (roll_x + x0, lanes_y + y.min(end)),
                scene,
            );
        }

        // The tool bar, and its buttons and readouts: last, as in an item of
        // the arrangement they have no bar and lie over the roll.
        if s.bar > 0.0 {
            place(self, 0, page::BAR, (width, s.bar), &none, (0.0, 0.0), scene);
        }
        for button in &sheet.bar {
            let page = match button.kind {
                ButtonKind::Button => page::BUTTON,
                ButtonKind::Dial => page::DIAL,
                ButtonKind::Swatch => page::SWATCH,
                ButtonKind::Item => page::ITEM,
            };
            place(
                self,
                button.key,
                page,
                (button.width, button_h),
                &button.values,
                (button.x, button.row + (BAR_ROW - button_h) / 2.0),
                scene,
            );
        }
        painted
    }

    fn recorded(
        &mut self,
        sheet: &Sheet,
        key: u64,
        page: &'static str,
        size: (f64, f64),
        values: &Values,
        painted: &mut Painted,
    ) -> Recorded {
        // `key` names what `values` hold: the caller's, worked out once.
        let at = (key, page, size.0.round() as u32, (size.1 * 4.0).round() as u32);
        if let Some(recorded) = self.kept.get(&at) {
            return recorded.clone();
        }
        let mut recording = anyrender::Scene::new();
        sheet.pages.paint(
            page,
            size,
            values,
            &mut frame::theme::runtime::AnyRender(&mut recording),
            Affine::IDENTITY,
            sheet.ink,
            &mut |_, _| {},
        );
        painted.recorded += 1;
        let recorded = Arc::new(recording.flattened());
        self.kept.insert(at, recorded.clone());
        recorded
    }
}

/// Where the editor is, shared with whatever moves it between renders.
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

/// The sheet to draw, shared with whoever builds it: set during its render,
/// read by the widget at its next paint.
#[derive(Clone, Default)]
pub struct Shown(Rc<RefCell<Option<Rc<Sheet>>>>);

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

    pub fn set(&self, sheet: Rc<Sheet>) {
        *self.0.borrow_mut() = Some(sheet);
    }
}

/// What the editor's canvas costs, measured on every frame: whoever
/// reports for the window takes an [`EditorReport`] about once a second.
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

/// The editor's frames over a stretch of time.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct EditorReport {
    pub reused: u32,
    pub painted: u32,
    pub paint_ms: f64,
    pub paint_max_ms: f64,
    pub recorded: u64,
}

impl Meter {
    #[must_use]
    pub fn new() -> Meter {
        Meter::default()
    }

    /// What was counted since the last report, and start again.
    #[must_use]
    pub fn report(&self) -> EditorReport {
        let mut counts = std::mem::take(&mut *self.0.borrow_mut());
        counts.paint_ms.sort_by(f64::total_cmp);
        let painted = counts.paint_ms.len();
        EditorReport {
            reused: counts.reused,
            painted: u32::try_from(painted).unwrap_or(u32::MAX),
            paint_ms: counts.paint_ms.get(painted / 2).copied().unwrap_or(0.0),
            paint_max_ms: counts.paint_ms.last().copied().unwrap_or(0.0),
            recorded: counts.recorded,
        }
    }
}

/// How long after the view last moved a frame is asked for at every
/// refresh (the arrangement's, old Studio's "while anything moves").
const KEEP_MOVING: std::time::Duration = std::time::Duration::from_millis(150);

/// A frame painted: what it was drawn from, its size, and the scene. It
/// holds its sheet: known by its address alone, a sheet built where a
/// dropped one was would be taken for it and never drawn.
struct Frame {
    sheet: Rc<Sheet>,
    camera: Camera,
    size: (u32, u32),
    scene: anyrender::Scene,
}

impl Frame {
    /// Whether this is `sheet` as `camera` sees it.
    fn shows(&self, sheet: &Rc<Sheet>, camera: &Camera) -> bool {
        Rc::ptr_eq(&self.sheet, sheet) && self.camera == *camera
    }
}

/// Who a widget tells that its size changed (set by its component).
type Told = Rc<RefCell<Option<Rc<dyn Fn()>>>>;

struct Widget {
    sheet: Rc<RefCell<Option<Rc<Sheet>>>>,
    aim: Aim,
    meter: Option<Meter>,
    painter: Painter,
    kept: Option<Frame>,
    size: Rc<Cell<(f64, f64)>>,
    resized: Told,
    moved: Option<web_time::Instant>,
}

impl blitz_dom::Widget for Widget {
    fn accessible_children(&self) -> Vec<blitz_dom::AccessibleChild> {
        let sheet = self.sheet.borrow().clone();
        sheet
            .zip(self.aim.get())
            .map_or_else(Vec::new, |(sheet, camera)| accessible::accessible(&sheet, &camera, self.size.get()))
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
        let Some(sheet) = self.sheet.borrow().clone() else {
            return anyrender::Scene::new();
        };
        let Some(camera) = self.aim.get() else {
            return anyrender::Scene::new();
        };
        if let Some(kept) = &self.kept
            && kept.shows(&sheet, &camera)
            && kept.size == (width, height)
        {
            if let Some(meter) = &self.meter {
                meter.0.borrow_mut().reused += 1;
            }
            return kept.scene.clone();
        }
        if self.kept.as_ref().is_none_or(|kept| kept.camera != camera) {
            self.moved = Some(web_time::Instant::now());
        }
        let mut scene = anyrender::Scene::new();
        let started = web_time::Instant::now();
        let painted = self.painter.paint(&sheet, &camera, logical, scale, &mut scene);
        if let Some(meter) = &self.meter {
            let mut counts = meter.0.borrow_mut();
            counts.paint_ms.push(started.elapsed().as_secs_f64() * 1e3);
            counts.recorded += painted.recorded as u64;
        }
        self.kept = Some(Frame {
            sheet,
            camera,
            size: (width, height),
            scene: scene.clone(),
        });
        scene
    }

    fn needs_redraw(&self) -> bool {
        let sheet = self.sheet.borrow();
        self.moved.is_some_and(|at| at.elapsed() < KEEP_MOVING)
            || self.kept.as_ref().is_some_and(|kept| {
                let camera = self.aim.get().unwrap_or(kept.camera);
                sheet.as_ref().is_none_or(|sheet| !kept.shows(sheet, &camera))
            })
    }
}

/// The editor `sheet` holds, painted by itself into the box `style` gives
/// it, as `aim` says it's looked at. `onsize` is told the size layout gave
/// it.
#[component]
pub fn Canvas(
    sheet: Shown,
    aim: Aim,
    #[props(default)] meter: Option<Meter>,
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
    #[cfg(not(target_arch = "wasm32"))]
    let widget = use_hook({
        let (shared, aim, meter, size, resized) = (sheet.0.clone(), aim.clone(), meter.clone(), size.clone(), resized.clone());
        move || {
            CustomWidgetAttr::new(fts_audio_ui::widget::Rasterized::new(Widget {
                sheet: shared,
                aim,
                meter,
                painter: Painter::new(),
                kept: None,
                size,
                resized,
                moved: None,
            }))
        }
    });
    // In a browser, in a canvas of its own (`web_canvas`), painted on the CPU.
    #[cfg(target_arch = "wasm32")]
    let widget = use_hook({
        let (shared, aim, meter, size, resized) = (sheet.0.clone(), aim.clone(), meter.clone(), size.clone(), resized.clone());
        move || {
            web_canvas::Hosted::new(Widget {
                sheet: shared,
                aim,
                meter,
                painter: Painter::new(),
                kept: None,
                size,
                resized,
                moved: None,
            })
        }
    });
    #[cfg(target_arch = "wasm32")]
    return rsx! {
        web_canvas::WidgetCanvas { widget, style: "display:block; pointer-events:none; {style}" }
    };
    #[cfg(not(target_arch = "wasm32"))]
    rsx! {
        object {
            "data-editor-canvas": "",
            data: widget,
            style: "display:block; pointer-events:none; {style}",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet(notes: usize) -> Sheet {
        let note = |n: usize| {
            let values = Values::new()
                .color("note.color", theme::Color::rgb(200, 80, 80))
                .num("note.velocity", 0.8)
                .flag("note.selected", false)
                .flag("note.muted", false)
                .text("note.label", "C4");
            Note {
                start: n as f64 * 960.0,
                end: n as f64 * 960.0 + 480.0,
                pitch: 60 + (n % 12) as u8,
                kind: NoteKind::Bar,
                ghost: false,
                name: None,
                key: key_of(values.key()),
                values,
                stem: 0.2,
            }
        };
        let black = |pitch: u8| matches!(pitch % 12, 1 | 3 | 6 | 8 | 10);
        let row = |pitch: u8| Row {
            kind: KeyKind::Key,
            key: (
                Values::new()
                    .flag("key.black", black(pitch))
                    .flag("key.piano", true)
                    .text("key.label", "C"),
                u64::from(pitch) << 1,
            ),
            always: pitch.is_multiple_of(12),
            ground: (Values::new().flag("roll.black", black(pitch)), u64::from(pitch % 12)),
        };
        Sheet {
            pages: Pages::fts(),
            ink: peniko::Color::WHITE,
            tpq: 960.0,
            sizes: Sizes {
                keys: 56.0,
                bar: 28.0,
                ruler: 24.0,
                band: 16.0,
                velocity: 64.0,
            },
            bar: Vec::new(),
            rows: (0..=127).map(row).collect(),
            notes: (0..notes).map(note).collect(),
            marks: (0..100)
                .map(|n| Mark {
                    ticks: n as f64 * 960.0,
                    bar: n % 4 == 0,
                    label: format!("{}", n / 4 + 1),
                })
                .collect(),
            bands: Vec::new(),
            staff: None,
            shades: Vec::new(),
            bounds: Vec::new(),
            grid: 240.0,
            end: notes as f64 * 960.0,
            lanes: Vec::new(),
            lane_box: None,
            trail: Vec::new(),
            marquee: None,
            held: Vec::new(),
            pointers: Vec::new(),
            cursor: None,
            empty: None,
        }
    }

    #[test]
    fn a_scroll_draws_the_notes_it_shows_and_records_only_what_came_on_screen() {
        let sheet = sheet(400);
        let mut painter = Painter::new();
        let camera = Camera {
            zoom: 80.0,
            row: 12.0,
            left: 0.0,
            top: 84.0,
        };
        let first = painter.paint(&sheet, &camera, (1280.0, 760.0), 1.0, &mut anyrender::Scene::new());
        let again = painter.paint(&sheet, &camera, (1280.0, 760.0), 1.0, &mut anyrender::Scene::new());
        assert_eq!(again.recorded, 0, "the same view records nothing");
        assert!(first.placed < 400, "only what's on screen is placed: {first:?}");
        let scrolled = painter.paint(
            &sheet,
            &Camera {
                left: 960.0 * 4.0,
                ..camera
            },
            (1280.0, 760.0),
            1.0,
            &mut anyrender::Scene::new(),
        );
        assert!(scrolled.recorded <= 6, "a bar along, little is new: {scrolled:?}");
    }

    /// Allocators hand a dropped sheet's place to the next one.
    #[test]
    fn a_sheet_built_after_another_was_dropped_is_never_taken_for_it() {
        let camera = Camera {
            zoom: 80.0,
            row: 12.0,
            left: 0.0,
            top: 84.0,
        };
        let shown = Shown::new();
        shown.set(Rc::new(sheet(1)));
        for _ in 0..64 {
            let drawn = shown.0.borrow().clone().expect("a sheet");
            let kept = Frame {
                sheet: drawn.clone(),
                camera,
                size: (1280, 760),
                scene: anyrender::Scene::new(),
            };
            assert!(kept.shows(&drawn, &camera));
            drop(drawn);
            shown.set(Rc::new(sheet(1)));
            let next = shown.0.borrow().clone().expect("a sheet");
            assert!(!kept.shows(&next, &camera), "a new sheet is drawn afresh");
        }
    }

    /// A client reads each note on screen by its pitch and place, its
    /// velocity as its value, where it is drawn in the roll, and nothing
    /// off screen.
    #[test]
    fn a_note_is_named_where_it_is_drawn() {
        let sheet = sheet(40);
        let camera = Camera {
            zoom: 80.0,
            row: 12.0,
            left: 0.0,
            top: 84.0,
        };
        let shown = accessible(&sheet, &camera, (1280.0, 760.0));
        assert!(shown.len() < 40, "only what's on screen: {}", shown.len());
        let first = &shown[0];
        assert_eq!(first.label, "C4, bar 1 beat 1");
        assert_eq!(first.value.as_deref(), Some("velocity 102"));
        assert_eq!(first.selected, Some(false));
        assert_eq!(first.role, "gridcell");
        // Tick 0 at the keys' edge; pitch 60 is 23 rows under the top.
        let y = 28.0 + 24.0 + (84.0 - 60.0 - 1.0) * 12.0;
        assert_eq!(
            (first.bounds.x, first.bounds.y, first.bounds.width, first.bounds.height),
            (56.0, y, 40.0, 11.0)
        );
        assert_eq!(shown[1].label, "C#4, bar 1 beat 2");
        assert_eq!(shown[5].label, "F4, bar 2 beat 2");
    }

    /// A note played twice at once is one key here: a client still takes the
    /// page and reaches both.
    #[test]
    fn a_doubled_note_is_read_twice() {
        let mut sheet = sheet(4);
        let doubled = sheet.notes[0].clone();
        sheet.notes.insert(1, doubled);
        let camera = Camera {
            zoom: 80.0,
            row: 12.0,
            left: 0.0,
            top: 84.0,
        };
        let read = read_by_a_client(accessible(&sheet, &camera, (1280.0, 760.0)));
        let both = read.iter().filter(|label| *label == "C4, bar 1 beat 1").count();
        assert_eq!(both, 2, "{read:?}");
    }

    /// A page that draws `children`, read as a platform's adapter reads it
    /// (it panics on a tree that isn't one): the labels a client reaches.
    fn read_by_a_client(children: Vec<blitz_dom::AccessibleChild>) -> Vec<String> {
        struct Draws(Vec<blitz_dom::AccessibleChild>);
        impl blitz_dom::Widget for Draws {
            fn accessible_children(&self) -> Vec<blitz_dom::AccessibleChild> {
                self.0.clone()
            }
        }
        let mut document = blitz_dom::BaseDocument::new(blitz_dom::DocumentConfig::default());
        let root = document.root_node().id;
        let mut edit = document.mutate();
        let shown = || blitz_dom::Attribute {
            name: blitz_dom::qual_name!("style"),
            value: "display:block".into(),
        };
        let html = edit.create_element(blitz_dom::qual_name!("html"), vec![shown()]);
        let canvas = edit.create_element(blitz_dom::qual_name!("div"), vec![shown()]);
        edit.append_children(html, &[canvas]);
        edit.append_children(root, &[html]);
        drop(edit);
        document.resolve(0.0);
        document.set_custom_widget(canvas, Box::new(Draws(children)));
        let tree = accesskit_consumer::Tree::new(document.build_accessibility_tree(), true);
        let mut labels = Vec::new();
        let mut left = vec![tree.state().root()];
        while let Some(node) = left.pop() {
            left.extend(node.children());
            labels.extend(node.label());
        }
        labels
    }

    #[test]
    fn the_sizes_of_its_parts_are_the_pack_s() {
        let pages = Pages::fts();
        assert_eq!(authored(&pages, page::STEM), (7.0, 64.0), "FTS's stem");
        assert_eq!(authored(&pages, page::POINT), (7.0, 7.0));
        assert_eq!(authored(&pages, page::TICK).0, 60.0);
        assert_eq!(authored(&pages, page::BUTTON).1, 20.0);
        assert_eq!(
            authored(&pages, "editor.nothing-like-it"),
            (0.0, 0.0),
            "a page no pack has: nothing drawn"
        );
    }

    #[test]
    fn no_item_is_the_empty_page_alone() {
        let mut empty = sheet(10);
        empty.empty = Some("Select a MIDI item to edit it here.".into());
        let painted = Painter::new().paint(
            &empty,
            &Camera {
                zoom: 80.0,
                row: 12.0,
                left: 0.0,
                top: 84.0,
            },
            (800.0, 400.0),
            1.0,
            &mut anyrender::Scene::new(),
        );
        assert_eq!(painted, Painted { placed: 1, recorded: 1 });
    }
}
