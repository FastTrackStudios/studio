//! The lyric lane: a section's timed `[lyrics]` words, engraved as one line
//! of text under each system, every word under the bar and beat it is sung
//! on.
//!
//! The words come from a timed lyric track (`@<bar>:<beat> words`, see
//! `LyricLine::parse_timed`). Over written notes a syllable is centred
//! under its note, a held one starting at the note's edge; over slashes a
//! word starts at its beat. A beat is a place, not a promise of room: words
//! too wide for their beats move apart, each as little as it can, so a busy
//! bar reads as a run of words instead of a pile. Nothing here reaches into the measure loop — the caller hands over a
//! system's geometry once its other below-staff text is placed, and the
//! whole row is autoplaced below that text as one unit, so the words share
//! a baseline.

use kurbo::Point;
use peniko::Color;

use crate::chart::track::TrackType;
use crate::chart::types::ChartSection;
use crate::engraver::layout::text_metrics::TextFontMetrics;
use crate::engraver::scene::id::{ElementType, SemanticId};
use crate::engraver::scene::node::{SceneNode, metadata_keys};
use crate::engraver::scene::paint::PaintCommand;
use crate::engraver::style::{MStyle, Sid};

use super::notation_renderer::{self, MeasureSkyline};
use super::spanners::{LaidBar, LineSpan};

/// Where the row starts before autoplace moves it clear of cues.
const LYRIC_BASELINE_BELOW_STAFF_SP: f64 = 3.0;

fn lyric_color() -> Color {
    Color::from_rgba8(0x22, 0x22, 0x22, 0xFF)
}

/// A system's geometry, as the measure loop left it.
pub(super) struct LyricSystem<'a> {
    pub section: &'a ChartSection,
    /// The bars on it, where they stand.
    pub bars: &'a [LaidBar],
    pub span: LineSpan,
    /// The theme: `Sid::LyricsFontFace` / `LyricsFontSize` / `LyricsFontStyle`.
    pub style: &'a MStyle,
}

/// The lyric face the theme asks for.
struct LyricFont {
    family: String,
    size: f64,
    italic: bool,
}

impl LyricFont {
    fn from_style(style: &MStyle, spatium: f64) -> Self {
        let family = match style.string(Sid::LyricsFontFace) {
            "" => "FreeSans".to_string(),
            f => f.to_string(),
        };
        let size_sp = match style.real(Sid::LyricsFontSize) as f64 {
            s if s > 0.0 => s,
            _ => 2.0,
        };
        Self {
            family,
            size: spatium * size_sp,
            italic: style.font_style(Sid::LyricsFontStyle).italic,
        }
    }

    fn text(&self, text: &str, at: Point, color: Color) -> PaintCommand {
        if self.italic {
            PaintCommand::text_italic(text, &self.family, self.size, at, color)
        } else {
            PaintCommand::text(text, &self.family, self.size, at, color)
        }
    }

    /// Metrics for this face: FreeSans (upright or oblique) is measured
    /// from its own outlines; any other family falls back to `chart`, the
    /// chart's text font.
    fn metrics(&self, chart: &TextFontMetrics) -> TextFontMetrics {
        use std::sync::{Arc, OnceLock};
        // layout:allow(static) metrics of an embedded font, read once and never changed
        static OBLIQUE: OnceLock<TextFontMetrics> = OnceLock::new();
        if self.family != "FreeSans" {
            return chart.clone();
        }
        if self.italic {
            OBLIQUE
                .get_or_init(|| TextFontMetrics::new(Arc::new(crate::engraver::fonts::bundle::FREESANS_OBLIQUE_FONT_BYTES.to_vec())))
                .clone()
        } else {
            upright().clone()
        }
    }
}

/// FreeSans upright, the page's words' face, measured from its own outlines.
pub(crate) fn upright() -> &'static TextFontMetrics {
    // layout:allow(static) metrics of an embedded font, read once and never changed
    static UPRIGHT: std::sync::OnceLock<TextFontMetrics> = std::sync::OnceLock::new();
    UPRIGHT.get_or_init(|| TextFontMetrics::new(std::sync::Arc::new(crate::engraver::fonts::bundle::FREESANS_FONT_BYTES.to_vec())))
}

