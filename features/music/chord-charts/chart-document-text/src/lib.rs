//! Keyflow `.kf` text read into the typed chart ([`ChartDocument`]) and
//! written back from it. Pure code: no I/O, no service, no process-wide
//! state.
//!
//! - **Where a bar starts and ends is the parser's** (`keyflow-lang`): each
//!   bar's own text is read into [`Event`]s, a chord's push, marks, length
//!   and cue each a field of its own.
//! - **Nothing is lost.** What isn't typed yet is kept as written: a line
//!   before a bar (`dyn mf`, `@keys "Pad"`, `hairpin < 1..4`) in
//!   [`Bar::before`], a token in a bar (`<< … >>`, `~`, `->84bpm`, `^"Lift"`,
//!   `\stop`, `%`, `.`, `|:`) as [`Event::Raw`], lines after a section's bars
//!   (a `[lyrics lrc]` lane) in [`Section::after`]. A header line it doesn't
//!   know is a setting with no name, written back as it was.
//! - **A recall is a link.** A section with no body of its own (`CH` under
//!   a chorus already written) or one headed `X n = Y` / `X n = Y k` is
//!   linked to the section it plays again (the latest written of that type,
//!   or the `k`-th written): that one is the [`Content`]'s home, its bars
//!   the content's, and each `bar N: …` line under the link an
//!   [`Override`]. A recall whose count isn't its home's (`INST 4 = VS` of a
//!   16-bar verse) keeps explicit copied bars. The bars `x2` at a line's end
//!   makes are bars of one section, and are written out, their events
//!   copied. `%` and `.` are kept as [`Event::Raw`]: written alone on their
//!   line they read the same. A bar with no text of its own (one a section
//!   header's count pads, one a chord is held into) has no events and is
//!   written as nothing, so the parser makes it again.
//! - **[`write`] is canonical**: the header, `Count`, then each section
//!   headed `<name> <bars> (note) <key>`, one bar a line; a linked section
//!   that isn't its content's home headed `… = <home's name> <ordinal>`
//!   (no ordinal when the home is the latest written of its type), then
//!   one `bar N: …` line per override. Reading what it writes and writing
//!   again gives the same text.
//!
//! - **A line written with barlines keeps them** (`|: C | G :| F C`): its
//!   bars are read by its barlines (`F C` one bar), so a barline between
//!   bars opens the next bar as [`Event::Raw`] and [`write`] keeps that bar
//!   on the same line. A plain `|` at a line's start or end isn't kept: a
//!   line break is a barline.
//!
//! The header's clef word (`treble` on line 2) is kept as the setting
//! `clef` and written back on line 2.

use chart_document::{
    Bar, BarId, ChartDocument, Chord, ChordId, Content, ContentId, Event, Header, Length, Link, Marks, Meter, Override, Push, Section,
    SectionId,
};
use chord_chart::chart::Measure;
use chord_chart::sections::SectionType;
use chord_chart::syntax::comment_start;
use std::collections::{BTreeSet, HashMap};

use keyflow_lang::text::chart::read_chart;
use marker::MarkId;

#[cfg(test)]
mod tests;

/// The chart `text` reads as, its sections not yet bound to regions: each
/// section's `region` is `MarkId(0)` and `names[i]` is the name section `i`
/// is headed with (`VS`, `CH`, `[Tag]`).
#[derive(Debug, Clone, PartialEq)]
pub struct Read {
    pub document: ChartDocument,
    pub names: Vec<String>,
}

/// The chart `text` is, every section, bar and chord given an id from
/// `fresh`.
///
/// # Errors
///
/// The text doesn't read, as the parser says.
pub fn read(text: &str, fresh: &mut dyn FnMut() -> u64) -> Result<Read, String> {
    let (mut document, names) = parse(text)?;
    number(&mut document, None, fresh);
    Ok(Read { document, names })
}

/// As [`read`], keeping `previous`'s ids for what's in the same place
/// (section `i`, bar `j`, chord `k`): the Text panel's typing must not
/// renumber the chart. Only what's new takes an id from `fresh`.
///
/// # Errors
///
/// The text doesn't read, as the parser says.
pub fn reread(text: &str, previous: &ChartDocument, fresh: &mut dyn FnMut() -> u64) -> Result<Read, String> {
    let (mut document, names) = parse(text)?;
    number(&mut document, Some(previous), fresh);
    Ok(Read { document, names })
}

