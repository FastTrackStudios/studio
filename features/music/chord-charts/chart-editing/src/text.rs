//! Each chart edit done to the chart's text: the text the chart item's
//! MIDI reads back as (`chart_midi::read`: one bar a line, each section's
//! lyric lane after its bars), changed where the edit says and read again
//! to be sure it's a chart.
//!
//! A bar's chord line is keyflow's to write (`ChordBar`, then
//! `commit::splice_syntax` writes it over the bar); a bar added or gone is
//! [`crate::bars`]'s; a section is its header line and the lines down to the
//! next one.

use chart::{Articulation, BarMark, ChartAction, ChartRefusal, TICKS_PER_WHOLE};
use chord_chart::chart::TrackType;
use chord_chart::{Chart, Measure};
use keyflow_lang::edit::commit::splice_syntax;
use keyflow_lang::edit::{ChordBar, Slot as Line, chords, long_rests};
use keyflow_lang::text::chart::{parse_chart, read_chart};
use keyflow_lang::text::rests::rest_run;

use crate::bars::At;
use crate::page::{drawn, drawn_bars};

/// `text` after `action`.
///
/// # Errors
///
/// [`ChartRefusal`]: what the action names isn't in the chart, a bar's
/// line can't be written alone, or the text it makes doesn't read.
pub fn edit_text(text: &str, action: &ChartAction) -> Result<String, ChartRefusal> {
    // Nothing written yet: a section added starts the chart.
    if text.trim().is_empty()
        && let ChartAction::AddSection { name, bars, .. } = action
    {
        let started = crate::lines::first_section(name, *bars)?;
        read_chart(&started).map_err(ChartRefusal::does_not_read)?;
        return Ok(started);
    }
    if !matches!(action, ChartAction::SetChartText { .. })
        && let Some(inside) = crate::bars::words_inside(text)
    {
        return edit_text(&inside, action);
    }
    let chart = read_chart(text).map_err(ChartRefusal::does_not_read)?;
    if let Some(edited) = inside_a_long_rest(text, &chart, action)? {
        return Ok(edited);
    }
    if let Some(apart) = on_a_line_played_again(text, &chart, action)? {
        return edit_text(&apart, action);
    }
    let edited = match action {
        ChartAction::SetChord { bar, beat, chord } => chord_line(text, &chart, *bar, *beat, |line, at| {
            let end = next_written(line, at);
            line.overwrite(at, end - at, &Line::Chord(chord.trim().to_owned()));
            Ok(())
        })?,
        ChartAction::SetRest { bar, beat } => chord_line(text, &chart, *bar, *beat, |line, at| {
            let end = next_written(line, at);
            line.overwrite(at, end - at, &Line::Rest);
            Ok(())
        })?,
        ChartAction::CarryOver { bar, beat } => chord_line(text, &chart, *bar, *beat, |line, at| {
            let starts = line.starts();
            let found = starts
                .iter()
                .position(|start| *start == at)
                .filter(|i| matches!(line.events[*i].slot, Line::Chord(_)));
            let Some(i) = found else {
                return Err(ChartRefusal::NoChordThere { bar: *bar, beat: *beat });
            };
            if !line.events[..i]
                .iter()
                .rev()
                .find(|e| !matches!(e.slot, Line::Hold))
                .is_some_and(|e| matches!(e.slot, Line::Chord(_)))
            {
                return Err(ChartRefusal::NothingToCarry { bar: *bar, beat: *beat });
            }
            line.events[i].slot = Line::Hold;
            Ok(())
        })?,
        ChartAction::SetPush { bar, beat, pushed, by } => chord_line(text, &chart, *bar, *beat, |line, at| {
            let starts = line.starts();
            let found = starts
                .iter()
                .position(|start| *start == at)
                .filter(|i| matches!(line.events[*i].slot, Line::Chord(_)));
            let Some(i) = found else {
                return Err(ChartRefusal::NoChordThere { bar: *bar, beat: *beat });
            };
            let Line::Chord(token) = &line.events[i].slot else {
                unreachable!("found a chord")
            };
            let moved = match pushed {
                false => chords::with_push(token, 0),
                true if by.is_late() => chords::with_pull(token, by.quotes()),
                true => chords::with_push(token, by.quotes()),
            };
            line.events[i].slot = Line::Chord(moved);
            Ok(())
        })?,
        ChartAction::AddBar { after: 0 } => crate::bars::insert(text, At::Before(1), "")?,
        ChartAction::AddBar { after } => crate::bars::insert(text, At::After(*after), "")?,
        ChartAction::InsertBars { before, bars } => {
            as_bars(&chart, *before, bars, |bars| crate::bars::insert(text, At::Before(*before), bars))?
        }
        ChartAction::RemoveBar { bar } => {
            let mut last = 0;
            for section in sections(&chart) {
                let bars = chart.sections[section].measures();
                let own = (*bar as usize).wrapping_sub(last + 1);
                last += bars.len();
                if let Some(own) = bars.get(own) {
                    // A pickup was never one of the section's bars.
                    if bars.len() == 1 || (own.pickup.is_none() && Measure::counted(bars) == 1) {
                        return Err(ChartRefusal::OnlyBar { bar: *bar });
                    }
                    break;
                }
            }
            crate::bars::remove(text, *bar, *bar)?
        }
        ChartAction::RemoveBars { from, to } => crate::bars::remove(text, *from, *to)?,
        ChartAction::SetPickup { numerator, denominator } => crate::pickup::set_pickup(text, &chart, (*numerator, *denominator))?,
        ChartAction::NameSection { section, name } => crate::bars::in_order(
            text,
            |order| order,
            |text| name_section(text, &*crate::bars::read(text)?, *section, name),
        )?,
        ChartAction::MoveSection { section, to } => {
            let moved = |mut order: Vec<usize>| {
                if *section > 0 && *section as usize <= order.len() && *to > 0 && *to as usize <= order.len() {
                    let one = order.remove(*section as usize - 1);
                    order.insert(*to as usize - 1, one);
                }
                order
            };
            crate::bars::in_order(text, moved, |text| move_section(text, &*crate::bars::read(text)?, *section, *to))?
        }
        ChartAction::TransposeChart { semitones, bars } => crate::transpose::transpose_chart(text, *semitones, *bars)?,
        ChartAction::TransposeChartTo { key, way, bars } => crate::transpose::transpose_to(text, key, *way, *bars)?,
        ChartAction::SetKey { bar, key } => {
            crate::bars::kept_elsewhere(text, &chart, *bar, |text| set_key(text, &*crate::bars::read(text)?, *bar, key))?
        }
        ChartAction::SetLyric { bar, words } => set_lyric(text, &chart, *bar, words)?,
        ChartAction::SetSyllables { verse, syllables } => crate::syllables::set_syllables(text, &chart, *verse, syllables)?,
        ChartAction::SetBarMark { bar, mark, on } => crate::marks::set_bar_mark(text, &chart, *bar, mark, *on)?,
        ChartAction::WriteBars { bar, bars } => as_bars(&chart, *bar, bars, |bars| {
            splice_syntax(text, &chart, bar.saturating_sub(1) as usize, bars)
                .map(|(text, _)| text)
                .map_err(|why| ChartRefusal::CannotEdit { bar: *bar, why })
        })?,
        ChartAction::SetChartText { text } => {
            reads(text)?;
            text.clone()
        }
        ChartAction::SetCue { bar, cue } => crate::lines::set_cue(text, &chart, *bar, cue)?,
        ChartAction::SetArticulation {
            bar,
            beat,
            articulation,
            on,
        } => chord_line(text, &chart, *bar, *beat, |line, at| {
            // A fermata over a rest is written after it, as a chord's is.
            if *articulation == Articulation::Fermata
                && let Some(rest) = line.written.iter_mut().find(|w| w.at == at && w.slot == Line::Rest)
            {
                rest.after = if *on { "\\fermata".to_owned() } else { String::new() };
                return Ok(());
            }
            let starts = line.starts();
            let found = starts
                .iter()
                .position(|start| *start == at)
                .filter(|i| matches!(line.events[*i].slot, Line::Chord(_)));
            let Some(i) = found else {
                return Err(ChartRefusal::NoChordThere { bar: *bar, beat: *beat });
            };
            let Line::Chord(token) = &line.events[i].slot else {
                unreachable!("found a chord")
            };
            match articulation.command() {
                // Written after the chord: its commands, as the bar keeps them.
                Some(command) => {
                    let written = line.written.iter_mut().find(|w| w.at == at && matches!(w.slot, Line::Chord(_)));
                    let Some(written) = written else {
                        return Err(ChartRefusal::NoChordThere { bar: *bar, beat: *beat });
                    };
                    // A stop reads back as written before the chord too, so it comes off both.
                    let without = |words: &str| {
                        words
                            .split_whitespace()
                            .filter(|word| *word != command)
                            .collect::<Vec<_>>()
                            .join(" ")
                    };
                    written.before = without(&written.before);
                    let mut after = without(&written.after);
                    if *on {
                        after = if after.is_empty() {
                            command.to_string()
                        } else {
                            format!("{after} {command}")
                        };
                    }
                    written.after = after;
                }
                None => line.events[i].slot = Line::Chord(articulated(token, *articulation, *on)),
            }
            Ok(())
        })?,
        ChartAction::AddSection { after, name, bars } => crate::lines::add_section(text, &chart, *after, name, *bars)?,
        ChartAction::SetHeader { field, value } => crate::lines::set_header(text, &chart, *field, value)?,
    };
    read_chart(&edited).map_err(ChartRefusal::does_not_read)?;
    Ok(edited)
}

