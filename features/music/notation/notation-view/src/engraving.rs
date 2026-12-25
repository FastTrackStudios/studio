//! The chart engraved for the screen, and what it publishes: each page as
//! SVG (put in the window the way every Frame page is), and the geometry of
//! everything on it (pages, bars, beat slots, chord symbols, the other
//! marks) with stable ids, in the view's pixels.
//!
//! The engraver lays the music out (that is its job, not a theme's: print
//! equals screen); this module only measures what it laid out. Engraved as
//! `just charts` engraves (the master rhythm preset, A4 pages), so the page
//! on screen is the page printed.

use std::hash::{Hash as _, Hasher as _};
use std::sync::OnceLock;
// std's `Instant` panics in a browser; web-time's is std's natively.
use web_time::Instant;

use engraver::export::svg::{SvgExportConfig, SvgSerializer};
use engraver::fonts::ChartFontBundle;
use engraver::layout::chart::lyric_lane::SungWord;
use engraver::layout::chart::select::{Kind, mark_keys, node_at, selectables};
use engraver::layout::chart::{ChartLayoutConfig, ChartLayoutEngine, ChartLayoutResult, LayoutMode};
use engraver::scene::metadata_keys;
use engraver::style::MStyle;
use keyflow_lang::edit::{ChordBar, Pos, Slot};

use tool::{Anchor, Geometry, Rect, Value};

/// CSS pixels per point at 100%: pages are laid out in points.
pub const SCALE: f64 = 96.0 / 72.0;

/// The zoom that fits a page `page_pt` points wide in `width` pixels (with
/// a margin each side), never above 100%.
pub fn fit_width(width: f64, page_pt: f64) -> f64 {
    ((width - 2.0 * FIT_MARGIN) / (page_pt * SCALE)).clamp(0.2, 1.0)
}

/// The margin either side of a page fitted to a width, pixels.
pub const FIT_MARGIN: f64 = 16.0;

/// The margin round a page in its view, pixels.
pub const VIEW_MARGIN: f64 = 16.0;

/// The margin round a reflowed column in its view, pixels: a hairline of
/// the ground, for on a phone every pixel of width is the music's.
pub const COLUMN_MARGIN: f64 = 4.0;

/// An A4 page's width, points: what [`fit_width`] fits before engraving.
pub const A4_WIDTH: f64 = 595.0;

/// The narrowest a reflowed chart is laid out, points: narrower, its
/// print-sized header and symbols wouldn't fit; it is fitted down instead.
pub const READING_WIDTH: f64 = 460.0;

/// How narrow a phone's column is laid out, points, where the music leaves
/// room for it: narrower is a larger staff. The first at which every line
/// still starts at the bar it starts at in [`READING_WIDTH`].
const CLOSE_WIDTHS: [f64; 2] = [360.0, 410.0];

/// How far past its column a line may hang, for the whole to be made that
/// much smaller: a long word at an end.
const OVERHANG: f64 = 1.03;

/// The smallest a printed page is shown before the chart is laid out at
/// the room's own width instead (a phone, a tablet in portrait).
pub const SMALLEST_PAGE: f64 = 0.75;

/// The gap between a paged column's pages, pixels.
pub const COLUMN_GAP: f64 = 8.0;

/// How much of the next page shows under a paged column's page, pixels: its
/// first line of music.
pub const NEXT_PAGE_SHOWS: f64 = 56.0;

/// The shortest a column's page is, points: a line and its heading.
const SHORTEST_PAGE: f64 = 120.0;

/// The least of the music a column's page holds, points of the print: the
/// title and the first line, or three lines. A view too short for that (a
/// phone on its side) is laid out wider, and shown that much smaller: about
/// the size the phone shows it upright.
const PAGE_HOLDS: f64 = 260.0;

/// How a chart is laid out for the room it has.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Room {
    /// The printed page (A4), shown at `zoom`: print equals screen.
    Page { zoom: f64 },
    /// The room's width, `width` points: the master rhythm chart laid out
    /// again as one column (no page breaks), four bars a line as printed,
    /// as narrow as they stand in ([`READING_WIDTH`] at most, or the
    /// room), then fitted to the room, so a phone reads the same chart as
    /// the page, its print sizes shrunk only as far as the width needs.
    Reflow { width: f64 },
    /// The same column in pages: `width` by `height` points of the room, as
    /// [`Room::Reflow`]'s width is, broken between lines.
    Paged { width: f64, height: f64 },
    /// [`Room::Paged`]'s column, as large, in one sheet: no page's end
    /// between two lines while they're edited.
    Strip { width: f64, height: f64 },
    /// A snippet (a few bars, a figure, a lick): engraved content-sized,
    /// no page and no title, `width` points wide, its height its music's.
    Snippet { width: f64 },
}

impl Room {
    /// The printed page at 100%.
    pub const FULL: Room = Room::Page { zoom: 1.0 };

    /// The room `width` pixels give: the printed page fitted to it, unless
    /// that is smaller than [`SMALLEST_PAGE`].
    pub fn for_width(width: f64) -> Room {
        let zoom = fit_width(width, A4_WIDTH);
        if zoom >= SMALLEST_PAGE {
            Room::Page { zoom }
        } else {
            Room::Reflow {
                width: (width / SCALE).max(LayoutMode::MIN_DIMENSION_PT),
            }
        }
    }

    /// The column in pages for a view `width` by `height` pixels: a page and
    /// the start of the next ([`NEXT_PAGE_SHOWS`]) fill its height.
    pub fn paged(width: f64, height: f64) -> Room {
        Room::Paged {
            width: ((width - 2.0 * COLUMN_MARGIN) / SCALE).max(LayoutMode::MIN_DIMENSION_PT),
            height: ((height - COLUMN_MARGIN - COLUMN_GAP - NEXT_PAGE_SHOWS) / SCALE).max(SHORTEST_PAGE),
        }
    }

    /// [`Room::paged`]'s column with no page's end in it.
    pub fn strip(width: f64, height: f64) -> Room {
        match Room::paged(width, height) {
            Room::Paged { width, height } => Room::Strip { width, height },
            other => other,
        }
    }

    /// The room a view `width` pixels wide gives, and the margin round the
    /// page in it: a page keeps [`VIEW_MARGIN`], a column is as wide as the
    /// view but for [`COLUMN_MARGIN`].
    pub fn for_view(width: f64) -> (Room, f64) {
        match Room::for_width(width - 2.0 * VIEW_MARGIN) {
            Room::Reflow { .. } => (
                Room::Reflow {
                    width: ((width - 2.0 * COLUMN_MARGIN) / SCALE).max(LayoutMode::MIN_DIMENSION_PT),
                },
                COLUMN_MARGIN,
            ),
            page => (page, VIEW_MARGIN),
        }
    }
}

/// How far the words under a line of music reach below its bars' row,
/// pixels at 100%: they're drawn, but published as no anchor.
const WORDS_UNDER: f64 = 24.0;

