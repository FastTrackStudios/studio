//! A score's bars as Keyflow text.
//!
//! Each bar becomes the lines that stand before it (its key, meter, tempo,
//! dynamics, cues) and its own words: chords with their rhythm, and its
//! voices as melody lanes in a `<< … >>` block. Rhythm slashes without stems
//! are beats (`C //`), stemmed ones note values (`C_4.`), and a slash just
//! before the beat, tied into it, is a push (`'C`).

use std::fmt::Write as _;

use chord_chart::SectionType;
use chord_chart::chart::RoadSign;
use chord_chart::chart::melody::TupletText;
use chord_chart::core::duration::TupletRatio;
use keyflow_lang::text::rests::{bar_rest, rest_run};
use spelling::Spelling;

use crate::title::title_apart;

use super::read::{Bar, Hairpin, Head, Lost, Note, Part, QUARTER, Ticks, bar_length};

/// What the chart is called and by whom.
#[derive(Debug, Default)]
pub(super) struct Heading {
    pub title: Option<String>,
    pub subtitle: Option<String>,
    pub artist: Option<String>,
    pub transcriber: Option<String>,
}

/// A section of the score: a name, and its bars.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Section {
    /// None for bars before any name.
    pub name: Option<String>,
    pub note: Option<String>,
    pub bars: std::ops::Range<usize>,
}

/// How cautiously the text is written: what didn't read back is written the
/// plainer way.
#[derive(Debug, Default, Clone)]
pub(super) struct Care {
    /// The title in a line of its own.
    pub title_apart: bool,
    /// Which sections have their names in brackets.
    pub bracketed: Vec<usize>,
}

impl Section {
    pub(super) fn counts_in(&self) -> bool {
        self.name.as_deref().is_some_and(|name| known(name) == Some(SectionType::CountIn))
    }

    /// The name as a bracketed heading can hold it.
    pub(super) fn bracket_name(&self) -> String {
        let name = self.name.as_deref().unwrap_or("Intro");
        let kept: String = name
            .chars()
            .map(|c| if c.is_alphanumeric() || " '&#-+!?,".contains(c) { c } else { ' ' })
            .collect();
        let name = kept.split_whitespace().collect::<Vec<_>>().join(" ");
        // A number alone is an ending.
        if name.is_empty() || name.chars().all(|c| c.is_ascii_digit() || c == ',' || c == ' ') {
            format!("No {name}").trim().to_owned()
        } else {
            name
        }
    }
}

/// The kind of section `name` is, its number and letter aside.
fn known(name: &str) -> Option<SectionType> {
    let base = name.trim_end_matches(|c: char| c.is_ascii_digit() || c.is_whitespace());
    let base = match base.rsplit_once(' ') {
        // `Verse a`, `Verse 1a`.
        Some((base, letter)) if letter.trim_start_matches(|c: char| c.is_ascii_digit()).len() <= 1 => base,
        _ => base,
    };
    let known = SectionType::parse(base).ok()?;
    (known.full_name().eq_ignore_ascii_case(base) || base.len() <= 4)
        .then_some(known)
        .filter(|kind| !matches!(kind, SectionType::Custom(_)))
}

/// The score's sections, taking their notes (`(quietly)`) and, where the
/// score has no rehearsal marks, their names out of its words.
pub(super) fn sections(part: &mut Part) -> Vec<Section> {
    if part.bars.iter().all(|bar| bar.opens.is_none()) {
        for bar in &mut part.bars {
            if let Some(place) = bar
                .words
                .iter()
                .position(|words| words.at == 0 && words.cue.is_none() && known(&words.text).is_some())
            {
                bar.opens = Some(bar.words.remove(place).text);
            }
        }
    }
    let mut out: Vec<Section> = Vec::new();
    for (at, bar) in part.bars.iter_mut().enumerate() {
        let counted = out.last().is_some_and(|section| section.counts_in() && !bar.implicit);
        if bar.opens.is_some() || out.is_empty() || counted {
            if let Some(last) = out.last_mut() {
                last.bars.end = at;
            }
            let note = bar.opens.as_ref().and_then(|_| {
                let place = bar
                    .words
                    .iter()
                    .position(|words| words.at == 0 && words.text.starts_with('(') && words.text.ends_with(')') && words.text.len() > 2)?;
                Some(bar.words.remove(place).text.trim_matches(['(', ')']).to_owned())
            });
            out.push(Section {
                name: bar.opens.clone(),
                note,
                bars: at..at + 1,
            });
        }
    }
    if let Some(last) = out.last_mut() {
        last.bars.end = part.bars.len();
    }
    out
}

/// The chart's text.
pub(super) fn chart(part: &Part, sections: &[Section], heading: &Heading, care: &Care, lost: &mut Lost) -> String {
    let mut out = String::new();
    title(&mut out, heading, care);
    let first = part.bars.first();
    let mut now = Now::default();
    if let Some(bar) = first {
        now = Now {
            key: bar.key,
            meter: if is_pickup(bar) { bar.meter } else { meter_of(bar) },
            clef: bar.clef,
            symbol: None,
        };
        let mut line = Vec::new();
        line.extend(bar.key.map(key_token));
        if let Some((_, quarters)) = opening_tempo(part) {
            line.push(format!("{}bpm", counted(quarters)));
        }
        line.push(format!("{}/{}", now.meter.0, now.meter.1));
        line.extend(bar.clef.filter(|clef| *clef != "percussion").map(str::to_owned));
        let _ = writeln!(out, "{}", line.join(" "));
    }
    if care.title_apart {
        if let Some(title) = &heading.title {
            let _ = writeln!(out, "\\title \"{}\"", plain(title));
        }
        if let Some(subtitle) = &heading.subtitle {
            let _ = writeln!(out, "\\subtitle \"{}\"", plain(subtitle));
        }
    }
    if let Some(swing) = part.swing {
        let _ = writeln!(out, "\\swing {}", trimmed((swing * 10_000.0).round() / 10_000.0));
    }
    let signs = Signs::of(part, sections, lost);
    let hits = Hits::of(part);
    for (nth, section) in sections.iter().enumerate() {
        out.push('\n');
        if section.counts_in() {
            let _ = writeln!(out, "Count {}", section.bars.len());
            continue;
        }
        let mut writer = Writer {
            part,
            signs: &signs,
            hits: &hits,
            now: &mut now,
            lost,
            opening: opening_tempo(part).map(|(bar, _)| bar),
        };
        let mut body = String::new();
        writer.section(section, &mut body);
        // A chart may start without a heading, but only with a chord.
        let bare =
            nth == 0 && section.name.is_none() && body.starts_with(|c: char| matches!(c, 'A'..='G')) && !care.bracketed.contains(&nth);
        if !bare {
            let _ = writeln!(out, "{}", header(section, care.bracketed.contains(&nth)));
        }
        out.push_str(&body);
    }
    out
}

