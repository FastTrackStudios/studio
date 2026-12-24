//! A bar put into the chart's text, or taken out of it: its line and its
//! own marks, its section's bar count, its lyric lanes' bar numbers, and the
//! marks around it that say how many bars they last (a hairpin's `+3`, an
//! ending's `[1:2]`).
//!
//! What a bar that goes says for the bars after it too stays, on the next
//! bar: a key, a tempo, a meter, a system's start, the rest of an ending, a
//! repeat's start. A repeat's end stays on the bar before.

use chart::{BarMark, ChartRefusal};
use chord_chart::Chart;
use chord_chart::chart::Measure;
use keyflow_lang::edit::ChordBar;
use keyflow_lang::edit::notes::mend_after_bars;
use keyflow_lang::text::breaks::parse_break;
use keyflow_lang::text::chart::read_chart;

use crate::marks::{block_opens, line_start, lines_above, read_prefix, repeat_end, repeat_end_at, repeat_start, repeat_start_at, span};
use crate::page::drawn_bars;
use crate::text::{Place, block, change_lane, drop_bar, header, is_key_token, lanes, places, recount, set_key, shift, splice};

/// A byte range of the text, and what is written there instead.
type Edit = ((usize, usize), String);

/// An empty bar after bar `after` (0: before the first).
pub(crate) fn add_bar(text: &str, chart: &Chart, after: u32) -> Result<String, ChartRefusal> {
    add(text, chart, after, None)
}

/// A bar after bar `after`: an empty one, or `own` as its text, which isn't
/// counted.
pub(crate) fn add(text: &str, chart: &Chart, after: u32, own: Option<&str>) -> Result<String, ChartRefusal> {
    let places = places(text, chart)?;
    let asked = match after {
        0 => places.first().ok_or(ChartRefusal::NoChart)?,
        n => places.get(n as usize - 1).ok_or(ChartRefusal::NoSuchBar { bar: n })?,
    };
    // How many bars come before it: a line's bars stay together, so it
    // comes after the last of them.
    let at = match after {
        0 => 0,
        n => places
            .iter()
            .rposition(|place| place.line == asked.line)
            .map_or(n as usize, |last| last + 1),
    };
    let anchor = &places[at.saturating_sub(1)];
    let measure = &chart.sections[anchor.section].measures()[anchor.index];
    // After a pickup, a bar as long as those it leads into.
    let meter = if measure.time_signature.0 == 0 {
        (4, 4)
    } else {
        measure.drawn_meter()
    };
    let empty = match own {
        Some(own) => own.to_owned(),
        None => ChordBar::empty(meter)
            .to_text()
            .map_err(|why| ChartRefusal::CannotEdit { bar: after, why })?,
    };
    // Before the first bar is before its marks too: they stay its own.
    let to = if at == 0 { top_of(text, anchor.line.0) } else { anchor.line.1 };
    let gap = if to == 0 || text[..to].ends_with('\n') { "" } else { "\n" };
    let head = header(text, chart, anchor.section)?;
    let mut edits = vec![
        (head, recount(&text[head.0..head.1], i64::from(own.is_none()))),
        ((to, to), format!("{gap}{empty}\n")),
    ];
    // Its place in the section, from 1: the lanes' stamps after it move on.
    let position = if at == 0 { 0 } else { anchor.index + 1 };
    for lane in lanes(text, block(text, chart, anchor.section)?) {
        edits.push((lane, change_lane(&text[lane.0..lane.1], |lines| shift(lines, position, 1))));
    }
    edits.extend(lasting(text, chart, &places, at, 1));
    Ok(splice(text, edits))
}

/// Bar `bar` out, its own marks with it.
pub(crate) fn remove_bar(text: &str, chart: &Chart, bar: u32) -> Result<String, ChartRefusal> {
    let places = places(text, chart)?;
    let at = bar.wrapping_sub(1) as usize;
    let place = places.get(at).ok_or(ChartRefusal::NoSuchBar { bar })?;
    let bars = chart.sections[place.section].measures();
    // A pickup was never in the section's count.
    let counted = bars[place.index].pickup.is_none();
    if bars.len() < 2 || (counted && Measure::counted(bars) < 2) {
        return Err(ChartRefusal::OnlyBar { bar });
    }
    if places.iter().filter(|other| other.line == place.line).count() > 1 {
        return Err(ChartRefusal::CannotEdit {
            bar,
            why: "it shares its line with another bar".to_owned(),
        });
    }
    let more = places.get(at + 1).is_some_and(|next| next.section == place.section);
    let left = Left::by(text, span(text, chart, bar)?, more);
    let head = header(text, chart, place.section)?;
    let gone = (top_of(text, place.line.0), place.line.1);
    let mut edits = vec![
        (head, recount(&text[head.0..head.1], if counted { -1 } else { 0 })),
        (gone, String::new()),
    ];
    for lane in lanes(text, block(text, chart, place.section)?) {
        // Its own words go; those after it move back a bar.
        let bar = place.index + 1;
        edits.push((
            lane,
            change_lane(&text[lane.0..lane.1], |lines| {
                drop_bar(lines, bar);
                shift(lines, bar, -1);
            }),
        ));
    }
    edits.extend(lasting(text, chart, &places, at, -1));
    let closed = left.put_on(splice(text, edits), bar)?;
    if !sings_around(chart, at) {
        return Ok(closed);
    }
    mend_after_bars(&closed).map_err(|why| ChartRefusal::CannotEdit { bar, why })
}

