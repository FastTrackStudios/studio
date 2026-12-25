//! Courtesy signs: a key or a meter that changes where the next line starts
//! is printed after the last barline of this one too, so nobody meets it
//! unwarned.

use super::prefix_renderer::{PrefixRenderContext, calculate_prefix_width, naturals_width, render_system_prefix};
use super::section_plan::prevailing_fifths_at;
use crate::Chart;
use crate::engraver::layout::context::LayoutContext;
use crate::engraver::layout::tlayout::ClefType;
use crate::engraver::layout::tlayout::timesig::wider_than_one_digit;
use crate::engraver::scene::node::SceneNode;
use crate::sections::SectionType;

/// Between the line's last barline and its first courtesy sign, in staff spaces.
const LEAD: f64 = 0.8;

/// Marks a sign as a courtesy, not the change itself.
pub(super) const COURTESY: &str = "courtesy";

/// What changes after a line, and the room its signs take.
#[derive(Debug, Default)]
pub(super) struct Courtesy {
    /// The key it is in and the one it goes to, in fifths.
    key: Option<(i8, i8)>,
    meter: Option<(u8, u8)>,
    key_width: f64,
    meter_width: f64,
    pub(super) width: f64,
}

impl Courtesy {
    /// What the bar after `bars`, a line of section `section`, changes. The
    /// bar after a section's last is the next drawn section's first.
    pub(super) fn after(chart: &Chart, section: usize, bars: &[usize], folds: bool, spatium: f64) -> Self {
        if !chart.settings.courtesy_signs() {
            return Self::default();
        }
        let drawn = |index: usize| {
            let section = chart.sections.get(index)?;
            let staves = !section.section.section_type.is_compact() && !matches!(section.section.section_type, SectionType::End);
            (staves && !(folds && section.folded)).then(|| section.measures())
        };
        let Some((last, own)) = bars.last().copied().zip(drawn(section)) else {
            return Self::default();
        };
        let next = if last + 1 < own.len() {
            Some((section, last + 1))
        } else {
            (section + 1..chart.sections.len())
                .find(|&index| drawn(index).is_some_and(|bars| !bars.is_empty()))
                .map(|index| (index, 0))
        };
        let Some((next_section, next)) = next else {
            return Self::default();
        };
        let meter_of = |section, bar: usize| drawn(section).and_then(|bars| bars.get(bar)).map(|bar| bar.time_signature);
        let meter = meter_of(next_section, next).filter(|meter| meter_of(section, last) != Some(*meter));
        let (from, to) = (
            prevailing_fifths_at(chart, section, last),
            prevailing_fifths_at(chart, next_section, next),
        );
        let key = (from != to).then_some((from, to));
        let (_, _, meter_width, _) = calculate_prefix_width(spatium, false, false, 0, meter.is_some());
        let meter_width = meter_width + meter.map_or(0.0, |(num, den)| wider_than_one_digit(num, den) * spatium);
        let key_width = key.map_or(0.0, |(from, to)| {
            calculate_prefix_width(spatium, false, true, to, false).1 + naturals_width(from, to, spatium)
        });
        let signs = key_width + meter_width;
        Self {
            key,
            meter,
            key_width,
            meter_width,
            width: if signs > 0.0 { LEAD * spatium + signs } else { 0.0 },
        }
    }

    /// Its signs after the barline at `x`.
    pub(super) fn draw(
        &self,
        x: f64,
        staff_y: f64,
        spatium: f64,
        clef: ClefType,
        page: Option<u32>,
        id_counter: &mut u64,
        ctx: &LayoutContext<'_>,
    ) -> Vec<SceneNode> {
        let signs = render_system_prefix(
            &PrefixRenderContext {
                x: x + LEAD * spatium,
                staff_y,
                spatium,
                include_clef: false,
                clef_type: clef,
                include_key_sig: self.key.is_some(),
                include_time_sig: self.meter.is_some(),
                key_signature: self.key.map_or(0, |(_, to)| to),
                key_sig_color: None,
                prev_key_signature: self.key.map(|(from, _)| from),
                time_signature: self.meter.unwrap_or((4, 4)),
                clef_width: 0.0,
                key_sig_width: self.key_width,
                time_sig_width: self.meter_width,
                page_number: page,
            },
            *id_counter,
            ctx,
        );
        *id_counter = signs.next_id;
        signs
            .nodes
            .into_iter()
            .map(|mut node| {
                node.metadata.insert(COURTESY.to_owned(), "true".to_owned());
                node
            })
            .collect()
    }
}
