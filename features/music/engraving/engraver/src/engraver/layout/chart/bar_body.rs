//! One bar on its line: what the continuous loop and the arrangement's
//! timeline both draw for a bar (#1139), so a chart reads the same in
//! either: its notes and slashes, a key change in it, its chords'
//! symbols, its cues, dynamics, hairpins and staff text, a volta over it,
//! its repeats and its closing barline.

use std::collections::HashMap;

use super::annotations::{BarNotations, volta_at};
use super::bar_chords::BarChordFrame;
use super::section_plan::{MeterRun, SectionPlan, change_highlight_color, key_change_indicator_node};
use super::{ChartLayoutEngine, MeasureLayoutParams, chord_layout, chord_renderer, constants, measure_pass, melody_note_extent, notation_renderer};
use crate::Chart;
use crate::chart::RestRun;
use crate::engraver::layout::context::LayoutContext;
use crate::engraver::layout::segment_list::SegmentList;
use crate::engraver::layout::tlayout::BarlineType;
use crate::engraver::layout::text_metrics::TextFontMetrics;
use crate::engraver::layout::tlayout::HarmonyStyle;
use crate::engraver::scene::id::{ElementType, SemanticId};
use crate::engraver::scene::node::SceneNode;
use kurbo::Affine;

/// Where a bar is drawn and what it's drawn from.
pub(super) struct BarFrame<'a, 'c> {
    pub(super) chart: &'c Chart,
    pub(super) chart_section: &'c crate::chart::types::ChartSection,
    /// Its section's plan (melodies carried over barlines, pushes back
    /// into it, key changes).
    pub(super) plan: &'a SectionPlan<'c>,
    pub(super) measure: &'c crate::chart::types::Measure,
    pub(super) measure_idx: usize,
    /// Its place on its line: 0, the line's first.
    pub(super) local_measure_idx: usize,
    pub(super) sys_idx: usize,
    pub(super) global_system_index: usize,
    /// Its number among every bar drawn, from 0.
    pub(super) global_measure_index: usize,
    pub(super) measure_x: f64,
    pub(super) this_measure_width: f64,
    /// The widths of every bar on its line, its own at `local_measure_idx`
    /// (where a volta over it ends).
    pub(super) distributed_widths: &'a [f64],
    pub(super) staff_y: f64,
    pub(super) content_x: f64,
    pub(super) content_width: f64,
    pub(super) clef_width: f64,
    pub(super) system_artic_lift: f64,
    pub(super) section_start_dynamic_stack: Option<notation_renderer::DynamicStackAnchor>,
    pub(super) chart_measurements: &'a measure_pass::ChartMeasurements,
    pub(super) global_section_measure_offset: usize,
    pub(super) time_signature: (u8, u8),
    pub(super) harmony_style: &'a HarmonyStyle,
    pub(super) text_metrics: &'a TextFontMetrics,
    pub(super) ctx: &'a LayoutContext<'a>,
}

/// What runs on from bar to bar along a line.
pub(super) struct BarRun<'r> {
    pub(super) meter_run: &'r mut MeterRun,
    pub(super) previous_chord_symbol: &'r mut Option<String>,
    pub(super) id_counter: &'r mut u64,
    pub(super) system_skyline: &'r mut notation_renderer::MeasureSkyline,
}

