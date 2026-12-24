//! One line of music laid out: its bars, then what waits for all of them;
//! and the lines kept from one layout to the next ([`KeptLines`]), so an
//! edit lays out its own lines and the rest are the ones there were.

use std::collections::HashMap;
use std::sync::Arc;

use super::bar_body::{BarFrame, BarRun, Line};
use super::notation_renderer::DynamicStackAnchor;
use super::section_plan::{MeterRun, SectionPlan};
use super::spanners::{Carried, LineSpan};
use super::timeline::{BarOnTimeline, bar_beat_positions};
use super::types::BeatPosition;
use super::{ChartLayoutConfig, ChartLayoutEngine, LayoutMode, measure_pass};
use crate::chart::{Chart, SourceLink};
use crate::chart::types::ChartSection;
use crate::engraver::layout::context::LayoutContext;
use crate::engraver::layout::text_metrics::TextFontMetrics;
use crate::engraver::layout::tlayout::HarmonyStyle;
use crate::engraver::scene::node::{SceneNode, metadata_keys};
use crate::parsing::TextSpan;
use crate::sections::SectionType;

/// A line's ids start at a multiple of this, so an edit that draws a mark
/// more on one line leaves the ids of the lines after it.
const IDS_A_LINE: u64 = 1024;

/// A line of music to lay out: which bars, where, and from what.
pub(super) struct LineFrame<'a, 'c> {
    pub(super) chart: &'c Chart,
    pub(super) chart_section: &'c ChartSection,
    pub(super) section_idx: usize,
    pub(super) plan: &'a SectionPlan<'c>,
    /// Its bars, by their place in the section, and its own place there.
    pub(super) measure_indices: &'a [usize],
    pub(super) sys_idx: usize,
    /// The page it is on; none in a column.
    pub(super) page: Option<u32>,
    pub(super) global_system_index: usize,
    pub(super) staff_y: f64,
    pub(super) content_x: f64,
    pub(super) content_width: f64,
    pub(super) clef_width: f64,
    pub(super) prefix_width: f64,
    pub(super) base_measure_width: f64,
    pub(super) distributed_widths: &'a [f64],
    /// The chart's last drawn bar: its section, and its place there.
    pub(super) final_bar: Option<(usize, usize)>,
    pub(super) system_artic_lift: f64,
    pub(super) section_start_dynamic_stack: Option<DynamicStackAnchor>,
    pub(super) chart_measurements: &'a measure_pass::ChartMeasurements,
    pub(super) global_section_measure_offset: usize,
    pub(super) harmony_style: &'a HarmonyStyle,
    pub(super) text_metrics: &'a TextFontMetrics,
    pub(super) ctx: &'a LayoutContext<'a>,
    /// Whether words are sung under it.
    pub(super) lyrics: bool,
    pub(super) seconds_per_tick: f64,
}

/// What runs on from line to line through the chart.
pub(super) struct LineRun<'r> {
    pub(super) meter: &'r mut MeterRun,
    pub(super) carried: &'r mut Carried,
    pub(super) id_counter: &'r mut u64,
    /// The song time and tick the next bar starts at, and its number from 0.
    pub(super) time: &'r mut f64,
    pub(super) ticks: &'r mut i64,
    pub(super) bar: &'r mut usize,
}

/// [`LineRun`] at one moment.
#[derive(Debug, Clone, PartialEq)]
struct RunAt {
    meter: MeterRun,
    carried: Carried,
    id_counter: u64,
    time: f64,
    ticks: i64,
    bar: usize,
}

impl LineRun<'_> {
    fn now(&self) -> RunAt {
        RunAt { meter: self.meter.clone(), carried: self.carried.clone(), id_counter: *self.id_counter, time: *self.time, ticks: *self.ticks, bar: *self.bar }
    }

    fn go_to(&mut self, at: &RunAt) {
        let RunAt { meter, carried, id_counter, time, ticks, bar } = at;
        (*self.meter, *self.carried) = (meter.clone(), carried.clone());
        (*self.id_counter, *self.time, *self.ticks, *self.bar) = (*id_counter, *time, *ticks, *bar);
    }
}

