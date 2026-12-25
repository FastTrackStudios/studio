//! Renderers for the staff-attached notation elements added in `chart::notations`.
//!
//! ## Skyline-based collision pass
//!
//! Models MuseScore's `Skyline` / `Autoplace` from
//! `engraving/infrastructure/skyline.{h,cpp}` and
//! `rendering/score/autoplace.cpp`. Each measure tracks two skyline lines:
//! - `north` (above-staff): the bottom edge of every placed element
//! - `south` (below-staff): the top edge of every placed element
//!
//! Adding an element: query `min_distance_to_shape_*(rect)` for the highest
//! (above) or lowest (below) y the new bbox can sit at without overlapping
//! an existing one in the same x-range. Shift the SceneNode's transform by
//! the delta and record the new bbox.
//!
//! These follow MuseScore's element-per-segment convention from `engraving/dom/`:
//! - `Dynamic` → single SMuFL glyph below the staff (mirrors `dynamic.cpp`)
//! - `StaffText` → text with optional rect frame (`stafftext.cpp` / `TextBase`)
//! - `FiguredBass` → stacked numerals above/below staff (`figuredbass.cpp`)
//! - `Hairpin` → wedge of two lines below the staff (`hairpin.cpp`)
//!
//! Volta + barline-repeat rendering live with the barline pass since they
//! integrate with system/measure layout, not with per-segment paint.

use kurbo::{Affine, Point, Rect};
use peniko::Color;

use super::select::mark_keys;
use crate::chart::notations::{Dynamic, DynamicLevel, FiguredBass, Hairpin, HairpinKind, Placement, StaffText, SuspensionFigure, Volta};
use crate::chart::{Feel, RoadSign};
use crate::engraver::layout::shape::{Shape, ShapeElement};
use crate::engraver::scene::id::{ElementType, SemanticId};
use crate::engraver::scene::node::SceneNode;
use crate::engraver::scene::paint::{FontStyle, FontWeight, PaintCommand, TextAnchor};

const DYNAMIC_COLOR: Color = super::constants::REPEAT_COLOR;
const STAFF_TEXT_COLOR: Color = super::constants::REPEAT_COLOR;
const DYNAMIC_GLYPH_SIZE_SP: f64 = 3.05;
const STAFF_TEXT_FONT_SIZE_SP: f64 = CUE_FONT_SIZE_SP;

/// The face every below-staff cue is drawn in — text cues (`"Rubato"`) and
/// instrument cues (`@bells "Bells only"`) alike: plain upright FreeSans,
/// which the chart font bundle embeds. Lyrics are FreeSans *italic*, so the
/// two stay distinct. (Text cues used to ask for "Leland Text", which has no
/// letters: every one silently fell back to the handwritten chord face.)
pub const CUE_FONT: &str = "FreeSans";
/// Cue size in staff spaces.
pub const CUE_FONT_SIZE_SP: f64 = 2.4;

#[derive(Clone)]
pub struct DynamicStackAnchor {
    pub x: f64,
    pub y_slots: Vec<f64>,
    pub fallback_gap: f64,
}

/// Layout inputs shared by every per-measure notation renderer.
#[derive(Clone)]
pub struct MeasureFrame<'a> {
    pub measure_x: f64,
    pub measure_width: f64,
    pub staff_y: f64,
    pub staff_height: f64,
    /// Baseline used by chord symbols in this measure.
    pub chord_y: f64,
    pub spatium: f64,
    pub beats_per_measure: u8,
    /// Source MusicXML measure width, in tenths, when available.
    pub source_measure_width: Option<f64>,
    /// Per-beat segment x-positions (measure-local, in points) emitted by
    /// the chord-rest layout pass. When present, beat_x() follows them, so
    /// figured-bass numerals / dynamics line up under what sounds on their
    /// beat instead of a uniform grid approximation.
    pub segment_positions: Option<&'a [f64]>,
    /// The tick each segment starts at, from the bar's start. Empty reads
    /// the segments as one a beat.
    pub segment_ticks: &'a [i32],
    pub ticks_per_beat: f64,
    /// Optional x-position for beat-1 dynamics at the start of a system.
    /// This keeps line-opening dynamics in the prefix column under the clef
    /// instead of pushing them into the first measure's rhythmic content.
    pub system_start_dynamic_x: Option<f64>,
    /// Optional margin anchor for stacked dynamics at the start of a repeated
    /// section. This keeps pass-specific dynamics visually attached to stacked
    /// section cards such as `VS 1b` / `VS 2`.
    pub section_start_dynamic_stack: Option<DynamicStackAnchor>,
}

impl<'a> MeasureFrame<'a> {
    /// X position of a 1-based beat. Uses real chord-segment positions when
    /// available, otherwise falls back to an even grid.
    fn beat_x(&self, beat: u8) -> f64 {
        if beat <= 1
            && let Some(x) = self.system_start_dynamic_x
        {
            return x;
        }

        // Segment positions are points from the bar start (the chord
        // renderer adds them to `measure_x` as they are).
        if let Some(segments) = self.segment_positions.filter(|s| !s.is_empty()) {
            let tick = f64::from(beat.max(1) - 1) * self.ticks_per_beat;
            let at = |i: usize| self.segment_ticks.get(i).map_or(i as f64 * self.ticks_per_beat, |&t| f64::from(t));
            let next = (0..segments.len()).find(|&i| at(i) >= tick - 0.5);
            return self.measure_x
                + match next {
                    Some(0) => segments[0],
                    // Between two attacks: as far along as the beat is.
                    Some(i) => {
                        let (from, to) = (at(i - 1), at(i));
                        segments[i - 1] + (segments[i] - segments[i - 1]) * ((tick - from) / (to - from)).clamp(0.0, 1.0)
                    }
                    // Past the last attack: on the way to the barline.
                    None => {
                        let last = segments.len() - 1;
                        let end = f64::from(self.beats_per_measure) * self.ticks_per_beat;
                        let along = ((tick - at(last)) / (end - at(last)).max(1.0)).clamp(0.0, 1.0);
                        segments[last] + (self.measure_width - segments[last]).max(0.0) * along
                    }
                };
        }
        let beats = self.beats_per_measure.max(1) as f64;
        let beat_clamped = (beat.max(1) as f64 - 1.0).min(beats - 1.0);
        let usable = (self.measure_width - self.spatium).max(0.0);
        self.measure_x + self.spatium * 0.5 + (beat_clamped / beats) * usable
    }

    fn source_x(&self, source_default_x: f64) -> Option<f64> {
        let width = self.source_measure_width?;
        if !width.is_finite() || width <= 0.0 {
            return None;
        }
        let ratio = (source_default_x / width).clamp(0.0, 1.0);
        Some(self.measure_x + ratio * self.measure_width)
    }

    fn source_dx(&self, source_relative_x: f64) -> Option<f64> {
        let width = self.source_measure_width?;
        if !width.is_finite() || width <= 0.0 {
            return None;
        }
        Some(source_relative_x / width * self.measure_width)
    }

    fn staff_top(&self) -> f64 {
        self.staff_y
    }

    fn staff_bottom(&self) -> f64 {
        self.staff_y + self.staff_height
    }
}

// ────────────────────────────────────────────────────────────────────────────
// Dynamics
// ────────────────────────────────────────────────────────────────────────────

