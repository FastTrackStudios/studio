//! One bar on its line, and the line once its bars are on it: what the
//! pages, the continuous column and the arrangement's timeline all draw
//! (#1139), so a chart reads the same in each. A bar brings its notes and
//! slashes, a key change in it, its chords' symbols, its cues, dynamics and
//! staff text, a volta over it, its repeats and its closing barline; the
//! line, what runs over its barlines ([`spanners`](super::spanners)), one
//! height for its chord symbols, and the room everything hung off the staff
//! needs.

use super::annotations::{BarNotations, PendingNotation, volta_at};
use super::bar_chords::BarChordFrame;
use super::section_plan::{MeterRun, SectionPlan, change_highlight_color, key_change_indicator_node};
use super::spanners::{Carried, LaidBar, LineSpan, line_arcs, line_hairpins, line_paces};
use super::vertical_spacing::record_system_ink_bottom;
use super::{ChartLayoutEngine, MeasureLayoutParams, chord_layout, chord_renderer, constants, lyric_lane, measure_pass, notation_renderer};
use crate::Chart;
use crate::chart::RestRun;
use crate::engraver::layout::context::LayoutContext;
use crate::engraver::layout::segment_list::SegmentList;
use crate::engraver::layout::text_metrics::TextFontMetrics;
use crate::engraver::layout::tlayout::BarlineType;
use crate::engraver::layout::tlayout::HarmonyStyle;
use crate::engraver::scene::id::{ElementType, SemanticId};
use crate::engraver::scene::node::SceneNode;
use chord_chart::chart::types::{ChartSection, Measure};
use kurbo::{Affine, Rect, Vec2};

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
    /// Whether it closes the chart, with a final barline.
    pub(super) is_final: bool,
    pub(super) system_artic_lift: f64,
    pub(super) section_start_dynamic_stack: Option<notation_renderer::DynamicStackAnchor>,
    pub(super) chart_measurements: &'a measure_pass::ChartMeasurements,
    pub(super) global_section_measure_offset: usize,
    pub(super) harmony_style: &'a HarmonyStyle,
    pub(super) text_metrics: &'a TextFontMetrics,
    pub(super) ctx: &'a LayoutContext<'a>,
}

/// How many pickups `chart` has before bar `at` of `section`.
fn pickups_before(chart: &Chart, section: &ChartSection, at: usize) -> usize {
    let pickups = |measures: &[Measure]| measures.len() - Measure::counted(measures);
    let earlier = chart.sections.iter().take_while(|other| !std::ptr::eq(*other, section));
    earlier.map(|other| pickups(other.measures())).sum::<usize>() + pickups(&section.measures()[..at.min(section.measures().len())])
}

/// What runs on from bar to bar along a line.
pub(super) struct BarRun<'r> {
    pub(super) meter_run: &'r mut MeterRun,
    pub(super) previous_chord_symbol: &'r mut Option<String>,
    pub(super) id_counter: &'r mut u64,
}