/// A word of a line of lyrics as drawn, in the line's own space: what lights
/// as it is sung.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SungWord {
    /// Which of its section's lines of lyrics it is on, from 0 (a repeat's
    /// passes sing them in turn).
    pub line: usize,
    /// Where its beat is across the page: in the bar it is sung in, though
    /// the word may start before the bar does.
    pub sung_x: f64,
    /// Its beat in the bar, from 0.
    pub beat: f64,
    /// Whether it is held on past the next bar line until another word.
    pub held: bool,
    /// Its box: left, top, right, bottom.
    pub at: [f64; 4],
}

/// One syllable to draw, with where its beat is.
#[derive(Debug, Clone, PartialEq, Default)]
struct Placed {
    text: String,
    /// Where its beat is.
    target_x: f64,
    /// Its beat in its bar, from 0.
    beat: f64,
    /// The head it is sung on is there, this wide: the word goes under its
    /// middle. None over slashes, where a word starts at its beat.
    head: Option<f64>,
    /// Finishes the hyphenated word before it (the `ceive` of `re-ceive`).
    glued: bool,
    /// The word goes on in the next syllable.
    hyphen_after: bool,
    /// Held: a melisma line runs from its end to the next syllable.
    extender_after: bool,
}

/// A system's slice of one lyric line.
#[derive(Debug, Default)]
struct Row {
    words: Vec<Placed>,
    /// A syllable held over from the previous system: the line opens with
    /// an extender.
    leading_extender: bool,
}

/// Is this syllable an extender (`_`, `____`) rather than a word?
fn is_extender(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c == '_')
}

/// Does any timed lyric word fall in these bars? The caller uses this to
/// hold the band under the staff open.
pub fn system_has_lyrics(section: &ChartSection, measure_indices: &[usize]) -> bool {
    timed_lines(section).any(|line| line.syllables.iter().any(|s| measure_indices.contains(&s.measure_index)))
}

/// How many rows of timed words these bars have under them.
pub(super) fn lyric_rows(section: &ChartSection, measure_indices: &[usize]) -> usize {
    timed_lines(section)
        .filter(|line| line.syllables.iter().any(|s| measure_indices.contains(&s.measure_index)))
        .count()
}

/// The least a row's words are drawn at, of their size, before the line
/// gives up bars to make room for them.
const LEAST_WORD_SCALE: f64 = 0.75;

/// How wide the words of each bar are, packed tight, for each of a
/// section's lines of lyrics.
pub(super) struct WordWidths(Vec<std::collections::HashMap<usize, f64>>);

impl WordWidths {
    pub(super) fn of(section: &ChartSection, style: &MStyle, spatium: f64, chart_font: impl FnOnce() -> TextFontMetrics) -> Self {
        if timed_lines(section).next().is_none() {
            return Self(Vec::new());
        }
        let font = LyricFont::from_style(style, spatium);
        let text = font.metrics(&chart_font());
        let metrics = Metrics::of(&text, font.size, spatium);
        let line_widths = |line: &crate::chart::lyrics::LyricLine| {
            let mut bars = std::collections::HashMap::new();
            for syllable in line.syllables.iter().filter(|s| !is_extender(&s.text)) {
                let after = if syllable.hyphen_after {
                    metrics.hyphen + 2.0 * metrics.pad
                } else {
                    metrics.space
                };
                *bars.entry(syllable.measure_index).or_insert(0.0) += text.horizontal_advance(&syllable.text, font.size) + after;
            }
            bars
        };
        Self(timed_lines(section).map(line_widths).collect())
    }

    /// Whether every line of words fits under `bars` in `room`, drawn no
    /// smaller than words may be.
    pub(super) fn fit(&self, bars: &[usize], room: f64) -> bool {
        self.under(bars) * LEAST_WORD_SCALE <= room
    }