/// The chart as Keyflow text, canonical: the header, then each section
/// headed `<name> <bars>` (its name `name_of(section.region)`, `[Section]`
/// when that has none), one bar a line, its `before` lines above it, the
/// section's `after` lines after its bars. A linked section that isn't its
/// content's home is headed `… = <home> <ordinal>` and written as its
/// overrides (`bar N: …`), or, when its home can't be named so the parser
/// finds it (a custom section that isn't the latest of its name), as its
/// bars.
#[must_use]
pub fn write(document: &ChartDocument, name_of: &dyn Fn(MarkId) -> Option<String>) -> String {
    let names: Vec<String> = document
        .sections
        .iter()
        .map(|section| name_of(section.region).unwrap_or_else(|| String::from("[Section]")))
        .collect();
    let references = references(document, &names);
    let mut out = String::new();
    write_header(&document.header, &mut out);
    for ((section, name), reference) in document.sections.iter().zip(&names).zip(&references) {
        out.push('\n');
        let bars = document.bars_of(section);
        out.push_str(&heading(name, section, bars.len()));
        match (reference, &section.link) {
            (Some(reference), Some(link)) => {
                out.push_str(&format!(" = {reference}\n"));
                for over in &link.overrides {
                    let line = bar_line(&over.with);
                    if !line.is_empty() {
                        out.push_str(&format!("bar {}: {line}\n", over.bar + 1));
                    }
                }
            }
            _ => {
                out.push('\n');
                write_bars(&bars, &mut out);
            }
        }
        for line in &section.after {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// One bar a line, its `before` lines above it, a bar opened with a
/// barline on the line of the bar before.
fn write_bars(bars: &[Bar], out: &mut String) {
    let mut after_bar = false;
    for (at, bar) in bars.iter().enumerate() {
        for line in &bar.before {
            out.push_str(line);
            out.push('\n');
            after_bar = false;
        }
        let line = bar_line(bar);
        if line.is_empty() {
            continue;
        }
        if after_bar && joins(bar) {
            out.pop();
            out.push(' ');
        }
        out.push_str(&line);
        // `C F` alone would be two bars.
        let alone = !(after_bar && joins(bar)) && bars.get(at + 1).is_none_or(|next| !joins(next));
        if alone && shares_by_its_barlines(bar) {
            // Before a comment, which would take it for its own.
            let own = out.len() - line.len();
            let ends = comment_start(&line).map_or(line.len(), |at| line[..at].trim_end().len());
            out.insert_str(own + ends, " |");
        }
        out.push('\n');
        after_bar = true;
    }
}

/// For each section, what its header names after `=`: for a linked section
/// that isn't its content's home, the home's name, numbered among the
/// sections of its type written before (`CH 1`) unless it's the latest
/// (`CH`). `None`: it's written with bars of its own (a home, a section not
/// linked, a link whose home the parser couldn't be pointed at).
fn references(document: &ChartDocument, names: &[String]) -> Vec<Option<String>> {
    let kinds: Vec<Option<String>> = names.iter().map(|name| kind_of(name)).collect();
    let mut out: Vec<Option<String>> = Vec::with_capacity(names.len());
    for (i, section) in document.sections.iter().enumerate() {
        let home = section
            .link
            .as_ref()
            .and_then(|link| document.home_of(link.content))
            .filter(|home| *home != section.id)
            .and_then(|home| document.sections.iter().position(|s| s.id == home));
        let reference = home.and_then(|home| {
            let kind = kinds[home].as_ref()?;
            // The sections the parser keeps as written, of the home's type.
            let written: Vec<usize> = (0..i).filter(|&j| out[j].is_none() && kinds[j].as_ref() == Some(kind)).collect();
            let ordinal = written.iter().position(|&j| j == home)? + 1;
            let name = &names[home];
            let (reference, expected) = if written.last() == Some(&home) {
                (name.clone(), kind.clone())
            } else {
                (format!("{name} {ordinal}"), format!("{kind} {ordinal}"))
            };
            // Read back as the parser reads it, or not written as a link.
            let header = format!("{} = {reference}", heading(&names[i], section, 1));
            let read = SectionType::parse_with_measure_count(&header)?.same_as?;
            (read.full_name() == expected).then_some(reference)
        });
        out.push(reference);
    }
    out
}

/// The type a section headed `name` is of, as the parser keys what it
/// recalls (`Chorus`, `Pre-Chorus`, a custom section's own name).
fn kind_of(name: &str) -> Option<String> {
    SectionType::parse_with_measure_count(name).map(|parsed| parsed.section_type.full_name())
}

// ---------------------------------------------------------------- reading

/// The chart `text` is, every id 0, and each section's name as headed.
/// Where something of the chart is written: a byte range of its text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub what: Placed,
    pub start: usize,
    pub end: usize,
}

/// What a [`Place`] is the text of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placed {
    /// A section's header (from 1, as the page counts them).
    Section { section: u32 },
    /// A bar's own text (the page's bar number: from 1, the count-in not counted).
    Bar { bar: u32 },
    /// The `chord`-th chord written in `bar` (from 0).
    Chord { bar: u32, chord: usize },
}

/// Where each section header, bar and chord of `text` is written: what
/// the chart and the Text panel select each other by. A bar with no text
/// of its own (a recalled section's, a repeat's) has none.
///
/// # Errors
///
/// The text doesn't read, as the parser says.
pub fn places(text: &str) -> Result<Vec<Place>, String> {
    let chart = read_chart(text)?;
    let bodies = Bodies::of(text, &chart);
    let mut out = Vec::new();
    let mut bar = 0_u32;
    let mut section_number = 0_u32;
    for chart_section in &chart.sections {
        let measures = chart_section.measures();
        if chart_section.section.section_type.is_compact() {
            continue;
        }
        section_number += 1;
        if let Some(span) = chart_section.source_span {
            let end = text
                .get(span.start..span.start + span.len)
                .map_or(span.start + span.len, |head| span.start + head.trim_end().len());
            out.push(Place {
                what: Placed::Section { section: section_number },
                start: span.start,
                end,
            });
        }
        let (head, body_start, body_end) = bodies.of_section(chart_section);
        let mut parts = own_parts(text, measures);
        if same_as(head).is_some() {
            // Under a link, only its overrides are bars of its own.
            parts.iter_mut().for_each(|part| *part = None);
            for line in override_lines(text, body_start, body_end) {
                if let Some(part) = parts.get_mut(line.bar) {
                    *part = Some(line.line);
                }
            }
        }
        let overridden = |start: usize| text.get(start..).and_then(override_bar_start).map_or(start, |at| start + at);
        for part in parts {
            bar += 1;
            let Some((start, end)) = part else { continue };
            out.push(Place {
                what: Placed::Bar { bar },
                start,
                end,
            });
            let own = overridden(start).min(end);
            let mut chord = 0;
            for (at, token) in token_spans(text.get(own..end).unwrap_or_default()) {
                if chord_of(token).is_some() {
                    out.push(Place {
                        what: Placed::Chord { bar, chord },
                        start: own + at,
                        end: own + at + token.len(),
                    });
                    chord += 1;
                }
            }
        }
    }
    Ok(out)
}

/// Where each section's header and body are in the chart's text.
struct Bodies<'a> {
    text: &'a str,
    /// Where each section starts: its header, or the line of its first bar.
    starts: Vec<usize>,
    header_end: usize,
}

impl<'a> Bodies<'a> {
    fn of(text: &'a str, chart: &chord_chart::chart::Chart) -> Self {
        let starts: Vec<usize> = chart
            .sections
            .iter()
            .filter_map(|section| section.source_span.map(|span| span.start).or_else(|| first_line(text, section)))
            .collect();
        // Bars under no heading: the header ends where the line of the first begins.
        let header_end = starts.first().copied().unwrap_or(text.len());
        Bodies { text, starts, header_end }
    }

    /// The section's header line, and where its body starts and ends.
    fn of_section(&self, section: &chord_chart::chart::ChartSection) -> (&'a str, usize, usize) {
        let head_span = section.source_span;
        let head = head_span.map_or("", |span| self.text.get(span.start..span.start + span.len).unwrap_or_default());
        let body_start = head_span.map_or_else(
            || first_line(self.text, section).unwrap_or(self.header_end),
            |span| span.start + span.len,
        );
        let body_end = self
            .starts
            .iter()
            .copied()
            .find(|&start| start > body_start)
            .unwrap_or(self.text.len());
        (head, body_start, body_end)
    }
}

/// Where the line of the first bar of a section under no heading begins.
fn first_line(text: &str, section: &chord_chart::chart::ChartSection) -> Option<usize> {
    let bar = section.measures().iter().find_map(|bar| Some(bar.source_span?.start))?;
    let line = text.get(..bar)?.rfind('\n').map_or(0, |end| end + 1);
    // On the first line it is a name (`A`).
    (line > 0).then_some(line)
}

/// The section a header's `= X` (`= CH 1`) names, as the parser reads it.
fn same_as(head: &str) -> Option<SectionType> {
    SectionType::parse_with_measure_count(head.trim()).and_then(|parsed| parsed.same_as)
}

/// A `bar N: …` line under a link: the bar it overrides (from 0), the
/// line, and its bar's text, as byte ranges of the chart's text.
struct OverrideLine {
    bar: usize,
    line: (usize, usize),
    own: (usize, usize),
}

/// The `bar N: …` lines between `start` and `end`, as `keyflow-lang`'s
/// parser reads them (`bar` in any case, `N` from 1).
fn override_lines(text: &str, start: usize, end: usize) -> Vec<OverrideLine> {
    let mut out = Vec::new();
    let mut at = start;
    for line in text.get(start..end).unwrap_or_default().split_inclusive('\n') {
        let line_start = at;
        at += line.len();
        let Some((from, to)) = trimmed(text, line_start, line_start + line.trim_end().len()) else {
            continue;
        };
        let Some((bar, own)) = text
            .get(from..to)
            .and_then(|line| override_of(line).map(|(bar, own)| (bar, from + own)))
        else {
            continue;
        };
        if let Some(own) = trimmed(text, own, to) {
            out.push(OverrideLine {
                bar,
                line: (from, to),
                own,
            });
        }
    }
    out
}

/// `bar N: …`: the bar (from 0) and where its text starts in `line`.
fn override_of(line: &str) -> Option<(usize, usize)> {
    let own = override_bar_start(line)?;
    let number = line.get(4..own - 1)?.trim().parse::<usize>().ok()?;
    Some((number.checked_sub(1)?, own))
}