/// A music stand's zoom: a whole page and the first line of the next page
/// in `height` pixels (`margin` above and below, the gap between the
/// pages), above 100% too, and never wider than `width`. Read from `full`,
/// the chart engraved at 100% (a page's layout is the same at any zoom). A
/// chart of one page: the page.
pub fn standing_zoom(full: &Engraved, width: f64, height: f64, margin: f64) -> f64 {
    let Some(first) = full.pages.first() else { return 1.0 };
    let line = full.pages.get(1).map_or(0.0, |next| first_line(&full.geometry, next));
    let gap = if line > 0.0 { PAGE_GAP } else { 0.0 };
    let by_height = (height - 2.0 * margin - gap) / (first.height + line);
    let by_width = (width - 2.0 * margin) / first.width;
    by_height.min(by_width).max(0.2)
}

/// How far down `page` its first line of music reaches, pixels: its first
/// bar's row, what's drawn over it (the chords, the section's badge) and
/// the words under it.
fn first_line(geometry: &Geometry, page: &Page) -> f64 {
    let on_page: Vec<&Anchor> = geometry
        .anchors
        .iter()
        .filter(|a| a.rect.y >= page.top && a.rect.y < page.top + page.height)
        .collect();
    let Some(first) = on_page
        .iter()
        .filter(|a| a.kind == "bar")
        .min_by(|a, b| a.rect.y.total_cmp(&b.rect.y))
    else {
        return 0.0;
    };
    let row = first.rect.y + first.rect.h;
    let of_the_line = |a: &&&Anchor| matches!(a.kind.as_str(), "bar" | "chord" | "section" | "measure-number") && a.rect.y < row;
    let bottom = on_page.iter().filter(of_the_line).map(|a| a.rect.y + a.rect.h).fold(row, f64::max);
    bottom - page.top + WORDS_UNDER
}
/// The gap between pages, in pixels.
pub const PAGE_GAP: f64 = 24.0;
/// The engraver's ticks of a quarter note.
const TICKS_PER_QUARTER: i32 = 480;

/// One engraved page, placed in the view.
#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    /// Its top in the view, pixels.
    pub top: f64,
    pub width: f64,
    pub height: f64,
    /// The page's drawing as SVG, a piece for each element on it, in drawing
    /// order: what a browser draws, replacing only the pieces an edit
    /// changed. Each the inside of an `<svg>` whose view box is `area`.
    pub pieces: Vec<Piece>,
    /// The page's region of the laid-out scene, points: what
    /// [`Engraved::painted`] paints into the paper's slot.
    pub area: (f64, f64, f64, f64),
}

/// One element's drawing on a page, as SVG: told from another by its key.
#[derive(Debug, Clone)]
pub struct Piece {
    /// Named by what it draws, so the same drawing keeps its name whatever
    /// is added or taken out before it (drawn twice, the second is its own).
    pub key: String,
    pub svg: String,
}

impl PartialEq for Piece {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

impl Page {
    /// Whether it is drawn as `other` is, wherever each is placed: a picture
    /// of the one is the other's.
    #[must_use]
    pub fn drawn_as(&self, other: &Page) -> bool {
        (self.width, self.height, self.area) == (other.width, other.height, other.area) && self.pieces == other.pieces
    }

    /// The page as one SVG document, sized in pixels, on white.
    #[must_use]
    pub fn svg(&self) -> String {
        let (x, y, w, h) = self.area;
        let inside: String = self.pieces.iter().map(|piece| piece.svg.as_str()).collect();
        format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{:.2}" height="{:.2}" viewBox="{x:.2} {y:.2} {w:.2} {h:.2}" overflow="hidden"><rect x="{x:.2}" y="{y:.2}" width="{w:.2}" height="{h:.2}" fill="#ffffff"/>{inside}</svg>"##,
            self.width, self.height
        )
    }
}

/// `drawn` with each piece named by its drawing.
fn pieces(drawn: Vec<String>) -> Vec<Piece> {
    let mut seen: std::collections::HashMap<u64, u32> = std::collections::HashMap::new();
    drawn
        .into_iter()
        .map(|svg| {
            let mut hasher = std::hash::DefaultHasher::new();
            svg.hash(&mut hasher);
            let drawing = hasher.finish();
            let times = seen.entry(drawing).or_default();
            *times += 1;
            Piece {
                key: format!("{drawing:x}-{times}"),
                svg,
            }
        })
        .collect()
}

/// A word of the chart's lyrics on the page.
#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    /// The bar it is sung in, as the chart numbers it (from 1).
    pub bar: u32,
    /// Its beat in the bar, from 0.
    pub beat: f64,
    /// Which of its section's lines of lyrics it is on, from 0.
    pub line: usize,
    /// Whether it is held over the bar line until another word.
    pub held: bool,
    pub rect: Rect,
}

/// What a chart opens with, each pressed on the page to be changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opening {
    Title,
    Tempo,
    /// The key signature; a key with none, the clef where it would be.
    Key,
    Meter,
}

impl Opening {
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Opening::Title => "title",
            Opening::Tempo => "tempo",
            Opening::Key => "key",
            Opening::Meter => "meter",
        }
    }
}

/// Where `geometry`'s first page has what the chart opens with: the header's
/// (its title's place is there with no title in it), and the first line's
/// clef, key and meter.
fn openings(layout: &ChartLayoutResult, geometry: &Geometry, placing: &Placing<'_>) -> Vec<(Opening, Rect)> {
    let written = |key: &str| {
        fn find<'a>(node: &'a engraver::scene::SceneNode, key: &str) -> Option<&'a String> {
            node.metadata
                .get(key)
                .or_else(|| node.children.iter().find_map(|child| find(child, key)))
        }
        let at = find(&layout.scene, key)?;
        let at: Vec<f64> = at.split(',').filter_map(|n| n.parse().ok()).collect();
        let [x0, y0, x1, y1] = <[f64; 4]>::try_from(at).ok()?;
        Some(placing.rect(x0, y0, x1, y1))
    };
    let Some(first) = geometry.of_kind("bar").find(|bar| bar.num("number") == 1.0).map(|bar| bar.rect) else {
        return Vec::new();
    };
    // On bar 1's staff, before its first beat.
    let music = geometry
        .of_kind("beat")
        .find(|beat| beat.num("bar") == 1.0)
        .map_or(first.x + first.w, |beat| beat.rect.x);
    let sign = |kind: &str| {
        geometry
            .of_kind(kind)
            .map(|anchor| anchor.rect)
            .find(|rect| rect.x < music && rect.y < first.y + first.h && rect.y + rect.h > first.y)
    };
    let spots = [
        (Opening::Title, written(metadata_keys::HEADER_TITLE)),
        (Opening::Tempo, written(metadata_keys::HEADER_TEMPO)),
        (Opening::Key, sign("key").or_else(|| sign("clef"))),
        (Opening::Meter, sign("time")),
    ];
    spots.into_iter().filter_map(|(what, rect)| Some((what, rect?))).collect()
}