fn title(out: &mut String, heading: &Heading, care: &Care) {
    let name = plain(heading.title.as_deref().unwrap_or("Imported chart"));
    // The title line has its own marks: a dash before the artist, and
    // brackets for the subtitle.
    let (first, _) = title_apart(&name.split_whitespace().collect::<Vec<_>>().join(" "), care.title_apart);
    out.push_str(&first);
    if let Some(subtitle) = heading.subtitle.as_ref().filter(|_| !care.title_apart) {
        let _ = write!(out, " ({})", plain(subtitle));
    }
    if let Some(artist) = &heading.artist {
        let _ = write!(out, " - {}", plain(artist));
    }
    out.push('\n');
    if let Some(transcriber) = &heading.transcriber {
        let _ = writeln!(out, "Transcribed By {}", plain(transcriber));
    }
}

/// The first tempo, and the bar it's in: written in the heading when no
/// music comes before it.
fn opening_tempo(part: &Part) -> Option<(usize, f64)> {
    let first = part.bars.iter().position(|bar| !bar.implicit).unwrap_or(0);
    part.bars
        .iter()
        .enumerate()
        .take(first + 1)
        .find_map(|(at, bar)| bar.tempos.first().filter(|(place, _)| *place == 0).map(|(_, tempo)| (at, *tempo)))
}

fn header(section: &Section, bracketed: bool) -> String {
    let word = section
        .name
        .as_deref()
        .and_then(known)
        .filter(|_| !bracketed)
        .map(|kind| match kind {
            SectionType::Intro => "IN".to_owned(),
            SectionType::Verse => "VS".to_owned(),
            SectionType::Chorus => "CH".to_owned(),
            SectionType::Bridge => "BR".to_owned(),
            SectionType::Interlude => "INT".to_owned(),
            SectionType::Pre(_) if section.note.is_some() => "PRE-CH".to_owned(),
            SectionType::Pre(_) => "PRE".to_owned(),
            other => other.abbreviation().to_uppercase(),
        });
    let mut out = match (word, &section.name) {
        (Some(word), _) => word,
        (None, None) => "IN".to_owned(),
        (None, Some(_)) => {
            let name = section.bracket_name();
            // These head a lane of the section before, unless they say how
            // many bars they have.
            let first = name.split_whitespace().next().unwrap_or_default().to_lowercase();
            if matches!(first.as_str(), "chords" | "melody" | "rhythm" | "lyrics") {
                format!("[{name}] {}", section.bars.len())
            } else {
                format!("[{name}]")
            }
        }
    };
    if let Some(note) = &section.note {
        let _ = write!(out, " ({})", plain(note).replace(['(', ')'], ""));
    }
    out
}

/// Words as they can stand between quotes.
fn plain(text: &str) -> String {
    text.replace('"', "'").replace(';', ",").replace(['\n', '\r'], " ")
}