/// Whether bar `at` (from 0) or one beside it has a melody: a tie or a slur
/// may go from one to the other.
fn sings_around(chart: &Chart, at: usize) -> bool {
    drawn_bars(chart)
        .iter()
        .skip(at.saturating_sub(1))
        .take(if at == 0 { 2 } else { 3 })
        .any(|measure| !measure.melodies.is_empty())
}

/// Where what is written for the bar whose line starts at `line` starts: the
/// first of the lines of marks above it.
fn top_of(text: &str, line: usize) -> usize {
    lines_above(text, line).first().map_or(line, |((start, _), _)| *start)
}

/// The words of a bar's text outside its quotes and its melodies, each with
/// where it starts.
fn words(bar: &str) -> Vec<(usize, &str)> {
    let mut found = Vec::new();
    let (mut at, mut quoted, mut depth) = (0, false, 0_usize);
    for piece in bar.split_inclusive(char::is_whitespace) {
        let word = piece.trim_end();
        if !word.is_empty() && !quoted && depth == 0 {
            found.push((at, word));
        }
        quoted ^= word.matches('"').count() % 2 == 1;
        depth = (depth + word.matches('{').count()).saturating_sub(word.matches('}').count());
        at += piece.len();
    }
    found
}

/// The marks over the place `at` (how many bars are before it) that say how
/// many bars they last, a bar longer (`by` 1: one comes there) or shorter
/// (-1: the bar after that place goes).
fn lasting(text: &str, chart: &Chart, places: &[Place], at: usize, by: isize) -> Vec<Edit> {
    let bars = drawn_bars(chart);
    let mut edits = Vec::new();
    let mut last = None;
    for (bar, (place, measure)) in places.iter().zip(&bars).enumerate().take(at) {
        // Bars of one text (`R1*4`) have its marks once.
        let Some(own) = measure.source_span.filter(|own| last != Some(own.start)) else {
            continue;
        };
        last = Some(own.start);
        let first = bar == 0 || places[bar - 1].line != place.line;
        let from = if first { top_of(text, place.line.0) } else { own.start };
        let words = words(&text[from..own.start + own.len]);
        for (n, (start, word)) in words.iter().enumerate() {
            // `hairpin < 1..+3`
            let of_a_hairpin = n > 1 && words[n - 2].1.trim_start_matches('\\') == "hairpin";
            let new = if of_a_hairpin {
                hairpin_lasting(word, at - bar, by)
            } else {
                ending_lasting(word, at - bar, by)
            };
            if let Some(new) = new {
                edits.push(((from + start, from + start + word.len()), new));
            }
        }
    }
    edits
}

/// A hairpin's `1..+3:2` lasting `by` bars more, when it lasts to the bar
/// `on` bars on. One whose last bar goes ends with the bar before it.
fn hairpin_lasting(over: &str, on: usize, by: isize) -> Option<String> {
    let (from, to) = over.split_at(over.rfind('+')? + 1);
    let (bars, beat) = to.split_at(to.find(':').unwrap_or(to.len()));
    let bars = bars.parse::<usize>().ok().filter(|bars| *bars >= on)?;
    let beat = if by < 0 && bars == on { "" } else { beat };
    Some(format!("{from}{}{beat}", bars.checked_add_signed(by)?))
}

/// An ending's `[1:2]` lasting `by` bars more, when it lasts to the bar `on`
/// bars on.
fn ending_lasting(word: &str, on: usize, by: isize) -> Option<String> {
    let (numbers, bars) = ending(word).filter(|(_, bars)| *bars > on)?;
    Some(written_ending(numbers, bars.checked_add_signed(by)?))
}

/// An ending's numbers and how many bars it lasts (`[1:2]`; `[1]` is one).
fn ending(word: &str) -> Option<(&str, usize)> {
    let inner = word.strip_prefix('[')?.strip_suffix(']')?;
    let (numbers, bars) = inner.split_once(':').unwrap_or((inner, "1"));
    let numbered = numbers.starts_with(|c: char| c.is_ascii_digit()) && numbers.chars().all(|c| c.is_ascii_digit() || c == ',');
    Some((numbers, bars.parse().ok()?)).filter(|_| numbered)
}

fn written_ending(numbers: &str, bars: usize) -> String {
    if bars > 1 {
        format!("[{numbers}:{bars}]")
    } else {
        format!("[{numbers}]")
    }
}

