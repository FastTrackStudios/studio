//! The paginated system loop: sections into systems, systems onto pages,
//! and every bar, symbol and annotation on each line.

use super::bar_body::{BarFrame, BarRun, Line};
use super::courtesy::Courtesy;
use super::section_plan::{MeterRun, SectionBreaking, system_prefix};
use super::spanners::{Carried, LineSpan};
use super::system_widths::SystemBars;
use super::timeline::{
    BarOnTimeline, CountInTiming, bar_beat_positions, chart_first_chord_is_pushed, close_beat_gaps, count_in_beat_positions,
    count_in_measure_count,
};
use super::vertical_spacing::{
    SystemInk, SystemOnPage, SystemRow, draws_above_staff, draws_below_staff, rows_above_staff, rows_below_staff, words_over_line,
};
use super::{
    BeatPosition, ChartLayoutEngine, ChartLayoutResult, MeasureLayoutParams, chord_layout, chord_renderer, constants,
    detect_push_spillbacks, detect_section_start_spillback, engine_helpers, lyric_lane, measure_pass, melody_note_extent,
    notation_renderer, prefix_renderer, slash_glyph_for_ticks, symbol_spacing,
};
use super::{spacing, width_dist};
use crate::Chart;
use crate::chart::{LayoutBreak, Measure, RestRun};
use crate::engraver::layout::context::LayoutContextOwned;
use crate::engraver::layout::orchestrator::{PageLayout, SystemLayout};
use crate::engraver::layout::segment::SegmentType;
use crate::engraver::layout::text_metrics::TextFontMetrics;
use crate::engraver::layout::tlayout::BarlineType;
use crate::engraver::layout::tlayout::HarmonyStyle;
use crate::engraver::scene::id::{ElementType, SemanticId};
use crate::engraver::scene::node::SceneNode;
use crate::sections::SectionType;
use kurbo::Affine;
use tracing::debug;

impl ChartLayoutEngine {
    /// Layout chart in paginated mode with page breaks.
    pub(super) fn layout_paginated(&self, chart: &Chart, page_width: f64, page_height: f64) -> ChartLayoutResult {
        let laid = self.lay_pages(chart, page_width, page_height, None);
        // A last page of one line gets the line before it for company.
        let turn_at = match laid.pages.as_slice() {
            [.., before, last] if last.systems.len() == 1 && before.systems.len() > 2 => before.systems.last().map(|line| line.index),
            _ => None,
        };
        let Some(turn_at) = turn_at else { return laid };
        let turned = self.lay_pages(chart, page_width, page_height, Some(turn_at));
        if turned.pages.len() == laid.pages.len() { turned } else { laid }
    }

