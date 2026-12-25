//! Bars taken out of the chart's text and put into it, one or many: their
//! lines (or their part of a line of several bars), their section's bar
//! count, and what counts bars beside them (lyric lanes, hairpins, endings,
//! repeat signs, a long rest, a `%`).
//!
//! What began in a bar taken out and is still in force after it (a key, a
//! meter, a tempo) begins on the bar after it instead. A repeat closes up
//! round the bars left in it. The text made is read back and every bar that
//! stays is held against what it was ([`kept`]): a bar that would change
//! refuses the edit, with why.

use std::ops::Range;

use chart::{BarMark, BarRange, ChartRefusal, Feel, Swell};
use chord_chart::chart::RepeatMark;
use chord_chart::chart::notations::{BarlineStyle, HairpinKind};
use chord_chart::chart::road_signs::{RoadSign, Until};
use chord_chart::time::Tempo;
use chord_chart::{Chart, Measure};
use keyflow_lang::edit::commit::music;
use keyflow_lang::edit::notes::mend_after_bars;
use keyflow_lang::edit::{ChordBar, long_rests, replays};
use keyflow_lang::text::chart::parser::bar_cells;
use keyflow_lang::text::chart::read_chart;
use keyflow_lang::text::rests::parse_rest_run;

use crate::marks::{PICKUP, bar_marks, leading, line_start, lines_above, read_prefix, repeat_end_at, set_bar_mark, span};
use crate::page::{drawn, drawn_bars, words_by_bar};
use crate::text::{block, change_lane, drop_bars, header, is_key_token, lanes, recount, set_key, shift, splice};

/// `text` without bars `from` to `to` (page numbers, both out). A section
/// with no bar left goes with them.
///
/// # Errors
///
/// [`ChartRefusal`]: a bar isn't there, none would be left, or one that
/// stays would change.
pub(crate) fn remove(text: &str, from: u32, to: u32) -> Result<String, ChartRefusal> {
    let chart = read(text)?;
    let before = drawn_bars(&chart);
    let (from, to) = (from.min(to), from.max(to));
    let (first, last) = (index(&before, from)?, index(&before, to)?);
    if first == 0 && last + 1 == before.len() {
        return Err(cannot(from, "a chart keeps at least one bar"));
    }
    let runs = in_sections(&chart, first..last + 1);
    // A pickup is in no section played again.
    let lead_in = before[first..=last].iter().all(|bar| bar.pickup.is_some());
    let text = &if lead_in {
        text.to_owned()
    } else {
        on_their_own(text, &chart, Touched::Taken(first..last + 1))?
    };
    let now = read(text)?;
    if !lead_in {
        played_elsewhere(&now, first..last + 1)?;
        for run in runs.iter().filter(|run| !run.whole) {
            its_own(&now, run.bars.clone())?;
        }
    }
    let taken = to - from + 1;

    let (mut text, rests) = rests_apart(text, [(from, from.wrapping_sub(1)), (to, to + 1)])?;
    text = sign_written_out(&text, from, to)?;
    text = apart(&text, from.wrapping_sub(1))?;
    text = apart(&text, to)?;
    for run in runs.into_iter().rev() {
        text = if run.whole {
            without_section(&text, run.section)?
        } else {
            without_bars(&text, run.section, run.bars)?
        };
    }
    text = in_force_again(&text, from, &Force::at(&chart, last + 1))?;
    if let Some(rests) = rests {
        let now = |at: usize| at - (at.min(last + 1) - at.min(first));
        text = joined(&text, now(rests.start)..now(rests.end), from)?;
    }
    kept(&chart, &*read(&text)?, from, |bar| {
        if bar < first {
            Some(bar)
        } else {
            (bar > last).then(|| bar - taken as usize)
        }
    })?;
    loose_ends_off(text, &before[first.saturating_sub(1)..before.len().min(last + 2)], from)
}

/// Where bars are put.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum At {
    /// Before this bar, in its section.
    Before(u32),
    /// After this bar, in its section.
    After(u32),
}

/// `text` with `typed` (bars between `|`, as Keyflow writes them; blank: one
/// empty bar) put in at `at`, the bars after moving along.
///
/// # Errors
///
/// [`ChartRefusal`]: a bar isn't there, `typed` isn't whole bars, or a bar
/// that was there would change.
pub(crate) fn insert(text: &str, at: At, typed: &str) -> Result<String, ChartRefusal> {
    let chart = read(text)?;
    let before = drawn_bars(&chart);
    let (bar, after) = match at {
        At::Before(bar) => (bar, false),
        At::After(bar) => (bar, true),
    };
    let anchor = index(&before, bar)?;
    // Where the bars go: the first of them will be this one, from 0.
    let place = if after { anchor + 1 } else { anchor };
    let (section, in_section) = section_of(&chart, anchor);
    let lead_in = is_pickup(typed);
    let text = &if lead_in {
        text.to_owned()
    } else {
        on_their_own(text, &chart, Touched::Before { place, section })?
    };
    let now = read(text)?;
    if !lead_in {
        its_own(&now, bars_of(&now, section))?;
    }
    if drawn_bars(&now)
        .get(place)
        .is_some_and(|measure| !after && measure.plays_back.is_some())
    {
        return Err(cannot(bar, LINE_AGAIN));
    }
    let cells = match typed.trim() {
        "" => vec![
            ChordBar::empty(meter_at(text, &chart, anchor, after))
                .to_text()
                .map_err(|why| cannot(bar, why))?,
        ],
        typed => cells_of(typed, bar)?,
    };
    let added: usize = cells.iter().map(|cell| bars_in(cell)).sum();
    let counted = added - cells.iter().filter(|cell| is_pickup(cell)).count();

    let next = u32::try_from(place + 1).unwrap_or(u32::MAX);
    let (mut text, rests) = rests_apart(text, [(next.saturating_sub(1), next), (next, next.saturating_sub(1))])?;
    if before.get(place).is_some_and(|measure| measure.simile) {
        text = set_bar_mark(&text, &*read(&text)?, next, &BarMark::RepeatBar, false)?;
    }
    text = dot_written_out(&text, &drawn_bars(&*read(&text)?), place);
    text = apart(&text, next - 1)?;
    let of_section = bars_of(&chart, section);
    text = spans_moved(&text, of_section.clone(), place..place, added as i64)?;

    let now = read(&text)?;
    let (start, end) = header(&text, &now, section)?;
    let mut edits = vec![((start, end), recount(&text[start..end], counted as i64))];
    let position = in_section + usize::from(after);
    for lane in lanes(&text, block(&text, &now, section)?) {
        edits.push((
            lane,
            change_lane(&text[lane.0..lane.1], |lines| shift(lines, position, added as i64)),
        ));
    }
    edits.push(put_in(&text, &drawn_bars(&now), anchor, after, &cells)?);
    text = splice(&text, edits);

    let count = drawn_bars(&*read(&text)?).len();
    if count != before.len() + added {
        return Err(cannot(bar, "what is put in there isn't whole bars"));
    }
    text = in_force_again(&text, next + u32::try_from(added).unwrap_or(0), &Force::at(&chart, place))?;
    if let Some(rests) = rests {
        text = joined(&text, rests.start..rests.end + added, bar)?;
    }
    kept(&chart, &*read(&text)?, bar, |bar| Some(if bar < place { bar } else { bar + added }))?;
    loose_ends_off(text, &before[place.saturating_sub(1)..before.len().min(place + 1)], bar)
}

/// `text` with no half of a tie or a slur left that went to or from a bar
/// beside the edit (`around` it, as they were).
fn loose_ends_off(text: String, around: &[&Measure], bar: u32) -> Result<String, ChartRefusal> {
    if around.iter().all(|measure| measure.melodies.is_empty()) {
        return Ok(text);
    }
    mend_after_bars(&text).map_err(|why| cannot(bar, why))
}

pub(crate) fn read(text: &str) -> Result<std::sync::Arc<Chart>, ChartRefusal> {
    read_chart(text).map_err(ChartRefusal::does_not_read)
}

pub(crate) fn cannot(bar: u32, why: impl Into<String>) -> ChartRefusal {
    ChartRefusal::CannotEdit { bar, why: why.into() }
}

pub(crate) fn number(index: usize) -> u32 {
    u32::try_from(index + 1).unwrap_or(u32::MAX)
}

/// Page bar `bar`'s place among the drawn bars, from 0.
pub(crate) fn index(bars: &[&Measure], bar: u32) -> Result<usize, ChartRefusal> {
    let at = bar.wrapping_sub(1) as usize;
    if at < bars.len() {
        Ok(at)
    } else {
        Err(ChartRefusal::NoSuchBar { bar })
    }
}

