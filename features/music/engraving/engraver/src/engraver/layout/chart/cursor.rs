//! Renderer-agnostic playback cursor for chart highlighting.
//!
//! Provides a `ChartCursor` abstraction that computes cursor position and
//! highlight commands from a `ChartLayoutResult` and a tick position. The
//! output is a set of `HighlightCommand` values that any renderer (Vello,
//! Canvas, SVG, etc.) can translate into draw calls.
//!
//! Colors use `[u8; 4]` RGBA to avoid depending on any rendering framework.

use keyflow_lang::text::bar_times::BarTime;

use super::playback::bar_ticks;
use super::types::{BeatPosition, ChartLayoutResult};

// ============================================================================
// Color Utility
// ============================================================================

/// RGBA color as `[r, g, b, a]` bytes.
pub type Rgba = [u8; 4];

/// Multiply the alpha channel of an RGBA color by a factor in `0.0..=1.0`.
#[must_use]
fn multiply_alpha(color: Rgba, factor: f32) -> Rgba {
    let a = (color[3] as f32 * factor).round().min(255.0) as u8;
    [color[0], color[1], color[2], a]
}

// ============================================================================
// Cursor Style
// ============================================================================

/// Visual style for the playback cursor.
#[derive(Debug, Clone)]
pub enum CursorStyle {
    /// Thin vertical line at the interpolated playhead position.
    VerticalLine {
        /// Line width in layout points.
        width: f64,
    },
    /// Translucent rectangle spanning the full current measure.
    MeasureHighlight,
    /// Rounded rectangle spanning the current beat/chord slot.
    BeatBox {
        /// Corner radius in layout points.
        corner_radius: f64,
    },
    /// [`Self::MeasureHighlight`], with a thin playhead line inside it at
    /// the interpolated position — where you are in the bar, not only
    /// which bar. The line reaches `overhang` points past the staff at
    /// each end, a fixed amount rather than [`CursorConfig::vertical_extension`]'s
    /// staff-relative one, so it stays a hairline's worth of overshoot on
    /// a tall staff.
    MeasureWithLine {
        /// Line width in layout points.
        line_width: f64,
        /// How far the line reaches above and below the staff, in points.
        overhang: f64,
    },
}

impl Default for CursorStyle {
    fn default() -> Self {
        Self::VerticalLine { width: 6.0 }
    }
}

// ============================================================================
// Cursor Configuration
// ============================================================================

/// Configuration for cursor rendering.
#[derive(Debug, Clone)]
pub struct CursorConfig {
    /// Visual style.
    pub style: CursorStyle,
    /// Primary accent color (RGBA).
    pub accent_color: Rgba,
    /// Alpha multiplier for filled regions (measure/beat highlight).
    pub fill_alpha: f32,
    /// Vertical extension factor for the cursor line (e.g. 0.25 = 25% above
    /// and below the staff).
    pub vertical_extension: f64,
    /// Whether to highlight the current beat's notehead glyph.
    pub highlight_notehead: bool,
    /// Glow stroke width around the highlighted notehead.
    pub glow_width: f64,
    /// Glow alpha multiplier.
    pub glow_alpha: f32,
    /// Whether to show the cursor when playback is stopped.
    pub show_when_stopped: bool,
}

impl CursorConfig {
    /// The playback cursor the app's chart panes share — the native Blitz
    /// panel and the web SVG pane alike: a soft blue wash over the current
    /// measure with a thin line at the playhead, and no notehead glow.
    /// Reads at a glance from a music stand without covering the chords
    /// the way [`CursorStyle::default`]'s thick red line does.
    ///
    /// The line draws in `accent_color` as given (alpha 0.9); the wash is
    /// that times `fill_alpha` (0.18 overall).
    #[must_use]
    pub fn playback() -> Self {
        Self {
            style: CursorStyle::MeasureWithLine {
                line_width: 1.5,
                overhang: 4.0,
            },
            accent_color: [59, 130, 246, 230], // blue-500
            fill_alpha: 0.2,
            highlight_notehead: false,
            show_when_stopped: true,
            ..Self::default()
        }
    }
}

