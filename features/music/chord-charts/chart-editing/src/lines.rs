//! The chart edits that write lines of their own rather than a bar's
//! chords: a bar's cue (a text cue before its chords, an instrument's on
//! the line above), a new section (its header and its empty bars), and
//! the header's lines (the title and subtitle, who wrote the chart down,
//! the count-in).

use chart::{ChartRefusal, HeaderField};
use chord_chart::Chart;
use keyflow_lang::edit::ChordBar;

use crate::text::{block, header, header_name, places, sections, splice};

/// A chart's header as its fields show it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Header {
    /// The title line, its subtitle taken out (`Fire - Nights Out`).
    pub title: String,
    /// `\subtitle`'s, else the title line's `(…)`.
    pub subtitle: String,
    /// Who wrote the chart down.
    pub credit: String,
    /// The count-in's bars, as written.
    pub count: String,
    /// The clef named on the header line, as written.
    pub clef: String,
}

/// The header of the chart `text`, as its fields show it.
#[must_use]
pub fn header_of(text: &str) -> Header {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with(';')).collect();
    let (name, had, rest) = title_parts(lines.first().copied().unwrap_or_default());
    let subtitle = lines.iter().find_map(|line| directive(line, "\\subtitle")).or(had).unwrap_or_default();
    let credit = lines
        .iter()
        .find(|line| line.to_lowercase().starts_with("transcribed by"))
        .map(|line| line["transcribed by".len()..].trim().to_owned())
        .unwrap_or_default();
    let count = lines.iter().find_map(|line| line.strip_prefix("Count ")).map(|n| n.trim().to_owned()).unwrap_or_default();
    // Above the first section only: a chart's `bass` further down is a cue.
    let clef = text
        .lines()
        .map(str::trim)
        .skip_while(|line| line.is_empty() || line.starts_with(';'))
        .skip(1)
        .take_while(|line| !line.is_empty())
        .find(|line| is_key_line(line))
        .and_then(|line| line.split_whitespace().find(|word| is_clef(word)))
        .unwrap_or_default()
        .to_owned();
    Header { title: format!("{name}{rest}"), subtitle: subtitle.to_owned(), credit, count, clef }
}

/// A clef as a header line names it.
pub(crate) fn is_clef(word: &str) -> bool {
    chart::CLEFS.contains(&word) || matches!(word, "perc" | "percussion")
}

/// Whether `line` is the header's line of key, tempo, meter and clef
/// (`#G 97bpm 4/4 treble`).
fn is_key_line(line: &str) -> bool {
    let is_meter = |word: &str| word.split_once('/').is_some_and(|(a, b)| a.parse::<u8>().is_ok() && b.parse::<u8>().is_ok());
    let is_tempo = |word: &str| word.strip_suffix("bpm").is_some_and(|bpm| bpm.parse::<f64>().is_ok());
    let is_key = |word: &str| chart::is_key(word.strip_prefix(['#', 'b']).unwrap_or(word));
    let mut words = line.split_whitespace().peekable();
    words.peek().is_some() && words.all(|word| is_meter(word) || is_tempo(word) || is_key(word) || is_clef(word))
}

/// A title line's parts: its name, its `(Subtitle)` if it has one, and
/// what follows the name (` - Artist`).
fn title_parts(line: &str) -> (&str, Option<&str>, &str) {
    let line = line.trim();
    let (named, rest) = line.split_at(line.find(" - ").unwrap_or(line.len()));
    match (named.find('('), named.rfind(')')) {
        (Some(open), Some(close)) if open < close => (named[..open].trim_end(), Some(named[open + 1..close].trim()), rest),
        _ => (named.trim_end(), None, rest),
    }
}

/// The value of the header directive `name` (`\subtitle`) if `line` is
/// it: `\subtitle "Live"` is `Live`.
fn directive<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let value = line.trim().strip_prefix(name)?;
    value.starts_with([' ', '\t']).then(|| value.trim().trim_matches('"'))
}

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