fn trimmed(number: f64) -> String {
    let text = format!("{number:.4}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// Quarters a minute as a chart writes them: in quarters, whatever the meter.
fn counted(quarters: f64) -> String {
    trimmed((quarters * 100.0).round() / 100.0)
}

fn key_token((fifths, minor): (i8, bool)) -> String {
    let tonic = Spelling::from_fifths(i32::from(fifths) + if minor { 3 } else { 0 });
    format!("#{tonic}{}", if minor { "m" } else { "" })
}

/// The beams of a voice that a chart wouldn't draw by itself, the first and
/// last note of each: one that parts the notes of a beat, or joins notes over
/// the middle of the bar. Whole beats joined two and two are only how another
/// program beams.
fn beams_by_hand(voice: &[Note], (beats, value): (u8, u8)) -> Vec<(usize, usize)> {
    let whole = QUARTER * 4 / i64::from(value.max(1));
    let beat = if value == 8 && beats % 3 == 0 { whole * 3 } else { QUARTER };
    let half = if beats == 4 && value == 4 {
        QUARTER * 2
    } else {
        bar_length((beats, value))
    };
    let short = |at: usize| {
        voice
            .get(at)
            .filter(|note| matches!(note.head, Head::Pitches(_)) && note.length() < QUARTER)
    };
    // Two side by side that stand in one beat.
    let joined = |at: usize| short(at).zip(short(at + 1)).is_some_and(|(a, b)| a.start / beat == b.start / beat);
    let mut out = Vec::new();
    let mut open = None;
    for (at, note) in voice.iter().enumerate() {
        open = if note.beam_starts { Some(at) } else { open };
        if !note.beam_stops {
            continue;
        }
        let Some(first) = open.take().filter(|&first| short(first).is_some() && short(at).is_some()) else {
            continue;
        };
        let parted = first.checked_sub(1).is_some_and(joined) || joined(at);
        if parted || voice[first].start / half != note.start / half {
            out.push((first, at));
        }
    }
    out
}

/// The meter a bar is written in: its own, or one as long as what's in it.
/// Whether `bar` is a pickup: not counted, by the score's own saying, and
/// shorter than its meter.
fn is_pickup(bar: &Bar) -> bool {
    bar.implicit && bar.length < bar_length(bar.meter)
}

fn meter_of(bar: &Bar) -> (u8, u8) {
    let rests = bar
        .voices
        .iter()
        .flatten()
        .all(|note| matches!(note.head, Head::Rest | Head::Space));
    if bar.length == bar_length(bar.meter) || (rests && bar.harmonies.is_empty() && !is_pickup(bar)) {
        return bar.meter;
    }
    [bar.meter.1, 4, 8, 16, 32]
        .into_iter()
        .filter(|under| *under >= bar.meter.1)
        .find_map(|under| {
            let unit = QUARTER * 4 / i64::from(under);
            let over = bar.length / unit;
            (bar.length % unit == 0 && (1..=32).contains(&over)).then_some((over as u8, under))
        })
        .unwrap_or(bar.meter)
}

/// The value of a note `length` long in a tuplet of `actual` in the time of
/// `normal`, as it's written: `8t5`, `8.t5:3`.
fn tuplet_value(length: Ticks, (actual, normal): (u8, u8)) -> Option<String> {
    // Triplets, and sixes, which are two of them, have their own letter.
    if !(2..=15).contains(&actual) || !(1..=16).contains(&normal) || u32::from(actual) * 2 == u32::from(normal) * 3 || actual == normal {
        return None;
    }
    let ratio = TupletRatio::new(actual, normal);
    [1, 2, 4, 8, 16, 32, 64].into_iter().find_map(|value| {
        let plain = QUARTER * 4 / value;
        [("", plain), (".", plain * 3 / 2)].into_iter().find_map(|(dot, written)| {
            // A score's divisions may not hold a ninth of a beat exactly.
            let lasts = written as f64 * f64::from(normal) / f64::from(actual);
            ((lasts - length as f64).abs() < 1.5).then(|| format!("{value}{dot}{}", TupletText(ratio)))
        })
    })
}

/// The note values `length` is written with, the longest first: one where
/// there is one for it.
fn values(length: Ticks) -> Vec<String> {
    let whole = QUARTER * 4;
    let mut known: Vec<(Ticks, String)> = Vec::new();
    for value in [1, 2, 4, 8, 16, 32, 64] {
        let ticks = whole / value;
        known.push((ticks * 3 / 2, format!("{value}.")));
        known.push((ticks, value.to_string()));
        if ticks * 2 % 3 == 0 {
            known.push((ticks * 2 / 3, format!("{value}t")));
        }
    }
    // `1.` is no value of Keyflow's.
    known.remove(0);
    if let Some((_, one)) = known.iter().find(|(ticks, _)| *ticks == length) {
        return vec![one.clone()];
    }
    known.retain(|(_, name)| !name.ends_with('t'));
    known.sort_by_key(|(ticks, _)| std::cmp::Reverse(*ticks));
    let mut left = length;
    let mut out = Vec::new();
    for (ticks, name) in &known {
        while *ticks <= left && out.len() < 64 {
            out.push(name.clone());
            left -= ticks;
        }
    }
    // What is left is a triplet's part.
    if left > 0
        && let Some(value) = [2, 4, 8, 16, 32, 64].into_iter().find(|value| whole / value * 2 / 3 == left)
    {
        out.push(format!("{value}t"));
    }
    out
}

/// What the bars before have set.
#[derive(Debug, Default)]
struct Now {
    key: Option<(i8, bool)>,
    meter: (u8, u8),
    clef: Option<&'static str>,
    symbol: Option<String>,
}

/// The repeats and endings a chart can hold: a chart's go back inside their
/// section.
struct Signs {
    forward: Vec<bool>,
    backward: Vec<Option<u32>>,
    endings: Vec<Option<(Vec<u8>, usize)>>,
}

impl Signs {
    fn of(part: &Part, sections: &[Section], lost: &mut Lost) -> Signs {
        let bars = &part.bars;
        let section = |at: usize| sections.iter().position(|section| section.bars.contains(&at));
        let mut out = Signs {
            forward: vec![false; bars.len()],
            backward: vec![None; bars.len()],
            endings: vec![None; bars.len()],
        };
        let mut from = bars.iter().position(|bar| !bar.implicit).unwrap_or(0);
        let mut kept = true;
        let mut closed = false;
        // The first bar after the last ending read.
        let mut covered = 0;
        for (at, bar) in bars.iter().enumerate() {
            if closed && bar.ending.is_none() && at >= covered {
                (from, closed) = (at, false);
            }
            if bar.forward {
                (from, closed) = (at, false);
            }
            if let Some(numbers) = &bar.ending {
                // After the last `:|` it's the same repeat's: kept with it.
                let ends = (at..bars.len())
                    .find(|end| {
                        bars[*end].ending_stops
                            || bars[*end].backward.is_some()
                            || bars.get(end + 1).is_none_or(|next| next.ending.is_some())
                    })
                    .unwrap_or(at);
                covered = ends + 1;
                if section(from) == section(ends) && (kept || !closed) {
                    out.endings[at] = Some((numbers.clone(), ends + 1 - at));
                }
            }
            if let Some(times) = bar.backward {
                kept = section(from) == section(at);
                if kept {
                    out.forward[from] |= bars[from].forward || section(from).is_some_and(|section| sections[section].bars.start != from);
                    let named = bars[from..=at]
                        .iter()
                        .chain(bars.get(at + 1))
                        .filter_map(|bar| bar.ending.as_ref())
                        .flatten()
                        .max()
                        .copied()
                        .unwrap_or(0);
                    // An ending under more than one number says how often.
                    let said = bars[from..=at]
                        .iter()
                        .filter_map(|bar| bar.ending.as_ref())
                        .any(|numbers| numbers.len() > 1);
                    out.backward[at] = Some(if said && times <= u32::from(named) {
                        2
                    } else {
                        times.max(u32::from(named))
                    });
                } else {
                    *lost.entry("Repeats over more than one section").or_default() += 1;
                }
                closed = true;
            }
        }
        out
    }

    fn any(&self, at: usize) -> bool {
        self.forward[at] || self.backward[at].is_some() || self.endings[at].is_some()
    }
}

/// How a bar's chords are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shown {
    /// As rhythm slashes, in this voice.
    Slashes(usize),
    /// Only as symbols, over notes or over nothing.
    Symbols,
    /// The bar rests.
    Rest,
    /// Nothing is in it.
    Blank,
}

fn shown(bar: &Bar) -> Shown {
    let any = |wanted: fn(&Head) -> bool| bar.voices.iter().position(|voice| voice.iter().any(|note| wanted(&note.head)));
    if any(|head| matches!(head, Head::Pitches(_))).is_some() {
        return Shown::Symbols;
    }
    if let Some(voice) = any(|head| *head == Head::Slash) {
        return Shown::Slashes(voice);
    }
    if !bar.harmonies.is_empty() {
        Shown::Symbols
    } else if any(|head| *head == Head::Rest).is_some() {
        Shown::Rest
    } else {
        Shown::Blank
    }
}

/// One slash or rest of the score's rhythm.
#[derive(Debug, Clone)]
struct Hit {
    /// Its bar, and where that bar is on the whole score's clock.
    bar: usize,
    at: Ticks,
    end: Ticks,
    head: Head,
    beat: bool,
    tied_from: bool,
    tied: bool,
    marks: Vec<&'static str>,
    /// Where the values it was tied together from meet.
    joins: Vec<Ticks>,
    /// The symbol that starts on it: `Some(None)` is "no chord".
    symbol: Option<Option<String>>,
    /// It's the part of a pushed chord before the beat: how far.
    push: Option<&'static str>,
    /// A push cut it short: it's as long as it would be without.
    cut: bool,
}

/// The rhythm of every bar that has one, pushes found.
struct Hits {
    all: Vec<Hit>,
}

/// How far before the beat each push is.
const PUSHES: [(Ticks, &str); 4] = [(QUARTER / 2, "'"), (QUARTER / 4, "''"), (QUARTER / 8, "'''"), (QUARTER / 3, "'t")];

impl Hits {
    fn of(part: &Part) -> Hits {
        let mut all: Vec<Hit> = Vec::new();
        let mut from = 0;
        // Each hit's beat: its bar's written unit, and that bar's start.
        let mut units: Vec<(Ticks, Ticks)> = Vec::new();
        for (nth, bar) in part.bars.iter().enumerate() {
            let unit = QUARTER * 4 / i64::from(bar.meter.1);
            units.push((from, unit));
            let notes: &[Note] = match shown(bar) {
                Shown::Slashes(voice) => &bar.voices[voice],
                Shown::Rest => &bar.voices[0],
                Shown::Symbols | Shown::Blank => &[],
            };
            for note in notes {
                push_hits(nth, from, note, bar, &mut all);
            }
            from += bar.length;
        }
        for at in (0..all.len()).rev() {
            all[at].push = pushed(&all, at, &units);
            if all[at].push.is_some() && at > 0 {
                // What the push cut short is a whole beat again.
                let whole = all[at].end - all[at].at;
                let before = &mut all[at - 1];
                before.cut = before.head == Head::Slash;
                before.beat |= before.cut;
                before.end += whole;
            }
        }
        Hits { all: joined(all) }
    }
}

/// Tied in one bar, two values are one length.
fn joined(all: Vec<Hit>) -> Vec<Hit> {
    let mut out: Vec<Hit> = Vec::with_capacity(all.len());
    for hit in all {
        if let Some(last) = out.last_mut()
            && last.bar == hit.bar
            && last.tied
            && hit.tied_from
            && hit.symbol.is_none()
            && last.push.is_none()
            && hit.push.is_none()
            && !last.beat
            && (!hit.beat || hit.cut)
        {
            last.joins.push(hit.at);
            last.end = hit.end;
            last.tied = hit.tied;
            last.beat = hit.cut;
        } else {
            out.push(hit);
        }
    }
    out
}

/// A note of the rhythm, cut where a chord changes inside it.
fn push_hits(bar_at: usize, from: Ticks, note: &Note, bar: &Bar, all: &mut Vec<Hit>) {
    let inside = bar
        .harmonies
        .iter()
        .filter(|(at, _)| *at > note.start && *at < note.end)
        .map(|(at, _)| *at);
    let cuts: Vec<Ticks> = std::iter::once(note.start).chain(inside).collect();
    for (nth, &start) in cuts.iter().enumerate() {
        let end = cuts.get(nth + 1).copied().unwrap_or(note.end);
        let symbol = bar
            .harmonies
            .iter()
            .rev()
            .find(|(at, _)| *at == start)
            .map(|(_, symbol)| symbol.text.clone());
        all.push(Hit {
            bar: bar_at,
            at: from + start,
            end: from + end,
            head: if symbol == Some(None) { Head::Space } else { note.head.clone() },
            beat: note.stemless && note.head == Head::Slash,
            tied_from: note.tied_from && nth == 0,
            tied: note.tied && nth + 1 == cuts.len(),
            marks: if nth == 0 { note.marks.clone() } else { Vec::new() },
            joins: Vec::new(),
            symbol,
            push: None,
            cut: false,
        });
    }
}

/// How far `all[at]` pushes the beat after it, if it does: a chord's first
/// short slash, tied into a plain beat, with what came before it cut short
/// by as much. What follows it has been looked at already.
fn pushed(all: &[Hit], at: usize, units: &[(Ticks, Ticks)]) -> Option<&'static str> {
    let hit = &all[at];
    let (_, name) = PUSHES.into_iter().find(|(length, _)| *length == hit.end - hit.at)?;
    let on_beat = |hit: &Hit, place: Ticks| {
        let (from, unit) = units[hit.bar];
        (place - from) % unit == 0
    };
    let next = all.get(at + 1)?;
    let leads = hit.head == Head::Slash && !hit.beat && hit.tied && !hit.tied_from && hit.symbol.is_some();
    let lands = next.at == hit.end && next.tied_from && next.symbol.is_none() && next.beat && on_beat(next, next.at);
    let before = at.checked_sub(1).map(|before| &all[before])?;
    let gives_way = before.end == hit.at
        && !before.tied
        && !before.beat
        && on_beat(before, before.at)
        && (before.head != Head::Rest || !values(hit.end - before.at).is_empty());
    (leads && lands && gives_way).then_some(name)
}