/// Where the bar's text of a `bar N: …` line starts, past the `:`.
fn override_bar_start(line: &str) -> Option<usize> {
    line.get(..4).filter(|word| word.eq_ignore_ascii_case("bar "))?;
    let colon = line.find(':')?;
    line.get(4..colon)?.trim().parse::<usize>().ok().filter(|bar| *bar > 0)?;
    Some(colon + 1)
}

/// [`tokens`], each with where it starts in `text`.
fn token_spans(text: &str) -> Vec<(usize, &str)> {
    tokens(text)
        .into_iter()
        .map(|token| {
            // A token is a slice of `text`: its place is its pointer's.
            let at = token.as_ptr() as usize - text.as_ptr() as usize;
            (at, token)
        })
        .collect()
}

fn parse(text: &str) -> Result<(ChartDocument, Vec<String>), String> {
    let mut chart = read_chart(text)?;
    let apart = music_off_its_headings(text, &chart);
    let text = apart.as_deref().unwrap_or(text);
    if apart.is_some() {
        chart = read_chart(text)?;
    }
    let bodies = Bodies::of(text, &chart);
    let mut header = read_header(text.get(..bodies.header_end).unwrap_or_default());
    header.count_in = chart
        .sections
        .iter()
        .find(|section| section.section.section_type.is_compact())
        .map_or(0, |count| {
            u32::try_from(count.section.measure_count.unwrap_or_else(|| count.measures().len())).unwrap_or(u32::MAX)
        });

    let mut sections: Vec<Section> = Vec::new();
    let mut names = Vec::new();
    // Every bar of the chart (a count-in's too), as `(section, bar)` here:
    // what `Measure::replays` and `plays_back` count in.
    let mut every: Vec<Option<(usize, usize)>> = Vec::new();
    // The sections written with bars of their own, as the parser keeps
    // them to recall: under their type (the latest) and numbered (`Chorus 1`).
    let mut written: HashMap<String, usize> = HashMap::new();
    let mut counts: HashMap<String, usize> = HashMap::new();
    // Each linked section: it, the section it plays, its overrides.
    let mut links: Vec<(usize, usize, Vec<Override>)> = Vec::new();
    for chart_section in &chart.sections {
        let measures = chart_section.measures();
        if chart_section.section.section_type.is_compact() {
            every.extend(std::iter::repeat_n(None, measures.len()));
            continue;
        }
        let (head, body_start, body_end) = bodies.of_section(chart_section);
        let heading = read_heading(head);
        let mut section = Section {
            id: SectionId(0),
            region: MarkId(0),
            note: heading.note,
            key: heading.key,
            bars: Vec::new(),
            link: None,
            after: Vec::new(),
        };
        let parts = own_parts(text, measures);
        let here = sections.len();
        for (measure, part) in measures.iter().zip(&parts) {
            let bar = match part {
                Some((start, end)) => read_bar(text.get(*start..*end).unwrap_or_default()),
                None => {
                    let at = every.len();
                    let copied = measure
                        .replays
                        .map(|bar| (bar, true))
                        .or_else(|| measure.plays_back.and_then(|back| at.checked_sub(back)).map(|bar| (bar, false)));
                    copied
                        .and_then(|(bar, recalled)| {
                            let (s, b) = every.get(bar).copied().flatten()?;
                            let from = if s == here {
                                section.bars.get(b)
                            } else {
                                sections.get(s).and_then(|section| section.bars.get(b))
                            };
                            from.map(|from| Bar {
                                before: if recalled { from.before.clone() } else { Vec::new() },
                                ..from.clone()
                            })
                        })
                        .unwrap_or_else(empty_bar)
                }
            };
            every.push(Some((here, section.bars.len())));
            section.bars.push(bar);
        }
        let kind = chart_section.section.section_type.full_name();
        let recalls = same_as(head);
        let own = parts.iter().any(Option::is_some);
        let home = (!own)
            .then(|| written.get(&recalls.as_ref().map_or_else(|| kind.clone(), SectionType::full_name)))
            .flatten()
            .copied()
            .filter(|&home| sections[home].bars.len() == section.bars.len());
        match home {
            Some(home) => {
                let overrides = if recalls.is_some() {
                    override_lines(text, body_start, body_end)
                } else {
                    Vec::new()
                };
                let overrides: Vec<Override> = overrides
                    .iter()
                    .filter(|line| line.bar < section.bars.len())
                    .map(|line| Override {
                        bar: line.bar,
                        with: read_bar(text.get(line.own.0..line.own.1).unwrap_or_default()),
                    })
                    .collect();
                section.after = text
                    .get(body_start..body_end)
                    .unwrap_or_default()
                    .lines()
                    .filter(|line| recalls.is_none() || override_of(line.trim()).is_none())
                    .filter_map(loose_line)
                    .collect();
                links.push((here, home, overrides));
            }
            None => place_loose(text, body_start, body_end, &parts, &mut section),
        }
        if own {
            let count = counts.entry(kind.clone()).or_insert(0);
            *count += 1;
            written.insert(format!("{kind} {count}"), here);
            written.insert(kind, here);
        }
        sections.push(section);
        // A section nobody headed is headed when it's written.
        names.push(if heading.name.is_empty() {
            chart_section.section.section_type.abbreviation()
        } else {
            heading.name
        });
    }
    let contents = link(&mut sections, links);
    Ok((
        ChartDocument {
            header,
            sections,
            contents,
        },
        names,
    ))
}

/// Each `(section, home, overrides)` linked: every home's bars made a
/// content (numbered from 0 in the homes' order, for [`number`] to give
/// ids), the home and each section that plays it linked to it.
fn link(sections: &mut [Section], links: Vec<(usize, usize, Vec<Override>)>) -> Vec<Content> {
    let mut homes: Vec<usize> = links.iter().map(|(_, home, _)| *home).collect();
    homes.sort_unstable();
    homes.dedup();
    let mut contents = Vec::with_capacity(homes.len());
    for (k, &home) in homes.iter().enumerate() {
        let content = ContentId(k as u64);
        contents.push(Content {
            id: content,
            bars: std::mem::take(&mut sections[home].bars),
        });
        sections[home].link = Some(Link {
            content,
            overrides: Vec::new(),
        });
    }
    for (section, home, overrides) in links {
        let k = homes.binary_search(&home).expect("every home is in `homes`: made from `links`");
        sections[section].bars.clear();
        sections[section].link = Some(Link {
            content: ContentId(k as u64),
            overrides,
        });
    }
    contents
}

fn empty_bar() -> Bar {
    Bar {
        id: BarId(0),
        events: Vec::new(),
        meter: None,
        before: Vec::new(),
    }
}