/// A line's ink once it is laid out: how low it reaches, and what does.
#[derive(Debug, Clone)]
pub(super) struct LaidLine {
    pub(super) ink_bottom: f64,
    pub(super) contributors: Vec<String>,
}

/// Everything a line is laid out from but the music of its section and of
/// the ones either side ([`KeptLines::same`]).
#[derive(Debug, Clone, PartialEq)]
struct LineKey {
    section_idx: usize,
    sys_idx: usize,
    measure_indices: Vec<usize>,
    page: Option<u32>,
    /// Where it is and how wide, in points.
    placed: [f64; 8],
    widths: Vec<f64>,
    dynamic_stack: Option<(f64, Vec<f64>, f64)>,
    final_bar: Option<usize>,
    lyrics: bool,
    run: RunAt,
}

/// A line laid out before.
struct KeptLine {
    key: LineKey,
    /// What it drew, in drawing order.
    nodes: Vec<SceneNode>,
    beats: Vec<BeatPosition>,
    laid: LaidLine,
    /// Where it left what runs on.
    after: RunAt,
}

/// The lines of the last layout, for the next: a line whose music, place and
/// widths are as they were is drawn as it was. One for each view of a chart
/// (another chart, or another page size, keeps nothing).
#[derive(Default)]
pub struct KeptLines {
    /// The chart they are of, and the page and settings they were laid out
    /// for, as those print.
    laid_for: Option<(Arc<Chart>, String)>,
    /// By place among the chart's lines.
    lines: Vec<Option<KeptLine>>,
    /// Whether each section's music, and its neighbours', is as it was.
    same: Vec<bool>,
    /// Where the chords that were at each place are now written.
    moved: HashMap<TextSpan, TextSpan>,
    laid: usize,
    kept: usize,
}

impl KeptLines {
    /// How many lines the last layout laid out, and how many it kept.
    #[must_use]
    pub fn counts(&self) -> (usize, usize) {
        (self.laid, self.kept)
    }

    /// `chart` is laid out next, by `config` in `mode`.
    pub(super) fn begin(&mut self, chart: &Arc<Chart>, config: &ChartLayoutConfig, mode: &LayoutMode) {
        (self.laid, self.kept) = (0, 0);
        let how = format!("{config:?} {mode:?}");
        self.moved.clear();
        self.same = match &self.laid_for {
            Some((was, by)) if *by == how && same_frame(was, chart) => {
                let same: Vec<bool> = chart.sections.iter().enumerate().map(|(n, section)| was.sections.get(n).is_some_and(|before| Arc::ptr_eq(was, chart) || before.same_music(section))).collect();
                for (n, section) in chart.sections.iter().enumerate().filter(|(n, _)| same[*n]) {
                    let spans = |section: &ChartSection| section.tracks.iter().flat_map(|track| &track.measures).flat_map(crate::chart::types::Measure::chord_spans).collect::<Vec<_>>();
                    self.moved.extend(spans(&was.sections[n]).into_iter().zip(spans(section)).filter_map(|(before, now)| before.zip(now)));
                }
                // The music next to a section reaches into it: a chord pushed
                // back over the barline, a tie.
                let drawn = |section: &ChartSection| !section.section.section_type.is_compact() && !matches!(section.section.section_type, SectionType::End);
                let after = |n: usize| (n + 1..chart.sections.len()).find(|&next| drawn(&chart.sections[next]));
                let sections = was.sections.len() == chart.sections.len();
                (0..same.len()).map(|n| same[n] && (n == 0 || same[n - 1]) && after(n).map_or(sections, |next| same[n + 1..=next].iter().all(|same| *same))).collect()
            }
            _ => {
                self.lines.clear();
                vec![false; chart.sections.len()]
            }
        };
        self.laid_for = Some((chart.clone(), how));
    }