/// One chord, rest or space of a bar as it's written.
#[derive(Debug, Clone)]
struct Element {
    at: Ticks,
    length: Ticks,
    /// The chord's symbol, `r` or `s`.
    name: String,
    /// `'`, `>`, `.` before it.
    before: String,
    /// ` \fermata`, `!STOP` after it.
    after: String,
    /// In beats (`C //`), not a note value.
    beats: bool,
    tied: bool,
    /// Where one of its values is tied to the next.
    joins: Vec<Ticks>,
}

struct Writer<'p, 'n> {
    part: &'p Part,
    signs: &'p Signs,
    hits: &'p Hits,
    now: &'n mut Now,
    lost: &'n mut Lost,
    /// The bar whose tempo is in the heading.
    opening: Option<usize>,
}

impl Writer<'_, '_> {
    fn lose(&mut self, what: &'static str) {
        *self.lost.entry(what).or_default() += 1;
    }

    fn section(&mut self, section: &Section, out: &mut String) {
        let mut line: Vec<String> = Vec::new();
        let mut at = section.bars.start;
        while at < section.bars.end {
            let bar = &self.part.bars[at];
            let before = self.lines_before(bar, at, at == section.bars.start);
            let run = self.rest_run(at, section.bars.end);
            let mut words = self.marks(bar, at);
            let sign = self.bars_repeat(at, section.bars.clone());
            // The last bar's final line and a repeat's own need no saying.
            let closes = at + sign.unwrap_or(run).max(1) - 1;
            if let Some(line) = self.part.bars[closes]
                .line
                .filter(|_| closes + 1 < self.part.bars.len() && self.signs.backward[closes].is_none())
            {
                words.insert(0, (0, line.to_owned()));
            }
            let (text, alone) = if let Some(bars) = sign {
                (
                    format!(
                        "{}{}",
                        words.iter().map(|(_, text)| format!("{text} ")).collect::<String>(),
                        "%".repeat(bars)
                    ),
                    true,
                )
            } else if run > 1 {
                (
                    format!(
                        "{}{}",
                        words.iter().map(|(_, text)| format!("{text} ")).collect::<String>(),
                        rest_run(run, self.now.meter)
                    ),
                    true,
                )
            } else {
                self.bar(bar, at, words)
            };
            let (text, alone) = if is_pickup(bar) {
                let meter = meter_of(bar);
                let opens = format!("!T{}/{} pickup ", meter.0, meter.1);
                // In a bar of notes it goes with the chords, inside the `<<`.
                let at = text.find("<< ").map_or(0, |at| at + 3);
                (format!("{}{opens}{}", &text[..at], &text[at..]), true)
            } else {
                (text, alone)
            };
            // After a chord a stop is that chord's.
            let stops = text.starts_with("!STOP");
            if !line.is_empty() && (!before.is_empty() || alone || stops || line.len() == 4) {
                let _ = writeln!(out, "{}", std::mem::take(&mut line).join("  "));
            }
            for own in before {
                let _ = writeln!(out, "{own}");
            }
            if alone {
                let _ = writeln!(out, "{text}");
            } else {
                line.push(text);
            }
            at += sign.unwrap_or(run.max(1));
        }
        if !line.is_empty() {
            let _ = writeln!(out, "{}", line.join("  "));
        }
        self.lyrics(section, out);
    }