/// The first and last bar of the multi-measure rest (`R1*4`) that bar
/// `bar` of `text` is in; None when it's in none.
#[must_use]
pub fn long_rest_at(text: &str, bar: u32) -> Option<(u32, u32)> {
    let chart = read_chart(text).ok()?;
    let run = drawn_bars(&chart).get(bar.checked_sub(1)? as usize)?.rest_run?;
    let first = bar - u32::try_from(run.index).ok()?;
    Some((first, first + u32::try_from(run.bars).ok()? - 1))
}

/// What makes bars `from` to `to` of `text` rests: one long rest, or one in
/// each section and meter when the bars cross from one to another.
///
/// # Errors
///
/// [`ChartRefusal`]: the text doesn't read, or has no such bars.
pub fn rests_over(text: &str, from: u32, to: u32) -> Result<Vec<ChartAction>, ChartRefusal> {
    let chart = read_chart(text).map_err(ChartRefusal::does_not_read)?;
    let bars: Vec<(usize, (u8, u8))> = chart
        .sections
        .iter()
        .filter(|section| drawn(section))
        .enumerate()
        .flat_map(|(section, bars)| bars.measures().iter().map(move |bar| (section, bar.time_signature)))
        .collect();
    let first = from.saturating_sub(1) as usize;
    let selected = bars
        .get(first..to as usize)
        .filter(|selected| !selected.is_empty())
        .ok_or(ChartRefusal::NoSuchBar { bar: to })?;
    let mut bar = from;
    let runs = selected.chunk_by(|a, b| a == b).map(|run| {
        let write = ChartAction::WriteBars {
            bar,
            bars: rest_run(run.len(), run[0].1),
        };
        bar += u32::try_from(run.len()).unwrap_or(u32::MAX);
        write
    });
    Ok(runs.collect())
}

