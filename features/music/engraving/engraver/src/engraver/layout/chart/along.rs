//! A chart laid along a timeline (#1139): the arrangement's Master Rhythm
//! row, the chart's played bars one after another on one staff, each where
//! the song's tempo map puts it and as wide. Every bar is drawn by the same
//! code the continuous and page layouts draw it with ([`ChartLayoutEngine::lay_bar`]),
//! so the row reads exactly as the chart does on paper: its slashes and
//! hits, its chords' symbols in the chart's fonts, its cues, dynamics and
//! sections' labels.

use std::collections::HashMap;

use super::bar_body::{BarFrame, BarRun, Line};
use super::section_plan::{MeterRun, SectionBreaking, SectionPlan, system_prefix};
use super::spanners::{Carried, LineSpan};
use super::{ChartLayoutEngine, chord_renderer, prefix_renderer};
use crate::Chart;
use crate::engraver::layout::context::LayoutContextOwned;
use crate::engraver::layout::text_metrics::TextFontMetrics;
use crate::engraver::layout::tlayout::BarlineType;
use crate::engraver::scene::id::{ElementType, SemanticId};
use crate::engraver::scene::node::SceneNode;
use crate::sections::SectionType;

/// One played bar on the timeline: where it starts and how wide it is
/// (the layout's units), and which written bar it plays (its section's
/// index in the chart and its own in the section); none for a bar the
/// chart doesn't write (a count-in).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BarAlong {
    pub x: f64,
    pub width: f64,
    pub bar: Option<(usize, usize)>,
}

/// A chart laid along a timeline.
pub struct ChartAlong {
    pub scene: SceneNode,
    /// How wide the clef, key and time at its start are: drawn into the
    /// first bar's own width, so every barline stays where it's given.
    pub prefix_width: f64,
}

impl ChartLayoutEngine {
    /// [`Self::layout_chart_along`] under `config` (a preset's, as
    /// [`Self::layout_chart_with_config`] lays a page out under it): the row
    /// in the sizes and fonts the chart's own pages have.
    #[must_use]
    pub fn layout_chart_along_with_config(
        &self,
        chart: &Chart,
        bars: &[BarAlong],
        staff_y: f64,
        config: &super::ChartLayoutConfig,
    ) -> ChartAlong {
        let engine = ChartLayoutEngine {
            config: config.clone(),
            style: std::sync::Arc::clone(&self.style),
            text_font_data: self.text_font_data.clone(),
            symbol_font_data: self.symbol_font_data.clone(),
        };
        engine.layout_chart_along(chart, bars, staff_y)
    }