    /// The room the widest line of words under `bars` takes at its size.
    pub(super) fn under(&self, bars: &[usize]) -> f64 {
        let width = |line: &std::collections::HashMap<usize, f64>| bars.iter().filter_map(|bar| line.get(bar)).sum::<f64>();
        self.0.iter().map(width).fold(0.0, f64::max)
    }
}

fn timed_lines(section: &ChartSection) -> impl Iterator<Item = &crate::chart::lyrics::LyricLine> + '_ {
    section
        .tracks
        .iter()
        .filter(|t| t.track_type == TrackType::Lyrics)
        .filter_map(|t| t.lyrics.as_ref())
        .filter(|l| l.timed)
}

/// Engrave the system's lyric rows (one per timed lyric track). Each row is
/// a line of its own across the whole system, below every cue row: a row
/// that only stepped around the cues it touched would interleave words with
/// the cues beside them, and read as neither.
pub(super) fn place_system_lyrics(
    skyline: &mut MeasureSkyline,
    system: &LyricSystem<'_>,
    text_metrics: &TextFontMetrics,
    id_counter: &mut u64,
) -> Vec<SceneNode> {
    let LineSpan {
        start_x: left_edge,
        staff_y,
        spatium,
    } = system.span;
    let Some(right_edge) = system.bars.last().map(|bar| bar.x + bar.width) else {
        return Vec::new();
    };
    let font = LyricFont::from_style(system.style, spatium);
    let text_metrics = &font.metrics(text_metrics);
    let first_baseline = staff_y + spatium * (4.0 + LYRIC_BASELINE_BELOW_STAFF_SP);

    let mut nodes = Vec::new();
    for (nth, line) in timed_lines(system.section).enumerate() {
        let row = place_row(line, system);
        if row.words.is_empty() && !row.leading_extender {
            continue;
        }
        let at_size = |size: f64| -> (Metrics, Vec<f64>) {
            let widths = row.words.iter().map(|p| text_metrics.horizontal_advance(&p.text, size));
            (Metrics::of(text_metrics, size, spatium), widths.collect())
        };
        // Words that don't fit the line at their size are drawn smaller.
        let (metrics, widths) = at_size(font.size);
        let scale = ((right_edge - left_edge) / packed_width(&row.words, &widths, &metrics)).min(1.0);
        let font = LyricFont {
            size: font.size * scale,
            family: font.family.clone(),
            ..font
        };
        let font_size = font.size;
        let (metrics, widths) = if scale < 1.0 { at_size(font_size) } else { (metrics, widths) };
        let Some(baseline) = reserve_row(skyline, spatium, first_baseline, font_size, left_edge, right_edge) else {
            continue;
        };
        let xs = flow(&row.words, &widths, &metrics, left_edge, right_edge);
        let marks = connectors(&row, &xs, &widths, &metrics, left_edge, right_edge);

        let color = lyric_color();
        let mut paints: Vec<PaintCommand> = row
            .words
            .iter()
            .zip(&xs)
            .map(|(p, &x)| font.text(&p.text, Point::new(x, baseline), color))
            .collect();
        for mark in marks {
            paints.push(match mark {
                Mark::Hyphen(x) => font.text("-", Point::new(x, baseline), color),
                Mark::Extender(x0, x1) => {
                    let y = baseline + spatium * 0.15;
                    PaintCommand::line(Point::new(x0, y), Point::new(x1, y), color, spatium * 0.12)
                }
            });
        }
        let mut node = SceneNode::leaf(SemanticId::new(ElementType::Lyrics, *id_counter), paints);
        node.set_element_type("lyric_lane");
        let words = row.words.iter().zip(&xs).zip(&widths).map(|((word, x), width)| SungWord {
            line: nth,
            sung_x: word.target_x,
            beat: word.beat,
            held: word.extender_after || word.hyphen_after,
            at: [*x, baseline - font_size * 0.8, x + width, baseline + font_size * 0.25],
        });
        node.set_json_metadata(metadata_keys::SUNG, &words.collect::<Vec<_>>());
        *id_counter += 1;
        nodes.push(node);
    }
    nodes
}

