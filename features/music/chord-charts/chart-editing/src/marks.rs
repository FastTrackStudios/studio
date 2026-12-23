//! A bar's marks done to the chart's text, as Keyflow writes them:
//!
//! - before the bar's chords, in its own text: an ending `[1]`, a road sign
//!   over it `^"D.S. al Coda"`, a tempo `->120`, a meter `T3/4` (`!T3/4`
//!   this bar only), a break `\break` or `\pageBreak`;
//! - around it: `|:` before it, `:|` (`:|x3`) after it;
//! - a line before it: `dyn mf` (a bar sharing its line is put on a line
//!   of its own first: a line break ends a bar, so the bars stay as they are).
//!
//! Whatever is written, the bars must be the bars they were: an edit that
//! would add or lose one is refused.

use chart::{BarMark, ChartRefusal, Navigation, Starts};
use chord_chart::Chart;
use chord_chart::chart::LayoutBreak;
use keyflow_lang::text::breaks::{self, parse_break};
use keyflow_lang::text::chart::read_chart;

use crate::page::drawn_bars;

/// `text` with bar `bar` marked with `mark`, or the mark of its kind taken
/// off (`on` false).
pub(crate) fn set_bar_mark(text: &str, chart: &Chart, bar: u32, mark: &BarMark, on: bool) -> Result<String, ChartRefusal> {
    let bars = drawn_bars(chart);
    let (start, end) = span(text, chart, bar)?;
    let edited = match mark {
        BarMark::Dynamic { level } => dynamic(text, start, on.then_some(level.as_str())).ok_or_else(|| ChartRefusal::CannotEdit {
            bar,
            why: "its line is played again (`x2`): put the bar on a line of its own first".to_owned(),
        })?,
        BarMark::RepeatStart => repeat_start(text, start, on),
        BarMark::RepeatEnd { times } => repeat_end(text, end, on.then_some(*times)),
        BarMark::Tempo { .. } | BarMark::Meter { .. } | BarMark::Ending { .. } | BarMark::Navigation { .. } | BarMark::Break { .. } => {
            prefix(text, start, end, mark, on)
        }
    };
    let after = read_chart(&edited).map_err(ChartRefusal::does_not_read)?;
    if drawn_bars(&after).len() != bars.len() {
        return Err(ChartRefusal::CannotEdit {
            bar,
            why: "written there, it would change how the bars are counted".to_owned(),
        });
    }
    Ok(edited)
}

/// The marks bar `bar` of `text` has, in the order a palette offers them.
/// None when the text doesn't read or has no such bar.
#[must_use]
pub fn bar_marks(text: &str, bar: u32) -> Vec<BarMark> {
    let Ok(chart) = read_chart(text) else { return Vec::new() };
    let Ok((start, end)) = span(text, &chart, bar) else {
        return Vec::new();
    };
    // A long rest's marks lead into its first bar; a repeat ends after its last.
    let run = drawn_bars(&chart).get(bar.wrapping_sub(1) as usize).and_then(|measure| measure.rest_run);
    let (first, last) = run.map_or((true, true), |run| (run.is_first(), run.is_last()));
    let mut marks: Vec<BarMark> = dynamic_lines(text, start)
        .into_iter()
        .map(|(_, level)| BarMark::Dynamic { level })
        .collect();
    marks.extend(leading(&text[start..end]).into_iter().filter_map(|(_, token)| read_prefix(token)));
    if repeat_start_at(text, start).is_some() {
        marks.push(BarMark::RepeatStart);
    }
    if !first {
        marks.clear();
    }
    if last && let Some((_, times)) = repeat_end_at(text, end) {
        marks.push(BarMark::RepeatEnd { times });
    }
    marks
}

/// Bar `bar`'s own text (byte range): its chords and what's written before
/// them, not the repeat signs around it.
fn span(text: &str, chart: &Chart, bar: u32) -> Result<(usize, usize), ChartRefusal> {
    let bars = drawn_bars(chart);
    let measure = bars.get(bar.wrapping_sub(1) as usize).ok_or(ChartRefusal::NoSuchBar { bar })?;
    let span = measure.source_span.as_ref().ok_or_else(|| ChartRefusal::CannotEdit {
        bar,
        why: measure.read_only.clone().unwrap_or_else(|| "it has no text of its own".to_owned()),
    })?;
    let start = span.start.min(text.len());
    Ok((start, (span.start + span.len).min(text.len())))
}

/// Where the line holding byte `at` starts.
fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |n| n + 1)
}