    /// The line at `place` as it was laid out before, if that was from `key`
    /// and the same music: its chords' places in the text brought up to date.
    fn take(&mut self, place: usize, key: &LineKey) -> Option<KeptLine> {
        let before = self.lines.get_mut(place)?.take()?;
        if before.key != *key || !self.same.get(key.section_idx).copied().unwrap_or(false) {
            return None;
        }
        let mut line = before;
        line.nodes.iter_mut().for_each(|node| rewrite(node, &self.moved));
        self.kept += 1;
        Some(line)
    }

    fn put(&mut self, place: usize, line: KeptLine) {
        if self.lines.len() <= place {
            self.lines.resize_with(place + 1, || None);
        }
        self.lines[place] = Some(line);
    }

    /// The layout is done: `lines` of them, any others a longer chart's.
    pub(super) fn end(&mut self, lines: usize) {
        self.lines.truncate(lines);
    }
}

/// Whether two charts are the same but for their sections: what a line reads
/// of the whole chart.
fn same_frame(a: &Chart, b: &Chart) -> bool {
    // Named one by one, so a field added is asked about here.
    let Chart {
        metadata: _,
        sections: _,
        current_key: _,
        initial_key,
        ending_key: _,
        key_changes,
        tempo,
        time_signature,
        initial_time_signature,
        initial_clef,
        time_signature_changes,
        tempo_changes,
        chord_memory: _,
        templates: _,
        settings,
        melody_variables: _,
        section_measure_memory: _,
        default_push_amount,
    } = a;
    *initial_key == b.initial_key
        && *key_changes == b.key_changes
        && *tempo == b.tempo
        && *time_signature == b.time_signature
        && *initial_time_signature == b.initial_time_signature
        && *initial_clef == b.initial_clef
        && *time_signature_changes == b.time_signature_changes
        && *tempo_changes == b.tempo_changes
        && *settings == b.settings
        && *default_push_amount == b.default_push_amount
}

/// `node`'s chords, written now where `moved` has them.
fn rewrite(node: &mut SceneNode, moved: &HashMap<TextSpan, TextSpan>) {
    let now = |before: &TextSpan| moved.get(before).filter(|now| *now != before).copied();
    if let Some(span) = node.get_json_metadata::<TextSpan>(metadata_keys::SOURCE_SPAN).as_ref().and_then(now) {
        node.set_json_metadata(metadata_keys::SOURCE_SPAN, &span);
    }
    if let Some(link) = node.get_json_metadata::<SourceLink>(metadata_keys::SOURCE_LINK)
        && let Some(span) = now(&link.span)
    {
        node.set_json_metadata(metadata_keys::SOURCE_LINK, &SourceLink { span, ..link });
    }
    node.children.iter_mut().for_each(|child| rewrite(child, moved));
}

impl ChartLayoutEngine {
    /// `frame`'s line drawn onto `root`, its beats onto `beats`: as `kept`
    /// has it, when nothing it is laid out from has changed.
    pub(super) fn lay_line(&self, frame: &LineFrame<'_, '_>, mut run: LineRun<'_>, kept: Option<&mut KeptLines>, beats: &mut Vec<BeatPosition>, root: &mut SceneNode) -> LaidLine {
        *run.id_counter = run.id_counter.next_multiple_of(IDS_A_LINE);
        let Some(kept) = kept else {
            return self.lay_line_anew(frame, &mut run, beats, root);
        };
        let key = LineKey {
            section_idx: frame.section_idx,
            sys_idx: frame.sys_idx,
            measure_indices: frame.measure_indices.to_vec(),
            page: frame.page,
            placed: [
                frame.staff_y,
                frame.content_x,
                frame.content_width,
                frame.clef_width,
                frame.prefix_width,
                frame.base_measure_width,
                frame.system_artic_lift,
                frame.harmony_style.root_size,
            ],
            widths: frame.distributed_widths.to_vec(),
            dynamic_stack: frame.section_start_dynamic_stack.as_ref().map(|stack| (stack.x, stack.y_slots.clone(), stack.fallback_gap)),
            final_bar: frame.final_bar.filter(|(section, _)| *section == frame.section_idx).map(|(_, bar)| bar),
            lyrics: frame.lyrics,
            run: run.now(),
        };
        let place = frame.global_system_index;
        let line = if let Some(line) = kept.take(place, &key) {
            run.go_to(&line.after);
            root.children.extend(line.nodes.iter().cloned());
            beats.extend(line.beats.iter().cloned());
            line
        } else {
            let (first_node, first_beat) = (root.children.len(), beats.len());
            let laid = self.lay_line_anew(frame, &mut run, beats, root);
            kept.laid += 1;
            KeptLine { key, nodes: root.children[first_node..].to_vec(), beats: beats[first_beat..].to_vec(), laid, after: run.now() }
        };
        let laid = line.laid.clone();
        kept.put(place, line);
        laid
    }

