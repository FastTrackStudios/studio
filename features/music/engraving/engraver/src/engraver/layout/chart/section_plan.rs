//! What a section brings to the system loop: its bars grouped into systems,
//! the chords pushed across its barlines, the key and meter in force where
//! each line starts, the prefix that opens each line, and the red marks for
//! mid-chart changes.

use std::collections::HashMap;

use super::system_breaking::halve_for_words;
use super::{
    ChartLayoutEngine, ChartMeasurements, MeasureMelodyData, PushSpillback, detect_push_spillbacks, detect_section_start_spillback,
    lyric_lane, prefix_renderer,
};
use crate::Chart;
use crate::engraver::layout::context::LayoutContext;
use crate::engraver::scene::node::SceneNode;
use crate::key::KeySpelling;
use crate::sections::SectionType;
use crate::time::MusicalPositionExt as _;
use chord_chart::chart::types::{KeyChange, Measure};
use kurbo::Affine;

pub(super) fn key_signature_fifths(chart: &Chart) -> i8 {
    chart
        .initial_key
        .as_ref()
        .map(|key| {
            let is_major = key.mode.name() == "Ionian";
            KeySpelling::new(key.root(), is_major).accidental_count()
        })
        .unwrap_or(0)
}

/// Prevailing key-signature fifths in effect at a section-local measure,
/// applying every key change at or before it (in playback order). Lets each
/// system's prefix show the key actually sounding there rather than always the
/// chart's opening key.
pub(super) fn prevailing_fifths_at(chart: &Chart, section_idx: usize, local_measure: usize) -> i8 {
    prevailing_key_at(chart, section_idx, local_measure).map_or(0, prefix_renderer::key_to_fifths)
}

/// The key a section's bar is in.
pub(super) fn prevailing_key_at(chart: &Chart, section_idx: usize, local_measure: usize) -> Option<&crate::key::Key> {
    let mut key = chart.initial_key.as_ref();
    for kc in &chart.key_changes {
        let kc_measure = kc.position.total_duration.measure as usize;
        let applies = kc.section_index < section_idx || (kc.section_index == section_idx && kc_measure <= local_measure);
        if applies {
            key = Some(&kc.to_key);
        }
    }
    key
}

/// The clef, key signature and time signature that open a system, and the
/// room they take.
pub(super) struct SystemPrefix {
    pub(super) include_clef: bool,
    pub(super) include_key_sig: bool,
    pub(super) include_time_sig: bool,
    pub(super) key_signature: i8,
    /// The key a change on the line's first bar comes from, whose
    /// accidentals the prefix cancels.
    pub(super) key_change_from: Option<i8>,
    pub(super) starts_with_key_change: bool,
    pub(super) clef_width: f64,
    pub(super) key_sig_width: f64,
    pub(super) time_sig_width: f64,
    pub(super) prefix_width: f64,
}

/// Plan the prefix of the system holding `measure_indices` of section
/// `section_idx`. Only the chart's first system carries a time signature.
pub(super) fn system_prefix(
    chart: &Chart,
    section_idx: usize,
    measure_indices: &[usize],
    key_changes_in_section: &HashMap<usize, &KeyChange>,
    first_system: bool,
    spatium: f64,
) -> SystemPrefix {
    // Calculate system prefix width (clef + key sig + time sig) FIRST
    // Needed to determine staff line width for short systems
    let include_clef = true; // Always show clef at system start
    let include_key_sig = true; // Key sig on every system (standard notation)
    let include_time_sig = first_system; // Time sig only on first system

    // Key signature prevailing at this system's downbeat (follows
    // mid-chart key changes), and whether the change happens right
    // here — if so the prefix is drawn red in place rather than
    // stacking a separate red indicator over it.
    let system_first_measure = measure_indices.first().copied().unwrap_or(0);
    let key_signature: i8 = prevailing_fifths_at(chart, section_idx, system_first_measure);
    let system_starts_with_key_change = measure_indices.first().is_some_and(|m| key_changes_in_section.contains_key(m));

    let (clef_width, key_sig_width, time_sig_width, prefix_width) =
        prefix_renderer::calculate_prefix_width(spatium, include_clef, include_key_sig, key_signature, include_time_sig);
    let (time_sig_width, prefix_width) = if include_time_sig {
        let meter = chart
            .sections
            .get(section_idx)
            .and_then(|section| section.measures().get(system_first_measure));
        let wider = meter.map_or(0.0, |bar| {
            let (numerator, denominator) = bar.drawn_meter();
            crate::engraver::layout::tlayout::timesig::wider_than_one_digit(numerator, denominator) * spatium
        });
        (time_sig_width + wider, prefix_width + wider)
    } else {
        (time_sig_width, prefix_width)
    };
    // A key change on the line's first bar is printed in the
    // prefix, naturals first: B to C cancels five sharps rather
    // than silently dropping them.
    let key_change_from: Option<i8> = measure_indices
        .first()
        .and_then(|m| key_changes_in_section.get(m))
        .and_then(|kc| kc.from_key.as_ref())
        .map(prefix_renderer::key_to_fifths);
    let naturals_width = key_change_from.map_or(0.0, |prev| prefix_renderer::naturals_width(prev, key_signature, spatium));
    SystemPrefix {
        include_clef,
        include_key_sig,
        include_time_sig,
        key_signature,
        key_change_from,
        starts_with_key_change: system_starts_with_key_change,
        clef_width,
        key_sig_width: key_sig_width + naturals_width,
        time_sig_width,
        prefix_width: prefix_width + naturals_width,
    }
}