/// `action` on a bar inside a multi-measure rest (`R1*4`), which has one
/// text for all its bars: written out, edited, and the rests still side by
/// side made one again. None when it isn't on one, or is written around the
/// whole of it (a repeat's start before its first bar).
fn inside_a_long_rest(text: &str, chart: &Chart, action: &ChartAction) -> Result<Option<String>, ChartRefusal> {
    let bars = drawn_bars(chart);
    let run = |bar: u32| bars.get(bar.wrapping_sub(1) as usize).and_then(|measure| measure.rest_run);
    let bar = match action {
        ChartAction::SetBarMark {
            bar,
            mark: BarMark::RepeatEnd { .. },
            ..
        } if run(*bar).is_some_and(|run| !run.is_last()) => *bar,
        ChartAction::SetBarMark { bar, mark, .. }
            if !matches!(mark, BarMark::RepeatEnd { .. }) && run(*bar).is_some_and(|run| !run.is_first()) =>
        {
            *bar
        }
        ChartAction::SetKey { bar, .. } | ChartAction::SetCue { bar, .. } if run(*bar).is_some_and(|run| !run.is_first()) => *bar,
        _ => return Ok(None),
    };
    // The language counts a count-in's bars too.
    let before: usize = chart
        .sections
        .iter()
        .take_while(|section| !drawn(section))
        .map(|section| section.measures().len())
        .sum();
    let why = |why: String| ChartRefusal::CannotEdit { bar, why };
    let Some((apart, rest)) = long_rests::written_out(text, chart, before + bar as usize - 1).map_err(why)? else {
        return Ok(None);
    };
    let edited = edit_text(&apart, action)?;
    long_rests::joined(&edited, rest).map(Some).map_err(why)
}

/// `text` with the line of `action`'s bar written as often as it's played
/// (`C | G x2`), when that bar alone is to change; none when it's on no
/// such line.
fn on_a_line_played_again(text: &str, chart: &Chart, action: &ChartAction) -> Result<Option<String>, ChartRefusal> {
    let bars = match action {
        // On its section's header: the bars are left as they are.
        ChartAction::SetKey { bar, .. } if place_of(chart, *bar)?.1 == 0 => return Ok(None),
        ChartAction::SetChord { bar, .. }
        | ChartAction::SetRest { bar, .. }
        | ChartAction::CarryOver { bar, .. }
        | ChartAction::SetPush { bar, .. }
        | ChartAction::SetArticulation { bar, .. }
        | ChartAction::SetCue { bar, .. }
        | ChartAction::SetKey { bar, .. }
        | ChartAction::SetBarMark { bar, .. } => *bar..*bar + 1,
        ChartAction::WriteBars { bar, bars } => *bar..*bar + crate::bars_put(bars).max(1),
        _ => return Ok(None),
    };
    crate::bars::line_apart(
        text,
        chart,
        bars.start.saturating_sub(1) as usize..bars.end.saturating_sub(1) as usize,
    )
}

/// The articulations the chord written on `beat` of `bar` has (none when
/// no chord is written there, or the text doesn't read): what the palette
/// lights and its toggle reads.
#[must_use]
pub fn articulations_at(text: &str, bar: u32, beat: u32) -> Vec<Articulation> {
    let Ok(chart) = read_chart(text) else { return Vec::new() };
    let bars = drawn_bars(&chart);
    let Some(measure) = bars.get(bar.wrapping_sub(1) as usize) else {
        return Vec::new();
    };
    let line = ChordBar::from_measure(measure);
    let meter = if measure.time_signature.0 == 0 {
        (4, 4)
    } else {
        measure.time_signature
    };
    let at = beat_at(meter, beat);
    let token = line.starts().iter().zip(&line.events).find_map(|(start, event)| match &event.slot {
        Line::Chord(token) if *start == at => Some(token.clone()),
        _ => None,
    });
    let Some(token) = token else {
        let held = line
            .written
            .iter()
            .any(|w| w.at == at && w.slot == Line::Rest && !w.after.is_empty());
        return if held { vec![Articulation::Fermata] } else { Vec::new() };
    };
    let marks: String = token.chars().take_while(|c| matches!(c, '>' | '.' | '\'')).collect();
    let commands = line
        .written
        .iter()
        .find(|w| w.at == at && matches!(w.slot, Line::Chord(_)))
        .map_or(String::new(), |w| format!("{} {}", w.before, w.after));
    Articulation::ALL
        .into_iter()
        .filter(|a| match (a.sign(), a.command()) {
            (Some(sign), _) => marks.contains(sign),
            (None, Some(command)) => commands.split_whitespace().any(|word| word == command),
            (None, None) => false,
        })
        .collect()
}

/// Chord `token` (as written: `>'G`, `.C_4`) with `articulation` on or
/// off: its marks written accent, staccato, then push, as charts write them.
fn articulated(token: &str, articulation: Articulation, on: bool) -> String {
    let marks: String = token.chars().take_while(|c| matches!(c, '>' | '.' | '\'')).collect();
    let bare = &token[marks.len()..];
    let has = |sign: char| {
        if Some(sign) == articulation.sign() {
            on
        } else {
            marks.contains(sign)
        }
    };
    let mut out = String::new();
    for sign in ['>', '.'] {
        if has(sign) {
            out.push(sign);
        }
    }
    // The push's apostrophes, as many as it had.
    out.extend(marks.chars().filter(|c| *c == '\''));
    out.push_str(bare);
    out
}