    /// The lines that stand before a bar, each its own.
    fn lines_before(&mut self, bar: &Bar, at: usize, opens: bool) -> Vec<String> {
        let mut out = Vec::new();
        if bar.clef != self.now.clef {
            match bar.clef.filter(|clef| opens && *clef != "percussion") {
                Some(clef) => out.push(format!("\\clef {clef}")),
                None => self.lose("Clef changes inside a section"),
            }
            self.now.clef = bar.clef;
        }
        let meter = meter_of(bar);
        // A pickup's meter is its own bar's: what follows is in the score's.
        if meter != self.now.meter && !is_pickup(bar) {
            out.push(format!("T{}/{}", meter.0, meter.1));
            self.now.meter = meter;
        }
        if bar.key != self.now.key {
            out.extend(bar.key.map(key_token));
            self.now.key = bar.key;
        }
        if self.opening != Some(at) {
            out.extend(
                bar.tempos
                    .iter()
                    .rev()
                    .find(|(place, _)| *place == 0)
                    .map(|(_, tempo)| format!("->{}bpm", counted(*tempo))),
            );
        }
        let unit = QUARTER * 4 / i64::from(meter.1);
        let beat = |place: Ticks| place / unit + 1;
        for (place, level, above) in &bar.dynamics {
            let place = beat((*place).min(bar.length - 1));
            let on = if place > 1 { format!("@{place}") } else { String::new() };
            out.push(format!("dyn {level}{on}{}", if *above { " above" } else { "" }));
        }
        for hairpin in &bar.hairpins {
            out.push(self.hairpin(hairpin, at));
        }
        for words in &bar.words {
            let Some(group) = &words.cue else { continue };
            if words.at > 0 {
                self.lose("The beats of instrument cues (each is at its bar's start)");
            }
            out.push(format!("@{group} \"{}\"", plain(&words.text)));
        }
        out
    }

    fn hairpin(&self, hairpin: &Hairpin, at: usize) -> String {
        let bars = &self.part.bars;
        let unit = |bar: usize| QUARTER * 4 / i64::from(meter_of(&bars[bar]).1);
        let start = hairpin.at.min(bars[at].length - 1) / unit(at) + 1;
        let (mut bar, mut place) = hairpin.ends;
        if place == 0 && bar > at {
            bar -= 1;
            place = bars[bar].length;
        }
        let ends = ((place + unit(bar) - 1) / unit(bar)).max(1);
        let to = match bar - at {
            0 => ends.max(start).to_string(),
            over if place >= bars[bar].length => format!("+{over}"),
            over => format!("+{over}:{ends}"),
        };
        format!(
            "hairpin {} {start}..{to}{}",
            if hairpin.opens { '<' } else { '>' },
            if hairpin.above { " above" } else { "" }
        )
    }

    /// How many bars the sign that opens at `at` repeats, where the bars
    /// under it say nothing more and what it repeats is in the section.
    fn bars_repeat(&self, at: usize, section: std::ops::Range<usize>) -> Option<usize> {
        let bars = &self.part.bars;
        let (count, 0) = bars[at].simile_run? else { return None };
        let bare = |bar: &Bar| {
            bar.words.is_empty() && bar.signs.is_empty() && bar.dynamics.is_empty() && bar.hairpins.is_empty() && bar.tempos.is_empty()
        };
        let after = at + 1..at + count;
        (at >= section.start + count
            && at + count <= section.end
            && !(at..at + count).any(|place| self.signs.any(place) || !self.repeats_what_sounds(place, count))
            && after
                .clone()
                .all(|place| bare(&bars[place]) && bars[place].simile_run == Some((count, place - at))))
        .then_some(count)
    }

    /// Whether the chords over bar `at`, under a sign that repeats the last
    /// `count`, are none or the ones it repeats: any others are the bar's own.
    fn repeats_what_sounds(&self, at: usize, count: usize) -> bool {
        let bars = &self.part.bars;
        let said =
            |bar: &Bar| -> Vec<(Ticks, Option<String>)> { bar.harmonies.iter().map(|(at, symbol)| (*at, symbol.text.clone())).collect() };
        if bars[at].harmonies.is_empty() {
            return true;
        }
        let mut before = at;
        while let Some(back) = before.checked_sub(count) {
            before = back;
            let covered = bars[back].simile || bars[back].simile_run.is_some();
            if !(covered && bars[back].harmonies.is_empty()) {
                return said(&bars[back]) == said(&bars[at]);
            }
        }
        false
    }

