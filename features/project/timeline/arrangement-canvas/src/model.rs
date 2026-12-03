//! What the canvas draws, and where the view is.

use std::rc::Rc;

use theme::pages::{Canvas as PageCanvas, Pages, SlotAt, Values};

/// What fills an item page's slots (`%peaks`, `%notes`): painted once, when
/// the item is recorded at a size. Its content is part of the item's `key`.
pub type Fill = Rc<dyn Fn(&mut dyn PageCanvas, &SlotAt<'_>)>;

/// What fills a row's slots with something that moves with time (an
/// envelope's curve across its lane): handed where the view is, so the
/// row, drawn at the view's width, shows the part on screen. A row with one
/// is recorded again each time the view moves.
pub type Follow = Rc<dyn Fn(&mut dyn PageCanvas, &SlotAt<'_>, &Camera)>;

/// A row of the lanes: a track's lane, or an envelope lane.
#[derive(Clone)]
pub struct Row {
    /// Its top and height, pixels, from the first row's top.
    pub top: f64,
    pub height: f64,
    /// The page that draws its ground (`lane.track`, `lane.envelope`).
    pub page: &'static str,
    pub values: Values,
    /// What its drawing depends on besides its size, as a number: two rows
    /// with one key and one size draw the same.
    pub key: u64,
    /// What fills its page's slots (an envelope's curve), if anything.
    pub fill: Option<Fill>,
    /// Its head in the track panel, left of the lanes, when it has one:
    /// the page (`tcp.row`), its fields and what they depend on.
    pub head: Option<Head>,
    /// Bands across it at the view's width, over its ground (a track's
    /// take lanes, each a share of its height).
    pub layers: Vec<Layer>,
    /// What moves with time in its slots (an envelope lane's curve).
    pub follow: Option<Follow>,
    /// Whether its height follows the rows' zoom ([`Camera::rows`]): a
    /// track's row does; an envelope lane keeps its own.
    pub scales: bool,
}

/// A band across a row at the view's width: its top within the row and its
/// height, the page that draws it and its fields.
#[derive(Clone)]
pub struct Layer {
    pub top: f64,
    pub height: f64,
    pub page: &'static str,
    pub values: Values,
    pub key: u64,
}

/// A small page placed at a time on a row (an envelope's point): its
/// centre at `at` seconds across and `down` (0 at the row's top, 1 at its
/// bottom), drawn at `size`.
#[derive(Clone)]
pub struct Dot {
    pub row: usize,
    pub at: f64,
    pub down: f64,
    pub size: (f64, f64),
    pub page: &'static str,
    pub values: Values,
    pub key: u64,
}

/// A row's head in the track panel.
#[derive(Clone)]
pub struct Head {
    pub page: &'static str,
    pub values: Values,
    pub key: u64,
    /// Where its page puts the strip's meter, when it has one.
    pub meter: Option<MeterSlot>,
}

/// A meter in a head: its box in the head, its ink, and whose levels it
/// shows ([`crate::Levels`], by the strip's guid).
#[derive(Clone, Debug, PartialEq)]
pub struct MeterSlot {
    pub rect: kurbo::Rect,
    pub ink: peniko::Color,
    pub strip: String,
}

/// An item on a row.
#[derive(Clone)]
pub struct Shown {
    /// The row it's on, by index.
    pub row: usize,
    /// Where it starts and how long it is, seconds.
    pub start: f64,
    pub length: f64,
    /// The page that draws it (`item.audio`, `item.midi`).
    pub page: &'static str,
    pub values: Values,
    /// Its fades, seconds: handed to its page in pixels at the zoom it's
    /// recorded at (`item.fade_in`, `item.fade_out`).
    pub fades: (f64, f64),
    /// What its drawing depends on besides its size (its fields, what its
    /// slots hold), as a number.
    pub key: u64,
    pub fill: Option<Fill>,
    /// Where in its row it's drawn, its top and height from the row's top
    /// (a comp area on one take lane); none: an item's place, a pixel
    /// below the row's top to three above its bottom.
    pub band: Option<(f64, f64)>,
    /// Its audio, drawn in its page's `%peaks` slot from what the canvas
    /// keeps of it ([`crate::Waves`]): none for an item with no audio, or
    /// whose slot its own fill draws.
    pub wave: Option<Rc<dyn crate::Wave>>,
}

/// Everything on the lanes, in content space: rows down, seconds across.
/// Items are sorted by row, then by start.
#[derive(Clone)]
pub struct Lanes {
    pub pages: Pages,
    /// A slot's ink when its page names none.
    pub ink: peniko::Color,
    pub rows: Vec<Row>,
    pub items: Vec<Shown>,
    /// Spans drawn on the rows under the items (a comp's areas on their
    /// take lanes), sorted as the items are.
    pub under: Vec<Shown>,
    /// Pages placed at a time on a row, over the items (envelope points).
    pub dots: Vec<Dot>,
    /// Where each bar starts, seconds, from the song's first, and its
    /// beats: the grid down the lanes and the ruler's ticks, as dense as
    /// the zoom leaves room for (old Studio's rules, [`crate::ruler`]).
    pub bars: Vec<f64>,
    pub beats_per_bar: u32,
    /// The ruler's height at the top (none: 0), and where the rows start
    /// below it (the ruler and the bands between).
    pub ruler: f64,
    pub top: f64,
    /// The track panel's width, left of the lanes (none: 0): the rows'
    /// heads are drawn there, scrolled down with them, never across.
    pub panel: f64,
    /// What the panel shows under the last row, to the bottom (`tcp.empty`).
    pub foot: Option<Head>,
    /// The bands under the ruler (regions, markers, tempo, key, chords),
    /// what's on them, and the lines their edges drop through the lanes
    /// (old Studio's ruler lanes).
    pub bands: Vec<Band>,
    pub marks: Vec<BandMark>,
    pub drops: Vec<Drop>,
    /// The edit cursor and the time selection, seconds.
    pub edit: Option<f64>,
    pub selection: Option<(f64, f64)>,
    /// The cursors' colours, the look's: the play cursor (where the audio
    /// is), the edit cursor (where you are), and the selection's.
    pub colours: Colours,
}

impl Lanes {
    /// Nothing to draw, in `pages`.
    #[must_use]
    pub fn empty(pages: Pages) -> Lanes {
        Lanes { pages, ink: peniko::Color::WHITE, rows: Vec::new(), items: Vec::new(), under: Vec::new(), dots: Vec::new(), bars: Vec::new(), beats_per_bar: 4, ruler: 0.0, top: 0.0, panel: 0.0, foot: None, bands: Vec::new(), marks: Vec::new(), drops: Vec::new(), edit: None, selection: None, colours: Colours::default() }
    }

    /// The rows' total height.
    #[must_use]
    pub fn height(&self) -> f64 {
        self.rows.last().map_or(0.0, |row| row.top + row.height)
    }

    /// The rows whose span meets `top..bottom`, by index.
    #[must_use]
    pub fn rows_between(&self, top: f64, bottom: f64) -> std::ops::Range<usize> {
        let first = self.rows.partition_point(|row| row.top + row.height <= top);
        let end = self.rows.partition_point(|row| row.top < bottom);
        first..end.max(first)
    }

    /// The items on row `row`, by index into `items`.
    #[must_use]
    pub fn items_on(&self, row: usize) -> std::ops::Range<usize> {
        on_row(&self.items, row)
    }

    /// The spans under the items on row `row`, by index into `under`.
    #[must_use]
    pub fn under_on(&self, row: usize) -> std::ops::Range<usize> {
        on_row(&self.under, row)
    }
}

/// The spans of `shown` (sorted by row) on row `row`.
fn on_row(shown: &[Shown], row: usize) -> std::ops::Range<usize> {
    let first = shown.partition_point(|item| item.row < row);
    let end = shown.partition_point(|item| item.row <= row);
    first..end
}

/// Where the view is: how far it's scrolled and zoomed, and the box the
/// lanes are drawn in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    /// The second at the lanes' left edge.
    pub scroll: f64,
    /// Pixels a second.
    pub zoom: f64,
    /// How far the rows are scrolled down, pixels.
    pub top: f64,
    /// The lanes' box, logical pixels (right of the panel).
    pub width: f64,
    pub height: f64,
    /// How many times taller than laid out the rows that follow the rows'
    /// zoom ([`Row::scales`]) are drawn: 1, as laid out. A rows' zoom moved
    /// since the lanes were laid out is drawn at once ([`Plan`]), until
    /// they're laid out again at the new height.
    pub rows: f64,
}

impl Camera {
    /// The seconds on screen.
    #[must_use]
    pub fn seconds(&self) -> (f64, f64) {
        (self.scroll, self.scroll + self.width / self.zoom.max(f64::EPSILON))
    }

    /// Where second `at` is across the lanes' box.
    #[must_use]
    pub fn x_of(&self, at: f64) -> f64 {
        (at - self.scroll) * self.zoom
    }
}

/// Where each row is drawn: its top and height with the rows that follow
/// the rows' zoom [`Camera::rows`] times as tall as laid out (less the pixel
/// between rows), every row after moved down by as much; what's in a row
/// drawn in the same share of it.
pub struct Plan<'a> {
    rows: &'a [Row],
    spans: Vec<(f64, f64)>,
}

