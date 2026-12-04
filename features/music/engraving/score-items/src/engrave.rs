//! A staff engraved at the arrangement's bar widths: the score laid out as
//! one system, as wide as the item is on screen, each bar as wide as the
//! tempo map makes it (the first less the clef, key and time that start
//! it), the staff at a staff space the slot's height allows; recorded once
//! by the engraver's paint tier, painted onto any Frame canvas after.

use engraver::renderer::RenderConfig;
use engraver::renderer::theme::InkMap;
use engraver::scene::{ElementType, PaintCommand, SceneNode};
use finale_import::score::model::Event;
use finale_import::score::layout::{ExplicitLayout, ExplicitSystem, LayoutOptions, Margins, MeasureNumberMode, MeasureNumbers, layout_part};
use finale_import::score::model::Score;
use finale_import::score::section_marks::MarkStyle;
use frame::render::canvas::Canvas;
use kurbo::{Affine, Rect};

/// Where a staff is engraved: each bar's width and the slot's height,
/// pixels, and the staff space.
#[derive(Debug, Clone, PartialEq)]
pub struct Geometry {
    pub widths: Vec<f64>,
    pub height: f64,
    pub spatium: f64,
    /// How many staves (two for a grand staff).
    pub staves: u8,
}

impl Geometry {
    /// The top staff's top line, from the slot's top: the staves in the
    /// middle, a little high, so dynamics and hairpins have the room below.
    pub fn staff_top(&self) -> f64 {
        let tall = if self.staves > 1 { 14.0 } else { 4.0 } * self.spatium;
        ((self.height - tall) / 2.0 - 0.5 * self.spatium).max(self.spatium)
    }

    /// The whole width.
    pub fn width(&self) -> f64 {
        self.widths.iter().sum()
    }
}

/// The colours a staff is drawn in: no paper (the item's own body shows
/// through), the music in `notes` (the track's colour, or white), the staff
/// lines in `staff` (the theme's).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Inks {
    pub notes: peniko::Color,
    pub staff: peniko::Color,
}

impl Inks {
    /// The engraver's ink map for these: neutrals to `notes` on clear paper,
    /// the staff lines (marked [`STAFF_MARK`]) to `staff`.
    fn map(self) -> Option<InkMap> {
        InkMap::from_render_config(&RenderConfig {
            background_color: peniko::Color::TRANSPARENT,
            staff_color: self.notes,
            foreground_color: self.notes,
            accents: vec![(STAFF_MARK, self.staff)],
            ..RenderConfig::default()
        })
    }
}

/// The colour staff lines are marked in before the ink map recolours them:
/// a chromatic colour the layout never draws in.
const STAFF_MARK: peniko::Color = peniko::Color::from_rgb8(1, 254, 3);

/// The staff lines in `root` (horizontal lines as wide as the system)
/// marked [`STAFF_MARK`].
fn mark_staff_lines(root: &mut SceneNode, width: f64) {
    for command in &mut root.commands {
        if let PaintCommand::Line { start, end, color, .. } = command
            && (start.y - end.y).abs() < 1e-6
            && (end.x - start.x).abs() > width * 0.98
        {
            *color = STAFF_MARK;
        }
    }
    for child in &mut root.children {
        mark_staff_lines(child, width);
    }
}

/// The highest staff line `root` drew (horizontal lines as wide as the system).
fn staff_top_of(root: &SceneNode, width: f64) -> Option<f64> {
    fn walk(node: &SceneNode, at: Affine, width: f64, top: &mut Option<f64>) {
        let at = at * node.transform;
        for command in &node.commands {
            if let PaintCommand::Line { start, end, .. } = command
                && (start.y - end.y).abs() < 1e-6
                && (end.x - start.x).abs() > width * 0.98
            {
                let y = (at * *start).y;
                *top = Some(top.map_or(y, |t: f64| t.min(y)));
            }
        }
        for child in &node.children {
            walk(child, at, width, top);
        }
    }
    let mut top = None;
    walk(root, Affine::IDENTITY, width, &mut top);
    top
}

/// A staff engraved: its recording and where its barlines fell.
pub struct Engraved {
    /// The music, in the slot's pixels from its top left.
    pub scene: anyrender::Scene,
    pub width: f64,
    pub height: f64,
    /// Each bar's end, pixels from the left, as the layout drew them.
    pub barlines: Vec<f64>,
    /// How far the barlines are from where the bars end, at most, pixels:
    /// a bar too full for its width is laid wider, and the bars after move.
    pub off: f64,
    /// Each chord's noteheads, where they are and when they sound: what a
    /// playing note is lit by, and what a tool aims at.
    pub heads: Vec<Head>,
    /// Where its top staff line is drawn, pixels from the slot's top.
    pub staff_top: Option<f64>,
}