    /// How many bars from `at` rest as one long rest.
    fn rest_run(&self, at: usize, end: usize) -> usize {
        let bars = &self.part.bars;
        // The long rest that covers this bar, wherever it began.
        let Some(until) = (0..=at)
            .rev()
            .take(1024)
            .find(|from| bars[*from].long_rest > 1)
            .map(|from| from.saturating_add(bars[from].long_rest))
        else {
            return 1;
        };
        let bare = |bar: &Bar| {
            bar.words.is_empty() && bar.signs.is_empty() && bar.dynamics.is_empty() && bar.hairpins.is_empty() && bar.tempos.is_empty()
        };
        let rests = |place: usize| shown(&bars[place]) == Shown::Rest && !self.signs.any(place) && !bars[place].simile;
        if !rests(at) || until <= at {
            return 1;
        }
        (at + 1..until.min(end))
            .take_while(|place| {
                rests(*place)
                    && bars[*place - 1].line.is_none()
                    && bare(&bars[*place])
                    && bars[*place].meter == bars[at].meter
                    && bars[*place].key == bars[at].key
            })
            .count()
            + 1
    }

    /// The words of a bar at their places, those of its signs first.
    fn marks(&mut self, bar: &Bar, at: usize) -> Vec<(Ticks, String)> {
        let mut out: Vec<(Ticks, String)> = Vec::new();
        out.extend(bar.signs.iter().map(|sign| (0, format!("^\"{sign}\""))));
        for words in bar.words.iter().filter(|words| words.cue.is_none() && stop_of(words).is_none()) {
            let sign = RoadSign::read(&words.text).is_some();
            let place = if sign { 0 } else { words.at };
            out.push((place, format!("{}\"{}\"", if words.above { "^" } else { "" }, plain(&words.text))));
        }
        out.extend(
            bar.harmonies
                .iter()
                .filter(|(_, symbol)| symbol.text.is_none() && symbol.shown)
                .map(|(place, _)| (*place, "^\"N.C.\"".to_owned())),
        );
        // A tempo inside the bar stands among its chords; the heading's own
        // and one at the bar's start are said before it.
        out.extend(
            bar.tempos
                .iter()
                .filter(|(place, _)| *place > 0)
                .map(|(place, tempo)| (*place, format!("->{}bpm", counted(*tempo)))),
        );
        out.sort_by_key(|(place, _)| *place);
        if let Some(starts) = bar.starts.filter(|_| at > 0) {
            out.insert(0, (0, starts.to_owned()));
        }
        out
    }

    /// A bar's own text, and whether it takes a line to itself.
    fn bar(&mut self, bar: &Bar, at: usize, words: Vec<(Ticks, String)>) -> (String, bool) {
        let mut open = String::new();
        if self.signs.forward[at] {
            open.push_str("|: ");
        }
        if let Some((numbers, length)) = &self.signs.endings[at] {
            let numbers: Vec<String> = numbers.iter().map(u8::to_string).collect();
            let _ = write!(
                open,
                "[{}{}] ",
                numbers.join(","),
                if *length > 1 { format!(":{length}") } else { String::new() }
            );
        }
        let close = match self.signs.backward[at] {
            Some(2) => " :|".to_owned(),
            Some(times) => format!(" :|x{times}"),
            None => String::new(),
        };
        let signed = self.signs.any(at);
        let marked = !words.is_empty();
        if bar.simile && at > 0 && self.repeats_what_sounds(at, 1) && !words.iter().any(|(place, _)| *place > 0) {
            if let Some((_, symbol)) = bar.harmonies.last() {
                self.now.symbol = symbol.text.clone();
            }
            let words: String = words.iter().map(|(_, text)| format!("{text} ")).collect();
            return (format!("{open}{words}%{close}"), true);
        }
        let elements = self.elements(bar, at);
        let chords = self.rhythm(&elements, words, signed, bar);
        // Hits with no chord to be the rhythm of (a drum part's) are a line of their own.
        let struck = |note: &Note| note.head == Head::Slash && !note.stemless;
        let unnamed = elements.iter().all(|element| matches!(element.name.as_str(), "s" | "r")) && bar.voices.iter().flatten().any(struck);
        let mut lanes: Vec<String> = if unnamed || bar.voices.iter().flatten().any(|note| matches!(note.head, Head::Pitches(_))) {
            bar.voices
                .iter()
                .filter(|voice| voice.iter().any(|note| matches!(note.head, Head::Pitches(_) | Head::Slash)))
                .map(|voice| self.lane(voice, meter_of(bar), false))
                .collect()
        } else {
            Vec::new()
        };
        let sounds = |voice: &&Vec<Note>| voice.iter().any(|note| matches!(note.head, Head::Pitches(_)));
        lanes.extend(bar.cues.iter().filter(sounds).map(|voice| self.lane(voice, meter_of(bar), true)));
        if lanes.is_empty() {
            (format!("{open}{chords}{close}"), signed || marked)
        } else {
            (format!("<< {open}{chords}{close} ; {} >>", lanes.join(" ; ")), true)
        }
    }

    /// What a bar's chords are, and for how long each.
    fn elements(&mut self, bar: &Bar, at: usize) -> Vec<Element> {
        let mut out = match shown(bar) {
            Shown::Slashes(_) | Shown::Rest if self.hits.all.iter().any(|hit| hit.bar == at && hit.push.is_none()) => self.struck(at),
            Shown::Rest => Vec::new(),
            _ => self.held(bar),
        };
        for words in &bar.words {
            let Some(stop) = stop_of(words) else { continue };
            if let Some(element) = out.iter_mut().find(|element| element.at == words.at && words.at < bar.length) {
                element.before.insert_str(0, &format!("{stop} "));
            } else if let Some(element) = out.iter_mut().rev().find(|element| element.at < words.at) {
                let _ = write!(element.after, " {stop}");
            }
        }
        out
    }