/// Bar `number`'s chord line changed by `change` (given where beat `beat`
/// is, in ticks) and written over the bar.
fn chord_line(
    text: &str,
    chart: &Chart,
    number: u32,
    beat: u32,
    change: impl FnOnce(&mut ChordBar, u32) -> Result<(), ChartRefusal>,
) -> Result<String, ChartRefusal> {
    let bars = drawn_bars(chart);
    let measure = bars
        .get(number.wrapping_sub(1) as usize)
        .ok_or(ChartRefusal::NoSuchBar { bar: number })?;
    let mut line = ChordBar::from_measure(measure);
    if let Some(why) = line.locked.clone().or_else(|| measure.read_only.clone()) {
        return Err(ChartRefusal::CannotEdit { bar: number, why });
    }
    let meter = if measure.time_signature.0 == 0 {
        (4, 4)
    } else {
        measure.time_signature
    };
    if beat == 0 || beat > u32::from(meter.0) {
        return Err(ChartRefusal::NoSuchBeat { bar: number, beat });
    }
    change(&mut line, beat_at(meter, beat))?;
    let typed = line.to_text().map_err(|why| ChartRefusal::CannotEdit { bar: number, why })?;
    splice_syntax(text, chart, number as usize - 1, &typed)
        .map(|(text, _)| text)
        .map_err(|why| ChartRefusal::CannotEdit { bar: number, why })
}

/// Where the slot after `at` that is written (a chord or a rest, not the
/// one before held on) starts, else the bar's end.
fn next_written(line: &ChordBar, at: u32) -> u32 {
    line.starts()
        .iter()
        .zip(&line.events)
        .find(|(start, event)| **start > at && !matches!(event.slot, Line::Hold))
        .map_or(line.length, |(start, _)| *start)
}

/// Ticks from the barline to beat `beat` (from 1) of a bar of `meter`.
fn beat_at(meter: (u8, u8), beat: u32) -> u32 {
    beat.saturating_sub(1) * TICKS_PER_WHOLE / u32::from(meter.1.max(1))
}

/// Where each drawn bar is: its section (index into `chart.sections`), its
/// index in it, and the byte range of its line.
pub(crate) struct Place {
    pub(crate) section: usize,
    pub(crate) index: usize,
    pub(crate) line: (usize, usize),
}

/// Every drawn bar's place, in order.
pub(crate) fn places(text: &str, chart: &Chart) -> Result<Vec<Place>, ChartRefusal> {
    let mut out = Vec::new();
    for (s, section) in chart.sections.iter().enumerate() {
        if !drawn(section) {
            continue;
        }
        for (i, measure) in section.measures().iter().enumerate() {
            let number = out.len() as u32 + 1;
            let span = measure.source_span.as_ref().ok_or_else(|| ChartRefusal::CannotEdit {
                bar: number,
                why: measure.read_only.clone().unwrap_or_else(|| "it has no text of its own".to_owned()),
            })?;
            out.push(Place {
                section: s,
                index: i,
                line: line_of(text, span.start),
            });
        }
    }
    Ok(out)
}

/// The byte range of the line holding byte `at`, its newline included.
pub(crate) fn line_of(text: &str, at: usize) -> (usize, usize) {
    let start = text[..at.min(text.len())].rfind('\n').map_or(0, |n| n + 1);
    let end = text[at.min(text.len())..].find('\n').map_or(text.len(), |n| at + n + 1);
    (start, end)
}

/// Section `s`'s header line (byte range), from its span. Bars written
/// under no header (`C F G C` and nothing else) have an empty one, where
/// it would be written: before the first of them.
pub(crate) fn header(text: &str, chart: &Chart, s: usize) -> Result<(usize, usize), ChartRefusal> {
    let section = &chart.sections[s];
    if let Some(span) = &section.source_span {
        return Ok(line_of(text, span.start));
    }
    let first = section.measures().iter().find_map(|m| m.source_span).filter(|_| section.implicit);
    let (start, _) = line_of(
        text,
        first.ok_or_else(|| ChartRefusal::does_not_read("a section has no header"))?.start,
    );
    Ok((start, start))
}

/// The drawn sections, as indexes into `chart.sections`.
pub(crate) fn sections(chart: &Chart) -> Vec<usize> {
    chart
        .sections
        .iter()
        .enumerate()
        .filter(|(_, section)| drawn(section))
        .map(|(s, _)| s)
        .collect()
}

/// Section `s`'s lines (byte range): its header to the next section's.
pub(crate) fn block(text: &str, chart: &Chart, s: usize) -> Result<(usize, usize), ChartRefusal> {
    let (start, _) = header(text, chart, s)?;
    let end = match chart.sections.get(s + 1) {
        Some(_) => header(text, chart, s + 1)?.0,
        None => text.len(),
    };
    Ok((start, end))
}

/// `header` with its bar count moved by `by`.
pub(crate) fn recount(header: &str, by: i64) -> String {
    let mut done = false;
    let mut skip_name = header.trim_start().starts_with('[');
    header
        .split_inclusive(' ')
        .map(|word| {
            if skip_name {
                if word.contains(']') {
                    skip_name = false;
                }
                return word.to_owned();
            }
            let bare = word.trim_end();
            if !done && !bare.is_empty() && bare.chars().all(|c| c.is_ascii_digit()) {
                done = true;
                let count = bare.parse::<i64>().unwrap_or(0) + by;
                return format!("{}{}", count.max(1), &word[bare.len()..]);
            }
            word.to_owned()
        })
        .collect()
}