impl Default for CursorConfig {
    fn default() -> Self {
        Self {
            style: CursorStyle::default(),
            accent_color: [255, 60, 60, 255],
            fill_alpha: 0.35,
            vertical_extension: 0.25,
            highlight_notehead: true,
            glow_width: 6.0,
            glow_alpha: 0.4,
            show_when_stopped: true,
        }
    }
}

// ============================================================================
// Highlight Commands
// ============================================================================

/// Renderer-agnostic draw command produced by the cursor.
#[derive(Debug, Clone)]
pub enum HighlightCommand {
    /// Stroke a vertical line segment.
    StrokeLine {
        x: f64,
        y_top: f64,
        y_bottom: f64,
        color: Rgba,
        width: f64,
    },
    /// Fill an axis-aligned rectangle.
    FillRect {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        color: Rgba,
    },
    /// Fill a rounded rectangle.
    FillRoundedRect {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        radius: f64,
        color: Rgba,
    },
    /// Stroke the outline of a SMuFL glyph (for glow effect).
    StrokeGlyph {
        codepoint: char,
        font_size: f64,
        x: f64,
        y: f64,
        stroke_width: f64,
        color: Rgba,
    },
    /// Fill a SMuFL glyph with a solid color.
    FillGlyph {
        codepoint: char,
        font_size: f64,
        x: f64,
        y: f64,
        color: Rgba,
    },
}

// ============================================================================
// Cursor State
// ============================================================================

/// Result of a cursor computation: position metadata plus draw commands.
#[derive(Debug, Clone)]
pub struct CursorState {
    /// Page the cursor is on (1-indexed).
    pub page: u32,
    /// System index within the page (0-indexed).
    pub system: usize,
    /// Current measure index (0-indexed, global).
    pub measure: usize,
    /// Interpolated X position in layout coordinates.
    pub cursor_x: f64,
    /// Y position (top of staff) in layout coordinates.
    pub cursor_y: f64,
    /// Staff height at the cursor position.
    pub cursor_height: f64,
    /// Draw commands to render the cursor and highlights.
    pub commands: Vec<HighlightCommand>,
}

// ============================================================================
// Chart Cursor
// ============================================================================

/// Renderer-agnostic playback cursor that computes highlight commands from
/// a layout and a tick position.
#[derive(Debug, Clone, Default)]
pub struct ChartCursor {
    pub config: CursorConfig,
}

impl ChartCursor {
    /// Create a new cursor with the given configuration.
    #[must_use]
    pub fn new(config: CursorConfig) -> Self {
        Self { config }
    }

    /// Compute cursor state for a given absolute tick.
    ///
    /// Returns `None` if the tick is outside the layout's beat range.
    #[must_use]
    pub fn compute(&self, layout: &ChartLayoutResult, tick: i64) -> Option<CursorState> {
        let beat = layout.beat_at_tick(tick)?;
        let cursor_x = beat.x_at_tick(tick);

        Some(self.state_at(layout, beat, cursor_x))
    }

    /// Compute cursor state for a given time in seconds.
    ///
    /// Convenience wrapper when only time-based lookup is available.
    #[must_use]
    pub fn compute_at_time(&self, layout: &ChartLayoutResult, time: f64) -> Option<CursorState> {
        let beat = layout.beat_at_time(time)?;
        let cursor_x = beat.x_at_time(time);
        Some(self.state_at(layout, beat, cursor_x))
    }