/// What a bar that goes leaves on the bars beside it.
struct Left {
    /// The marks for the next bar as they are written, the first in its text
    /// last.
    next: Vec<String>,
    /// A key change, as it is written.
    key: Option<String>,
    /// Whether a repeat that starts there goes on after it.
    opens: bool,
    /// How many times a repeat that ends there plays, when it started before.
    closes: Option<u8>,
    /// Whether the next bar is of the same section.
    more: bool,
}

impl Left {
    /// What the bar at `start..end` leaves; `more`: its section goes on
    /// after it.
    fn by(text: &str, (start, end): (usize, usize), more: bool) -> Left {
        let words = words(&text[line_start(text, start)..end]);
        let last = |wanted: &dyn Fn(&str) -> bool| {
            words
                .iter()
                .rev()
                .find(|(_, word)| wanted(word))
                .map(|(_, word)| (*word).to_owned())
        };
        let ending = words
            .iter()
            .find_map(|(_, word)| ending(word))
            .filter(|(_, bars)| *bars > 1)
            .map(|(numbers, bars)| written_ending(numbers, bars - 1));
        let meter = last(&|word| matches!(read_prefix(word), Some(BarMark::Meter { once: false, .. })));
        let tempo = last(&|word| matches!(read_prefix(word), Some(BarMark::Tempo { .. })));
        let starts = last(&|word| parse_break(word).is_some());
        let opens = repeat_start_at(text, start).is_some();
        let closes = repeat_end_at(text, end).map(|(_, times)| times);
        Left {
            next: [ending.filter(|_| more), meter, tempo, starts.filter(|_| more)]
                .into_iter()
                .flatten()
                .collect(),
            key: last(&is_key_token),
            opens: opens && closes.is_none(),
            closes: closes.filter(|_| !opens),
            more,
        }
    }

    /// It written in `text`, where what was the next bar is bar `bar` now.
    /// What a bar says itself stays as it says it.
    fn put_on(self, mut text: String, bar: u32) -> Result<String, ChartRefusal> {
        for mark in &self.next {
            text = opened_with(text, bar, mark)?;
        }
        if let Some(key) = &self.key {
            text = in_key(text, bar, key, self.more)?;
        }
        if self.opens
            && let Some((start, _)) = place_in(&text, bar)?
        {
            text = repeat_start(&text, start, true);
        }
        if self.closes.is_some()
            && let Some((_, end)) = place_in(&text, bar - 1)?
            && repeat_end_at(&text, end).is_none()
        {
            text = repeat_end(&text, end, self.closes);
        }
        Ok(text)
    }
}

/// Where bar `bar`'s own text is; None when there's no such bar.
fn place_in(text: &str, bar: u32) -> Result<Option<(usize, usize)>, ChartRefusal> {
    let chart = read_chart(text).map_err(ChartRefusal::does_not_read)?;
    Ok(span(text, &chart, bar).ok())
}

/// Bar `bar` opened with `mark`, unless it has one of its kind.
fn opened_with(text: String, bar: u32, mark: &str) -> Result<String, ChartRefusal> {
    let Some((start, end)) = place_in(&text, bar)? else {
        return Ok(text);
    };
    let own = words(&text[line_start(&text, start)..end]);
    if own.iter().any(|(_, word)| alike(word, mark)) {
        return Ok(text);
    }
    let at = start + block_opens(&text[start..end]);
    let gap = if at > start { " " } else { "" };
    Ok(format!("{}{gap}{mark} {}", &text[..at], text[at..].trim_start()))
}

/// Whether two words are marks of one kind that lasts.
fn alike(a: &str, b: &str) -> bool {
    let lasts = |word: &str| read_prefix(word).filter(|mark| !matches!(mark, BarMark::Meter { once: true, .. }));
    match (lasts(a), lasts(b)) {
        (Some(a), Some(b)) => core::mem::discriminant(&a) == core::mem::discriminant(&b),
        _ => is_key_token(a) && is_key_token(b),
    }
}

/// The key `key` (`#A`) from bar `bar` on, unless it has one: a section's
/// first bar's is on its header, and one there stays when the bar that went
/// was not of that section (`same` false).
fn in_key(text: String, bar: u32, key: &str, same: bool) -> Result<String, ChartRefusal> {
    let chart = read_chart(&text).map_err(ChartRefusal::does_not_read)?;
    let places = places(&text, &chart)?;
    let Some(place) = places.get(bar as usize - 1) else {
        return Ok(text);
    };
    if place.index > 0 {
        return opened_with(text, bar, key);
    }
    let (start, end) = header(&text, &chart, place.section)?;
    let own = words(&text[place.line.0..place.line.1]);
    let has = |words: &[(usize, &str)]| words.iter().any(|(_, word)| is_key_token(word));
    if has(&own) || (!same && has(&words(&text[start..end]))) {
        return Ok(text);
    }
    set_key(&text, &chart, bar, &key[1..])
}