/// Each measure's own text, as a byte range of the chart's text: its
/// span, or when bars share one (a chord held over the barline), the part
/// that starts in it. `None`: it has no text of its own.
fn own_parts(text: &str, measures: &[chord_chart::Measure]) -> Vec<Option<(usize, usize)>> {
    let mut out = Vec::with_capacity(measures.len());
    let mut i = 0;
    while i < measures.len() {
        let Some(span) = measures[i].source_span else {
            out.push(None);
            i += 1;
            continue;
        };
        let group = measures[i..]
            .iter()
            .take_while(|m| m.source_span.is_some_and(|s| s.start == span.start && s.len == span.len))
            .count();
        let end = span.start + span.len;
        // A long rest (`R1*4`) is its first bar's to write; the parser makes
        // the others again.
        if measures[i].rest_run.is_some() {
            out.push(trimmed(text, span.start, end));
            out.extend(std::iter::repeat_n(None, group - 1));
            i += group;
            continue;
        }
        let mut cursor = span.start;
        for (k, measure) in measures[i..i + group].iter().enumerate() {
            let (start, stop) = match measure.own_part {
                Some(own) => (span.start + own.start, span.start + own.start + own.len),
                None if k + 1 == group => (cursor, end),
                None => (cursor, cursor),
            };
            cursor = stop;
            out.push(trimmed(text, start, stop));
        }
        i += group;
    }
    out
}

/// `start..end` of `text` without the whitespace around it; `None` if
/// nothing is left.
fn trimmed(text: &str, start: usize, end: usize) -> Option<(usize, usize)> {
    let part = text.get(start..end)?;
    let lead = part.len() - part.trim_start().len();
    let trail = part.len() - part.trim_end().len();
    (lead < part.len()).then_some((start + lead, end - trail))
}

/// The text of a section that isn't any bar's own: whole lines go before
/// the bar after them (after the section's bars when none follows), a
/// token beside a bar into its events (`|:` into the bar after it). `x2`
/// and `|` are not kept: the bars `x2` makes are, and a bar is a line.
fn place_loose(text: &str, body_start: usize, body_end: usize, parts: &[Option<(usize, usize)>], section: &mut Section) {
    let owned: Vec<(usize, usize, usize)> = parts
        .iter()
        .enumerate()
        .filter_map(|(bar, part)| part.map(|(start, end)| (start, end, bar)))
        .collect();
    let mut lines: Vec<String> = Vec::new();
    let mut cursor = body_start;
    let mut previous: Option<usize> = None;
    for &(start, end, bar) in &owned {
        let gap = text.get(cursor..start).unwrap_or_default();
        match (gap.find('\n'), gap.rfind('\n')) {
            (Some(first), Some(last)) => {
                if let Some(previous) = previous {
                    trailing(&gap[..first], &mut section.bars[previous]);
                } else {
                    lines.extend(loose_line(&gap[..first]));
                }
                lines.extend(gap[first..last].lines().filter_map(loose_line));
                section.bars[bar].before.append(&mut lines);
                leading(&gap[last..], &mut section.bars[bar]);
            }
            _ => match previous {
                // Between two bars on one line: a barline (`|`, `:|`, `|:`)
                // opens the next bar, and keeps it on this line.
                Some(previous) => {
                    let mut opening = 0;
                    for token in tokens(gap) {
                        if is_barline(token) {
                            section.bars[bar].events.insert(opening, raw(token));
                            opening += 1;
                        } else if kept(token) {
                            section.bars[previous].events.push(raw(token));
                        }
                    }
                }
                None => {
                    section.bars[bar].before.append(&mut lines);
                    leading(gap, &mut section.bars[bar]);
                }
            },
        }
        cursor = end;
        previous = Some(bar);
    }
    let rest = text.get(cursor..body_end).unwrap_or_default();
    let rest = match (previous, rest.find('\n')) {
        (Some(previous), Some(first)) => {
            trailing(&rest[..first], &mut section.bars[previous]);
            &rest[first..]
        }
        (Some(previous), None) => {
            trailing(rest, &mut section.bars[previous]);
            ""
        }
        (None, _) => rest,
    };
    lines.extend(rest.lines().filter_map(loose_line));
    if previous.is_none() {
        // No bar of its own (a recalled section): its lines before a lyric
        // lane go before its first bar.
        let lane = lines.iter().position(|line| line.starts_with('[')).unwrap_or(lines.len());
        if let Some(first) = section.bars.first_mut() {
            first.before.extend(lines.drain(..lane));
        }
    }
    section.after = lines;
}

fn loose_line(line: &str) -> Option<String> {
    let line = line.trim();
    (!line.is_empty()).then(|| line.to_owned())
}

/// Whether a token beside a bar is kept: `x2` and a plain barline aren't.
fn kept(token: &str) -> bool {
    let repeat = token
        .strip_prefix(['x', 'X'])
        .is_some_and(|n| n == "^" || (!n.is_empty() && n.chars().all(|c| c.is_ascii_digit())));
    !repeat && token != "|"
}

/// A barline written between bars (`|`, `:|`, `|:`, `||`).
fn is_barline(token: &str) -> bool {
    token.contains('|') && token.chars().all(|c| c == '|' || c == ':')
}

/// Whether `bar` is written on the line of the bar before it: it opens
/// with a barline that isn't a line's `|:` (a line written `C | G :| F C`
/// reads its bars by its barlines, `F C` one bar).
fn joins(bar: &Bar) -> bool {
    bar.before.is_empty() && matches!(bar.events.first(), Some(Event::Raw { text }) if is_barline(text) && text != "|:")
}

/// Whether `bar`'s chords say no lengths (`C F`), so only a barline makes
/// them one bar.
fn shares_by_its_barlines(bar: &Bar) -> bool {
    let played = |event: &&Event| matches!(event, Event::Chord(_) | Event::Rest { .. });
    let chords = bar.events.iter().any(|event| matches!(event, Event::Chord(_)));
    let comment = |event: &&Event| matches!(event, Event::Raw { text } if text.starts_with(';'));
    chords
        && bar.events.iter().filter(played).count() > 1
        && bar.events.iter().take_while(|event| !comment(event)).all(|event| match event {
            Event::Chord(chord) => chord.length.0.is_empty(),
            Event::Rest { .. } => true,
            Event::Raw { text } => {
                !text.starts_with('/') && !text.contains('|') && !["<<", "m{", "("].iter().any(|opens| text.starts_with(opens))
            }
        })
}

fn trailing(text: &str, bar: &mut Bar) {
    bar.events.extend(tokens(text).into_iter().filter(|token| kept(token)).map(raw));
}

fn leading(text: &str, bar: &mut Bar) {
    let found: Vec<Event> = tokens(text).into_iter().filter(|token| kept(token)).map(raw).collect();
    bar.events.splice(0..0, found);
}

fn raw(token: &str) -> Event {
    Event::Raw { text: token.to_owned() }
}

/// A bar's own text, read.
fn read_bar(text: &str) -> Bar {
    let mut bar = empty_bar();
    let mut cue: Option<&str> = None;
    // A line's `x2` is in its last bar's text, and the bars it makes are written.
    for token in tokens(text).into_iter().filter(|token| kept(token)) {
        if bar.meter.is_none()
            && let Some(meter) = meter_of(token)
        {
            bar.meter = Some(meter);
            continue;
        }
        if let Some(mut chord) = chord_of(token) {
            chord.cue = cue.take().map(|cue| cue[1..cue.len() - 1].to_owned());
            bar.events.push(Event::Chord(chord));
            continue;
        }
        if let Some(cue) = cue.take() {
            bar.events.push(raw(cue));
        }
        if token.len() >= 2 && token.starts_with('"') && token.ends_with('"') {
            cue = Some(token);
            continue;
        }
        let last = bar.events.last_mut();
        if let Some(Event::Chord(chord)) = last {
            if token.chars().all(|c| c == '/') && chord.length.0.chars().all(|c| c == '/' || c == ' ') {
                if !chord.length.0.is_empty() {
                    chord.length.0.push(' ');
                }
                chord.length.0.push_str(token);
                continue;
            }
            let mark = match token {
                // On a pushed chord it's the beat's, and the mark (`>'C`) the push's.
                "\\accent" if chord.push.as_ref().is_none_or(|push| !push.early) => Some(&mut chord.marks.accent),
                "\\staccato" => Some(&mut chord.marks.staccato),
                "\\marcato" => Some(&mut chord.marks.marcato),
                "\\fermata" => Some(&mut chord.marks.fermata),
                _ => None,
            };
            if let Some(mark) = mark {
                *mark = true;
                continue;
            }
        }
        match rest_of(token) {
            Some(length) => bar.events.push(Event::Rest { length }),
            None => bar.events.push(raw(token)),
        }
    }
    if let Some(cue) = cue {
        bar.events.push(raw(cue));
    }
    bar
}