impl<'a> Plan<'a> {
    #[must_use]
    pub fn of(lanes: &'a Lanes, rows: f64) -> Plan<'a> {
        let mut spans = Vec::with_capacity(lanes.rows.len());
        let mut top = lanes.rows.first().map_or(0.0, |row| row.top);
        for (n, row) in lanes.rows.iter().enumerate() {
            let height = if row.scales && rows != 1.0 { ((row.height - 1.0) * rows + 1.0).max(1.0) } else { row.height };
            spans.push((top, height));
            // What lay between this row and the next, kept.
            let gap = lanes.rows.get(n + 1).map_or(0.0, |next| next.top - (row.top + row.height));
            top += height + gap;
        }
        Plan { rows: &lanes.rows, spans }
    }

    /// Row `row`'s top and height, drawn.
    #[must_use]
    pub fn span(&self, row: usize) -> (f64, f64) {
        self.spans[row]
    }

    /// How many times taller row `row` is drawn than laid out.
    #[must_use]
    pub fn share(&self, row: usize) -> f64 {
        self.spans[row].1 / self.rows[row].height.max(f64::EPSILON)
    }

    /// The rows' total height, drawn.
    #[must_use]
    pub fn height(&self) -> f64 {
        self.spans.last().map_or(0.0, |(top, height)| top + height)
    }

    /// The rows drawn across `top..bottom`, by index.
    #[must_use]
    pub fn between(&self, top: f64, bottom: f64) -> std::ops::Range<usize> {
        let first = self.spans.partition_point(|(at, height)| at + height <= top);
        let end = self.spans.partition_point(|(at, _)| *at < bottom);
        first..end.max(first)
    }

    /// Where `y`, laid out (from the first row's top), is drawn: at the
    /// same share of the row it's in.
    #[must_use]
    pub fn y(&self, y: f64) -> f64 {
        let n = self.rows.partition_point(|row| row.top + row.height <= y);
        match (self.rows.get(n), self.spans.get(n)) {
            (Some(row), Some((top, height))) if y >= row.top => top + (y - row.top) * height / row.height.max(f64::EPSILON),
            (Some(row), Some((top, _))) => top - (row.top - y),
            _ => y + self.height() - self.rows.last().map_or(0.0, |row| row.top + row.height),
        }
    }
}

/// The cursors' colours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colours {
    pub play: peniko::Color,
    pub edit: peniko::Color,
    pub selection: peniko::Color,
}