    /// `chart`'s `bars` (played, in order) on one staff whose top line is
    /// at `staff_y`, each where and as wide as given, the clef, key and time
    /// at the first.
    #[must_use]
    pub fn layout_chart_along(&self, chart: &Chart, bars: &[BarAlong], staff_y: f64) -> ChartAlong {
        let ctx_owned = LayoutContextOwned::new_minimal(self.styled_for_config());
        let ctx = ctx_owned.as_context();
        let (text_metrics, harmony_style) = self.measured_fonts();
        let spatium = self.config.spatium;
        let staff_height = spatium * 4.0;
        let time_signature = chart
            .initial_time_signature
            .or(chart.time_signature)
            .map_or((4, 4), |ts| (ts.numerator as u8, ts.denominator as u8));
        let mut root = SceneNode::group(SemanticId::new(ElementType::Page, 0));
        let (Some(first), Some(last)) = (bars.first(), bars.last()) else {
            return ChartAlong {
                scene: root,
                prefix_width: 0.0,
            };
        };

        // Each drawn section's first bar among the measured ones, and its plan.
        let (chart_measurements, _) = self.premeasure_chart(chart, &harmony_style);
        let mut offsets = HashMap::new();
        let mut offset = 0;
        for (index, section) in chart.sections.iter().enumerate() {
            if section.section.section_type.is_compact() || matches!(section.section.section_type, SectionType::End) {
                continue;
            }
            offsets.insert(index, offset);
            offset += section.measures().len();
        }
        let mut plans: HashMap<usize, SectionPlan<'_>> = HashMap::new();
        for section in bars.iter().filter_map(|bar| bar.bar.map(|(section, _)| section)) {
            if !plans.contains_key(&section) && section < chart.sections.len() {
                let breaking = SectionBreaking {
                    chart_measurements: &chart_measurements,
                    measure_offset: offsets.get(&section).copied().unwrap_or(0),
                    content_width: f64::MAX / 4.0,
                };
                plans.insert(section, self.plan_section(chart, section, &breaking));
            }
        }
        let section_letters = self.compute_section_letters(&chart.sections);

        root.add_child(SceneNode::anonymous_leaf(self.draw_staff_lines(
            first.x,
            staff_y,
            last.x + last.width - first.x,
        )));
        let mut id_counter = 100u64;

        // The clef, key and time at the start, as the bar there has them.
        let mut prefix_width = 0.0;
        if let Some((section, measure)) = bars.iter().find_map(|bar| bar.bar)
            && let (Some(chart_section), Some(plan)) = (chart.sections.get(section), plans.get(&section))
        {
            let prefix = system_prefix(chart, section, &[measure], &plan.key_changes_in_section, true, spatium);
            let context = prefix.render_context(
                first.x,
                staff_y,
                spatium,
                self.section_clef_for(chart, chart_section),
                None,
                time_signature,
            );
            let drawn = prefix_renderer::render_system_prefix(&context, id_counter, &ctx);
            for node in drawn.nodes {
                root.add_child(node);
            }
            id_counter = drawn.next_id;
            prefix_width = prefix.prefix_width;
        }

        let widths: Vec<f64> = bars.iter().map(|bar| bar.width).collect();
        let mut meter_run = MeterRun::new(time_signature);
        let mut previous_chord_symbol = None;
        let mut before: Option<(usize, usize)> = None;
        // The run of bars being drawn, each following the one before it in
        // the chart; what ties reach out of it goes no further.
        let mut run: Option<(Line, usize, f64)> = None;
        for (k, along) in bars.iter().enumerate() {
            let (x, width) = if k == 0 {
                (along.x + prefix_width, (along.width - prefix_width).max(spatium))
            } else {
                (along.x, along.width)
            };
            let found = along.bar.and_then(|(section, measure)| {
                let chart_section = chart.sections.get(section)?;
                Some((
                    section,
                    measure,
                    chart_section,
                    chart_section.measures().get(measure)?,
                    plans.get(&section)?,
                ))
            });
            let Some((section, measure_idx, chart_section, measure, plan)) = found else {
                // A bar the chart doesn't write: its staff, and its barline.
                root.add_child(self.draw_barline(along.x + along.width, staff_y, staff_height, BarlineType::Single));
                before = None;
                self.finish_run(chart, run.take(), staff_y, &text_metrics, &mut id_counter, &mut root);
                continue;
            };
            // A bar after the one written before it carries on its line (a
            // chord still sounding isn't named again); any other starts one.
            let follows = measure_idx > 0 && before == Some((section, measure_idx - 1));
            if !follows {
                previous_chord_symbol = None;
                self.finish_run(chart, run.take(), staff_y, &text_metrics, &mut id_counter, &mut root);
            }
            // A section's label at its first bar, as wide as the chart's
            // margin and above its staff (on a page it's in the margin, left
            // of the line; along a timeline there's a bar there).
            if measure_idx == 0
                && !chart_section.implicit
                && chart_section.section.section_type.should_show_header()
                && !self.config.hide_section_labels
            {
                let mut label = self.create_section_label(
                    &chart_section.section,
                    along.x,
                    self.config.margins.left,
                    staff_y,
                    staff_height,
                    section_letters.get(&section).copied(),
                    &ctx,
                    id_counter,
                );
                label.transform = kurbo::Affine::translate((0.0, -(staff_height + 6.0 * spatium))) * label.transform;
                id_counter += 1;
                root.add_child(label);
            }
            let local_measure_idx = usize::from(follows);
            let (line, _, _) = run.get_or_insert_with(|| (Line::new(None, 1, staff_y + staff_height), section, x));
            self.lay_bar(
                BarFrame {
                    chart,
                    chart_section,
                    plan,
                    measure,
                    measure_idx,
                    local_measure_idx,
                    // Never a section's first line: its dynamics stack under the label drawn above.
                    sys_idx: 1,
                    global_system_index: 1,
                    global_measure_index: k,
                    measure_x: x,
                    this_measure_width: width,
                    distributed_widths: &widths[k - local_measure_idx..],
                    staff_y,
                    content_x: x,
                    content_width: width,
                    clef_width: 0.0,
                    is_final: false,
                    system_artic_lift: chord_renderer::system_articulation_lift(
                        std::iter::once(measure),
                        plan.pushed_into(Some(measure_idx)),
                        spatium,
                    ),
                    section_start_dynamic_stack: None,
                    chart_measurements: &chart_measurements,
                    global_section_measure_offset: offsets.get(&section).copied().unwrap_or(0),
                    harmony_style: &harmony_style,
                    text_metrics: &text_metrics,
                    ctx: &ctx,
                },
                BarRun {
                    meter_run: &mut meter_run,
                    previous_chord_symbol: &mut previous_chord_symbol,
                    id_counter: &mut id_counter,
                },
                line,
                &mut root,
            );
            before = Some((section, measure_idx));
        }
        self.finish_run(chart, run.take(), staff_y, &text_metrics, &mut id_counter, &mut root);
        ChartAlong { scene: root, prefix_width }
    }

    /// A run of bars that follow one another in section `run.1`, from x
    /// `run.2`, finished as a line of a page is.
    #[allow(clippy::too_many_arguments)]
    fn finish_run(
        &self,
        chart: &Chart,
        run: Option<(Line, usize, f64)>,
        staff_y: f64,
        text_metrics: &TextFontMetrics,
        id_counter: &mut u64,
        root: &mut SceneNode,
    ) {
        if let Some((mut line, section, start_x)) = run
            && let Some(section) = chart.sections.get(section)
        {
            let span = LineSpan {
                start_x,
                staff_y,
                spatium: self.config.spatium,
            };
            self.finish_line(
                &mut line,
                section,
                span,
                false,
                &mut Carried::default(),
                text_metrics,
                id_counter,
                root,
            );
        }
    }