/// One stamp of a lyric lane: `@3:2.5 in the morn-` is bar 3 (of its
/// section, from 1), at `:2.5`, the words after it.
#[derive(Debug, Clone)]
pub(crate) struct Stamp {
    bar: usize,
    at: String,
    words: String,
}

/// A lyric lane's lines after its `[lyrics …]` line: each line's words
/// before its first stamp, and its stamps.
fn read_lane(lines: &str) -> Vec<(String, Vec<Stamp>)> {
    lines
        .lines()
        .map(|line| {
            let mut parts = line.split(" @");
            let first = parts.next().unwrap_or_default();
            let (lead, first_stamp) = match first.strip_prefix('@') {
                Some(stamp) => (String::new(), Some(stamp)),
                None => (first.to_owned(), None),
            };
            let stamps = first_stamp
                .into_iter()
                .chain(parts)
                .filter_map(|stamp| {
                    let (place, words) = stamp.split_once(' ').unwrap_or((stamp, ""));
                    let (bar, at) = place
                        .split_once(':')
                        .map_or((place, String::new()), |(bar, at)| (bar, format!(":{at}")));
                    Some(Stamp {
                        bar: bar.parse().ok()?,
                        at,
                        words: words.to_owned(),
                    })
                })
                .collect();
            (lead, stamps)
        })
        .collect()
}

/// A lane's lines written again; a line left with nothing goes.
fn write_lane(lines: &[(String, Vec<Stamp>)]) -> String {
    let mut out = String::new();
    for (lead, stamps) in lines {
        let mut line = lead.clone();
        for stamp in stamps {
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(format!("@{}{} {}", stamp.bar, stamp.at, stamp.words).trim_end());
        }
        if !line.trim().is_empty() {
            out.push_str(&line);
            out.push('\n');
        }
    }
    out
}

/// `lane` (a section's `[lyrics …]` line and its lines) changed by
/// `change` on its stamps; the lane gone when no stamp is left.
pub(crate) fn change_lane(lane: &str, change: impl FnOnce(&mut Vec<(String, Vec<Stamp>)>)) -> String {
    let (head, lines) = lane.split_once('\n').unwrap_or((lane, ""));
    // The lane's own lines: up to the first blank line (what follows it
    // isn't the lane's).
    let (own, after) = match lines.find("\n\n") {
        Some(at) => lines.split_at(at + 1),
        None => (lines, ""),
    };
    let mut read = read_lane(own);
    change(&mut read);
    let written = write_lane(&read);
    if written.is_empty() {
        after.to_owned()
    } else {
        format!("{head}\n{written}{after}")
    }
}

/// Every stamp past bar `from` moved by `by` bars.
pub(crate) fn shift(lines: &mut [(String, Vec<Stamp>)], from: usize, by: i64) {
    for stamp in lines.iter_mut().flat_map(|(_, stamps)| stamps.iter_mut()) {
        if stamp.bar > from {
            stamp.bar = usize::try_from(stamp.bar as i64 + by).unwrap_or(1).max(1);
        }
    }
}

/// Bar `bar`'s words gone.
pub(crate) fn drop_bar(lines: &mut [(String, Vec<Stamp>)], bar: usize) {
    for (_, stamps) in lines.iter_mut() {
        stamps.retain(|stamp| stamp.bar != bar);
    }
}

/// Bars `bars`' words gone.
pub(crate) fn drop_bars(lines: &mut [(String, Vec<Stamp>)], bars: std::ops::RangeInclusive<usize>) {
    for (_, stamps) in lines.iter_mut() {
        stamps.retain(|stamp| !bars.contains(&stamp.bar));
    }
}

/// The lyric lanes of section block `block`, a verse each: from each
/// `[lyrics` line to the next track of any kind (`[melody]`), the last to
/// the block's end.
pub(crate) fn lanes(text: &str, block: (usize, usize)) -> Vec<(usize, usize)> {
    let mut at = block.0;
    let mut tracks: Vec<(usize, bool)> = Vec::new();
    for line in text[block.0..block.1].split_inclusive('\n') {
        let marker = line.trim_start().strip_prefix('[');
        let sung = marker.is_some_and(|marker| marker.starts_with("lyrics"));
        let named = marker.and_then(|marker| marker.split_once(']')).map(|(name, _)| name);
        if sung || named.is_some_and(|name| TrackType::parse(name).is_some()) {
            tracks.push((at, sung));
        }
        at += line.len();
    }
    let ends = tracks.iter().skip(1).map(|(start, _)| *start).chain([block.1]);
    let each = tracks.iter().zip(ends);
    each.filter(|((_, sung), _)| *sung).map(|((start, _), end)| (*start, end)).collect()
}

/// `text` with each range replaced by its text (ranges not overlapping; what
/// goes in where another starts comes before it).
pub(crate) fn splice(text: &str, mut edits: Vec<((usize, usize), String)>) -> String {
    edits.sort_by_key(|(range, _)| std::cmp::Reverse(*range));
    let mut out = text.to_owned();
    for ((start, end), with) in edits {
        out.replace_range(start..end, &with);
    }
    out
}