    /// The elements of a bar whose rhythm is written.
    fn struck(&mut self, at: usize) -> Vec<Element> {
        let hits = self.hits;
        let from: Ticks = self.part.bars[..at].iter().map(|bar| bar.length).sum();
        let mut out: Vec<Element> = Vec::new();
        let first = hits.all.partition_point(|hit| hit.bar < at);
        for (nth, hit) in hits.all.iter().enumerate().skip(first).take_while(|(_, hit)| hit.bar == at) {
            if hit.push.is_some() {
                continue;
            }
            let pushed = nth
                .checked_sub(1)
                .map(|before| &hits.all[before])
                .filter(|before| before.push.is_some());
            if let Some(symbol) = hit.symbol.as_ref().or(pushed.and_then(|push| push.symbol.as_ref())) {
                self.now.symbol = symbol.clone();
            }
            let name = match hit.head {
                Head::Rest => "r".to_owned(),
                Head::Space => "s".to_owned(),
                Head::Slash | Head::Pitches(_) => self.now.symbol.clone().unwrap_or_else(|| "s".to_owned()),
            };
            let (at, length) = (hit.at - from, hit.end - hit.at);
            let goes_on = hit.beat && hit.symbol.is_none() && pushed.is_none() && hit.marks.is_empty();
            if goes_on
                && let Some(last) = out.last_mut()
                && last.beats
                && !last.tied
                && last.at + last.length == at
            {
                last.length += length;
                last.tied = hit.tied;
                continue;
            }
            let (mut before, mut after) = pushed.map_or_else(Default::default, |push| self.chord_marks(&push.marks));
            before.push_str(pushed.and_then(|push| push.push).unwrap_or_default());
            let (own, own_after) = self.chord_marks(&hit.marks);
            before.push_str(&own);
            after.push_str(&own_after);
            out.push(Element {
                at,
                length,
                name,
                before,
                after,
                beats: hit.beat,
                tied: hit.tied,
                joins: hit.joins.iter().map(|join| join - from).collect(),
            });
        }
        out
    }

