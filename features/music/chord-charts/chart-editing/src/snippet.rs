//! Snippets: a few bars of a chart (a figure, a turnaround, a lick) kept as
//! a document of their own, in Keyflow's text like a chart:
//!
//! ```text
//! Turnaround - Snippet
//! #G 4/4
//!
//! CH 4
//! C
//! Am
//! F
//! G
//! ```
//!
//! its name for a title (with ` - Snippet` for an artist: a title of one
//! word alone isn't read as one), the key and meter it was written in, the section
//! kind it came from, a bar a line. [`snippet_of`] makes one from bars of a
//! chart; [`bars_text`] gives its bars back as bar cells (`C | Am | F | G`),
//! what `ChartAction::WriteBars` drops into a chart.

use chart::ChartRefusal;
use keyflow_lang::text::chart::read_chart;
use keyflow_lang::text::rests::rest_run;

use crate::page::drawn_bars;

/// A snippet called `name` of bars `from` to `to` (page numbers, from 1)
/// of the chart `text`.
///
/// # Errors
///
/// [`ChartRefusal`]: the text doesn't read, a bar isn't there, or one has
/// no text of its own and none can be written for it.
pub fn snippet_of(text: &str, from: u32, to: u32, name: &str) -> Result<String, ChartRefusal> {
    let inside = crate::bars::words_inside(text);
    let text = inside.as_deref().unwrap_or(text);
    // A bar that plays another again (a `%`, a line's `x2`, a section that
    // is a name alone) is copied as what it plays.
    let mut written = crate::bars::set_apart(text, from.min(to), from.max(to)).unwrap_or_else(|_| text.to_owned());
    for bar in (from.min(to)..=from.max(to)).map(|bar| bar.saturating_sub(1) as usize) {
        let chart = read_chart(&written).map_err(ChartRefusal::does_not_read)?;
        if let Some(apart) = crate::bars::line_apart(&written, &chart, bar..bar + 1)? {
            written = apart;
        }
    }
    let text = written.as_str();
    let chart = read_chart(text).map_err(ChartRefusal::does_not_read)?;
    let bars = drawn_bars(&chart);
    let (from, to) = (from.min(to), from.max(to));
    let at = |bar: u32| {
        bars.get(bar.wrapping_sub(1) as usize)
            .copied()
            .ok_or(ChartRefusal::NoSuchBar { bar })
    };
    at(from)?;
    at(to)?;
    let mut lines: Vec<String> = Vec::new();
    let mut last_span = None;
    for bar in from..=to {
        let measure = at(bar)?;
        let cannot = |why: &str| ChartRefusal::CannotEdit { bar, why: why.to_owned() };
        let span = measure.source_span.as_ref().ok_or_else(|| cannot("it has no text of its own"))?;
        let span = (span.start, span.len);
        // A long rest: whole as it's written, a part of it as a rest of its bars.
        if let Some(run) = measure.rest_run {
            if bar == from || run.is_first() {
                let bars = (run.bars - run.index).min((to - bar) as usize + 1);
                let marks = if run.is_first() { written_marks(text, span) } else { "" };
                lines.push(format!("{marks}{}", rest_run(bars, measure.time_signature)));
            }
            last_span = Some(span);
            continue;
        }
        if last_span == Some(span) {
            return Err(cannot("it's written once for several bars (`x2`): write them out first"));
        }
        last_span = Some(span);
        let written = text.get(span.0..span.0 + span.1).unwrap_or_default().trim();
        if written.is_empty() || (bar == from && written.starts_with('%')) {
            return Err(cannot("it repeats the bar before it"));
        }
        lines.push(alone(written, measure.time_signature).unwrap_or_else(|| written.to_owned()));
    }
    let first = at(from)?;
    let kind = section_kind(text, &chart, first).unwrap_or_else(|| "VS".to_owned());
    let name = name.trim().replace('\n', " ");
    Ok(format!(
        "{name} - Snippet\n{}\n\n{kind} {}\n{}\n",
        head(text),
        to - from + 1,
        lines.join("\n")
    ))
}