/// Bars typed between `|`, one a cell. An ending copied with its bar isn't
/// one where it's put, so its number stays behind.
fn cells_of(typed: &str, bar: u32) -> Result<Vec<String>, ChartRefusal> {
    if typed.contains("|:") || typed.contains(":|") {
        return Err(cannot(
            bar,
            "repeat signs can't be put in with bars: put the bars in, then the signs",
        ));
    }
    let cells: Vec<String> = bar_cells(typed)
        .into_iter()
        .map(|(at, len)| {
            let mut cell = typed[at..at + len].to_owned();
            for ((from, to), token) in leading(&typed[at..at + len]).into_iter().rev() {
                if matches!(read_prefix(token), Some(BarMark::Ending { .. })) {
                    cell.replace_range(from..to, "");
                }
            }
            cell.trim().to_owned()
        })
        .filter(|cell| !cell.is_empty())
        .collect();
    if cells.is_empty() {
        Err(ChartRefusal::NothingToWrite)
    } else {
        Ok(cells)
    }
}

/// How many bars `ChartAction::InsertBars` puts in with `typed`.
#[must_use]
pub fn bars_put(typed: &str) -> u32 {
    let bars: usize = bar_cells(typed).into_iter().map(|(at, len)| bars_in(&typed[at..at + len])).sum();
    u32::try_from(bars.max(1)).unwrap_or(u32::MAX)
}

/// Whether a bar's text is a pickup's, which isn't counted.
fn is_pickup(cell: &str) -> bool {
    leading(cell).iter().any(|(_, token)| *token == PICKUP)
}

/// How many bars a cell is: a long rest's, else one.
fn bars_in(cell: &str) -> usize {
    cell.split_whitespace().next_back().and_then(parse_rest_run).unwrap_or(1)
}

/// The meter of an empty bar put before or after bar `anchor`: the one in
/// force there, not one that begins with that bar or is that bar's alone.
pub(crate) fn meter_at(text: &str, chart: &Chart, anchor: usize, after: bool) -> (u8, u8) {
    let bars = drawn_bars(chart);
    if bars[anchor].pickup.is_some() {
        return bars[anchor].drawn_meter();
    }
    let marked = |once_only: bool| {
        span(text, chart, number(anchor)).is_ok_and(|(start, end)| {
            leading(&text[start..end])
                .iter()
                .any(|(_, token)| matches!(read_prefix(token), Some(BarMark::Meter { once, .. }) if once || !once_only))
        })
    };
    if !marked(after) {
        return meter(bars[anchor]);
    }
    match anchor.checked_sub(1) {
        Some(before) => meter(bars[before]),
        None => chart
            .initial_time_signature
            .map_or((4, 4), |ts| (ts.numerator as u8, ts.denominator as u8)),
    }
}

fn meter(measure: &Measure) -> (u8, u8) {
    if measure.time_signature.0 == 0 {
        (4, 4)
    } else {
        measure.time_signature
    }
}

/// `text` with section `section` (from 1) written again after itself.
///
/// # Errors
///
/// [`ChartRefusal`]: it isn't there, or a bar beside it would change.
pub fn section_again(text: &str, section: u32) -> Result<String, ChartRefusal> {
    let chart = read(text)?;
    let drawn: Vec<usize> = (0..chart.sections.len()).filter(|at| drawn(&chart.sections[*at])).collect();
    let at = section
        .checked_sub(1)
        .and_then(|n| drawn.get(n as usize))
        .copied()
        .ok_or(ChartRefusal::NoSuchSection { section })?;
    let bars = bars_of(&chart, at);
    let (start, end) = block(text, &chart, at)?;
    let own = text[start..end].trim_end();
    if chart.sections[at].source_span.is_none() || bars.is_empty() {
        return Err(cannot(number(bars.start), "it's under no section's name: name its section first"));
    }
    let copied = format!(
        "{}\n\n{own}\n{}",
        &text[..start + own.len()],
        text[start + own.len()..].strip_prefix('\n').unwrap_or_default()
    );
    let copied = in_force_again(&copied, number(bars.end), &Force::at(&chart, bars.start))?;
    let after = read(&copied)?;
    if drawn_bars(&after).len() != drawn_bars(&chart).len() + bars.len() {
        return Err(cannot(number(bars.start), "it would not be counted the same written twice"));
    }
    kept(&chart, &after, number(bars.start), |bar| {
        Some(if bar < bars.end { bar } else { bar + bars.len() })
    })?;
    Ok(copied)
}

/// Bars taken out of one section: all of it, or some.
struct Run {
    /// Its index among the chart's sections.
    section: usize,
    /// Among the drawn bars, from 0.
    bars: Range<usize>,
    whole: bool,
}

/// The drawn bars of section `section` of `chart`, from 0.
pub(crate) fn bars_of(chart: &Chart, section: usize) -> Range<usize> {
    let before: usize = chart.sections[..section]
        .iter()
        .filter(|s| drawn(s))
        .map(|s| s.measures().len())
        .sum();
    before..before + chart.sections[section].measures().len()
}

/// Drawn bar `bar`'s section (its index) and its place in it, from 0.
fn section_of(chart: &Chart, bar: usize) -> (usize, usize) {
    let mut found = (0, 0);
    for (section, _) in chart.sections.iter().enumerate().filter(|(_, section)| drawn(section)) {
        let bars = bars_of(chart, section);
        if bars.contains(&bar) {
            found = (section, bar - bars.start);
        }
    }
    found
}

fn in_sections(chart: &Chart, bars: Range<usize>) -> Vec<Run> {
    let sections = chart.sections.iter().enumerate().filter(|(_, section)| drawn(section));
    sections
        .filter_map(|(section, _)| {
            let own = bars_of(chart, section);
            let taken = own.start.max(bars.start)..own.end.min(bars.end);
            (!taken.is_empty()).then(|| Run {
                section,
                whole: taken == own,
                bars: taken,
            })
        })
        .collect()
}

const LINE_AGAIN: &str = "its line is played again (`x2`): write the line out first";

/// What an edit changes among the drawn bars, from 0.
pub(crate) enum Touched {
    /// These go.
    Taken(Range<usize>),
    /// New ones go before `place`, in section `section`.
    Before { place: usize, section: usize },
    /// These stay where they are and play something else.
    Changed(Range<usize>),
}

impl Touched {
    /// Whether bars played together (a line and its `x2`) come apart.
    fn parts(&self, bars: &Range<usize>) -> bool {
        match self {
            Touched::Taken(taken) | Touched::Changed(taken) => {
                let some = taken.start < bars.end && bars.start < taken.end;
                some && !(taken.start <= bars.start && bars.end <= taken.end)
            }
            Touched::Before { place, .. } => bars.start < *place && *place < bars.end,
        }
    }

    /// Each section changed: itself, the first bar in it that is, and
    /// whether all of it goes.
    fn sections(&self, chart: &Chart) -> Vec<(usize, usize, bool)> {
        match self {
            Touched::Taken(taken) | Touched::Changed(taken) => in_sections(chart, taken.clone())
                .into_iter()
                .map(|run| (run.section, run.bars.start, run.whole))
                .collect(),
            Touched::Before { place, section } => vec![(*section, *place, false)],
        }
    }
}

/// `text` with what the edit would change elsewhere written out first: a
/// section that plays a changed one again by its name (or is changed
/// itself) gets the bars it plays, a line played again (`x2`) only in part
/// changed is written as often as it is played. Every bar plays as it did;
/// what can't be written out so is left as it was.
pub(crate) fn on_their_own(text: &str, chart: &Chart, touched: Touched) -> Result<String, ChartRefusal> {
    let plays = replays(chart);
    let measures = drawn_bars(chart);
    // The bar a section that is a name alone plays first.
    let recalls = |section: usize| {
        let bars = bars_of(chart, section);
        let first = measures.get(bars.start).filter(|_| !bars.is_empty())?;
        first.replays.and(plays[bars.start])
    };
    let changed = touched.sections(chart);
    let mut out = text.to_owned();
    let drawn_sections = (0..chart.sections.len()).filter(|at| drawn(&chart.sections[*at]));
    for section in drawn_sections.rev() {
        let Some(home) = recalls(section) else { continue };
        let own = bars_of(chart, section);
        let source = section_of(chart, home).0;
        let mine = changed.iter().find(|(at, ..)| *at == section);
        let needs = match mine {
            // Only a bar that would play something other than the one it
            // plays again.
            _ if let Touched::Changed(bars) = &touched => own
                .clone()
                .any(|bar| plays[bar].is_some_and(|home| bars.contains(&bar) != bars.contains(&home))),
            Some((_, _, whole)) => !whole,
            None => changed.iter().any(|&(at, from, whole)| {
                let theirs = bars_of(chart, at);
                let (first_read, moved_from) = match recalls(at) {
                    Some(home) => (section_of(chart, home).0, home + (from - theirs.start)),
                    None => (at, from),
                };
                let ends = bars_of(chart, first_read).end;
                let played = |bar: usize| bar >= moved_from || bar + 1 == ends;
                at < section
                    && first_read == source
                    && !(whole && recalls(at).is_some())
                    && own.clone().any(|bar| plays[bar].is_some_and(played))
            }),
        };
        if needs && let Some(written) = section_written_out(&out, section, source)? {
            out = written;
        }
    }
    while let Some(written) = line_written_out(&out, &touched)? {
        out = written;
    }
    if out == text {
        return Ok(out);
    }
    let after = read(&out)?;
    let as_it_was = drawn_bars(&after).len() == measures.len() && kept(chart, &after, 1, Some).is_ok();
    Ok(if as_it_was { out } else { text.to_owned() })
}

