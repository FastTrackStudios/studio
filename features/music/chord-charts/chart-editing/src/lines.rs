//! The chart edits that write lines of their own rather than a bar's
//! chords: a bar's cue (a text cue before its chords, an instrument's on
//! the line above), a new section (its header and its empty bars), and
//! the header's lines (the title, who wrote the chart down, the count-in).

use chart::{ChartRefusal, HeaderField};
use chord_chart::Chart;
use keyflow_lang::edit::ChordBar;

use crate::text::{block, header, header_name, places, sections, splice};

/// Bar `bar`'s cue set to `cue` (blank: its cues gone). `@drums Fill` is
/// the drums' (`@drums "Fill"`, on the line above the bar); anything else
/// is the band's (`"Tracks only" C`, before the bar's chords).
pub fn set_cue(text: &str, chart: &Chart, bar: u32, cue: &str) -> Result<String, ChartRefusal> {
    let places = places(text, chart)?;
    let place = places.get(bar.wrapping_sub(1) as usize).ok_or(ChartRefusal::NoSuchBar { bar })?;
    let first_on_line = places.iter().position(|other| other.line == place.line) == Some(bar as usize - 1);
    if !first_on_line {
        return Err(ChartRefusal::CannotEdit { bar, why: "it shares its line with the bar before: a cue goes on a line's first bar".to_owned() });
    }
    let cue = cue.trim();
    let (start, end) = place.line;
    let line = &text[start..end];
    // The bar's own text cue taken off its line, and an instrument's cue
    // on the line above taken away.
    let bare = strip_text_cue(line);
    let above = instrument_line_above(text, start);
    let mut edits = Vec::new();
    let (line, instrument) = match cue.strip_prefix('@') {
        Some(rest) => {
            let (who, words) = rest.split_once(' ').unwrap_or((rest, ""));
            (bare.clone(), Some(format!("@{} \"{}\"\n", who.trim(), words.trim())))
        }
        None if cue.is_empty() => (bare.clone(), None),
        None => (format!("\"{cue}\" {bare}"), None),
    };
    // A new instrument line is written with the bar's line: one edit there.
    let line = match (above, instrument) {
        (Some(range), Some(new)) => {
            edits.push((range, new));
            line
        }
        (Some(range), None) if cue.is_empty() => {
            edits.push((range, String::new()));
            line
        }
        (None, Some(new)) => format!("{new}{line}"),
        _ => line,
    };
    edits.push(((start, end), line));
    Ok(splice(text, edits))
}

/// `line` without a text cue at its start (`"Tracks only" C` → `C`).
fn strip_text_cue(line: &str) -> String {
    let trimmed = line.trim_start();
    if let Some(rest) = trimmed.strip_prefix('"')
        && let Some(close) = rest.find('"')
    {
        return rest[close + 1..].trim_start().to_owned();
    }
    line.to_owned()
}

/// The instrument cue line (`@drums "Fill"`) right above the line at
/// `start`, as a byte range, if there is one.
fn instrument_line_above(text: &str, start: usize) -> Option<(usize, usize)> {
    if start == 0 {
        return None;
    }
    let before = &text[..start - 1];
    let from = before.rfind('\n').map_or(0, |n| n + 1);
    text[from..start].trim_start().starts_with('@').then_some((from, start))
}

/// A new section called `name` (a note in brackets after it) of `bars`
/// empty bars, after drawn section `after` (0: before the first).
pub fn add_section(text: &str, chart: &Chart, after: u32, name: &str, bars: u32) -> Result<String, ChartRefusal> {
    let drawn = sections(chart);
    let (name, note) = match name.trim().split_once('(') {
        Some((name, note)) => (name.trim(), format!(" ({}", note.trim())),
        None => (name.trim(), String::new()),
    };
    let meter_of = |s: usize| chart.sections[s].measures().last().map_or((4, 4), |m| if m.time_signature.0 == 0 { (4, 4) } else { m.time_signature });
    let (at, meter) = match after {
        0 => {
            let first = *drawn.first().ok_or(ChartRefusal::NoChart)?;
            (header(text, chart, first)?.0, meter_of(first))
        }
        n => {
            let s = *drawn.get(n as usize - 1).ok_or(ChartRefusal::NoSuchSection { section: n })?;
            (block(text, chart, s)?.1, meter_of(s))
        }
    };
    let new = section_text(name, &note, bars, meter)?;
    // A blank line between sections, either side.
    let before = &text[..at];
    let lead = if before.is_empty() || before.ends_with("\n\n") { "" } else if before.ends_with('\n') { "\n" } else { "\n\n" };
    let trail = if text[at..].trim().is_empty() || text[at..].starts_with('\n') { "" } else { "\n" };
    Ok(splice(text, vec![((at, at), format!("{lead}{new}{trail}"))]))
}

