//! A bar's marks done to the chart's text, as Keyflow writes them:
//!
//! - before the bar's chords, in its own text: an ending `[1]`, a road sign
//!   over it `^"D.S. al Coda"`, a tempo `->120`, a meter `T3/4` (`!T3/4`
//!   this bar only), a break `\break` or `\pageBreak`. In a bar of notes
//!   (`<< C ; m{ … } >>`) they open its chords: `<< \break C ; m{ … } >>`;
//! - around it: `|:` before it, `:|` (`:|x3`) after it. They are barlines,
//!   and between barlines is one bar: a line of bars written without any
//!   (`C G D Em`) gets them all first;
//! - a line before it: `dyn mf`, `dyn f@3` (from beat 3), `hairpin < 1..+3`
//!   (from beat 1 to the end of the third bar on), `hairpin > 3..+0:4` (beats 3 and 4)
//!   `rit 1..+1`, `accel 3..+0 ->120`, `a tempo`
//!   (a bar sharing its line is put on a line
//!   of its own first: a line break ends a bar, so the bars stay as they are);
//! - in the place of its chords: `%`, the bar before it again.
//!
//! Whatever is written, the bars must be the bars they were: an edit that
//! would add or lose one, or put other chords in one, is refused.

use chart::{BarMark, Barline, ChartRefusal, Feel, Gradual, Navigation, Starts, Swell};
use chord_chart::chart::notations::HairpinKind;
use chord_chart::chart::{BarlineStyle, GradualKind, LayoutBreak, Measure, Melody, Pace};
use chord_chart::time::Tempo;
use chord_chart::{Chart, ChordRhythm};
use keyflow_lang::text::barlines;
use keyflow_lang::text::breaks::{self, parse_break};
use keyflow_lang::text::chart::read_chart;
use keyflow_lang::text::rests::bar_rest;

use crate::page::drawn_bars;
use crate::text::is_key_token;

