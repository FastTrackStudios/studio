//! Chart module with text parsing support.

use std::collections::HashMap;

pub(crate) use chord_chart::chart::*;

pub struct ChartParser<'a> {
    chart: &'a mut Chart,
    aliases: HashMap<String, String>,
    melody_octave_memory: Option<u8>,
    /// Chart-wide default duration set by a top-level `\Duration` directive
    /// (before any section). Each section starts from this default unless it
    /// overrides with its own `\Duration`. `None` means no global default.
    default_duration: Option<String>,
    /// Chart-wide chord progression set by a top-level `\progression` line.
    ///
    /// The fallback for a section that names no chords and has nothing to
    /// recall. Kept as the source text rather than as measures: the key in
    /// force at the section decides how scale-degree chords resolve, so it is
    /// parsed where it is used, not where it is written.
    default_progression: Option<String>,
    /// Running tally of the chart's notation system, accumulated from chord
    /// lines as they're parsed. Used as the fallback scope (after the current
    /// line) when resolving an ambiguous `b<digit>` root — see
    /// `resolve_notation_system`.
    chart_letter_votes: u32,
    chart_degree_votes: u32,
    /// The last measure the current section has so far, published before each
    /// chord line.
    ///
    /// A line is parsed on its own, so `%` and `.` — both of which mean "the
    /// thing before this" — have nothing to reach for when they open one. A
    /// four-bar row is an editing convenience, not a musical boundary, and a
    /// `%` at the start of the second row means the last bar of the first.
    carried_measure: Option<chord_chart::chart::types::Measure>,
    /// That bar and those before it, as many as a sign for several bars
    /// (`%%`) can stand for.
    carried_bars: Vec<chord_chart::chart::types::Measure>,
    /// Bars already written by earlier lines of the section currently being
    /// parsed. `parse_section_measures` refreshes this before each chord line
    /// so positions computed inside a single-line parse (e.g. key changes)
    /// are section-relative, not line-relative.
    section_bars_before: i32,
    /// The section lines bars were read from, by the id a bar's provisional
    /// span carries (`TextSpan::column`, line 0) until
    /// `assign_measure_source_spans` places it in the document.
    line_texts: Vec<String>,
    /// Reading one bar of a line that holds a `<< … >>` block: a `.` there
    /// repeats the chord of the bar before it in the line.
    in_parallel_part: bool,
    /// The marks of a chord line that had nothing else on it: the next line's.
    loose_marks: Option<chord_chart::chart::types::Measure>,
    /// Reading one cell of a line that is read a bar at a time.
    in_cell: bool,
    /// A cell of the line read was no bar, or several: its bars aren't its cells.
    uneven_cells: bool,
    /// How many bars the chart's repeated lines (`x4`) have made so far.
    repeated_bars: usize,
    /// How many blocks, one in another, the line read now is in.
    blocks_deep: usize,
    /// The words of the chord line being read that are no music, skipped.
    skipped: Vec<String>,
    /// Every line with skipped words, as written, in reading order.
    unread: Vec<Unread>,
}

/// A line of the chart with words that don't read, left off the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unread {
    pub line: String,
    pub words: Vec<String>,
}

impl<'a> ChartParser<'a> {
    pub fn new(chart: &'a mut Chart) -> Self {
        Self {
            chart,
            aliases: HashMap::new(),
            melody_octave_memory: None,
            default_duration: None,
            default_progression: None,
            chart_letter_votes: 0,
            chart_degree_votes: 0,
            carried_measure: None,
            carried_bars: Vec::new(),
            section_bars_before: 0,
            line_texts: Vec::new(),
            in_parallel_part: false,
            loose_marks: None,
            in_cell: false,
            uneven_cells: false,
            repeated_bars: 0,
            blocks_deep: 0,
            skipped: Vec::new(),
            unread: Vec::new(),
        }
    }
}

impl<'a> std::ops::Deref for ChartParser<'a> {
    type Target = Chart;

    fn deref(&self) -> &Self::Target {
        self.chart
    }
}

impl<'a> std::ops::DerefMut for ChartParser<'a> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.chart
    }
}

pub fn parse_chart(input: &str) -> Result<Chart, String> {
    parse_telling(input).map(|(chart, _)| chart)
}

/// [`parse_chart`], and what of the text isn't on its page.
pub(crate) fn parse_telling(input: &str) -> Result<(Chart, Vec<Unread>), String> {
    let mut chart = Chart::new();
    let unread = {
        let mut parser = ChartParser::new(&mut chart);
        parser.parse(input)?;
        parser.unread
    };
    Ok((chart, unread))
}

/// Parse a `.kf` document (potentially multi-block) and return the resulting
/// `Chart` plus the raw `KfDocument`.
///
/// Block layout:
/// - **`--- keyflow ---`** holds rhythm + section structure (the timing source
///   of truth). Parsed via [`parse_chart`].
/// - **`--- chordpro ---`** (optional, can appear multiple times) holds
///   ChordPro 6.07 lyrics + chord-over-lyric placement. Parsed via
///   [`crate::chordpro::parse`] and merged into the chart by
///   [`parser::merge_chordpro_into_chart`]: top-level metadata flows
///   into `Chart::metadata` (without overwriting fields the keyflow block
///   already supplied), and lyric blocks under environments like
///   `{start_of_verse}` / `{soc}` attach as `Track::lyrics` on matching
///   keyflow sections by `SectionType` in source order.
///
/// If the document has no delimiters, the entire content is parsed as a
/// single keyflow block.
pub fn parse_document(input: &str) -> Result<(Chart, chord_chart::document::KfDocument), String> {
    let doc = parser::parse_kf_document(input)?;

    // Find the keyflow block content to parse.
    let keyflow_content = if doc.is_plain_keyflow() {
        doc.blocks[0].content.clone()
    } else {
        doc.find_block("keyflow").map(|b| b.content.clone()).unwrap_or_default()
    };

    let mut chart = parse_chart(&keyflow_content)?;

    // Merge every `--- chordpro ---` block into the chart. Multiple
    // chordpro blocks are supported as parallel lyric layers (e.g.
    // translations, singers, or parts) over the same keyflow rhythm chart.
    for block in &doc.blocks {
        if matches!(block.kind, chord_chart::document::KfBlockKind::ChordPro) {
            // Best-effort: parse failures are surfaced but don't abort
            // the keyflow parse. Live-editor consumers see a chart with
            // diagnostics instead of an empty document.
            if let Ok(kc) = crate::chordpro::parse(&block.content) {
                let _ = parser::merge_chordpro_into_chart(&mut chart, &kc);
            }
        }
    }

    Ok((chart, doc))
}

pub mod exporter;
pub mod parser;
mod shared;

pub(crate) use shared::read_telling;
pub use shared::{read_chart, read_document};