/// Claim a full-width band for one lyric row below everything already under
/// the staff, and return its baseline. The band — not the words — goes into
/// the skyline, so a second row lands below the first.
fn reserve_row(skyline: &mut MeasureSkyline, spatium: f64, baseline: f64, font_size: f64, left_edge: f64, right_edge: f64) -> Option<f64> {
    let band = kurbo::Rect::new(left_edge, baseline - font_size * 0.8, right_edge, baseline + font_size * 0.25);
    let probe = SceneNode::leaf(
        SemanticId::new(ElementType::Lyrics, 0),
        vec![PaintCommand::filled_rect(band, Color::TRANSPARENT)],
    );
    let placed = notation_renderer::autoplace_node(skyline, probe, false, spatium)?;
    let moved = notation_renderer::scene_ink_bounds(&placed, kurbo::Affine::IDENTITY)?;
    Some(baseline + (moved.y0 - band.y0))
}

/// The syllables of `line` that fall in this system, at their beats.
fn place_row(line: &crate::chart::lyrics::LyricLine, system: &LyricSystem<'_>) -> Row {
    let mut row = Row::default();
    let mut prev_hyphen = false;
    for syl in &line.syllables {
        let glued = prev_hyphen;
        let in_system = system.bars.iter().find(|bar| bar.measure_idx == syl.measure_index);
        if is_extender(&syl.text) {
            if in_system.is_some() {
                match row.words.last_mut() {
                    Some(last) => last.extender_after = true,
                    None => row.leading_extender = true,
                }
            }
            continue;
        }
        prev_hyphen = syl.hyphen_after;
        let Some(bar) = in_system else {
            continue;
        };
        row.words.push(Placed {
            text: syl.text.clone(),
            target_x: bar.x_at_beat(f64::from(syl.beat)),
            beat: f64::from(syl.beat),
            head: bar.notes.then_some(1.2 * system.span.spatium),
            glued,
            hyphen_after: syl.hyphen_after,
            extender_after: false,
        });
    }
    row
}

/// Widths the flow needs besides the words'.
struct Metrics {
    /// Between two words.
    space: f64,
    /// A hyphen's advance.
    hyphen: f64,
    /// Clear space either side of a hyphen or an extender.
    pad: f64,
}

impl Metrics {
    fn of(text: &TextFontMetrics, font_size: f64, spatium: f64) -> Self {
        // The clear space goes down with words drawn smaller.
        Self {
            space: text.horizontal_advance(" ", font_size).max(font_size * 0.3),
            hyphen: text.horizontal_advance("-", font_size),
            pad: spatium.min(font_size * 0.5) * 0.35,
        }
    }

    /// The least gap before word `p`: room for a hyphen inside a word,
    /// a space between words.
    fn gap_before(&self, p: &Placed) -> f64 {
        if p.glued { self.hyphen + 2.0 * self.pad } else { self.space }
    }
}

/// How wide the row is with its words packed tight, a hyphen it ends on
/// included.
fn packed_width(placed: &[Placed], widths: &[f64], m: &Metrics) -> f64 {
    let gaps: f64 = placed.iter().skip(1).map(|p| m.gap_before(p)).sum();
    let trailing = placed.last().filter(|p| p.hyphen_after).map_or(0.0, |_| m.hyphen + m.pad);
    (widths.iter().sum::<f64>() + gaps + trailing).max(1.0)
}