/// `text` with bar `bar` marked with `mark`, or the mark of its kind taken
/// off (`on` false).
pub(crate) fn set_bar_mark(text: &str, chart: &Chart, bar: u32, mark: &BarMark, on: bool) -> Result<String, ChartRefusal> {
    let bars = drawn_bars(chart);
    let (start, end) = span(text, chart, bar)?;
    let repeats = matches!(mark, BarMark::RepeatStart | BarMark::RepeatEnd { .. });
    if on
        && repeats
        && let Some(text) = barred(text, &bars, start)
    {
        let chart = read_chart(&text).map_err(ChartRefusal::does_not_read)?;
        return set_bar_mark(&text, &chart, bar, mark, on);
    }
    // A `%` has the meter of the bar it repeats: in another it's a bar of its own.
    if let BarMark::Meter {
        numerator, denominator, ..
    } = mark
        && on
        && let Some(measure) = bars.get(bar.wrapping_sub(1) as usize)
        && measure.simile
        && measure.simile_run.is_none()
        && measure.time_signature != (*numerator, *denominator)
    {
        let text = set_bar_mark(text, chart, bar, &BarMark::RepeatBar, false)?;
        // And one after it repeats what it was.
        let text = crate::bars::sign_written_out(&text, bar, bar)?;
        let chart = read_chart(&text).map_err(ChartRefusal::does_not_read)?;
        return set_bar_mark(&text, &chart, bar, mark, on);
    }
    let above =
        |old: &dyn Fn(&str) -> bool, new: Option<String>| line_above(text, start, old, new).ok_or_else(|| on_a_line_of_its_own(bar));
    if let BarMark::Meter {
        numerator, denominator, ..
    } = mark
        && on
        && block_opens(&text[start..end]) > 0
        && let Some(measure) = bars.get(bar.wrapping_sub(1) as usize)
        && melody_beats(measure) > f64::from(*numerator) * 4.0 / f64::from(*denominator) + 0.001
    {
        let why = format!("its notes are longer than a bar of {numerator}/{denominator}: shorten them first");
        return Err(ChartRefusal::CannotEdit { bar, why });
    }
    let edited = match mark {
        BarMark::Dynamic { level, beat } => {
            let beats = bars.get(bar.wrapping_sub(1) as usize).map_or(0, |measure| measure.time_signature.0);
            if *beat == 0 || (beats > 0 && *beat > beats) {
                return Err(ChartRefusal::NoSuchBeat { bar, beat: (*beat).into() });
            }
            let place = if *beat == 1 { String::new() } else { format!("@{beat}") };
            above(
                &|line| read_dynamic(line).is_some_and(|(_, at)| at == *beat),
                on.then(|| format!("{DYNAMIC}{level}{place}")),
            )?
        }
        BarMark::Hairpin {
            swell,
            bars: over,
            beat,
            until,
        } => {
            let to = stretch(chart, bar, on, "a hairpin", (*over, *beat, *until))?;
            let sign = match swell {
                Swell::Crescendo => "<",
                Swell::Diminuendo => ">",
            };
            above(
                &|line| hairpin_from(line) == Some(*beat),
                on.then(|| format!("{HAIRPIN}{sign} {beat}..{to}")),
            )?
        }
        BarMark::Gradual {
            change,
            bars: over,
            beat,
            until,
            to,
        } => {
            let end = stretch(chart, bar, on, "a tempo change", (*over, *beat, *until))?;
            let meter = bars
                .get(bar.wrapping_sub(1) as usize)
                .map_or((4, 4), |measure| measure.time_signature);
            let to = to.map_or_else(String::new, |bpm| format!(" {}", token(&BarMark::Tempo { bpm }, meter)));
            above(
                &|line| Pace::of_line(line).is_some_and(|pace| matches!(pace, Pace::Gradual(_)) && pace.beat() == *beat),
                on.then(|| format!("{} {beat}..{end}{to}", change.word())),
            )?
        }
        BarMark::ATempo { beat } => {
            stretch(chart, bar, on, "a tempo", (1, *beat, 0))?;
            above(
                &|line| Pace::of_line(line) == Some(Pace::ATempo { beat: *beat }),
                on.then(|| Pace::ATempo { beat: *beat }.written()),
            )?
        }
        BarMark::RepeatBar => repeat_bar(text, chart, bar, on)?,
        BarMark::RepeatBars { bars } => repeat_bars(text, chart, bar, u32::from(*bars), on)?,
        BarMark::RepeatStart => repeat_start(text, start, on),
        BarMark::RepeatEnd { times } => repeat_end(text, end, on.then_some(*times)),
        BarMark::Tempo { .. }
        | BarMark::Meter { .. }
        | BarMark::Ending { .. }
        | BarMark::Navigation { .. }
        | BarMark::Barline { .. }
        | BarMark::Feel { .. }
        | BarMark::Break { .. } => {
            let meter = bars
                .get(bar.wrapping_sub(1) as usize)
                .map_or((4, 4), |measure| measure.time_signature);
            prefix(text, (start, end), meter, mark, on)
        }
    };
    let edited = if matches!(mark, BarMark::Meter { .. }) {
        rests_refilled(edited, chart)?
    } else {
        edited
    };
    let after = read_chart(&edited).map_err(ChartRefusal::does_not_read)?;
    let after_bars = drawn_bars(&after);
    let moved = repeats && bars.iter().zip(&after_bars).any(|(was, is)| plays(was) != plays(is));
    if after_bars.len() != bars.len() || moved {
        return Err(ChartRefusal::CannotEdit {
            bar,
            why: "written there, it would change how the bars are counted".to_owned(),
        });
    }
    if on
        && matches!(mark, BarMark::RepeatBar | BarMark::RepeatBars { .. })
        && !drawn_bars(&after)
            .get(bar.wrapping_sub(1) as usize)
            .is_some_and(|measure| measure.simile)
    {
        return Err(ChartRefusal::CannotEdit {
            bar,
            why: NOTHING_TO_REPEAT.to_owned(),
        });
    }
    Ok(edited)
}

/// Where a mark over `bars` bars from beat `beat` of bar `bar` to beat
/// `until` of the last (0: its end) ends, as it's written (`+1:3`). `Err`:
/// there is no such beat, or its section (when it's put `on`) ends first.
fn stretch(chart: &Chart, bar: u32, on: bool, what: &str, (bars, beat, until): (u8, u8, u8)) -> Result<String, ChartRefusal> {
    let drawn = drawn_bars(chart);
    let beats = |bar: u32| {
        drawn
            .get(bar.wrapping_sub(1) as usize)
            .map_or(u8::MAX, |measure| measure.time_signature.0)
    };
    if on && (beat == 0 || beat > beats(bar)) {
        return Err(ChartRefusal::NoSuchBeat { bar, beat: beat.into() });
    }
    let left = bars_left(chart, bar);
    if on && usize::from(bars) > left {
        return Err(ChartRefusal::CannotEdit {
            bar,
            why: format!("{what} stays in its section, and there it has {left} bars to run"),
        });
    }
    let later = bars.saturating_sub(1);
    let whole = until == 0 || until >= beats(bar + u32::from(later));
    Ok(if whole { format!("+{later}") } else { format!("+{later}:{until}") })
}