    /// `chart`'s `bars` as its form, for a zoom too far out for its bars
    /// (#1139: a whole song across a window, a bar a few dozen pixels):
    /// one line along the song, a tick at each barline and a line the
    /// staff's height where a section starts, each section's label above its
    /// first bar (as the chart draws it), and a bar's first chord's symbol
    /// (as the chart draws it) where the chord changes and there's room
    /// past the last one. Bars under four spaces wide drop their ticks and
    /// symbols: what's left is the sections, the song's form at a glance.
    #[must_use]
    pub fn layout_chart_form(&self, chart: &Chart, bars: &[BarAlong], staff_y: f64) -> ChartAlong {
        use crate::engraver::layout::tlayout::harmony::layout_harmony;
        use crate::engraver::scene::paint::PaintCommand;
        let ctx_owned = LayoutContextOwned::new_minimal(self.styled_for_config());
        let ctx = ctx_owned.as_context();
        let (_, harmony_style) = self.measured_fonts();
        let spatium = self.config.spatium;
        let staff_height = spatium * 4.0;
        let middle = staff_y + staff_height / 2.0;
        let mut root = SceneNode::group(SemanticId::new(ElementType::Page, 0));
        let (Some(first), Some(last)) = (bars.first(), bars.last()) else {
            return ChartAlong {
                scene: root,
                prefix_width: 0.0,
            };
        };
        let ink = peniko::Color::BLACK;
        let line = |x0: f64, y0: f64, x1: f64, y1: f64, width: f64| PaintCommand::Line {
            start: kurbo::Point::new(x0, y0),
            end: kurbo::Point::new(x1, y1),
            width,
            color: ink,
            line_cap: Default::default(),
        };
        let thin = spatium * 0.12;
        let mut lines = vec![line(first.x, middle, last.x + last.width, middle, thin)];
        let section_letters = self.compute_section_letters(&chart.sections);
        let mean = bars.iter().map(|bar| bar.width).sum::<f64>() / bars.len() as f64;
        let detailed = mean >= 4.0 * spatium;
        let mut id_counter = 100u64;
        let mut shown_to = f64::NEG_INFINITY;
        let mut last_symbol: Option<String> = None;
        for along in bars {
            let Some((section_idx, measure_idx)) = along.bar else { continue };
            let Some(section) = chart.sections.get(section_idx) else { continue };
            let starts = measure_idx == 0 && !section.implicit && section.section.section_type.should_show_header();
            if starts {
                lines.push(line(along.x, staff_y, along.x, staff_y + staff_height, thin * 1.5));
                if !self.config.hide_section_labels {
                    let mut label = self.create_section_label(
                        &section.section,
                        along.x,
                        self.config.margins.left,
                        staff_y,
                        staff_height,
                        section_letters.get(&section_idx).copied(),
                        &ctx,
                        id_counter,
                    );
                    // Above the chords' symbols, its comment ("keys only") too.
                    label.transform = kurbo::Affine::translate((0.0, -(staff_height + 4.5 * spatium))) * label.transform;
                    id_counter += 1;
                    root.add_child(label);
                }
                // A section starts its chords afresh.
                last_symbol = None;
            } else if detailed {
                lines.push(line(along.x, middle - spatium, along.x, middle + spatium, thin));
            }
            if !detailed {
                continue;
            }
            let Some(chord) = section.measures().get(measure_idx).and_then(|measure| {
                measure
                    .chords
                    .iter()
                    .find(|chord| !chord_renderer::is_placeholder_chord(&chord.full_symbol))
            }) else {
                continue;
            };
            if last_symbol.as_deref() == Some(chord.full_symbol.as_str()) {
                continue;
            }
            let params = super::chord_layout::chord_to_harmony_params(chord, &harmony_style);
            let (laid, mut node) = layout_harmony(&params, &ctx);
            let x = along.x + spatium * 0.4;
            if x < shown_to {
                continue;
            }
            node.transform = kurbo::Affine::translate((x - laid.bounds.x0, middle - spatium * 0.8)) * node.transform;
            root.add_child(node);
            shown_to = x + laid.bounds.width() + spatium * 0.8;
            last_symbol = Some(chord.full_symbol.clone());
        }
        root.add_child(SceneNode::anonymous_leaf(lines));
        ChartAlong {
            scene: root,
            prefix_width: 0.0,
        }
    }

    /// [`Self::layout_chart_form`] under `config`.
    #[must_use]
    pub fn layout_chart_form_with_config(
        &self,
        chart: &Chart,
        bars: &[BarAlong],
        staff_y: f64,
        config: &super::ChartLayoutConfig,
    ) -> ChartAlong {
        let engine = ChartLayoutEngine {
            config: config.clone(),
            style: std::sync::Arc::clone(&self.style),
            text_font_data: self.text_font_data.clone(),
            symbol_font_data: self.symbol_font_data.clone(),
        };
        engine.layout_chart_form(chart, bars, staff_y)
    }
}