impl Default for Colours {
    /// Old Studio's: the play cursor yellow, the edit cursor and the
    /// selection blue.
    fn default() -> Colours {
        Colours { play: peniko::Color::from_rgba8(0xfa, 0xcc, 0x15, 0xff), edit: peniko::Color::from_rgba8(0x3b, 0x82, 0xf6, 0xff), selection: peniko::Color::from_rgba8(0x3b, 0x82, 0xf6, 0xff) }
    }
}

/// A band under the ruler: its top and height (from the canvas's top), and
/// its fields (`band.label`): its ground drawn by `band` across the lanes,
/// its name by `band.head` in the panel's column.
#[derive(Clone)]
pub struct Band {
    pub top: f64,
    pub height: f64,
    pub values: Values,
    pub key: u64,
}

/// Something on a band: a region (`start` to `end`, drawn as far as it's on
/// screen, named at the left of what shows), or a marker or a chip at
/// `start`, `width` wide.
#[derive(Clone)]
pub struct BandMark {
    pub band: usize,
    pub start: f64,
    /// Pixels after `start` it's drawn (a meter beside its tempo).
    pub nudge: f64,
    pub end: Option<f64>,
    pub width: f64,
    pub page: &'static str,
    pub values: Values,
    pub key: u64,
}

/// A line a region's edge or a marker drops through the lanes, from under
/// its band: where (seconds), its colour, at what strength. Drawn in order
/// (the last over the rest).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drop {
    pub at: f64,
    pub band: usize,
    pub colour: peniko::Color,
}