/// The section kinds a chart names, by what a person calls them.
const KINDS: [(&str, &str); 10] = [
    ("intro", "IN"),
    ("verse", "VS"),
    ("pre-chorus", "PRE"),
    ("prechorus", "PRE"),
    ("chorus", "CH"),
    ("bridge", "BR"),
    ("instrumental", "INST"),
    ("solo", "SOLO"),
    ("interlude", "INT"),
    ("outro", "OUT"),
];

/// How a header writes a section called `name`: a kind the chart has
/// (`Verse 2` is a verse: `VS`), else the name in brackets.
/// A split section's number, with its letter (`Chorus 2A` is `CH 2A`)
/// kept: a plain number (`Verse 2`) is the count the chart keeps itself.
pub(crate) fn header_name(name: &str) -> String {
    let name = name.trim();
    let kind = |called: &str| {
        KINDS
            .iter()
            .find(|(long, short)| *long == called || short.eq_ignore_ascii_case(called))
            .map(|(_, short)| *short)
    };
    // A kind, or one before another (`PRE-CH`, `pre-verse`: the chart's
    // own pre-sections).
    let kind_of = |called: &str| {
        let called = called.trim().to_lowercase();
        kind(&called)
            .map(str::to_owned)
            .or_else(|| called.strip_prefix("pre-").and_then(kind).map(|before| format!("PRE-{before}")))
    };
    if let Some((called, number)) = name.rsplit_once(' ')
        && let Some(letter) = number
            .strip_prefix(|c: char| c.is_ascii_digit())
            .map(|rest| rest.trim_start_matches(|c: char| c.is_ascii_digit()))
        && letter.len() == 1
        && letter.chars().all(|c| c.is_ascii_alphabetic())
        && let Some(kind) = kind_of(called)
    {
        return format!("{kind} {}", number.to_uppercase());
    }
    let bare = name.trim_end_matches(|c: char| c.is_ascii_digit() || c == ' ');
    kind_of(bare).unwrap_or_else(|| format!("[{name}]"))
}

fn name_section(text: &str, chart: &Chart, section: u32, name: &str) -> Result<String, ChartRefusal> {
    let drawn = sections(chart);
    let s = *drawn
        .get(section.wrapping_sub(1) as usize)
        .ok_or(ChartRefusal::NoSuchSection { section })?;
    let (start, end) = header(text, chart, s)?;
    // Bars with no header yet get one, over them.
    let line = if start == end { "\n" } else { &text[start..end] };
    let old_name_end = if line.starts_with('[') {
        line.find(']').map_or(0, |n| n + 1)
    } else {
        line.find([' ', '\n']).unwrap_or(line.len())
    };
    let rest = &line[old_name_end..];
    // `Chorus (down)`: the name, and a note after the bar count (the old
    // note replaced); a name with no note keeps the section's.
    let renamed = match name.trim().split_once('(') {
        Some((bare, note)) => {
            let note = note.trim().trim_end_matches(')').trim();
            let mut words: Vec<String> = Vec::new();
            let mut in_note = false;
            for word in rest.trim_end_matches('\n').split(' ').filter(|w| !w.is_empty()) {
                if word.starts_with('(') {
                    in_note = true;
                }
                if !in_note {
                    words.push(word.to_owned());
                }
                if in_note && word.ends_with(')') {
                    in_note = false;
                }
            }
            // After the count (the first word), before a key.
            let at = usize::from(!words.is_empty());
            if !note.is_empty() {
                words.insert(at, format!("({note})"));
            }
            format!("{} {}\n", header_name(bare), words.join(" "))
        }
        None => format!("{}{rest}", header_name(name)),
    };
    Ok(splice(text, vec![((start, end), renamed)]))
}

/// `write` done with `typed`, bars between `|`, at bar `bar`: as typed, or
/// where that can't go (`A B` is two bars on a line of its own) with each
/// written as the one bar it is.
fn as_bars(chart: &Chart, bar: u32, typed: &str, write: impl Fn(&str) -> Result<String, ChartRefusal>) -> Result<String, ChartRefusal> {
    write(typed).or_else(|why| {
        let bars = crate::page::drawn_bars(chart);
        let at = bars.get(bar.saturating_sub(1) as usize).or(bars.last());
        let meter = at.map_or((4, 4), |bar| bar.time_signature);
        crate::snippet::each_alone(typed, meter)
            .and_then(|typed| write(&typed).ok())
            .ok_or(why)
    })
}

fn move_section(text: &str, chart: &Chart, section: u32, to: u32) -> Result<String, ChartRefusal> {
    let drawn = sections(chart);
    let from = *drawn
        .get(section.wrapping_sub(1) as usize)
        .ok_or(ChartRefusal::NoSuchSection { section })?;
    let onto = *drawn
        .get(to.wrapping_sub(1) as usize)
        .ok_or(ChartRefusal::NoSuchSection { section: to })?;
    if from == onto {
        return Ok(text.to_owned());
    }
    let ensure = |s: &str| if s.ends_with('\n') { s.to_owned() } else { format!("{s}\n") };
    let moved = block(text, chart, from)?;
    let moved_text = ensure(&text[moved.0..moved.1]);
    let target = block(text, chart, onto)?;
    // Before the target when moving up, after it when moving down; the
    // place counted in the text without the moved section.
    let insert_at = if onto < from { target.0 } else { target.1 };
    let at = if insert_at > moved.0 {
        insert_at - (moved.1 - moved.0)
    } else {
        insert_at
    };
    let rest = format!("{}{}", &text[..moved.0], &text[moved.1..]);
    let (head, tail) = rest.split_at(at);
    // A blank line between the sections, however the last one ended.
    let apart = text[..moved.0].ends_with("\n\n") || text[moved.0..moved.1].ends_with("\n\n");
    let gap = |s: &str| if apart && !s.ends_with("\n\n") { "\n" } else { "" };
    let mut out = ensure(head);
    if head.is_empty() {
        out.clear();
    } else {
        out.push_str(gap(head));
    }
    out.push_str(&moved_text);
    if tail.is_empty() {
        out.truncate(out.trim_end().len() + 1);
    } else {
        out.push_str(gap(&moved_text));
    }
    out.push_str(tail);
    if insert_at < moved.0 && moved.1 == text.len() {
        out.truncate(out.trim_end().len() + 1);
    }
    Ok(out)
}

