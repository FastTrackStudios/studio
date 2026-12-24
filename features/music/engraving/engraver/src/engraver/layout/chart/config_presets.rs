//! Preset constructors + small builder methods for [`ChartLayoutConfig`].
//!
//! These live outside `mod.rs` purely to keep that file readable; nothing
//! here changes behaviour. The struct definition still lives next to the
//! engine in `mod.rs` so the field list and its callers stay close.

use crate::engraver::layout::orchestrator::PageMargins;
use crate::engraver::layout::tlayout::HarmonyStyle;

use super::spacing;
use super::{BeamGroupingMode, Breakpoint, ChartLayoutConfig, DEFAULT_MIN_CHORD_SYMBOL_GAP};

impl Default for ChartLayoutConfig {
    fn default() -> Self {
        // Default is the master rhythm preset
        Self::master_rhythm()
    }
}

impl ChartLayoutConfig {
    /// Master Rhythm Chart preset.
    ///
    /// Optimized for professional master rhythm charts with:
    /// - A4-friendly margins (extra left margin for section labels)
    /// - Compact system spacing (~10 systems per page)
    /// - Stemless quarter slashes for sustained chords (auto_rhythm_slashes)
    /// - MuseJazz harmony style
    /// - 4 measures per system
    ///
    /// This is the standard format for rhythm section charts used in
    /// professional music production and live performance.
    #[must_use]
    pub fn master_rhythm() -> Self {
        Self {
            margins: PageMargins {
                top: 36.0,    // Reduced top for header closer to top
                right: 50.0,  // Standard right margin
                bottom: 50.0, // Standard bottom margin
                left: 80.0,   // Section labels, clear of the edge a printer can't reach
            },
            spatium: 5.0,
            // System spacing: 40pt (8 spatiums). Doubled from 20pt to leave a
            // minimum vertical gap between systems for text annotations
            // (staff text, figures, dynamics) without them crowding the
            // staff above/below.
            system_spacing: 40.0,
            max_measures_per_system: 4,
            min_measure_width: 100.0,
            harmony_style: HarmonyStyle::musejazz(),
            hide_repeated_chords: true,
            name_cluster_beat_one: false,
            use_stems: true,
            auto_rhythm_slashes: true,
            show_measure_numbers: true,
            measure_number_offset: 0,
            count_in_measures: 0,
            count_in_uses_negative_numbers: false,
            snippet_mode: false,
            min_chord_symbol_gap: DEFAULT_MIN_CHORD_SYMBOL_GAP,
            push_alters_rhythm: true,
            use_page_offsets: true,
            spacing_slope: spacing::DEFAULT_SPACING_SLOPE,
            spacing_density: spacing::DEFAULT_SPACING_DENSITY,
            last_system_fill_limit: spacing::DEFAULT_LAST_SYSTEM_FILL_LIMIT,
            draw_melody_barline_ties: true,
            beam_grouping: BeamGroupingMode::HalfBarEighths,
            draw_similes: false,
            fold_sections: false,
            hide_section_labels: false,
            section_labels_over_staff: false,
            column_page_height: None,
            tight_system_spacing: false,
            fit_whole_section_on_one_system: false,
        }
    }

    /// Snippet preset for small embedded chart excerpts.
    ///
    /// Optimized for displaying chart snippets in documentation, tutorials,
    /// or inline displays with minimal margins.
    #[must_use]
    pub fn snippet() -> Self {
        Self {
            margins: PageMargins {
                top: 20.0,
                bottom: 20.0,
                left: 20.0,
                right: 20.0,
            },
            spatium: 5.0,
            system_spacing: 30.0,
            max_measures_per_system: 4,
            min_measure_width: 80.0,
            harmony_style: HarmonyStyle::musejazz(),
            hide_repeated_chords: false,
            name_cluster_beat_one: false,
            use_stems: true,
            auto_rhythm_slashes: true,
            show_measure_numbers: true,
            measure_number_offset: 0,
            count_in_measures: 0,
            count_in_uses_negative_numbers: false,
            snippet_mode: true,
            min_chord_symbol_gap: DEFAULT_MIN_CHORD_SYMBOL_GAP,
            push_alters_rhythm: true,
            use_page_offsets: true,
            spacing_slope: spacing::DEFAULT_SPACING_SLOPE,
            spacing_density: spacing::DEFAULT_SPACING_DENSITY,
            last_system_fill_limit: spacing::DEFAULT_LAST_SYSTEM_FILL_LIMIT,
            draw_melody_barline_ties: true,
            beam_grouping: BeamGroupingMode::HalfBarEighths,
            draw_similes: false,
            fold_sections: false,
            hide_section_labels: false,
            section_labels_over_staff: false,
            column_page_height: None,
            tight_system_spacing: false,
            fit_whole_section_on_one_system: false,
        }
    }

