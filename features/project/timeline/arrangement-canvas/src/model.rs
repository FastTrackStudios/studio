//! What the canvas draws, and where the view is.

use std::sync::Arc;

pub type ItemOverlay = Arc<dyn Fn(&mut dyn PageCanvas, kurbo::Affine, kurbo::Rect, &Camera) + Send + Sync>;

use theme::pages::{Canvas as PageCanvas, Pages, SlotAt, Values};

/// What fills an item page's slots (`%peaks`, `%notes`): painted once, when
/// the item is recorded at a size. Its content is part of the item's `key`.
/// Shared with the threads that record chunks of rows ([`crate::Lanes`] is
/// sent to them), so it's `Send + Sync`.
pub type Fill = Arc<dyn Fn(&mut dyn PageCanvas, &SlotAt<'_>) + Send + Sync>;

/// What fills a page's slots while it's recorded, on one thread: a
/// [`Fill`], or one the painter makes for the moment.
pub type Paints = dyn Fn(&mut dyn PageCanvas, &SlotAt<'_>);

/// What fills a row's slots with something that moves with time (an
/// envelope's curve across its lane): handed where the view is, so the
/// row, drawn at the view's width, shows the part on screen. A row with one
/// is recorded again each time the view moves.
pub type Follow = Arc<dyn Fn(&mut dyn PageCanvas, &SlotAt<'_>, &Camera) + Send + Sync>;

/// What fills an item's slot when it depends on the zoom and is made off
/// the window thread (a MIDI item engraved as a staff, #1139): asked each
/// time the item is placed, with the whole item's span at the zoom drawn,
/// so it draws the part on screen at the size it's drawn. While what it
/// draws at this size isn't ready it draws a stand-in and says so: the
/// frame is drawn again until it is.
pub trait Detail: Send + Sync {
    /// The slot it fills (`staff`).
    fn slot(&self) -> &str;

    /// What it draws now, as a number: another once what it was making
    /// arrives, so a recording of the stand-in isn't kept.
    fn key(&self) -> u64;

    /// Slot `slot` painted: `whole` is the item's whole span in the slot's
    /// units (its left at the item's start), `pixels_per_second` the zoom it's
    /// drawn at; `slot.rect` the part drawn. False: a stand-in, drawn again later.
    fn paint(&self, canvas: &mut dyn PageCanvas, slot: &SlotAt<'_>, whole: kurbo::Rect, pixels_per_second: f64) -> bool;

    /// What sounds `at` seconds into the item, drawn `pixels_per_second`
    /// across a slot `height` tall: each box (a notehead) in fractions of
    /// the item's whole span across and of its height down, lit by the
    /// look's `score.playing` page while it plays. None by default.
    fn playing(&self, _at: f64, _pixels_per_second: f64, _height: f64, _out: &mut Vec<kurbo::Rect>) {}

    /// What stays at the view's left edge (`left`, under `at`) once the
    /// item's start has scrolled past it, over the items: `whole` its whole
    /// span there (its slot's height). A staff's clef, key and time. Nothing
    /// by default.
    fn start(&self, _canvas: &mut dyn PageCanvas, _at: (kurbo::Affine, f64), _whole: kurbo::Rect, _pixels_per_second: f64) {}

    /// How many frames a second it's drawn moving at ([`Detail::moving`]),
    /// or none (0, the default): it doesn't move.
    fn moving_fps(&self) -> f64 {
        0.0
    }

    /// It moving, `seconds` into the item, in `rect` (under `at`): a
    /// lighting item's effect on its stage (#1144). Drawn by the canvas's
    /// rule only: on screen, and playing or selected, a few at a time.
    /// False: a stand-in (or nothing) while its frame is made.
    fn moving(&self, _canvas: &mut dyn PageCanvas, _at: kurbo::Affine, _rect: kurbo::Rect, _seconds: f64) -> bool {
        true
    }
}

/// The most items drawn moving at once ([`Detail::moving`], #1144's rule).
pub const MOST_MOVING: usize = 8;

/// The page that lights a note while it sounds (#1139).
pub const PLAYING_PAGE: &str = "score.playing";

/// The caption shown with the panel closed and the playhead handle.
pub const NAME_PAGE: &str = "lane.name";
pub const KNOB_PAGE: &str = "cursor.play.knob";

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
    /// At the left edge of the viewport, independent of horizontal scroll.
    pub label: String,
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

#[derive(Clone)]
pub struct MediaCurve {
    pub row: usize,
    pub ink: peniko::Color,
    pub points: Vec<(f32, f32)>,
}

/// A head's values at a height (pixels), from those it was made with.
pub type AtHeight = Arc<dyn Fn(Values, f64) -> Values + Send + Sync>;

/// A row's head in the track panel.
#[derive(Clone)]
pub struct Head {
    /// Which track control changes under the hand, even without a meter.
    pub strip: Option<String>,
    pub page: &'static str,
    pub values: Values,
    pub key: u64,
    /// Where its page puts the strip's meter, when it has one.
    pub meter: Option<MeterSlot>,
    /// What of it stands by its height (an icon, a number), as the rows'
    /// zoom changes that. None: its page does it all.
    pub at_height: Option<AtHeight>,
}

impl Head {
    /// Its values, drawn `height` tall.
    #[must_use]
    pub fn values_at(&self, height: f64) -> Values {
        match &self.at_height {
            Some(at) => at(self.values.clone(), height),
            None => self.values.clone(),
        }
    }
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
    pub wave: Option<Arc<dyn crate::Wave>>,
    /// What fills its slot by the zoom ([`Detail`]): a MIDI item's staff.
    pub detail: Option<Arc<dyn Detail>>,
    /// What it must share with its neighbours on its row to be drawn with
    /// them as one run when they're narrow ([`Lanes::join_runs`]): items
    /// drawn alike (page, name, colour, selection) share it; none never
    /// joins (an item whose slots its own fill draws).
    pub run: Option<u64>,
    /// Whether it plays: on a row whose take lanes are drawn too thin to
    /// read ([`LANE_MIN_PX`]), only what plays is drawn, the row's whole
    /// height, its band set aside. An item in no lane plays.
    pub plays: bool,
    /// How it looks apart from its name, size and fades, as a number:
    /// items alike share one page fitted to those (a track's slices are
    /// drawn from one), each with its own `name`. None: fitted alone.
    pub look: Option<u64>,
    /// Its name, the `item.name` its page shows.
    pub name: Arc<str>,
    /// The item's guid (a shut folder's span's, `folded:<folder>:<n>`):
    /// what [`crate::Selected`] holds. Empty for what isn't an item (a comp
    /// area).
    pub id: Arc<str>,
}

/// The thinnest a take lane is drawn with its items in it, pixels: thinner,
/// its row shows what plays at its whole height (old Studio's lanes folded;
/// a rows' zoom opens them).
pub const LANE_MIN_PX: f64 = 12.0;

/// How close two items on a row may be and still be one run, seconds (old
/// Studio's `SEAMLESS`): a drum edit's slices touch or cross-fade.
pub const SEAMLESS: f64 = 0.002;

/// How wide a run's items must be on average, pixels, to be drawn one by
/// one: narrower, the run is drawn as one item (old Studio's cut lines
/// showed from 24 px apart).
pub const RUN_PX: f64 = 24.0;

/// Items next to each other on a row drawn as one ([`Lanes::join_runs`]):
/// its items by index into [`Lanes::items`], and the run itself as one item
/// (the first's page and fields, from the first's start to the last's end,
/// its waveform the items' joined).
#[derive(Clone)]
pub struct Run {
    // Monotone bounds within this row, even across overlapping takes and
    // bands whose starts go back to zero. Kept with the shared runs.
    latest_end: f64,
    earliest_start: f64,
    pub items: std::ops::Range<usize>,
    pub shown: Shown,
}

/// Everything on the lanes, in content space: rows down, seconds across.
/// Items are sorted by row, then by start.
#[derive(Clone)]
pub struct Lanes {
    /// Paint on top of the item in its actual lane, even when items join in a run.
    pub overlays: std::collections::HashMap<Arc<str>, ItemOverlay>,
    pub pages: Pages,
    /// A slot's ink when its page names none.
    pub ink: peniko::Color,
    pub rows: Vec<Row>,
    /// Shared by reference: lanes built again for a change to their rows
    /// alone (a track soloed) keep the items and runs they had.
    pub items: Arc<Vec<Shown>>,
    /// The items as runs, in order: every item is in one, most alone
    /// ([`Lanes::join_runs`]; none until it's called: each item is drawn).
    pub runs: Arc<Vec<Run>>,
    /// Spans drawn on the rows under the items (a comp's areas on their
    /// take lanes), sorted as the items are.
    pub under: Vec<Shown>,
    /// Pages placed at a time on a row, over the items (envelope points).
    pub dots: Vec<Dot>,
    /// Envelopes folded onto media, painted over waveforms, below the dots.
    pub curves: Vec<MediaCurve>,
    /// Where each bar starts, seconds, from the song's first, and its
    /// beats: the grid down the lanes and the ruler's ticks, as dense as
    /// the zoom leaves room for (old Studio's rules, [`crate::ruler`]).
    pub bars: Vec<f64>,
    /// Each bar's beats (its meter's numerator: six in 6/8), as `bars`;
    /// the last carried on past them.
    pub bar_beats: Vec<u32>,
    pub rulers: timeline::Rulers,
    pub sample_rate: u32,
    /// The ruler's height at the top (none: 0), and where the rows start
    /// below it (the ruler and the bands between).
    pub ruler: f64,
    pub top: f64,
    /// What the ruler row shows besides its ticks: the meter changes, the
    /// loop range, where the project ends (Logic's bar ruler).
    pub ruler_marks: crate::ruler::RulerMarks,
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
    /// Hits on rows (old Studio's hit overlay), in order of row then time.
    pub hits: Arc<Vec<Hit>>,
    pub hit_strips: Vec<HitStrip>,
    /// The track panel is closed. Pin the track names over their lanes.
    pub narrow: bool,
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
        Lanes {
            pages,
            ink: peniko::Color::WHITE,
            rows: Vec::new(),
            items: Arc::new(Vec::new()),
            runs: Arc::new(Vec::new()),
            under: Vec::new(),
            dots: Vec::new(),
            curves: Vec::new(),
            bars: Vec::new(),
            bar_beats: vec![4],
            rulers: Default::default(),
            sample_rate: 48000,
            ruler: 0.0,
            top: 0.0,
            ruler_marks: crate::ruler::RulerMarks::default(),
            panel: 0.0,
            foot: None,
            bands: Vec::new(),
            marks: Vec::new(),
            drops: Vec::new(),
            overlays: Default::default(),
            hits: Arc::default(),
            hit_strips: Vec::new(),
            narrow: false,
            edit: None,
            selection: None,
            colours: Colours::default(),
        }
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

    /// The runs on row `row`, by index into `runs`.
    #[must_use]
    pub fn runs_on(&self, row: usize) -> std::ops::Range<usize> {
        let first = self.runs.partition_point(|run| run.shown.row < row);
        let end = self.runs.partition_point(|run| run.shown.row <= row);
        first..end
    }

    /// Candidates touching the closed time span. A row ordered by both
    /// edges gives an exact slice. Overlaps may leave gaps inside it.
    pub(crate) fn runs_between(&self, row: usize, left: f64, right: f64) -> &[Run] {
        let runs = &self.runs[self.runs_on(row)];
        let first = runs.partition_point(|run| run.latest_end < left);
        let end = runs.partition_point(|run| run.earliest_start <= right);
        &runs[first..end.max(first)]
    }

    /// Join the items (sorted by row, then start) into runs: next to each
    /// other on a row (no more than [`SEAMLESS`] apart, or overlapping),
    /// drawn alike (one [`Shown::run`]) and in the same band. Once, when
    /// the lanes are built: what a zoom draws is chosen from them
    /// (old Studio's `seamless_runs`).
    pub fn join_runs(&mut self) {
        let mut runs: Vec<Run> = Vec::new();
        let mut first = 0;
        while first < self.items.len() {
            let head = &self.items[first];
            let mut end = head.start + head.length;
            let mut last = first + 1;
            while let Some(next) = self.items.get(last) {
                let joins = head.run.is_some()
                    && next.run == head.run
                    && next.row == head.row
                    && next.band == head.band
                    && next.plays == head.plays
                    && next.start <= end + SEAMLESS;
                if !joins {
                    break;
                }
                end = end.max(next.start + next.length);
                last += 1;
            }
            let mut run = self.run_of(first..last, end);
            if let Some(previous) = runs.last().filter(|r| r.shown.row == head.row) {
                run.latest_end = end.max(previous.latest_end);
            }
            runs.push(run);
            first = last;
        }
        for row in runs.chunk_by_mut(|a, b| a.shown.row == b.shown.row) {
            let mut earliest = f64::INFINITY;
            for run in row.iter_mut().rev() {
                earliest = earliest.min(run.shown.start);
                run.earliest_start = earliest;
            }
        }
        self.runs = Arc::new(runs);
    }

    fn run_of(&self, items: std::ops::Range<usize>, end: f64) -> Run {
        let members = &self.items[items.clone()];
        let head = &members[0];
        if members.len() == 1 {
            return Run {
                items,
                shown: head.clone(),
                latest_end: end,
                earliest_start: head.start,
            };
        }
        let tail = &members[members.len() - 1];
        let key = {
            use std::hash::{Hash as _, Hasher as _};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            for member in members {
                (member.key, member.start.to_bits(), member.length.to_bits()).hash(&mut hasher);
            }
            hasher.finish()
        };
        // Its waveform: each item's where it is in the run.
        let waves: Vec<(f64, Arc<dyn crate::Wave>)> = members
            .iter()
            .filter_map(|member| Some((member.start - head.start, member.wave.clone()?)))
            .collect();
        let wave: Option<Arc<dyn crate::Wave>> =
            (!waves.is_empty()).then(|| Arc::new(crate::wave::Joined::new(waves, end - head.start)) as Arc<dyn crate::Wave>);
        let shown = Shown {
            start: head.start,
            length: end - head.start,
            fades: (head.fades.0, tail.fades.1),
            key,
            wave,
            ..head.clone()
        };
        Run {
            items,
            shown,
            latest_end: end,
            earliest_start: head.start,
        }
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
            let height = if row.scales && rows != 1.0 {
                ((row.height - 1.0) * rows + 1.0).max(1.0)
            } else {
                row.height
            };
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
        Colours {
            play: peniko::Color::from_rgba8(0xfa, 0xcc, 0x15, 0xff),
            edit: peniko::Color::from_rgba8(0x3b, 0x82, 0xf6, 0xff),
            selection: peniko::Color::from_rgba8(0x3b, 0x82, 0xf6, 0xff),
        }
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
/// A hit on a row: a drum's stroke where it plays now, in the drum's ink;
/// found and not looked at (its flag outlined) or decided; placed by hand
/// (drawn heavier); a ghost (half the row's height).
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    /// Offset and height inside an open row.
    pub band: Option<(f64, f64)>,
    pub quiet: bool,
    pub row: usize,
    pub at: f64,
    pub ink: peniko::Color,
    pub auto: bool,
    pub hand: bool,
    pub quantized: bool,
    pub unsure: bool,
    pub selected: Option<peniko::Color>,
    pub ghost: bool,
    /// How strong it plays, 0 to 1, where that's drawn: a tick across its
    /// line that high.
    pub strength: Option<f64>,
}

/// A zone over the row, or a changed playback rate at its foot.
#[derive(Clone, Debug, PartialEq)]
pub struct HitStrip {
    pub row: usize,
    pub start: f64,
    pub end: f64,
    pub rate: Option<f64>,
    pub warn: bool,
}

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
    /// Drawn only where it meets nothing else on its band (a chord's name
    /// repeated faint where it carries on into a bar: Logic's).
    pub yields: bool,
}

/// Whether each of `marks` is drawn at `zoom` (px a second): all but those
/// that yield ([`BandMark::yields`]) and would meet another mark on their
/// band, one that doesn't yield or one that yields drawn before them.
#[must_use]
pub fn marks_drawn(marks: &[BandMark], zoom: f64) -> Vec<bool> {
    let span = |mark: &BandMark| {
        let left = mark.start * zoom + mark.nudge;
        (left, mark.end.map_or(left + mark.width, |end| end * zoom))
    };
    let meets = |a: (f64, f64), b: (f64, f64)| a.0 < b.1 && b.0 < a.1;
    let mut drawn: Vec<bool> = marks.iter().map(|mark| !mark.yields).collect();
    for (n, mark) in marks.iter().enumerate().filter(|(_, mark)| mark.yields) {
        let here = span(mark);
        drawn[n] = !marks.iter().enumerate().any(|(other, them)| {
            other != n
                && them.band == mark.band
                && them.end.is_none()
                && (!them.yields || drawn[other] && other < n)
                && meets(here, span(them))
        });
    }
    drawn
}

/// The page a marker on the Markers band is drawn with.
pub const MARKER_PAGE: &str = "band.marker";

/// The least a marker is drawn, px: its pole and flag, whatever is near.
const MARKER_LEAST: f64 = 10.0;

/// How wide marker `marks[n]` is drawn at `zoom` (px a second): its own
/// width, ending 4 px before the next marker on its band, so two near one
/// another don't write over each other's names (its page cuts its name
/// short instead); never under its pole and flag. Any other mark: its own.
#[must_use]
pub fn marker_room(marks: &[BandMark], n: usize, zoom: f64) -> f64 {
    let Some(mark) = marks.get(n) else { return 0.0 };
    let left = |them: &BandMark| them.start * zoom + them.nudge;
    // A marker ends before the next marker; a chip (a chord's, a key's)
    // before the next chip on its band that isn't a faint repeat (those give
    // way themselves). A region keeps its span.
    let marker = mark.page == MARKER_PAGE;
    if mark.end.is_some() {
        return mark.width;
    }
    let next = marks
        .iter()
        .filter(|them| {
            them.band == mark.band
                && them.end.is_none()
                && left(them) > left(mark)
                && if marker {
                    them.page == MARKER_PAGE
                } else {
                    them.page != MARKER_PAGE && !them.yields
                }
        })
        .map(left)
        .fold(f64::INFINITY, f64::min);
    let gap = next - left(mark) - if marker { 4.0 } else { 2.0 };
    mark.width.min(gap).max(if marker { MARKER_LEAST } else { 0.0 })
}

#[cfg(test)]
mod marker_room_tests {
    use super::{BandMark, MARKER_PAGE, marker_room};
    use theme::pages::Values;

    fn mark(start: f64, page: &'static str) -> BandMark {
        BandMark {
            band: 1,
            start,
            nudge: 0.0,
            end: None,
            width: 80.0,
            page,
            values: Values::new(),
            key: 0,
            yields: false,
        }
    }

    #[test]
    fn a_chip_ends_before_the_next_chip_on_its_band_but_not_a_faint_repeat() {
        let chip = |start: f64, width: f64, yields: bool| BandMark {
            band: 1,
            start,
            nudge: 0.0,
            end: None,
            width,
            page: "band.chord",
            values: Values::new(),
            key: 0,
            yields,
        };
        // 10 px a second: Am7 at 0 (50 px), Am7/G at 2 s, a faint repeat at 1 s.
        let marks = vec![chip(0.0, 50.0, false), chip(1.0, 40.0, true), chip(2.0, 50.0, false)];
        assert_eq!(marker_room(&marks, 0, 10.0), 18.0, "cut 2 px before Am7/G, not at the repeat");
        assert_eq!(marker_room(&marks, 2, 10.0), 50.0, "nothing after it: its own width");
    }

    #[test]
    fn a_faint_repeat_yields_to_anything_it_would_meet() {
        use super::marks_drawn;
        let chip = |start: f64, width: f64, yields: bool| BandMark {
            band: 2,
            start,
            nudge: 0.0,
            end: None,
            width,
            page: "band.chord",
            values: Values::new(),
            key: 0,
            yields,
        };
        // 10 px a second: a 40 px chord at 0, its repeats at 2 s and 6 s, a
        // chord at 7 s, and a repeat at 4 s next to the one at 2 s.
        let marks = [
            chip(0.0, 40.0, false),
            chip(2.0, 30.0, true),
            chip(4.0, 30.0, true),
            chip(6.0, 30.0, true),
            chip(7.0, 30.0, false),
        ];
        assert_eq!(
            marks_drawn(&marks, 10.0),
            [true, false, true, false, true],
            "the 2 s one meets the chord, the 6 s one the next chord"
        );
        assert_eq!(marks_drawn(&marks, 100.0), [true; 5], "zoomed in, room for all");
    }

    #[test]
    fn a_marker_ends_before_the_next_so_names_never_overlap() {
        let marks = [mark(0.0, MARKER_PAGE), mark(1.0, MARKER_PAGE), mark(10.0, MARKER_PAGE)];
        assert_eq!(marker_room(&marks, 0, 30.0), 26.0, "the next 30 px on: 26 px, its name cut");
        assert_eq!(marker_room(&marks, 1, 30.0), 80.0, "room enough: its own width");
        assert_eq!(marker_room(&marks, 2, 30.0), 80.0, "the last: its own width");
        assert_eq!(marker_room(&marks, 0, 2.0), 10.0, "never under its pole and flag");
    }

    #[test]
    fn only_markers_are_cut() {
        let marks = [mark(0.0, "band.tempo"), mark(0.1, MARKER_PAGE)];
        assert_eq!(marker_room(&marks, 0, 30.0), 80.0);
    }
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

// The lanes go to the threads that record chunks of rows.
const _: () = {
    const fn shared<T: Send + Sync>() {}
    shared::<Lanes>();
};