/// A line while its bars go on it: its ink so far, and what waits until
/// they are all there.
pub(super) struct Line {
    page: Option<u32>,
    system: usize,
    pub(super) skyline: notation_renderer::MeasureSkyline,
    /// The bars on it, where they stand.
    bars: Vec<LaidBar>,
    /// Its chord symbols, which share one height.
    chords: Vec<(SceneNode, &'static str)>,
    /// Endings' brackets and repeat counts, then the bars' own notations.
    over: Vec<(SceneNode, &'static str)>,
    pending: Vec<PendingNotation>,
    /// The row of its section's name over it (its badge, then its note):
    /// what the tempo's marks stand clear of.
    pub(super) heading: Option<Rect>,
    /// The lowest ink on it, and what put it there.
    pub(super) ink_bottom: f64,
    pub(super) contributors: Vec<String>,
}

impl Line {
    pub(super) fn new(page: Option<u32>, system: usize, staff_bottom: f64) -> Line {
        Line {
            page,
            system,
            skyline: notation_renderer::MeasureSkyline::new(),
            bars: Vec::new(),
            chords: Vec::new(),
            over: Vec::new(),
            pending: Vec::new(),
            heading: None,
            ink_bottom: staff_bottom,
            contributors: Vec::new(),
        }
    }

    /// `node` onto the line for good.
    fn draw(&mut self, root: &mut SceneNode, node: SceneNode, what: &str) {
        // Only a page closes up on its lines' ink.
        if self.page.is_some() {
            record_system_ink_bottom(&mut self.ink_bottom, &mut self.contributors, &node, what);
        }
        root.add_child(node);
    }
}

/// A tempo mark placed over its line's ink, the mark moved `dx` to the right
/// being `mark(dx)`: as low as the chord symbols let it, or, where that is
/// on the section's badge or the note beside it, in their row after them.
fn over_line(
    skyline: &mut notation_renderer::MeasureSkyline,
    heading: &mut Option<Rect>,
    gap: f64,
    spatium: f64,
    mark: impl Fn(f64) -> SceneNode,
) -> Option<SceneNode> {
    let bounds = notation_renderer::ink_box;
    let mut node = mark(0.0);
    let lift = notation_renderer::lift_over(skyline, &[&node], gap);
    if let Some(row) = heading
        && let Some(ink) = bounds(&node).map(|ink| ink - Vec2::new(0.0, lift))
    {
        let near = row.inflate(0.6 * spatium, 0.3 * spatium);
        if near.overlaps(ink) {
            node = mark(row.x1 + spatium - ink.x0);
            notation_renderer::shift_node_xy(&mut node, 0.0, row.center().y - (ink.center().y + lift));
            row.x1 = bounds(&node).map_or(row.x1, |ink| row.x1.max(ink.x1));
        }
    }
    notation_renderer::autoplace_node(skyline, node, true, gap)
}

/// Whether `node` is the accent, marcato or staccato over a chord's slash.
fn is_attack_mark(node: &SceneNode) -> bool {
    matches!(
        node.metadata.get("element_type").map(String::as_str),
        Some("accent" | "marcato" | "staccato")
    )
}

impl ChartLayoutEngine {
    /// Bar `frame` drawn onto `line`, but for what waits until the line's
    /// bars are all there ([`Self::finish_line`]). Returns its segments,
    /// which say where its beats are.
    #[allow(clippy::too_many_lines)]
    pub(super) fn lay_bar(&self, frame: BarFrame<'_, '_>, run: BarRun<'_>, line: &mut Line, root: &mut SceneNode) -> SegmentList {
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
            is_final,
            system_artic_lift,
            section_start_dynamic_stack,
            chart_measurements,
            global_section_measure_offset,
            harmony_style,
            text_metrics,
            ctx,
        } = frame;
        let BarRun {
            meter_run,
            previous_chord_symbol,
            id_counter,
        } = run;
        let spatium = self.config.spatium;
        let staff_height = spatium * 4.0;
        let bar_end = measure_x + this_measure_width;
        let melody_data = plan.melody_data_map.get(&measure_idx);
        let chord_y = staff_y + constants::CHORD_Y_OFFSET - system_artic_lift;
        // Chords the next bar pushes back into this one.
        let spillbacks = plan.push_spillback_map.get(&measure_idx).map(|v| v.as_slice());

        let measure_ts = measure.time_signature;
        // A pickup shows the meter it leads into.
        let drawn_ts = measure.drawn_meter();
        let meter = meter_run.enter(drawn_ts);
        // Red key-change indicator when a key change lands on a
        // measure mid-system. A change on the system's first
        // measure is shown by the red prefix key signature
        // instead (see `system_starts_with_key_change`), so skip
        // it here to avoid stacking two key sigs.
        let mut opening_room = 0.0;
        if let Some(kc) = plan.key_changes_in_section.get(&measure_idx).filter(|_| local_measure_idx != 0) {
            let clef = self.section_clef_for(chart, chart_section);
            // Past the dots of a repeat that opens here.
            let repeat = if measure.start_repeat == crate::chart::notations::RepeatMark::None {
                0.0
            } else {
                1.6 * spatium
            };
            let (sign, room) = key_change_indicator_node(kc, measure_x + repeat, staff_y, spatium, clef, ctx, *id_counter);
            root.add_child(sign);
            opening_room = room + repeat;
            *id_counter += 1;
        }
        let mut measure_result = self.layout_measure(MeasureLayoutParams {
            harmony_style,
            measure,
            melody_data,
            spillbacks,
            measure_width: this_measure_width,
            include_clef: false,
            include_time_sig: meter.changed,
            time_signature: if meter.changed { drawn_ts } else { measure_ts },
            time_sig_color: meter.highlight.then(change_highlight_color),
            clef: self.section_proto_clef(chart, chart_section),
            ctx,
            id_base: *id_counter,
            // A line's first bar needs room for the chords pushed into it.
            is_boundary: super::chord_renderer::is_at_boundary(measure_idx, local_measure_idx),
            opening_room,
        });
        *id_counter += 10;

        let segment_positions: Vec<f64> = self.get_chord_rest_positions(&measure_result);
        let segment_ticks: Vec<i32> = chord_layout::get_chord_rest_ticks(&measure_result);

        let mut measure_container = SceneNode::group(SemanticId::new(ElementType::Measure, *id_counter));
        *id_counter += 1;
        measure_container.transform = Affine::translate((measure_x, staff_y + 2.0 * spatium));
        if let Some(page) = line.page {
            measure_container.metadata.insert("page".to_string(), page.to_string());
        }
        notation_renderer::add_scene_obstacles(&mut line.skyline, &measure_result.scene, measure_container.transform, true, true);
        measure_container.add_child(std::mem::replace(&mut measure_result.scene, SceneNode::anonymous_group()));
        line.draw(root, measure_container, "measure");

        // Add measure number on first measure of each system.
        // Prefer the import-time source number (e.g. MusicXML
        // `<measure number="…">`) so count-in numbering carries
        // through — LotF's first musical bar is xml measure 3.
        // A pickup isn't counted: it has none, and the bars after it count on
        // without it.
        if self.config.show_measure_numbers && local_measure_idx == 0 && measure.pickup.is_none() {
            let number = measure.source_measure_number.map_or_else(
                || (global_measure_index - pickups_before(chart, chart_section, measure_idx).min(global_measure_index)) as i32 + 1,
                |n| n as i32,
            );
            let node = self.create_measure_number(number, content_x, staff_y, *id_counter);
            *id_counter += 1;
            // Ink a cue, volta or tempo over the bar must stay clear of.
            if let Some(bounds) = self.measure_number_ink(&node) {
                line.skyline.add_above(bounds);
            }
            line.draw(root, node, "measure_number");
        }

        let bar_chords = self.render_bar_chords(
            &BarChordFrame {
                chart,
                measure,
                section: chart_section,
                measure_idx,
                local_measure_idx,
                global_system_index,
                page_number: line.page,
                measure_x,
                measure_width: this_measure_width,
                chord_y,
                articulation_lift: system_artic_lift,
                internal_push_positions: &measure_result.internal_push_positions,
                spillback_positions: &measure_result.spillback_positions,
                segment_positions: &segment_positions,
                segment_ticks: &segment_ticks,
                spillbacks,
                harmony_style,
                time_signature: measure_ts,
                measure_measurements: chart_measurements.get(global_section_measure_offset + measure_idx),
                hide_simile_chords: measure.simile && self.config.draw_similes,
            },
            previous_chord_symbol,
            id_counter,
            ctx,
        );
        line.chords.extend(bar_chords.chords.into_iter().map(|node| (node, "chord")));
        line.chords
            .extend(bar_chords.spillback_chords.into_iter().map(|node| (node, "spillback_chord")));

        // Render text cues below the staff. They are routed
        // through the notation skyline below so they avoid
        // dynamics, figured bass, hairpins, and staff text.
        let cue_nodes = if measure.text_cues.is_empty() {
            Vec::new()
        } else {
            chord_renderer::render_text_cues(&measure.text_cues, measure_x, staff_y, staff_height, spatium, id_counter)
        };

        // Staff-attached notations (dynamics, staff text, figured bass).
        let notation_frame = notation_renderer::MeasureFrame {
            measure_x,
            measure_width: this_measure_width,
            staff_y,
            staff_height,
            chord_y,
            spatium,
            beats_per_measure: measure_ts.0,
            source_measure_width: measure.source_measure_width,
            segment_positions: Some(&segment_positions),
            segment_ticks: &segment_ticks,
            ticks_per_beat: super::symbol_spacing::ticks_per_beat(measure_ts),
            system_start_dynamic_x: (local_measure_idx == 0).then_some(content_x + clef_width * 0.5),
            section_start_dynamic_stack: (sys_idx == 0 && local_measure_idx == 0)
                .then_some(section_start_dynamic_stack)
                .flatten(),
        };
        // Seed the skyline with the staff itself so nothing hung off it
        // intrudes into its lines.
        let staff_band = kurbo::Rect::new(
            if local_measure_idx == 0 { content_x } else { measure_x },
            staff_y - spatium * 0.2,
            bar_end,
            staff_y + staff_height + spatium * 0.4,
        );
        line.skyline.add_above(staff_band);
        line.skyline.add_below(staff_band);
        let notations = self.bar_notations(
            BarNotations {
                measure,
                measure_idx,
                frame: &notation_frame,
                chord_bounds: &bar_chords.chord_bounds,
                cue_nodes,
                bar_end,
                line_start: content_x,
                line_end: content_x + content_width,
                tempo: super::annotations::tempo_change_at(chart, chart_section, measure_idx),
            },
            line.page,
            global_system_index,
            text_metrics,
            id_counter,
        );
        let is_dynamic = |node: &SceneNode| node.metadata.get("element_type").is_some_and(|kind| kind == "dynamic");
        let dynamics = notations
            .iter()
            .filter(|(node, _, _)| is_dynamic(node))
            .filter_map(|(node, _, _)| notation_renderer::scene_ink_bounds(node, Affine::IDENTITY))
            .collect();
        line.pending.extend(notations);

        if let Some(span) = volta_at(chart_section.measures(), measure_idx, local_measure_idx == 0) {
            let volta_end_local = (local_measure_idx + span.remaining).min(distributed_widths.len());
            let volta_x_end = measure_x + distributed_widths[local_measure_idx..volta_end_local].iter().sum::<f64>();
            let closes_in_system = local_measure_idx + span.remaining <= distributed_widths.len();
            let volta = notation_renderer::render_volta_span(
                span.volta,
                &notation_frame,
                volta_x_end,
                closes_in_system && span.closed,
                span.continued,
                id_counter,
            );
            line.over.push((volta, "volta"));
        }

        // Start-of-measure forward repeat (left edge).
        if matches!(measure.start_repeat, crate::chart::notations::RepeatMark::Forward) {
            line.draw(
                root,
                self.draw_barline(measure_x, staff_y, staff_height, BarlineType::StartRepeat),
                "start_repeat",
            );
        }

        // Closing barline: style and end-repeat aware, and thin-thick on the
        // chart's last bar. Inside a long rest there is none.
        if measure.rest_run.is_none_or(RestRun::is_last) {
            let kind = match Self::end_barline_type(measure) {
                BarlineType::Single if is_final => BarlineType::End,
                other => other,
            };
            line.draw(root, self.draw_barline(bar_end, staff_y, staff_height, kind), "barline");
        }

        // How many times the repeat plays, over its closing barline,
        // including the `x2` a bare repeat implies. Strictly, engraving
        // leaves that one off. But the count is the thing a player is
        // scanning for, and it is easier to find in the same place every
        // time than to notice an absence and know what it means. An ending's
        // bracket already says which pass it is, so there it is left off.
        let passes = measure.repeat_count.max(2);
        let counted = volta_at(chart_section.measures(), measure_idx, true)
            .is_some_and(|span| span.volta.numbers.iter().max().is_some_and(|&last| passes <= usize::from(last) + 1));
        if matches!(measure.end_repeat, crate::chart::notations::RepeatMark::Backward) && !counted {
            let label = self.create_repeat_count_label(passes, bar_end, staff_y, *id_counter);
            *id_counter += 1;
            line.over.push((label, "repeat_count"));
        }

        line.bars.push(LaidBar {
            measure_idx,
            x: measure_x,
            width: this_measure_width,
            onsets: segment_ticks
                .iter()
                .zip(&segment_positions)
                .map(|(&tick, x)| (tick, measure_x + x))
                .collect(),
            ticks: i32::from(measure_ts.0) * (1920 / i32::from(measure_ts.1.max(1))),
            ticks_per_beat: super::symbol_spacing::ticks_per_beat(measure_ts),
            notes: melody_data.is_some_and(|data| data.segments.iter().any(|seg| !seg.is_rest)),
            dynamics,
            arcs: std::mem::take(&mut measure_result.open_arcs),
        });
        measure_result.segments
    }

    /// `line` with all its bars on it, finished: its ties and slurs over the
    /// barlines, its chord symbols at one height above every note, then
    /// what hangs off the staff, each clear of the ink before it, and the
    /// words under all of it (`lyrics`).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn finish_line(
        &self,
        line: &mut Line,
        section: &crate::chart::types::ChartSection,
        span: LineSpan,
        lyrics: bool,
        carried: &mut Carried,
        text_metrics: &TextFontMetrics,
        id_counter: &mut u64,
        root: &mut SceneNode,
    ) {
        let spatium = self.config.spatium;
        // Text over the staff stands clear of the symbols it is stacked on;
        // what hangs below may sit close under its notes.
        // On a phone, further: a dynamic's `p` hangs into the cue under it.
        let below = if self.config.section_labels_over_staff { 0.5 } else { 0.1 };
        let clearance = |above: bool| spatium * if above { 0.5 } else { below };
        for arc in line_arcs(&line.bars, span, carried, id_counter) {
            notation_renderer::add_scene_obstacles(&mut line.skyline, &arc, Affine::IDENTITY, true, true);
            line.draw(root, arc, "arc");
        }

        // One height for the whole line: as high as the symbol that needs
        // the most room over its notes.
        let mut chords = std::mem::take(&mut line.chords);
        if line.bars.iter().any(|bar| bar.notes) {
            // An attack's mark belongs to its slash, not to the symbol over
            // it: it stays down, and the symbols clear it too.
            let marks = chords.extract_if(.., |(node, _)| is_attack_mark(node)).collect::<Vec<_>>();
            for (node, what) in marks {
                notation_renderer::add_scene_obstacles(&mut line.skyline, &node, Affine::IDENTITY, true, true);
                line.draw(root, node, what);
            }
            let nodes: Vec<&SceneNode> = chords.iter().map(|(node, _)| node).collect();
            let lift = notation_renderer::lift_over(&line.skyline, &nodes, spatium * 0.6);
            for (node, _) in &mut chords {
                node.transform = Affine::translate((0.0, -lift)) * node.transform;
            }
        }
        for (node, _) in &chords {
            notation_renderer::add_scene_obstacles(&mut line.skyline, node, Affine::IDENTITY, true, true);
        }
        for (node, what) in chords {
            line.draw(root, node, what);
        }

        // A line's endings stand at one height, as high as the highest needs.
        let (mut voltas, over): (Vec<_>, Vec<_>) = std::mem::take(&mut line.over).into_iter().partition(|(_, what)| *what == "volta");
        let brackets: Vec<&SceneNode> = voltas.iter().map(|(node, _)| node).collect();
        let lift = notation_renderer::lift_over(&line.skyline, &brackets, clearance(true));
        for (node, _) in &mut voltas {
            node.transform = Affine::translate((0.0, -lift)) * node.transform;
            notation_renderer::add_scene_obstacles(&mut line.skyline, node, Affine::IDENTITY, true, true);
        }
        for (node, what) in voltas {
            line.draw(root, node, what);
        }
        for (node, what) in over {
            if let Some(node) = notation_renderer::autoplace_node(&mut line.skyline, node, true, clearance(true)) {
                line.draw(root, node, what);
            }
        }
        let first = line.bars.first().map_or(0, |bar| bar.measure_idx);
        let (measures, from) = carried.run_on(section.measures(), first);
        let marked = (&*measures, from);
        let hairpins = line_hairpins(marked, &line.bars, span, id_counter);
        let hairpins = hairpins.into_iter().map(|(node, above)| (node, above, false));
        // The tempo's marks go on last, each where the badge leaves room.
        let (tempos, pending): (Vec<_>, Vec<_>) = std::mem::take(&mut line.pending)
            .into_iter()
            .partition(|(node, ..)| node.get_element_type() == Some("tempo_change"));
        let gap = clearance(true);
        for (node, above, shrinks) in hairpins.chain(pending) {
            let placed = if shrinks {
                notation_renderer::autoplace_text_node(&mut line.skyline, node, above, clearance(above), spatium * 4.0)
            } else {
                notation_renderer::autoplace_node(&mut line.skyline, node, above, clearance(above))
            };
            if let Some(node) = placed {
                line.draw(root, node, "notation");
            }
        }
        for (node, ..) in tempos {
            let node = over_line(&mut line.skyline, &mut line.heading, gap, spatium, |dx| {
                let mut node = node.clone();
                notation_renderer::shift_node_xy(&mut node, dx, 0.0);
                node
            });
            if let Some(node) = node {
                line.draw(root, node, "notation");
            }
        }
        for words in line_paces(marked, &line.bars, span) {
            let id = *id_counter;
            *id_counter += 1;
            let node = over_line(&mut line.skyline, &mut line.heading, gap, spatium, |dx| words.node(dx, span, id));
            if let Some(node) = node {
                line.draw(root, node, "notation");
            }
        }
        // The lyric lane goes under everything else below the staff.
        if lyrics {
            let system = lyric_lane::LyricSystem {
                section,
                bars: &line.bars,
                span,
                style: self.style(),
            };
            for node in lyric_lane::place_system_lyrics(&mut line.skyline, &system, text_metrics, id_counter) {
                line.draw(root, node, "lyrics");
            }
        }
    }
}