/// One chord's noteheads on the engraving.
#[derive(Debug, Clone, PartialEq)]
pub struct Head {
    /// Each notehead's box, pixels from the slot's top left.
    pub boxes: Vec<Rect>,
    /// The bar (by index among the item's) and the ticks into it where the
    /// chord starts and how long it sounds.
    pub bar: usize,
    pub tick: u32,
    pub duration: u32,
    /// The staff (1, or 2 on a grand staff's lower).
    pub staff: u8,
}

/// SMuFL's noteheads (U+E0A0 to U+E0FF).
fn is_notehead(codepoint: char) -> bool {
    ('\u{E0A0}'..='\u{E0FF}').contains(&codepoint)
}

/// Each measure's notehead boxes, measure by measure in drawing order,
/// clustered into chords by x (left to right).
fn measure_heads(root: &SceneNode, spatium: f64) -> Vec<Vec<Vec<Rect>>> {
    fn heads_in(node: &SceneNode, at: Affine, spatium: f64, out: &mut Vec<Rect>) {
        let at = at * node.transform;
        for command in &node.commands {
            if let PaintCommand::Glyph { codepoint, position, .. } = command
                && is_notehead(*codepoint)
            {
                let p = at * *position;
                out.push(Rect::new(p.x, p.y - 0.5 * spatium, p.x + 1.18 * spatium, p.y + 0.5 * spatium));
            }
        }
        for child in &node.children {
            heads_in(child, at, spatium, out);
        }
    }
    fn walk(node: &SceneNode, at: Affine, spatium: f64, out: &mut Vec<Vec<Vec<Rect>>>) {
        let at = at * node.transform;
        if node.id.as_ref().is_some_and(|id| id.element_type == ElementType::Measure) {
            let mut boxes = Vec::new();
            heads_in(node, at * node.transform.inverse(), spatium, &mut boxes);
            boxes.sort_by(|a, b| a.x0.total_cmp(&b.x0));
            let mut chords: Vec<Vec<Rect>> = Vec::new();
            for b in boxes {
                match chords.last_mut() {
                    Some(chord) if (chord[0].x0 - b.x0).abs() < 0.6 * spatium => chord.push(b),
                    _ => chords.push(vec![b]),
                }
            }
            out.push(chords);
            return;
        }
        for child in &node.children {
            walk(child, at, spatium, out);
        }
    }
    let mut out = Vec::new();
    walk(root, Affine::IDENTITY, spatium, &mut out);
    out
}

/// Each bar's and staff's chords as the layout writes them: the primary
/// voice's (the one with most chords, as the layout picks it), by tick.
fn chords_of(score: &Score, bar: usize, staff: u8) -> Vec<(u32, u32)> {
    let Some(measure) = score.parts.first().and_then(|part| part.measures.get(bar)) else { return Vec::new() };
    let mut counts: std::collections::BTreeMap<u32, usize> = std::collections::BTreeMap::new();
    for event in &measure.events {
        if let Event::Chord(c) = event
            && c.staff == staff
            && !c.grace
        {
            *counts.entry(c.voice).or_default() += 1;
        }
    }
    let Some(voice) = counts.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0))).map(|(v, _)| v) else { return Vec::new() };
    let mut out: Vec<(u32, u32)> = measure
        .events
        .iter()
        .filter_map(|event| match event {
            Event::Chord(c) if c.staff == staff && c.voice == voice && !c.grace => Some((c.tick, c.duration)),
            _ => None,
        })
        .collect();
    out.sort_unstable();
    out.dedup_by_key(|(tick, _)| *tick);
    out
}

/// The noteheads `root` drew, matched to `score`'s chords measure by
/// measure (a measure whose chords don't match its noteheads is left out).
fn heads(root: &SceneNode, score: &Score, geometry: &Geometry) -> Vec<Head> {
    let bars = geometry.widths.len();
    let measures = measure_heads(root, geometry.spatium);
    if bars == 0 || measures.len() != bars * usize::from(geometry.staves) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (k, chords) in measures.into_iter().enumerate() {
        let (staff, bar) = ((k / bars) as u8 + 1, k % bars);
        let written = chords_of(score, bar, staff);
        if written.len() != chords.len() {
            continue;
        }
        out.extend(written.into_iter().zip(chords).map(|((tick, duration), boxes)| Head { boxes, bar, tick, duration, staff }));
    }
    out
}