/// A chart engraved: its pages and their geometry.
#[derive(Clone)]
pub struct Engraved {
    /// Shared: an edit's other pages are the same ones to whoever holds them.
    pub pages: Vec<std::sync::Arc<Page>>,
    pub geometry: Geometry,
    /// The chart as the engraver's paint tier draws it, for a Frame page's
    /// slot (`engraving_canvas`): the same engraver a MIDI item's notation
    /// uses (#1139). Shared: the pages are painted from it off the window's
    /// thread ([`crate::pictures`]). None in a browser, which draws the
    /// pages' pieces.
    pub painted: Option<std::sync::Arc<anyrender::Scene>>,
    /// The laid-out scene, and each named element's place in it (an
    /// anchor's id to its node path): what a selection draws again,
    /// recoloured ([`highlight`]).
    pub scene: std::sync::Arc<engraver::scene::SceneNode>,
    pub paths: std::sync::Arc<std::collections::HashMap<String, Vec<usize>>>,
    /// The words of its lyrics, for lighting the one being sung.
    pub words: std::sync::Arc<[Word]>,
    /// What the chart opens with, where it is on the first page.
    pub openings: std::sync::Arc<[(Opening, Rect)]>,
    /// How long the layout and export took, milliseconds.
    pub millis: f64,
}

impl std::fmt::Debug for Engraved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engraved")
            .field("pages", &self.pages.len())
            .field("geometry", &self.geometry.revision)
            .field("millis", &self.millis)
            .finish_non_exhaustive()
    }
}

impl PartialEq for Engraved {
    fn eq(&self, other: &Self) -> bool {
        // The same engraving: the same pages and geometry.
        self.pages == other.pages && self.geometry == other.geometry
    }
}

/// The engine, with its fonts and style: built once (the fonts are baked
/// in, so it can't change).
fn engine() -> Result<&'static ChartLayoutEngine, String> {
    // layout:allow(static) the engraving engine, built once from baked-in fonts and never changed
    static ENGINE: OnceLock<Result<ChartLayoutEngine, String>> = OnceLock::new();
    ENGINE
        .get_or_init(|| {
            let style: &'static MStyle = Box::leak(Box::new(MStyle::new()));
            ChartFontBundle::shared().map(|fonts| fonts.create_layout_engine(style))
        })
        .as_ref()
        .map_err(Clone::clone)
}

/// How long the last engraving took, microseconds, whichever chart's.
// layout:allow(static) a measurement of this machine, read to pace what asks for the next one
static TOOK: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// How long the last engraving took on this machine: what a view paces its
/// next asks by. Zero before the first.
#[must_use]
pub fn last_took() -> std::time::Duration {
    std::time::Duration::from_micros(TOOK.load(std::sync::atomic::Ordering::Relaxed))
}

/// `text` engraved for `room`, with what it publishes. `revision`
/// numbers the geometry (the caller's count of changes).
///
/// # Errors
///
/// The text doesn't read as a chart, or the fonts didn't load.
pub fn engrave(text: &str, revision: u64, room: Room) -> Result<Engraved, String> {
    let started = Instant::now();
    let mut chart = keyflow_lang::text::chart::read_document(text)?;
    if let Room::Snippet { .. } = room {
        let chart = std::sync::Arc::make_mut(&mut chart);
        // A snippet is its music: its name (written, so the text reads) isn't
        // engraved over it.
        chart.metadata.title = None;
        chart.metadata.subtitle = None;
        chart.metadata.artist = None;
        // Its tempo is the chart's it came from, not a mark to engrave.
        chart.tempo = None;
    }
    let engine = engine()?;
    let (layout, scale) = match room {
        Room::Page { zoom } => {
            let config = ChartLayoutConfig::master_rhythm().with_page_offsets(true);
            (
                engine.layout_chart_with_config(&chart, &LayoutMode::paginated_a4(), &config),
                SCALE * zoom,
            )
        }
        // Placed below, fitted to the room's width.
        Room::Reflow { width } | Room::Paged { width, .. } | Room::Strip { width, .. } => (column(engine, &chart, room, width), 0.0),
        Room::Snippet { width } => {
            let mode = LayoutMode::snippet(width.max(LayoutMode::MIN_DIMENSION_PT));
            let config = ChartLayoutConfig::snippet().with_page_offsets(true);
            (engine.layout_chart_with_config(&chart, &mode, &config), SCALE)
        }
    };
    let mut pages = Vec::new();
    let mut top = 0.0;
    let fonts = ChartFontBundle::shared()?;
    let sheets = sheets(&layout, room);
    // A column fitted to the room (as the keyflow site shows it: its sizes
    // are for a screen, and a bar too dense for the width shrinks the
    // column rather than running off it).
    let scale = match room {
        Room::Reflow { width } | Room::Paged { width, .. } | Room::Strip { width, .. } => {
            sheets.first().map_or(SCALE, |sheet| SCALE * width / sheet.width.max(width))
        }
        Room::Page { .. } | Room::Snippet { .. } => scale,
    };
    // Music glyphs as outlines: the window has no music fonts.
    let mut writer = SvgSerializer::new(SvgExportConfig::default())
        .with_glyph_outlines(move |codepoint, size| fonts.glyph_outline(codepoint, size))
        .with_text_outlines(move |text, family, size, italic| fonts.text_outline(text, family, size, italic));
    let gap = if let Room::Paged { .. } = room { COLUMN_GAP } else { PAGE_GAP };
    let drawings = writer.pages(
        &layout.scene,
        sheets
            .iter()
            .map(|page| SvgExportConfig::for_page(page.x_offset, page.y_offset, page.width, page.height).drawing_only()),
    );
    for (page, drawn) in sheets.into_iter().zip(drawings) {
        let (width, height) = (page.width * scale, page.height * scale);
        pages.push(std::sync::Arc::new(Page {
            top,
            width,
            height,
            pieces: pieces(drawn),
            area: (page.x_offset, page.y_offset, page.width, page.height),
        }));
        top += height + gap;
    }
    let size = (pages.iter().map(|p| p.width).fold(0.0, f64::max), (top - gap).max(0.0));
    let mut paths = std::collections::HashMap::new();
    let geometry = Geometry {
        view: "keyflow".into(),
        revision,
        size,
        visible: Rect {
            x: 0.0,
            y: 0.0,
            w: size.0,
            h: size.1,
        },
        anchors: anchors(
            &layout,
            room,
            &pages,
            text,
            &chord_lines(&chart),
            &sections_of(&chart),
            scale,
            &mut paths,
        ),
        axes: Vec::new(),
    };
    let words = words(
        &layout,
        &geometry,
        &paths,
        &Placing {
            sheets: self::sheets(&layout, room),
            pages: &pages,
            scale,
        },
    );
    let openings = openings(
        &layout,
        &geometry,
        &Placing {
            sheets: self::sheets(&layout, room),
            pages: &pages,
            scale,
        },
    );
    // The same layout, painted by the paint tier (a page a theme draws holds
    // it in its slot). Without the fonts it isn't painted; the SVG still is.
    #[cfg(not(target_arch = "wasm32"))]
    let painted = engraving_canvas::record(&layout.scene, None).ok().map(std::sync::Arc::new);
    #[cfg(target_arch = "wasm32")]
    let painted = None;
    let took = started.elapsed();
    TOOK.store(took.as_micros() as u64, std::sync::atomic::Ordering::Relaxed);
    Ok(Engraved {
        pages,
        geometry,
        painted,
        scene: std::sync::Arc::new(layout.scene),
        paths: std::sync::Arc::new(paths),
        words: words.into(),
        openings: openings.into(),
        millis: took.as_secs_f64() * 1_000.0,
    })
}