/// `text` with the lines played again (`x2`) that `bars` (from 0) are only a
/// part of written as often as they are played, every bar playing as it did;
/// none when they are on no such line, or it can't be written so.
pub(crate) fn line_apart(text: &str, chart: &Chart, bars: Range<usize>) -> Result<Option<String>, ChartRefusal> {
    let touched = Touched::Changed(bars);
    let mut out: Option<String> = None;
    while let Some(written) = line_written_out(out.as_deref().unwrap_or(text), &touched)? {
        out = Some(written);
    }
    let Some(out) = out else { return Ok(None) };
    let after = read(&out)?;
    let as_it_was = drawn_bars(&after).len() == drawn_bars(chart).len() && kept(chart, &after, 1, Some).is_ok();
    Ok(as_it_was.then_some(out))
}

/// `edit` (its sections named or moved) done to `text` so that every bar
/// plays as it did: `order` says which section is where after it (from 0,
/// given them as they are).
///
/// - A section that is a name alone (`VS` again) plays an earlier one's
///   bars: the ones that would play others, or none, have them written out.
/// - The key, tempo, meter and swing in force on a section that has another
///   before it now are written on its first bar where they'd differ.
///
/// # Errors
///
/// [`ChartRefusal`]: `edit`'s, or a bar that would change all the same.
pub(crate) fn in_order(
    text: &str,
    order: impl Fn(Vec<usize>) -> Vec<usize>,
    edit: impl Fn(&str) -> Result<String, ChartRefusal>,
) -> Result<String, ChartRefusal> {
    let chart = read(text)?;
    let sections: Vec<usize> = (0..chart.sections.len()).filter(|at| drawn(&chart.sections[*at])).collect();
    let now: Vec<usize> = order((0..sections.len()).collect()).into_iter().map(|at| sections[at]).collect();
    let refused = match edit_in_order(text, &sections, &now, &edit) {
        Ok(done) => return Ok(done),
        Err(why) => why,
    };
    // One of them alone, else as many as it takes, the last first: what each
    // plays is still there to write.
    let again = recalling(&chart);
    let as_it_was = |written: &String| {
        read(written).is_ok_and(|after| drawn_bars(&after).len() == drawn_bars(&chart).len() && kept(&chart, &after, 1, Some).is_ok())
    };
    for &(section, source) in again.iter().rev() {
        if let Some(written) = section_written_out(text, section, source)?.filter(as_it_was)
            && let Ok(done) = edit_in_order(&written, &sections, &now, &edit)
        {
            return Ok(done);
        }
    }
    let mut text = text.to_owned();
    for (section, source) in again.into_iter().rev() {
        if let Some(written) = section_written_out(&text, section, source)?.filter(as_it_was) {
            text = written;
            if let Ok(done) = edit_in_order(&text, &sections, &now, &edit) {
                return Ok(done);
            }
        }
    }
    Err(refused)
}

/// `edit`, which changes the section holding `bar` (from 1), done so that the
/// other sections keep their chords: one that plays its bars again in another
/// key, by its name alone, would play them moved another way, and has them
/// written out then.
pub(crate) fn kept_elsewhere(
    text: &str,
    chart: &Chart,
    bar: u32,
    edit: impl Fn(&str) -> Result<String, ChartRefusal>,
) -> Result<String, ChartRefusal> {
    let done = edit(text)?;
    let had = drawn_bars(chart);
    let own = section_of(chart, index(&had, bar)?).0;
    let stays = |done: &str, section: usize| {
        let Ok(now) = read(done) else { return false };
        let now = drawn_bars(&now);
        now.len() == had.len() && bars_of(chart, section).all(|at| same_chords(had[at], now[at]))
    };
    let mut written = text.to_owned();
    for (section, source) in recalling(chart).into_iter().rev() {
        if section != own
            && !stays(&done, section)
            && let Some(out) = section_written_out(&written, section, source)?
        {
            written = out;
        }
    }
    let done = if written == text { done } else { edit(&written)? };
    match recalling(chart)
        .into_iter()
        .find(|(section, _)| *section != own && !stays(&done, *section))
    {
        Some((section, _)) => Err(cannot(
            bar,
            format!(
                "bar {} plays this section again in another key: write that section's bars out first",
                number(bars_of(chart, section).start)
            ),
        )),
        None => Ok(done),
    }
}

/// `text` with the words before a `|:` put after it (`"Segno" |: A`), where
/// they are in the bar's own text; none when there are none so.
pub(crate) fn words_inside(text: &str) -> Option<String> {
    if !text.contains("|:") {
        return None;
    }
    let mut out = String::with_capacity(text.len());
    let (mut cell, mut quoted) = (0, false);
    let mut moved = false;
    for (at, c) in text.char_indices() {
        quoted ^= c == '"';
        out.push(c);
        if c == '\n' {
            (cell, quoted) = (out.len(), false);
        } else if c == '|' && !quoted {
            let words = out[cell..out.len() - 1].trim().to_owned();
            let opens_line = cell == 0 || out[..cell].ends_with('\n');
            if opens_line && text[at..].starts_with("|:") && keyflow_lang::text::chart::parser::words_alone(&words) {
                // Its `:` comes next, then the words.
                let lead = out[cell..].len() - out[cell..].trim_start().len();
                out.truncate(cell + lead);
                out.push_str("|: ");
                out.push_str(&words);
                moved = true;
                cell = out.len();
                continue;
            }
            cell = out.len();
        } else if c == ':' && text[..at].ends_with('|') && out[..out.len() - 1].ends_with('"') {
            out.pop();
        }
    }
    let same = |out: &str| {
        let (had, now) = (read(text).ok()?, read(out).ok()?);
        Some(drawn_bars(&had).len() == drawn_bars(&now).len() && kept(&had, &now, 1, Some).is_ok())
    };
    (moved && same(&out) == Some(true)).then_some(out)
}

/// The sections that are a name alone, each with the one whose bars it plays.
fn recalling(chart: &Chart) -> Vec<(usize, usize)> {
    let (plays, measures) = (replays(chart), drawn_bars(chart));
    (0..chart.sections.len())
        .filter(|at| drawn(&chart.sections[*at]))
        .filter_map(|section| {
            let own = bars_of(chart, section);
            let first = measures.get(own.start).filter(|_| !own.is_empty())?;
            let home = first.replays.and(plays[own.start])?;
            Some((section, section_of(chart, home).0))
        })
        .collect()
}

