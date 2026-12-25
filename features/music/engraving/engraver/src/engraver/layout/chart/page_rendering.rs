//! Page rendering utilities for chart layout.
//!
//! This module provides functions for drawing page elements:
//! staff lines, barlines, backgrounds, footers, and headers.

use super::count_in_renderer::{self, CountInBeatGeometry, CountInSnippetConfig};
use crate::engraver::layout::orchestrator::PageMargins;
use crate::engraver::layout::tlayout::BarlineType;
use crate::engraver::scene::node::SceneNode;
use crate::engraver::scene::paint::{FontStyle, FontWeight, PaintCommand, TextAnchor};
use kurbo::Rect;
use peniko::Color;

/// Staff line thickness as a fraction of spatium.
///
/// FastTrack charts use thin 0.05-spatium staff lines to keep dense rhythm
/// charts readable at page scale.
pub const STAFF_LINE_THICKNESS_RATIO: f64 = 0.05;

/// Thin barline thickness as a fraction of spatium.
/// Engraving convention: ~0.16 (MuseScore default).
pub const BARLINE_THIN_RATIO: f64 = 0.16;

/// Thick (end / final / repeat) barline thickness as a fraction of spatium.
/// Engraving convention: ~0.5 spatium.
pub const BARLINE_THICK_RATIO: f64 = 0.5;

/// Draw staff lines at the given position with default thickness.
///
/// Draws 5 horizontal lines at standard staff spacing.
/// Thickness is calculated as `spatium * STAFF_LINE_THICKNESS_RATIO`.
///
/// # Arguments
/// * `x` - Left edge X position
/// * `y` - Top line Y position
/// * `width` - Staff width
/// * `spatium` - Staff space (distance between lines)
#[must_use]
pub fn draw_staff_lines(x: f64, y: f64, width: f64, spatium: f64) -> Vec<PaintCommand> {
    let thickness = spatium * STAFF_LINE_THICKNESS_RATIO;
    draw_staff_lines_with_thickness(x, y, width, spatium, thickness)
}

/// Draw staff lines at the given position with custom thickness.
///
/// Draws 5 horizontal lines at standard staff spacing.
///
/// # Arguments
/// * `x` - Left edge X position
/// * `y` - Top line Y position
/// * `width` - Staff width
/// * `spatium` - Staff space (distance between lines)
/// * `thickness` - Line thickness in points
#[must_use]
pub fn draw_staff_lines_with_thickness(x: f64, y: f64, width: f64, spatium: f64, thickness: f64) -> Vec<PaintCommand> {
    let mut commands = Vec::new();

    for i in 0..5 {
        let line_y = y + i as f64 * spatium;
        commands.push(PaintCommand::line(
            kurbo::Point::new(x, line_y),
            kurbo::Point::new(x + width, line_y),
            Color::BLACK,
            thickness,
        ));
    }

    commands
}

/// Draw a barline at the given position.
///
/// Supports single, double, and end barlines. `spatium` is the active staff
/// space (points) — barline thickness scales with it so lines stay visible
/// at small staff sizes and proportional at large ones.
#[must_use]
pub fn draw_barline(x: f64, y: f64, height: f64, barline_type: BarlineType, spatium: f64) -> SceneNode {
    let mut commands = Vec::new();
    let thin = spatium * BARLINE_THIN_RATIO;
    let thick = spatium * BARLINE_THICK_RATIO;
    // Double-barline spacing also scales with spatium (about half a space).
    let double_gap = spatium * 0.6;
    // End-barline gap between thin and thick lines.
    let end_gap = spatium * 1.0;

    match barline_type {
        BarlineType::Single => {
            commands.push(PaintCommand::line(
                kurbo::Point::new(x, y),
                kurbo::Point::new(x, y + height),
                Color::BLACK,
                thin,
            ));
        }
        BarlineType::Double => {
            commands.push(PaintCommand::line(
                kurbo::Point::new(x - double_gap, y),
                kurbo::Point::new(x - double_gap, y + height),
                Color::BLACK,
                thin,
            ));
            commands.push(PaintCommand::line(
                kurbo::Point::new(x, y),
                kurbo::Point::new(x, y + height),
                Color::BLACK,
                thin,
            ));
        }
        BarlineType::End => {
            commands.push(PaintCommand::line(
                kurbo::Point::new(x - end_gap, y),
                kurbo::Point::new(x - end_gap, y + height),
                Color::BLACK,
                thin,
            ));
            commands.push(PaintCommand::line(
                kurbo::Point::new(x, y),
                kurbo::Point::new(x, y + height),
                Color::BLACK,
                thick,
            ));
        }
        BarlineType::EndRepeat => {
            draw_bracket_repeat(&mut commands, x, y, height, spatium, false);
        }
        BarlineType::StartRepeat => {
            draw_bracket_repeat(&mut commands, x, y, height, spatium, true);
        }
        BarlineType::Dashed => {
            let dash = spatium * 0.45;
            let gap = spatium * 0.3;
            let mut cy = y;
            while cy < y + height {
                let end = (cy + dash).min(y + height);
                commands.push(PaintCommand::line(
                    kurbo::Point::new(x, cy),
                    kurbo::Point::new(x, end),
                    Color::BLACK,
                    thin,
                ));
                cy = end + gap;
            }
        }
        _ => {
            commands.push(PaintCommand::line(
                kurbo::Point::new(x, y),
                kurbo::Point::new(x, y + height),
                Color::BLACK,
                thin,
            ));
        }
    }

    SceneNode::anonymous_leaf(commands)
}

