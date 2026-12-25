//! The continuous-scroll system loop: one tall page, systems stacked down
//! it, with the same bars, symbols and annotations the paginated loop draws.

use super::bar_body::{BarFrame, BarRun, Line};
use super::courtesy::Courtesy;
use super::paginated::last_drawn_bar;
use super::section_plan::{MeterRun, SectionBreaking, system_prefix};
use super::spanners::{Carried, LineSpan};
use super::system_widths::SystemBars;
use super::timeline::{BarOnTimeline, bar_beat_positions, chart_first_chord_is_pushed, count_in_measure_count};
use super::vertical_spacing::{
    SystemOnPage, SystemRow, draws_above_staff, draws_below_staff, holds_a_fermata, only_notes, only_slashes, opens_pushed,
};
use super::{
    BeatPosition, ChartLayoutEngine, ChartLayoutResult, MeasureLayoutParams, chord_layout, chord_renderer, constants,
    detect_push_spillbacks, detect_section_start_spillback, engine_helpers, lyric_lane, measure_pass, melody_note_extent,
    notation_renderer, prefix_renderer, slash_glyph_for_ticks, symbol_spacing,
};
use crate::Chart;
use crate::engraver::layout::context::LayoutContextOwned;
use crate::engraver::layout::segment::SegmentType;
use crate::engraver::layout::text_metrics::TextFontMetrics;
use crate::engraver::layout::tlayout::BarlineType;
use crate::engraver::scene::id::{ElementType, SemanticId};
use crate::engraver::scene::node::SceneNode;
use crate::sections::SectionType;
use kurbo::Affine;
use tracing::debug;

/// A line laid down a column: from where to where, its air left out.
struct Laid {
    top: f64,
    bottom: f64,
}

/// Where each of `lines` starts for every page `page` tall but the last to be
/// full: what the page's last line leaves at its foot is shared between its
/// lines, the first staying where it is.
fn filled(lines: &[Laid], page: f64) -> Vec<f64> {
    let on = |line: &Laid| (line.top / page).floor();
    let mut tops = Vec::with_capacity(lines.len());
    for lines in lines.chunk_by(|a, b| on(a) == on(b)) {
        let last = tops.len() + lines.len() == tops.capacity();
        let left = lines.last().map_or(0.0, |line| (on(line) + 1.0) * page - line.bottom);
        let share = if last {
            0.0
        } else {
            left.max(0.0) / (lines.len() - 1).max(1) as f64
        };
        tops.extend(lines.iter().enumerate().map(|(n, line)| line.top + share * n as f64));
    }
    tops
}

impl ChartLayoutEngine {
    /// Where a line `height` tall that would start at `y` starts in a column
    /// of pages `page` tall: there, else at the top of the next page when it
    /// would cross this one's end. The room under a line's staff is mostly
    /// air, so a line may run `air` spaces into the end. A line taller than a
    /// page starts one.
    fn column_line_top(&self, y: f64, height: f64, page: f64, air: f64) -> f64 {
        let sp = self.config.spatium;
        // Over a page's first line: its chords and what stands over them.
        let top = sp * 4.5;
        let first = (y / page).floor() * page;
        let y = if first > 0.0 { y.max(first + top) } else { y };
        let crosses = y + height - sp * air > first + page;
        if crosses && y > first + top + 0.01 { first + page + top } else { y }
    }

    /// Layout chart in continuous scroll mode: a column in pages is laid
    /// twice, first to learn which lines each page holds.
    pub(super) fn layout_continuous(&self, chart: &Chart, width: f64) -> ChartLayoutResult {
        let (layout, lines) = self.lay_column(chart, width, None);
        let Some(page) = self.config.column_page_height else {
            return layout;
        };
        let tops = filled(&lines, page);
        if tops.iter().zip(&lines).all(|(top, line)| (top - line.top).abs() < 0.01) {
            return layout;
        }
        self.lay_column(chart, width, Some(&tops)).0
    }

