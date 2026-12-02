//! What the canvas draws, and where the view is.

use std::rc::Rc;

use theme::pages::{Canvas as PageCanvas, Pages, SlotAt, Values};

/// What fills an item page's slots (`%peaks`, `%notes`): painted once, when
/// the item is recorded at a size. Its content is part of the item's `key`.
pub type Fill = Rc<dyn Fn(&mut dyn PageCanvas, &SlotAt<'_>)>;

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
}

/// A row's head in the track panel.
#[derive(Clone)]
pub struct Head {
    pub page: &'static str,
    pub values: Values,
    pub key: u64,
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
        Lanes { pages, ink: peniko::Color::WHITE, rows: Vec::new(), items: Vec::new(), bars: Vec::new(), beats_per_bar: 4, ruler: 0.0, top: 0.0, panel: 0.0, bands: Vec::new(), marks: Vec::new(), drops: Vec::new(), edit: None, selection: None, colours: Colours::default() }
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
        let first = self.items.partition_point(|item| item.row < row);
        let end = self.items.partition_point(|item| item.row <= row);
        first..end
    }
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