impl SystemPrefix {
    /// What the prefix renderer needs to draw this prefix at `x`.
    pub(super) fn render_context(
        &self,
        x: f64,
        staff_y: f64,
        spatium: f64,
        clef_type: crate::engraver::layout::tlayout::clef::ClefType,
        page_number: Option<u32>,
        time_signature: (u8, u8),
    ) -> prefix_renderer::PrefixRenderContext {
        prefix_renderer::PrefixRenderContext {
            x,
            staff_y,
            spatium,
            include_clef: self.include_clef,
            include_key_sig: self.include_key_sig,
            include_time_sig: self.include_time_sig,
            key_signature: self.key_signature,
            prev_key_signature: self.key_change_from,
            key_sig_color: self.starts_with_key_change.then(change_highlight_color),
            time_signature,
            clef_width: self.clef_width,
            clef_type,
            key_sig_width: self.key_sig_width,
            time_sig_width: self.time_sig_width,
            page_number,
        }
    }
}

/// One section, ready for the system loop: its melodies carried across
/// barlines, the chords the next bar pushes back into each bar, its key
/// changes, and the bars grouped into systems.
pub(super) struct SectionPlan<'c> {
    pub(super) melody_data_map: HashMap<usize, MeasureMelodyData>,
    pub(super) push_spillback_map: HashMap<usize, Vec<PushSpillback>>,
    /// Mid-chart key changes, keyed by section-local measure index.
    pub(super) key_changes_in_section: HashMap<usize, &'c KeyChange>,
    pub(super) signs: Signs,
    pub(super) section_folded: bool,
    pub(super) systems: Vec<Vec<usize>>,
    pub(super) words: lyric_lane::WordWidths,
}

/// The room the signs printed in a section's bars take, by bar.
pub(super) struct Signs {
    pub(super) meters: Vec<f64>,
    /// A line's first bar has its key in the line's prefix instead.
    pub(super) keys: Vec<f64>,
}

impl Signs {
    fn of(chart: &Chart, section_idx: usize, key_changes: &HashMap<usize, &KeyChange>, initial: (u8, u8), spatium: f64) -> Self {
        let measures = chart.sections[section_idx].measures();
        let drawn = |s: &&chord_chart::chart::ChartSection| {
            !s.section.section_type.is_compact() && !matches!(s.section.section_type, SectionType::End)
        };
        let before = chart.sections[..section_idx]
            .iter()
            .rev()
            .filter(drawn)
            .find_map(|s| s.measures().last());
        let mut meter = before.map_or(initial, Measure::drawn_meter);
        let meters = measures
            .iter()
            .map(|bar| {
                let before = std::mem::replace(&mut meter, bar.drawn_meter());
                if before == meter {
                    0.0
                } else {
                    super::system_widths::meter_sign_width(meter, spatium)
                }
            })
            .collect();
        let keys = (0..measures.len())
            .map(|bar| {
                let Some(change) = key_changes.get(&bar) else { return 0.0 };
                let new = prefix_renderer::key_to_fifths(&change.to_key);
                let naturals = change.from_key.as_ref().map_or(0.0, |from| {
                    prefix_renderer::naturals_width(prefix_renderer::key_to_fifths(from), new, spatium)
                });
                naturals + (f64::from(new.unsigned_abs()) * 0.9 + 0.8) * spatium
            })
            .collect();
        Self { meters, keys }
    }
}