    /// The column, its lines starting at `tops` where they're given, and
    /// where each line came.
    fn lay_column(&self, chart: &Chart, width: f64, tops: Option<&[f64]>) -> (ChartLayoutResult, Vec<Laid>) {
        let ctx_owned = LayoutContextOwned::new_minimal(self.styled_for_config());
        let ctx = ctx_owned.as_context();
        let (text_metrics, harmony_style) = self.measured_fonts();

        let content_width = width - self.config.margins.left - self.config.margins.right;
        let content_x = self.config.margins.left;
        let staff_height = self.config.spatium * 4.0;

        let mut root = SceneNode::group(SemanticId::new(ElementType::Page, 0));
        let mut total_height = self.config.margins.top;
        let mut laid = Vec::new();
        let mut id_counter = 100u64;
        let mut global_system_index = 0usize;
        let mut global_measure_index = 0usize;

        // Time signature — computed early because the count-in snippet needs the
        // meter for its beat geometry. (Reused below for the measure passes.)
        let time_signature = chart
            .initial_time_signature
            .or(chart.time_signature)
            .map(|ts| (ts.numerator as u8, ts.denominator as u8))
            .unwrap_or((4u8, 4u8));

        // Count-in measure count: an explicit config override, else the chart's
        // own `CountIn` section length. In continuous mode the count-in is a
        // compact snippet drawn in the header ("up by the tempo markers"), a
        // VISUAL pre-roll only — it is NOT part of the scrolling measure
        // timeline (real measures still start at t=0 / tick 0), so the live
        // cursor maps transport progress straight onto the real measures.
        let count_in_measures = count_in_measure_count(chart, self.config.count_in_measures);

        // Title header (title / artist / tempo / key) above the music — the same
        // block the paginated path draws, but only when the chart actually names
        // itself. A bare chord snippet (`Cmaj7 | …`) stays header-free and tight;
        // a titled chart (`Vienna - Billy Joel`) shows its header in the inline
        // render too, now including the count-in snippet.
        // A phone's column is a chart's page, not a snippet: one nobody has named
        // yet has its tempo there, as its printed page does.
        let untitled = self.config.section_labels_over_staff && chart.opening_tempo().is_some();
        if chart.metadata.title.is_some() || untitled {
            let has_pushed_first_chord = chart_first_chord_is_pushed(chart);
            // Countdown labels into the downbeat (`-1, 0` for a 2-bar count-in).
            let count_in_labels = engine_helpers::count_in_countdown_labels(count_in_measures);
            let (header_height, _) = self.add_title_header(
                &mut root,
                0.0,
                total_height,
                width,
                &engine_helpers::header_metadata(chart),
                chart.opening_tempo().as_ref(),
                chart.settings.swings(),
                count_in_measures,
                time_signature,
                has_pushed_first_chord,
                count_in_labels,
            );
            total_height += header_height;
        }
        let left = kurbo::Point::new(self.config.margins.left, total_height);
        total_height += self.add_fretboards(&mut root, chart, left, width - self.config.margins.right);

        // Track previous chord to hide duplicates (reset at each system start)
        let mut previous_chord_symbol: Option<String>;

        // Beat position collection for cursor / highlight rendering / DAW transport sync.
        let mut beat_positions: Vec<BeatPosition> = Vec::new();

        // Tempo / tick bookkeeping (same conventions as paginated path):
        // 480 ticks per quarter note. Continuous mode has no count-in synthesis,
        // so the song timeline starts at t=0, tick=0.
        let tempo_bpm = chart.opening_tempo().map(|t| t.bpm).unwrap_or(120.0);
        let seconds_per_tick = (60.0 / tempo_bpm) / 480.0;
        let mut cumulative_time = 0.0f64;
        let mut cumulative_ticks = 0i64;

        // Pre-compute section letters for consecutive repeats
        let section_letters = self.compute_section_letters(&chart.sections);

        // === PASS 1: MEASURE ===
        // Pre-measure all chord symbols to get accurate widths for layout
        let (chart_measurements, _) = self.premeasure_chart(chart, &harmony_style);

        // Prevailing meter, carried across sections/systems in playback order.
        let mut meter_run = MeterRun::new(time_signature);

        // Track offset into `chart_measurements`. Compact and End sections are
        // filtered out of the measure pass, so this offset only advances for
        // sections that were actually pre-measured.
        let mut global_section_measure_offset: usize = 0;

        // The chart's last bar closes with a final barline, scrolled or paged.
        let final_bar = (!self.config.snippet_mode).then(|| last_drawn_bar(chart)).flatten();
        // Ties and slurs still open where a line ends.
        let mut carried = Carried::default();

        // Process each section
        for (section_idx, chart_section) in chart.sections.iter().enumerate() {
            // Skip count-in sections - we synthesize count-in from config.
            if chart_section.section.section_type.is_compact() {
                continue;
            }

            // Skip End sections entirely - they are only for progress bars, not charts
            if matches!(chart_section.section.section_type, SectionType::End) {
                continue;
            }

            // A folded section draws as one titled rule rather than its bars,
            // exactly as it does on a page. Scrolling a chart is not a reason
            // to read a chorus out twice.
            let plan = self.plan_section(
                chart,
                section_idx,
                &SectionBreaking {
                    chart_measurements: &chart_measurements,
                    measure_offset: global_section_measure_offset,
                    content_width,
                },
            );
            let (melody_data_map, key_changes_in_section, section_folded, systems) = (
                &plan.melody_data_map,
                &plan.key_changes_in_section,
                plan.section_folded,
                &plan.systems,
            );

            let label = self.margin_label_height(chart_section, section_letters.get(&section_idx).copied(), &ctx);
            let mut label_foot = 0.0f64;

            for (sys_idx, measure_indices) in systems.iter().enumerate() {
                // Reset chord tracking at line breaks (new systems)
                // so repeated chords are always visible at the start of each line
                previous_chord_symbol = None;

                let (melody_extra_above, melody_extra_below) =
                    self.system_melody_extent(chart, chart_section, melody_data_map, measure_indices);

                // Match the paginated path: reserve skyline-like north/south
                // bands so adjacent systems cannot overlap above/below staff
                // notation before a full page-level skyline pass exists.
                let SystemRow { label_height, row_height } =
                    self.system_row(chart_section, section_folded, section_letters.get(&section_idx).copied(), &ctx);
                let system_top_reserve = if section_folded {
                    self.config.spatium * 1.0
                } else {
                    self.config.spatium * 2.0
                };
                let system_lyrics = !section_folded && lyric_lane::system_has_lyrics(chart_section, measure_indices);
                let system_measures: Vec<_> = measure_indices
                    .iter()
                    .filter_map(|idx| chart_section.measures().get(*idx).cloned())
                    .collect();
                // Room for one row of words is in the reserve; each more takes its own.
                let more_rows = lyric_lane::lyric_rows(chart_section, measure_indices).saturating_sub(1);
                let system_bottom_reserve = if section_folded {
                    self.config.spatium * 1.0
                } else if self.config.section_labels_over_staff {
                    self.column_bottom_reserve(&system_measures, system_lyrics)
                } else {
                    // Room for the lyric line under any cues.
                    self.config.spatium * if system_lyrics { 8.0 } else { 4.5 }
                } + if section_folded {
                    0.0
                } else {
                    3.1 * self.config.spatium * more_rows as f64
                };
                let labelled = sys_idx == 0 && !chart_section.implicit && chart_section.section.section_type.should_show_header();
                // A folded row's rule carries its name already.
                let headed = labelled && self.config.section_labels_over_staff && !section_folded;
                // The heading is over the first bar: only what that bar writes
                // above its chords is in its way.
                let ink_above = system_measures.first().is_some_and(|bar| {
                    // The tempo's words go beside the heading, not under it,
                    // and notes alone are reckoned where they stand.
                    let still = crate::chart::Measure {
                        pace: Vec::new(),
                        melodies: bar.melodies.iter().filter(|line| !only_notes(line)).cloned().collect(),
                        ..bar.clone()
                    };
                    draws_above_staff(&[still]) || holds_a_fermata(bar)
                });
                // One chord-symbol baseline for the line, raised for any
                // articulations on it. A tight column's lines leave no slack
                // for that, so the line makes the room itself.
                let system_artic_lift = chord_renderer::system_articulation_lift(
                    system_measures.iter(),
                    plan.pushed_into(measure_indices.last().copied()),
                    self.config.spatium,
                );
                let fermata = if system_measures.iter().any(holds_a_fermata) {
                    self.config.spatium
                } else {
                    0.0
                };
                let raised = if self.config.section_labels_over_staff {
                    system_artic_lift + fermata
                } else {
                    0.0
                };
                let heading_lead = if headed {
                    self.section_heading_lead(global_system_index == 0, ink_above)
                } else {
                    0.0
                };
                let system_height = heading_lead
                    + raised
                    + system_top_reserve
                    + melody_extra_above
                    + row_height
                    + melody_extra_below
                    + system_bottom_reserve;
                let mut air = 0.0;
                if let Some(page) = self.config.column_page_height {
                    // All of a line's own bars, and the next one's first: its push is drawn in this line.
                    let next = measure_indices
                        .last()
                        .and_then(|&last| chart_section.measures().get(last + 1))
                        .or_else(|| chart.sections.get(section_idx + 1)?.measures().first());
                    let bare =
                        !section_folded && !system_lyrics && next.is_none_or(|bar| !opens_pushed(bar)) && only_slashes(&system_measures);
                    air = if bare { 0.5 } else { 1.0 };
                    total_height = match tops.and_then(|tops| tops.get(global_system_index)) {
                        Some(top) => *top,
                        None => self.column_line_top(total_height, system_height, page, air),
                    };
                }
                let staff_y = total_height + heading_lead + raised + system_top_reserve + melody_extra_above;
                if sys_idx == 0 && label > 0.0 {
                    label_foot = staff_y + label - self.config.spatium;
                }

                let prefix = system_prefix(
                    chart,
                    section_idx,
                    measure_indices,
                    key_changes_in_section,
                    global_system_index == 0,
                    self.config.spatium,
                );
                let (clef_width, prefix_width) = (prefix.clef_width, prefix.prefix_width);
                let courtesy = Courtesy::after(chart, section_idx, measure_indices, self.config.fold_sections, self.config.spatium);

                // Calculate measure width using spring-based distribution
                let widths = self.continuous_system_widths(&SystemBars {
                    section_idx,
                    sys_idx,
                    measure_indices,
                    measures: chart_section.measures(),
                    chart_measurements: &chart_measurements,
                    measure_offset: global_section_measure_offset,
                    text_metrics: &text_metrics,
                    measures_area_width: content_width - prefix_width - courtesy.width,
                    words_width: plan.words.under(measure_indices),
                    signs: &plan.signs,
                });
                let scaled_harmony_style;
                let harmony_style: &crate::engraver::layout::tlayout::HarmonyStyle = if widths.symbol_scale < 1.0 {
                    let size = harmony_style.root_size * widths.symbol_scale;
                    scaled_harmony_style = harmony_style.clone().with_root_size(size);
                    &scaled_harmony_style
                } else {
                    &harmony_style
                };
                let actual_system_width = widths.actual_system_width(prefix_width + courtesy.width, content_width);
                let base_measure_width = widths.base_measure_width;
                let distributed_widths = widths.distributed_widths;

                if section_folded {
                    root.add_child(self.draw_section_rule(
                        &chart_section.section,
                        content_x,
                        staff_y,
                        content_width,
                        label_height,
                        &ctx,
                        id_counter,
                    ));
                    id_counter += 1;
                } else {
                    // Draw staff lines (shortened for short systems)
                    root.add_child(SceneNode::anonymous_leaf(self.draw_staff_lines(
                        content_x,
                        staff_y,
                        actual_system_width,
                    )));
                }

                // Place chord symbols above the highest note content (MuseScore skyline approach)
                let _chord_y = staff_y + constants::CHORD_Y_OFFSET - melody_extra_above;

                // Add section label for first system of section (skip for count-in)
                let mut section_start_dynamic_stack = None;
                let mut heading = None;
                if headed {
                    let letter = section_letters.get(&section_idx).copied();
                    let section_heading = self.create_section_heading(
                        &chart_section.section,
                        (content_x, content_x + content_width),
                        staff_y - melody_extra_above - system_artic_lift,
                        ink_above,
                        letter,
                        id_counter,
                    );
                    heading = notation_renderer::ink_box(&section_heading);
                    root.add_child(section_heading);
                    id_counter += 1;
                } else if labelled && !self.config.section_labels_over_staff {
                    let letter = section_letters.get(&section_idx).copied();
                    let y_slots =
                        self.repeat_pass_dynamic_slots(&chart_section.section, 0.0, self.config.margins.left, staff_y, staff_height, &ctx);
                    section_start_dynamic_stack = Some(notation_renderer::DynamicStackAnchor {
                        x: self.config.margins.left * 0.5,
                        y_slots,
                        fallback_gap: self.config.spatium * 2.2,
                    });
                    let section_label = self.create_section_label(
                        &chart_section.section,
                        0.0,
                        self.config.margins.left,
                        staff_y,
                        staff_height,
                        letter,
                        &ctx,
                        id_counter,
                    );
                    id_counter += 1;
                    root.add_child(section_label);
                }

                // Render system prefix (clef, key signature, and time signature)
                let ts = chart
                    .initial_time_signature
                    .or(chart.time_signature)
                    .map(|ts| (ts.numerator as u8, ts.denominator as u8))
                    .unwrap_or((4u8, 4u8));

                let prefix_ctx = prefix.render_context(
                    content_x,
                    staff_y,
                    self.config.spatium,
                    self.section_clef_for(chart, chart_section),
                    None, // Continuous mode has no pages
                    ts,
                );

                // A folded row has no staff, so a clef and key signature on it
                // would be hanging in the air.
                if !section_folded {
                    let prefix_result = prefix_renderer::render_system_prefix(&prefix_ctx, id_counter, &ctx);

                    for node in prefix_result.nodes {
                        root.add_child(node);
                    }
                    id_counter = prefix_result.next_id;
                }

                // Start measures after prefix
                let mut measure_x = content_x + prefix_width;
                let time_signature = chart
                    .initial_time_signature
                    .or(chart.time_signature)
                    .map(|ts| (ts.numerator as u8, ts.denominator as u8))
                    .unwrap_or((4u8, 4u8));

                // Count-in is now rendered in the header (via add_title_header_with_count_in),
                // so we no longer render count-in measures inline on the first system.
                // Measures now start directly at measure 1.

                let mut line = Line::new(None, global_system_index, staff_y + staff_height);
                line.heading = heading;
                for (local_measure_idx, &measure_idx) in measure_indices.iter().enumerate() {
                    if let Some(measure) = chart_section.measures().get(measure_idx) {
                        let this_measure_width = distributed_widths.get(local_measure_idx).copied().unwrap_or(base_measure_width);
                        let measure_ts = measure.time_signature;
                        let segments = self.lay_bar(
                            BarFrame {
                                chart,
                                chart_section,
                                plan: &plan,
                                measure,
                                measure_idx,
                                local_measure_idx,
                                sys_idx,
                                global_system_index,
                                global_measure_index,
                                measure_x,
                                this_measure_width,
                                distributed_widths: &distributed_widths,
                                staff_y,
                                content_x,
                                content_width,
                                clef_width,
                                is_final: final_bar == Some((section_idx, measure_idx)),
                                system_artic_lift,
                                section_start_dynamic_stack: section_start_dynamic_stack.clone(),
                                chart_measurements: &chart_measurements,
                                global_section_measure_offset,
                                harmony_style,
                                text_metrics: &text_metrics,
                                ctx: &ctx,
                            },
                            BarRun {
                                meter_run: &mut meter_run,
                                previous_chord_symbol: &mut previous_chord_symbol,
                                id_counter: &mut id_counter,
                            },
                            &mut line,
                            &mut root,
                        );
                        // Collect beat positions from actual segment data (mirrors paginated path).
                        // Required for DAW transport sync and cursor highlighting in scroll mode.
                        beat_positions.extend(bar_beat_positions(
                            &segments,
                            &BarOnTimeline {
                                page: 1, // continuous mode has no real pages
                                system: global_system_index,
                                measure: global_measure_index,
                                measure_x,
                                measure_width: this_measure_width,
                                staff_y,
                                staff_height,
                                spatium: self.config.spatium,
                                time_start: cumulative_time,
                                tick_start: cumulative_ticks,
                                seconds_per_tick,
                                time_signature: measure_ts,
                            },
                        ));

                        // Advance song-time cursor by the measure's full duration,
                        // at its own meter (as the paginated path does).
                        let measure_duration_ticks = measure_ts.0 as i32 * (1920 / measure_ts.1 as i32);
                        cumulative_time += measure_duration_ticks as f64 * seconds_per_tick;
                        cumulative_ticks += measure_duration_ticks as i64;
                        measure_x += this_measure_width;
                        global_measure_index += 1;
                    }
                }

                if courtesy.width > 0.0 {
                    let clef = self.section_clef_for(chart, chart_section);
                    for sign in courtesy.draw(measure_x, staff_y, self.config.spatium, clef, None, &mut id_counter, &ctx) {
                        root.add_child(sign);
                    }
                }
                let span = LineSpan {
                    start_x: content_x + prefix_width,
                    staff_y,
                    spatium: self.config.spatium,
                };
                self.finish_line(
                    &mut line,
                    chart_section,
                    span,
                    system_lyrics,
                    &mut carried,
                    &text_metrics,
                    &mut id_counter,
                    &mut root,
                );

                let spacing = self.gap_after_system(&SystemOnPage {
                    chart,
                    section_idx,
                    systems,
                    sys_idx,
                    section_folded,
                    system_measures: &system_measures,
                    system_lyrics,
                });
                let system_height = if self.config.section_labels_over_staff && !section_folded {
                    self.column_line_height(system_height, total_height, line.skyline.bottom())
                } else {
                    system_height
                };
                laid.push(Laid {
                    top: total_height,
                    bottom: total_height + system_height - self.config.spatium * air,
                });
                total_height += system_height + spacing;
                global_system_index += 1;
            }
            total_height = total_height.max(label_foot);

            // A folded section drew no measures, so the bar numbers have to be
            // advanced by hand — the bars are played whether or not they are
            // drawn.
            if section_folded {
                global_measure_index += chart_section.measures().len();
            }

            // Update global measure offset for next section (for chart_measurements lookup)
            global_section_measure_offset += chart_section.measures().len();
        }

        total_height += self.config.margins.bottom;

        let layout = ChartLayoutResult {
            scene: root,
            pages: Vec::new(),
            total_height,
            total_width: width,
            beat_positions,
        };
        (layout, laid)
    }
}