/// How the bar `written` is written where no barline ends it: `A B` on a
/// line of barlined bars is one bar, on a line of its own two. None when it's
/// one bar as it is, or can't be written so.
pub(crate) fn alone(written: &str, (beats, unit): (u8, u8)) -> Option<String> {
    let read = |text: &str| read_chart(&format!("Bar\n#C {beats}/{unit}\n\nVS\n{text}\n")).ok();
    if drawn_bars(&*read(written)?).len() < 2 {
        return None;
    }
    let ended = read(&format!("{written} |"))?;
    let [bar] = drawn_bars(&ended)[..] else { return None };
    if !bar.melodies.is_empty() {
        return None;
    }
    let lead = crate::marks::leading(written).last().map_or("", |((_, end), _)| &written[..*end]);
    let own = keyflow_lang::edit::ChordBar::from_measure(bar).to_text().ok()?;
    let text = format!("{lead} {own}").trim().to_owned();
    // The chords alone are written: what else was between them isn't lost.
    let again = read(&text)?;
    let changes = |chart: &chord_chart::Chart| (chart.tempo_changes.len(), chart.key_changes.len());
    let [now] = drawn_bars(&again)[..] else { return None };
    (keyflow_lang::edit::commit::music(now) == keyflow_lang::edit::commit::music(bar) && changes(&again) == changes(&ended)).then_some(text)
}

/// The bars `typed` between `|`, each written so that it's one bar on a line
/// of its own too; none when they all are.
pub(crate) fn each_alone(typed: &str, meter: (u8, u8)) -> Option<String> {
    let cells: Vec<&str> = keyflow_lang::text::chart::parser::bar_cells(typed)
        .into_iter()
        .map(|(at, len)| &typed[at..at + len])
        .collect();
    let written: Vec<Option<String>> = cells.iter().map(|cell| alone(cell, meter)).collect();
    written.iter().any(Option::is_some).then(|| {
        let whole = written.into_iter().zip(cells);
        whole
            .map(|(own, cell)| own.unwrap_or_else(|| cell.to_owned()))
            .collect::<Vec<_>>()
            .join(" | ")
    })
}

/// What's written before the rest in a long rest's text: its marks.
fn written_marks(text: &str, (start, len): (usize, usize)) -> &str {
    let own = text.get(start..start + len).unwrap_or_default();
    own.rfind(['R', 'r']).map_or("", |rest| &own[..rest])
}

/// A snippet's (or a chart's) bars as bar cells: each bar's own text,
/// between `|`.
///
/// # Errors
///
/// [`ChartRefusal`]: the text doesn't read, or has no bars.
pub fn bars_text(text: &str) -> Result<String, ChartRefusal> {
    let chart = read_chart(text).map_err(ChartRefusal::does_not_read)?;
    let cells: Vec<&str> = drawn_bars(&chart)
        .iter()
        // A long rest is one cell (`R1*4`).
        .filter(|measure| measure.rest_run.is_none_or(|run| run.is_first()))
        .filter_map(|measure| measure.source_span.as_ref())
        .filter_map(|span| text.get(span.start..span.start + span.len))
        .map(str::trim)
        .filter(|cell| !cell.is_empty())
        .collect();
    if cells.is_empty() {
        return Err(ChartRefusal::NothingToWrite);
    }
    Ok(cells.join(" | "))
}

/// The chart's head line: its key, tempo and meter (`#G 92bpm 4/4`), the
/// line after the title that names them; `4/4` when it has none.
fn head(text: &str) -> String {
    let mut lines = text.lines().map(str::trim).skip_while(|line| line.is_empty());
    let _title = lines.next();
    lines
        .take_while(|line| !line.is_empty())
        .find(|line| line.split_whitespace().all(is_head_word))
        .map_or_else(|| "4/4".to_owned(), str::to_owned)
}

/// A word a head line is made of: a key (`#G`, `bEb`), a tempo (`92bpm`),
/// a meter (`4/4`), a clef.
fn is_head_word(word: &str) -> bool {
    let key = matches!(word.chars().next(), Some('#' | 'b')) && chart::is_key(&word[1..]);
    let tempo = crate::lines::is_tempo(word);
    let meter = word
        .split_once('/')
        .is_some_and(|(n, d)| !n.is_empty() && !d.is_empty() && n.chars().chain(d.chars()).all(|c| c.is_ascii_digit()));
    key || tempo || meter || crate::lines::is_clef(word)
}

/// How the section holding `measure` is headed, without its bar count: its
/// kind (`CH`), or its name in brackets (`[Tag]`).
fn section_kind(text: &str, chart: &chord_chart::Chart, measure: &chord_chart::Measure) -> Option<String> {
    let section = chart
        .sections
        .iter()
        .find(|section| section.measures().iter().any(|m| std::ptr::eq(m, measure)))?;
    let span = section.source_span.as_ref()?;
    let header = text.get(span.start..span.start + span.len)?.trim();
    if header.starts_with('[') {
        return header.find(']').map(|end| header[..=end].to_owned());
    }
    header.split_whitespace().next().map(str::to_owned)
}