impl SectionPlan<'_> {
    /// The chords pushed into the section's bar `measure_idx` by the one after it.
    pub(super) fn pushed_into(&self, measure_idx: Option<usize>) -> &[PushSpillback] {
        measure_idx
            .and_then(|idx| self.push_spillback_map.get(&idx))
            .map_or(&[], Vec::as_slice)
    }
}

/// Where a section's bars sit in the measuring pass's results, and the line
/// width they are broken against.
pub(super) struct SectionBreaking<'m> {
    pub(super) chart_measurements: &'m ChartMeasurements,
    /// Index of the section's first bar in `chart_measurements`.
    pub(super) measure_offset: usize,
    pub(super) content_width: f64,
}

/// The chords pushed into the bar before them, by the bar they land in: every
/// pushed bar opening of the section, and `next_section`'s first chord, which
/// lands in this section's last bar.
pub(super) fn section_spillbacks(measures: &[Measure], next_section: &[Measure]) -> HashMap<usize, Vec<PushSpillback>> {
    let mut spillbacks = detect_push_spillbacks(measures);
    if let Some(last) = measures.last()
        && let Some(mut spillback) = detect_section_start_spillback(next_section)
    {
        spillback.beat_position = (last.time_signature.0 as usize).saturating_sub(1);
        spillbacks.entry(measures.len() - 1).or_default().push(spillback);
    }
    spillbacks
}

impl ChartLayoutEngine {
    /// Plan one section for the system loop. Both layout modes walk the
    /// same plan; what differs is where they put the systems.
    pub(super) fn plan_section<'c>(&self, chart: &'c Chart, section_idx: usize, breaking: &SectionBreaking<'_>) -> SectionPlan<'c> {
        let chart_section = &chart.sections[section_idx];
        let time_signature = chart
            .initial_time_signature
            .or(chart.time_signature)
            .map(|ts| (ts.numerator as u8, ts.denominator as u8))
            .unwrap_or((4u8, 4u8));

        // Preprocess melodies to handle cross-measure spillover
        let beats_per_measure = time_signature.0 as f64;
        let melody_data_map = self.expanded_melody_data(chart, section_idx, chart_section, beats_per_measure);

        // Chords pushed into the bar before, the next section's opening
        // chord included.
        let next_section_measures = chart
            .sections
            .iter()
            .skip(section_idx + 1)
            .find(|s| !s.section.section_type.is_compact() && !matches!(s.section.section_type, SectionType::End))
            .map_or(&[][..], |s| s.measures());
        let push_spillback_map = section_spillbacks(chart_section.measures(), next_section_measures);

        // Mid-chart key changes in this section, keyed by section-local
        // measure index (the parser stores the change's measure ordinal in
        // total_duration.measures).
        let key_changes_in_section: HashMap<usize, _> = chart
            .key_changes
            .iter()
            .filter(|kc| kc.section_index == section_idx)
            .map(|kc| (kc.position.total_duration.measure as usize, kc))
            .collect();

        // A folded section draws as one titled rule rather than its bars,
        // so it needs exactly one system and that system holds nothing.
        // Everything else about a system — the page break check, the page
        // background, the section label, the vertical advance — still has
        // to happen, which is why this is an empty system rather than a
        // separate path around the loop.
        let section_folded = chart_section.folded && self.config.fold_sections;
        let words = lyric_lane::WordWidths::of(chart_section, &self.style, self.config.spatium, || self.measured_fonts().0);
        let signs = Signs::of(chart, section_idx, &key_changes_in_section, time_signature, self.config.spatium);
        let systems = if section_folded {
            vec![Vec::new()]
        } else {
            self.break_section_into_systems(chart, section_idx, breaking, &words, &signs)
        };

        SectionPlan {
            melody_data_map,
            push_spillback_map,
            key_changes_in_section,
            signs,
            section_folded,
            systems,
            words,
        }
    }