/// Left edges for each word: where it is sung when it fits. Where words are
/// too wide for their beats, those under notes spread from there as evenly
/// as keeps them apart, and those over slashes (or with no beat of their
/// own) run on after the word before. Then inside the system's edges. Words
/// never overlap and never reorder.
fn flow(placed: &[Placed], widths: &[f64], m: &Metrics, left_edge: f64, right_edge: f64) -> Vec<f64> {
    // Each word's distance from the first when all are packed tight: the
    // words can only spread from that, so less it, their places only grow.
    let mut packed = Vec::with_capacity(placed.len());
    let mut from_first = 0.0;
    for (i, p) in placed.iter().enumerate() {
        if i > 0 {
            from_first += widths[i - 1] + m.gap_before(p);
        }
        packed.push(from_first);
    }
    // Words that would run into each other move as one block, to the mean of
    // where they want to be.
    let mut blocks: Vec<(f64, usize, usize)> = Vec::new();
    let mut beat_before = f64::NEG_INFINITY;
    for ((p, w), offset) in placed.iter().zip(widths).zip(&packed) {
        let wanted = match p.head {
            Some(head) if !p.extender_after => p.target_x + (head - w) / 2.0,
            _ => p.target_x,
        };
        // Only a word on a note of its own has a say in where its block goes.
        let own = p.head.is_some() && p.target_x > beat_before;
        beat_before = p.target_x;
        let (mut at, mut says, mut words) = (wanted - offset, usize::from(own), 1);
        while let Some((before, n, count)) = blocks.pop_if(|(before, _, _)| *before > at) {
            let n = n.max(usize::from(says == 0));
            at = (at * says as f64 + before * n as f64) / (says + n) as f64;
            says += n;
            words += count;
        }
        blocks.push((at, says, words));
    }
    // A word may hang a little left of the first bar, under the signatures;
    // a trailing hyphen stays inside the right edge.
    let first = left_edge - 1.5 * m.space;
    let trailing = placed.last().filter(|p| p.hyphen_after).map_or(0.0, |_| m.hyphen + m.pad);
    let row = packed.last().zip(widths.last()).map_or(0.0, |(at, w)| at + w);
    let last = (right_edge - trailing - row).max(first);
    blocks
        .into_iter()
        .flat_map(|(at, _, words)| std::iter::repeat_n(at.clamp(first, last), words))
        .zip(packed)
        .map(|(at, offset)| at + offset)
        .collect()
}

/// A mark between syllables.
#[derive(Debug, Clone, PartialEq)]
enum Mark {
    /// A hyphen with its left edge here.
    Hyphen(f64),
    /// A melisma line from x0 to x1.
    Extender(f64, f64),
}

/// Hyphens centred in the gap between the syllables of a word (or after
/// the last syllable when the word goes on in the next system), and
/// melisma lines from a held syllable to the next one.
fn connectors(row: &Row, xs: &[f64], widths: &[f64], m: &Metrics, left_edge: f64, right_edge: f64) -> Vec<Mark> {
    let mut marks = Vec::new();
    let min_line = m.space;
    if row.leading_extender {
        let end = xs.first().map_or(right_edge, |&x| x - m.pad);
        if end - left_edge >= min_line {
            marks.push(Mark::Extender(left_edge, end));
        }
    }
    for (i, p) in row.words.iter().enumerate() {
        let end = xs[i] + widths[i];
        let next = xs.get(i + 1).copied();
        if p.hyphen_after {
            match next {
                Some(nx) if row.words[i + 1].glued => {
                    marks.push(Mark::Hyphen((end + nx - m.hyphen) / 2.0));
                }
                Some(_) => {}
                None => marks.push(Mark::Hyphen(end + m.pad * 0.5)),
            }
        }
        if p.extender_after {
            let from = end + m.pad;
            let to = next.map_or(right_edge, |nx| nx - m.pad);
            if to - from >= min_line {
                marks.push(Mark::Extender(from, to));
            }
        }
    }
    marks
}

#[cfg(test)]
mod tests {
    use super::*;

    const M: Metrics = Metrics {
        space: 5.0,
        hyphen: 4.0,
        pad: 1.0,
    };

    fn word(text: &str, target_x: f64) -> Placed {
        Placed {
            text: text.into(),
            target_x,
            ..Placed::default()
        }
    }

    #[test]
    fn a_word_sits_on_its_beat_when_there_is_room() {
        let placed = [word("Joy", 10.0), word("world", 60.0)];
        assert_eq!(flow(&placed, &[20.0, 30.0], &M, 0.0, 500.0), vec![10.0, 60.0]);
    }