    fn lay_line_anew(&self, frame: &LineFrame<'_, '_>, run: &mut LineRun<'_>, beats: &mut Vec<BeatPosition>, root: &mut SceneNode) -> LaidLine {
        let spatium = self.config.spatium;
        let staff_height = spatium * 4.0;
        let mut line = Line::new(frame.page, frame.global_system_index, frame.staff_y + staff_height);
        let mut measure_x = frame.content_x + frame.prefix_width;
        // Each line names its chords afresh.
        let mut previous_chord_symbol = None;
        for (local_measure_idx, &measure_idx) in frame.measure_indices.iter().enumerate() {
            let Some(measure) = frame.chart_section.measures().get(measure_idx) else { continue };
            let this_measure_width = frame.distributed_widths.get(local_measure_idx).copied().unwrap_or(frame.base_measure_width);
            let segments = self.lay_bar(
                BarFrame {
                    chart: frame.chart,
                    chart_section: frame.chart_section,
                    plan: frame.plan,
                    measure,
                    measure_idx,
                    local_measure_idx,
                    sys_idx: frame.sys_idx,
                    global_system_index: frame.global_system_index,
                    global_measure_index: *run.bar,
                    measure_x,
                    this_measure_width,
                    distributed_widths: frame.distributed_widths,
                    staff_y: frame.staff_y,
                    content_x: frame.content_x,
                    content_width: frame.content_width,
                    clef_width: frame.clef_width,
                    is_final: frame.final_bar == Some((frame.section_idx, measure_idx)),
                    system_artic_lift: frame.system_artic_lift,
                    section_start_dynamic_stack: frame.section_start_dynamic_stack.clone(),
                    chart_measurements: frame.chart_measurements,
                    global_section_measure_offset: frame.global_section_measure_offset,
                    harmony_style: frame.harmony_style,
                    text_metrics: frame.text_metrics,
                    ctx: frame.ctx,
                },
                BarRun { meter_run: run.meter, previous_chord_symbol: &mut previous_chord_symbol, id_counter: run.id_counter },
                &mut line,
                root,
            );
            beats.extend(bar_beat_positions(
                &segments,
                &BarOnTimeline {
                    // A column is one page.
                    page: frame.page.unwrap_or(1),
                    system: frame.global_system_index,
                    measure: *run.bar,
                    measure_x,
                    measure_width: this_measure_width,
                    staff_y: frame.staff_y,
                    staff_height,
                    spatium,
                    time_start: *run.time,
                    tick_start: *run.ticks,
                    seconds_per_tick: frame.seconds_per_tick,
                    time_signature: measure.time_signature,
                },
            ));
            // By this bar's own length: a bar of 2/4 in a 4/4 song is two
            // beats, not four.
            let ticks = i64::from(measure.time_signature.0) * (1920 / i64::from(measure.time_signature.1));
            *run.time += ticks as f64 * frame.seconds_per_tick;
            *run.ticks += ticks;
            *run.bar += 1;
            measure_x += this_measure_width;
        }
        let span = LineSpan { start_x: frame.content_x + frame.prefix_width, staff_y: frame.staff_y, spatium };
        self.finish_line(&mut line, frame.chart_section, span, frame.lyrics, run.carried, frame.text_metrics, run.id_counter, root);
        LaidLine { ink_bottom: line.ink_bottom, contributors: line.contributors }
    }
}