fn draw_bracket_repeat(commands: &mut Vec<PaintCommand>, x: f64, staff_y: f64, staff_height: f64, spatium: f64, opens_right: bool) {
    let red = super::constants::REPEAT_COLOR;
    let stroke = spatium * 0.34;
    let top = staff_y - spatium * 0.5;
    let bottom = staff_y + staff_height + spatium * 0.5;
    let arm = spatium * 1.0;
    let dir = if opens_right { 1.0 } else { -1.0 };
    let dot_x = x + dir * spatium * 0.85;

    commands.push(PaintCommand::line(
        kurbo::Point::new(x, top),
        kurbo::Point::new(x, bottom),
        red,
        stroke,
    ));
    commands.push(PaintCommand::line(
        kurbo::Point::new(x, top),
        kurbo::Point::new(x + dir * arm, top - arm),
        red,
        stroke,
    ));
    commands.push(PaintCommand::line(
        kurbo::Point::new(x, bottom),
        kurbo::Point::new(x + dir * arm, bottom + arm),
        red,
        stroke,
    ));
    draw_repeat_dots_with_color(commands, dot_x, staff_y, spatium, red);
}

fn draw_repeat_dots_with_color(commands: &mut Vec<PaintCommand>, dot_x: f64, staff_y: f64, spatium: f64, color: Color) {
    let dot_radius = spatium * 0.18;
    // Caller passes `y = staff top`; centre the dot pair on staff lines 2 & 4
    // of a 5-line staff (i.e. ±0.5 spatium from the middle line).
    let staff_height_estimate = spatium * 4.0;
    let middle_y = staff_y + staff_height_estimate / 2.0;
    let upper = middle_y - spatium * 0.5;
    let lower = middle_y + spatium * 0.5;
    commands.push(PaintCommand::filled_circle(kurbo::Point::new(dot_x, upper), dot_radius, color));
    commands.push(PaintCommand::filled_circle(kurbo::Point::new(dot_x, lower), dot_radius, color));
}

/// Add page background (paper with shadow).
pub fn add_page_background(root: &mut SceneNode, page_x: f64, page_y: f64, page_width: f64, page_height: f64) {
    let shadow_offset = 4.0;

    // Shadow
    root.add_child(SceneNode::anonymous_leaf(vec![PaintCommand::filled_rect(
        Rect::new(
            page_x + shadow_offset,
            page_y + shadow_offset,
            page_x + shadow_offset + page_width,
            page_y + shadow_offset + page_height,
        ),
        Color::from_rgb8(180, 180, 180),
    )]));

    // White paper
    root.add_child(SceneNode::anonymous_leaf(vec![PaintCommand::filled_rect(
        Rect::new(page_x, page_y, page_x + page_width, page_y + page_height),
        Color::WHITE,
    )]));
}

/// Add simple snippet background (white box only, no shadow).
pub fn add_snippet_background(root: &mut SceneNode, page_x: f64, page_y: f64, page_width: f64, page_height: f64) {
    // Just white paper, no shadow
    root.add_child(SceneNode::anonymous_leaf(vec![PaintCommand::filled_rect(
        Rect::new(page_x, page_y, page_x + page_width, page_y + page_height),
        Color::WHITE,
    )]));
}

/// What a swung chart says beside its tempo.
const SWING: &str = "Swing";

const FOOT_GRAY: Color = Color::from_rgb8(160, 160, 160);

/// A line of small text on the page's edge, over or under the music.
fn edge_text(text: &str, at: kurbo::Point, anchor: TextAnchor, font_size: f64, color: Color) -> PaintCommand {
    PaintCommand::Text {
        text: text.to_string(),
        font_family: "sans-serif".to_string(),
        font_size,
        position: at,
        color,
        anchor,
        weight: FontWeight::Normal,
        style: FontStyle::Normal,
    }
}

/// `size`, or what sets `text` between the page's edges.
fn fits(text: &str, size: f64, page_width: f64) -> f64 {
    let width = super::lyric_lane::upright().horizontal_advance(text, size);
    size * ((page_width - 40.0) / width.max(1.0)).clamp(0.05, 1.0)
}

/// The title and the page's number, in the top margin of every page after
/// the first: over the music, which stays where it is.
pub fn add_running_head(
    root: &mut SceneNode,
    page_x: f64,
    page_y: f64,
    page_width: f64,
    margins: &PageMargins,
    title: &str,
    page_number: u32,
) {
    let y = page_y + (margins.top * 0.6).min(22.0);
    let right = kurbo::Point::new(page_x + page_width - margins.right, y);
    let middle = kurbo::Point::new(page_x + page_width / 2.0, y);
    let ink = Color::from_rgb8(90, 90, 90);
    // A long title ends before the number does.
    let room = (page_width / 2.0 - margins.right - 24.0) * 2.0;
    let most = (room / (9.0 * 0.6)).max(8.0) as usize;
    let title = if title.chars().count() > most {
        let kept: String = title.chars().take(most - 1).collect();
        format!("{}…", kept.trim_end())
    } else {
        title.to_owned()
    };
    root.add_child(SceneNode::anonymous_leaf(vec![
        edge_text(&title, middle, TextAnchor::Middle, 9.0, ink),
        edge_text(&page_number.to_string(), right, TextAnchor::End, 9.0, ink),
    ]));
}

/// The chart's own footer, where the app's stands; blank for none.
pub fn add_own_footer(root: &mut SceneNode, page_x: f64, page_y: f64, page_width: f64, page_height: f64, words: &str) {
    if words.is_empty() {
        return;
    }
    let at = kurbo::Point::new(page_x + page_width / 2.0, page_y + page_height - 15.0);
    root.add_child(SceneNode::anonymous_leaf(vec![edge_text(
        words,
        at,
        TextAnchor::Middle,
        fits(words, 8.0, page_width),
        FOOT_GRAY,
    )]));
}