    /// iReal Pro-inspired preset for a specific viewport size class.
    ///
    /// Varies staff size and layout density per device class — a phone gets
    /// a few large measures rather than many tiny ones. All breakpoints share
    /// iReal Pro's reading style: no stems, no auto rhythm slashes, explicit
    /// repeated chords, no melody barline ties, jazz half-bar beam grouping.
    #[must_use]
    pub fn responsive_for(breakpoint: Breakpoint) -> Self {
        // root_size derived from spatium so chord symbols and staff scale
        // together. Desktop ratio (24/7 ≈ 3.43) is the iReal Pro baseline.
        //
        // left_margin > base_margin because section-label capsules (VS 1,
        // CH 1, etc.) render in the left margin. Without enough room they
        // get cut off. Right margin stays compact so the chart fills the
        // viewport.
        //
        // top_margin must clear the first row's chord symbols, which sit
        // above the staff: root_size + breathing room. Otherwise the
        // chords for measure 1 render above y=0 and get clipped.
        let (spatium, margin, left_margin, system_spacing, min_measure_width, min_gap, root_size) = match breakpoint {
            Breakpoint::Phone => (12.0, 12.0, 56.0, 64.0, 110.0, 12.0, 40.0),
            Breakpoint::Tablet => (9.0, 16.0, 60.0, 48.0, 88.0, 10.0, 30.0),
            Breakpoint::Desktop => (7.0, 18.0, 64.0, 38.0, 72.0, 8.0, 24.0),
        };

        let top_margin: f64 = (root_size + 14.0_f64).max(margin);

        Self {
            margins: PageMargins {
                top: top_margin,
                bottom: margin * 1.3,
                left: left_margin,
                right: margin,
            },
            spatium,
            system_spacing,
            max_measures_per_system: breakpoint.measures_per_system(),
            min_measure_width,
            harmony_style: HarmonyStyle::ireal_pro_screen().with_root_size(root_size),
            hide_repeated_chords: false,
            name_cluster_beat_one: false,
            use_stems: false,
            auto_rhythm_slashes: false,
            show_measure_numbers: false,
            measure_number_offset: 0,
            count_in_measures: 0,
            count_in_uses_negative_numbers: false,
            snippet_mode: true,
            min_chord_symbol_gap: min_gap,
            push_alters_rhythm: false,
            use_page_offsets: false,
            spacing_slope: 1.0,
            spacing_density: 1.35,
            last_system_fill_limit: 0.85,
            draw_melody_barline_ties: false,
            beam_grouping: BeamGroupingMode::JazzHalfBar,
            draw_similes: false,
            fold_sections: false,
            hide_section_labels: false,
            section_labels_over_staff: false,
            column_page_height: None,
            tight_system_spacing: false,
            fit_whole_section_on_one_system: false,
        }
    }

    /// iReal Pro-inspired responsive screen preset with fixed sizing.
    ///
    /// For phones/tablets and rehearsal screens: no paper shadow, larger
    /// chord symbols, compact margins, four measures per system, repeated
    /// chord names shown explicitly for fast reading.
    ///
    /// For viewport-aware sizing, prefer [`Self::responsive_for`].
    #[must_use]
    pub fn ireal_pro_responsive() -> Self {
        Self {
            margins: PageMargins {
                top: 18.0,
                bottom: 24.0,
                left: 18.0,
                right: 18.0,
            },
            spatium: 7.0,
            system_spacing: 34.0,
            max_measures_per_system: 4,
            min_measure_width: 72.0,
            harmony_style: HarmonyStyle::ireal_pro_screen(),
            hide_repeated_chords: false,
            name_cluster_beat_one: false,
            use_stems: false,
            auto_rhythm_slashes: false,
            show_measure_numbers: false,
            measure_number_offset: 0,
            count_in_measures: 0,
            count_in_uses_negative_numbers: false,
            snippet_mode: true,
            min_chord_symbol_gap: 8.0,
            push_alters_rhythm: false,
            use_page_offsets: false,
            spacing_slope: 1.0,
            spacing_density: 1.35,
            last_system_fill_limit: 0.85,
            draw_melody_barline_ties: false,
            beam_grouping: BeamGroupingMode::JazzHalfBar,
            draw_similes: false,
            fold_sections: false,
            hide_section_labels: false,
            section_labels_over_staff: false,
            column_page_height: None,
            tight_system_spacing: false,
            fit_whole_section_on_one_system: false,
        }
    }