/// The elements `ids` names (anchors with a place in the scene, as
/// [`Engraved::paths`] has them) drawn again as themselves, every ink in
/// `color`: a selection laid over the pages (MuseScore's selected chord
/// symbol and note heads), in scene points as [`Engraved::painted`] is.
/// None when none of them is drawn, or the fonts didn't load.
#[must_use]
pub fn highlight(engraved: &Engraved, ids: &[&str], color: peniko::Color) -> Option<anyrender::Scene> {
    let mut root = engraver::scene::SceneNode::new();
    let mut notes = std::collections::HashSet::new();
    let chosen: std::collections::HashSet<&[usize]> = ids.iter().filter_map(|id| engraved.paths.get(*id)).map(Vec::as_slice).collect();
    // A chord every one of whose heads is chosen is drawn whole, with its
    // stem and flag; else only the heads.
    let whole = |path: &[usize]| {
        let above = (1..path.len())
            .rev()
            .find(|n| node_at(&engraved.scene, &path[..*n]).is_some_and(|(node, _)| node.metadata.contains_key(metadata_keys::TICK)))?;
        let (node, _) = node_at(&engraved.scene, &path[..above])?;
        let mut heads = Vec::new();
        heads_in(node, &mut path[..above].to_vec(), &mut heads);
        (!heads.is_empty() && heads.iter().all(|head| chosen.contains(head.as_slice()))).then_some(above)
    };
    let drawn: std::collections::BTreeSet<&[usize]> = ids
        .iter()
        .filter_map(|id| engraved.paths.get(*id))
        .map(|path| &path[..whole(path).unwrap_or(path.len())])
        .collect();
    for path in drawn {
        if let Some((node, parent)) = node_at(&engraved.scene, path) {
            notes_in(node, &mut notes);
            let mut placed = engraver::scene::SceneNode::new().with_transform(parent);
            placed.children.push(node.clone());
            root.children.push(placed);
        }
    }
    // A beam (and the stems it draws) every one of whose notes is chosen.
    if !notes.is_empty() {
        beams_of(&engraved.scene, kurbo::Affine::IDENTITY, &notes, &mut root);
    }
    if root.children.is_empty() {
        return None;
    }
    engraving_canvas::record(&root, Some(engraver::renderer::theme::InkMap::solid(color))).ok()
}

/// The notes in `node` (it, or what it holds), by their semantic ids.
fn notes_in(node: &engraver::scene::SceneNode, notes: &mut std::collections::HashSet<u64>) {
    if let Some(id) = &node.id
        && id.element_type == engraver::scene::id::ElementType::Note
    {
        notes.insert(id.id);
    }
    for child in &node.children {
        notes_in(child, notes);
    }
}

/// The paths of the noteheads drawn in `node`, which is at `path`.
fn heads_in(node: &engraver::scene::SceneNode, path: &mut Vec<usize>, heads: &mut Vec<Vec<usize>>) {
    if node.metadata.contains_key(metadata_keys::HEAD) {
        heads.push(path.clone());
    }
    for (i, child) in node.children.iter().enumerate() {
        path.push(i);
        heads_in(child, path, heads);
        path.pop();
    }
}

/// Each beam under `node` (placed by `parent`) all of whose notes are in
/// `notes`, added to `root` where it's drawn.
fn beams_of(
    node: &engraver::scene::SceneNode,
    parent: kurbo::Affine,
    notes: &std::collections::HashSet<u64>,
    root: &mut engraver::scene::SceneNode,
) {
    if let Some(beamed) = node.metadata.get(metadata_keys::BEAMED) {
        let mut joined = beamed.split(',').map(|id| id.parse::<u64>().ok());
        if joined.all(|id| id.is_some_and(|id| notes.contains(&id))) {
            let mut placed = engraver::scene::SceneNode::new().with_transform(parent);
            placed.children.push(node.clone());
            root.children.push(placed);
        }
        return;
    }
    let inner = parent * node.transform;
    for child in &node.children {
        beams_of(child, inner, notes, root);
    }
}

/// A sheet of the layout: where it sits in the scene and its size, points.
#[derive(Debug, Clone, Copy)]
struct Sheet {
    x_offset: f64,
    y_offset: f64,
    width: f64,
    height: f64,
}

/// How tall a paged column's page is in the points it is `laid` out in (the
/// room's, as much bigger as the column is laid out wider than the room).
fn column_page(room: Room, laid: f64) -> Option<f64> {
    let Room::Paged { width, height } = room else { return None };
    Some(height * laid / width)
}

/// What a paged column's view holds past a page (the gap and the start of
/// the next), of the page's height.
fn past_the_page(room: Room) -> f64 {
    let (Room::Paged { height, .. } | Room::Strip { height, .. }) = room else {
        return 0.0;
    };
    (COLUMN_GAP + NEXT_PAGE_SHOWS) / SCALE / height
}

/// The width a column `width` points of `room` is laid out at, points, from
/// `least`.
fn laid_width(room: Room, width: f64, least: f64) -> f64 {
    let least = width.max(least);
    if let Room::Paged { height, .. } | Room::Strip { height, .. } = room {
        least.max(width * PAGE_HOLDS / height)
    } else {
        least
    }
}

/// `chart` in a column for `room`, its staff as large as its lines let it be.
fn column(engine: &ChartLayoutEngine, chart: &chord_chart::Chart, room: Room, width: f64) -> ChartLayoutResult {
    let lay = |least: f64| {
        let laid = laid_width(room, width, least);
        let config = ChartLayoutConfig::phone_column(column_page(room, laid));
        engine.layout_chart_with_config(chart, &LayoutMode::ContinuousScroll { width: laid }, &config)
    };
    if laid_width(room, width, CLOSE_WIDTHS[0]) >= READING_WIDTH {
        return lay(READING_WIDTH);
    }
    let fits = |layout: &ChartLayoutResult| layout.content_bounds().is_none_or(|ink| ink.x1 <= layout.total_width * OVERHANG);
    let first = lay(CLOSE_WIDTHS[0]);
    // No more lines than its sections need: none broke for want of room.
    let needed: usize = chart.sections.iter().map(|section| section.measures().len().div_ceil(4)).sum();
    if fits(&first) && line_starts(&first).len() <= needed {
        return first;
    }
    let printed = lay(READING_WIDTH);
    let starts = line_starts(&printed);
    std::iter::once(first)
        .chain(CLOSE_WIDTHS[1..].iter().map(|least| lay(*least)))
        .find(|layout| fits(layout) && line_starts(layout) == starts)
        .unwrap_or(printed)
}

/// The bar each line of a column starts at.
fn line_starts(layout: &ChartLayoutResult) -> Vec<usize> {
    let mut starts = std::collections::BTreeMap::<i64, usize>::new();
    #[expect(clippy::cast_possible_truncation, reason = "a height on the page")]
    // The count-in, in the header, comes before the first bar.
    for beat in layout.beat_positions.iter().filter(|beat| beat.absolute_tick >= 0) {
        let line = starts.entry((beat.staff_y * 10.0) as i64).or_insert(beat.measure);
        *line = beat.measure.min(*line);
    }
    starts.into_values().collect()
}