fn edit_in_order(
    text: &str,
    sections: &[usize],
    now: &[usize],
    edit: &impl Fn(&str) -> Result<String, ChartRefusal>,
) -> Result<String, ChartRefusal> {
    let chart = read(text)?;
    let forces = Force::all(&chart);
    // Each section that follows another one than it did: its bars, and the
    // last bar now before it.
    let mut joins: Vec<(Range<usize>, Option<usize>)> = Vec::new();
    for (at, section) in now.iter().enumerate() {
        let last = at.checked_sub(1).map(|before| now[before]);
        let was = sections
            .iter()
            .position(|one| one == section)
            .and_then(|was| was.checked_sub(1))
            .map(|before| sections[before]);
        if last != was {
            joins.push((bars_of(&chart, *section), last.and_then(|last| bars_of(&chart, last).last())));
        }
    }
    // Its meter first: bars as long as another meter's wouldn't read.
    let mut ready = text.to_owned();
    for (bars, last) in &joins {
        let Some(first) = drawn_bars(&chart).get(bars.start).copied() else {
            continue;
        };
        let before = last.map_or_else(|| meter_at(text, &chart, 0, false), |last| meter_at(text, &chart, last, true));
        let own = bar_marks(text, number(bars.start));
        if meter(first) != before && !own.iter().any(|mark| matches!(mark, BarMark::Meter { .. })) {
            let (numerator, denominator) = meter(first);
            let mark = BarMark::Meter {
                numerator,
                denominator,
                once: false,
            };
            ready = set_bar_mark(&ready, &*read(&ready)?, number(bars.start), &mark, true)?;
        }
    }
    let mut out = edit(&ready)?;
    // Where each bar is after it.
    let mut place = vec![0; forces.len()];
    let mut at = 0;
    for section in now {
        for bar in bars_of(&chart, *section) {
            place[bar] = at;
            at += 1;
        }
    }
    if drawn_bars(&*read(&out)?).len() != forces.len() {
        return Err(cannot(1, "its sections would not have the same bars"));
    }
    for (bars, _) in &joins {
        if !bars.is_empty() {
            out = in_force_again(&out, number(place[bars.start]), &forces.get(bars.start).cloned())?;
        }
    }
    kept(
        &chart,
        &*read(&out)?,
        joins.first().map_or(1, |(bars, _)| number(bars.start)),
        |bar| place.get(bar).copied(),
    )?;
    Ok(out)
}

/// `text` with section `section`, a name alone, given the bars of section
/// `source` that it plays; none when it doesn't read so.
fn section_written_out(text: &str, section: usize, source: usize) -> Result<Option<String>, ChartRefusal> {
    let chart = read(text)?;
    let (own, theirs) = (bars_of(&chart, section), bars_of(&chart, source));
    let (_, mut from) = header(text, &chart, source)?;
    // The pickup before it is played once, before the first time.
    let bars = drawn_bars(&chart);
    let theirs = theirs.start + bars[theirs.clone()].iter().take_while(|bar| bar.pickup.is_some()).count()..theirs.end;
    if let Some(pickup) = theirs.start.checked_sub(1).and_then(|at| bars[at].source_span)
        && bars[theirs.start - 1].pickup.is_some()
    {
        from = (line_end(text, pickup.start) + 1).min(text.len());
    }
    let block = block(text, &chart, source)?;
    let to = lanes(text, block).first().map_or(block.1, |lane| lane.0);
    let mut body = text[from.min(to)..to].trim_end();
    // A comment after its bars is over the next section.
    while let Some((before, last)) = body.rsplit_once('\n')
        && last.trim_start().starts_with(';')
    {
        body = before.trim_end();
    }
    let (start, end) = header(text, &chart, section)?;
    let line = text[start..end].trim_end();
    // `INST 4 = VS`: whose bars it plays, now said by its own.
    let line = line.split_once(" = ").map_or(line, |(own, _)| own.trim_end());
    let more = theirs.len() as i64 - own.len() as i64;
    let mut line = recount(line, more);
    // A name with no count takes the first one's, which is about to change.
    if recount(&line, 1) == line {
        // Before its key, as a section's header has it.
        let name = line.split(' ').take_while(|word| !is_key_token(word)).collect::<Vec<_>>().join(" ");
        line = format!("{name} {}{}", theirs.len(), &line[name.len()..]);
    }
    let written = format!("{}{line}\n{body}\n{}", &text[..start], &text[end..]);
    let bars = own.start..own.start + theirs.len();
    let Some(written) = as_played(written, &chart, own.clone(), bars) else {
        return Ok(None);
    };
    Ok(match more {
        0 => Some(written),
        1.. => without_bars(&written, section, own.end..own.start + theirs.len()).ok(),
        _ => None,
    })
}

/// `written`, whose bars `bars` stand for bars `own` of `chart`, playing what
/// those do: in another key than the bars they are written as, moved to it.
/// None when it doesn't read.
fn as_played(written: String, chart: &Chart, own: Range<usize>, bars: Range<usize>) -> Option<String> {
    let had = drawn_bars(chart);
    let plays = |text: &str| {
        let now = read(text).ok()?;
        let now = drawn_bars(&now);
        Some(
            own.clone()
                .zip(bars.clone())
                .all(|(own, bar)| now.get(bar).is_some_and(|now| same_chords(had[own], now))),
        )
    };
    if plays(&written)? {
        return Some(written);
    }
    let range = BarRange {
        from: number(bars.start),
        to: number(bars.end.saturating_sub(1)),
    };
    let moved = (-5..=6).filter(|by| *by != 0).find_map(|by| {
        crate::transpose::transpose_chart(&written, by, Some(range))
            .ok()
            .filter(|text| plays(text) == Some(true))
    });
    Some(moved.unwrap_or(written))
}

/// Where the remark at the end of `line` starts, if it has one: not at the
/// `;` that sets the layers of a `<< C ; m{ … } >>` apart.
pub(crate) fn remark_start(line: &str) -> Option<usize> {
    let layers = |rest: &str| rest.contains("m{") || rest.contains(">>");
    chord_chart::syntax::comment_start(line).and_then(|at| {
        let Some(block) = line.rfind(">>").filter(|_| layers(&line[at..])) else {
            return (!line.contains("<<") && !layers(&line[at..])).then_some(at);
        };
        chord_chart::syntax::comment_start(&line[block..]).map(|at| block + at)
    })
}

/// `text` with the first line played again (`x2`) that `touched` takes
/// apart written as often as it is played; none when there is none.
fn line_written_out(text: &str, touched: &Touched) -> Result<Option<String>, ChartRefusal> {
    let chart = read(text)?;
    let measures = drawn_bars(&chart);
    let mut at = 0;
    while at < measures.len() {
        let Some(back) = measures[at].plays_back.filter(|back| *back > 0) else {
            at += 1;
            continue;
        };
        let start = at.saturating_sub(back);
        while measures
            .get(at)
            .is_some_and(|measure| measure.plays_back.is_some_and(|back| at - back < at && at - back >= start))
        {
            at += 1;
        }
        if !touched.parts(&(start..at)) {
            continue;
        }
        let Some(own) = measures[start].source_span else { return Ok(None) };
        let (from, end) = (line_start(text, own.start), line_end(text, own.start));
        let line = &text[from..end];
        let (music, comment) = line.split_at(remark_start(line).unwrap_or(line.len()));
        let again = music.trim_end().rsplit_once(' ').and_then(|(music, times)| {
            let times: usize = times.strip_prefix('x')?.parse().ok()?;
            Some((music.trim_end(), times))
        });
        let Some((music, times)) = again else { return Ok(None) };
        let mut out = format!("{music}{}{comment}", if comment.is_empty() { "" } else { " " });
        for _ in 1..times {
            out.push('\n');
            out.push_str(music);
        }
        return Ok(Some(format!("{}{out}{}", &text[..from], &text[end..])));
    }
    Ok(None)
}

/// Refused when a bar outside `bars` plays one of them again (a section
/// recalled by its name alone, a line's `x2`): there is no text to change
/// but the one both play.
fn played_elsewhere(chart: &Chart, bars: Range<usize>) -> Result<(), ChartRefusal> {
    let measures = drawn_bars(chart);
    let recalled = replays(chart);
    for (at, measure) in measures.iter().enumerate() {
        if let Some(home) = measure.plays_back.and_then(|back| at.checked_sub(back))
            && bars.contains(&at) != bars.contains(&home)
        {
            return Err(cannot(number(at), LINE_AGAIN));
        }
        if let Some(home) = recalled.get(at).copied().flatten()
            && bars.contains(&home)
            && !bars.contains(&at)
        {
            return Err(cannot(
                number(home),
                format!("bar {} plays it again: write that section's bars out first", number(at)),
            ));
        }
    }
    Ok(())
}

/// Refused when one of `bars` plays an earlier section's bar again: its
/// section has no bars of its own to change.
fn its_own(chart: &Chart, bars: Range<usize>) -> Result<(), ChartRefusal> {
    let (plays, measures) = (replays(chart), drawn_bars(chart));
    let mut own = bars;
    // A line's `x2` is its own line's.
    match own.find(|at| plays.get(*at).is_some_and(Option::is_some) && measures[*at].plays_back.is_none()) {
        Some(at) => Err(cannot(
            number(at),
            "its section plays an earlier one again: write its bars out first",
        )),
        None => Ok(()),
    }
}

/// The bars before the first drawn one (a count-in's), which the language
/// counts too.
fn counted_in(chart: &Chart) -> usize {
    chart
        .sections
        .iter()
        .take_while(|section| !drawn(section))
        .map(|section| section.measures().len())
        .sum()
}