/// The layout's options for one system of `geometry` with `widths` its
/// bars' springs: no page furniture, no numbers, no multirests.
fn options(geometry: &Geometry, widths: &[f64], bars: usize) -> LayoutOptions {
    let width = geometry.width();
    LayoutOptions {
        page_width: width,
        page_height: geometry.height.max(1.0) * 4.0,
        margin: 0.0,
        margins: Some(Margins { top: 0.0, right: 0.0, bottom: 0.0, left: 0.0 }),
        spatium: geometry.spatium,
        title_block_height: 0.0,
        multirest_min: usize::MAX,
        measure_numbers: MeasureNumbers { mode: MeasureNumberMode::None, ..MeasureNumbers::default() },
        page_texts: Some(Vec::new()),
        marks: MarkStyle::Classic,
        explicit: Some(ExplicitLayout {
            systems: vec![ExplicitSystem { measures: 0..bars, page: 0, staff_top: geometry.staff_top(), left: 0.0, right: width, spatium: geometry.spatium }],
            multirests: Vec::new(),
            measure_widths: widths.iter().map(|w| Some(w.max(1.0))).collect(),
        }),
        ..LayoutOptions::default()
    }
}

/// Every barline's x (vertical lines a staff tall), left to right.
fn barlines(root: &SceneNode, spatium: f64) -> Vec<f64> {
    fn walk(node: &SceneNode, at: Affine, tall: f64, out: &mut Vec<f64>) {
        let at = at * node.transform;
        for command in &node.commands {
            if let PaintCommand::Line { start, end, .. } = command
                && (start.x - end.x).abs() < 1e-6
                && ((end.y - start.y).abs() - tall).abs() < 1e-3
            {
                out.push((at * *start).x);
            }
        }
        for child in &node.children {
            walk(child, at, tall, out);
        }
    }
    let mut out = Vec::new();
    walk(root, Affine::IDENTITY, 4.0 * spatium, &mut out);
    out.sort_by(f64::total_cmp);
    out.dedup_by(|a, b| (*a - *b).abs() < 0.5 * spatium);
    out
}

/// `score` laid out at `geometry` (its root scene and barlines).
fn lay(score: &Score, geometry: &Geometry, widths: &[f64]) -> (SceneNode, Vec<f64>) {
    let laid = layout_part(score, 0, &options(geometry, widths, geometry.widths.len()));
    let found = barlines(&laid.scene, geometry.spatium);
    (laid.scene, found)
}

/// `score` engraved at `geometry` in `inks` (none: black on white).
///
/// The first bar starts with the clef, key and time: laid out once to
/// learn how wide those are, then again with the first bar that much
/// narrower, so every barline falls where its bar ends.
///
/// # Errors
/// The engraver's fonts didn't load.
pub fn engrave(score: &Score, geometry: &Geometry, inks: Option<Inks>) -> Result<Engraved, String> {
    let bars = geometry.widths.len();
    let width = geometry.width();
    let (mut root, mut found) = lay(score, geometry, &geometry.widths);
    // The prefix's width from where the first bar ended: the first bar
    // ended at P + w1·(W − P)/W.
    let w1 = geometry.widths.first().copied().unwrap_or(width);
    if bars > 1
        && let Some(first_end) = found.iter().copied().find(|x| *x > 1.0)
    {
        let prefix = ((first_end - w1) / (1.0 - w1 / width.max(1e-9))).clamp(0.0, w1 * 0.9);
        let mut widths = geometry.widths.clone();
        widths[0] = (w1 - prefix).max(1.0);
        (root, found) = lay(score, geometry, &widths);
    }
    // Where the bars should end, and how far the layout put them from it.
    let mut ends = Vec::with_capacity(bars);
    let mut x = 0.0;
    for w in &geometry.widths {
        x += w;
        ends.push(x);
    }
    let off = ends.iter().map(|end| found.iter().map(|b| (b - end).abs()).fold(f64::INFINITY, f64::min)).filter(|d| d.is_finite()).fold(0.0, f64::max);
    if inks.is_some() {
        mark_staff_lines(&mut root, width);
    }
    // The layout moves a system down for what's above it: the top staff
    // line put back where the geometry says, so every item's staff is at
    // one height in its row.
    if let Some(top) = staff_top_of(&root, width) {
        root.transform = Affine::translate((0.0, geometry.staff_top() - top)) * root.transform;
    }
    let staff_top = staff_top_of(&root, width);
    let heads = heads(&root, score, geometry);
    let scene = engraving_canvas::record(&root, inks.and_then(Inks::map))?;
    Ok(Engraved { scene, width, height: geometry.height, barlines: found, off, heads, staff_top })
}

impl Engraved {
    /// Painted in `slot` (the item's whole span, in the canvas's units under
    /// `at`), scaled from the size it was engraved at, clipped to `clip`.
    pub fn paint(&self, canvas: &mut dyn Canvas, slot: Rect, clip: Rect, at: Affine) {
        use kurbo::Shape as _;
        canvas.push_clip(at, &clip.to_path(0.1));
        let fit = Affine::translate(slot.origin().to_vec2()) * Affine::scale_non_uniform(slot.width() / self.width.max(1e-9), slot.height() / self.height.max(1e-9));
        engraving_canvas::replay(&self.scene, canvas, at * fit);
        canvas.pop();
    }
}