    /// Apply settings from a parsed chart (`\AUTO_RHYTHM_SLASHES=…`,
    /// `\PUSH_ALTERS_RHYTHM=…`, …).
    #[must_use]
    pub fn with_chart_settings(mut self, settings: &crate::chart::ChartSettings) -> Self {
        self.auto_rhythm_slashes = settings.auto_rhythm_slashes();
        self.push_alters_rhythm = settings.push_alters_rhythm();
        self.draw_similes = settings.repeat_bar_signs().unwrap_or(self.draw_similes);
        match settings.repeat_chord_symbols() {
            crate::chart::RepeatChordSymbols::Changes => {}
            crate::chart::RepeatChordSymbols::Clusters => self.name_cluster_beat_one = true,
            crate::chart::RepeatChordSymbols::Always => self.hide_repeated_chords = false,
        }
        self
    }

    /// The staff size and the bars a line a chart asks of its printed page.
    /// A phone's column and a chart being fitted to one page have their own.
    #[must_use]
    pub(super) fn with_printed_page(self, settings: &crate::chart::ChartSettings) -> Self {
        if self.snippet_mode || self.tight_system_spacing {
            return self;
        }
        let mut config = self;
        if let Some(size) = settings.staff_size() {
            let (margins, root) = (config.margins, config.harmony_style.root_size);
            config = config.with_scale(size);
            config.margins = margins;
            config.harmony_style = config.harmony_style.with_root_size(root * size);
        }
        if let Some(bars) = settings.bars_per_line() {
            config.max_measures_per_system = bars;
        }
        config
    }

    /// Disable page offsets for single-page export.
    ///
    /// When disabled, the page renders at (0, 0) instead of (20, 20),
    /// suitable for PDF export or edge-to-edge bitmap output.
    #[must_use]
    pub fn for_export(mut self) -> Self {
        self.use_page_offsets = false;
        self
    }

    /// The master rhythm chart in a phone's column: the same four bars a line
    /// from edge to edge, each section named over its first line instead of in
    /// a margin, lines close where nothing is between them, in pages
    /// `page_height` tall when it is read page by page.
    #[must_use]
    pub fn phone_column(page_height: Option<f64>) -> Self {
        Self {
            margins: PageMargins {
                top: 6.0,
                right: 8.0,
                bottom: 24.0,
                left: 8.0,
            },
            tight_system_spacing: true,
            section_labels_over_staff: true,
            column_page_height: page_height,
            ..Self::master_rhythm()
        }
        .with_page_offsets(true)
    }

    /// Set whether to use page offsets for multi-page viewing.
    #[must_use]
    pub fn with_page_offsets(mut self, use_offsets: bool) -> Self {
        self.use_page_offsets = use_offsets;
        self
    }

    /// Sizes for a chart that carries written notes. The screen presets size
    /// the staff for chord symbols read at arm's length — a 12pt space on a
    /// phone — and at that size a bar of eighths takes a line to itself.
    /// Notation reads at print size (a 6pt space is a printed part's staff,
    /// on a phone held nearer than a stand), so the staff is capped there and the
    /// spacing and chord symbols scale with it. The left margin keeps its
    /// room for the section badges, and the top margin clears the first
    /// row's chord symbols at their new size.
    #[must_use]
    pub fn for_notation(self) -> Self {
        const NOTATION_SPATIUM: f64 = 6.0;
        if self.spatium <= NOTATION_SPATIUM {
            return self;
        }
        let f = NOTATION_SPATIUM / self.spatium;
        let root = (self.harmony_style.root_size * f).max(20.0);
        let left = self.margins.left;
        let mut c = self.with_scale(f);
        c.harmony_style = c.harmony_style.with_root_size(root);
        c.margins.left = left;
        c.margins.top = (root + 14.0).max(c.margins.top);
        c
    }

    /// Apply a uniform scale factor to spatium, spacing, gaps, and margins.
    ///
    /// `factor` is clamped to `[0.1, 10.0]` and ignored if non-finite. Use
    /// for DPI scaling or user-controlled zoom — every geometric field
    /// scales together so notes / spacing / margins stay coherent.
    #[must_use]
    pub fn with_scale(mut self, factor: f64) -> Self {
        if !factor.is_finite() {
            return self;
        }
        let f = factor.clamp(0.1, 10.0);
        self.spatium *= f;
        self.system_spacing *= f;
        self.min_measure_width *= f;
        self.min_chord_symbol_gap *= f;
        self.margins.top *= f;
        self.margins.bottom *= f;
        self.margins.left *= f;
        self.margins.right *= f;
        self
    }
}