/// The layout's pages, or for a continuous layout (no pages) one sheet as
/// tall as the music.
fn sheets(layout: &ChartLayoutResult, room: Room) -> Vec<Sheet> {
    if let Room::Snippet { .. } = room {
        // Laid out on a tall scratch page and cropped to its music: the
        // result's own size, not the scratch page's.
        return vec![Sheet {
            x_offset: 0.0,
            y_offset: 0.0,
            width: layout.total_width,
            height: layout.total_height,
        }];
    }
    if layout.pages.is_empty() {
        // As wide as the music really is: a dense bar the engraver can't
        // squeeze to a phone's width (#956) is wider than the column, and
        // is scrolled to, never cut off.
        let bounds = layout.content_bounds();
        let width = bounds.map_or(layout.total_width, |b| b.x1.max(layout.total_width));
        let height = bounds.map_or(layout.total_height, |b| b.y1.max(layout.total_height));
        if let Some(page) = column_page(room, layout.total_width) {
            // As many as the music reaches down, each as tall as the others.
            let ink = bounds.map_or(height, |b| b.y1);
            #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a page count, at least one")]
            let count = (ink / page).ceil().max(1.0) as u32;
            let rest = page * past_the_page(room);
            return (0..count)
                .map(|n| Sheet {
                    x_offset: 0.0,
                    y_offset: f64::from(n) * page,
                    width,
                    // The last has no page after it to show: it goes down to the view's end.
                    height: if n + 1 == count { page + rest } else { page },
                })
                .collect();
        }
        // A strip shorter than the view goes down to the view's end.
        let least = match room {
            Room::Strip { width, height } => height * layout.total_width / width * (1.0 + past_the_page(room)),
            _ => LayoutMode::MIN_DIMENSION_PT,
        };
        return vec![Sheet {
            x_offset: 0.0,
            y_offset: 0.0,
            width,
            height: height.max(least),
        }];
    }
    layout
        .pages
        .iter()
        .map(|p| Sheet {
            x_offset: p.x_offset,
            y_offset: p.y_offset,
            width: p.width,
            height: p.height,
        })
        .collect()
}

/// Scene coordinates (points, pages offset) to the view's pixels.
struct Placing<'a> {
    sheets: Vec<Sheet>,
    pages: &'a [std::sync::Arc<Page>],
    /// Pixels a point.
    scale: f64,
}