    #[test]
    fn crowded_words_run_on_instead_of_overlapping() {
        let placed = [word("Joy", 10.0), word("to", 12.0), word("the", 14.0)];
        let xs = flow(&placed, &[20.0, 10.0, 15.0], &M, 0.0, 500.0);
        assert_eq!(xs, vec![10.0, 35.0, 50.0]);
    }

    #[test]
    fn the_row_stays_inside_the_system() {
        let placed = [word("one", 80.0), word("two", 90.0)];
        let xs = flow(&placed, &[10.0, 10.0], &M, 0.0, 100.0);
        assert!(xs[1] + 10.0 <= 100.0);
        assert!(xs[0] + 10.0 + 5.0 <= xs[1]);
    }

    fn heaven(second_x: f64) -> Row {
        let mut heav = word("heav", 10.0);
        heav.hyphen_after = true;
        let mut en = word("en", second_x);
        en.glued = true;
        Row {
            words: vec![heav, en],
            leading_extender: false,
        }
    }

    #[test]
    fn a_hyphen_sits_centred_between_the_syllables_of_a_word() {
        let row = heaven(60.0);
        let widths = [20.0, 10.0];
        let xs = flow(&row.words, &widths, &M, 0.0, 500.0);
        assert_eq!(xs, vec![10.0, 60.0]);
        let marks = connectors(&row, &xs, &widths, &M, 0.0, 500.0);
        // Gap 30..60, hyphen 4 wide: left edge at 43.
        assert_eq!(marks, vec![Mark::Hyphen(43.0)]);
        assert!(row.words.iter().all(|p| !p.text.ends_with('-')));
    }

    #[test]
    fn syllables_on_the_same_place_keep_room_for_their_hyphen() {
        let row = heaven(10.0);
        let widths = [20.0, 10.0];
        let xs = flow(&row.words, &widths, &M, 0.0, 500.0);
        assert_eq!(xs[1], 30.0 + 4.0 + 2.0);
    }

    #[test]
    fn a_word_broken_at_the_system_end_keeps_its_hyphen() {
        let mut row = heaven(60.0);
        row.words.pop();
        let marks = connectors(&row, &[10.0], &[20.0], &M, 0.0, 500.0);
        assert_eq!(marks, vec![Mark::Hyphen(30.5)]);
    }

    #[test]
    fn a_held_syllable_draws_a_line_to_the_next_one() {
        let mut night = word("night", 10.0);
        night.extender_after = true;
        let row = Row {
            words: vec![night, word("Ho", 100.0)],
            leading_extender: false,
        };
        let marks = connectors(&row, &[10.0, 100.0], &[25.0, 10.0], &M, 0.0, 500.0);
        assert_eq!(marks, vec![Mark::Extender(36.0, 99.0)]);
    }

    #[test]
    fn a_held_syllable_at_the_system_end_runs_to_the_edge() {
        let mut night = word("night", 10.0);
        night.extender_after = true;
        let row = Row {
            words: vec![night],
            leading_extender: false,
        };
        let marks = connectors(&row, &[10.0], &[25.0], &M, 0.0, 200.0);
        assert_eq!(marks, vec![Mark::Extender(36.0, 200.0)]);
    }

    #[test]
    fn a_syllable_is_centred_under_its_note_and_a_held_one_starts_at_it() {
        let mut syllable = word("slow", 50.0);
        syllable.head = Some(10.0);
        assert_eq!(flow(&[syllable.clone()], &[30.0], &M, 0.0, 500.0), vec![40.0]);
        syllable.extender_after = true;
        assert_eq!(flow(&[syllable], &[30.0], &M, 0.0, 500.0), vec![50.0]);
    }

    #[test]
    fn crowded_syllables_share_the_move_apart() {
        let mut placed = [word("through", 100.0), word("strength", 130.0)];
        for syllable in &mut placed {
            syllable.head = Some(10.0);
        }
        // Wanted 85 and 115: twenty-five short of room for 50 and a space.
        assert_eq!(flow(&placed, &[40.0, 40.0], &M, 0.0, 500.0), vec![77.5, 122.5]);
    }
}