/// A chart's first section, in a chart with nothing written yet: under
/// the header a new chart starts with (an untitled chart in C at 120 in
/// 4/4, as Keyflow's new chart), the title and the rest set after.
pub fn first_section(name: &str, bars: u32) -> Result<String, ChartRefusal> {
    let (name, note) = match name.trim().split_once('(') {
        Some((name, note)) => (name.trim(), format!(" ({}", note.trim())),
        None => (name.trim(), String::new()),
    };
    Ok(format!("Untitled\n#C 120bpm 4/4\n\n{}", section_text(name, &note, bars, (4, 4))?))
}

/// A section's header (`name bars (note)`) and its bars, each empty.
fn section_text(name: &str, note: &str, bars: u32, meter: (u8, u8)) -> Result<String, ChartRefusal> {
    let empty = ChordBar::empty(meter).to_text().map_err(|why| ChartRefusal::CannotEdit { bar: 0, why })?;
    let mut new = format!("{} {bars}{note}\n", header_name(name));
    for _ in 0..bars {
        new.push_str(&empty);
        new.push('\n');
    }
    Ok(new)
}

/// The header line `field` written as `value` (blank: taken off; the title
/// stays).
pub fn set_header(text: &str, chart: &Chart, field: HeaderField, value: &str) -> Result<String, ChartRefusal> {
    let value = value.trim();
    let lines: Vec<(usize, &str)> = text.split_inclusive('\n').scan(0, |at, line| {
        let start = *at;
        *at += line.len();
        Some((start, line))
    }).collect();
    // The header: the lines before the first section (or the count-in).
    let first_section = sections(chart).first().map(|s| header(text, chart, *s)).transpose()?.map_or(text.len(), |(start, _)| start);
    let head: Vec<&(usize, &str)> = lines.iter().filter(|(start, line)| *start < first_section && !line.trim().is_empty() && !line.trim_start().starts_with(';')).collect();
    let range = |(start, line): &(usize, &str)| (*start, start + line.len());
    let title = head.first().copied();
    match field {
        HeaderField::Title => {
            let title = title.ok_or(ChartRefusal::NoChart)?;
            if value.is_empty() {
                return Err(ChartRefusal::NoName);
            }
            Ok(splice(text, vec![(range(title), format!("{value}\n"))]))
        }
        HeaderField::Credit => {
            let credit = head.iter().find(|(_, line)| line.trim().to_lowercase().starts_with("transcribed by"));
            let named = value.strip_prefix("Transcribed By").or_else(|| value.strip_prefix("Transcribed by")).unwrap_or(value).trim();
            let new = if named.is_empty() { String::new() } else { format!("Transcribed By {named}\n") };
            match (credit, title) {
                (Some(credit), _) => Ok(splice(text, vec![(range(credit), new)])),
                (None, Some(title)) => {
                    let at = range(title).1;
                    Ok(splice(text, vec![((at, at), new)]))
                }
                (None, None) => Err(ChartRefusal::NoChart),
            }
        }
        HeaderField::CountIn => {
            let bars: u8 = if value.is_empty() { 0 } else { value.parse().map_err(|_| ChartRefusal::NotAMark { why: "a count-in is 0 to 8 bars".to_owned() })? };
            let count = lines.iter().find(|(_, line)| line.trim_start().starts_with("Count ") && line.split_whitespace().nth(1).is_some_and(|n| n.parse::<u8>().is_ok()));
            let new = if bars == 0 { String::new() } else { format!("Count {bars}\n") };
            match count {
                Some(found) => {
                    // A count-in taken off takes the blank line after it too.
                    let (start, mut end) = range(found);
                    if new.is_empty() && text[end..].starts_with('\n') {
                        end += 1;
                    }
                    Ok(splice(text, vec![((start, end), new)]))
                }
                None if bars == 0 => Ok(text.to_owned()),
                None => Ok(splice(text, vec![((first_section, first_section), format!("{new}\n"))])),
            }
        }
    }
}