/// How a chart writes key `key` (`A`, `Bb`, `F#m`): `#` before a key
/// written with sharps, `b` before one with flats.
pub(crate) fn key_token(key: &str) -> String {
    let key = key.trim();
    let minor = key.ends_with('m');
    let root = key.trim_end_matches('m');
    let flats_major = ["F", "Bb", "Eb", "Ab", "Db", "Gb", "Cb"];
    let flats_minor = ["D", "G", "C", "F", "Bb", "Eb", "Ab"];
    let flat = if minor {
        flats_minor.contains(&root)
    } else {
        flats_major.contains(&root)
    } || root.ends_with('b');
    format!("{}{key}", if flat { 'b' } else { '#' })
}

/// Whether `word` is a key token (`#A`, `bBb`, `#F#m`, also `#Dmin`, `#em`).
pub(crate) fn is_key_token(word: &str) -> bool {
    let named = |key: &str| chart::is_key(&key.strip_suffix("min").map_or_else(|| key.to_owned(), |root| format!("{root}m")));
    // A small letter only after `#`: `bb` and `bass` are no keys.
    let small = |key: &str| {
        let letter = key.get(..1)?;
        matches!(letter, "a" | "b" | "c" | "d" | "e" | "f" | "g").then(|| letter.to_uppercase() + &key[1..])
    };
    match (word.strip_prefix('#'), word.strip_prefix('b')) {
        (Some(key), _) => named(key) || small(key).is_some_and(|key| named(&key)),
        (None, Some(key)) => named(key),
        (None, None) => false,
    }
}

pub(crate) fn set_key(text: &str, chart: &Chart, bar: u32, key: &str) -> Result<String, ChartRefusal> {
    let (section, index) = place_of(chart, bar)?;
    // Blank: the change taken off, the key before it going on.
    let token = if key.trim().is_empty() { String::new() } else { key_token(key) };
    if bar == 1 {
        // The chart's first bar: its key is the chart's, on the header's
        // key line (`#C 120bpm 4/4`), and no key change on its section.
        let (start, end) = header(text, chart, section)?;
        let mut at = 0;
        for line in text[..start].split_inclusive('\n') {
            let words: Vec<&str> = line.trim_end_matches('\n').split(' ').collect();
            if !line.trim_start().starts_with(';') && words.iter().any(|word| is_key_token(word)) {
                let written: Vec<&str> = words
                    .iter()
                    .map(|word| if is_key_token(word) { token.as_str() } else { word })
                    .collect();
                let line_edit = ((at, at + line.len()), format!("{}\n", written.join(" ")));
                if start == end {
                    return Ok(splice(text, vec![line_edit]));
                }
                let section = text[start..end].trim_end_matches('\n');
                let kept: Vec<&str> = section.split(' ').filter(|word| !is_key_token(word)).collect();
                return Ok(splice(text, vec![line_edit, ((start, end), format!("{}\n", kept.join(" ")))]));
            }
            at += line.len();
        }
    }
    let (start, end) = header(text, chart, section)?;
    if index == 0 && start != end {
        // A section's first bar: the key goes on its header, last.
        let line = text[start..end].trim_end_matches('\n');
        let kept: Vec<&str> = line.split(' ').filter(|word| !is_key_token(word)).collect();
        return Ok(splice(
            text,
            vec![((start, end), format!("{}\n", format!("{} {token}", kept.join(" ")).trim_end()))],
        ));
    }
    let (start, end) = crate::marks::span(text, chart, bar)?;
    let mut own = text[start..end].to_owned();
    // A bar of notes has its key inside its `<<`, where its chords are.
    let opens = crate::marks::block_opens(&own);
    let inside = crate::marks::leading(&own[opens..])
        .into_iter()
        .map(|((from, to), word)| (from + opens, to + opens, word));
    let had: Vec<(usize, usize)> = crate::marks::leading(&own[..opens])
        .into_iter()
        .map(|((from, to), word)| (from, to, word))
        .chain(inside)
        .filter(|(.., word)| is_key_token(word))
        .map(|(from, to, _)| (from, to))
        .collect();
    // The key it had out, wherever among its marks.
    for (from, to) in had.into_iter().rev() {
        let gap = own[to..].len() - own[to..].trim_start().len();
        own.replace_range(from..to + gap, "");
    }
    let (before, chords) = own.split_at(crate::marks::block_opens(&own));
    let chords = format!("{token} {}", chords.trim_start());
    let gap = if before.is_empty() { "" } else { " " };
    let own = format!("{before}{gap}{}", chords.trim_start());
    Ok(splice(text, vec![((start, end), own)]))
}

/// Drawn bar `bar`'s section (its index in `chart.sections`) and its place
/// in it.
fn place_of(chart: &Chart, bar: u32) -> Result<(usize, usize), ChartRefusal> {
    let mut left = bar.checked_sub(1).ok_or(ChartRefusal::NoSuchBar { bar })? as usize;
    for section in sections(chart) {
        let bars = chart.sections[section].measures().len();
        if left < bars {
            return Ok((section, left));
        }
        left -= bars;
    }
    Err(ChartRefusal::NoSuchBar { bar })
}