/// A long rest that goes on past an edge of what's taken (`(bar, the bar
/// past it)`) written out, and the drawn bars written out so, to be made
/// one again after.
fn rests_apart(text: &str, edges: [(u32, u32); 2]) -> Result<(String, Option<Range<usize>>), ChartRefusal> {
    let mut text = text.to_owned();
    let mut out: Option<Range<usize>> = None;
    for (bar, beside) in edges {
        let chart = read(&text)?;
        let bars = drawn_bars(&chart);
        let run = |bar: u32| {
            let run = bars.get(bar.wrapping_sub(1) as usize)?.rest_run?;
            Some(bar as usize - 1 - run.index)
        };
        if run(bar).is_none() || run(bar) != run(beside) {
            continue;
        }
        let hidden = counted_in(&chart);
        let written = long_rests::written_out(&text, &chart, hidden + bar as usize - 1).map_err(|why| cannot(bar, why))?;
        if let Some((apart, rest)) = written {
            text = apart;
            let rest = rest.start - hidden..rest.end - hidden;
            out = Some(out.map_or(rest.clone(), |had| had.start.min(rest.start)..had.end.max(rest.end)));
        }
    }
    Ok((text, out))
}

/// The rests side by side among drawn bars `among` one long rest again.
fn joined(text: &str, among: Range<usize>, bar: u32) -> Result<String, ChartRefusal> {
    let hidden = counted_in(&*read(text)?);
    long_rests::joined(text, among.start + hidden..among.end + hidden).map_err(|why| cannot(bar, why))
}

/// The bar after `to` written out when it's a `%` of one of bars `from` to
/// `to`, or a `.` for their last chord: what it repeats goes.
pub(crate) fn sign_written_out(text: &str, from: u32, to: u32) -> Result<String, ChartRefusal> {
    let chart = read(text)?;
    let bars = drawn_bars(&chart);
    let sign = |bar: u32| bars.get(bar.wrapping_sub(1) as usize).is_some_and(|measure| measure.simile);
    let repeated = (1..=to).rev().find(|bar| !sign(*bar));
    if sign(to + 1) && repeated.is_some_and(|bar| bar >= from) {
        return set_bar_mark(text, &chart, to + 1, &BarMark::RepeatBar, false);
    }
    Ok(dot_written_out(text, &bars, to as usize))
}

/// `text` where bars `from` to `to` are written so that they can change and
/// the ones beside them not: no line, section or `%` plays both.
pub(crate) fn set_apart(text: &str, from: u32, to: u32) -> Result<String, ChartRefusal> {
    let chart = read(text)?;
    let changed = index(&drawn_bars(&chart), from)?..index(&drawn_bars(&chart), to)? + 1;
    let mut text = on_their_own(text, &chart, Touched::Changed(changed))?;
    if drawn_bars(&*read(&text)?)[from as usize - 1].simile {
        text = set_bar_mark(&text, &*read(&text)?, from, &BarMark::RepeatBar, false)?;
    }
    text = dot_written_out(&text, &drawn_bars(&*read(&text)?), from as usize - 1);
    text = sign_written_out(&text, from, to)?;
    text = apart(&text, from - 1)?;
    text = apart(&text, to)?;
    let after = read(&text)?;
    kept(&chart, &after, from, Some)?;
    Ok(text)
}

/// `text` with bar `at` (from 0), when it's a `.` alone, written as the
/// chord it plays again.
fn dot_written_out(text: &str, bars: &[&Measure], at: usize) -> String {
    let own = |at: usize| {
        let span = bars.get(at)?.source_span?;
        text.get(span.start..span.start + span.len)
    };
    let (Some("."), Some(span)) = (own(at), bars.get(at).and_then(|bar| bar.source_span)) else {
        return text.to_owned();
    };
    let chord = (0..at).rev().map(own).find(|cell| *cell != Some(".")).flatten();
    // More than one chord before it: the one it is has its own length.
    match chord.filter(|chord| !chord.contains(char::is_whitespace)) {
        Some(chord) => format!("{}{chord}{}", &text[..span.start], &text[span.start + 1..]),
        None => text.to_owned(),
    }
}

/// `text` with bar `bar` and the one after it written apart, when they are
/// written as one (`%2`, a chord pushed over the barline on a line with no
/// barlines): each on a line of its own.
pub(crate) fn apart(text: &str, bar: u32) -> Result<String, ChartRefusal> {
    let chart = read(text)?;
    let bars = drawn_bars(&chart);
    let at = |bar: u32| bars.get(bar.wrapping_sub(1) as usize).and_then(|measure| measure.source_span);
    let (Some(one), true) = (at(bar), at(bar).is_some() && at(bar) == at(bar + 1)) else {
        return Ok(text.to_owned());
    };
    if bars[bar as usize - 1].rest_run.is_some() {
        return Ok(text.to_owned());
    }
    let together: Vec<&&Measure> = bars.iter().filter(|measure| measure.source_span == Some(one)).collect();
    let own = &text[one.start..one.start + one.len];
    let parts: Option<Vec<&str>> = if own.trim_start().starts_with('%') {
        Some(vec!["%"; together.len()])
    } else {
        together
            .iter()
            .map(|measure| {
                measure
                    .own_part
                    .and_then(|part| own.get(part.start..part.start + part.len))
                    .map(str::trim)
                    .filter(|part| !part.is_empty())
            })
            .collect()
    };
    let refused = || {
        cannot(
            bar,
            format!("it's written together with bar {}: put a barline between them first", bar + 1),
        )
    };
    let out = format!(
        "{}{}{}",
        &text[..one.start],
        parts.ok_or_else(refused)?.join("\n"),
        &text[one.start + one.len..]
    );
    let after = read(&out)?;
    let after = drawn_bars(&after);
    if after.len() == bars.len() && bars.iter().zip(&after).all(|(a, b)| same(a, b, false)) {
        Ok(out)
    } else {
        Err(refused())
    }
}

/// A piece of the text that is a bar, or bars written as one (`R1*4`).
#[derive(Debug, Clone)]
pub(crate) struct Cell {
    pub(crate) bars: Range<usize>,
    pub(crate) start: usize,
    pub(crate) end: usize,
}

/// Every piece of the text that is a bar, in order; a bar with none of its
/// own (an `x2`'s second time) is in no cell.
pub(crate) fn cells(bars: &[&Measure]) -> Vec<Cell> {
    let mut out: Vec<Cell> = Vec::new();
    for (at, measure) in bars.iter().enumerate() {
        let Some(own) = measure.source_span else { continue };
        let (start, end) = (own.start, own.start + own.len);
        match out.last_mut() {
            Some(last) if last.start == start => last.bars.end = at + 1,
            _ => out.push(Cell {
                bars: at..at + 1,
                start,
                end,
            }),
        }
    }
    out
}

/// Where the line holding byte `at` ends, before its newline.
fn line_end(text: &str, at: usize) -> usize {
    text[at..].find('\n').map_or(text.len(), |n| at + n)
}

/// The top of the lines that are the first bar's on the line at `start`:
/// its dynamics, hairpins and instruments' cues.
fn top_of(text: &str, start: usize) -> usize {
    let line = line_start(text, start);
    lines_above(text, line).first().map_or(line, |((from, _), _)| *from)
}

/// `text` without section `section`: its header, its bars, its words. A
/// comment over the next section stays with it.
fn without_section(text: &str, section: usize) -> Result<String, ChartRefusal> {
    let chart = read(text)?;
    let (start, end) = block(text, &chart, section)?;
    // Bars under no header: what's written over the first of them too.
    let start = if chart.sections[section].source_span.is_some() {
        start
    } else {
        top_of(text, start)
    };
    let mut to = end;
    if end < text.len() {
        for line in text[start..end].split_inclusive('\n').rev() {
            if !(line.trim().is_empty() || line.trim_start().starts_with(';')) {
                break;
            }
            to -= line.len();
        }
        // The blank lines after it go; from a comment on, it's the next one's.
        while text[to..end].starts_with('\n') {
            to += 1;
        }
    }
    Ok(format!("{}{}", &text[..start], &text[to..]))
}

/// What the bars taken out of a section leave to the ones beside them.
#[derive(Default)]
struct Left {
    /// The end of a repeat begun before them: how often it's played.
    repeat_end: Option<u8>,
    /// The start of a repeat that ends after them.
    repeat_start: bool,
    /// An ending begun in them that goes on after them, as it's written.
    ending: Option<String>,
    /// The start of a system or a page.
    starts: Option<BarMark>,
}