/// The `dyn` lines right above the line bar text `start` opens (byte
/// range of each, its newline included, and its level), when the bar is
/// the first on its line.
fn dynamic_lines(text: &str, start: usize) -> Vec<((usize, usize), String)> {
    let line = line_start(text, start);
    let lead = text[line..start].trim();
    if !(lead.is_empty() || lead == "|:") {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut end = line;
    while end > 0 {
        let begin = line_start(text, end - 1);
        let Some(level) = text[begin..end].trim().strip_prefix("dyn ") else {
            break;
        };
        found.push(((begin, end), level.trim().to_owned()));
        end = begin;
    }
    found.reverse();
    found
}

/// None when the bar would have to leave a line played again (`x2`).
fn dynamic(text: &str, start: usize, level: Option<&str>) -> Option<String> {
    let line = line_start(text, start);
    let lead = &text[line..start];
    let first_on_line = matches!(lead.trim(), "" | "|:");
    if first_on_line {
        let mut out = text.to_owned();
        let lines = dynamic_lines(text, start);
        // Its own line goes in where the bar's line starts, the old ones out.
        if let Some(level) = level {
            out.insert_str(line, &format!("dyn {level}\n"));
        }
        for ((a, b), _) in lines.into_iter().rev() {
            out.replace_range(a..b, "");
        }
        return Some(out);
    }
    let Some(level) = level else { return Some(text.to_owned()) };
    let line_end = text[start..].find('\n').map_or(text.len(), |n| start + n);
    if played_again(&text[line..line_end]) {
        return None;
    }
    // The bar onto a line of its own, its `|:` with it; a plain barline
    // before it isn't needed once the line breaks there.
    let before = lead.trim_end();
    let split = if before.ends_with("|:") { line + before.len() - 2 } else { start };
    let kept = text[..split].trim_end();
    let kept = kept.strip_suffix(" |").unwrap_or(kept);
    Some(format!("{kept}\ndyn {level}\n{}", &text[split..]))
}

/// Whether a line ends with `x2` (`x3`…): its bars played again.
fn played_again(line: &str) -> bool {
    let last = line.split_whitespace().next_back().unwrap_or_default();
    !last.starts_with(":|")
        && last
            .strip_prefix('x')
            .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

/// Where a `|:` right before bar text `start` is (its byte range, with the
/// space after it).
fn repeat_start_at(text: &str, start: usize) -> Option<(usize, usize)> {
    let before = text[..start].trim_end_matches([' ', '\t']);
    before.ends_with("|:").then(|| (before.len() - 2, start))
}

/// Whether something is written on the line before byte `at`.
fn written_before(text: &str, at: usize) -> bool {
    !text[line_start(text, at)..at].trim().is_empty()
}

/// Whether something is written on the line after byte `at`.
fn written_after(text: &str, at: usize) -> bool {
    !text[at..].split('\n').next().unwrap_or_default().trim().is_empty()
}

/// A repeat sign is a barline: it takes the place of the plain `|` beside
/// the bar, and gives it back when it goes.
fn repeat_start(text: &str, start: usize, on: bool) -> String {
    match (repeat_start_at(text, start), on) {
        (Some(_), true) | (None, false) => text.to_owned(),
        (None, true) => {
            let before = text[..start].trim_end_matches([' ', '\t']);
            match before.strip_suffix('|').filter(|rest| !rest.ends_with(':')) {
                Some(rest) => format!("{rest}|: {}", &text[start..]),
                None => format!("{}|: {}", &text[..start], &text[start..]),
            }
        }
        (Some((a, b)), false) => {
            let barline = if written_before(text, a) { "| " } else { "" };
            format!("{}{barline}{}", &text[..a], &text[b..])
        }
    }
}

/// Where a `:|` (`:|x3`) right after bar text `end` is (its byte range,
/// with the spaces before it) and how many times it plays.
fn repeat_end_at(text: &str, end: usize) -> Option<((usize, usize), u8)> {
    let after = &text[end..];
    let gap = after.len() - after.trim_start_matches([' ', '\t']).len();
    let sign = after[gap..].strip_prefix(":|")?;
    let digits = sign.strip_prefix('x').map_or("", |rest| {
        let n = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
        &rest[..n]
    });
    let times = digits.parse().unwrap_or(2);
    let len = gap + 2 + if digits.is_empty() { 0 } else { 1 + digits.len() };
    Some(((end, end + len), times))
}

fn repeat_end(text: &str, end: usize, times: Option<u8>) -> String {
    let sign = times.map(|times| if times == 2 { ":|".to_owned() } else { format!(":|x{times}") });
    match (repeat_end_at(text, end), sign) {
        (None, None) => text.to_owned(),
        (Some(((a, b), _)), sign) => {
            let with = match sign {
                Some(sign) => format!(" {sign}"),
                None if written_after(text, b) => " |".to_owned(),
                None => String::new(),
            };
            format!("{}{with}{}", &text[..a], &text[b..])
        }
        (None, Some(sign)) => {
            let after = &text[end..];
            let gap = after.len() - after.trim_start_matches([' ', '\t']).len();
            let plain = after[gap..].starts_with('|') && !after[gap..].starts_with("|:");
            let taken = if plain { gap + 1 } else { 0 };
            format!("{} {sign}{}", &text[..end], &text[end + taken..])
        }
    }
}

/// The tokens written before a bar's first chord (byte range in `bar`, and
/// the token): what a bar's text opens with that isn't music (its marks,
/// a key, a cue), a quoted one whole.
fn leading(bar: &str) -> Vec<((usize, usize), &str)> {
    let mut out = Vec::new();
    let mut at = 0;
    loop {
        let rest = &bar[at..];
        let skipped = rest.len() - rest.trim_start().len();
        let from = at + skipped;
        let rest = &bar[from..];
        if rest.is_empty() {
            break;
        }
        let len = match rest.strip_prefix('^').unwrap_or(rest).strip_prefix('"') {
            Some(quoted) => match quoted.find('"') {
                Some(close) => rest.len() - quoted.len() + close + 1,
                None => break,
            },
            None => rest.find(char::is_whitespace).unwrap_or(rest.len()),
        };
        let token = &rest[..len];
        if !(read_prefix(token).is_some() || token.starts_with('"') || token.starts_with("^\"") || is_key_token(token)) {
            break;
        }
        out.push(((from, from + len), token));
        at = from + len;
    }
    out
}

/// A key token (`#A`, `bBb`).
fn is_key_token(word: &str) -> bool {
    let mut chars = word.chars();
    matches!(chars.next(), Some('#' | 'b')) && chart::is_key(chars.as_str())
}

/// The mark a bar's leading token writes, if it's one of those written
/// in the bar's text.
fn read_prefix(token: &str) -> Option<BarMark> {
    if let Some(inner) = token.strip_prefix('[').and_then(|t| t.strip_suffix(']')) {
        // `[1]`, `[1:2]` (two bars of it), `[1,2]` (both times: its first).
        let numbers = inner.split_once(':').map_or(inner, |(numbers, _)| numbers);
        let number = numbers.split(',').next()?.trim().parse().ok()?;
        return Some(BarMark::Ending { number });
    }
    if let Some(starts) = parse_break(token) {
        let starts = match starts {
            LayoutBreak::Line => Starts::Line,
            LayoutBreak::Page => Starts::Page,
        };
        return Some(BarMark::Break { starts });
    }
    if let Some(words) = token.strip_prefix("^\"").and_then(|t| t.strip_suffix('"')) {
        return Navigation::from_words(words).map(|sign| BarMark::Navigation { sign });
    }
    if let Some(bpm) = token.strip_prefix("->") {
        return bpm.trim_end_matches("bpm").parse().ok().map(|bpm| BarMark::Tempo { bpm });
    }
    let once = token.starts_with("!T");
    let meter = token.strip_prefix('!').unwrap_or(token).strip_prefix('T')?;
    let (numerator, denominator) = meter.split_once('/')?;
    Some(BarMark::Meter {
        numerator: numerator.parse().ok()?,
        denominator: denominator.parse().ok()?,
        once,
    })
}

/// How `mark` is written in a bar's text.
fn token(mark: &BarMark) -> String {
    match mark {
        BarMark::Ending { number } => format!("[{number}]"),
        BarMark::Navigation { sign } => format!("^\"{}\"", sign.words()),
        BarMark::Break { starts: Starts::Line } => breaks::written(LayoutBreak::Line).to_owned(),
        BarMark::Break { starts: Starts::Page } => breaks::written(LayoutBreak::Page).to_owned(),
        BarMark::Tempo { bpm } => format!("->{bpm}"),
        BarMark::Meter {
            numerator,
            denominator,
            once,
        } => format!("{}T{numerator}/{denominator}", if *once { "!" } else { "" }),
        BarMark::Dynamic { .. } | BarMark::RepeatStart | BarMark::RepeatEnd { .. } => unreachable!("written around the bar, not in it"),
    }
}

/// Whether two marks are of one kind (a bar has one of each).
fn same_kind(a: &BarMark, b: &BarMark) -> bool {
    core::mem::discriminant(a) == core::mem::discriminant(b)
}

fn prefix(text: &str, start: usize, end: usize, mark: &BarMark, on: bool) -> String {
    let bar = &text[start..end];
    let mut written = bar.to_owned();
    // Its own kind's token out (the last first, so the ranges hold).
    for ((a, b), token) in leading(bar).into_iter().rev() {
        if read_prefix(token).is_some_and(|old| same_kind(&old, mark)) {
            let b = b + (bar.len() - b - bar[b..].trim_start().len());
            written.replace_range(a..b, "");
        }
    }
    if on {
        written = format!("{} {}", token(mark), written.trim_start());
    }
    format!("{}{}{}", &text[..start], written, &text[end..])
}