/// Typed words without what opens them: the verse they are of (`2. Then I
/// came`, from 1) and where in the bar they start, as a lane writes it
/// (`:2.5 Staying in…`, the "and" of 2), either one first.
fn opening_words(typed: &str) -> (usize, String, &str) {
    let (mut verse, mut at, mut words) = (1, String::new(), typed.trim());
    loop {
        let (first, rest) = words.split_once(' ').unwrap_or((words, ""));
        let number = first
            .strip_suffix('.')
            .filter(|n| n.len() == 1)
            .and_then(|n| n.parse().ok())
            .filter(|n| *n > 0);
        let place = first
            .strip_prefix(':')
            .filter(|place| !rest.is_empty() && !place.is_empty() && place.chars().all(|c| c.is_ascii_digit() || c == '.'));
        match (number, place) {
            (Some(number), _) => verse = number,
            (_, Some(place)) => at = format!(":{place}"),
            _ => return (verse, at, words),
        }
        words = rest.trim();
    }
}

fn set_lyric(text: &str, chart: &Chart, bar: u32, words: &str) -> Result<String, ChartRefusal> {
    let places = places(text, chart)?;
    let place = places.get(bar.wrapping_sub(1) as usize).ok_or(ChartRefusal::NoSuchBar { bar })?;
    let block = block(text, chart, place.section)?;
    let stamp = place.index + 1;
    // What a lane can't hold: its stamps' sign, a comment, a line break.
    let words: String = words.chars().filter(|c| !matches!(c, '@' | ';' | '\n' | '\r')).collect();
    let (verse, at, words) = opening_words(&words);
    let words = Some(words).filter(|words| *words != "-").unwrap_or_default();
    let verses = lanes(text, block);
    if verse > verses.len() + 1 && !words.is_empty() {
        return Err(ChartRefusal::CannotEdit {
            bar,
            why: format!("its section has no verse {} yet", verse - 1),
        });
    }
    match verses.get(verse - 1).copied() {
        Some(range) => {
            let words = words.to_owned();
            let lane = change_lane(&text[range.0..range.1], |lines| {
                drop_bar(lines, stamp);
                if words.is_empty() {
                    return;
                }
                let new = Stamp {
                    bar: stamp,
                    at: at.clone(),
                    words,
                };
                // A line of its own (a lane's line is a sung line), after the
                // last line with words before it.
                let before = lines.iter().rposition(|(_, stamps)| stamps.iter().any(|s| s.bar < stamp));
                lines.insert(before.map_or(0, |line| line + 1), (String::new(), vec![new]));
            });
            Ok(splice(text, vec![(range, lane)]))
        }
        None if words.is_empty() => Ok(text.to_owned()),
        None => {
            // A later verse goes under the ones there; the first after the
            // section's last bar.
            if let Some(&(start, end)) = verses.last() {
                let own = text[start..end].find("\n\n").map_or(end, |at| start + at + 1);
                let line = if text[start..own].ends_with('\n') { "" } else { "\n" };
                return Ok(splice(
                    text,
                    vec![((own, own), format!("{line}[lyrics {verse}]\n@{stamp}{at} {words}\n"))],
                ));
            }
            let last = places
                .iter()
                .filter(|other| other.section == place.section)
                .map(|other| other.line.1)
                .max()
                .unwrap_or(block.1);
            Ok(splice(text, vec![((last, last), format!("[lyrics lrc]\n@{stamp}{at} {words}\n"))]))
        }
    }
}

/// Whether `text` reads as a chart, or where it stops reading: the first
/// error the language's analysis finds (its line and column), else the
/// parser's own reason.
///
/// # Errors
///
/// [`ChartRefusal::DoesNotRead`], placed when the language can place it.
pub fn reads(text: &str) -> Result<(), ChartRefusal> {
    let Err(why) = read_chart(text) else { return Ok(()) };
    let analysis = keyflow_lang::text::ide::analyze(text);
    let first = analysis
        .diagnostics
        .iter()
        .find(|d| matches!(d.severity, keyflow_lang::text::ide::Severity::Error));
    Err(match first {
        // Placed by the language (some of its errors have no line: 0).
        Some(error) if error.range.line > 0 => ChartRefusal::DoesNotRead {
            line: error.range.line,
            column: error.range.column,
            why: error.message.clone(),
        },
        Some(error) => ChartRefusal::DoesNotRead {
            line: failing_paragraph(text),
            column: 1,
            why: error.message.clone(),
        },
        None => ChartRefusal::DoesNotRead {
            line: failing_paragraph(text),
            column: 1,
            why,
        },
    })
}

/// The first line of the paragraph (lines up to a blank one: a section, as
/// charts are written) whose addition stops `text` reading: where an error
/// the analysis doesn't place (a section's bar count) is. 0 when no prefix
/// reads at all but the whole of it is to blame.
fn failing_paragraph(text: &str) -> u32 {
    let lines: Vec<&str> = text.lines().collect();
    let mut start = 0;
    for (n, line) in lines.iter().enumerate() {
        let end = n + 1 == lines.len();
        if !line.trim().is_empty() && !end {
            continue;
        }
        let prefix = lines[..=n].join("\n") + "\n";
        if parse_chart(&prefix).is_err() {
            return u32::try_from(start + 1).unwrap_or(0);
        }
        start = n + 1;
    }
    0
}