impl Placing<'_> {
    /// The page (from 0) a scene point is on.
    fn page_of(&self, x: f64, y: f64) -> usize {
        self.sheets
            .iter()
            .position(|p| x >= p.x_offset && x < p.x_offset + p.width && y >= p.y_offset && y < p.y_offset + p.height)
            .unwrap_or(0)
    }

    fn rect(&self, x0: f64, y0: f64, x1: f64, y1: f64) -> Rect {
        let n = self.page_of((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let (page, placed) = (&self.sheets[n], &self.pages[n]);
        let scale = self.scale;
        Rect {
            x: (x0 - page.x_offset) * scale,
            y: placed.top + (y0 - page.y_offset) * scale,
            w: (x1 - x0) * scale,
            h: (y1 - y0) * scale,
        }
    }
}

/// Every anchor of `layout`: pages, bars, beat slots, chord symbols and
/// the other marks the engraver names.
///
/// Ids are stable while the music they name stays where it is: a bar is
/// its number (`bar:5`), a beat slot and a chord their bar and the tick in
/// it (`chord:5.240`), so re-engraving after an edit elsewhere keeps them.
/// Other marks are numbered in reading order (`cue:3`), which an edit that
/// adds one before them renumbers (#945 gives them notation ids).
#[expect(
    clippy::too_many_arguments,
    reason = "the layout and what it's read against; `paths` is filled beside the anchors"
)]
fn anchors(
    layout: &ChartLayoutResult,
    room: Room,
    pages: &[std::sync::Arc<Page>],
    text: &str,
    lines: &[(ChordBar, usize)],
    sections: &[u32],
    scale: f64,
    paths: &mut std::collections::HashMap<String, Vec<usize>>,
) -> Vec<Anchor> {
    let placing = Placing {
        sheets: sheets(layout, room),
        pages,
        scale,
    };
    let mut out: Vec<Anchor> = pages
        .iter()
        .enumerate()
        .map(|(n, page)| Anchor {
            id: format!("page:{}", n + 1).into(),
            kind: "page".into(),
            rect: Rect {
                x: 0.0,
                y: page.top,
                w: page.width,
                h: page.height,
            },
            parent: None,
            fields: vec![("number".into(), Value::Num((n + 1) as f64))],
        })
        .collect();
    // Bars and their beat slots, from the layout's own boxes. The count-in
    // (negative ticks) isn't a bar; a bar its system breaks keeps its
    // first box.
    let body = || layout.beat_positions.iter().filter(|b| b.absolute_tick >= 0);
    // The ids made so far, so that "is it there yet" isn't a walk of every
    // anchor (a page of 150 bars has a thousand).
    let mut made: std::collections::HashSet<String> = out.iter().map(|a| a.id.to_string()).collect();
    for beat in body() {
        let bar = beat.measure + 1;
        let id = format!("bar:{bar}");
        if made.insert(id.clone()) {
            out.push(Anchor {
                id: id.clone().into(),
                kind: "bar".into(),
                rect: placing.rect(beat.measure_x0, beat.staff_y, beat.measure_x1, beat.staff_y + beat.staff_height),
                parent: Some(format!("page:{}", placing.page_of(beat.measure_x0, beat.staff_y) + 1).into()),
                fields: vec![
                    ("number".into(), Value::Num(bar as f64)),
                    ("section".into(), Value::Num(f64::from(sections.get(bar - 1).copied().unwrap_or(0)))),
                    ("beats".into(), Value::Num(f64::from(beat.time_signature.0))),
                    ("unit".into(), Value::Num(f64::from(beat.time_signature.1))),
                ],
            });
        }
        let slot = format!("beat:{bar}.{}", beat.tick);
        if made.insert(slot.clone()) {
            out.push(Anchor {
                id: slot.into(),
                kind: "beat".into(),
                rect: placing.rect(beat.x, beat.staff_y, beat.x + beat.width.max(1.0), beat.staff_y + beat.staff_height),
                parent: Some(id.into()),
                fields: vec![
                    ("bar".into(), Value::Num(bar as f64)),
                    ("tick".into(), Value::Num(f64::from(beat.tick))),
                    ("beat".into(), Value::Num(beat_of(beat.tick, beat.time_signature.1))),
                ],
            });
        }
    }
    // The bars and their slots as the marks below look for them: kept apart,
    // so finding one is a walk of the bars and not of every anchor made.
    let bars: Vec<Anchor> = out.iter().filter(|a| a.kind == "bar").cloned().collect();
    let mut slots: std::collections::HashMap<String, Vec<Anchor>> = std::collections::HashMap::new();
    for slot in out.iter().filter(|a| a.kind == "beat") {
        if let Some(parent) = slot.parent.as_deref() {
            slots.entry(parent.to_owned()).or_default().push(slot.clone());
        }
    }
    // The marks the engraver names, each in the bar under it.
    let mut counts = std::collections::HashMap::<&str, usize>::new();
    let mut heads: Vec<Head> = Vec::new();
    for element in selectables(layout) {
        if element.kind == Kind::Bar {
            continue;
        }
        if matches!(element.kind, Kind::Note | Kind::Rest)
            && let Some(path) = &element.node
        {
            match drawn_note(layout, path, element.bounds, &placing, &bars) {
                Drawn::Head(head) => {
                    heads.push(Head {
                        voice: element.voice.unwrap_or(0),
                        ..head
                    });
                    continue;
                }
                Drawn::Inside => continue,
                Drawn::Other => {}
            }
        }
        let rect = placing.rect(element.bounds.x0, element.bounds.y0, element.bounds.x1, element.bounds.y1);
        let bar = bar_under(&bars, &rect);
        let kind = element.kind.name();
        let written = element
            .span
            .as_ref()
            .and_then(|span| text.get(span.start..span.start + span.len))
            .unwrap_or("")
            .trim()
            .to_owned();
        let (id, mut fields) = match (element.kind, bar) {
            (Kind::Chord, Some(drawn_in)) => {
                // Where the chart writes it: the bar it's drawn over, and
                // its place among that bar's chords as the engraver marked
                // it (its `measure` counts within the section, so the bar
                // comes from where it is). A pushed chord drawn in the bar
                // before (a spillback) is the next bar's first. A node with
                // neither mark is placed by where it is drawn.
                let node = element
                    .node
                    .as_deref()
                    .and_then(|path| node_at(&layout.scene, path))
                    .map(|(node, _)| node);
                let spillback = node.is_some_and(|node| node.metadata.get("spillback").is_some_and(|v| v == "true"));
                let nth = node
                    .and_then(|node| node.get_json_metadata::<chord_chart::ChartPosition>(metadata_keys::CHART_POSITION))
                    .map(|at| at.beat as usize);
                let by_chart = match (spillback, nth) {
                    (true, _) => Some((drawn_in + 1, 0, true)),
                    (false, Some(nth)) => written_by_chart(lines, drawn_in - 1, nth),
                    (false, None) => None,
                };
                let (bar, tick, pushed) =
                    by_chart.unwrap_or_else(|| written_place(&bars, drawn_in, tick_under(&slots, drawn_in, rect.x), &written));
                let unit = unit_of(&bars, bar);
                (
                    format!("chord:{bar}.{tick}"),
                    vec![
                        ("bar".into(), Value::Num(bar as f64)),
                        ("tick".into(), Value::Num(f64::from(tick))),
                        ("beat".into(), Value::Num(beat_of(tick, unit as u8))),
                        ("pushed".into(), Value::Flag(pushed)),
                    ],
                )
            }
            // A bar's number sits left of the bar it numbers (before the
            // clef, outside every bar's box).
            (Kind::MeasureNumber, _) => {
                let n = counts.entry(kind).or_default();
                *n += 1;
                (
                    format!("{kind}:{n}"),
                    first_bar_right_of(&bars, &rect)
                        .map(|bar| vec![("bar".into(), Value::Num(bar as f64))])
                        .unwrap_or_default(),
                )
            }
            // A section's label (its badge, its note) sits left of the
            // section's first bar: that bar's section is the label's.
            (Kind::Section, _) => {
                let first = first_bar_right_of(&bars, &rect);
                let section = first.and_then(|bar| sections.get(bar - 1)).copied().unwrap_or(0);
                let n = counts.entry(kind).or_default();
                *n += 1;
                let id = if made.contains(&format!("section:{section}")) {
                    format!("section:{section}.{n}")
                } else {
                    format!("section:{section}")
                };
                let mut fields = vec![("section".into(), Value::Num(f64::from(section)))];
                if let Some(bar) = first {
                    fields.push(("bar".into(), Value::Num(bar as f64)));
                }
                (id, fields)
            }
            // A mark that starts where it's written: in the bar its left end
            // is over, however far it runs, with what it says of itself.
            (Kind::Cue | Kind::Text | Kind::Dynamic | Kind::Hairpin | Kind::Volta | Kind::Tempo, _) => {
                let n = counts.entry(kind).or_default();
                *n += 1;
                let mut fields: Vec<(tool::Name, Value)> = Vec::new();
                if let Some(bar) = bar_under(
                    &bars,
                    &Rect {
                        x: rect.x + 1.0,
                        w: 0.0,
                        ..rect
                    },
                )
                .or(bar)
                {
                    fields.push(("bar".into(), Value::Num(bar as f64)));
                }
                if let Some((node, _)) = element.node.as_deref().and_then(|path| node_at(&layout.scene, path)) {
                    fields.extend(
                        mark_keys::ALL
                            .into_iter()
                            .filter_map(|key| Some((key.into(), Value::Text(node.metadata.get(key)?.clone().into())))),
                    );
                }
                (format!("{kind}:{n}"), fields)
            }
            // A change of key stands before the barline of the bar it's from.
            (Kind::Key, _) => {
                let n = counts.entry(kind).or_default();
                *n += 1;
                let after = Rect {
                    x: rect.x + rect.w + BEFORE_BARLINE,
                    w: 0.0,
                    ..rect
                };
                let bar = bar_under(&bars, &after).or(bar);
                (
                    format!("{kind}:{n}"),
                    bar.map(|bar| ("bar".into(), Value::Num(bar as f64))).into_iter().collect(),
                )
            }
            // A chord's mark (an accent, a fermata, a push): which it is, and
            // the beat it's over.
            (Kind::Mark, Some(bar)) => {
                let n = counts.entry(kind).or_default();
                *n += 1;
                let is = element
                    .node
                    .as_deref()
                    .and_then(|path| node_at(&layout.scene, path))
                    .and_then(|(node, _)| node.get_element_type())
                    .unwrap_or_default()
                    .to_owned();
                let tick = tick_under(&slots, bar, rect.x + rect.w / 2.0);
                (
                    format!("{kind}:{n}"),
                    vec![
                        ("bar".into(), Value::Num(bar as f64)),
                        ("beat".into(), Value::Num(beat_of(tick, unit_of(&bars, bar) as u8))),
                        ("is".into(), Value::Text(is.into())),
                    ],
                )
            }
            _ => {
                let n = counts.entry(kind).or_default();
                *n += 1;
                (
                    format!("{kind}:{n}"),
                    bar.map(|bar| vec![("bar".into(), Value::Num(bar as f64))]).unwrap_or_default(),
                )
            }
        };
        if !made.insert(id.clone()) {
            continue;
        }
        if let Some(span) = &element.span {
            fields.push(("line".into(), Value::Num(f64::from(span.line))));
            fields.push(("offset".into(), Value::Num(span.start as f64)));
        }
        if !written.is_empty() {
            fields.push(("written".into(), Value::Text(written.into())));
        }
        let parent = fields
            .iter()
            .find(|(name, _)| name == "bar")
            .and_then(|(_, v)| if let Value::Num(n) = v { Some(*n as usize) } else { None })
            .or(bar);
        if let Some(path) = &element.node {
            paths.insert(id.clone(), path.clone());
        }
        out.push(Anchor {
            id: id.into(),
            kind: kind.into(),
            rect,
            parent: parent.map(|bar| format!("bar:{bar}").into()),
            fields,
        });
    }
    // The noteheads and rests, those of one chord from its lowest up: each
    // is named by its place in the music (`note:5.0.240.1`, bar, voice, tick
    // and which note of the chord), so a selection outlives a re-engraving.
    heads.sort_by_key(|h| (h.bar, h.voice, h.tick, h.line));
    let mut at = (0, 0, 0);
    let mut nth = 0;
    for head in heads {
        nth = if (head.bar, head.voice, head.tick) == at { nth + 1 } else { 0 };
        at = (head.bar, head.voice, head.tick);
        let Head {
            bar,
            voice,
            tick,
            line,
            rect,
            path,
        } = head;
        let kind = if line.is_some() { "note" } else { "rest" };
        let id = if line.is_some() {
            format!("note:{bar}.{voice}.{tick}.{nth}")
        } else {
            format!("rest:{bar}.{voice}.{tick}")
        };
        if !made.insert(id.clone()) {
            continue;
        }
        let unit = unit_of(&bars, bar);
        let mut fields = vec![
            ("bar".into(), Value::Num(bar as f64)),
            ("tick".into(), Value::Num(f64::from(tick))),
            ("beat".into(), Value::Num(beat_of(tick, unit as u8))),
            ("voice".into(), Value::Num(f64::from(voice))),
        ];
        if let Some(line) = line {
            fields.push(("line".into(), Value::Num(f64::from(line))));
            fields.push(("nth".into(), Value::Num(f64::from(nth))));
        }
        paths.insert(id.clone(), path);
        out.push(Anchor {
            id: id.into(),
            kind: kind.into(),
            rect,
            parent: Some(format!("bar:{bar}").into()),
            fields,
        });
    }
    out
}