/// The instrument cue line (`@drums "Fill"`) above the line at `start`, its
/// dynamics between them or not, as a byte range, if there is one.
fn instrument_line_above(text: &str, start: usize) -> Option<(usize, usize)> {
    crate::marks::lines_above(text, start).into_iter().rfind(|(_, words)| words.starts_with('@')).map(|(range, _)| range)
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
            let value = value.replace('"', "");
            if value.is_empty() {
                return Err(ChartRefusal::NoName);
            }
            let (_, had, _) = title_parts(title.1);
            let (name, typed, rest) = title_parts(&value);
            let subtitled = head.iter().any(|(_, line)| directive(line, "\\subtitle").is_some());
            // A subtitle on the line stays there unless one was typed.
            let line = match (typed, had) {
                (None, Some(had)) if !subtitled => format!("{name} ({had}){rest}"),
                _ => value.clone(),
            };
            let mut edits = vec![(range(title), format!("{line}\n"))];
            if let Some(named) = head.iter().find(|(_, line)| directive(line, "\\title").is_some()) {
                edits.push((range(named), format!("\\title \"{name}\"\n")));
            }
            Ok(splice(text, edits))
        }
        HeaderField::Subtitle => {
            let title = title.ok_or(ChartRefusal::NoChart)?;
            let value = value.replace('"', "");
            let (name, _, rest) = title_parts(title.1);
            // Said once: in `\subtitle`, not also in the line's `(…)`.
            let mut edits = vec![(range(title), format!("{name}{rest}\n"))];
            let named = head.iter().find(|(_, line)| directive(line, "\\title").is_some());
            let subtitled = head.iter().find(|(_, line)| directive(line, "\\subtitle").is_some());
            let new = format!("\\subtitle \"{value}\"\n");
            match (subtitled, value.is_empty()) {
                (Some(line), true) => edits.push((range(line), String::new())),
                (Some(line), false) => edits.push((range(line), new)),
                (None, true) => {}
                // With the title as a directive too, as charts write it:
                // under the title line and who wrote it down.
                (None, false) => match named {
                    Some(line) => {
                        let at = range(line).1;
                        edits.push(((at, at), new));
                    }
                    None => {
                        let credit = head.iter().find(|(_, line)| line.trim().to_lowercase().starts_with("transcribed by"));
                        let at = range(credit.copied().unwrap_or(title)).1;
                        edits.push(((at, at), format!("\\title \"{name}\"\n{new}")));
                    }
                },
            }
            Ok(splice(text, edits))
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
        HeaderField::Clef => {
            if !value.is_empty() && !chart::CLEFS.contains(&value) {
                return Err(ChartRefusal::NotAMark { why: "a chart's clef is bass, treble, alto or tenor".to_owned() });
            }
            let title = title.ok_or(ChartRefusal::NoChart)?;
            // On the line that says the key and the meter; a chart with none
            // gets one, its meter said with it.
            match head.iter().skip(1).find(|(_, line)| is_key_line(line)) {
                Some(line) => {
                    let mut words: Vec<&str> = line.1.split_whitespace().filter(|word| !is_clef(word)).collect();
                    if !value.is_empty() {
                        words.push(value);
                    }
                    let new = if words.is_empty() { String::new() } else { format!("{}\n", words.join(" ")) };
                    Ok(splice(text, vec![(range(line), new)]))
                }
                None if value.is_empty() => Ok(text.to_owned()),
                None => {
                    let credit = head.iter().find(|(_, line)| line.trim().to_lowercase().starts_with("transcribed by"));
                    let at = range(credit.copied().unwrap_or(title)).1;
                    let (top, bottom) = chart.initial_time_signature.map_or((4, 4), |ts| (ts.numerator, ts.denominator));
                    Ok(splice(text, vec![((at, at), format!("{top}/{bottom} {value}\n"))]))
                }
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