    /// Compute cursor state at `time` on the clock of `bars`: the chart's
    /// bars **as played** (`keyflow_lang::text::bar_times`), a repeat as
    /// many times as it says, endings on their own passes.
    ///
    /// [`Self::compute_at_time`] reads the layout's own `time_start` /
    /// `time_end`, which is the chart written out once: each drawn bar
    /// once, in written order. From the first repeat on that clock is
    /// behind the music, and past the written end it has no bar at all.
    /// Here the bar comes from `bars`, and only where it is drawn (its
    /// beat slots, for x) from the layout, so a repeated bar is found
    /// again on its second pass at the same place in it.
    ///
    /// Before the first played bar (a count-in, at negative time) it is
    /// the layout's own clock, which is where the count-in's beats are.
    /// `None` after the last bar ends, and in a bar the layout did not
    /// draw (a folded section).
    #[must_use]
    pub fn compute_at_played_time(&self, layout: &ChartLayoutResult, bars: &[BarTime], time: f64) -> Option<CursorState> {
        if bars.first().is_none_or(|first| time < first.start) {
            return self.compute_at_time(layout, time);
        }
        // Playing order is time order: the last bar that has started.
        let bar = &bars[bars.partition_point(|b| b.start <= time).checked_sub(1)?];
        if time >= bar.end {
            return None;
        }
        // The bar's beat slots (not the count-in's, which share its
        // measure index and carry negative ticks).
        let slots = || {
            layout
                .beat_positions
                .iter()
                .filter(|b| b.absolute_tick >= 0 && b.measure == bar.bar)
        };
        let first = slots().next()?;
        let progress = ((time - bar.start) / (bar.end - bar.start)).clamp(0.0, 1.0);
        let tick = progress * f64::from(bar_ticks(first.time_signature));
        let beat = slots()
            .filter(|b| f64::from(b.tick) <= tick)
            .max_by_key(|b| b.tick)
            .unwrap_or(first);
        let within = if beat.duration_ticks > 0 {
            ((tick - f64::from(beat.tick)) / f64::from(beat.duration_ticks)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        Some(self.state_at(layout, beat, beat.width.mul_add(within, beat.x)))
    }

    /// The cursor state for a beat already located, at `cursor_x`.
    ///
    /// The tick and time entry points differ only in how they find the
    /// beat and the x within it; everything after that is the same, and
    /// was written out twice.
    fn state_at(&self, layout: &ChartLayoutResult, beat: &BeatPosition, cursor_x: f64) -> CursorState {
        let mut commands = Vec::new();

        match &self.config.style {
            CursorStyle::VerticalLine { width } => {
                self.build_vertical_line(&mut commands, beat, cursor_x, *width);
            }
            CursorStyle::MeasureHighlight => {
                self.build_measure_highlight(&mut commands, beat, layout);
            }
            CursorStyle::BeatBox { corner_radius } => {
                self.build_beat_box(&mut commands, beat, *corner_radius);
            }
            CursorStyle::MeasureWithLine { line_width, overhang } => {
                self.build_measure_highlight(&mut commands, beat, layout);
                commands.push(HighlightCommand::StrokeLine {
                    x: cursor_x,
                    y_top: beat.staff_y - overhang,
                    y_bottom: beat.staff_y + beat.staff_height + overhang,
                    color: self.config.accent_color,
                    width: *line_width,
                });
            }
        }

        // Notehead highlight, common to all styles.
        if self.config.highlight_notehead {
            self.build_notehead_highlight(&mut commands, beat);
        }

        CursorState {
            page: beat.page,
            system: beat.system,
            measure: beat.measure,
            cursor_x,
            cursor_y: beat.staff_y,
            cursor_height: beat.staff_height,
            commands,
        }
    }

    // ========================================================================
    // Private helpers
    // ========================================================================

    fn build_vertical_line(&self, commands: &mut Vec<HighlightCommand>, beat: &BeatPosition, cursor_x: f64, width: f64) {
        let ext = beat.staff_height * self.config.vertical_extension;
        commands.push(HighlightCommand::StrokeLine {
            x: cursor_x,
            y_top: beat.staff_y - ext,
            y_bottom: beat.staff_y + beat.staff_height + ext,
            color: self.config.accent_color,
            width,
        });
    }

    fn build_measure_highlight(&self, commands: &mut Vec<HighlightCommand>, beat: &BeatPosition, layout: &ChartLayoutResult) {
        // Highlight the measure BOX (barline-to-barline via `measure_x0/x1`),
        // not the beat slots (which are inset from the barlines and would offset
        // the highlight to the right). Restrict to beats on the SAME staff line
        // as the cursor beat: count-in measures share global measure indices
        // 0/1 with the first real measures but sit on the header staff, so a
        // plain `beats_in_measure` would fuse a count-in box with a real one —
        // this keeps the count-in highlight its own compact size.
        let (mut x0, mut x1) = (f64::INFINITY, f64::NEG_INFINITY);
        for b in layout
            .beat_positions
            .iter()
            .filter(|b| b.measure == beat.measure && b.staff_y == beat.staff_y)
        {
            x0 = x0.min(b.measure_x0);
            x1 = x1.max(b.measure_x1);
        }
        if !x0.is_finite() || !x1.is_finite() || x1 <= x0 {
            // Fallback: the cursor beat's own box.
            x0 = beat.measure_x0;
            x1 = beat.measure_x1;
        }

        let color = multiply_alpha(self.config.accent_color, self.config.fill_alpha);
        commands.push(HighlightCommand::FillRect {
            x: x0,
            y: beat.staff_y,
            width: x1 - x0,
            height: beat.staff_height,
            color,
        });
    }

    fn build_beat_box(&self, commands: &mut Vec<HighlightCommand>, beat: &BeatPosition, corner_radius: f64) {
        let color = multiply_alpha(self.config.accent_color, self.config.fill_alpha);
        commands.push(HighlightCommand::FillRoundedRect {
            x: beat.x,
            y: beat.staff_y,
            width: beat.width,
            height: beat.staff_height,
            radius: corner_radius,
            color,
        });
    }

    fn build_notehead_highlight(&self, commands: &mut Vec<HighlightCommand>, beat: &BeatPosition) {
        let Some(codepoint) = beat.glyph_codepoint else {
            return;
        };

        // SMuFL convention: 1 em = 4 staff spaces, so font_size = spatium * 4
        let font_size = beat.glyph_size * 4.0;
        let x = beat.x;
        // Notehead at vertical center of staff
        let y = beat.staff_y + beat.staff_height * 0.5;

        // Glow outline (underneath)
        let glow_color = multiply_alpha(self.config.accent_color, self.config.glow_alpha);
        commands.push(HighlightCommand::StrokeGlyph {
            codepoint,
            font_size,
            x,
            y,
            stroke_width: self.config.glow_width,
            color: glow_color,
        });

        // Solid fill on top
        commands.push(HighlightCommand::FillGlyph {
            codepoint,
            font_size,
            x,
            y,
            color: self.config.accent_color,
        });
    }
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    /// Create a minimal layout with a few beats for testing.
    fn test_layout() -> ChartLayoutResult {
        use crate::engraver::scene::node::SceneNode;

        let beats = vec![
            BeatPosition {
                page: 1,
                system: 0,
                measure: 0,
                beat: 0,
                tick: 0,
                duration_ticks: 480,
                absolute_tick: 0,
                x: 100.0,
                width: 50.0,
                measure_x0: 100.0,
                measure_x1: 200.0,
                staff_y: 200.0,
                staff_height: 20.0,
                time_start: 0.0,
                time_end: 0.5,
                glyph_codepoint: Some('\u{E101}'),
                glyph_size: 5.0,
                glyph_y: 210.0,
                has_stem: false,
                stem_up: true,
                flag_count: 0,
                time_signature: (4, 4),
            },
            BeatPosition {
                page: 1,
                system: 0,
                measure: 0,
                beat: 1,
                tick: 480,
                duration_ticks: 480,
                absolute_tick: 480,
                x: 150.0,
                width: 50.0,
                measure_x0: 100.0,
                measure_x1: 200.0,
                staff_y: 200.0,
                staff_height: 20.0,
                time_start: 0.5,
                time_end: 1.0,
                glyph_codepoint: Some('\u{E101}'),
                glyph_size: 5.0,
                glyph_y: 210.0,
                has_stem: false,
                stem_up: true,
                flag_count: 0,
                time_signature: (4, 4),
            },
            BeatPosition {
                page: 1,
                system: 0,
                measure: 1,
                beat: 0,
                tick: 0,
                duration_ticks: 480,
                absolute_tick: 1920,
                x: 300.0,
                width: 50.0,
                measure_x0: 300.0,
                measure_x1: 350.0,
                staff_y: 200.0,
                staff_height: 20.0,
                time_start: 2.0,
                time_end: 2.5,
                glyph_codepoint: None,
                glyph_size: 5.0,
                glyph_y: 210.0,
                has_stem: false,
                stem_up: true,
                flag_count: 0,
                time_signature: (4, 4),
            },
        ];

        ChartLayoutResult {
            scene: SceneNode::anonymous_leaf(vec![]),
            pages: vec![],
            total_height: 800.0,
            total_width: 612.0,
            beat_positions: beats,
        }
    }

    #[test]
    fn compute_returns_none_outside_range() {
        let cursor = ChartCursor::default();
        let layout = test_layout();
        assert!(cursor.compute(&layout, -1000).is_none());
        assert!(cursor.compute(&layout, 99999).is_none());
    }

    #[test]
    fn compute_vertical_line_at_first_beat() {
        let cursor = ChartCursor::default();
        let layout = test_layout();

        let state = cursor.compute(&layout, 0).unwrap();
        assert_eq!(state.page, 1);
        assert_eq!(state.system, 0);
        assert_eq!(state.measure, 0);
        assert!((state.cursor_x - 100.0).abs() < 0.01);
        assert!((state.cursor_y - 200.0).abs() < 0.01);

        // Should have a StrokeLine + StrokeGlyph + FillGlyph (notehead highlight enabled by default)
        assert!(state.commands.iter().any(|c| matches!(c, HighlightCommand::StrokeLine { .. })));
        assert!(state.commands.iter().any(|c| matches!(c, HighlightCommand::StrokeGlyph { .. })));
        assert!(state.commands.iter().any(|c| matches!(c, HighlightCommand::FillGlyph { .. })));
    }

    #[test]
    fn compute_interpolates_within_beat() {
        let cursor = ChartCursor::default();
        let layout = test_layout();

        // Tick 240 is halfway through beat 0 (duration 480)
        let state = cursor.compute(&layout, 240).unwrap();
        // x should be 100 + 50 * 0.5 = 125
        assert!((state.cursor_x - 125.0).abs() < 0.01);
    }

    #[test]
    fn compute_measure_highlight() {
        let config = CursorConfig {
            style: CursorStyle::MeasureHighlight,
            highlight_notehead: false,
            ..CursorConfig::default()
        };
        let cursor = ChartCursor::new(config);
        let layout = test_layout();

        let state = cursor.compute(&layout, 0).unwrap();
        // Should have a FillRect spanning measure 0 (beats at x=100 and x=150, each width 50)
        let fill = state.commands.iter().find(|c| matches!(c, HighlightCommand::FillRect { .. }));
        assert!(fill.is_some());
        if let Some(HighlightCommand::FillRect { x, width, color, .. }) = fill {
            assert!((*x - 100.0).abs() < 0.01);
            // max_x = 150 + 50 = 200, so width = 200 - 100 = 100
            assert!((*width - 100.0).abs() < 0.01);
            // Alpha should be multiplied
            assert!(color[3] < 255);
        }
    }

    #[test]
    fn playback_is_a_measure_wash_under_a_playhead_line() {
        let cursor = ChartCursor::new(CursorConfig::playback());
        let layout = test_layout();

        // Halfway through the first beat (x=100, width 50).
        let state = cursor.compute(&layout, 240).unwrap();
        assert_eq!(state.commands.len(), 2, "wash + line, no notehead glow");
        let HighlightCommand::FillRect { x, width, color, .. } = &state.commands[0] else {
            panic!("wash first, so the line draws over it");
        };
        assert!((*x - 100.0).abs() < 0.01);
        assert!((*width - 100.0).abs() < 0.01);
        assert_eq!(color[3], 46, "0.9 * 0.2 of full alpha");
        let HighlightCommand::StrokeLine {
            x, y_top, y_bottom, color, ..
        } = &state.commands[1]
        else {
            panic!("then the line");
        };
        assert!((*x - 125.0).abs() < 0.01, "at the playhead, not the bar");
        assert!((*y_bottom - *y_top - (state.cursor_height + 8.0)).abs() < 0.01);
        assert_eq!(color[3], 230);
    }

    #[test]
    fn compute_beat_box() {
        let config = CursorConfig {
            style: CursorStyle::BeatBox { corner_radius: 3.0 },
            highlight_notehead: false,
            ..CursorConfig::default()
        };
        let cursor = ChartCursor::new(config);
        let layout = test_layout();

        let state = cursor.compute(&layout, 0).unwrap();
        let rounded = state
            .commands
            .iter()
            .find(|c| matches!(c, HighlightCommand::FillRoundedRect { .. }));
        assert!(rounded.is_some());
        if let Some(HighlightCommand::FillRoundedRect { x, width, radius, .. }) = rounded {
            assert!((*x - 100.0).abs() < 0.01);
            assert!((*width - 50.0).abs() < 0.01);
            assert!((*radius - 3.0).abs() < 0.01);
        }
    }

    #[test]
    fn no_notehead_highlight_when_glyph_missing() {
        let cursor = ChartCursor::default();
        let layout = test_layout();

        // Beat at tick 1920 has no glyph_codepoint
        let state = cursor.compute(&layout, 1920).unwrap();
        assert!(!state.commands.iter().any(|c| matches!(c, HighlightCommand::StrokeGlyph { .. })));
        assert!(!state.commands.iter().any(|c| matches!(c, HighlightCommand::FillGlyph { .. })));
    }

    #[test]
    fn notehead_disabled_produces_no_glyph_commands() {
        let config = CursorConfig {
            highlight_notehead: false,
            ..CursorConfig::default()
        };
        let cursor = ChartCursor::new(config);
        let layout = test_layout();

        let state = cursor.compute(&layout, 0).unwrap();
        assert!(!state.commands.iter().any(|c| matches!(c, HighlightCommand::StrokeGlyph { .. })));
    }

    #[test]
    fn compute_at_time_works() {
        let cursor = ChartCursor::default();
        let layout = test_layout();

        let state = cursor.compute_at_time(&layout, 0.25).unwrap();
        assert_eq!(state.page, 1);
        assert_eq!(state.measure, 0);
        // time 0.25 is halfway through beat 0 (0.0..0.5)
        assert!((state.cursor_x - 125.0).abs() < 0.01);
    }

    #[test]
    fn negative_tick_count_in() {
        // Simulate a count-in beat at negative tick
        use crate::engraver::scene::node::SceneNode;

        let beats = vec![BeatPosition {
            page: 1,
            system: 0,
            measure: 0,
            beat: 0,
            tick: 0,
            duration_ticks: 480,
            absolute_tick: -1920,
            x: 50.0,
            width: 30.0,
            measure_x0: 50.0,
            measure_x1: 80.0,
            staff_y: 100.0,
            staff_height: 20.0,
            time_start: -2.0,
            time_end: -1.5,
            glyph_codepoint: Some('\u{E101}'),
            glyph_size: 3.0,
            glyph_y: 110.0,
            has_stem: false,
            stem_up: true,
            flag_count: 0,
            time_signature: (4, 4),
        }];

        let layout = ChartLayoutResult {
            scene: SceneNode::anonymous_leaf(vec![]),
            pages: vec![],
            total_height: 400.0,
            total_width: 300.0,
            beat_positions: beats,
        };

        let cursor = ChartCursor::default();
        let state = cursor.compute(&layout, -1920).unwrap();
        assert_eq!(state.measure, 0);
        assert!((state.cursor_x - 50.0).abs() < 0.01);
    }

    /// `src` laid out on the Page preset, and its bars as played on the
    /// chart's own clock (bar 1 at 0 s).
    fn played(src: &str) -> (ChartLayoutResult, Vec<BarTime>) {
        use crate::api::pipeline::{ChartPipeline, Preset, PresetOptions};
        use keyflow_lang::text::bar_times::{BarClock, bar_times};

        let chart = keyflow_lang::text::chart::parse_chart(src).expect("parses");
        let pipeline = ChartPipeline::shared().expect("pipeline");
        let (mode, config) = ChartPipeline::resolve_preset(Preset::Page, PresetOptions::for_screen(612.0, 1.0));
        let layout = pipeline.layout_with_config(&chart, &mode, &config);
        let bars = bar_times(&chart, BarClock::at(0.0));
        (layout, bars)
    }

    /// Two bars repeated, then a last bar, at 120 bpm (a bar is 2 s). As
    /// played: bar 0 at 0 s, bar 1 at 2 s, bar 0 again at 4 s, bar 1 again
    /// at 6 s, bar 2 at 8 s, the end at 10 s. Written once through it is
    /// 6 s long.
    const REPEAT: &str = "Repeat - Test\n#C 120bpm 4/4\n\nVS 3\n|: C_4 G_4 C_4 G_4 | F_1 :| C_1\n";

    #[test]
    fn the_cursor_goes_back_with_a_repeat() {
        let cursor = ChartCursor::new(CursorConfig::playback());
        let (layout, bars) = played(REPEAT);
        let at = |t: f64| {
            cursor
                .compute_at_played_time(&layout, &bars, t)
                .map(|s| (s.measure, (s.cursor_x * 1000.0).round() / 1000.0))
        };
        let measure = |t: f64| at(t).map(|(m, _)| m);

        // The first pass, as before.
        assert_eq!(measure(0.0), Some(0));
        assert_eq!(measure(1.0), Some(0));
        assert_eq!(measure(3.0), Some(1));
        // The second pass: back on the repeated bars, not ahead of them
        // the way the layout's written-once clock is.
        let written = |t: f64| cursor.compute_at_time(&layout, t).map(|s| s.measure);
        assert_eq!(written(5.0), Some(2), "the one-pass clock, a pass ahead");
        assert_eq!(written(8.0), None, "and nowhere past the written end");
        assert_eq!(measure(4.0), Some(0));
        assert_eq!(measure(5.0), Some(0));
        assert_eq!(measure(7.0), Some(1));
        // The same place in the bar on either pass.
        assert_eq!(at(1.25), at(5.25));
        assert_eq!(at(2.5), at(6.5));
        // Past the written end (6 s): the bar after the repeat.
        assert_eq!(measure(8.0), Some(2));
        assert_eq!(measure(9.9), Some(2));
        // After the last bar ends, no cursor.
        assert_eq!(measure(10.0), None);
        assert_eq!(measure(1.0e6), None);
    }

    #[test]
    fn the_cursor_glides_across_the_bar_as_played() {
        let cursor = ChartCursor::new(CursorConfig::playback());
        let (layout, bars) = played(REPEAT);
        let x = |t: f64| cursor.compute_at_played_time(&layout, &bars, t).expect("a cursor").cursor_x;
        // Bar 0's four quarters: each beat's slot, and halfway through one.
        let slots: Vec<_> = layout
            .beat_positions
            .iter()
            .filter(|b| b.absolute_tick >= 0 && b.measure == 0)
            .collect();
        assert_eq!(slots.len(), 4);
        for (slot, t) in slots.iter().zip([4.0, 4.5, 5.0, 5.5]) {
            assert!((x(t) - slot.x).abs() < 1e-6, "the second pass at {t}");
            assert!((x(t + 0.25) - (slot.x + slot.width / 2.0)).abs() < 1e-6);
        }
    }

    #[test]
    fn a_pickup_bar_is_its_own_short_bar() {
        // One beat of pickup, then two bars of 4/4: bar 1 starts at 0.5 s.
        let src = "Pickup - Test\n#C 120bpm 4/4\n\nVS 3\n!T1/4 G_4\n!T4/4 C_1\nF_1\n";
        let cursor = ChartCursor::new(CursorConfig::playback());
        let (layout, bars) = played(src);
        let measure = |t: f64| cursor.compute_at_played_time(&layout, &bars, t).map(|s| s.measure);
        assert_eq!(measure(0.25), Some(0), "the pickup");
        assert_eq!(measure(0.5), Some(1));
        assert_eq!(measure(2.4), Some(1));
        assert_eq!(measure(2.5), Some(2));
        assert_eq!(measure(4.5), None);
    }

    /// The bar numbers printed, and the time signatures drawn.
    fn printed(src: &str) -> (Vec<String>, usize) {
        use crate::engraver::scene::id::ElementType;
        use crate::engraver::scene::node::SceneNode;
        fn walk(node: &SceneNode, numbers: &mut Vec<String>, meters: &mut usize) {
            numbers.extend(node.metadata.get("measure_number").cloned());
            *meters += usize::from(node.id.as_ref().is_some_and(|id| id.element_type == ElementType::TimeSignature));
            for child in &node.children {
                walk(child, numbers, meters);
            }
        }
        let (layout, _) = played(src);
        let (mut numbers, mut meters) = (Vec::new(), 0);
        walk(&layout.scene, &mut numbers, &mut meters);
        (numbers, meters)
    }

    #[test]
    fn a_pickup_is_not_counted_and_shows_no_meter_of_its_own() {
        let song = |bars: &str| format!("Pickup - Test\n#C 120bpm 4/4\n\nVS 4\n{bars}C\nF\n\\break G\nC\n");
        let plain = printed(&song(""));
        let with = printed(&song("!T1/4 pickup G_4\n"));
        assert_eq!(plain.0, ["1", "3"]);
        assert_eq!(with.0, ["3"], "none at the pickup's own line");
        assert_eq!(with.1, plain.1, "4/4 once");
    }

    #[test]
    fn before_bar_one_it_is_the_layouts_own_clock() {
        // The count-in's beats, in the header, are on the layout's clock
        // only (negative time): the played bars start at bar 1.
        let cursor = ChartCursor::default();
        let layout = test_layout();
        let mut count_in = layout.clone();
        count_in.beat_positions[0].absolute_tick = -1920;
        count_in.beat_positions[0].time_start = -2.0;
        count_in.beat_positions[0].time_end = -1.5;
        let state = cursor.compute_at_played_time(&count_in, &[], -1.75).expect("the count-in beat");
        assert!((state.cursor_x - 125.0).abs() < 0.01);
    }

    #[test]
    fn multiply_alpha_clamps() {
        let color: Rgba = [255, 0, 0, 200];
        let result = multiply_alpha(color, 0.5);
        assert_eq!(result, [255, 0, 0, 100]);

        let full = multiply_alpha(color, 1.0);
        assert_eq!(full, [255, 0, 0, 200]);

        let zero = multiply_alpha(color, 0.0);
        assert_eq!(zero, [255, 0, 0, 0]);
    }
}