    fn chord_marks(&mut self, marks: &[&'static str]) -> (String, String) {
        let (mut before, mut after) = (String::new(), String::new());
        for mark in marks {
            match *mark {
                "accent" => before.push('>'),
                "staccato" => before.push('.'),
                "marcato" => after.push_str(" \\marcato"),
                "fermata" => after.push_str(" \\fermata"),
                _ => self.lose("Playing marks on rhythm slashes other than accents, staccatos and fermatas"),
            }
        }
        (before, after)
    }

    /// The elements of a bar whose chords are only named: each lasts until
    /// the next.
    fn held(&mut self, bar: &Bar) -> Vec<Element> {
        let mut places: Vec<(Ticks, Option<String>)> = bar
            .harmonies
            .iter()
            .filter(|(at, _)| *at < bar.length)
            .map(|(at, symbol)| (*at, symbol.text.clone()))
            .collect();
        places.sort_by_key(|(at, _)| *at);
        if shown(bar) == Shown::Blank {
            self.now.symbol = None;
        }
        if places.first().is_none_or(|(at, _)| *at > 0) {
            places.insert(0, (0, self.now.symbol.clone()));
        }
        if let Some((_, last)) = places.last() {
            self.now.symbol = last.clone();
        }
        let unit = QUARTER * 4 / i64::from(self.now.meter.1);
        let ends: Vec<Ticks> = places.iter().skip(1).map(|(at, _)| *at).chain([bar.length]).collect();
        places
            .into_iter()
            .zip(ends)
            .filter(|((at, _), end)| end > at)
            .map(|((at, symbol), end)| Element {
                at,
                length: end - at,
                beats: symbol.is_some() && at % unit == 0 && end % unit == 0,
                name: symbol.unwrap_or_else(|| "s".to_owned()),
                before: String::new(),
                after: String::new(),
                tied: false,
                joins: Vec::new(),
            })
            .collect()
    }

    /// The elements in words, `marks` among them at their places.
    fn rhythm(&mut self, elements: &[Element], marks: Vec<(Ticks, String)>, signed: bool, bar: &Bar) -> String {
        let unit = QUARTER * 4 / i64::from(self.now.meter.1);
        // Beats can't have a tempo among them: their note values can.
        let cuts: Vec<Ticks> = marks
            .iter()
            .filter(|(at, text)| *at > 0 && text.starts_with("->"))
            .map(|(at, _)| *at)
            .collect();
        let mut tokens: Vec<(Ticks, String)> = Vec::new();
        if elements.is_empty() {
            tokens.push((0, bar_rest(self.now.meter)));
        }
        let inside = marks.iter().any(|(at, _)| *at >= unit);
        for element in elements {
            let Element {
                at,
                length,
                name,
                before,
                after,
                beats,
                tied,
                joins,
            } = element;
            let end = at + length;
            let whole = *at == 0 && end >= bar.length && *beats && !tied && !signed && !inside;
            if whole {
                tokens.push((0, format!("{before}{name}{after}")));
            } else if *beats && cuts.is_empty() && at % unit == 0 && *length >= unit && length % unit == 0 {
                let count = length / unit;
                for nth in 0..count {
                    let slash = if nth == 0 { format!("{before}{name} /") } else { "/".to_owned() };
                    let ends = if nth + 1 == count {
                        format!("{after}{}", if *tied { " ~" } else { "" })
                    } else {
                        String::new()
                    };
                    tokens.push((at + nth * unit, format!("{slash}{ends}")));
                }
            } else {
                let mut places: Vec<Ticks> = std::iter::once(*at)
                    .chain(cuts.iter().chain(joins).copied().filter(|cut| cut > at && *cut < end))
                    .collect();
                places.push(end);
                places.sort_unstable();
                places.dedup();
                let silent = matches!(name.as_str(), "r" | "s");
                let mut place = *at;
                for (part, pair) in places.windows(2).enumerate() {
                    let values = values(pair[1] - pair[0]);
                    let written: Ticks = values.iter().map(|value| length_of(value)).sum();
                    if written != pair[1] - pair[0] {
                        self.lose("Rhythm slashes in fives, sevens and other tuplets (written with the nearest note values)");
                    }
                    for (nth, value) in values.into_iter().enumerate() {
                        let first = part == 0 && nth == 0;
                        if !first
                            && !silent
                            && let Some((_, last)) = tokens.last_mut()
                        {
                            last.push_str(" ~");
                        }
                        let (before, after) = if first { (before.as_str(), after.as_str()) } else { ("", "") };
                        tokens.push((place, format!("{before}{name}{}{value}{after}", if silent { "" } else { "_" })));
                        place += length_of(&value);
                    }
                }
                if *tied && let Some((_, last)) = tokens.last_mut() {
                    last.push_str(" ~");
                }
            }
        }
        for (at, text) in marks.into_iter().rev() {
            let last = tokens.len().saturating_sub(1);
            let place = tokens.iter().position(|(place, _)| *place + unit > at).unwrap_or(last);
            match tokens.get_mut(place) {
                Some((_, token)) => token.insert_str(0, &format!("{text} ")),
                None => tokens.push((0, text)),
            }
        }
        let joined = tokens.into_iter().map(|(_, text)| text).collect::<Vec<_>>().join(" ");
        // `C / / /` is `C ///`.
        let mut out = joined;
        while out.contains("/ /") {
            out = out.replace("/ /", "//");
        }
        out
    }

    /// A voice as a melody lane.
    fn lane(&mut self, voice: &[Note], meter: (u8, u8), cue: bool) -> String {
        let mut out = String::from(if cue { "m{ cue" } else { "m{" });
        let by_hand = beams_by_hand(voice, meter);
        for (at, note) in voice.iter().enumerate() {
            let (name, silent) = match &note.head {
                Head::Rest => ("r".to_owned(), true),
                Head::Space => ("s".to_owned(), true),
                Head::Slash => ("/".to_owned(), false),
                Head::Pitches(pitches) => {
                    let names: Vec<String> = pitches.iter().map(|(name, octave)| format!("{name}:{octave}")).collect();
                    (
                        if let [one] = names.as_slice() {
                            one.clone()
                        } else {
                            format!("<{}>", names.join(" "))
                        },
                        false,
                    )
                }
            };
            let in_tuplet = note.tuplet.and_then(|ratio| tuplet_value(note.length(), ratio));
            let values = in_tuplet.map_or_else(|| values(note.length()), |value| vec![value]);
            let last = values.len().saturating_sub(1);
            for (nth, value) in values.iter().enumerate() {
                let ties = |flag: bool| if flag && !silent { "~" } else { "" };
                let marks: String = if nth == 0 && !silent {
                    note.marks.iter().map(|mark| melody_mark(mark)).collect()
                } else {
                    String::new()
                };
                let _ = write!(
                    out,
                    " {}{name}{value}{}{marks}",
                    ties(nth > 0 || note.tied_from),
                    ties(nth < last || note.tied)
                );
                if !silent && note.head != Head::Slash && nth == last && note.slur_stops {
                    out.push(')');
                }
                if !silent && note.head != Head::Slash && nth == 0 && note.slur_starts {
                    out.push('(');
                }
                if nth == 0 && by_hand.iter().any(|&(first, _)| first == at) {
                    out.push('[');
                }
                if nth == last && by_hand.iter().any(|&(_, last)| last == at) {
                    out.push(']');
                }
            }
        }
        out.push_str(" }");
        out
    }

    /// The section's words, a lane for each verse.
    fn lyrics(&self, section: &Section, out: &mut String) {
        let bars = &self.part.bars[section.bars.clone()];
        let verses = bars.iter().flat_map(|bar| &bar.sung).map(|sung| sung.verse).max().unwrap_or(0);
        let lines = self.part.bars.iter().flat_map(|bar| &bar.sung).any(|sung| sung.ends_line);
        for verse in 1..=verses {
            let mut text = String::new();
            let mut fresh = true;
            let mut since = 0;
            for (nth, bar) in bars.iter().enumerate() {
                let unit = QUARTER * 4 / i64::from(meter_of(bar).1);
                let mut sung: Vec<_> = bar.sung.iter().filter(|sung| sung.verse == verse).collect();
                sung.sort_by_key(|sung| sung.at);
                // Two voices with the same words are sung as one.
                sung.dedup_by(|again, first| again.at == first.at && again.text == first.text);
                for sung in sung {
                    if !lines && !fresh && nth >= since + 4 {
                        text.push('\n');
                        fresh = true;
                    }
                    if fresh {
                        since = nth;
                    } else {
                        text.push(' ');
                    }
                    fresh = false;
                    let beat = 1.0 + sung.at as f64 / unit as f64;
                    let place = if sung.at == 0 {
                        String::new()
                    } else {
                        format!(":{}", trimmed((beat * 1000.0).round() / 1000.0))
                    };
                    let _ = write!(text, "@{}{place} {}", nth + 1, syllables(&sung.text));
                    text.push_str(if sung.hyphen { "-" } else { "" });
                    text.push_str(if sung.held { " _" } else { "" });
                    if sung.ends_line {
                        text.push('\n');
                        fresh = true;
                    }
                }
            }
            if !text.is_empty() {
                let _ = writeln!(out, "[lyrics lrc]\n{}", text.trim_end());
            }
        }
    }
}

/// Sung words as the lyric lane reads them: `-`, `_` and `@` are its marks.
fn syllables(text: &str) -> String {
    let words: Vec<String> = text
        .replace(';', ",")
        .split_whitespace()
        // `twenty-one` on one note is one syllable: its hyphen is no break.
        .map(|word| word.trim_end_matches(['-', '_']).trim_start_matches('@').replace('-', "\u{2011}"))
        .filter(|word| !word.is_empty())
        .collect();
    if words.is_empty() { "·".to_owned() } else { words.join(" ") }
}

fn melody_mark(mark: &str) -> &'static str {
    match mark {
        "accent" => "->",
        "staccato" => "-.",
        "tenuto" => "--",
        "marcato" => "-^",
        "staccatissimo" => "-!",
        "fermata" => "-fermata",
        "fall" => "-fall",
        "let-ring" => "-lv",
        _ => "",
    }
}

fn length_of(value: &str) -> Ticks {
    let number: i64 = value.trim_end_matches(['.', 't']).parse().unwrap_or(4);
    let plain = QUARTER * 4 / number;
    match value.chars().last() {
        Some('.') => plain * 3 / 2,
        Some('t') => plain * 2 / 3,
        _ => plain,
    }
}

/// The stop a boxed word is.
fn stop_of(words: &super::read::Words) -> Option<&'static str> {
    match words.text.as_str() {
        "STOP" if words.boxed => Some("!STOP"),
        "STOP GROOVE" if words.boxed => Some("!STOPGROOVE"),
        _ => None,
    }
}