/// Render classical dynamic markings. One SMuFL glyph per [`Dynamic`], placed
/// below the staff (or above if `placement = Above`) at the beat's x.
pub fn render_dynamics(dynamics: &[Dynamic], frame: &MeasureFrame<'_>, id_counter: &mut u64) -> Vec<SceneNode> {
    let mut nodes = Vec::with_capacity(dynamics.len());
    let glyph_size = frame.spatium * DYNAMIC_GLYPH_SIZE_SP;
    // Start close to the staff and let skyline autoplace move only when
    // visible ink actually collides.
    let below_y = frame.staff_bottom() + frame.spatium * 2.0;
    let above_y = frame.staff_top() - frame.spatium * 1.5;

    let stack_anchor = (dynamics.len() > 1).then_some(frame.section_start_dynamic_stack.as_ref()).flatten();

    for (dynamic_idx, dyn_) in dynamics.iter().enumerate() {
        let y = match dyn_.placement {
            Placement::Above => above_y,
            Placement::Below => below_y,
        };
        let (x, y) = if dyn_.beat == 1 {
            if let Some(anchor) = stack_anchor {
                let y = anchor.y_slots.get(dynamic_idx).copied().unwrap_or_else(|| {
                    let last = anchor.y_slots.last().copied().unwrap_or(y);
                    let overflow_idx = dynamic_idx.saturating_sub(anchor.y_slots.len().saturating_sub(1));
                    last + anchor.fallback_gap * overflow_idx as f64
                });
                (anchor.x, y)
            } else {
                (frame.beat_x(dyn_.beat), y)
            }
        } else {
            (frame.beat_x(dyn_.beat), y)
        };
        let mut paints = Vec::with_capacity(1);
        paints.push(dynamic_glyph_command(dyn_.level, x, y, glyph_size));

        let mut node = SceneNode::leaf(SemanticId::new(ElementType::Articulation, *id_counter), paints);
        node.set_element_type("dynamic");
        node.metadata.insert("dynamic_level".to_string(), dyn_.level.as_str().to_string());
        node.metadata.insert("dynamic_beat".to_string(), dyn_.beat.to_string());
        if let Some(anchor) = stack_anchor {
            node.metadata.insert("section_start_dynamic".to_string(), "true".to_string());
            node.metadata
                .insert("section_start_dynamic_stack_count".to_string(), anchor.y_slots.len().to_string());
        }
        *id_counter += 1;
        nodes.push(node);
    }

    nodes
}

fn dynamic_glyph_command(level: DynamicLevel, x: f64, y: f64, size: f64) -> PaintCommand {
    // SMuFL dynamic glyphs live in the music font (Leland) — use the same
    // named font registered by ChartFontBundle so they render in italic bold
    // matching the rest of the music notation.
    PaintCommand::text(level.smufl_glyph(), "Leland", size, Point::new(x, y), DYNAMIC_COLOR)
}

// ────────────────────────────────────────────────────────────────────────────
// Staff text (free-form directions)
// ────────────────────────────────────────────────────────────────────────────

/// Render free-form staff text. Optional rect frame matches MusicXML
/// `enclosure="rectangle"` and MuseScore's `frameType=Square` (`TextBase`).
pub fn render_staff_text(
    items: &[StaffText],
    frame: &MeasureFrame<'_>,
    text_metrics: &crate::engraver::layout::text_metrics::TextFontMetrics,
    id_counter: &mut u64,
) -> Vec<SceneNode> {
    let mut nodes = Vec::with_capacity(items.len());
    let font_size = frame.spatium * STAFF_TEXT_FONT_SIZE_SP;
    let pad_y = frame.spatium * 0.4;
    let pad_x = frame.spatium * 0.5;

    let below_baseline = frame.staff_bottom() + frame.spatium * 3.2;
    let above_baseline = frame.staff_top() - frame.spatium * 2.8;

    for item in items {
        let baseline_y = match item.placement {
            Placement::Above => above_baseline,
            Placement::Below => below_baseline,
        };
        if let Some(sign) = RoadSign::of(item) {
            let mut node = SceneNode::leaf(
                SemanticId::new(ElementType::Articulation, *id_counter),
                road_sign(sign, &item.text, frame, baseline_y),
            );
            node.set_element_type("staff_text");
            node.metadata.insert(mark_keys::WORDS.to_string(), item.text.clone());
            *id_counter += 1;
            nodes.push(node);
            continue;
        }
        let x = item
            .source_default_x
            .and_then(|source_x| frame.source_x(source_x))
            .unwrap_or_else(|| frame.beat_x(item.beat));

        let mut paints = Vec::with_capacity(2);

        if item.boxed {
            // Frame around the text — measure text first.
            let text_width = text_metrics.horizontal_advance(&item.text, font_size);
            let rect = kurbo::Rect::new(
                x - pad_x,
                baseline_y - font_size + pad_y * 0.5,
                x + text_width + pad_x,
                baseline_y + pad_y,
            );
            paints.push(PaintCommand::stroked_rect(rect, Color::BLACK, frame.spatium * 0.12));
        }

        if Feel::of(item).is_some() {
            // As the chart's own is beside its tempo: bold and black.
            paints.push(PaintCommand::Text {
                text: item.text.clone(),
                font_family: CUE_FONT.to_owned(),
                font_size,
                position: Point::new(x, baseline_y),
                color: Color::BLACK,
                anchor: TextAnchor::Start,
                weight: FontWeight::Bold,
                style: FontStyle::Normal,
            });
        } else {
            paints.push(PaintCommand::text(
                &item.text,
                CUE_FONT,
                font_size,
                Point::new(x, baseline_y),
                STAFF_TEXT_COLOR,
            ));
        }

        let mut node = SceneNode::leaf(SemanticId::new(ElementType::Articulation, *id_counter), paints);
        node.set_element_type("staff_text");
        node.metadata.insert(mark_keys::WORDS.to_string(), item.text.clone());
        node.metadata
            .insert(mark_keys::OVER.to_string(), (item.placement == Placement::Above).to_string());
        *id_counter += 1;
        nodes.push(node);
    }

    nodes
}

/// The music font's segno and coda (SMuFL `segno`, `coda`).
const SEGNO_GLYPH: &str = "\u{e047}";
const CODA_GLYPH: &str = "\u{e048}";
/// A road sign's size in staff spaces, and how wide its glyph is of that.
const ROAD_SIGN_SIZE_SP: f64 = 3.2;
const ROAD_SIGN_WIDTH: f64 = 0.75;

/// A road sign over its bar, `words` as written: a place (segno, coda) from
/// the bar's start as its sign, the coda with its name beside it; a jump and
/// `Fine` in words up to the bar's end, where they're obeyed, `To Coda` with
/// the coda's sign after it. Words wider than the bar are drawn smaller, so
/// none reads as the bar before's.
fn road_sign(sign: RoadSign, words: &str, frame: &MeasureFrame<'_>, baseline: f64) -> Vec<PaintCommand> {
    let (glyph, words) = match sign {
        RoadSign::Segno => (Some(SEGNO_GLYPH), ""),
        RoadSign::Coda => (Some(CODA_GLYPH), "Coda"),
        RoadSign::ToCoda => (Some(CODA_GLYPH), "To Coda"),
        RoadSign::Fine | RoadSign::DalSegno(_) | RoadSign::DaCapo(_) => (None, words),
    };
    let sp = frame.spatium;
    let text_width = cue_width(words) * sp * STAFF_TEXT_FONT_SIZE_SP;
    let glyph_width = if glyph.is_some() {
        sp * ROAD_SIGN_SIZE_SP * ROAD_SIGN_WIDTH
    } else {
        0.0
    };
    let gap = if glyph.is_some() && !words.is_empty() { sp * 0.4 } else { 0.0 };
    let width = glyph_width + gap + text_width;
    let scale = ((frame.measure_width - sp) / width).clamp(0.5, 1.0);
    let left = if sign.at_bar_end() {
        frame.measure_x + frame.measure_width - sp * 0.5 - width * scale
    } else {
        frame.beat_x(1)
    };
    let (glyph_x, text_x) = if sign.at_bar_end() {
        (left + (text_width + gap) * scale, left)
    } else {
        (left, left + (glyph_width + gap) * scale)
    };
    let mut paints = Vec::with_capacity(2);
    if let Some(glyph) = glyph {
        let size = sp * ROAD_SIGN_SIZE_SP * scale;
        paints.push(PaintCommand::text(
            glyph,
            "Leland",
            size,
            Point::new(glyph_x, baseline),
            STAFF_TEXT_COLOR,
        ));
    }
    if !words.is_empty() {
        let size = sp * STAFF_TEXT_FONT_SIZE_SP * scale;
        paints.push(PaintCommand::text(
            words,
            CUE_FONT,
            size,
            Point::new(text_x, baseline),
            STAFF_TEXT_COLOR,
        ));
    }
    paints
}