/// The tokens of a bar's text: a `<< … >>` block, a `"…"` cue, an `m{ … }`
/// melody or a `;` comment each one token.
fn tokens(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        let skipped = rest.len() - rest.trim_start().len();
        at += skipped;
        if at >= text.len() {
            break;
        }
        let rest = &text[at..];
        let len = if let Some(block) = rest.strip_prefix("<<") {
            block.find(">>").map_or(rest.len(), |end| end + 4)
        } else if rest.starts_with(';') {
            rest.find('\n').unwrap_or(rest.len())
        } else {
            word_len(rest)
        };
        out.push(rest[..len].trim_end());
        at += len.max(1);
    }
    out
}

/// How long the word `text` starts with is: to whitespace, a `"…"` or
/// `{…}` inside it whole.
fn word_len(text: &str) -> usize {
    let mut chars = text.char_indices();
    while let Some((i, c)) = chars.next() {
        let close = match c {
            c if c.is_whitespace() => return i,
            '"' => '"',
            '{' => '}',
            _ => continue,
        };
        for (_, inner) in chars.by_ref() {
            if inner == close {
                break;
            }
        }
    }
    text.len()
}

/// `!T3/4` (this bar only) or `T7/8` (from here on).
fn meter_of(token: &str) -> Option<Meter> {
    let (once, rest) = match token.strip_prefix("!T") {
        Some(rest) => (true, rest),
        None => (false, token.strip_prefix('T')?),
    };
    let (numerator, denominator) = fraction(rest)?;
    Some(Meter {
        numerator,
        denominator,
        once,
    })
}

fn fraction(text: &str) -> Option<(u8, u8)> {
    let (top, bottom) = text.split_once('/')?;
    Some((top.parse().ok()?, bottom.parse().ok()?))
}

/// A rest, `r2`: its length as a note value (`_2`).
fn rest_of(token: &str) -> Option<Length> {
    let value = token.strip_prefix('r')?;
    let (taken, left) = note_value(value)?;
    left.is_empty().then(|| Length(format!("_{taken}")))
}

/// A note value without its `_` at the start of `text` (`4.`, `8t`): it
/// and what follows.
fn note_value(text: &str) -> Option<(&str, &str)> {
    let digits = text.chars().take_while(char::is_ascii_digit).count();
    if digits == 0 {
        return None;
    }
    let dots = text[digits..].chars().take_while(|&c| c == '.').count();
    let mut end = digits + dots;
    if text[end..].starts_with('t') {
        end += 1;
    }
    Some(text.split_at(end))
}

/// A chord token: marks (`>` `.`), a push (`'` `''` `'t` `'_4`), the
/// symbol, a note value (`_4.`) and a pull (`'`, `'_4`). `None`: it isn't
/// one this can type, and is kept as written.
fn chord_of(token: &str) -> Option<Chord> {
    let mut marks = Marks::default();
    let mut rest = token;
    loop {
        if let Some(after) = rest.strip_prefix('>') {
            marks.accent = true;
            rest = after;
        } else if let Some(after) = rest.strip_prefix('.').filter(|after| !after.is_empty()) {
            marks.staccato = true;
            rest = after;
        } else {
            break;
        }
    }
    let mut push = None;
    if rest.starts_with('\'') {
        let (amount, after) = push_amount(rest)?;
        push = Some(Push { early: true, amount });
        rest = after;
    }
    let end = rest.find(['_', '\'']).unwrap_or(rest.len());
    let (symbol, mut tail) = rest.split_at(end);
    if !is_symbol(symbol) {
        return None;
    }
    let mut length = String::new();
    if let Some(value) = tail.strip_prefix('_') {
        let (taken, after) = note_value(value)?;
        length = format!("_{taken}");
        tail = after;
    }
    if tail.starts_with('\'') {
        if push.is_some() {
            return None;
        }
        let (amount, after) = push_amount(tail)?;
        if !after.is_empty() {
            return None;
        }
        push = Some(Push { early: false, amount });
        tail = after;
    }
    tail.is_empty().then(|| Chord {
        id: ChordId(0),
        symbol: symbol.to_owned(),
        length: Length(length),
        push,
        marks,
        cue: None,
    })
}

/// A push's or pull's amount as [`Push::amount`] keeps it (`'`, `''`, `t`,
/// `:5`, `_4`), and what follows it.
fn push_amount(text: &str) -> Option<(String, &str)> {
    let ticks = text.chars().take_while(|&c| c == '\'').count();
    let after = &text[ticks..];
    if ticks == 1 {
        if let Some(rest) = after.strip_prefix('_') {
            let (taken, rest) = note_value(rest)?;
            return Some((format!("_{taken}"), rest));
        }
        if let Some(rest) = after.strip_prefix(':') {
            let digits = rest.chars().take_while(char::is_ascii_digit).count();
            if digits == 0 {
                return None;
            }
            return Some((format!(":{}", &rest[..digits]), &rest[digits..]));
        }
        if let Some(rest) = after.strip_prefix('t') {
            return Some((String::from("t"), rest));
        }
    }
    Some((text[..ticks].to_owned(), after))
}

/// Whether `symbol` names a chord: a letter (`F#m7`, `D/F#`), a degree
/// (`6m`, `b7`, `4/1`) or a numeral (`IV`, `vi`).
fn is_symbol(symbol: &str) -> bool {
    let mut chars = symbol.chars();
    let starts = match chars.next() {
        Some('A'..='G' | '1'..='7' | 'I' | 'V' | 'i' | 'v') => true,
        Some('b' | '#') => chars.next().is_some_and(|c| ('1'..='7').contains(&c)),
        _ => false,
    };
    starts && !symbol.contains(['"', '{', '}', '<', '>', '@', '~', '%', '|', '!', '\\', ';', '=', '^'])
}

// ------------------------------------------------------------- the header