/// Add page footer: "Created with Keyflow – FastTrackStudio" and the version.
pub fn add_page_footer(root: &mut SceneNode, page_x: f64, page_y: f64, page_width: f64, page_height: f64) {
    let footer_text = "Created with Keyflow – FastTrackStudio";
    let version_text = concat!("v", env!("CARGO_PKG_VERSION"));
    let font_size = 8.0;
    let version_font_size = 6.0;
    let footer_y = page_y + page_height - 15.0; // 15 points from bottom
    let center_x = page_x + page_width / 2.0;

    // Rough monospace-ish width estimate so the version subscript sits just to
    // the right of the centered main text.
    let footer_width = footer_text.chars().count() as f64 * font_size * 0.5;
    let version_x = center_x + footer_width / 2.0 + 3.0;
    let version_y = footer_y + 2.0; // dropped baseline -> subscript

    let color = Color::from_rgb8(160, 160, 160); // Light gray
    root.add_child(SceneNode::anonymous_leaf(vec![
        PaintCommand::Text {
            text: footer_text.to_string(),
            font_family: "sans-serif".to_string(),
            font_size,
            position: kurbo::Point::new(center_x, footer_y),
            color,
            anchor: TextAnchor::Middle,
            weight: FontWeight::Normal,
            style: FontStyle::Normal,
        },
        PaintCommand::Text {
            text: version_text.to_string(),
            font_family: "sans-serif".to_string(),
            font_size: version_font_size,
            position: kurbo::Point::new(version_x, version_y),
            color,
            anchor: TextAnchor::Start,
            weight: FontWeight::Normal,
            style: FontStyle::Normal,
        },
    ]));
}

/// The transcriber's credit — "Transcribed by Cody Wright" — on its own
/// line just above the footer, centred and in the footer's grey sans so it
/// reads as part of it.
pub fn add_transcriber_credit(root: &mut SceneNode, page_x: f64, page_y: f64, page_width: f64, page_height: f64, transcriber: &str) {
    let font_size = 8.0;
    // The footer's baseline is 15pt up; one line above it.
    let y = page_y + page_height - 15.0 - font_size * 1.35;
    let text = format!("Transcribed by {transcriber}");
    root.add_child(SceneNode::anonymous_leaf(vec![PaintCommand::Text {
        font_size: fits(&text, font_size, page_width),
        text,
        font_family: "sans-serif".to_string(),
        position: kurbo::Point::new(page_x + page_width / 2.0, y),
        color: Color::from_rgb8(160, 160, 160),
        anchor: TextAnchor::Middle,
        weight: FontWeight::Normal,
        style: FontStyle::Normal,
    }]));
}

/// Configuration for count-in snippet in header.
#[derive(Debug, Clone, Default)]
pub struct CountInHeaderConfig {
    /// Number of count-in measures (0 means no count-in).
    pub num_measures: usize,
    /// Beats per measure (numerator of time signature).
    pub beats_per_measure: u8,
    /// Beat unit (denominator of time signature).
    pub beat_unit: u8,
    /// Whether there's a pushed chord on beat 1 that spills into the count-in.
    /// When true, extra vertical space is added above the count-in for chord rendering.
    pub has_pushed_chord: bool,
    /// Per-measure labels rendered above each measure in the snippet (e.g.
    /// `["1","2"]` for an LotF-style count-in). Empty means no labels.
    pub measure_numbers: Vec<String>,
}

/// Space between the header's content and the first system.
const HEADER_BOTTOM_PADDING: f64 = 35.0;

/// How far above the header's end the count-in snippet's beat numbers must
/// end: the first system's chord symbols (a bold "1" or "4/1" is the tallest)
/// stand in the last of the padding, their tops about 37 pt above the header's
/// end, and the numbers want a few points of air over them (measured on the
/// 6/8 chart of the browser check, before and after, at phone width).
const COUNT_IN_CLEARANCE: f64 = 42.0;

/// Parameters for [`add_title_header_with_count_in`].
pub struct TitleHeaderParams<'a> {
    pub root: &'a mut SceneNode,
    pub page_x: f64,
    pub page_y: f64,
    pub page_width: f64,
    pub margins: &'a PageMargins,
    pub spatium: f64,
    pub metadata: &'a crate::SongMetadata,
    pub tempo: Option<&'a crate::time::Tempo>,
    /// The opening meter: it says which note the tempo is printed in.
    pub time_signature: (u8, u8),
    /// It says "Swing" beside the tempo.
    pub swings: bool,
    pub count_in: Option<&'a CountInHeaderConfig>,
    /// The header of a screen's column, where every row taken is a line of
    /// music off the screen: the title smaller, the part's name and version
    /// on one line, and the music close under it.
    pub compact: bool,
}

/// A chart's title, where it fits its line; and in a compact header.
const TITLE_SIZE: f64 = 34.0;
const COMPACT_TITLE_SIZE: f64 = 24.0;

/// [`HEADER_BOTTOM_PADDING`] and [`COUNT_IN_CLEARANCE`] of a compact header:
/// the first section's capsule reaches about 8 pt over the header's end.
const COMPACT_BOTTOM_PADDING: f64 = 16.0;
const COMPACT_COUNT_IN_CLEARANCE: f64 = 12.0;