/// `text` without `bars` (of section `section`, not all of it).
fn without_bars(text: &str, section: usize, bars: Range<usize>) -> Result<String, ChartRefusal> {
    let chart = read(text)?;
    let measures = drawn_bars(&chart);
    let own = bars_of(&chart, section);
    let left = left_by(text, &measures, bars.clone(), own.end);
    let ends_before = bars
        .start
        .checked_sub(1)
        .filter(|at| *at >= own.start)
        .is_some_and(|at| measures[at].end_repeat == RepeatMark::Backward);
    let broken = endings_missing(&measures[own.clone()]);
    let counted = |bars: Range<usize>| measures[bars].iter().filter(|bar| bar.pickup.is_none()).count();
    let gone = counted(bars.clone());
    if gone == counted(own.clone()) {
        return Err(cannot(number(bars.start), "the pickup before it leads into it: take that out too"));
    }
    let first = number(bars.start);

    let text = spans_moved(text, own.clone(), bars.clone(), -(bars.len() as i64))?;
    let now = read(&text)?;
    let measures = drawn_bars(&now);
    let all = cells(&measures);
    let taken = |cell: &Cell| bars.start <= cell.bars.start && cell.bars.end <= bars.end;
    let (start, end) = header(&text, &now, section)?;
    let mut edits = vec![((start, end), recount(&text[start..end], -(gone as i64)))];
    for lane in lanes(&text, block(&text, &now, section)?) {
        let (from, to) = (bars.start - own.start + 1, bars.end - own.start);
        edits.push((
            lane,
            change_lane(&text[lane.0..lane.1], |lines| {
                drop_bars(lines, from..=to);
                shift(lines, to, -(bars.len() as i64));
            }),
        ));
    }
    for line in all.chunk_by(|a, b| line_start(&text, a.start) == line_start(&text, b.start)) {
        let mut left = line.iter().filter(|cell| !taken(cell));
        // The last on its line, with no barline to end it (`D E |`).
        let ended = line
            .last()
            .is_some_and(|cell| text[cell.end..].trim_start_matches([' ', '\t']).starts_with(['|', ':']));
        if let (Some(cell), None) = (left.next(), left.next())
            && line.len() > 1
            && !ended
            && let Some(own) = crate::snippet::alone(&text[cell.start..cell.end], measures[cell.bars.start].time_signature)
        {
            edits.push(((cell.start, cell.end), own));
        }
        edits.extend(line_without(&text, line, &taken));
    }
    let mut text = splice(&text, edits);

    if let Some(times) = left.repeat_end.filter(|_| bars.start > own.start && !ends_before) {
        text = set_bar_mark(&text, &*read(&text)?, first - 1, &BarMark::RepeatEnd { times }, true)?;
    }
    if bars.end < own.end {
        if let Some(starts) = left.starts
            && drawn_bars(&*read(&text)?).get(bars.start).is_some_and(|bar| bar.starts.is_none())
        {
            text = set_bar_mark(&text, &*read(&text)?, first, &starts, true)?;
        }
        if left.repeat_start {
            text = set_bar_mark(&text, &*read(&text)?, first, &BarMark::RepeatStart, true)?;
        }
        if let Some(ending) = left.ending {
            let (start, _) = span(&text, &*read(&text)?, first)?;
            text.insert_str(start, &format!("{ending} "));
        }
    }
    let after = read(&text)?;
    let missing = endings_missing(&drawn_bars(&after)[own.start..own.end - bars.len()]);
    match missing.first() {
        Some(ending) if missing.len() > broken.len() => Err(cannot(
            first,
            format!("it would leave ending {ending} without the one before it: take that out too"),
        )),
        _ => Ok(text),
    }
}

/// The edits that take the cells `taken` out of the line `cells` are on.
fn line_without(text: &str, cells: &[Cell], taken: &impl Fn(&Cell) -> bool) -> Vec<((usize, usize), String)> {
    let mut edits = Vec::new();
    let (Some(first), Some(last)) = (cells.first(), cells.last()) else {
        return edits;
    };
    if !cells.iter().any(taken) {
        return edits;
    }
    let (line, end) = (
        line_start(text, first.start),
        line_end(text, last.start.max(last.end.saturating_sub(1))),
    );
    if cells.iter().all(taken) {
        let end = if end < text.len() { end + 1 } else { end };
        return vec![((top_of(text, first.start), end), String::new())];
    }
    if taken(first) {
        // What's written over the line is its first bar's.
        edits.push(((top_of(text, first.start), line), String::new()));
    }
    let mut at: usize = 0;
    for run in cells.chunk_by(|a, b| taken(a) == taken(b)) {
        let (before, after) = (at.checked_sub(1).map(|n| &cells[n]), cells.get(at + run.len()));
        at += run.len();
        if !taken(&run[0]) {
            continue;
        }
        let from = before.map_or(line, |cell| cell.end);
        let to = after.map_or(end, |cell| cell.start);
        let (own, next) = (&text[from..run[0].start], &text[run[run.len() - 1].end..to]);
        // The signs of the bars that stay: a repeat's end after the one
        // before, its start before the one after.
        let ends = before
            .and_then(|cell| repeat_end_at(text, cell.end))
            .map(|((from, to), _)| text[from..to].trim());
        let starts = next.contains("|:");
        let with = match (before, after) {
            (Some(_), Some(_)) => match (ends, starts) {
                (Some(ends), true) => format!(" {ends} |: "),
                (Some(ends), false) => format!(" {ends} "),
                (None, true) => " |: ".to_owned(),
                (None, false) if own.contains('|') || next.contains('|') => " | ".to_owned(),
                // A line told apart by its bars' lengths alone.
                (None, false) => "\n".to_owned(),
            },
            (None, _) => {
                let barline = own.trim_start().starts_with('|') && !own.trim_start().starts_with("|:");
                format!("{}{}", if barline { "| " } else { "" }, if starts { "|: " } else { "" })
            }
            (Some(_), None) => {
                let comment = next.find(';').map_or("", |at| &next[at..]);
                let barline = next[..next.len() - comment.len()].trim_end().ends_with('|');
                let gap = if comment.is_empty() { "" } else { " " };
                format!(
                    "{}{gap}{comment}",
                    match ends {
                        Some(ends) => format!(" {ends}"),
                        None if barline => " |".to_owned(),
                        None => String::new(),
                    }
                )
            }
        };
        edits.push(((from, to), with));
    }
    edits
}

/// What `bars` leave to the bars beside them, up to `end` (their section's).
fn left_by(text: &str, measures: &[&Measure], bars: Range<usize>, end: usize) -> Left {
    let mut left = Left::default();
    for at in bars.clone() {
        let measure = measures[at];
        left.starts = left.starts.or_else(|| break_written(text, measure));
        if measure.start_repeat == RepeatMark::Forward {
            left.repeat_start = true;
        }
        if measure.end_repeat == RepeatMark::Backward {
            if left.repeat_start {
                left.repeat_start = false;
            } else {
                let times = measure
                    .source_span
                    .and_then(|own| repeat_end_at(text, own.start + own.len))
                    .map_or(2, |(_, times)| times);
                left.repeat_end = Some(times);
            }
        }
        if let Some(volta) = &measure.volta_start {
            let ends = at + usize::from(volta.length_measures).max(1);
            let goes_on = ends > bars.end && bars.end < end && measures[bars.end].volta_start.is_none();
            left.ending = goes_on
                .then(|| ending_written(text, measure))
                .flatten()
                .map(|token| ending_of(token, ends - bars.end).unwrap_or_else(|| token.to_owned()));
        }
    }
    left
}

/// The break `measure` opens with, if one.
fn break_written(text: &str, measure: &Measure) -> Option<BarMark> {
    let own = measure.source_span?;
    let marks = leading(text.get(own.start..own.start + own.len)?);
    marks
        .into_iter()
        .filter_map(|(_, token)| read_prefix(token))
        .find(|mark| matches!(mark, BarMark::Break { .. }))
}

/// The ending `measure` opens with, as it's written (`[1]`, `[1:2]`).
fn ending_written<'a>(text: &'a str, measure: &Measure) -> Option<&'a str> {
    let own = measure.source_span?;
    leading(text.get(own.start..own.start + own.len)?)
        .into_iter()
        .map(|(_, token)| token)
        .find(|token| matches!(read_prefix(token), Some(BarMark::Ending { .. })))
}

/// Ending `token` made `bars` long, when it says how long it is.
fn ending_of(token: &str, bars: usize) -> Option<String> {
    let (numbers, _) = token.split_once(':')?;
    Some(if bars == 1 {
        format!("{numbers}]")
    } else {
        format!("{numbers}:{bars}]")
    })
}