/// The header: line 1 `Title (Subtitle) - Artist`, then `Transcribed By …`,
/// the key line (`#D 92bpm 4/4`) and `\name = value` settings, any order.
fn read_header(text: &str) -> Header {
    let mut header = Header {
        meter: (4, 4),
        ..Header::default()
    };
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    if let Some(first) = lines.next() {
        if first.starts_with('\\') {
            header.settings.push(setting(first));
        // A chart nobody has named begins with its key line. A key alone (`A`) is a title.
        } else if !(first.split_whitespace().any(says_more_than_a_key) && read_key_line(first, &mut header)) {
            read_title(first, &mut header);
        }
    }
    // Words between the title and the key line: the subtitle, then the part.
    let titled = !header.title.is_empty();
    let mut words = 0;
    let mut keyed = false;
    let apart = |line| {
        let (said, comment) = str::split_at(line, comment_start(line).unwrap_or(line.len()));
        [said.trim(), comment].into_iter().filter(|part| !part.is_empty())
    };
    for line in lines.flat_map(apart) {
        let lower = line.to_lowercase();
        if let Some(by) = lower.strip_prefix("transcribed by").filter(|by| by.starts_with(' ')) {
            header.transcriber = Some(line[line.len() - by.len()..].trim().to_owned());
        } else if read_key_line(line, &mut header) {
            keyed = true;
        } else if titled && !keyed && line.starts_with(char::is_alphabetic) && !line.contains(['=', '"']) && words < 2 {
            // Said by name, for under the key line they'd be read as others.
            let subtitle = words == 0 && header.subtitle.is_none();
            words = if subtitle { 1 } else { 2 };
            let name = if subtitle { "subtitle" } else { "part" };
            header.settings.push((String::new(), format!("\\{name} \"{line}\"")));
        } else {
            header.settings.push(setting(line));
        }
    }
    header
}

/// Whether `word`, in a key line, is one no title is: `#C`, `120bpm`, `4/4`
/// (`24/7` is one).
fn says_more_than_a_key(word: &str) -> bool {
    word.starts_with('#') || word.ends_with("bpm") || fraction(word).is_some_and(|(_, value)| value.is_power_of_two())
}

fn read_title(line: &str, header: &mut Header) {
    let (left, artist) = match line.split_once(" - ") {
        Some((left, artist)) => (left.trim(), Some(artist.trim().to_owned())),
        None => (line, None),
    };
    header.artist = artist;
    match left.strip_suffix(')').and_then(|inner| inner.rfind('(').map(|open| (inner, open))) {
        Some((inner, open)) => {
            header.title = inner[..open].trim().to_owned();
            header.subtitle = Some(inner[open + 1..].to_owned());
        }
        None => header.title = left.to_owned(),
    }
}

/// `\name = value`, else the line as written under no name.
fn setting(line: &str) -> (String, String) {
    // Straight after the name: another `=` is the value's own (`\media "a?v=b"`).
    let named = line.strip_prefix('\\').and_then(|rest| rest.split_once('='));
    match named.filter(|(name, _)| !name.trim().contains(char::is_whitespace)) {
        Some((name, value)) => (name.trim().to_owned(), value.trim().to_owned()),
        None => (String::new(), line.to_owned()),
    }
}

const CLEFS: &[&str] = &["treble", "bass", "alto", "tenor", "percussion"];

/// The key line (`#D 92bpm 4/4 treble`), any order, into `header`; `false`
/// (and `header` unchanged) when `line` isn't one.
fn read_key_line(line: &str, header: &mut Header) -> bool {
    let mut read = header.clone();
    let mut said = false;
    // `92 BPM`, the number and its word apart.
    let is_bpm = |word: &str| word.eq_ignore_ascii_case("bpm");
    let apart = line.split_whitespace().any(is_bpm);
    for word in line.split_whitespace() {
        if let Some(key) = key_of(word).map(str::to_owned).or_else(|| key_in_other_words(word)) {
            read.key = Some(key);
            said = true;
        } else if apart && is_bpm(word) {
            said = true;
        } else if let Some(bpm) = Some(word)
            .filter(|word| apart || word.to_lowercase().ends_with("bpm") || word.contains('='))
            .and_then(chord_chart::time::Tempo::parse_text)
        {
            read.tempo = Some(bpm.bpm);
            said = true;
        } else if let Some(meter) = fraction(word) {
            read.meter = meter;
            said = true;
        } else if CLEFS.contains(&word) {
            read.settings.push((String::from("clef"), word.to_owned()));
        } else {
            return false;
        }
    }
    if said {
        *header = read;
    }
    said
}

/// `#Emin`, `#em`: the key as [`key_of`] has it, `Em`.
fn key_in_other_words(word: &str) -> Option<String> {
    let (sign, key) = word.split_at_checked(1)?;
    let small = key.starts_with(|c: char| ('a'..='g').contains(&c));
    // `bass` and `bb` are no keys.
    if !matches!(sign, "#" | "b") || (small && sign == "b") {
        return None;
    }
    let (letter, rest) = key.split_at_checked(1)?;
    let key = format!(
        "{}{}",
        letter.to_uppercase(),
        rest.strip_suffix("min").map_or_else(|| rest.to_owned(), |rest| format!("{rest}m"))
    );
    key_of(&key).map(str::to_owned)
}

/// A key as written in a header (`#D`, `bAb`, `F#m`): it without its
/// `#`/`b` sign.
fn key_of(word: &str) -> Option<&str> {
    let key = match word.strip_prefix(['#', 'b']) {
        Some(rest) if rest.starts_with(|c: char| ('A'..='G').contains(&c)) => rest,
        _ => word,
    };
    let mut chars = key.chars();
    let letter = chars.next().is_some_and(|c| ('A'..='G').contains(&c));
    let rest = chars.as_str();
    let rest = rest.strip_prefix(['#', 'b']).unwrap_or(rest);
    (letter && (rest.is_empty() || rest == "m")).then_some(key)
}

/// A key with the sign Keyflow writes it with: `b` for a flat key, `#`
/// otherwise.
fn signed(key: &str) -> String {
    if key.starts_with(['#', 'b']) && key.len() > 1 && key[1..].starts_with(|c: char| c.is_ascii_uppercase()) {
        return key.to_owned();
    }
    let flat = key.get(1..2) == Some("b") || matches!(key, "F" | "Dm" | "Gm" | "Cm" | "Fm");
    format!("{}{key}", if flat { 'b' } else { '#' })
}

fn write_header(header: &Header, out: &mut String) {
    let mut title = header.title.clone();
    if let Some(subtitle) = &header.subtitle {
        title.push_str(&format!(" ({subtitle})"));
    }
    if let Some(artist) = &header.artist {
        title.push_str(&format!(" - {artist}"));
    }
    if !title.is_empty() {
        out.push_str(&title);
        out.push('\n');
    }
    if let Some(by) = &header.transcriber {
        out.push_str(&format!("Transcribed By {by}\n"));
    }
    let mut key_line: Vec<String> = Vec::new();
    if let Some(key) = &header.key {
        key_line.push(signed(key));
    }
    if let Some(tempo) = header.tempo {
        key_line.push(format!("{tempo}bpm"));
    }
    let clefs: Vec<&str> = header
        .settings
        .iter()
        .filter(|(name, _)| name == "clef")
        .map(|(_, value)| value.as_str())
        .collect();
    if !key_line.is_empty() || !clefs.is_empty() || header.meter != (4, 4) {
        key_line.push(format!("{}/{}", header.meter.0, header.meter.1));
        key_line.extend(clefs.iter().map(|clef| (*clef).to_owned()));
        out.push_str(&key_line.join(" "));
        out.push('\n');
    }
    for (name, value) in &header.settings {
        match name.as_str() {
            "clef" => {}
            "" => {
                out.push_str(value);
                out.push('\n');
            }
            name => out.push_str(&format!("\\{name} = {value}\n")),
        }
    }
    if header.count_in > 0 {
        out.push_str(&format!("\nCount {}\n", header.count_in));
    }
}

// ----------------------------------------------------------- the sections

struct Heading {
    name: String,
    note: Option<String>,
    key: Option<String>,
}