/// How wide `words` are in the cues' face, of its size (its metrics are
/// Helvetica's; the layout's own are the chord face's, which is narrower).
pub(super) fn cue_width(words: &str) -> f64 {
    let of = |letter: char| match letter {
        'i' | 'j' | 'l' => 0.222,
        ' ' | '.' | ',' | 'f' | 't' | 'I' => 0.278,
        'r' => 0.333,
        'c' | 'k' | 's' | 'v' | 'x' | 'y' | 'z' => 0.5,
        'F' | 'T' | 'L' | 'Z' => 0.611,
        'A' | 'B' | 'E' | 'K' | 'P' | 'S' | 'V' | 'X' | 'Y' => 0.667,
        'C' | 'D' | 'H' | 'N' | 'R' | 'U' | 'w' => 0.722,
        'G' | 'O' | 'Q' => 0.778,
        'm' | 'M' => 0.833,
        'W' => 0.944,
        _ => 0.556,
    };
    words.chars().map(of).sum()
}

// ────────────────────────────────────────────────────────────────────────────
// Tempo changes
// ────────────────────────────────────────────────────────────────────────────

/// A tempo change over the bar it lands on: the beat's note and `= 120`,
/// above the staff at the bar's start, as the header writes the opening
/// tempo (MuseScore's tempo text).
pub fn render_tempo_mark(bpm: f64, time_signature: (u8, u8), frame: &MeasureFrame<'_>, id_counter: &mut u64) -> SceneNode {
    let at = Point::new(frame.measure_x + frame.spatium * 0.4, frame.staff_top() - frame.spatium * 2.8);
    let (paints, _) = super::tempo_mark::TempoMark::of(bpm, time_signature).paints(at, frame.spatium * 1.8);
    let mut node = SceneNode::leaf(SemanticId::new(ElementType::Tempo, *id_counter), paints);
    node.set_element_type("tempo_change");
    node.metadata.insert(
        mark_keys::NUMBER.to_string(),
        format!("{:.0}", super::tempo_mark::TempoMark::of(bpm, time_signature).beats),
    );
    *id_counter += 1;
    node
}

// ────────────────────────────────────────────────────────────────────────────
// Figured bass
// ────────────────────────────────────────────────────────────────────────────

/// Render stacked figured-bass numerals. Each row stacks tightly below the
/// previous, matching MuseScore's `figuredbass.cpp` row layout (vertical
/// step ≈ 1 line-height with no extra leading).
pub fn render_figured_bass(items: &[FiguredBass], frame: &MeasureFrame<'_>, id_counter: &mut u64) -> Vec<SceneNode> {
    let mut nodes = Vec::with_capacity(items.len());
    let font_size = frame.spatium * 1.45;
    let line_step = font_size * 0.95;

    let above_baseline = frame.chord_y - font_size * 0.95;
    let below_baseline = frame.staff_bottom() + frame.spatium * 4.2;

    for item in items {
        let anchor_x = item
            .source_default_x
            .and_then(|source_x| frame.source_x(source_x))
            .unwrap_or_else(|| frame.beat_x(item.beat));
        let x = anchor_x + item.source_relative_x.and_then(|source_x| frame.source_dx(source_x)).unwrap_or(0.0);
        // For Above, the first row sits highest and successive rows go *down*.
        // For Below, the first row sits closest to the staff and rows go down.
        let top_y = match item.placement {
            Placement::Above if item.rows.len() == 1 => frame.chord_y,
            Placement::Above => above_baseline - line_step * (item.rows.len() - 1) as f64,
            Placement::Below => below_baseline,
        };

        let mut paints = Vec::with_capacity(item.rows.len() * 2);
        for (row_idx, row) in item.rows.iter().enumerate() {
            let row_y = top_y + line_step * row_idx as f64;
            let mut row_x = x;
            if !row.accidental.is_empty() {
                paints.push(PaintCommand::text(
                    &row.accidental,
                    "Leland",
                    font_size,
                    Point::new(row_x, row_y),
                    Color::BLACK,
                ));
                row_x += font_size * 0.4;
            }
            if !row.text.is_empty() {
                paints.push(PaintCommand::text(
                    &row.text,
                    "MuseJazz Text",
                    font_size,
                    Point::new(row_x, row_y),
                    Color::BLACK,
                ));
            }
        }

        let mut node = SceneNode::leaf(SemanticId::new(ElementType::Articulation, *id_counter), paints);
        node.set_element_type("figured_bass");
        *id_counter += 1;
        nodes.push(node);
    }

    nodes
}