/// The endings of a section's bars with none before them in their repeat
/// (a 2nd with no 1st).
fn endings_missing(bars: &[&Measure]) -> Vec<u8> {
    let mut seen = 0;
    let mut missing = Vec::new();
    for bar in bars {
        if bar.start_repeat == RepeatMark::Forward {
            seen = 0;
        }
        if let Some(volta) = &bar.volta_start {
            let (low, high) = (
                volta.numbers.iter().min().copied().unwrap_or(1),
                volta.numbers.iter().max().copied().unwrap_or(1),
            );
            if low == 1 {
                seen = 0;
            }
            if low > seen + 1 {
                missing.push(low);
            }
            seen = high;
        }
    }
    missing
}

/// The hairpins, and the endings that say their length, that begin before
/// `place` in `section` (its bars) and reach into it or past it: made as
/// long as they are once `by` bars are put in there, or `place` is taken out.
fn spans_moved(text: &str, section: Range<usize>, place: Range<usize>, by: i64) -> Result<String, ChartRefusal> {
    let mut text = text.to_owned();
    let chart = read(&text)?;
    // How many bars it is after the edit, from bar `at` to the one `over`
    // on; None: it doesn't reach there.
    let now = |at: usize, over: usize| {
        let last = at + over;
        if last < place.start || (place.is_empty() && last == at) {
            return None;
        }
        let bars = if last >= place.end {
            (over + 1).saturating_add_signed(isize::try_from(by).unwrap_or(0))
        } else {
            place.start - at
        };
        Some((bars, last >= place.end))
    };
    for at in section.start..place.start {
        let measure = drawn_bars(&chart)[at];
        for hairpin in &measure.hairpins {
            let Some((bars, whole)) = now(at, usize::from(hairpin.end_measure_offset)) else {
                continue;
            };
            let mark = BarMark::Hairpin {
                swell: match hairpin.kind {
                    HairpinKind::Crescendo => Swell::Crescendo,
                    HairpinKind::Decrescendo => Swell::Diminuendo,
                },
                bars: u8::try_from(bars).unwrap_or(u8::MAX),
                beat: hairpin.start_beat.max(1),
                until: if whole && hairpin.end_beat != u8::MAX {
                    hairpin.end_beat
                } else {
                    0
                },
            };
            text = hairpin_written(&text, number(at), &mark)?;
        }
        let Some(volta) = &measure.volta_start else { continue };
        let Some((bars, _)) = now(at, usize::from(volta.length_measures).max(1) - 1) else {
            continue;
        };
        let read = read(&text)?;
        let bar = drawn_bars(&read)[at];
        if let (Some(token), Some(own)) = (ending_written(&text, bar), bar.source_span)
            && let Some(longer) = ending_of(token, bars)
            && let Some(from) = text[own.start..].find(token)
        {
            text.replace_range(own.start + from..own.start + from + token.len(), &longer);
        }
    }
    Ok(text)
}

/// The hairpin on bar `bar` that begins where `mark` does, written again as
/// `mark`. (Not checked against its section's end: the bars that make it
/// fit are still to be put in.)
fn hairpin_written(text: &str, bar: u32, mark: &BarMark) -> Result<String, ChartRefusal> {
    let (start, _) = span(text, &*read(text)?, bar)?;
    let BarMark::Hairpin { swell, bars, beat, until } = mark else {
        return Ok(text.to_owned());
    };
    let sign = match swell {
        Swell::Crescendo => "<",
        Swell::Diminuendo => ">",
    };
    let to = if *until == 0 { String::new() } else { format!(":{until}") };
    let line = format!("{}{sign} {beat}..+{}{to}", crate::marks::HAIRPIN, bars.saturating_sub(1));
    for ((from, end), words) in lines_above(text, line_start(text, start)) {
        if crate::marks::hairpin_from(words) == Some(*beat) {
            return Ok(format!("{}{line}\n{}", &text[..from], &text[end..]));
        }
    }
    Ok(text.to_owned())
}

/// The edit that puts `new` before or after bar `anchor`: on lines of their
/// own where its line begins or ends there, else on its line.
fn put_in(text: &str, bars: &[&Measure], anchor: usize, after: bool, new: &[String]) -> Result<((usize, usize), String), ChartRefusal> {
    let all = cells(bars);
    // An `x2`'s second time is written where its first is.
    let home = bars[anchor].plays_back.map_or(anchor, |back| anchor - back);
    let at = all.iter().position(|cell| cell.bars.contains(&home)).ok_or_else(|| {
        cannot(
            number(anchor),
            bars[anchor]
                .read_only
                .clone()
                .unwrap_or_else(|| "it has no text of its own".to_owned()),
        )
    })?;
    let one_line = |a: &Cell, b: &Cell| line_start(text, a.start) == line_start(text, b.start);
    let lines = new.iter().map(|cell| format!("{cell}\n")).collect::<String>();
    let cell = &all[at];
    let beside = if after {
        all.get(at + 1)
    } else {
        at.checked_sub(1).map(|at| &all[at])
    }
    .filter(|other| one_line(cell, other));
    // `x2` plays the whole line: only before it or after it.
    let again = |bar: usize| bars.get(bar).is_some_and(|bar| bar.plays_back.is_some());
    let line_again = all.iter().filter(|other| one_line(cell, other)).any(|other| again(other.bars.end));
    if again(if after { anchor + 1 } else { anchor }) || (line_again && beside.is_some()) {
        return Err(cannot(number(anchor), "its line is played again (`x2`): write the line out first"));
    }
    let Some(beside) = beside else {
        if !after {
            let top = top_of(text, cell.start);
            return Ok(((top, top), lines));
        }
        let end = line_end(text, cell.end.saturating_sub(1).max(cell.start));
        return Ok(if end < text.len() {
            ((end + 1, end + 1), lines)
        } else {
            ((end, end), format!("\n{}", lines.trim_end()))
        });
    };
    let (left, right) = if after { (cell, beside) } else { (beside, cell) };
    let gap = &text[left.end..right.start];
    let new = new.join(" | ");
    Ok(if let Some(sign) = gap.find("|:") {
        let at = left.end + sign;
        let barline = if gap[..sign].trim().is_empty() { "| " } else { "" };
        ((at, at), format!("{barline}{new} "))
    } else if gap.contains('|') {
        ((right.start, right.start), format!("{new} | "))
    } else {
        ((left.end, right.start), format!("\n{}\n", new.replace(" | ", "\n")))
    })
}

/// What is in force from a bar's start: its key, tempo and meter, and how
/// far into a beat its second eighth is in swing.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Force {
    pub(crate) key: Option<String>,
    pub(crate) tempo: Option<f64>,
    pub(crate) meter: (u8, u8),
    pub(crate) swung: Option<f64>,
}

impl Force {
    /// In every drawn bar of `chart`.
    pub(crate) fn all(chart: &Chart) -> Vec<Force> {
        let mut key = chart
            .key_changes
            .first()
            .map_or(chart.initial_key.as_ref(), |change| {
                change.from_key.as_ref().or(chart.initial_key.as_ref())
            })
            .map(chord_chart::Key::short_name);
        let mut tempo = chart
            .tempo_changes
            .first()
            .map_or(chart.tempo, |change| change.from_tempo)
            .map(|tempo| tempo.bpm);
        let swung = chart.swung();
        let mut out = Vec::new();
        for (s, section) in chart.sections.iter().enumerate() {
            for (i, measure) in section.measures().iter().enumerate() {
                let here = |section: usize, bar: i32| section == s && usize::try_from(bar.max(0)).unwrap_or(0) == i;
                let mut later = None;
                for change in chart
                    .key_changes
                    .iter()
                    .filter(|change| here(change.section_index, change.position.total_duration.measure))
                {
                    key = Some(change.to_key.short_name());
                }
                for change in chart
                    .tempo_changes
                    .iter()
                    .filter(|change| here(change.section_index, change.position.total_duration.measure))
                {
                    if change.position.total_duration.beat <= 0 {
                        tempo = Some(change.to_tempo.bpm);
                    } else {
                        later = Some(change.to_tempo.bpm);
                    }
                }
                if drawn(section) {
                    out.push(Force {
                        key: key.clone(),
                        tempo,
                        meter: meter(measure),
                        swung: swung[s][i],
                    });
                }
                tempo = later.or(tempo);
            }
        }
        out
    }

    /// Whether a bar this was in force on plays as it did with `now`. Where
    /// no key or tempo had been said yet, one can be now: it's C, any tempo.
    fn stays(&self, now: &Force) -> bool {
        (self.key == now.key || self.key.is_none() && now.key.as_deref() == Some(NO_KEY))
            && (self.tempo == now.tempo || self.tempo.is_none())
            && (self.meter, self.swung) == (now.meter, now.swung)
    }

    fn at(chart: &Chart, bar: usize) -> Option<Force> {
        Force::all(chart).into_iter().nth(bar)
    }
}