/// `text` with the music written on a section's header line (`VS 2: Cm | Fm`)
/// on a line of its own, where every other bar's is; none when it has none.
fn music_off_its_headings(text: &str, chart: &chord_chart::chart::Chart) -> Option<String> {
    let mut out = String::new();
    let mut from = 0;
    for (nth, section) in chart.sections.iter().enumerate() {
        let Some(span) = section.source_span else { continue };
        let Some(head) = text.get(span.start..span.start + span.len) else {
            continue;
        };
        let heading = heading_only(head);
        let rest = head[heading.len()..].trim_start();
        // A comment goes under the heading too, with what else is.
        let music = if rest.starts_with(';') {
            Some(rest)
        } else {
            rest.strip_prefix([':', ',']).map(str::trim)
        };
        let Some(music) = music.filter(|music| !music.is_empty()) else {
            continue;
        };
        if span.start < from {
            continue;
        }
        out.push_str(&text[from..span.start]);
        if music.starts_with(';') {
            out.push_str(&format!("{heading}\n{music}"));
        } else {
            // On its own line it has to be as many bars as the heading says,
            // and those written under it are the section's as well.
            let under = chart.sections[nth + 1..].iter().take_while(|next| next.implicit);
            let bars: usize = std::iter::once(section)
                .chain(under)
                .map(|part| Measure::counted(part.measures()))
                .sum();
            out.push_str(&format!("{}\n{music}", with_count(heading, bars)));
        }
        from = span.start + span.len;
    }
    (from > 0).then(|| out + &text[from..])
}

/// Where `heading` says how many bars its section has.
fn count_at(heading: &str) -> Option<std::ops::Range<usize>> {
    let name = heading.find(']').map_or(0, |close| close + 1);
    let mut at = name;
    for word in heading[name..].split([' ', '\n']) {
        if at > 0 && !word.is_empty() && word.bytes().all(|b| b.is_ascii_digit()) {
            return Some(at..at + word.len());
        }
        if word.starts_with(['=', '(', '"']) {
            break;
        }
        at += word.len() + 1;
    }
    None
}

fn count_of(heading: &str) -> Option<usize> {
    heading[count_at(heading)?].parse().ok()
}

/// `heading` with its count made `bars` (one it hasn't stays unsaid).
fn with_count(heading: &str, bars: usize) -> String {
    match count_at(heading) {
        Some(at) => format!("{}{bars}{}", &heading[..at.start], &heading[at.end..]),
        None => heading.to_owned(),
    }
}

fn without_count(heading: &str) -> String {
    match count_at(heading) {
        Some(at) => format!("{}{}", &heading[..at.start], heading[at.end..].trim_start_matches(' ')),
        None => heading.to_owned(),
    }
}

/// `text`, two people's changes to one chart as [`write`] writes it joined
/// word by word, with each section headed by as many bars as it now has: each
/// of them counted only their own. `held` is the typed chart as joined, whose
/// blank bars aren't in the text: a section with none has the bars written
/// under it. A linked section has its home's.
#[must_use]
pub fn counted(text: &str, held: &ChartDocument) -> String {
    let headings = text
        .split_inclusive('\n')
        .zip(std::iter::once("\n").chain(text.split_inclusive('\n')))
        .skip(1)
        .filter(|(line, above)| above.trim().is_empty() && !line.trim().is_empty())
        .count();
    let with = |count: &dyn Fn(usize, &str) -> Option<usize>| {
        let mut out = String::new();
        let (mut nth, mut after_blank) = (0, false);
        for line in text.split_inclusive('\n') {
            let blank = line.trim().is_empty();
            if after_blank && !blank {
                out.push_str(&match (line.contains(" = "), count(nth, line)) {
                    (true, _) => without_count(line),
                    (false, Some(bars)) => with_count(line, bars),
                    (false, None) => line.to_owned(),
                });
                nth += 1;
            } else {
                out.push_str(line);
            }
            after_blank = blank;
        }
        out
    };
    // With room to spare, every bar written is read, one a line.
    let room = text.lines().count();
    let Ok((roomy, _)) = parse(&with(&|_, _| Some(room))) else {
        return text.to_owned();
    };
    if roomy.sections.len() != headings {
        return text.to_owned();
    }
    let blank = |bar: &Bar| bar.events.is_empty() && bar.before.is_empty() && bar.meter.is_none();
    with(&|nth, heading| {
        let bars = roomy.bars_of(&roomy.sections[nth]);
        let written = bars.iter().rposition(|bar| !blank(bar)).map_or(0, |last| last + 1);
        let held = held
            .sections
            .get(nth)
            .filter(|_| held.sections.len() == headings)
            .map(|section| held.bars_of(section));
        match held {
            Some(held) if held.iter().any(blank) => Some(written.max(held.len())),
            Some(_) => Some(written),
            None => Some(written.max(count_of(heading)?)),
        }
    })
}

/// A header line without the music on it (`VS 2: Cm | Fm`) or a comment
/// after it: up to the parser's `:` or `,`, those of a note aside.
fn heading_only(head: &str) -> &str {
    let head = head[..comment_start(head).unwrap_or(head.len())].trim();
    let mut closes = None;
    for (at, c) in head.char_indices() {
        match (closes, c) {
            (Some(close), c) if c == close => closes = None,
            (Some(_), _) => {}
            (None, '(') => closes = Some(')'),
            (None, '[') => closes = Some(']'),
            (None, '"') => closes = Some('"'),
            (None, ':' | ',') => return head[..at].trim_end(),
            (None, _) => {}
        }
    }
    head
}

/// A section's header line: its name (`VS`, `[Last Chorus]`), its note
/// (`(keys only)`, or inside a custom name's brackets) and its key (`#E`).
/// Its count isn't kept (its bars are), nor `= VS` (its bars are written
/// out).
fn read_heading(head: &str) -> Heading {
    let head = heading_only(head);
    let mut note = None;
    let (mut name, rest) = match head.strip_prefix('[').and_then(|inner| inner.find(']').map(|close| (inner, close))) {
        Some((inner, close)) => {
            let named = inner[..close].trim();
            let name = match named.strip_suffix(')').and_then(|open| open.rfind('(').map(|at| (open, at))) {
                Some((open, at)) => {
                    note = Some(open[at + 1..].to_owned());
                    format!("[{}]", open[..at].trim())
                }
                None => format!("[{named}]"),
            };
            (name, &inner[close + 1..])
        }
        None => {
            let end = head.find(char::is_whitespace).unwrap_or(head.len());
            (head[..end].to_owned(), &head[end..])
        }
    };
    let mut key = None;
    for word in heading_words(rest) {
        if let Some(inner) = word
            .strip_prefix('(')
            .and_then(|w| w.strip_suffix(')'))
            .or_else(|| word.strip_prefix('"').and_then(|w| w.strip_suffix('"')))
        {
            note = Some(inner.to_owned());
        } else if word.starts_with('=') {
            // The section it plays again: the link says it.
            break;
        } else if word.chars().all(|c| c.is_ascii_digit()) {
            // Its count, or the section it plays again: its bars say both.
        } else if word.starts_with(['#', 'b'])
            && let Some(found) = key_of(word)
        {
            key = Some(found.to_owned());
        } else {
            name.push(' ');
            name.push_str(word);
        }
    }
    Heading { name, note, key }
}