    fn break_section_into_systems(
        &self,
        chart: &Chart,
        section_idx: usize,
        breaking: &SectionBreaking<'_>,
        words: &lyric_lane::WordWidths,
        signs: &Signs,
    ) -> Vec<Vec<usize>> {
        let chart_section = &chart.sections[section_idx];
        // The measuring pass's minimums: what each bar's printed
        // symbols really take, which the grouping's own estimate
        // can undercount.
        let measured: Vec<f64> = (0..chart_section.measures().len())
            .map(|i| {
                breaking
                    .chart_measurements
                    .get(breaking.measure_offset + i)
                    .map_or(0.0, |m| m.min_width)
            })
            .collect();
        // The clef, key and time signature take the start of
        // every line: what is left is the room for bars.
        let (_, _, _, prefix_width) =
            prefix_renderer::calculate_prefix_width(self.config.spatium, true, true, prevailing_fifths_at(chart, section_idx, 0), true);
        let room = breaking.content_width - prefix_width;
        // The first bar's key is in the prefix.
        let keys = signs.keys.iter().enumerate().map(|(bar, key)| if bar == 0 { 0.0 } else { *key });
        let signs: Vec<f64> = signs.meters.iter().zip(keys).map(|(meter, key)| meter + key).collect();
        let systems = self.group_measures_into_systems(chart_section.measures(), room, &measured, &signs);
        halve_for_words(systems, chart_section.measures(), |bars| words.fit(bars, room))
    }
}

/// The meter in force as the bars go by, in playback order.
///
/// Prevailing meter, carried across sections/systems in playback order so a
/// measure whose `time_signature` differs from its predecessor renders an
/// inline meter change. Seeded with the chart's initial meter.
/// `previous` + `run_len` detect a one-measure excursion (e.g.
/// the auto-revert after `!T2/4`): that revert is drawn but NOT highlighted,
/// since the return-to-normal is adjacent and obvious. A revert that is
/// several measures after the change is highlighted like any other change.
pub(super) struct MeterRun {
    prevailing: (u8, u8),
    previous: Option<(u8, u8)>,
    run_len: usize,
}

/// What a bar's meter does to the line: whether it prints a new time
/// signature, and whether that one is red.
pub(super) struct MeterChange {
    pub(super) changed: bool,
    pub(super) highlight: bool,
}

impl MeterRun {
    pub(super) fn new(initial: (u8, u8)) -> Self {
        Self {
            prevailing: initial,
            previous: None,
            run_len: 0,
        }
    }

    /// Step into the next bar, which is in `measure_ts`.
    ///
    /// A measure whose meter differs from the prevailing one
    /// renders the new time signature inline. It is highlighted
    /// red unless it merely closes a one-measure excursion (the
    /// auto-revert after `!T2/4`): that return-to-normal renders
    /// in default black because it is adjacent and obvious.
    pub(super) fn enter(&mut self, measure_ts: (u8, u8)) -> MeterChange {
        let ts_changed = measure_ts != self.prevailing;
        let is_oneshot_revert = ts_changed && self.run_len == 1 && self.previous == Some(measure_ts);
        let highlight = ts_changed && !is_oneshot_revert;
        if ts_changed {
            self.previous = Some(self.prevailing);
            self.prevailing = measure_ts;
            self.run_len = 1;
        } else {
            self.run_len += 1;
        }
        MeterChange {
            changed: ts_changed,
            highlight,
        }
    }
}

/// Red used to highlight mid-chart meter and key changes so they are obvious.
pub(super) fn change_highlight_color() -> peniko::Color {
    peniko::Color::from_rgba8(0xCC, 0x00, 0x00, 0xFF)
}

/// A red, in-place key-change indicator (cancelling naturals + the new key's
/// accidentals, MuseScore-style) after the barline at `measure_x`, on the
/// staff, and the room it takes there.
pub(super) fn key_change_indicator_node(
    kc: &chord_chart::chart::types::KeyChange,
    measure_x: f64,
    staff_y: f64,
    spatium: f64,
    clef: crate::engraver::layout::tlayout::clef::ClefType,
    ctx: &LayoutContext,
    id: u64,
) -> (SceneNode, f64) {
    use crate::engraver::layout::tlayout::keysig::{ClefContext, KeySigParams, KeySigType, layout_keysig};
    use prefix_renderer::key_to_fifths;

    let to_fifths = key_to_fifths(&kc.to_key);
    let prev_fifths = kc.from_key.as_ref().map(key_to_fifths);
    let params = KeySigParams {
        id,
        key: KeySigType::Standard(to_fifths),
        clef: ClefContext::from(clef),
        show_naturals: prev_fifths.is_some(),
        prev_key: prev_fifths.map(KeySigType::Standard),
        color: Some(change_highlight_color()),
    };
    let (layout, mut node) = layout_keysig(&params, ctx);
    let width = layout.bbox.width();
    node.transform = Affine::translate((measure_x + spatium * 0.6, staff_y + 2.0 * spatium));
    (node, width + spatium * 0.8)
}