/// Every word of the lyrics `layout` drew, where it is and when it's sung.
fn words(
    layout: &ChartLayoutResult,
    geometry: &Geometry,
    paths: &std::collections::HashMap<String, Vec<usize>>,
    placing: &Placing<'_>,
) -> Vec<Word> {
    let bars: Vec<Anchor> = geometry.of_kind("bar").cloned().collect();
    let mut out = Vec::new();
    for lane in geometry.of_kind(Kind::Lyrics.name()) {
        let Some((node, parent)) = paths.get(lane.id.as_ref()).and_then(|path| node_at(&layout.scene, path)) else {
            continue;
        };
        let Some(sung) = node.get_json_metadata::<Vec<SungWord>>(metadata_keys::SUNG) else {
            continue;
        };
        let at = parent * node.transform;
        for word in sung {
            let [x0, y0, x1, y1] = word.at;
            let (from, to) = (at * kurbo::Point::new(x0, y0), at * kurbo::Point::new(x1, y1));
            let beat = at * kurbo::Point::new(word.sung_x, y0);
            let Some(bar) = bar_under(&bars, &placing.rect(beat.x + 0.1, from.y, beat.x + 0.1, to.y)) else {
                continue;
            };
            out.push(Word {
                bar: bar as u32,
                beat: word.beat,
                line: word.line,
                held: word.held,
                rect: placing.rect(from.x, from.y, to.x, to.y),
            });
        }
    }
    out
}

/// A notehead or a rest the page draws, and where its music is.
struct Head {
    bar: usize,
    voice: u8,
    tick: i32,
    /// The staff line a notehead is on (0 the middle, up); none for a rest.
    line: Option<i32>,
    rect: Rect,
    path: Vec<usize>,
}

/// What a node drawn as a note or a rest is to someone pressing it.
enum Drawn {
    /// A notehead of its own, or a whole rest.
    Head(Head),
    /// A chord around its heads, or a rest's glyph in its rest: what it's
    /// around, or in, is pressed instead.
    Inside,
    /// Neither: a mark the engraver files with the notes.
    Other,
}

/// The node at `path`, drawn as a note or rest in `ink`: which it is, and where. Its
/// bar is the one whose staff it stands on, however far above or below the
/// staff its ledger lines put it.
fn drawn_note(layout: &ChartLayoutResult, path: &[usize], ink: kurbo::Rect, placing: &Placing, bars: &[Anchor]) -> Drawn {
    let Some((node, parent)) = node_at(&layout.scene, path) else {
        return Drawn::Other;
    };
    let ticks =
        |path: &[usize]| node_at(&layout.scene, path).and_then(|(node, _)| node.metadata.get(metadata_keys::TICK)?.parse::<i32>().ok());
    let above = || (1..path.len()).rev().find_map(|n| ticks(&path[..n]));
    let origin = parent * node.transform;
    let on_staff = |x: f64| {
        let at = origin * kurbo::Point::new(x, 0.0);
        bar_under(bars, &placing.rect(at.x, at.y, at.x, at.y))
    };
    let head: Option<Vec<f64>> = node
        .metadata
        .get(metadata_keys::HEAD)
        .and_then(|at| at.split(',').map(|n| n.parse().ok()).collect());
    if let Some([x, width, space]) = head.as_deref().and_then(|at| <[f64; 3]>::try_from(at).ok()) {
        let line = node.metadata.get("pitch-line").and_then(|line| line.parse::<i32>().ok());
        let (Some(line), Some(tick), Some(bar)) = (line, above(), on_staff(x + width / 2.0)) else {
            return Drawn::Other;
        };
        // A head is a space high, around its line.
        let half = space / 2.0;
        let y = -f64::from(line) * half;
        let at = origin.transform_rect_bbox(kurbo::Rect::new(x, y - half, x + width, y + half));
        return Drawn::Head(Head {
            bar,
            voice: 0,
            tick,
            line: Some(line),
            rect: placing.rect(at.x0, at.y0, at.x1, at.y1),
            path: path.to_vec(),
        });
    }
    if holds_a_head(node) {
        return Drawn::Inside;
    }
    let is_rest = |node: &engraver::scene::SceneNode| {
        node.id
            .as_ref()
            .is_some_and(|id| id.element_type == engraver::scene::id::ElementType::Rest)
    };
    if !is_rest(node) {
        return Drawn::Other;
    }
    let Some(tick) = ticks(path) else {
        return if above().is_some() { Drawn::Inside } else { Drawn::Other };
    };
    let Some(bar) = on_staff(ink.center().x - origin.translation().x) else {
        return Drawn::Other;
    };
    Drawn::Head(Head {
        bar,
        voice: 0,
        tick,
        line: None,
        rect: placing.rect(ink.x0, ink.y0, ink.x1, ink.y1),
        path: path.to_vec(),
    })
}

/// Whether a notehead is drawn inside `node`.
fn holds_a_head(node: &engraver::scene::SceneNode) -> bool {
    node.children
        .iter()
        .any(|child| child.metadata.contains_key(metadata_keys::HEAD) || holds_a_head(child))
}