/// Add title header section with optional count-in snippet.
///
/// Renders title, part name, composer/artist, tempo, and (when configured)
/// a compact count-in snippet next to the tempo indicator.
///
/// Returns `(header_height, count_in_beat_geometries)`.
pub fn add_title_header_with_count_in(params: TitleHeaderParams<'_>) -> (f64, Vec<CountInBeatGeometry>) {
    let TitleHeaderParams {
        root,
        page_x,
        page_y,
        page_width,
        margins,
        spatium,
        metadata,
        tempo,
        time_signature,
        swings,
        count_in,
        compact,
    } = params;
    // Skip the header when there is nothing authored to put in it — NOT
    // merely when there is no title. A chart that names only its tempo
    // or only its writer has a header worth drawing, and gating on the
    // title threw both away: `120bpm` on its own engraved a bare measure
    // with no tempo mark anywhere.
    //
    // `part_name` is deliberately not part of this test. It defaults to
    // "Master Rhythm", so counting it would make the header unskippable
    // and stamp MASTER RHYTHM / V1 across a chart whose author has typed
    // nothing but a time signature.
    let has_header_content = metadata.title.is_some()
        || metadata.artist.is_some()
        || metadata.composer.is_some()
        || metadata.subtitle.is_some()
        || tempo.is_some();
    if !has_header_content {
        return (0.0, Vec::new());
    }

    let mut commands = Vec::new();
    let center_x = page_x + page_width / 2.0;
    let right_x = page_x + page_width - margins.right;
    let left_x = page_x + margins.left;

    let frame_top_y = page_y + margins.top;

    // Header padding for better visual breathing room
    let header_top_padding = if compact { 0.0 } else { 8.0 }; // Extra space before title
    let title_size = if compact { COMPACT_TITLE_SIZE } else { TITLE_SIZE };

    // Title (large, bold, centered) - at the very top of the header. One too
    // long for the line at that size is set smaller, to reach edge to edge.
    let quoted_title = metadata.title.as_ref().map(|t| format!("\u{201c}{t}\u{201d}"));
    // The bold is about a twelfth wider than the upright it is measured by.
    let title_width = quoted_title.as_deref().map_or(0.0, |title| {
        super::lyric_lane::upright().horizontal_advance(title, title_size) * 1.08
    });
    let title_font_size = title_size * ((right_x - left_x) / title_width.max(1.0)).min(1.0);
    // A compact header starts at the top of the title's capitals, not of its em.
    let title_y = frame_top_y + header_top_padding + title_font_size * if compact { 0.78 } else { 1.0 };

    // Determine part name - default to "Master Rhythm" if not specified
    let part_name = metadata.part_name.as_deref().unwrap_or("Master Rhythm");
    let is_master_rhythm = part_name.eq_ignore_ascii_case("master rhythm");

    // For Master Rhythm, split into two lines and render in bold caps
    let part_name_lines: Vec<String> = if is_master_rhythm && !compact {
        vec!["MASTER".to_string(), "RHYTHM".to_string()]
    } else {
        vec![part_name.to_uppercase()]
    };

    let small_font_size = 11.0;
    // A part's name too long for its half of the line is set smaller.
    let part_width = part_name_lines
        .iter()
        .map(|line| super::lyric_lane::upright().horizontal_advance(line, small_font_size) * 1.08)
        .fold(1.0_f64, f64::max);
    let part_font_size = small_font_size * ((right_x - left_x) * 0.55 / part_width).min(1.0);
    let composer_text = metadata.composer.as_ref().or(metadata.artist.as_ref());

    // Detect overlap between centered title and the left part-name / right
    // composer text. Without measured metrics we estimate widths from char
    // counts. When either side encroaches on the title's bounding box we
    // push the title onto its own row to avoid visual collision.
    //
    // Avg widths picked conservatively (slightly wide) so we err on the
    // side of stacking rather than overlapping.
    fn approx_text_width(s: &str, font_size: f64) -> f64 {
        s.chars().count() as f64 * font_size * 0.6
    }

    let title_width_est = approx_text_width(quoted_title.as_deref().unwrap_or_default(), title_font_size);
    let title_half = title_width_est / 2.0;
    let version = metadata.version.unwrap_or(1);
    let version_text = format!("V{version}");
    // Beside the part's name in a compact header, else under it.
    let version_x = if compact {
        let name = part_name_lines
            .first()
            .map_or(0.0, |name| super::lyric_lane::upright().horizontal_advance(name, part_font_size));
        left_x + name + small_font_size * 0.5
    } else {
        left_x
    };
    let left_text_width_est = if compact {
        version_x - left_x + approx_text_width(&version_text, small_font_size)
    } else {
        part_name_lines
            .iter()
            .map(|l| approx_text_width(l, part_font_size))
            .fold(0.0_f64, f64::max)
    };
    let right_text_width_est = composer_text.map(|c| approx_text_width(c, small_font_size)).unwrap_or(0.0);

    let gap = 10.0_f64; // minimum gap between side text and title
    let left_intrudes = left_x + left_text_width_est + gap > center_x - title_half;
    let right_intrudes = center_x + title_half + gap > right_x - right_text_width_est;
    // A subtitle is under the title, beside the rows under the part's name
    // (RHYTHM, V1) and the second writer on: one that reaches them goes
    // above them, as a title that reaches them does. One wider than the
    // line is set smaller.
    let upright = super::lyric_lane::upright();
    let subtitle_width = metadata
        .subtitle
        .as_deref()
        .map_or(0.0, |subtitle| upright.horizontal_advance(subtitle.trim(), 12.0));
    let subtitle_font_size = 12.0 * ((right_x - left_x) / subtitle_width.max(1.0)).min(1.0);
    let subtitle_half = subtitle_width / 2.0 * (subtitle_font_size / 12.0);
    let writers_width = composer_text.map_or(0.0, |writers| {
        let width = |writer: &str| upright.horizontal_advance(writer.trim(), small_font_size);
        writers.split(',').map(width).fold(0.0, f64::max)
    });
    let second_writer = composer_text.is_some_and(|writers| writers.contains(','));
    let subtitle_intrudes = subtitle_width > 0.0
        && ((!compact && left_x + left_text_width_est + gap > center_x - subtitle_half)
            || (second_writer && center_x + subtitle_half + gap > right_x - writers_width));
    let title_needs_own_row = left_intrudes || right_intrudes || subtitle_intrudes;
    // Writers too long for what the part's name leaves are set smaller.
    let writers_font_size = small_font_size * ((right_x - left_x - left_text_width_est - gap) / writers_width.max(1.0)).clamp(0.1, 1.0);

    if let Some(quoted_title) = quoted_title {
        commands.push(PaintCommand::Text {
            text: quoted_title,
            font_family: "FreeSans".to_string(),
            font_size: title_font_size,
            position: kurbo::Point::new(center_x, title_y),
            color: Color::BLACK,
            anchor: TextAnchor::Middle,
            weight: FontWeight::Bold,
            style: FontStyle::Normal,
        });
    }

    // Part name (left) and Composer/Artist (right). If the title doesn't fit
    // on the same row, drop the side text below the title's baseline.
    // Subtitle (if any) renders centered below the title, so when stacking
    // we also push past it to keep part-name from colliding.
    let title_vertical_middle = title_y - (title_font_size * 0.35);
    let subtitle_font_size_ref = 12.0;
    let has_subtitle_meta = metadata.subtitle.as_ref().map(|s| !s.trim().is_empty()).unwrap_or(false);
    let part_start_y = if title_needs_own_row {
        let mut y = title_y + small_font_size + 4.0;
        let subtitle_row = 0.22 * title_font_size + subtitle_font_size_ref + 1.0;
        // A compact header's subtitle shares its row with them where it fits.
        let subtitle_half = metadata
            .subtitle
            .as_deref()
            .map_or(0.0, |s| approx_text_width(s.trim(), subtitle_font_size_ref) / 2.0);
        let beside_subtitle = compact
            && left_x + left_text_width_est + gap < center_x - subtitle_half
            && center_x + subtitle_half + gap < right_x - right_text_width_est;
        if has_subtitle_meta && beside_subtitle {
            y = title_y + subtitle_row;
        } else if has_subtitle_meta {
            y += subtitle_row;
        }
        y
    } else {
        title_vertical_middle + small_font_size * 0.35
    };

    // Part name - left aligned, bold font
    for (i, line) in part_name_lines.iter().enumerate() {
        let line_y = part_start_y + (i as f64 * (small_font_size + 2.0));
        commands.push(PaintCommand::Text {
            text: line.clone(),
            font_family: "FreeSans".to_string(),
            font_size: part_font_size,
            position: kurbo::Point::new(left_x, line_y),
            color: Color::BLACK,
            anchor: TextAnchor::Start,
            weight: FontWeight::Bold,
            style: FontStyle::Normal,
        });
    }

    // Version - below part name, dark gray, not bold
    let version_y = if compact {
        part_start_y
    } else {
        part_start_y + (part_name_lines.len() as f64 * (small_font_size + 2.0))
    };
    commands.push(PaintCommand::Text {
        text: version_text.clone(),
        font_family: "sans-serif".to_string(),
        font_size: small_font_size,
        position: kurbo::Point::new(version_x, version_y),
        color: Color::from_rgb8(100, 100, 100),
        anchor: TextAnchor::Start,
        weight: FontWeight::Normal,
        style: FontStyle::Normal,
    });

    // Tempo indicator - below version with padding
    // Extra space is added when there's a pushed chord that spills into the count-in
    let has_pushed_chord = count_in.is_some_and(|c| c.has_pushed_chord);
    let tempo_padding = if has_pushed_chord { 20.0 } else { 6.0 };
    let tempo_y = version_y + small_font_size + tempo_padding;
    let tempo_font_size = 12.0;
    // The tempo's row under its baseline: a compact header leaves its note no slack.
    let under_tempo = if compact { 4.0 } else { tempo_font_size };

    // Track tempo text width for count-in positioning. When there's no
    // tempo, the count-in still needs somewhere to land that isn't on top
    // of the part-name column — push it past the widest part-name line +
    // "V{version}" so the snippet always starts to the right of that block.
    let part_name_width = part_name_lines
        .iter()
        .map(|l| approx_text_width(l, part_font_size))
        .fold(0.0_f64, f64::max);
    let part_name_block_width = part_name_width.max(approx_text_width(&version_text, small_font_size));
    let mut tempo_end_x = left_x + part_name_block_width + 16.0;

    let mut tempo_rect = None;
    if let Some(tempo_val) = tempo {
        let mark = super::tempo_mark::TempoMark::of(tempo_val.bpm(), time_signature);
        let (paints, width) = mark.paints(kurbo::Point::new(left_x, tempo_y), tempo_font_size);
        commands.extend(paints);
        tempo_end_x = left_x + width;
        tempo_rect = Some(kurbo::Rect::new(
            left_x,
            tempo_y - tempo_font_size,
            tempo_end_x,
            tempo_y + under_tempo,
        ));
    }
    if swings {
        let at = if tempo.is_some() { tempo_end_x + 8.0 } else { left_x };
        commands.push(PaintCommand::Text {
            text: SWING.to_string(),
            font_family: "FreeSans".to_string(),
            font_size: tempo_font_size,
            position: kurbo::Point::new(at, tempo_y),
            color: Color::BLACK,
            anchor: TextAnchor::Start,
            weight: FontWeight::Bold,
            style: FontStyle::Normal,
        });
        tempo_end_x = tempo_end_x.max(at + super::lyric_lane::upright().horizontal_advance(SWING, tempo_font_size) * 1.08);
    }

    // Add commands accumulated so far
    if !commands.is_empty() {
        // Where its title is (or would be: a chart with none yet) and its
        // tempo, for a view that has them pressed.
        let said = |rect: kurbo::Rect| format!("{},{},{},{}", rect.x0, rect.y0, rect.x1, rect.y1);
        let half = title_half.max(title_font_size * 2.5);
        let title_rect = kurbo::Rect::new(
            center_x - half,
            title_y - title_font_size * 0.85,
            center_x + half,
            title_y + title_font_size * 0.25,
        );
        let mut header =
            SceneNode::anonymous_leaf(commands).with_metadata(crate::engraver::scene::metadata_keys::HEADER_TITLE, said(title_rect));
        if let Some(rect) = tempo_rect {
            header = header.with_metadata(crate::engraver::scene::metadata_keys::HEADER_TEMPO, said(rect));
        }
        root.add_child(header);
    }

    // Render count-in snippet next to tempo indicator
    let mut count_in_beat_geos = Vec::new();
    // How far the snippet reaches below the header's own block, to be made
    // room for only when it can't be moved clear of the music (see below).
    let mut count_in_extra = 0.0_f64;
    if let Some(config) = count_in
        && config.num_measures > 0
    {
        let snippet_config = CountInSnippetConfig {
            beats_per_measure: config.beats_per_measure,
            beat_unit: config.beat_unit,
            num_measures: config.num_measures,
            spatium,
            scale: 0.6, // 60% of normal size for header snippet
            measure_numbers: config.measure_numbers.clone(),
        };

        // Position snippet to the right of tempo indicator, and of the part
        // name when that reaches further (the snippet may reach up beside it).
        let snippet_x = if compact && tempo.is_some() {
            tempo_end_x + 12.0
        } else {
            (tempo_end_x + 8.0).max(left_x + part_name_block_width + 12.0)
        };

        // Vertically center the snippet's staff with the tempo text
        // Tempo text visual center is ~40% above its baseline
        // Snippet staff center is at snippet_y + staff_height/2
        let scaled_spatium = spatium * 0.6; // Match the snippet's scale
        let staff_height = scaled_spatium * 4.0;
        let tempo_text_center = tempo_y - tempo_font_size * 0.4;
        let natural_y = tempo_text_center - staff_height / 2.0;

        // Its beat numbers hang below its staff, and the first system's
        // chord symbols stand just under the header: the numbers must end
        // above where they start (COUNT_IN_CLEARANCE above the header's
        // end). The snippet moves up for it, as far as the title above
        // allows; the music is pushed down only for what is left.
        let size = count_in_renderer::render_count_in_snippet(&snippet_config, kurbo::Point::new(snippet_x, natural_y));
        let block_bottom = if tempo.is_some() {
            tempo_y + under_tempo
        } else {
            version_y + small_font_size
        };
        let must_end_by = block_bottom
            + if compact {
                COMPACT_BOTTOM_PADDING - COMPACT_COUNT_IN_CLEARANCE
            } else {
                HEADER_BOTTOM_PADDING - COUNT_IN_CLEARANCE
            };
        let overflow = natural_y + size.ink_bottom - must_end_by;
        let mut snippet_y = natural_y;
        if overflow > 0.0 {
            let under_title =
                metadata.title.is_some() && snippet_x < center_x + title_half + gap && snippet_x + size.width + gap > center_x - title_half;
            let ceiling = match (under_title, has_subtitle_meta) {
                (true, true) => title_y + 0.22 * title_font_size + subtitle_font_size_ref + 3.0,
                (true, false) => title_y + 0.22 * title_font_size + 2.0,
                // A compact header's snippet is under the part's name, not beside it.
                (false, _) if compact => version_y + small_font_size * 0.3,
                (false, _) => frame_top_y,
            };
            // Nor into the part's name, when that reaches over it.
            let ceiling = if compact && snippet_x < version_x + approx_text_width(&version_text, small_font_size) {
                ceiling.max(version_y + small_font_size * 0.3)
            } else {
                ceiling
            };
            let up = overflow.min((natural_y - ceiling).max(0.0));
            snippet_y = natural_y - up;
            count_in_extra = overflow - up;
        }

        let snippet_result = count_in_renderer::render_count_in_snippet(&snippet_config, kurbo::Point::new(snippet_x, snippet_y));

        root.add_child(snippet_result.node);
        count_in_beat_geos = snippet_result.beat_geometries;
    }

    // Composer/Artist - right aligned
    let mut commands = Vec::new();
    let mut right_column_bottom = 0.0_f64;
    if let Some(composer) = composer_text {
        let artists: Vec<&str> = composer.split(',').map(|s| s.trim()).collect();
        right_column_bottom = part_start_y + (artists.len().saturating_sub(1) as f64 * (small_font_size + 2.0));
        for (i, artist) in artists.iter().enumerate() {
            let line_y = part_start_y + (i as f64 * (small_font_size + 2.0));
            commands.push(PaintCommand::Text {
                text: artist.to_string(),
                font_family: "sans-serif".to_string(),
                font_size: writers_font_size,
                position: kurbo::Point::new(right_x, line_y),
                color: Color::BLACK,
                anchor: TextAnchor::End,
                weight: FontWeight::Normal,
                style: FontStyle::Normal,
            });
        }
    }

    // Subtitle (medium, centered) - below the title with minimal spacing
    let subtitle_text = metadata
        .subtitle
        .as_ref()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());
    let has_subtitle = subtitle_text.is_some();
    // Below the title's descenders (≈0.22 em), not just its baseline: a
    // "g" or "y" in the title otherwise sits on the subtitle's caps.
    let subtitle_y = title_y + 0.22 * title_font_size + subtitle_font_size_ref + 1.0;

    if let Some(subtitle_text) = subtitle_text.as_ref() {
        commands.push(PaintCommand::Text {
            text: subtitle_text.clone(),
            font_family: "sans-serif".to_string(),
            font_size: subtitle_font_size,
            position: kurbo::Point::new(center_x, subtitle_y),
            color: Color::from_rgb8(100, 100, 100),
            anchor: TextAnchor::Middle,
            weight: FontWeight::Normal,
            style: FontStyle::Italic,
        });
    }

    if !commands.is_empty() {
        root.add_child(SceneNode::anonymous_leaf(commands));
    }

    // Calculate header height from the title/part/tempo block only. The
    // count-in snippet is an overlay anchored to the tempo row; its internal
    // label/staff/beat-number height must not push the first system down.
    let left_column_bottom = if tempo.is_some() {
        tempo_y + under_tempo
    } else {
        version_y + small_font_size
    };
    // The writers' column can run longer than the left one (three
    // writers and an arranger): the music starts below whichever is lower.
    let left_column_bottom = left_column_bottom.max(right_column_bottom);
    let current_y = if has_subtitle {
        subtitle_y.max(left_column_bottom)
    } else {
        left_column_bottom
    };

    // Return total header height (from margin top to current_y, plus bottom padding)
    // This padding creates space between header content and the first system
    let header_bottom_padding = if compact { COMPACT_BOTTOM_PADDING } else { HEADER_BOTTOM_PADDING };
    let header_height = current_y - (page_y + margins.top) + header_bottom_padding + count_in_extra;
    (header_height.max(0.0), count_in_beat_geos)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_draw_staff_lines_count() {
        let commands = draw_staff_lines(0.0, 0.0, 100.0, 10.0);
        assert_eq!(commands.len(), 5);
    }

    #[test]
    fn test_draw_staff_lines_use_thin_fasttrack_width() {
        assert_eq!(STAFF_LINE_THICKNESS_RATIO, 0.05);
        let commands = draw_staff_lines(0.0, 0.0, 100.0, 10.0);
        let PaintCommand::Line { width, .. } = commands[0] else {
            panic!("expected staff line command");
        };
        assert!((width - 0.5).abs() < 1e-6);
    }

    #[test]
    fn test_draw_barline_single() {
        let node = draw_barline(100.0, 0.0, 40.0, BarlineType::Single, 5.0);
        // Single barline should have one command
        assert!(!node.children.is_empty() || !node.commands.is_empty());
    }

    #[test]
    fn test_draw_barline_double() {
        let node = draw_barline(100.0, 0.0, 40.0, BarlineType::Double, 5.0);
        // Double barline should have two commands
        assert!(!node.children.is_empty() || !node.commands.is_empty());
    }

    #[test]
    fn test_draw_barline_end() {
        let node = draw_barline(100.0, 0.0, 40.0, BarlineType::End, 5.0);
        // End barline should have two commands (thin + thick)
        assert!(!node.children.is_empty() || !node.commands.is_empty());
    }

    #[test]
    fn repeat_barlines_are_red_bracket_markers() {
        let node = draw_barline(100.0, 20.0, 40.0, BarlineType::StartRepeat, 10.0);
        assert_eq!(
            node.commands.len(),
            5,
            "bracket repeat should be vertical, two diagonal arms, and two repeat dots"
        );
        let mut colors = Vec::new();
        let mut min_y = f64::INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        let mut dot_centers = Vec::new();
        for command in &node.commands {
            match command {
                PaintCommand::Line { start, end, color, .. } => {
                    colors.push(*color);
                    min_y = min_y.min(start.y).min(end.y);
                    max_y = max_y.max(start.y).max(end.y);
                }
                PaintCommand::Circle { center, fill, .. } => {
                    colors.push(fill.expect("repeat marker dots should be filled"));
                    dot_centers.push(*center);
                }
                _ => panic!("repeat marker should only use lines and dots"),
            }
        }
        assert!(colors.iter().all(|color| *color == crate::layout::chart::constants::REPEAT_COLOR));
        assert!(min_y < 20.0 && max_y > 60.0, "repeat marker should extend beyond the staff");
        assert_eq!(dot_centers.len(), 2, "repeat marker should include two dots");
        assert!(
            dot_centers.iter().all(|center| center.x > 100.0),
            "start repeat dots should sit inside the repeat, to the right of the bracket"
        );
        let PaintCommand::Line { start, end, .. } = node.commands[1] else {
            panic!("expected top diagonal");
        };
        assert!(end.x > start.x, "start repeat should open to the right");
        assert!(end.y < start.y, "top arm should slope away from the staff");
        let PaintCommand::Line { start, end, .. } = node.commands[2] else {
            panic!("expected bottom diagonal");
        };
        assert!(end.x > start.x, "start repeat should open to the right");
        assert!(end.y > start.y, "bottom arm should slope away from the staff");
        assert!(
            (end.x - start.x).abs() <= 10.0,
            "repeat tip arms should be short, MuseScore-style bracket tips"
        );
    }

    #[test]
    fn six_eight_header_tempo_is_in_dotted_quarters() {
        let mut root = SceneNode::anonymous_group();
        let metadata = crate::metadata::SongMetadata {
            title: Some("Tempo Test".to_string()),
            ..Default::default()
        };
        let tempo = crate::time::Tempo::from_bpm(168.0);
        let count_in = CountInHeaderConfig {
            num_measures: 2,
            beats_per_measure: 6,
            beat_unit: 8,
            has_pushed_chord: false,
            measure_numbers: vec!["1".to_string(), "2".to_string()],
        };
        let margins = PageMargins {
            top: 40.0,
            right: 40.0,
            bottom: 40.0,
            left: 80.0,
        };

        add_title_header_with_count_in(TitleHeaderParams {
            root: &mut root,
            page_x: 0.0,
            page_y: 0.0,
            page_width: 800.0,
            margins: &margins,
            spatium: 10.0,
            metadata: &metadata,
            tempo: Some(&tempo),
            time_signature: (6, 8),
            swings: false,
            count_in: Some(&count_in),
            compact: false,
        });

        fn has_dotted_tempo(node: &SceneNode) -> bool {
            node.commands
                .iter()
                .any(|command| matches!(command, PaintCommand::Glyph { codepoint: '\u{ecb7}', .. }))
                || node.children.iter().any(has_dotted_tempo)
        }
        assert!(has_dotted_tempo(&root), "a 6/8 header tempo is printed in dotted quarters");
    }

    /// The title's size, and how wide it prints, on a page `page_width` wide.
    fn title(title: &str, page_width: f64) -> (f64, f64) {
        let metadata = crate::metadata::SongMetadata {
            title: Some(title.to_owned()),
            ..Default::default()
        };
        let mut root = SceneNode::anonymous_group();
        let margins = PageMargins {
            top: 40.0,
            right: 40.0,
            bottom: 40.0,
            left: 40.0,
        };
        let _ = add_title_header_with_count_in(TitleHeaderParams {
            root: &mut root,
            page_x: 0.0,
            page_y: 0.0,
            page_width,
            margins: &margins,
            spatium: 5.0,
            metadata: &metadata,
            tempo: None,
            time_signature: (4, 4),
            swings: false,
            count_in: None,
            compact: false,
        });
        let commands = root.children.iter().flat_map(|node| &node.commands);
        let size = commands
            .filter_map(|command| {
                if let PaintCommand::Text { text, font_size, .. } = command {
                    text.contains(title).then_some(*font_size)
                } else {
                    None
                }
            })
            .next()
            .unwrap();
        let bold = crate::fonts::ChartFontBundle::shared()
            .unwrap()
            .text_outline(&format!("“{title}”"), "FreeSans", size, false)
            .1;
        (size, bold)
    }

    #[test]
    fn a_long_title_is_set_smaller_and_stays_on_the_page() {
        let long = "Everything I Meant to Say on Sunday (Live Arrangement in Two Parts)";
        for page_width in [595.0, 390.0] {
            let (size, wide) = title(long, page_width);
            assert!(
                size < TITLE_SIZE && wide <= page_width - 80.0,
                "{size} pt, {wide} wide of {page_width}"
            );
            assert!(
                wide > (page_width - 80.0) * 0.85,
                "no smaller than it has to be: {wide} of {page_width}"
            );
        }
        assert!(
            (title("Paper Boats", 595.0).0 - TITLE_SIZE).abs() < 0.001,
            "one that fits is as it was"
        );
    }

    /// The header's height with and without a count-in, for one page width.
    fn header_heights(page_width: f64) -> (f64, f64) {
        let metadata = crate::metadata::SongMetadata {
            title: Some("Tempo Test".to_string()),
            ..Default::default()
        };
        let tempo = crate::time::Tempo::from_bpm(168.0);
        let margins = PageMargins {
            top: 40.0,
            right: 40.0,
            bottom: 40.0,
            left: 80.0,
        };
        let count_in = CountInHeaderConfig {
            num_measures: 2,
            beats_per_measure: 6,
            beat_unit: 8,
            has_pushed_chord: false,
            measure_numbers: vec!["1".to_string(), "2".to_string()],
        };
        let mut heights = [0.0; 2];
        for (height, count_in) in heights.iter_mut().zip([None, Some(&count_in)]) {
            let mut root = SceneNode::anonymous_group();
            let (header, geos) = add_title_header_with_count_in(TitleHeaderParams {
                root: &mut root,
                page_x: 0.0,
                page_y: 0.0,
                page_width,
                margins: &margins,
                spatium: 10.0,
                metadata: &metadata,
                tempo: Some(&tempo),
                time_signature: (4, 4),
                swings: false,
                count_in,
                compact: false,
            });
            assert_eq!(!geos.is_empty(), count_in.is_some(), "the snippet renders its beat geometries");
            *height = header;
        }
        (heights[0], heights[1])
    }

    /// The snippet used to hang below the tempo mark with its beat numbers
    /// over the first bar's chords, and the header left that to chance
    /// ("must not push the first system down"). It now moves up to make room
    /// instead, so with nothing above it in the way the header is as high as
    /// without a count-in.
    #[test]
    fn count_in_snippet_height_does_not_push_first_system_down() {
        let (base, with_count_in) = header_heights(1400.0);
        assert!(
            (with_count_in - base).abs() <= 0.01,
            "count-in overlay should not change reserved header height: base={base:.1}, with_count_in={with_count_in:.1}"
        );
    }

    /// Where the title is over the snippet's way up, the music is pushed down
    /// by what is left, and no more than the old position would have needed.
    #[test]
    fn count_in_snippet_under_the_title_pushes_down_only_what_cannot_move() {
        let (base, with_count_in) = header_heights(800.0);
        assert!(
            with_count_in > base,
            "the title leaves too little room above: {base:.1} vs {with_count_in:.1}"
        );
        assert!(
            with_count_in - base < 45.4,
            "less than the whole overflow of the old place: base={base:.1}, with_count_in={with_count_in:.1}"
        );
    }
}