/// What a chart that says no key is engraved in: no sharps, no flats.
const NO_KEY: &str = "C";

/// `text` with `was` in force from bar `bar` on again: what the bars before
/// it said, now gone or new, written on it where that differs.
fn in_force_again(text: &str, bar: u32, was: &Option<Force>) -> Result<String, ChartRefusal> {
    let mut text = text.to_owned();
    let Some(was) = was else { return Ok(text) };
    let now = |text: &str| Ok::<_, ChartRefusal>(Force::at(&*read(text)?, bar as usize - 1));
    if now(&text)?.is_some_and(|now| now.meter != was.meter) {
        let mark = BarMark::Meter {
            numerator: was.meter.0,
            denominator: was.meter.1,
            once: false,
        };
        text = set_bar_mark(&text, &*read(&text)?, bar, &mark, true)?;
    }
    let key = was.key.as_deref().unwrap_or(NO_KEY);
    if now(&text)?.is_some_and(|now| now.key != was.key && now.key.as_deref() != Some(key)) {
        text = set_key(&text, &*read(&text)?, bar, key)?;
    }
    if let (Some(tempo), Some(now)) = (was.tempo, now(&text)?)
        && now.tempo != Some(tempo)
    {
        let beats = if Tempo::counts_dotted_quarters(was.meter) {
            tempo / 1.5
        } else {
            tempo
        };
        text = set_bar_mark(&text, &*read(&text)?, bar, &BarMark::Tempo { bpm: beats.round() as u32 }, true)?;
    }
    if now(&text)?.is_some_and(|now| now.swung != was.swung) {
        let feel = if was.swung.is_some() { Feel::Swing } else { Feel::Straight };
        text = set_bar_mark(&text, &*read(&text)?, bar, &BarMark::Feel { feel }, true)?;
    }
    Ok(text)
}

/// Refused unless each bar of `before` that `now_at` finds a place for in
/// `after` is there as it was: its music and marks, its key, tempo and
/// meter, and the words sung. `edge` names the edit's bar in a refusal.
fn kept(before: &Chart, after: &Chart, edge: u32, now_at: impl Fn(usize) -> Option<usize>) -> Result<(), ChartRefusal> {
    let (had, have) = (drawn_bars(before), drawn_bars(after));
    let (was, is) = (Force::all(before), Force::all(after));
    let staying: Vec<(usize, usize)> = (0..had.len()).filter_map(|bar| Some((bar, now_at(bar)?))).collect();
    for &(a, b) in &staying {
        let Some(now) = have.get(b) else {
            return Err(cannot(edge, "the bars after it would not be counted the same"));
        };
        // Beside the edit: a bar whose neighbour came or went.
        let next = a + 1 >= had.len() || now_at(a + 1) == Some(b + 1);
        let last = a.checked_sub(1).map_or(b == 0, |last| b > 0 && now_at(last) == Some(b - 1));
        // A chord pushed over the barline takes its time from the bar before.
        let pushed = |bar: Option<&&Measure>| {
            bar.and_then(|bar| bar.chords.iter().find(|chord| chord.full_symbol != "s"))
                .is_some_and(|chord| chord.push_pull.is_some())
        };
        // One that begins with it takes that from another bar now, or from none.
        let push = !next && (pushed(had.get(a + 1)) || pushed(have.get(b + 1))) || !last && pushed(had.get(a));
        if !(same(had[a], now, !(next && last)) || (push && same_chords(had[a], now))) || !was[a].stays(&is[b]) {
            return Err(cannot(edge, format!("bar {} would change too", number(a))));
        }
    }
    // The words the bars that stay start: all still sung, in order.
    let sung = |chart: &Chart, place: &dyn Fn(usize) -> Option<usize>| -> Vec<(usize, String)> {
        let mut out = Vec::new();
        for (section, words) in chart.sections.iter().enumerate().filter(|(_, section)| drawn(section)) {
            let start = bars_of(chart, section).start;
            for (verse, lane) in words.tracks.iter().filter_map(|track| track.lyrics.as_ref()).enumerate() {
                out.extend(
                    words_by_bar(lane)
                        .into_iter()
                        .filter_map(|(at, words)| Some((place(start + at)?, verse, words))),
                );
            }
        }
        // As they are sung after the edit: a section may be moved.
        out.sort_by_key(|(place, ..)| *place);
        out.into_iter().map(|(_, verse, words)| (verse, words)).collect()
    };
    let words = |sung: Vec<(usize, String)>| {
        let mut verses: std::collections::BTreeMap<usize, Vec<String>> = std::collections::BTreeMap::new();
        for (verse, words) in sung {
            verses
                .entry(verse)
                .or_default()
                .extend(words.replace('-', " ").split_whitespace().map(str::to_owned));
        }
        verses
    };
    let (stay, have) = (words(sung(before, &now_at)), words(sung(after, &Some)));
    for (verse, words) in stay {
        let mut now = have.get(&verse).into_iter().flatten();
        if !words.iter().all(|word| now.any(|had| had == word)) {
            return Err(cannot(edge, "words sung on over the next bars start here: move them first"));
        }
    }
    signs_kept(&had, &drawn_bars(after), edge)
}

/// Refused when a jump lost the sign it goes to.
fn signs_kept(had: &[&Measure], have: &[&Measure], edge: u32) -> Result<(), ChartRefusal> {
    use RoadSign::{Coda, DaCapo, DalSegno, Fine, Segno, ToCoda};
    let on = |bars: &[&Measure], is: &dyn Fn(RoadSign) -> bool| bars.iter().any(|bar| bar.road_signs().any(is));
    let lost =
        |sign: RoadSign, jump: &dyn Fn(RoadSign) -> bool| on(had, &|had| had == sign) && !on(have, &|have| have == sign) && on(have, jump);
    let gone = [
        ("Segno", lost(Segno, &|jump| matches!(jump, DalSegno(_)))),
        (
            "Coda",
            lost(Coda, &|jump| matches!(jump, ToCoda | DalSegno(Until::Coda) | DaCapo(Until::Coda))),
        ),
        (
            "Fine",
            lost(Fine, &|jump| matches!(jump, DalSegno(Until::Fine) | DaCapo(Until::Fine))),
        ),
    ];
    if let Some((sign, _)) = gone.iter().find(|(_, lost)| *lost) {
        return Err(cannot(
            edge,
            format!("a jump in the chart goes to its {sign}: take the jump out first"),
        ));
    }
    Ok(())
}

/// Whether `now` is `was`: its music, its marks. `beside` the edit its
/// repeat signs may be its neighbour's that went.
pub(crate) fn same(was: &Measure, now: &Measure, beside: bool) -> bool {
    let plain = |measure: &Measure, sign: bool| {
        let mut measure = measure.clone();
        measure.hairpins.clear();
        measure.end_barline = BarlineStyle::default();
        // A line's `x2` counts on its last bar; written out, it doesn't.
        if measure.end_repeat != RepeatMark::Backward {
            measure.repeat_count = 1;
        }
        // How long an ending is follows its repeat.
        if let Some(volta) = &mut measure.volta_start {
            volta.length_measures = 1;
        }
        if sign {
            measure.simile = false;
        }
        if beside {
            measure.start_repeat = RepeatMark::None;
            measure.end_repeat = RepeatMark::None;
            measure.volta_start = None;
            measure.starts = None;
            measure.repeat_count = 1;
            // Said again on it, or no more: what it plays is in force.
            measure.staff_text.retain(|text| chord_chart::chart::Feel::of(text).is_none());
        }
        measure
    };
    let sign = was.simile && !now.simile;
    let (mut was, mut now) = (plain(was, sign), plain(now, sign));
    // A feel written on a line's first bar shows on the bars its `x2` plays
    // again too: what each plays is in force (`Force`).
    if was.plays_back.is_some() || now.plays_back.is_some() {
        for bar in [&mut was, &mut now] {
            bar.staff_text.retain(|text| chord_chart::chart::Feel::of(text).is_none());
        }
    }
    music(&was) == music(&now)
}

/// Whether two bars have the same chords and notes, whatever time their
/// chords have.
fn same_chords(was: &Measure, now: &Measure) -> bool {
    let chords = |measure: &Measure| {
        let sounding = measure.chords.iter().filter(|chord| chord.full_symbol != "s");
        sounding.map(|chord| chord.full_symbol.clone()).collect::<Vec<_>>()
    };
    let notes = |measure: &Measure| {
        measure
            .melodies
            .iter()
            .flat_map(|melody| &melody.notes)
            .map(ToString::to_string)
            .collect::<Vec<_>>()
    };
    chords(was) == chords(now) && notes(was) == notes(now)
}