    /// The pages, one of them begun at the line `turn_at`.
    fn lay_pages(&self, chart: &Chart, page_width: f64, page_height: f64, turn_at: Option<usize>) -> ChartLayoutResult {
        let ctx_owned = LayoutContextOwned::new_minimal(self.styled_for_config());
        let ctx = ctx_owned.as_context();
        let (text_metrics, harmony_style) = self.measured_fonts();

        let content_width = page_width - self.config.margins.left - self.config.margins.right;
        let content_height = page_height - self.config.margins.top - self.config.margins.bottom;
        let staff_height = self.config.spatium * 4.0;

        let mut root = SceneNode::group(SemanticId::new(ElementType::Page, 0));
        let mut pages: Vec<PageLayout> = Vec::new();
        let mut current_page_systems: Vec<SystemLayout> = Vec::new();
        let mut page_number = 1u32;
        let mut page_y = self.config.margins.top;
        let mut global_system_index = 0usize;
        // Systems whose text, figures or endings need the full gap held open.
        let mut systems_with_ink_below: std::collections::HashSet<usize> = std::collections::HashSet::new();
        let mut systems_with_ink_above: std::collections::HashSet<usize> = std::collections::HashSet::new();
        // Folded rows are measured, not discovered — see below.
        let mut folded_systems: std::collections::HashSet<usize> = std::collections::HashSet::new();
        let mut id_counter = 100u64;

        // Track previous chord to hide duplicates (reset at each system start)
        let mut previous_chord_symbol: Option<String>;

        // Beat position collection for cursor/highlight rendering
        let mut beat_positions: Vec<BeatPosition> = Vec::new();
        let mut global_measure_index: usize = 0;

        // Calculate seconds per tick from tempo (480 ticks per quarter note)
        let tempo_bpm = chart.opening_tempo().map(|t| t.bpm).unwrap_or(120.0);
        let seconds_per_quarter = 60.0 / tempo_bpm;
        let seconds_per_tick = seconds_per_quarter / 480.0;

        // Get time signature for count-in duration calculation
        let time_signature = chart
            .initial_time_signature
            .or(chart.time_signature)
            .map(|ts| (ts.numerator as u8, ts.denominator as u8))
            .unwrap_or((4u8, 4u8));

        // Prevailing meter, carried across sections/systems in playback order.
        let mut meter_run = MeterRun::new(time_signature);

        // Detect count-in from parsed chart sections if not configured explicitly.
        let count_in_measures = count_in_measure_count(chart, self.config.count_in_measures);

        // Calculate count-in duration in ticks and seconds
        // Count-in should have NEGATIVE time values so that:
        // - Count-in measures have negative time (before SONGSTART)
        // - Real measures start at time 0 (at SONGSTART)
        let ticks_per_measure = time_signature.0 as i64 * (1920i64 / time_signature.1 as i64);
        let count_in_ticks = count_in_measures as i64 * ticks_per_measure;
        let count_in_seconds = count_in_ticks as f64 * seconds_per_tick;

        // Track cumulative time and ticks through the song
        // Start at negative offset for count-in so real measures begin at 0
        let mut cumulative_time: f64 = -count_in_seconds;
        let mut cumulative_ticks: i64 = -count_in_ticks;

        // Calculate page offset for multi-page rendering
        // When use_page_offsets is false, render at origin for single-page export
        let page_offset_x = if self.config.use_page_offsets { 20.0 } else { 0.0 };
        let page_offset_y = if self.config.use_page_offsets { 20.0 } else { 0.0 };
        let page_gap = if self.config.use_page_offsets { 40.0 } else { 0.0 };

        // Track the X offset for the current page (updated when a new page starts)
        let mut current_page_x = page_offset_x;

        // Pre-compute section letters for consecutive repeats
        let section_letters = self.compute_section_letters(&chart.sections);

        // === PASS 1: MEASURE ===
        // Pre-measure all chord symbols to get accurate widths for layout
        // This replaces the estimate_measure_content_weight/compute_minimum_measure_width calls
        let (chart_measurements, measurement_cache) = self.premeasure_chart(chart, &harmony_style);

        debug!(
            "[measure-pass] Pre-measured {} measures, cached {} chord widths",
            chart_measurements.len(),
            measurement_cache.len()
        );

        // Track if we've added the title header (only on first page)
        let mut title_header_added = false;

        // Track global measure offset for looking up pre-measured values
        let mut global_section_measure_offset: usize = 0;

        // The chart's last bar closes with a final barline. A snippet is a
        // fragment, so it does not.
        let final_bar = (!self.config.snippet_mode).then(|| last_drawn_bar(chart)).flatten();

        // By the line after a section: that section's first line, and its label's foot.
        let mut label_feet = std::collections::HashMap::new();

        // Ties and slurs still open where a line ends.
        let mut carried = Carried::default();

        // Process each section
        for (section_idx, chart_section) in chart.sections.iter().enumerate() {
            // Skip count-in sections - we synthesize count-in from config.count_in_measures.
            // Advance cumulative counters by the skipped section's duration so the
            // next section starts at the correct tick (tick 0 = SONGSTART).
            if chart_section.section.section_type.is_compact() {
                let skipped_measures = chart_section.measures().len() as i64;
                cumulative_ticks += skipped_measures * ticks_per_measure;
                cumulative_time += skipped_measures as f64 * ticks_per_measure as f64 * seconds_per_tick;
                continue;
            }

            // Skip End sections entirely - they are only for progress bars, not charts
            if matches!(chart_section.section.section_type, SectionType::End) {
                continue;
            }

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
            let mut label_foot = None;

            for (sys_idx, measure_indices) in systems.iter().enumerate() {
                // Reset chord tracking at line breaks (new systems)
                // so repeated chords are always visible at the start of each line
                previous_chord_symbol = None;

                let (melody_extra_above, melody_extra_below) =
                    self.system_melody_extent(chart, chart_section, melody_data_map, measure_indices);
                // MuseScore spaces systems from accumulated skyline extents
                // rather than from staff lines alone. Until this chart path has
                // a full page-level skyline pass, reserve explicit north/south
                // notation bands: chord symbols live above the staff, while
                // dynamics/text/figured bass live below.
                // A folded row is a rule and a word. It has no staff to draw,
                // no chord symbols above it and no dynamics below it, so the
                // bands that clear those have nothing to clear: charging it a
                // full system is what pushed Mr. Brightside's folded chart onto
                // a second page.
                let system_top_reserve = if section_folded {
                    self.config.spatium * 1.0
                } else {
                    // The gap over a line holds two rows of marks; each more takes its own.
                    let more_rows = rows_above_staff(chart, section_idx, measure_indices).saturating_sub(2);
                    self.config.spatium * (2.0 + 3.0 * more_rows as f64)
                };
                let system_measures: Vec<Measure> = measure_indices
                    .iter()
                    .filter_map(|idx| chart_section.measures().get(*idx).cloned())
                    .collect();
                let system_lyrics = lyric_lane::system_has_lyrics(chart_section, measure_indices);
                let system_bottom_reserve = if section_folded {
                    self.config.spatium * 1.0
                } else if self.config.tight_system_spacing && !draws_below_staff(&system_measures) && !system_lyrics {
                    // Nothing hangs below the staff but the odd repeat arm.
                    self.config.spatium * 1.5
                } else {
                    // Room for one row of words; each more takes its own.
                    let more_rows = lyric_lane::lyric_rows(chart_section, measure_indices).saturating_sub(1);
                    self.config.spatium * (4.5 + 3.1 * more_rows as f64)
                };
                let SystemRow { label_height, row_height } =
                    self.system_row(chart_section, section_folded, section_letters.get(&section_idx).copied(), &ctx);
                let system_height = system_top_reserve + melody_extra_above + row_height + melody_extra_below + system_bottom_reserve;

                // Check for page overflow (don't include spacing - last system doesn't need it),
                // or a bar told to start a page (`\pageBreak`).
                let starts_page = turn_at == Some(global_system_index)
                    || system_measures.first().is_some_and(|bar| bar.starts == Some(LayoutBreak::Page));
                // The page's foot is under every row a bar's cues stack in.
                let cue_rows = rows_below_staff(&system_measures, content_width, self.config.spatium);
                let label_reach = if sys_idx == 0 {
                    system_top_reserve + melody_extra_above + label
                } else {
                    0.0
                };
                let to_the_foot = (system_height + self.config.spatium * 3.0 * cue_rows.saturating_sub(1) as f64).max(label_reach);
                if starts_page || page_y + to_the_foot > self.config.margins.top + content_height {
                    // Finalize current page (background was already added when page started)
                    if !current_page_systems.is_empty() {
                        pages.push(PageLayout {
                            number: page_number,
                            x_offset: current_page_x,
                            y_offset: page_offset_y,
                            width: page_width,
                            height: page_height,
                            systems: std::mem::take(&mut current_page_systems),
                            margins: self.config.margins,
                        });
                        page_number += 1;
                        page_y = self.config.margins.top;
                        label_foot = None;
                    }
                }

                // Calculate page position
                let page_x = page_offset_x + (page_number as f64 - 1.0) * (page_width + page_gap);
                let content_x = page_x + self.config.margins.left;

                // Add page background if this is first system on page
                if current_page_systems.is_empty() {
                    // Track the page X offset for this page
                    current_page_x = page_x;
                    // What stands over the line stays out of the running title.
                    if page_number > 1 && !section_folded && words_over_line(chart, section_idx, measure_indices) {
                        page_y += self.config.spatium * 3.0;
                    }
                    self.add_page_background(&mut root, page_x, page_offset_y, page_width, page_height);

                    // Add title header on first page only
                    // Include count-in snippet in header instead of on first system
                    if !title_header_added {
                        let has_pushed_first_chord = chart_first_chord_is_pushed(chart);
                        // Per-measure labels above the count-in snippet: a
                        // countdown into the downbeat, so 2 count-in measures are
                        // `-1, 0` and the first real measure is `1`.
                        let count_in_labels = engine_helpers::count_in_countdown_labels(count_in_measures);
                        let (header_height, count_in_geos) = self.add_title_header(
                            &mut root,
                            page_x,
                            page_offset_y,
                            page_width,
                            &engine_helpers::header_metadata(chart),
                            chart.opening_tempo().as_ref(),
                            chart.settings.swings(),
                            count_in_measures,
                            time_signature,
                            has_pushed_first_chord,
                            count_in_labels,
                        );
                        page_y += header_height;
                        let left = kurbo::Point::new(content_x, page_offset_y + page_y);
                        page_y += self.add_fretboards(&mut root, chart, left, page_width - self.config.margins.right + page_x);
                        title_header_added = true;

                        beat_positions.extend(count_in_beat_positions(
                            &count_in_geos,
                            page_number,
                            &CountInTiming {
                                count_in_ticks,
                                ticks_per_measure,
                                seconds_per_tick,
                                time_signature,
                            },
                        ));
                    }
                }

                // Calculate staff_y (after potential header adjustment)
                // Shift down by melody_extra_above and the above-staff reserve
                // so chord symbols on this system cannot intrude into the
                // previous system's south skyline.
                let staff_y = page_offset_y + page_y + system_top_reserve + melody_extra_above;
                let system_page_top = page_offset_y + page_y;
                if sys_idx == 0 && label > 0.0 {
                    // It may reach into the space over the next line, not to that line's own label.
                    let foot = page_y + system_top_reserve + melody_extra_above + label - self.config.spatium;
                    label_foot = Some((global_system_index, foot));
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
                let widths = self.paginated_system_widths(&SystemBars {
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
                let harmony_style: &HarmonyStyle = if widths.symbol_scale < 1.0 {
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
                    // The rule stands in for the staff: a line the width of
                    // the page, saying the section is here and is what it was
                    // last time.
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

                // System-wide chord-symbol Y baseline (used as a fallback for the
                // section label and for measures without melodies). Per-measure
                // chord_y is computed inside the measure loop below using each
                // measure's local melody extent, so a single high note in one
                // measure no longer pushes chord symbols up across the whole
                // system.
                let _chord_y = staff_y + constants::CHORD_Y_OFFSET - melody_extra_above;

                // Add section label for first system of section (skip for count-in)
                let mut section_start_dynamic_stack = None;
                if sys_idx == 0 && !chart_section.implicit && chart_section.section.section_type.should_show_header() {
                    let letter = section_letters.get(&section_idx).copied();
                    let y_slots = self.repeat_pass_dynamic_slots(
                        &chart_section.section,
                        page_x,
                        self.config.margins.left,
                        staff_y,
                        staff_height,
                        &ctx,
                    );
                    section_start_dynamic_stack = Some(notation_renderer::DynamicStackAnchor {
                        x: page_x + self.config.margins.left * 0.5,
                        y_slots,
                        fallback_gap: self.config.spatium * 2.2,
                    });
                    let mut section_label = self.create_section_label(
                        &chart_section.section,
                        page_x,
                        self.config.margins.left,
                        staff_y,
                        staff_height,
                        letter,
                        &ctx,
                        id_counter,
                    );
                    id_counter += 1;
                    section_label.set_system(global_system_index as u32);
                    section_label.metadata.insert("page".to_string(), page_number.to_string());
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
                    Some(page_number),
                    ts,
                );

                // A folded row has no staff, so a clef and key signature on it
                // would be hanging off the front of a rule.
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

                let mut line = Line::new(Some(page_number), global_system_index, staff_y + staff_height);
                // One chord-symbol baseline for the line, raised for any
                // articulations on it.
                let system_artic_lift = chord_renderer::system_articulation_lift(
                    measure_indices.iter().filter_map(|&i| chart_section.measures().get(i)),
                    plan.pushed_into(measure_indices.last().copied()),
                    self.config.spatium,
                );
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
                                harmony_style: harmony_style,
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
                        // Collect beat positions from actual segment data
                        beat_positions.extend(bar_beat_positions(
                            &segments,
                            &BarOnTimeline {
                                page: page_number,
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

                        // Advance by THIS measure's length — a bar of 2/4 in a
                        // 4/4 song is two beats, not four. The chart's opening
                        // meter here put every beat after the first meter
                        // change late by the difference, so the cursor sat on
                        // the previous bar until the old grid caught up.
                        let measure_duration_ticks = measure_ts.0 as i32 * (1920 / measure_ts.1 as i32);
                        cumulative_time += measure_duration_ticks as f64 * seconds_per_tick;
                        cumulative_ticks += measure_duration_ticks as i64;
                        global_measure_index += 1;
                        measure_x += this_measure_width;
                    }
                }
                if courtesy.width > 0.0 {
                    let clef = self.section_clef_for(chart, chart_section);
                    for sign in courtesy.draw(
                        measure_x,
                        staff_y,
                        self.config.spatium,
                        clef,
                        Some(page_number),
                        &mut id_counter,
                        &ctx,
                    ) {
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
                    system_lyrics && !section_folded,
                    &mut carried,
                    &text_metrics,
                    &mut id_counter,
                    &mut root,
                );

                // Track system layout
                let actual_system_height = self.drawn_system_height(&SystemInk {
                    chart_section,
                    measure_indices,
                    section_folded,
                    page_number,
                    global_system_index,
                    base_height: system_top_reserve + row_height,
                    page_top: system_page_top,
                    ink_bottom: line.ink_bottom,
                    contributors: &line.contributors,
                });

                if section_folded {
                    folded_systems.insert(global_system_index);
                } else {
                    if draws_below_staff(&system_measures) || system_lyrics {
                        systems_with_ink_below.insert(global_system_index);
                    }
                    if draws_above_staff(&system_measures) {
                        systems_with_ink_above.insert(global_system_index);
                    }
                }
                current_page_systems.push(SystemLayout {
                    index: global_system_index,
                    y: page_y,
                    width: content_width,
                    height: actual_system_height,
                    measure_indices: measure_indices.clone(),
                });

                let spacing = self.gap_after_system(&SystemOnPage {
                    chart,
                    section_idx,
                    systems,
                    sys_idx,
                    section_folded,
                    system_measures: &system_measures,
                    system_lyrics,
                });
                page_y += actual_system_height + spacing;
                global_system_index += 1;
            }
            if let Some((first, foot)) = label_foot {
                page_y = page_y.max(foot);
                label_feet.insert(global_system_index, (first, foot));
            }

            // A folded section drew no measures, so nothing inside the loop
            // advanced the counters those measures are still worth. The bars
            // are played whether or not they are drawn: skipping them here
            // would restart the bar numbers after the fold and slide every
            // later beat position earlier than the music.
            if section_folded {
                let bars = chart_section.measures().len();
                for measure in chart_section.measures() {
                    let ticks = i64::from(measure.time_signature.0) * (1920 / i64::from(measure.time_signature.1));
                    cumulative_ticks += ticks;
                    cumulative_time += ticks as f64 * seconds_per_tick;
                }
                global_measure_index += bars;
            }

            // Update global measure offset for next section (for chart_measurements lookup)
            global_section_measure_offset += chart_section.measures().len();
        }

        // Finalize last page
        if !current_page_systems.is_empty() {
            pages.push(PageLayout {
                number: page_number,
                x_offset: current_page_x,
                y_offset: page_offset_y,
                width: page_width,
                height: page_height,
                systems: current_page_systems,
                margins: self.config.margins,
            });
        }

        let total_width = page_offset_x * 2.0 + page_number as f64 * (page_width + page_gap);
        let total_height = page_height + page_offset_y * 2.0;

        close_beat_gaps(&mut beat_positions);

        let mut result = ChartLayoutResult {
            scene: root,
            pages,
            total_height,
            total_width,
            beat_positions,
        };
        self.compact_paginated_vertical_dead_space(
            &mut result,
            &systems_with_ink_below,
            &systems_with_ink_above,
            &folded_systems,
            &label_feet,
        );
        // The page's foot stays where the paper ends, however its lines moved.
        for page in &result.pages {
            self.add_page_footer(
                &mut result.scene,
                page.x_offset,
                page.y_offset,
                page.width,
                page.height,
                chart,
                page.number,
            );
        }
        result
    }
}

/// The (section, bar) of the chart's last drawn bar: the last bar of the
/// last section that draws a staff.
pub(super) fn last_drawn_bar(chart: &Chart) -> Option<(usize, usize)> {
    chart.sections.iter().enumerate().rev().find_map(|(idx, section)| {
        let drawn = !section.section.section_type.is_compact() && !matches!(section.section.section_type, SectionType::End);
        let bars = section.measures().len();
        (drawn && bars > 0).then(|| (idx, bars - 1))
    })
}