/// Each drawn bar's section, from 1 (the chart page's sections: the
/// count-in and the end aren't drawn), from the first bar.
fn sections_of(chart: &chord_chart::Chart) -> Vec<u32> {
    keyflow_lang::edit::sections(chart)
        .enumerate()
        .flat_map(|(n, section)| std::iter::repeat_n(n as u32 + 1, section.measures().len()))
        .collect()
}

/// The bar the box `rect` is left of on its line: the first bar whose box
/// is level with it and starts right of its middle. A label over its line
/// (a column's section names) is nearer in pixels to its own bars than to
/// the line above's, and those are held against it besides.
fn first_bar_right_of(anchors: &[Anchor], rect: &Rect) -> Option<usize> {
    let (cx, cy) = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
    anchors
        .iter()
        .filter(|a| (a.rect.y - 72.0..a.rect.y + a.rect.h + 40.0).contains(&cy) && a.rect.x + 1.0 >= cx - rect.w && a.kind == "bar")
        .min_by(|a, b| {
            let away = |r: &Rect| (r.y + r.h / 2.0 - cy).abs() * 4.0 + (r.x - cx).abs() + if r.y + r.h < rect.y { 120.0 } else { 0.0 };
            away(&a.rect).total_cmp(&away(&b.rect))
        })
        .map(|a| a.num("number") as usize)
}

/// Each drawn bar's chord line, as written (keyflow's drawn bars: no
/// count-in), from the first, and how many of its chords aren't written (the
/// silence before a section's first chord, pushed): the engraver counts them.
fn chord_lines(chart: &chord_chart::Chart) -> Vec<(ChordBar, usize)> {
    keyflow_lang::edit::bars(chart)
        .into_iter()
        .map(|bar| {
            (
                ChordBar::from_measure(bar),
                bar.chords.len() - keyflow_lang::edit::chords::written(bar).len(),
            )
        })
        .collect()
}

/// Where the `nth` chord of drawn bar `measure` (from 0) is written: the bar
/// (from 1), the tick in it (the engraver's 480 a quarter) and whether
/// it's pushed. None when the line has no such chord.
fn written_by_chart(lines: &[(ChordBar, usize)], measure: usize, nth: usize) -> Option<(usize, i32, bool)> {
    let (line, unwritten) = lines.get(measure)?;
    let starts = line.starts();
    let (at, token) = line
        .events
        .iter()
        .enumerate()
        .filter_map(|(i, e)| match &e.slot {
            Slot::Chord(token) => Some((starts[i], token)),
            _ => None,
        })
        .nth(nth.checked_sub(*unwritten)?)?;
    // keyflow's ticks as the engraver's.
    let tick = crate::modes::place(Pos { bar: measure, tick: at }).1;
    Some((measure + 1, tick, token.trim_start_matches(['>', '.', '!']).starts_with('\'')))
}

/// Where a chord symbol drawn at `tick` of bar `bar` is written: a pushed
/// chord (`'D`, an eighth early; `''D` a sixteenth) is drawn where it
/// sounds, before its beat, and its symbol may fall in the bar before (it
/// then has no text of its own on the page: a symbol drawn off the beat
/// with none is a push into the next beat). Returns the bar, the tick in
/// it and whether it's pushed.
fn written_place(anchors: &[Anchor], bar: usize, tick: i32, written: &str) -> (usize, i32, bool) {
    let marks = written.chars().take_while(|c| *c == '\'').count();
    let named = format!("bar:{bar}");
    let unit = anchors.iter().find(|a| a.id == named).map_or(4.0, |a| a.num("unit")) as u8;
    let off_beat = beat_of(tick, unit).fract() > 1e-6;
    if marks == 0 && !(written.is_empty() && off_beat) {
        return (bar, tick, false);
    }
    let early = (TICKS_PER_QUARTER / 2) >> marks.saturating_sub(1).min(3);
    let at = tick + early;
    let length = anchors.iter().find(|a| a.id == named).map_or(4 * TICKS_PER_QUARTER, |a| {
        (a.num("beats") as i32) * TICKS_PER_QUARTER * 4 / (a.num("unit").max(1.0) as i32)
    });
    let after = format!("bar:{}", bar + 1);
    let next = anchors.iter().any(|a| a.id == after);
    if at >= length && next {
        (bar + 1, at - length, true)
    } else {
        (bar, at, true)
    }
}

/// The beat (from 1, fractional between beats) `tick` is on, in a meter
/// whose beat is a `unit` note.
fn beat_of(tick: i32, unit: u8) -> f64 {
    let per_beat = TICKS_PER_QUARTER * 4 / i32::from(unit.max(1));
    f64::from(tick) / f64::from(per_beat) + 1.0
}

/// The note value bar `bar` of `bars` counts in: a quarter when it isn't there.
fn unit_of(bars: &[Anchor], bar: usize) -> f64 {
    let is = |a: &&Anchor| a.num("number") as usize == bar;
    // Drawn in order from the first, so nearly always just there.
    bars.get(bar.wrapping_sub(1))
        .filter(is)
        .or_else(|| bars.iter().find(is))
        .map_or(4.0, |a| a.num("unit"))
}

/// How far a change of key's signature is from the barline after it, at most
/// (half a staff space as drawn, and a little).
const BEFORE_BARLINE: f64 = 6.0;

/// The bar whose box the middle of `rect` is over, else the nearest bar of
/// the same system (a chord symbol sits above its staff).
fn bar_under(anchors: &[Anchor], rect: &Rect) -> Option<usize> {
    let (cx, cy) = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
    let gap = |r: &Rect| {
        if cy < r.y {
            r.y - cy
        } else if cy > r.y + r.h {
            cy - r.y - r.h
        } else {
            0.0
        }
    };
    anchors
        .iter()
        .filter(|a| cx >= a.rect.x && cx < a.rect.x + a.rect.w)
        // Its own line's bar: not one a system away (the next line's bar
        // under a line's opening meter), nor any for the count-in above
        // the first line.
        .filter(|a| gap(&a.rect) <= LINE_REACH && a.kind == "bar")
        .min_by(|a, b| gap(&a.rect).total_cmp(&gap(&b.rect)))
        .map(|a| a.num("number") as usize)
        // Left of its line's first bar (the line's clef, key and meter):
        // that bar's.
        .or_else(|| first_bar_right_of(anchors, rect))
}

/// How far above or below its bar's staff a mark of the bar is drawn,
/// points at most: chord symbols and marks above, cues and lyrics below.
const LINE_REACH: f64 = 56.0;

/// The tick of bar `bar`'s last beat slot starting at or before `x` (a
/// symbol starts at its beat), else its first.
fn tick_under(slots: &std::collections::HashMap<String, Vec<Anchor>>, bar: usize, x: f64) -> i32 {
    let slots: Vec<&Anchor> = slots
        .get(&format!("bar:{bar}"))
        .map(|slots| slots.iter().collect())
        .unwrap_or_default();
    slots
        .iter()
        .filter(|a| a.rect.x <= x + 2.0)
        .max_by(|a, b| a.rect.x.total_cmp(&b.rect.x))
        .or_else(|| slots.first())
        .map_or(0, |a| a.num("tick") as i32)
}