/// The words after a section's name, a `(…)` or `"…"` note one word.
fn heading_words(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text.trim_start();
    while !rest.is_empty() {
        let close = match rest.chars().next() {
            Some('(') => rest.find(')').map(|at| at + 1),
            Some('"') => rest[1..].find('"').map(|at| at + 2),
            _ => None,
        };
        let len = close.unwrap_or_else(|| rest.find(char::is_whitespace).unwrap_or(rest.len()));
        out.push(&rest[..len]);
        rest = rest[len..].trim_start();
    }
    out
}

fn heading(name: &str, section: &Section, count: usize) -> String {
    let mut line = match (&section.note, name.strip_prefix('[').and_then(|n| n.strip_suffix(']'))) {
        (Some(note), Some(inner)) => format!("[{inner} ({note})] {count}"),
        (Some(note), None) => format!("{name} {count} ({note})"),
        (None, _) => format!("{name} {count}"),
    };
    if let Some(key) = &section.key {
        line.push(' ');
        line.push_str(&signed(key));
    }
    line
}

// ---------------------------------------------------------------- the bars

/// A bar as one line: its meter, then its events.
fn bar_line(bar: &Bar) -> String {
    let mut words: Vec<String> = Vec::new();
    // The barline it opens with is before its meter: after, it would close a bar of that meter.
    let opens = bar
        .events
        .iter()
        .take_while(|event| matches!(event, Event::Raw { text } if is_barline(text)))
        .count();
    let (opening, events) = bar.events.split_at(opens);
    words.extend(opening.iter().filter_map(|event| match event {
        Event::Raw { text } => Some(text.clone()),
        _ => None,
    }));
    if let Some(meter) = bar.meter {
        words.push(format!(
            "{}T{}/{}",
            if meter.once { "!" } else { "" },
            meter.numerator,
            meter.denominator
        ));
    }
    for event in events {
        match event {
            Event::Chord(chord) => words.push(chord_text(chord)),
            Event::Rest { length } => words.push(format!("r{}", length.0.trim_start_matches('_'))),
            Event::Raw { text } => words.push(text.clone()),
        }
    }
    words.join(" ")
}

fn chord_text(chord: &Chord) -> String {
    let mut out = String::new();
    if let Some(cue) = &chord.cue {
        out.push_str(&format!("\"{cue}\" "));
    }
    if chord.marks.accent {
        out.push('>');
    }
    if chord.marks.staccato {
        out.push('.');
    }
    let amount = |push: &Push| {
        if push.amount.starts_with('\'') {
            push.amount.clone()
        } else {
            format!("'{}", push.amount)
        }
    };
    if let Some(push) = chord.push.as_ref().filter(|push| push.early) {
        out.push_str(&amount(push));
    }
    out.push_str(&chord.symbol);
    let pull = chord.push.as_ref().filter(|push| !push.early).map(amount).unwrap_or_default();
    let length = &chord.length.0;
    if length.is_empty() || length.starts_with('_') {
        out.push_str(length);
        out.push_str(&pull);
    } else {
        out.push_str(&pull);
        out.push(' ');
        out.push_str(length);
    }
    if chord.marks.marcato {
        out.push_str(" \\marcato");
    }
    if chord.marks.fermata {
        out.push_str(" \\fermata");
    }
    out
}

// ----------------------------------------------------------------- the ids

/// Every section, bar, chord, content and override given its id:
/// `previous`'s for what's in the same place (a section's bars by its
/// position, a content's by its home section's, an override's by its
/// section's and its own order), else one from `fresh`. A content's id
/// as [`parse`] leaves it is its place in `contents`.
fn number(document: &mut ChartDocument, previous: Option<&ChartDocument>, fresh: &mut dyn FnMut() -> u64) {
    let was_section = |i: usize| previous.and_then(|previous| previous.sections.get(i));
    for (i, section) in document.sections.iter_mut().enumerate() {
        let was = was_section(i);
        section.id = was.map_or_else(|| SectionId(fresh()), |was| was.id);
        for (j, bar) in section.bars.iter_mut().enumerate() {
            number_bar(bar, was.and_then(|was| was.bars.get(j)), fresh);
        }
        let was_overrides = was.and_then(|was| was.link.as_ref()).map_or(&[][..], |link| &link.overrides[..]);
        for (k, over) in section.link.iter_mut().flat_map(|link| link.overrides.iter_mut()).enumerate() {
            number_bar(&mut over.with, was_overrides.get(k).map(|was| &was.with), fresh);
        }
    }
    let mut ids = Vec::with_capacity(document.contents.len());
    for content in &mut document.contents {
        let home = document
            .sections
            .iter()
            .position(|section| section.link.as_ref().is_some_and(|link| link.content == content.id));
        // The content the section in its home's place was the home of.
        let was = previous.zip(home).and_then(|(previous, home)| {
            let section = previous.sections.get(home)?;
            let link = section.link.as_ref()?;
            (previous.home_of(link.content) == Some(section.id))
                .then(|| previous.content(link.content))
                .flatten()
        });
        ids.push(was.map_or_else(|| ContentId(fresh()), |was| was.id));
        for (j, bar) in content.bars.iter_mut().enumerate() {
            number_bar(bar, was.and_then(|was| was.bars.get(j)), fresh);
        }
    }
    let renumbered = |id: ContentId| usize::try_from(id.0).ok().and_then(|k| ids.get(k)).copied().unwrap_or(id);
    for link in document.sections.iter_mut().filter_map(|section| section.link.as_mut()) {
        link.content = renumbered(link.content);
    }
    for content in &mut document.contents {
        content.id = renumbered(content.id);
    }
    one_each(document, fresh);
}

/// A bar or chord whose number one before it has, given one of its own: a
/// song keeps them by number, and would keep one of the two.
fn one_each(document: &mut ChartDocument, fresh: &mut dyn FnMut() -> u64) {
    let (mut bars, mut chords) = (BTreeSet::new(), BTreeSet::new());
    let own = document.sections.iter_mut().flat_map(|section| {
        let overrides = section.link.iter_mut().flat_map(|link| &mut link.overrides);
        section.bars.iter_mut().chain(overrides.map(|over| &mut over.with))
    });
    let contents = document.contents.iter_mut().flat_map(|content| &mut content.bars);
    for bar in own.chain(contents) {
        // Once: a reader who wants no numbers gives the same one always.
        if !bars.insert(bar.id) {
            bar.id = BarId(fresh());
            bars.insert(bar.id);
        }
        for event in &mut bar.events {
            if let Event::Chord(chord) = event {
                if !chords.insert(chord.id) {
                    chord.id = ChordId(fresh());
                    chords.insert(chord.id);
                }
            }
        }
    }
}

/// A bar and its chords given their ids: `was`'s, in order, else fresh.
fn number_bar(bar: &mut Bar, was: Option<&Bar>, fresh: &mut dyn FnMut() -> u64) {
    bar.id = was.map_or_else(|| BarId(fresh()), |was| was.id);
    let chords: Vec<ChordId> = was.map_or_else(Vec::new, |was| {
        was.events
            .iter()
            .filter_map(|event| match event {
                Event::Chord(chord) => Some(chord.id),
                Event::Rest { .. } | Event::Raw { .. } => None,
            })
            .collect()
    });
    let mut k = 0;
    for event in &mut bar.events {
        match event {
            Event::Chord(chord) => {
                chord.id = chords.get(k).copied().unwrap_or_else(|| ChordId(fresh()));
                k += 1;
            }
            Event::Rest { .. } | Event::Raw { .. } => {}
        }
    }
}