/// What a mark written on a line above bar `bar` needs first.
pub(crate) fn on_a_line_of_its_own(bar: u32) -> ChartRefusal {
    ChartRefusal::CannotEdit {
        bar,
        why: "its line is played again (`x2`): put the bar on a line of its own first".to_owned(),
    }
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
    let run = drawn_bars(&chart)
        .get(bar.wrapping_sub(1) as usize)
        .and_then(|measure| measure.rest_run);
    let (first, last) = run.map_or((true, true), |run| (run.is_first(), run.is_last()));
    let mut marks: Vec<BarMark> = first_on_line(text, start)
        .then(|| lines_above(text, line_start(text, start)))
        .into_iter()
        .flatten()
        .filter_map(|(_, line)| {
            read_dynamic(line).map(|(level, beat)| BarMark::Dynamic {
                level: level.to_owned(),
                beat,
            })
        })
        .collect();
    let hairpins = drawn_bars(&chart)
        .get(bar.wrapping_sub(1) as usize)
        .map(|measure| measure.hairpins.clone())
        .unwrap_or_default();
    marks.extend(hairpins.iter().map(|hairpin| BarMark::Hairpin {
        swell: match hairpin.kind {
            HairpinKind::Crescendo => Swell::Crescendo,
            HairpinKind::Decrescendo => Swell::Diminuendo,
        },
        bars: u8::try_from(hairpin.end_measure_offset).unwrap_or(u8::MAX).saturating_add(1),
        beat: hairpin.start_beat.max(1),
        until: if hairpin.end_beat == u8::MAX { 0 } else { hairpin.end_beat },
    }));
    let bar_of = drawn_bars(&chart).get(bar.wrapping_sub(1) as usize).copied();
    marks.extend(bar_of.into_iter().flat_map(|measure| {
        measure.pace.iter().map(|pace| match pace {
            Pace::ATempo { beat } => BarMark::ATempo { beat: *beat },
            Pace::Gradual(gradual) => BarMark::Gradual {
                change: match gradual.kind {
                    GradualKind::Ritardando => Gradual::Rit,
                    GradualKind::Rallentando => Gradual::Rall,
                    GradualKind::Accelerando => Gradual::Accel,
                },
                bars: u8::try_from(gradual.end_measure_offset).unwrap_or(u8::MAX).saturating_add(1),
                beat: gradual.start_beat,
                until: if gradual.end_beat == u8::MAX { 0 } else { gradual.end_beat },
                to: gradual.to.map(|to| {
                    let dotted = Tempo::counts_dotted_quarters(measure.time_signature);
                    (to.bpm / if dotted { 1.5 } else { 1.0 }).round() as u32
                }),
            },
        })
    }));
    let (before, chords) = text[start..end].split_at(block_opens(&text[start..end]));
    marks.extend(
        leading(before)
            .into_iter()
            .chain(leading(chords))
            .filter_map(|(_, token)| read_prefix(token)),
    );
    if repeat_start_at(text, start).is_some() {
        marks.push(BarMark::RepeatStart);
    }
    match drawn_bars(&chart)
        .get(bar.wrapping_sub(1) as usize)
        .and_then(|measure| measure.simile_run)
    {
        Some(run) => marks.extend(u8::try_from(run.bars).ok().map(|bars| BarMark::RepeatBars { bars })),
        None if is_repeat_sign(music(&text[start..end])) => marks.push(BarMark::RepeatBar),
        None => {}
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
pub(crate) fn span(text: &str, chart: &Chart, bar: u32) -> Result<(usize, usize), ChartRefusal> {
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
pub(crate) fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |n| n + 1)
}

/// What a line that sets a bar's dynamic opens with, and one with a hairpin.
const DYNAMIC: &str = "dyn ";
pub(crate) const HAIRPIN: &str = "hairpin ";

/// The dynamic a line sets, and the beat it is on (`dyn f@3 above`).
fn read_dynamic(line: &str) -> Option<(&str, u8)> {
    let token = line.strip_prefix(DYNAMIC)?.split_whitespace().next()?;
    match token.split_once('@') {
        Some((level, beat)) => Some((level, beat.parse().ok()?)),
        None => Some((token, 1)),
    }
}

/// The beat the hairpin written on `line` starts on.
pub(crate) fn hairpin_from(line: &str) -> Option<u8> {
    let over = line.strip_prefix(HAIRPIN)?.split_whitespace().nth(1)?;
    over.split("..").next()?.trim_start_matches('@').parse().ok()
}

/// Whether bar text `start` is the first on its line (its `|:` may be
/// before it).
fn first_on_line(text: &str, start: usize) -> bool {
    matches!(text[line_start(text, start)..start].trim(), "" | "|:")
}

/// The lines right above the one starting at `line` that are its first
/// bar's: its dynamics, hairpins, tempo changes, instruments' cues
/// (`@drums "Fill"`) and words alone (`"Band in"`). Each one's byte range,
/// its newline included, and its words, from the top.
pub(crate) fn lines_above(text: &str, line: usize) -> Vec<((usize, usize), &str)> {
    let mut found = Vec::new();
    let mut end = line;
    while end > 0 {
        let begin = line_start(text, end - 1);
        let words = text[begin..end].trim();
        if !marks_the_next_bar(words) {
            break;
        }
        found.push(((begin, end), words));
        end = begin;
    }
    found.reverse();
    found
}

/// Whether a line is a mark of the bar after it, and nothing of its own.
fn marks_the_next_bar(line: &str) -> bool {
    let named = line.strip_prefix('\\').unwrap_or(line);
    let mut rest = line;
    let mut quotes = 0;
    while let Some(quoted) = rest.strip_prefix(['^', '_']).unwrap_or(rest).strip_prefix('"') {
        let Some(close) = quoted.find('"') else { return false };
        rest = quoted[close + 1..].trim_start();
        quotes += 1;
    }
    let is_words = quotes > 0 && rest.is_empty();
    is_words
        || line.starts_with('@')
        || [DYNAMIC, "dynamic ", HAIRPIN].iter().any(|kind| named.starts_with(kind))
        || Pace::of_line(line).is_some()
}

/// How many bars its section has from bar `bar` on, itself included.
fn bars_left(chart: &Chart, bar: u32) -> usize {
    let mut before = bar.saturating_sub(1) as usize;
    for section in crate::text::sections(chart) {
        let bars = chart.sections[section].measures().len();
        if before < bars {
            return bars - before;
        }
        before -= bars;
    }
    0
}

/// The `old` line above the bar at `start` made `new`, or taken off. None when the bar would have to leave a line played again (`x2`).
pub(crate) fn line_above(text: &str, start: usize, old: impl Fn(&str) -> bool, new: Option<String>) -> Option<String> {
    let line = line_start(text, start);
    if first_on_line(text, start) {
        let mut out = text.to_owned();
        let mut olds: Vec<(usize, usize)> = lines_above(text, line)
            .into_iter()
            .filter(|(_, words)| old(words))
            .map(|(range, _)| range)
            .collect();
        if let Some(new) = new {
            // It goes in where the bar's line starts, the old ones out. A cue
            // takes the old one's place: they are drawn as rows, in order.
            let place = if new.starts_with('@') { olds.pop() } else { None };
            let (a, b) = place.unwrap_or((line, line));
            out.replace_range(a..b, &format!("{new}\n"));
        }
        for (a, b) in olds.into_iter().rev() {
            out.replace_range(a..b, "");
        }
        return Some(out);
    }
    let Some(new) = new else { return Some(text.to_owned()) };
    let line_end = text[start..].find('\n').map_or(text.len(), |n| start + n);
    if played_again(&text[line..line_end]) {
        return None;
    }
    // The bar onto a line of its own, its `|:` with it; a plain barline
    // before it isn't needed once the line breaks there.
    let before = text[line..start].trim_end();
    let split = if before.ends_with("|:") { line + before.len() - 2 } else { start };
    let kept = text[..split].trim_end();
    let kept = kept.strip_suffix(" |").unwrap_or(kept);
    Some(format!("{kept}\n{new}\n{}", &text[split..]))
}

/// Whether a line ends with `x2` (`x3`…): its bars played again.
fn played_again(line: &str) -> bool {
    let last = line.split_whitespace().next_back().unwrap_or_default();
    !last.starts_with(":|")
        && last
            .strip_prefix('x')
            .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

/// `text` with barlines between the bars of the line that holds byte `at`,
/// when it is written without any and has several (`C G D Em`). Alone
/// between barlines a chord is held, a whole note: one that was played in
/// slashes is written in them (`C ////`).
fn barred(text: &str, bars: &[&Measure], at: usize) -> Option<String> {
    let from = line_start(text, at);
    let to = text[at..].find('\n').map_or(text.len(), |n| at + n);
    if text[from..to].contains('|') {
        return None;
    }
    let mut spans: Vec<_> = bars
        .iter()
        .filter_map(|measure| Some((measure.source_span.as_ref()?, *measure)))
        .map(|(span, measure)| (span.start, span.start + span.len, measure))
        .filter(|(start, end, _)| *start >= from && *end <= to)
        .collect();
    spans.dedup_by_key(|(start, end, _)| (*start, *end));
    let between: Vec<_> = spans.windows(2).map(|two| (two[0].1, two[1].0)).collect();
    if between.is_empty() || !between.iter().all(|&(a, b)| a <= b && text[a..b].trim().is_empty()) {
        return None;
    }
    let mut barred = text.to_owned();
    for (n, &(start, end, measure)) in spans.iter().enumerate().rev() {
        if let Some((a, b)) = between.get(n) {
            barred.replace_range(*a..*b, " | ");
        }
        let (beats, unit) = measure.time_signature;
        let bare = !text[start..end].contains(char::is_whitespace)
            && matches!(measure.chords.as_slice(), [only] if only.rhythm == ChordRhythm::Default);
        if beats == unit && bare && !measure.simile {
            barred.insert_str(end, &format!(" {}", "/".repeat(beats.into())));
        }
    }
    Some(barred)
}

/// What a bar plays, whatever signs stand round it.
fn plays(measure: &Measure) -> String {
    let mut bare = measure.clone();
    bare.start_repeat = Default::default();
    bare.end_repeat = Default::default();
    bare.end_barline = Default::default();
    bare.repeat_count = 1;
    keyflow_lang::edit::commit::music(&bare)
}

/// Where a `|:` right before bar text `start` is (its byte range, with the
/// space after it).
pub(crate) fn repeat_start_at(text: &str, start: usize) -> Option<(usize, usize)> {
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
pub(crate) fn repeat_start(text: &str, start: usize, on: bool) -> String {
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
pub(crate) fn repeat_end_at(text: &str, end: usize) -> Option<((usize, usize), u8)> {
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

pub(crate) fn repeat_end(text: &str, end: usize, times: Option<u8>) -> String {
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

const NOTHING_TO_REPEAT: &str = "there is no bar before it in its section to repeat";

/// What `bar` plays, without the marks it opens with.
fn music(bar: &str) -> &str {
    bar[leading(bar).last().map_or(0, |((_, to), _)| *to)..].trim()
}

/// Whether a bar's music is the sign for the bar before it (`%`, `%3`).
fn is_repeat_sign(music: &str) -> bool {
    music
        .strip_prefix('%')
        .is_some_and(|times| times.chars().all(|c| c.is_ascii_digit()))
}

/// Bar `bar` as a `%`, or its chords written out again. The other bars of a
/// `%3` stay signs.
fn repeat_bar(text: &str, chart: &Chart, bar: u32, on: bool) -> Result<String, ChartRefusal> {
    let refuse = |why: &str| ChartRefusal::CannotEdit { bar, why: why.to_owned() };
    let (start, end) = span(text, chart, bar)?;
    let shared = |other: u32| other != bar && span(text, chart, other).is_ok_and(|at| at == (start, end));
    let written = &text[start..end];
    let own = music(written);
    let marks = written.rfind(own).map_or("", |at| &written[..at]);
    let new = match (on, is_repeat_sign(own)) {
        (true, true) | (false, false) => return Ok(text.to_owned()),
        (true, false) if own.contains("<<") || own.contains("m{") => return Err(refuse("it has notes of its own: take them out first")),
        (true, false) if bar == 1 => return Err(refuse(NOTHING_TO_REPEAT)),
        (true, false) if shared(bar.wrapping_sub(1)) || shared(bar + 1) => {
            return Err(refuse("its chords are written together with the next bar's"));
        }
        (true, false) => "%".to_owned(),
        (false, true) => {
            let first = (1..=bar)
                .rev()
                .take_while(|&other| other == bar || shared(other))
                .last()
                .unwrap_or(bar);
            let last = (bar..).take_while(|&other| other == bar || shared(other)).last().unwrap_or(bar);
            // The bar it repeats: the nearest before it that isn't a sign.
            let repeated = (1..first)
                .rev()
                .filter_map(|other| span(text, chart, other).ok())
                .map(|(a, b)| music(&text[a..b]))
                .find(|music| !is_repeat_sign(music))
                .ok_or_else(|| refuse(NOTHING_TO_REPEAT))?;
            if repeated.contains("<<") {
                return Err(refuse("the bar it repeats has notes: copy that bar here"));
            }
            (first..=last)
                .map(|other| if other == bar { repeated } else { "%" })
                .collect::<Vec<_>>()
                .join(" | ")
        }
    };
    Ok(format!("{}{marks}{new}{}", &text[..start], &text[end..]))
}

/// Bars `bar` to `bar + bars - 1` as one sign for as many before them, or
/// those under the sign `bar` is in written out again.
fn repeat_bars(text: &str, chart: &Chart, bar: u32, bars: u32, on: bool) -> Result<String, ChartRefusal> {
    let refuse = |why: &str| ChartRefusal::CannotEdit { bar, why: why.to_owned() };
    let sign = |at: u32| {
        drawn_bars(chart)
            .get(at.wrapping_sub(1) as usize)
            .and_then(|measure| measure.simile_run)
    };
    let spanned = |at: u32| span(text, chart, at);
    if !on {
        let Some(run) = sign(bar) else { return Ok(text.to_owned()) };
        let (start, end) = spanned(bar)?;
        let own = music(&text[start..end]);
        if own.trim_start_matches('%') != "" {
            return Err(refuse("the sign is written once for several times: write them one by one first"));
        }
        let first = bar - u32::try_from(run.index).unwrap_or(0);
        let bars = u32::try_from(run.bars).unwrap_or(2);
        // What each plays: that many bars back, until it's one written out.
        let written = (first..first + bars).map(|at| {
            let mut played = at;
            while let Some(run) = sign(played) {
                played = played.saturating_sub(u32::try_from(run.bars).unwrap_or(2));
            }
            let (a, b) = spanned(played)?;
            match music(&text[a..b]) {
                music if is_repeat_sign(music) || music.contains("<<") => {
                    Err(refuse("a bar it repeats has no chords of its own to write here"))
                }
                music => Ok(music.to_owned()),
            }
        });
        let written = written.collect::<Result<Vec<String>, ChartRefusal>>()?;
        let line = &text[line_start(text, start)..text[end..].find('\n').map_or(text.len(), |at| end + at)];
        let between = if line.contains('|') { " | " } else { " " };
        let marks = &text[start..end - own.len()];
        return Ok(format!("{}{marks}{}{}", &text[..start], written.join(between), &text[end..]));
    }
    if sign(bar).is_some() {
        return Err(refuse("it is under a sign already"));
    }
    if bar <= bars || bars_left(chart, bar) < bars as usize {
        return Err(refuse("a sign needs its bars, and as many before them, in the section"));
    }
    let last = bar + bars - 1;
    let ((start, first_end), (last_start, end)) = (spanned(bar)?, spanned(last)?);
    if last_start < start || text[start..end].contains('\n') {
        return Err(refuse("its bars are on two lines of the text: put them on one first"));
    }
    if text[start..end].contains("<<") || text[start..end].contains("m{") {
        return Err(refuse("they have notes of their own: take them out first"));
    }
    if spanned(bar - 1).is_ok_and(|at| at.1 > start) || spanned(last + 1).is_ok_and(|at| at.0 < end) {
        return Err(refuse("its chords are written together with the next bar's"));
    }
    let own = music(&text[start..first_end]);
    let marks = &text[start..first_end - own.len()];
    Ok(format!("{}{marks}{}{}", &text[..start], "%".repeat(bars as usize), &text[end..]))
}

/// The tokens written before a bar's first chord (byte range in `bar`, and
/// the token): what a bar's text opens with that isn't music (its marks,
/// a key, a cue), a quoted one whole.
pub(crate) fn leading(bar: &str) -> Vec<((usize, usize), &str)> {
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
        if !(read_prefix(token).is_some() || token.starts_with('"') || token.starts_with("^\"") || token == PICKUP || is_key_token(token)) {
            break;
        }
        out.push(((from, from + len), token));
        at = from + len;
    }
    out
}

/// The bar at `start..end` of `text` with the words `cue` (and whether they
/// go over it) in the place of those it opens with there, or, with none,
/// without any. A road sign is written like words over the bar, and stays.
pub(crate) fn words_cue_replaced(text: &str, start: usize, end: usize, cue: Option<(&str, bool)>) -> String {
    let bar = &text[start..end];
    let opens = leading(bar);
    let old = opens.iter().filter(|(_, token)| {
        let over = token.starts_with("^\"");
        (over || token.starts_with('"')) && read_prefix(token).is_none() && cue.is_none_or(|(_, wanted)| wanted == over)
    });
    let mut out = bar.to_owned();
    if let Some((words, over)) = cue
        && !words.is_empty()
    {
        let at = opens.last().map_or(0, |((_, to), _)| *to);
        let gap = if at == 0 { "" } else { " " };
        let token = format!("{gap}{}\"{words}\"{}", if over { "^" } else { "" }, if at == 0 { " " } else { "" });
        out.insert_str(at, &token);
    }
    // What was there out, with the space after it: from the last back, all of them before what went in.
    for ((from, to), _) in old.rev() {
        let gap = out[*to..].len() - out[*to..].trim_start_matches([' ', '\t']).len();
        out.replace_range(*from..to + gap, "");
    }
    format!("{}{out}{}", &text[..start], &text[end..])
}

/// What a pickup's bar says after its meter: `!T1/4 pickup G_4`.
pub(crate) const PICKUP: &str = "pickup";

const fn style(line: Barline) -> BarlineStyle {
    match line {
        Barline::Double => BarlineStyle::LightLight,
        Barline::Final => BarlineStyle::LightHeavy,
        Barline::Dashed => BarlineStyle::Dashed,
    }
}

/// The mark a bar's leading token writes, if it's one of those written
/// in the bar's text.
pub(crate) fn read_prefix(token: &str) -> Option<BarMark> {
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
    if let Some(line) = barlines::parse_barline(token) {
        return Barline::ALL
            .into_iter()
            .find(|kind| style(*kind) == line)
            .map(|line| BarMark::Barline { line });
    }
    if let Some(words) = token.strip_prefix("^\"").and_then(|t| t.strip_suffix('"')) {
        let sign = Navigation::from_words(words).map(|sign| BarMark::Navigation { sign });
        return sign.or_else(|| Feel::from_words(words).map(|feel| BarMark::Feel { feel }));
    }
    if let Some(bpm) = token.strip_prefix("->") {
        // `4.=72`: the note it counts goes with the bar's meter.
        let beats = bpm.rsplit_once('=').map_or(bpm, |(_, beats)| beats);
        let beats = beats.trim_end_matches("bpm").parse::<f64>().ok().filter(|beats| *beats >= 0.0)?;
        return Some(BarMark::Tempo { bpm: beats.round() as u32 });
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

/// How `mark` is written in the text of a bar of `meter`.
fn token(mark: &BarMark, meter: (u8, u8)) -> String {
    match mark {
        BarMark::Ending { number } => format!("[{number}]"),
        BarMark::Navigation { sign } => format!("^\"{}\"", sign.words()),
        BarMark::Feel { feel } => format!("^\"{}\"", feel.words()),
        BarMark::Break { starts: Starts::Line } => breaks::written(LayoutBreak::Line).to_owned(),
        BarMark::Break { starts: Starts::Page } => breaks::written(LayoutBreak::Page).to_owned(),
        BarMark::Barline { line } => barlines::written(style(*line)).unwrap_or_default().to_owned(),
        BarMark::Tempo { bpm } if Tempo::counts_dotted_quarters(meter) => format!("->4.={bpm}"),
        BarMark::Tempo { bpm } => format!("->{bpm}"),
        BarMark::Meter {
            numerator,
            denominator,
            once,
        } => format!("{}T{numerator}/{denominator}", if *once { "!" } else { "" }),
        BarMark::Dynamic { .. }
        | BarMark::Hairpin { .. }
        | BarMark::Gradual { .. }
        | BarMark::ATempo { .. }
        | BarMark::RepeatStart
        | BarMark::RepeatEnd { .. }
        | BarMark::RepeatBar
        | BarMark::RepeatBars { .. } => {
            unreachable!("written around the bar, not in it")
        }
    }
}

/// Whether two marks are of one kind (a bar has one of each).
fn same_kind(a: &BarMark, b: &BarMark) -> bool {
    core::mem::discriminant(a) == core::mem::discriminant(b)
}

/// How long the longest voice of `measure`'s notes is, in quarter notes.
pub(crate) fn melody_beats(measure: &Measure) -> f64 {
    let beats = |melody: &Melody| melody.notes.iter().map(|note| note.duration_beats()).sum::<f64>();
    measure.melodies.iter().map(beats).fold(0.0, f64::max)
}

/// Where the chords of a bar of notes (`<< C ; m{ … } >>`, words maybe
/// before it) begin: past its `<<`. 0 for a bar that isn't one.
pub(crate) fn block_opens(bar: &str) -> usize {
    let words = leading(bar).last().map_or(0, |((_, to), _)| *to);
    let gap = bar[words..].len() - bar[words..].trim_start().len();
    if bar[words + gap..].starts_with("<<") { words + gap + 2 } else { 0 }
}

/// `text` with the bars of rest whose meter isn't the one they had in
/// `before` as long as a bar still: `r2.` is a bar of 3/4, and in 4/4 `r1`.
fn rests_refilled(text: String, before: &Chart) -> Result<String, ChartRefusal> {
    let after = read_chart(&text).map_err(ChartRefusal::does_not_read)?;
    let (was, now) = (drawn_bars(before), drawn_bars(&after));
    if was.len() != now.len() {
        return Ok(text);
    }
    let mut refilled = text;
    for (was, now) in was.iter().zip(&now).rev() {
        let (old, new) = (bar_rest(was.time_signature), bar_rest(now.time_signature));
        let Some(span) = now.source_span.as_ref().filter(|_| old != new) else {
            continue;
        };
        let end = (span.start + span.len).min(refilled.len());
        let Some(bar) = refilled.get(span.start..end).map(str::trim_end) else {
            continue;
        };
        if music(bar) == old {
            let at = span.start + bar.len();
            refilled.replace_range(at - old.len()..at, &new);
        }
    }
    Ok(refilled)
}

/// The bar at `start..end` with `mark` before its chords, in the place of
/// the one of its kind there, or without it.
fn prefix(text: &str, (start, end): (usize, usize), meter: (u8, u8), mark: &BarMark, on: bool) -> String {
    let (before, chords) = text[start..end].split_at(block_opens(&text[start..end]));
    if before.is_empty() {
        return format!("{}{}{}", &text[..start], marked(chords, meter, mark, on), &text[end..]);
    }
    // Inside the `<<`, where the block's chords are; words before it stay there.
    let before = marked(before, meter, mark, false);
    format!(
        "{}{} {}{}",
        &text[..start],
        before.trim_end(),
        marked(chords, meter, mark, on).trim_start(),
        &text[end..]
    )
}

/// `bar`'s chords opened with `mark`, or with none of its kind.
fn marked(bar: &str, meter: (u8, u8), mark: &BarMark, on: bool) -> String {
    let mut written = bar.to_owned();
    // Its own kind's token out (the last first, so the ranges hold).
    for ((a, b), token) in leading(bar).into_iter().rev() {
        // A pickup is one by its own short meter: without it, a bar like any other.
        let no_pickup = token == PICKUP && matches!(mark, BarMark::Meter { once, .. } if !on || !once);
        if no_pickup || read_prefix(token).is_some_and(|old| same_kind(&old, mark)) {
            let b = b + (bar.len() - b - bar[b..].trim_start().len());
            written.replace_range(a..b, "");
        }
    }
    if on {
        written = format!("{} {}", token(mark, meter), written.trim_start());
    }
    written
}