/// Render suspension figures (`4-3`, `2-3`, `3`) in the plain text font
/// (`FreeSans` — the chord font Leland Text has no digit glyphs).
///
/// Two layouts depending on `SuspensionFigure::standalone`:
/// - attached (`Eb2`, `F4-3`): a superscript at 80% of the chord root size,
///   hugging the upper-right of its chord symbol (matched via `chord_bounds`),
///   so it reads as `Eb²` / `F⁴⁻³`.
/// - standalone (`Bb // 4-3`, `F 4-3 ///`): its own chord-row symbol at full
///   chord size, placed at the figure's beat column — the held chord sounds
///   underneath without printing its name.
///
/// One scene node per figure, matching the order of `items` so callers can zip.
pub fn render_suspensions(
    items: &[SuspensionFigure],
    frame: &MeasureFrame<'_>,
    chord_root_size: f64,
    chord_bounds: &[Rect],
    id_counter: &mut u64,
) -> Vec<SceneNode> {
    let mut nodes = Vec::with_capacity(items.len());
    let gap = frame.spatium * 0.25;
    let below_y = frame.staff_bottom() + frame.spatium * 4.2;

    for item in items {
        let beat_x = frame.beat_x(item.beat);
        let (font_size, x, baseline) = if item.standalone {
            // Own chord-row symbol at the beat column, full chord size. Use a
            // measure-local grid fraction rather than beat_x(): in slash-filled
            // measures the segment table can place a late beat far outside the
            // bar, but a figure over "beat 3" just wants 3/N across the measure.
            let beats = f64::from(frame.beats_per_measure.max(1));
            let frac = ((f64::from(item.beat.max(1)) - 1.0) / beats).clamp(0.0, 1.0);
            let gx = frame.measure_x + frame.spatium * 0.5 + frac * frame.measure_width;
            let y = match item.placement {
                Placement::Above => frame.chord_y,
                Placement::Below => below_y,
            };
            (chord_root_size * 0.78, gx, y)
        } else {
            // Attached superscript hugging the chord whose left edge sits
            // closest to the figure's beat.
            let size = chord_root_size * 0.66;
            let chord = chord_bounds.iter().min_by(|a, b| {
                (a.x0 - beat_x)
                    .abs()
                    .partial_cmp(&(b.x0 - beat_x).abs())
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            match (chord, item.placement) {
                (Some(b), Placement::Above) => (size, b.x1 + gap, b.y0 + size),
                (Some(b), Placement::Below) => (size, b.x1 + gap, below_y),
                (None, Placement::Above) => (size, beat_x, frame.chord_y - size * 0.36),
                (None, Placement::Below) => (size, beat_x, below_y),
            }
        };
        let paints = vec![PaintCommand::text(
            &item.figure,
            "FreeSans",
            font_size,
            Point::new(x, baseline),
            Color::BLACK,
        )];
        // Oblique the figure by shearing geometrically rather than relying on
        // `font-style: italic` — FreeSans has no italic face, so resvg (PNG)
        // synthesizes a slant but svg2pdf (PDF) leaves it upright, making the
        // two exports disagree. A baseline-anchored x-shear slants identically
        // in both. shear ≈ tan(11°).
        let shear = 0.2_f64;
        let skew = Affine::new([1.0, 0.0, -shear, 1.0, shear * baseline, 0.0]);
        let mut node = SceneNode::leaf(SemanticId::new(ElementType::Articulation, *id_counter), paints).with_transform(skew);
        node.set_element_type("suspension");
        *id_counter += 1;
        nodes.push(node);
    }

    nodes
}

// ────────────────────────────────────────────────────────────────────────────
// Volta (1st / 2nd ending bracket)
// ────────────────────────────────────────────────────────────────────────────

/// Render a volta bracket starting at this measure. Renders only the leading
/// segment — the bracket within the measure it begins in. Multi-measure
/// voltas need spanner stitching across systems (MuseScore's `Volta` runs
/// through `SLine` → `VoltaSegment`); a follow-up pass after system layout
/// will extend the bracket across subsequent measures.
pub fn render_volta(volta: &Volta, frame: &MeasureFrame, id_counter: &mut u64) -> SceneNode {
    render_volta_span(
        volta,
        frame,
        frame.measure_x + frame.measure_width,
        volta.length_measures <= 1,
        false,
        id_counter,
    )
}

pub fn render_volta_span(
    volta: &Volta,
    frame: &MeasureFrame,
    x_end: f64,
    closes_in_system: bool,
    continued: bool,
    id_counter: &mut u64,
) -> SceneNode {
    let stroke = frame.spatium * 0.16;
    // MuseScore Sid::voltaPosAbove ≈ -3 sp from staff top, hook = 1.9 sp.
    //
    // This is a starting position, not a final one: `autoplace_node` lifts the
    // bracket clear of the chord symbols and anything else already in the
    // skyline. It only ever moves things *further* away, though, so starting
    // twelve spatia up — as this did — put the bracket in the page header and
    // left it there.
    let bracket_y = frame.staff_top() - frame.spatium * 3.0;
    let hook_y = bracket_y + frame.spatium * 1.5;
    let x_start = frame.measure_x;

    let mut paints = Vec::with_capacity(4);
    // Left hook (down) — not on a bracket carried over a system break,
    // which takes up again with just its line.
    if !continued {
        paints.push(PaintCommand::line(
            Point::new(x_start, bracket_y),
            Point::new(x_start, hook_y),
            Color::BLACK,
            stroke,
        ));
    }
    // Horizontal top.
    paints.push(PaintCommand::line(
        Point::new(x_start, bracket_y),
        Point::new(x_end, bracket_y),
        Color::BLACK,
        stroke,
    ));

    // Right hook only if this volta finishes within this system, and is
    // closed (the caller says; the last ending is left open).
    if closes_in_system {
        paints.push(PaintCommand::line(
            Point::new(x_end, bracket_y),
            Point::new(x_end, hook_y),
            Color::BLACK,
            stroke,
        ));
    }

    // Label text ("1.", "2.", or user-supplied); printed once, at the start.
    let label = if continued {
        String::new()
    } else if volta.label.is_empty() {
        let mut s = String::new();
        for (i, n) in volta.numbers.iter().enumerate() {
            if i > 0 {
                s.push_str(", ");
            }
            s.push_str(&n.to_string());
        }
        if !s.is_empty() {
            s.push('.');
        }
        s
    } else {
        volta.label.clone()
    };
    if !label.is_empty() {
        let label_size = frame.spatium * 1.8;
        // In the chart's text face: Leland Text isn't loaded where a chart
        // is drawn in a window, and the label went missing there.
        paints.push(PaintCommand::text(
            label,
            "FreeSans",
            label_size,
            Point::new(x_start + frame.spatium * 0.4, bracket_y + label_size * 0.9),
            Color::BLACK,
        ));
    }

    let mut node = SceneNode::leaf(SemanticId::new(ElementType::Articulation, *id_counter), paints);
    node.set_element_type("volta");
    node.metadata.insert(
        mark_keys::NUMBER.to_string(),
        volta.numbers.first().copied().unwrap_or(1).to_string(),
    );
    *id_counter += 1;
    node
}

// ────────────────────────────────────────────────────────────────────────────
// Hairpins (single-measure only for now)
// ────────────────────────────────────────────────────────────────────────────

/// Render a crescendo / decrescendo hairpin confined to a single measure.
///
/// Cross-measure hairpins need spanner machinery (system-level path layout in
/// MuseScore's `hairpin.cpp` / `HairpinSegment`); those are skipped here and
/// will be handled by a follow-up that runs after measure layout completes.
pub fn render_hairpins(hairpins: &[(Hairpin, u16)], frame: &MeasureFrame<'_>, id_counter: &mut u64) -> Vec<SceneNode> {
    hairpins
        .iter()
        .filter_map(|(hp, bars_in)| {
            let node = render_hairpin_segment(hp, *bars_in, frame, *id_counter)?;
            *id_counter += 1;
            Some(node)
        })
        .collect()
}

/// The part of a hairpin that falls in this bar, `bars_in` bars after the
/// one it starts in.
///
/// A hairpin runs from the start of its first beat to the end of its last
/// (`hairpin < 1..4` fills a 4/4 bar), and opens evenly over its whole
/// length: a wedge over three bars is a third open at the first barline,
/// whatever line each bar is on. `None` when this bar is past its end.
pub fn render_hairpin_segment(hp: &Hairpin, bars_in: u16, frame: &MeasureFrame<'_>, id: u64) -> Option<SceneNode> {
    if bars_in > hp.end_measure_offset {
        return None;
    }
    // Wedge opening = 1.2sp (MuseScore: `Sid::hairpinHeight`).
    let opening = frame.spatium * 1.2;
    let stroke = frame.spatium * 0.12;
    let pad = frame.spatium * 0.3;
    let y = match hp.placement {
        Placement::Above => frame.staff_top() - frame.spatium * 2.5,
        Placement::Below => frame.staff_bottom() + frame.spatium * 4.0,
    };
    let beats = f64::from(frame.beats_per_measure.max(1));
    // Positions along the hairpin, in beats from its start.
    let start_beat = f64::from(hp.start_beat.max(1)) - 1.0;
    let end_beat = f64::from(hp.end_beat.max(1)).min(beats);
    let total = (f64::from(hp.end_measure_offset) * beats + end_beat - start_beat).max(0.5);
    let here_from = f64::from(bars_in) * beats - start_beat;
    let (t0, x0) = if bars_in == 0 {
        (0.0, frame.measure_x.max(frame.beat_x(hp.start_beat.max(1))))
    } else {
        (here_from / total, frame.measure_x + pad)
    };
    let bar_end_x = frame.measure_x + frame.measure_width - pad;
    let (t1, x1) = if bars_in == hp.end_measure_offset {
        let x = if end_beat >= beats {
            bar_end_x
        } else {
            frame.beat_x(hp.end_beat.saturating_add(1)) - pad
        };
        (1.0, x)
    } else {
        ((here_from + beats) / total, bar_end_x)
    };
    let x1 = x1.max(x0 + frame.spatium);
    let open_at = |t: f64| match hp.kind {
        HairpinKind::Crescendo => opening * t.clamp(0.0, 1.0),
        HairpinKind::Decrescendo => opening * (1.0 - t.clamp(0.0, 1.0)),
    };
    let (a, b) = (open_at(t0) / 2.0, open_at(t1) / 2.0);
    let paints = vec![
        PaintCommand::line(Point::new(x0, y - a), Point::new(x1, y - b), Color::BLACK, stroke),
        PaintCommand::line(Point::new(x0, y + a), Point::new(x1, y + b), Color::BLACK, stroke),
    ];
    let mut node = SceneNode::leaf(SemanticId::new(ElementType::Articulation, id), paints);
    node.set_element_type("hairpin");
    Some(node)
}

/// Every hairpin sounding in bar `measure` of `measures`, with how many
/// bars after its own it is: the ones it starts, and the ones started in
/// an earlier bar that run on through it.
#[must_use]
pub fn hairpins_through(measures: &[crate::chart::Measure], measure: usize) -> Vec<(Hairpin, u16)> {
    const LONGEST_SPAN: usize = 64;
    (measure.saturating_sub(LONGEST_SPAN)..=measure)
        .filter_map(|start| measures.get(start).map(|m| (start, m)))
        .flat_map(|(start, m)| {
            let bars_in = (measure - start) as u16;
            m.hairpins
                .iter()
                .filter(move |hp| hp.end_measure_offset >= bars_in)
                .map(move |hp| (hp.clone(), bars_in))
        })
        .collect()
}

// ────────────────────────────────────────────────────────────────────────────
// Skyline-based autoplace
// ────────────────────────────────────────────────────────────────────────────

/// Per-measure skyline used by [`autoplace_node`] to push successive
/// notation elements out of each other's way. Mirrors MuseScore's
/// `engraving::Skyline` (north + south lines of placed shapes).
#[derive(Default)]
pub struct MeasureSkyline {
    /// Above-staff shapes placed so far (in world coordinates).
    above: Vec<Shape>,
    /// Below-staff shapes placed so far.
    below: Vec<Shape>,
}

impl MeasureSkyline {
    pub fn new() -> Self {
        Self::default()
    }

    /// Seed the skyline with an immovable rect (notes, staff, slashes, etc.)
    /// so newly placed notation elements steer around it.
    pub fn add_above(&mut self, r: Rect) {
        self.add_shape_above(Shape::from_rect(r));
    }
    pub fn add_below(&mut self, r: Rect) {
        self.add_shape_below(Shape::from_rect(r));
    }

    pub fn add_shape_above(&mut self, shape: Shape) {
        if !shape.is_empty() {
            self.above.push(shape);
        }
    }

    pub fn add_shape_below(&mut self, shape: Shape) {
        if !shape.is_empty() {
            self.below.push(shape);
        }
    }

    /// The lowest thing on it that something below must clear.
    pub fn bottom(&self) -> f64 {
        self.below.iter().map(|shape| shape.bbox().y1).fold(f64::NEG_INFINITY, f64::max)
    }

    fn min_distance_to_shape_above(&self, shape: &Shape, horizontal_clearance: f64) -> f64 {
        self.above
            .iter()
            .map(|obstacle| shape.min_vertical_distance(obstacle, horizontal_clearance))
            .filter(|distance| distance.is_finite())
            .fold(f64::NEG_INFINITY, f64::max)
    }

    fn min_distance_to_shape_below(&self, shape: &Shape, horizontal_clearance: f64) -> f64 {
        self.below
            .iter()
            .map(|obstacle| obstacle.min_vertical_distance(shape, horizontal_clearance))
            .filter(|distance| distance.is_finite())
            .fold(f64::NEG_INFINITY, f64::max)
    }
}

pub fn add_scene_obstacles(skyline: &mut MeasureSkyline, node: &SceneNode, transform: Affine, add_above: bool, add_below: bool) {
    fn visit(skyline: &mut MeasureSkyline, node: &SceneNode, transform: Affine, add_above: bool, add_below: bool) {
        let transform = transform * node.transform;
        if node.id.as_ref().is_some_and(|id| id.element_type == ElementType::StaffLines) {
            return;
        }

        for command in &node.commands {
            if let Some(rect) = command_collision_rect(command) {
                let rect = transform.transform_rect_bbox(rect);
                if !rect.is_zero_area() {
                    if add_above {
                        skyline.add_above(rect);
                    }
                    if add_below {
                        skyline.add_below(rect);
                    }
                }
            }
        }

        for child in &node.children {
            visit(skyline, child, transform, add_above, add_below);
        }
    }

    visit(skyline, node, transform, add_above, add_below);
}

pub fn scene_ink_bounds(node: &SceneNode, transform: Affine) -> Option<Rect> {
    fn visit(node: &SceneNode, transform: Affine, bounds: &mut Option<Rect>) {
        let transform = transform * node.transform;
        if node.id.as_ref().is_some_and(|id| id.element_type == ElementType::StaffLines) {
            return;
        }

        for command in &node.commands {
            if let Some(rect) = command_collision_rect(command) {
                let rect = transform.transform_rect_bbox(rect);
                if !rect.is_zero_area() {
                    *bounds = Some(bounds.map_or(rect, |current| current.union(rect)));
                }
            }
        }

        for child in &node.children {
            visit(child, transform, bounds);
        }
    }

    let mut bounds = None;
    visit(node, transform, &mut bounds);
    bounds
}

pub(super) fn command_collision_rect(cmd: &PaintCommand) -> Option<Rect> {
    use crate::engraver::scene::paint::PaintCommand;
    match cmd {
        PaintCommand::Text {
            text,
            font_size,
            position,
            anchor,
            font_family,
            weight,
            style,
            ..
        } => {
            // The width it prints at. The bundle carries no bold face: a
            // bold line runs about a twelfth wider than its upright one.
            let italic = matches!(style, crate::engraver::scene::paint::FontStyle::Italic);
            let bold = if matches!(weight, crate::engraver::scene::paint::FontWeight::Bold) {
                1.08
            } else {
                1.0
            };
            let w = crate::engraver::fonts::ChartFontBundle::shared().map_or_else(
                |_| text.chars().count() as f64 * font_size * 0.48,
                |fonts| fonts.text_outline(text, font_family, *font_size, italic).1 * bold,
            );
            let h = font_size;
            let (x0, x1) = match anchor {
                crate::engraver::scene::paint::TextAnchor::Start => (position.x, position.x + w),
                crate::engraver::scene::paint::TextAnchor::Middle => (position.x - w * 0.5, position.x + w * 0.5),
                crate::engraver::scene::paint::TextAnchor::End => (position.x - w, position.x),
            };
            Some(Rect::new(x0, position.y - h * 0.65, x1, position.y + h * 0.1))
        }
        PaintCommand::Glyph {
            codepoint, position, size, ..
        } => {
            let ink = crate::engraver::fonts::ChartFontBundle::shared()
                .ok()
                .and_then(|fonts| fonts.glyph_ink(*codepoint));
            if let Some(ink) = ink {
                return Some(ink.scale_from_origin(*size) + position.to_vec2());
            }
            let half = size * 0.6;
            Some(Rect::new(
                position.x - half,
                position.y - half,
                position.x + half,
                position.y + half,
            ))
        }
        // A straight line's box has no area, and would drop out of the shape
        // (a volta's top line and hooks did, so a repeat count sat under the
        // bracket): it takes its stroke's thickness.
        PaintCommand::Line { start, end, width, .. } => Some(Rect::from_points(*start, *end).inflate(width * 0.5, width * 0.5)),
        other => other.bounding_box(),
    }
}

/// Estimate a shape for a SceneNode based on its paint commands. Unlike a
/// single bbox, this preserves separate text/frame/line rectangles so unrelated
/// vertical slices can tuck past each other like MuseScore shapes.
/// The box round everything `node` and its children print.
pub(crate) fn ink_box(node: &SceneNode) -> Option<Rect> {
    let own = node.commands.iter().filter_map(command_collision_rect);
    let children = node.children.iter().filter_map(ink_box);
    let all = own.chain(children).reduce(|a, b| a.union(b))?;
    Some(node.transform.transform_rect_bbox(all))
}

fn estimate_node_shape(node: &crate::engraver::scene::node::SceneNode) -> Option<Shape> {
    let mut elements = Vec::new();
    for cmd in &node.commands {
        if let Some(rect) = command_collision_rect(cmd) {
            let rect = node.transform.transform_rect_bbox(rect);
            if !rect.is_zero_area() {
                elements.push(ShapeElement::new(rect));
            }
        }
    }

    if elements.is_empty() {
        None
    } else {
        Some(Shape::from_elements(elements))
    }
}

/// Translate every paint command in a node by `(dx, dy)`. Used by the
/// autoplace pass to push an element out of the skyline without rebuilding
/// it. Affects Text / Glyph / Line / Rect / Circle / Ellipse / Fill /
/// Stroke.
pub(super) fn shift_node_xy(node: &mut crate::engraver::scene::node::SceneNode, dx: f64, dy: f64) {
    use crate::engraver::scene::paint::PaintCommand;
    for cmd in node.commands.iter_mut() {
        match cmd {
            PaintCommand::Text { position, .. } | PaintCommand::Glyph { position, .. } => {
                position.x += dx;
                position.y += dy;
            }
            PaintCommand::Line { start, end, .. } => {
                start.x += dx;
                start.y += dy;
                end.x += dx;
                end.y += dy;
            }
            PaintCommand::Rect { rect, .. } => {
                rect.x0 += dx;
                rect.x1 += dx;
                rect.y0 += dy;
                rect.y1 += dy;
            }
            PaintCommand::Circle { center, .. } | PaintCommand::Ellipse { center, .. } => {
                center.x += dx;
                center.y += dy;
            }
            PaintCommand::Fill { path, .. } | PaintCommand::Stroke { path, .. } => {
                let shifted = Affine::translate((dx, dy)) * path.clone();
                *path = shifted;
            }
        }
    }
}

fn node_scale_anchor(node: &crate::engraver::scene::node::SceneNode) -> Option<Point> {
    for cmd in &node.commands {
        match cmd {
            PaintCommand::Text { position, .. } | PaintCommand::Glyph { position, .. } => {
                return Some(*position);
            }
            PaintCommand::Line { start, .. } => return Some(*start),
            PaintCommand::Rect { rect, .. } => return Some(Point::new(rect.x0, rect.y0)),
            PaintCommand::Circle { center, .. } | PaintCommand::Ellipse { center, .. } => {
                return Some(*center);
            }
            PaintCommand::Fill { .. } | PaintCommand::Stroke { .. } => {}
        }
    }
    None
}

fn scale_point_around(point: &mut Point, anchor: Point, scale: f64) {
    point.x = anchor.x + (point.x - anchor.x) * scale;
    point.y = anchor.y + (point.y - anchor.y) * scale;
}

fn scale_node_around_anchor(node: &mut crate::engraver::scene::node::SceneNode, anchor: Point, scale: f64) {
    for cmd in node.commands.iter_mut() {
        match cmd {
            PaintCommand::Text { position, font_size, .. } => {
                scale_point_around(position, anchor, scale);
                *font_size *= scale;
            }
            PaintCommand::Glyph { position, size, .. } => {
                scale_point_around(position, anchor, scale);
                *size *= scale;
            }
            PaintCommand::Line { start, end, width, .. } => {
                scale_point_around(start, anchor, scale);
                scale_point_around(end, anchor, scale);
                *width *= scale;
            }
            PaintCommand::Rect { rect, stroke_width, .. } => {
                let mut p0 = Point::new(rect.x0, rect.y0);
                let mut p1 = Point::new(rect.x1, rect.y1);
                scale_point_around(&mut p0, anchor, scale);
                scale_point_around(&mut p1, anchor, scale);
                rect.x0 = p0.x.min(p1.x);
                rect.y0 = p0.y.min(p1.y);
                rect.x1 = p0.x.max(p1.x);
                rect.y1 = p0.y.max(p1.y);
                *stroke_width *= scale;
            }
            PaintCommand::Circle { center, radius, .. } => {
                scale_point_around(center, anchor, scale);
                *radius *= scale;
            }
            PaintCommand::Ellipse {
                center,
                radius_x,
                radius_y,
                ..
            } => {
                scale_point_around(center, anchor, scale);
                *radius_x *= scale;
                *radius_y *= scale;
            }
            PaintCommand::Fill { path, .. } | PaintCommand::Stroke { path, .. } => {
                let affine = Affine::translate((anchor.x, anchor.y)) * Affine::scale(scale) * Affine::translate((-anchor.x, -anchor.y));
                *path = affine * path.clone();
            }
        }
    }
}

/// Lay a bar's below-staff items out in rows so none overlaps another.
///
/// `nodes` come in priority order — the dynamic first, then text cues, then
/// instrument cues. Each keeps its own anchor x (the bar start or its beat)
/// unless something is already there on the row: then it moves right of
/// that item, if it still ends inside the bar (`bar_right`); otherwise it
/// tries the next row, and opens a new row at its anchor when none has room.
/// Rows are top-aligned, one tallest-item apart. Nothing is shrunk — an item
/// longer than the bar keeps its size and runs on past the barline (the
/// system skyline moves the next bar's items clear of it) — but never past
/// `line_right`, the end of the line: a cue on a line's last beat moves left
/// to end there rather than run off the page. One longer than the line is
/// made as small as it needs, from the line's start.
pub fn stack_below_staff_rows(
    nodes: Vec<crate::engraver::scene::node::SceneNode>,
    bar_right: f64,
    (line_left, line_right): (f64, f64),
    gap: f64,
    row_gap: f64,
) -> Vec<crate::engraver::scene::node::SceneNode> {
    let boxed: Vec<_> = nodes
        .into_iter()
        .map(|mut node| {
            let over = estimate_node_shape(&node).map(|shape| shape.bbox());
            if let Some(rect) = over.filter(|rect| rect.width() > line_right - line_left) {
                shift_node_xy(&mut node, line_left - rect.x0, 0.0);
                shrink_node_to_max_right(&mut node, line_right, 0.2);
            }
            let bbox = estimate_node_shape(&node).map(|s| s.bbox());
            let baseline = node_baseline(&node);
            (node, bbox.zip(baseline))
        })
        .collect();
    let placed = boxed.iter().filter(|(_, b)| b.is_some()).count();
    if placed < 2 {
        return boxed
            .into_iter()
            .map(|(mut node, shape)| {
                if let Some((rect, _)) = shape
                    && rect.x1 > line_right
                {
                    shift_node_xy(&mut node, line_right - rect.x1, 0.0);
                }
                node
            })
            .collect();
    }
    // Rows share a baseline: the lowest natural one, so nothing moves up
    // into the staff. A row is one line of the largest text apart.
    let first_baseline = boxed
        .iter()
        .filter_map(|(_, b)| b.map(|(_, y)| y))
        .fold(f64::NEG_INFINITY, f64::max);
    let pitch = boxed
        .iter()
        .flat_map(|(n, _)| n.commands.iter())
        .filter_map(|c| match c {
            PaintCommand::Text { font_size, .. } => Some(*font_size),
            _ => None,
        })
        .fold(0.0, f64::max)
        .max(row_gap)
        + row_gap;
    // The right edge of the ink already on each row.
    let mut rows: Vec<f64> = Vec::new();
    boxed
        .into_iter()
        .map(|(mut node, shape)| {
            let Some((rect, baseline)) = shape else {
                return node;
            };
            let width = rect.width();
            let slot = rows.iter().enumerate().find_map(|(i, &right)| {
                let x = rect.x0.max(right + gap);
                // One that has to move left to end on the line needs the room there too.
                let fits = right + gap + width <= line_right;
                (fits && (x + width <= bar_right || x <= rect.x0)).then_some((i, x))
            });
            let (row, x) = slot.unwrap_or_else(|| {
                rows.push(f64::NEG_INFINITY);
                (rows.len() - 1, rect.x0)
            });
            let x = x.min(line_right - width).max(rows[row] + gap);
            rows[row] = x + width;
            let dy = first_baseline + pitch * row as f64 - baseline;
            shift_node_xy(&mut node, x - rect.x0, dy);
            node
        })
        .collect()
}

/// The baseline of a node's first text run or glyph.
fn node_baseline(node: &crate::engraver::scene::node::SceneNode) -> Option<f64> {
    node.commands.iter().find_map(|c| match c {
        PaintCommand::Text { position, .. } | PaintCommand::Glyph { position, .. } => Some((node.transform * *position).y),
        _ => None,
    })
}

pub fn shrink_node_to_max_right(node: &mut crate::engraver::scene::node::SceneNode, max_right: f64, min_scale: f64) {
    let Some(anchor) = node_scale_anchor(node) else {
        return;
    };
    let Some(shape) = estimate_node_shape(node) else {
        return;
    };
    let bbox = shape.bbox();
    if bbox.x1 <= max_right {
        return;
    }
    let overflow_width = (bbox.x1 - anchor.x).max(1.0);
    let available_width = (max_right - anchor.x).max(1.0);
    let scale = (available_width / overflow_width).clamp(min_scale, 1.0);
    if scale < 1.0 {
        scale_node_around_anchor(node, anchor, scale);
    }
}

fn placement_dy(shape: &Shape, skyline: &MeasureSkyline, above: bool, min_gap: f64) -> f64 {
    if above {
        let distance = skyline.min_distance_to_shape_above(shape, min_gap);
        if distance.is_finite() && distance > -min_gap {
            -(distance + min_gap)
        } else {
            0.0
        }
    } else {
        let distance = skyline.min_distance_to_shape_below(shape, min_gap);
        if distance.is_finite() && distance > -min_gap {
            distance + min_gap
        } else {
            0.0
        }
    }
}

/// How far `nodes` rise together to stand `gap` clear of the ink above the
/// staff: what the one with the least room needs, 0 when none is in the way.
#[must_use]
pub fn lift_over(skyline: &MeasureSkyline, nodes: &[&SceneNode], gap: f64) -> f64 {
    nodes
        .iter()
        .filter_map(|node| estimate_node_shape(node))
        .map(|shape| -placement_dy(&shape, skyline, true, gap))
        .fold(0.0, f64::max)
}

/// Add `node` to the scene, shifting it vertically away from anything
/// already in the skyline that overlaps its x-range. Returns `true` if
/// the node was successfully placed.
///
/// `above` = true means the element belongs to the north (above-staff)
/// skyline, false = south (below-staff). `min_gap` is added on top of
/// the raw clearance so neighbours don't kiss.
pub fn autoplace_node(
    skyline: &mut MeasureSkyline,
    mut node: crate::engraver::scene::node::SceneNode,
    above: bool,
    min_gap: f64,
) -> Option<crate::engraver::scene::node::SceneNode> {
    let shape = estimate_node_shape(&node)?;
    let dy = placement_dy(&shape, skyline, above, min_gap);
    if dy.abs() > f64::EPSILON {
        shift_node_xy(&mut node, 0.0, dy);
    }
    let final_shape = shape.translate(Point::new(0.0, dy));
    if above {
        skyline.add_shape_above(final_shape);
    } else {
        skyline.add_shape_below(final_shape);
    }
    Some(node)
}

/// Place text-like notation, shrinking it when its full-size footprint would
/// need to move too far to avoid chord symbols, staff lines, or prior text.
pub fn autoplace_text_node(
    skyline: &mut MeasureSkyline,
    node: crate::engraver::scene::node::SceneNode,
    above: bool,
    min_gap: f64,
    max_displacement_before_shrink: f64,
) -> Option<crate::engraver::scene::node::SceneNode> {
    let anchor = node_scale_anchor(&node)?;
    let whole = node.clone();
    let mut selected: Option<(crate::engraver::scene::node::SceneNode, Shape, f64)> = None;

    for scale in [1.0, 0.9, 0.8, 0.7, 0.6] {
        let mut candidate = node.clone();
        if scale < 1.0 {
            scale_node_around_anchor(&mut candidate, anchor, scale);
        }
        let shape = estimate_node_shape(&candidate)?;
        let dy = placement_dy(&shape, skyline, above, min_gap);
        selected = Some((candidate, shape, dy));
        if dy.abs() <= max_displacement_before_shrink {
            break;
        }
    }

    let (mut node, mut shape, mut dy) = selected?;
    // Smaller is of no use over high notes: it stands clear of them at its own size.
    if dy.abs() > max_displacement_before_shrink {
        shape = estimate_node_shape(&whole)?;
        dy = placement_dy(&shape, skyline, above, min_gap);
        node = whole;
    }
    if dy.abs() > f64::EPSILON {
        shift_node_xy(&mut node, 0.0, dy);
    }
    let final_shape = shape.translate(Point::new(0.0, dy));
    if above {
        skyline.add_shape_above(final_shape);
    } else {
        skyline.add_shape_below(final_shape);
    }
    Some(node)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chart::notations::FiguredBassRow;

    /// A volta's lines are obstacles: text placed after it under its top
    /// line (a repeat count over the 1st ending's closing barline) is pushed
    /// above the bracket, not left inside it.
    #[test]
    fn text_clears_a_volta_bracket_placed_before_it() {
        let frame = test_frame();
        let mut skyline = MeasureSkyline::new();
        let volta = Volta {
            numbers: vec![1],
            label: String::new(),
            length_measures: 1,
        };
        let bracket = render_volta_span(&volta, &frame, 220.0, true, false, &mut 0);
        let line_y = frame.staff_top() - frame.spatium * 3.0;
        autoplace_node(&mut skyline, bracket, true, 1.0).expect("bracket placed");

        let count = SceneNode::leaf(
            SemanticId::new(ElementType::RehearsalMark, 1),
            vec![PaintCommand::text(
                "x2",
                "FreeSans",
                20.0,
                Point::new(190.0, line_y + 12.0),
                Color::BLACK,
            )],
        );
        let placed = autoplace_node(&mut skyline, count, true, 1.0).expect("count placed");
        let PaintCommand::Text { position, .. } = &placed.commands[0] else {
            panic!("text")
        };
        assert!(
            position.y + 20.0 * 0.1 < line_y,
            "the count's baseline {} should sit above the bracket line at {line_y}",
            position.y
        );
    }

    /// A plain one-measure frame: the geometry these tests do not vary.
    fn test_frame() -> MeasureFrame<'static> {
        MeasureFrame {
            measure_x: 100.0,
            measure_width: 120.0,
            staff_y: 40.0,
            staff_height: 40.0,
            chord_y: 20.0,
            spatium: 10.0,
            beats_per_measure: 4,
            source_measure_width: None,
            segment_positions: None,
            segment_ticks: &[],
            ticks_per_beat: 480.0,
            system_start_dynamic_x: None,
            section_start_dynamic_stack: None,
        }
    }

    #[test]
    fn classical_dynamics_render_red() {
        let dynamics = [Dynamic {
            level: DynamicLevel::Mf,
            beat: 1,
            placement: Placement::Below,
        }];
        let frame = test_frame();
        let mut id_counter = 1;

        let nodes = render_dynamics(&dynamics, &frame, &mut id_counter);

        let [node] = nodes.as_slice() else {
            panic!("expected one rendered dynamic");
        };
        let [PaintCommand::Text { color, .. }] = node.commands.as_slice() else {
            panic!("expected dynamic to render as a text glyph");
        };
        assert_eq!(*color, DYNAMIC_COLOR);
    }

    #[test]
    fn classical_dynamics_render_larger_by_default() {
        let dynamics = [Dynamic {
            level: DynamicLevel::Mf,
            beat: 1,
            placement: Placement::Below,
        }];
        let frame = test_frame();
        let mut id_counter = 1;

        let nodes = render_dynamics(&dynamics, &frame, &mut id_counter);

        let [node] = nodes.as_slice() else {
            panic!("expected one rendered dynamic");
        };
        let [PaintCommand::Text { font_size, .. }] = node.commands.as_slice() else {
            panic!("expected dynamic to render as a text glyph");
        };
        assert_eq!(*font_size, frame.spatium * DYNAMIC_GLYPH_SIZE_SP);
    }

    #[test]
    fn swing_and_straight_print_bold_and_black() {
        let said = |text: &str| StaffText {
            text: text.to_string(),
            beat: 1,
            placement: Placement::Above,
            source_default_x: None,
            boxed: false,
            bold: false,
            italic: false,
        };
        let text_metrics = crate::engraver::layout::text_metrics::TextFontMetrics::new(std::sync::Arc::new(Vec::new()));
        let nodes = render_staff_text(
            &[said("Swing"), said("Straight"), said("Let ring")],
            &test_frame(),
            &text_metrics,
            &mut 1,
        );
        let printed: Vec<_> = nodes
            .iter()
            .flat_map(|node| &node.commands)
            .filter_map(|command| match command {
                PaintCommand::Text { text, color, weight, .. } => {
                    Some((text.as_str(), *color == Color::BLACK && *weight == FontWeight::Bold))
                }
                _ => None,
            })
            .collect();
        assert_eq!(printed, [("Swing", true), ("Straight", true), ("Let ring", false)]);
    }

    #[test]
    fn staff_text_renders_red() {
        let items = [StaffText {
            text: "Cresc. <...<...<".to_string(),
            beat: 1,
            placement: Placement::Below,
            source_default_x: None,
            boxed: false,
            bold: false,
            italic: false,
        }];
        let frame = test_frame();
        let text_metrics = crate::engraver::layout::text_metrics::TextFontMetrics::new(std::sync::Arc::new(Vec::new()));
        let mut id_counter = 1;

        let nodes = render_staff_text(&items, &frame, &text_metrics, &mut id_counter);

        let [node] = nodes.as_slice() else {
            panic!("expected one rendered staff text node");
        };
        let text_color = node.commands.iter().find_map(|command| {
            if let PaintCommand::Text { color, .. } = command {
                Some(*color)
            } else {
                None
            }
        });
        assert_eq!(text_color, Some(STAFF_TEXT_COLOR));
    }

    /// Where each text of a sign is drawn, `(text, face, x, size)`, in a bar of
    /// `test_frame`.
    fn sign_drawn(words: &str) -> Vec<(String, String, f64, f64)> {
        let item = StaffText {
            text: words.to_owned(),
            beat: 1,
            placement: Placement::Above,
            source_default_x: None,
            boxed: false,
            bold: false,
            italic: false,
        };
        let text_metrics = crate::engraver::layout::text_metrics::TextFontMetrics::new(std::sync::Arc::new(Vec::new()));
        let nodes = render_staff_text(&[item], &test_frame(), &text_metrics, &mut 1);
        nodes[0]
            .commands
            .iter()
            .filter_map(|command| match command {
                PaintCommand::Text {
                    text,
                    font_family,
                    position,
                    font_size,
                    ..
                } => Some((text.clone(), font_family.clone(), position.x, *font_size)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_segno_and_a_coda_are_drawn_as_signs_from_the_bar_s_start() {
        let frame = test_frame();
        let segno = sign_drawn("Segno");
        assert_eq!(segno.len(), 1);
        assert_eq!((segno[0].0.as_str(), segno[0].1.as_str()), (SEGNO_GLYPH, "Leland"));
        assert_eq!(segno[0].2, frame.beat_x(1));
        let coda = sign_drawn("Coda");
        assert_eq!((coda[0].0.as_str(), coda[1].0.as_str()), (CODA_GLYPH, "Coda"));
        assert!(coda[0].2 < coda[1].2);
    }

    #[test]
    fn a_jump_is_drawn_up_to_the_bar_s_end() {
        let frame = test_frame();
        let (middle, end) = (frame.measure_x + frame.measure_width * 0.5, frame.measure_x + frame.measure_width);
        let to_coda = sign_drawn("To Coda");
        assert_eq!((to_coda[0].0.as_str(), to_coda[1].0.as_str()), (CODA_GLYPH, "To Coda"));
        assert!(
            to_coda[1].2 < to_coda[0].2 && to_coda[0].2 > middle && to_coda[0].2 < end,
            "{to_coda:?}"
        );
        // Helvetica's `To Coda` is 3.835 of its size: the sign clears it, at
        // the size a narrow bar shrinks them both to.
        let words_end = to_coda[1].2 + 3.835 * to_coda[1].3;
        assert!(
            to_coda[0].2 > words_end,
            "the sign at {} after words up to {words_end}",
            to_coda[0].2
        );
        for words in ["Fine", "D.S. al Coda", "D.C."] {
            let drawn = sign_drawn(words);
            assert_eq!(drawn[0].0, words);
            assert!(drawn[0].2 >= frame.measure_x && drawn[0].2 < end, "{drawn:?}");
        }
    }

    #[test]
    fn staff_text_renders_larger_by_default() {
        let items = [StaffText {
            text: "Full Groove Now >>>".to_string(),
            beat: 1,
            placement: Placement::Below,
            source_default_x: None,
            boxed: false,
            bold: false,
            italic: false,
        }];
        let frame = test_frame();
        let text_metrics = crate::engraver::layout::text_metrics::TextFontMetrics::new(std::sync::Arc::new(Vec::new()));
        let mut id_counter = 1;

        let nodes = render_staff_text(&items, &frame, &text_metrics, &mut id_counter);

        let [node] = nodes.as_slice() else {
            panic!("expected one rendered staff text node");
        };
        let font_size = node.commands.iter().find_map(|command| {
            if let PaintCommand::Text { font_size, .. } = command {
                Some(*font_size)
            } else {
                None
            }
        });
        assert_eq!(font_size, Some(frame.spatium * STAFF_TEXT_FONT_SIZE_SP));
    }

    #[test]
    fn repeated_section_start_dynamics_can_stack_under_section_cards() {
        let dynamics = [
            Dynamic {
                level: DynamicLevel::Mf,
                beat: 1,
                placement: Placement::Below,
            },
            Dynamic {
                level: DynamicLevel::F,
                beat: 1,
                placement: Placement::Below,
            },
        ];
        let frame = MeasureFrame {
            measure_x: 100.0,
            measure_width: 120.0,
            staff_y: 40.0,
            staff_height: 40.0,
            chord_y: 20.0,
            spatium: 10.0,
            beats_per_measure: 4,
            source_measure_width: None,
            segment_positions: None,
            segment_ticks: &[],
            ticks_per_beat: 480.0,
            system_start_dynamic_x: Some(40.0),
            section_start_dynamic_stack: Some(DynamicStackAnchor {
                x: 24.0,
                y_slots: vec![92.0, 128.0],
                fallback_gap: 18.0,
            }),
        };
        let mut id_counter = 1;

        let nodes = render_dynamics(&dynamics, &frame, &mut id_counter);

        let positions: Vec<Point> = nodes
            .iter()
            .map(|node| {
                let [PaintCommand::Text { position, .. }] = node.commands.as_slice() else {
                    panic!("expected dynamic to render as a text glyph");
                };
                *position
            })
            .collect();
        assert_eq!(positions, vec![Point::new(24.0, 92.0), Point::new(24.0, 128.0)]);
    }

    #[test]
    fn figured_bass_uses_source_default_x_when_available() {
        let items = [FiguredBass {
            rows: vec![FiguredBassRow {
                accidental: "#".to_string(),
                text: "4-3".to_string(),
            }],
            beat: 1,
            placement: Placement::Above,
            source_default_x: Some(136.0),
            source_relative_x: None,
        }];
        let frame = MeasureFrame {
            measure_x: 100.0,
            measure_width: 200.0,
            staff_y: 40.0,
            staff_height: 40.0,
            chord_y: 20.0,
            spatium: 10.0,
            beats_per_measure: 6,
            source_measure_width: Some(272.0),
            segment_positions: None,
            segment_ticks: &[],
            ticks_per_beat: 480.0,
            system_start_dynamic_x: None,
            section_start_dynamic_stack: None,
        };
        let mut id_counter = 1;

        let nodes = render_figured_bass(&items, &frame, &mut id_counter);
        let [node] = nodes.as_slice() else {
            panic!("expected one rendered figured-bass node");
        };
        let PaintCommand::Text { position, .. } = &node.commands[0] else {
            panic!("expected figured bass to render text");
        };

        assert!(
            (position.x - 200.0).abs() < f64::EPSILON,
            "default-x 136 in source width 272 should map to measure midpoint"
        );
        assert!(
            position.y < frame.staff_y,
            "figured bass should render in the chord-symbol lane above the staff"
        );
    }
}