impl ChartLayoutEngine {
    /// Bar `frame` drawn into `root`: everything of it but where its beats
    /// are in time, which its segments (returned) say.
    #[allow(clippy::too_many_lines)]
    pub(super) fn lay_bar(&self, frame: BarFrame<'_, '_>, run: BarRun<'_>, root: &mut SceneNode) -> SegmentList {
        let BarFrame {
            chart,
            chart_section,
            plan,
            measure,
            measure_idx,
            local_measure_idx,
            sys_idx,
            global_system_index,
            global_measure_index,
            measure_x,
            this_measure_width,
            distributed_widths,
            staff_y,
            content_x,
            content_width,
            clef_width,
            system_artic_lift,
            section_start_dynamic_stack,
            chart_measurements,
            global_section_measure_offset,
            time_signature,
            harmony_style,
            text_metrics,
            ctx,
        } = frame;
        let melody_data_map: &HashMap<_, _> = &plan.melody_data_map;
        let push_spillback_map: &HashMap<_, _> = &plan.push_spillback_map;
        let key_changes_in_section: &HashMap<_, _> = &plan.key_changes_in_section;
        let staff_height = self.config.spatium * 4.0;
        let meter_run = &mut *run.meter_run;
        let mut previous_chord_symbol = run.previous_chord_symbol.take();
        let mut id_counter = *run.id_counter;
        let mut system_skyline = std::mem::replace(run.system_skyline, notation_renderer::MeasureSkyline::new());
        let mut measure_x = measure_x;
        let _ = sys_idx;
        let melody_data = melody_data_map.get(&measure_idx);

        // Per-measure chord-symbol Y (see paginated path for rationale).
        let this_measure_extra_above = melody_data
            .map(|md| melody_note_extent(md, self.config.spatium, self.section_proto_clef(chart, chart_section)).0)
            .unwrap_or(0.0);
        let this_chord_y = staff_y + constants::CHORD_Y_OFFSET - this_measure_extra_above - system_artic_lift;

        // Get distributed width for this measure

        // Get spillback chords for this measure (from next measure pushing back)
        let spillbacks = push_spillback_map.get(&measure_idx).map(|v| v.as_slice());

        // is_boundary: first measure of section needs width for pushed chords
        let is_section_boundary = measure_idx == 0;
        let measure_ts = measure.time_signature;
        let meter = meter_run.enter(measure_ts);
        let measure_result = self.layout_measure(MeasureLayoutParams {
            harmony_style,
            measure,
            melody_data,
            spillbacks,
            measure_width: this_measure_width,
            include_clef: false,
            include_time_sig: meter.changed,
            time_signature: measure_ts,
            time_sig_color: meter.highlight.then(change_highlight_color),
            clef: self.section_proto_clef(chart, chart_section),
            ctx,
            id_base: id_counter,
            is_boundary: is_section_boundary,
            tied_in: local_measure_idx == 0 && super::tied_into(chart_section, measure_idx),
        });
        id_counter += 10;

        // Red key-change indicator when a key change lands on a
        // measure mid-system. A change on the system's first
        // measure is shown by the red prefix key signature
        // instead (see `system_starts_with_key_change`), so skip
        // it here to avoid stacking two key sigs.
        if let Some(kc) = key_changes_in_section.get(&measure_idx).filter(|_| local_measure_idx != 0) {
            let kc_node = key_change_indicator_node(
                kc,
                measure_x,
                staff_y,
                self.config.spatium,
                self.section_clef_for(chart, chart_section),
                ctx,
                id_counter,
            );
            id_counter += 1;
            root.add_child(kc_node);
        }

        let segment_positions: Vec<f64> = self.get_chord_rest_positions(&measure_result);
        let segment_ticks: Vec<i32> = chord_layout::get_chord_rest_ticks(&measure_result);

        let mut measure_container = SceneNode::group(SemanticId::new(ElementType::Measure, id_counter));
        id_counter += 1;
        measure_container.transform = Affine::translate((measure_x, staff_y + 2.0 * self.config.spatium));
        notation_renderer::add_scene_obstacles(
            &mut system_skyline,
            &measure_result.scene,
            measure_container.transform,
            true,
            true,
        );
        let measure_result_scene = measure_result.scene;
        measure_container.add_child(measure_result_scene);
        root.add_child(measure_container);

        // Add measure number on first measure of each system.
        // Prefer the import-time source number (e.g. MusicXML
        // `<measure number="…">`) so count-in numbering carries
        // through — LotF's first musical bar is xml measure 3.
        let display_measure_num = measure
            .source_measure_number
            .map(|n| n as i32)
            .unwrap_or((global_measure_index as i32) + 1);
        let is_first_of_system = local_measure_idx == 0;
        if self.config.show_measure_numbers && is_first_of_system {
            let measure_num_node = self.create_measure_number(display_measure_num, content_x, staff_y, id_counter);
            id_counter += 1;
            // Ink a cue, volta or tempo over the bar must stay clear of.
            if let Some(bounds) = self.measure_number_ink(&measure_num_node) {
                system_skyline.add_above(bounds);
            }
            root.add_child(measure_num_node);
        }


        // Render chord symbols using chord_renderer module
        // Look up pre-computed measurements for this measure
        let global_idx = global_section_measure_offset + measure_idx;
        let bar_chords = self.render_bar_chords(
            &BarChordFrame {
                measure,
                section: chart_section,
                measure_idx,
                local_measure_idx,
                global_system_index,
                page_number: None, // Continuous mode has no pages,
                measure_x,
                measure_width: this_measure_width,
                chord_y: this_chord_y,
                articulation_lift: system_artic_lift,
                internal_push_positions: &measure_result.internal_push_positions,
                spillback_positions: &measure_result.spillback_positions,
                note_line_stacks: &measure_result.note_line_stacks,
                segment_positions: &segment_positions,
                segment_ticks: &segment_ticks,
                spillbacks,
                harmony_style,
                time_signature,
                measure_measurements: chart_measurements.get(global_idx),
                hide_simile_chords: false,
            },
            &mut previous_chord_symbol,
            &mut id_counter,
            ctx,
        );
        let chord_obstacles = bar_chords.chord_bounds;
        // Kept for anchoring suspension figures to their chords;
        // `chord_obstacles` itself is consumed as obstacles below.
        let suspension_chord_bounds = chord_obstacles.clone();

        for node in &bar_chords.chords {
            notation_renderer::add_scene_obstacles(&mut system_skyline, node, Affine::IDENTITY, true, true);
        }
        for node in bar_chords.chords {
            root.add_child(node);
        }
        for node in &bar_chords.spillback_chords {
            notation_renderer::add_scene_obstacles(&mut system_skyline, node, Affine::IDENTITY, true, true);
        }
        for node in bar_chords.spillback_chords {
            root.add_child(node);
        }

        // Render text cues below the staff. They are routed
        // through the notation skyline below so they avoid
        // dynamics, figured bass, hairpins, and staff text.
        let cue_nodes = if !measure.text_cues.is_empty() {
            chord_renderer::render_text_cues(
                &measure.text_cues,
                measure_x,
                staff_y,
                staff_height,
                self.config.spatium,
                &mut id_counter,
            )
        } else {
            Vec::new()
        };

        // Staff-attached notations (dynamics, staff text, figured bass, hairpins).
        let notation_frame = notation_renderer::MeasureFrame {
            measure_x,
            measure_width: this_measure_width,
            staff_y,
            staff_height,
            chord_y: this_chord_y,
            spatium: self.config.spatium,
            beats_per_measure: time_signature.0,
            source_measure_width: measure.source_measure_width,
            segment_positions: Some(&segment_positions),
            system_start_dynamic_x: (local_measure_idx == 0).then_some(content_x + clef_width * 0.5),
            section_start_dynamic_stack: (sys_idx == 0 && local_measure_idx == 0)
                .then_some(section_start_dynamic_stack.clone())
                .flatten(),
        };
        // Per-system skyline (mirrors MuseScore Skyline + Autoplace).
        // Seed with the actual rendered chord bounds so
        // notations avoid chord text without treating the
        // whole measure as occupied.
        for bounds in chord_obstacles {
            system_skyline.add_above(bounds);
            system_skyline.add_below(bounds);
        }
        // Seed below skyline with the staff itself so below
        // elements don't intrude into the staff lines.
        let staff_band = kurbo::Rect::new(
            if local_measure_idx == 0 { content_x } else { measure_x },
            staff_y - self.config.spatium * 0.2,
            measure_x + this_measure_width,
            staff_y + staff_height + self.config.spatium * 0.4,
        );
        system_skyline.add_above(staff_band);
        system_skyline.add_below(staff_band);
        let autoplace_gap = self.config.spatium * 0.1;
        for n in self.place_bar_notations(
            BarNotations {
                measure,
                section_measures: chart_section.measures(),
                measure_idx,
                frame: &notation_frame,
                chord_bounds: &suspension_chord_bounds,
                cue_nodes,
                bar_end: measure_x + this_measure_width,
                line_end: content_x + content_width,
                tempo: super::annotations::tempo_change_at(chart, chart_section, measure_idx),
            },
            &mut system_skyline,
            text_metrics,
            &mut id_counter,
        ) {
            root.add_child(n);
        }
        if let Some(span) = volta_at(chart_section.measures(), measure_idx, local_measure_idx == 0) {
            let volta_end_local = (local_measure_idx + span.remaining).min(distributed_widths.len());
            let volta_x_end = measure_x + distributed_widths[local_measure_idx..volta_end_local].iter().sum::<f64>();
            let closes_in_system = local_measure_idx + span.remaining <= distributed_widths.len();
            let volta_node = notation_renderer::render_volta_span(
                span.volta,
                &notation_frame,
                volta_x_end,
                closes_in_system && span.closed,
                span.continued,
                &mut id_counter,
            );
            if let Some(volta_node) =
                notation_renderer::autoplace_node(&mut system_skyline, volta_node, true, autoplace_gap)
            {
                root.add_child(volta_node);
            }
        }

        // Start-of-measure forward repeat (left edge).
        if matches!(measure.start_repeat, crate::chart::notations::RepeatMark::Forward) {
            root.add_child(self.draw_barline(measure_x, staff_y, staff_height, BarlineType::StartRepeat));
        }

        measure_x += this_measure_width;

        // Inside a long rest there is no barline.
        if measure.rest_run.is_none_or(RestRun::is_last) {
            root.add_child(self.draw_barline(measure_x, staff_y, staff_height, Self::end_barline_type(measure)));
        }

        // How many times the repeat plays, over its closing
        // barline — the same mark the paginated path draws,
        // because the same chart scrolled is still the chart.
        if matches!(measure.end_repeat, crate::chart::notations::RepeatMark::Backward) {
            let label = self.create_repeat_count_label(measure.repeat_count.max(2), measure_x, staff_y, id_counter);
            id_counter += 1;
            if let Some(label) =
                notation_renderer::autoplace_node(&mut system_skyline, label, true, self.config.spatium * 0.1)
            {
                root.add_child(label);
            }
        }

        let measure_result_segments = measure_result.segments;
        *run.previous_chord_symbol = previous_chord_symbol;
        *run.id_counter = id_counter;
        *run.system_skyline = system_skyline;
        let _ = measure_x;
        measure_result_segments
    }
}
