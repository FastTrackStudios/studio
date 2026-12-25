//! A plain chord sheet: chords on a line over the words, as chord sites print them.
//!
//! The sheet says nothing of rhythm, so it becomes a chart the way ChordPro does
//! ([`crate::chordpro::bring`]): a bar for each chord, the words on the lyric lane
//! in the bar of the chord they stand under. Where a line has bar lines, its bars
//! are the chart's.
//!
//! | Sheet | Chart |
//! |---|---|
//! | `[Verse 1]`, `Chorus:`, `Intro: G D` | sections; one with nothing under it is the last of its kind again |
//! | `G   D/F#   Em` over words | a bar each, the words in the bars they stand under |
//! | `| G  D | Em |`, `| G / D / |`, `%` | the bars, their chords at their beats |
//! | `x2` after a line, `|: … :|` | the line's bars again |
//! | `Key: G`, `Tempo: 96`, `Time: 3/4`, `Capo 2`, `Title:`, `by …` | the header; the capo a cue on the first bar |
//! | guitar tablature | left out, and said |

use keyflow_lang::text::rests::bar_rest;

use crate::bars::{Bar, Sound, Struck, placed};
use crate::chordpro::{Chunk, Head, Row, Section, Song, bring, heading_of, key_syntax, meter_of, plural};
use crate::keyflow::MOST_BARS;
use crate::symbols::{Symbols, is_chord};
use crate::{Format, Imported, Refused};

/// The most times `x…` repeats a line or a section.
const MOST_TIMES: usize = 16;

pub(crate) fn import(stem: &str, text: &str) -> Result<Imported, Refused> {
    let mut reader = Reader::default();
    for line in text.lines() {
        reader.line(&spaced(line));
        if reader.bars > MOST_BARS {
            break;
        }
    }
    let bars = reader.bars;
    let (song, counted, headed) = reader.song();
    let refused = |why: String| Refused::DoesNotRead {
        format: Format::ChordSheet,
        why,
    };
    if !song.sections.iter().flat_map(|section| &section.rows).any(|row| bars_in(row) > 0) {
        return Err(refused(
            "it has no chords: a chord sheet has them on a line over the words".to_owned(),
        ));
    }
    if bars > MOST_BARS {
        return Err(refused(format!("it would be over the {MOST_BARS} bars a chart may have here")));
    }
    let mut done = bring(
        &song,
        Format::ChordSheet,
        stem,
        (!counted).then_some(
            "A chord sheet has no rhythm: each chord became a bar of its own, the words in the bar of the chord they stand under",
        ),
    )?;
    if !headed {
        done.notes
            .push("The sheet has no section headings: all of it is one verse".to_owned());
    }
    Ok(done)
}

fn bars_in(row: &Row) -> usize {
    match row {
        Row::Line(chunks) => chunks.iter().filter(|chunk| chunk.chord.is_some() || chunk.bar.is_some()).count(),
        Row::Cue(_) | Row::Change { .. } => 0,
    }
}

/// `line` with its tabs as the spaces they show as, and its end trimmed.
fn spaced(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut column = 0;
    for c in line.chars() {
        let wide = if c == '\t' { 8 - column % 8 } else { 1 };
        match c {
            '\t' => out.extend(std::iter::repeat_n(' ', wide)),
            c if c.is_whitespace() => out.push(' '),
            c => out.push(c),
        }
        column += wide;
    }
    out.truncate(out.trim_end().len());
    out
}

/// One thing on a line of chords, and the column it starts at.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Mark {
    Chord(String),
    NoChord,
    /// `|`, `||`.
    Bar,
    Opens,
    Closes,
    /// `/`: a beat of the chord before.
    Beat,
    /// `.` or `-`: one too, between bar lines, in a bar drawn a beat a cell.
    Dot,
    /// `%`: the bar before again.
    Again,
    Times(usize),
    /// `(hold)`.
    Note(String),
}

/// `line` as chords, bar lines and marks; none when any of it is anything else.
fn marks(line: &str) -> Option<Vec<(usize, Mark)>> {
    marks_and(line, false)
}

/// `marks`, with any other word taken as the player's when `remarks`.
fn marks_and(line: &str, remarks: bool) -> Option<Vec<(usize, Mark)>> {
    let mut out: Vec<(usize, Mark)> = Vec::new();
    let chars: Vec<char> = line.chars().collect();
    let mut at = 0;
    while at < chars.len() {
        if chars[at] == ' ' {
            at += 1;
            continue;
        }
        let start = at;
        // Words in brackets between chords are the player's, unless they're part of a chord.
        if chars[at] == '(' {
            let end = chars[at..].iter().position(|c| *c == ')').map(|end| at + end)?;
            let inside: String = chars[at + 1..end].iter().collect();
            at = end + 1;
            let inside = inside.trim();
            match times(inside) {
                Some(times) => out.push((start, Mark::Times(times))),
                None if no_chord(inside) => out.push((start, Mark::NoChord)),
                None if is_chord(inside) => out.push((start, Mark::Chord(inside.to_owned()))),
                None if inside.is_empty() => {}
                // `(F G)`: chords all the same. `(hold)` isn't.
                None => match marks(inside).filter(|all| all.iter().all(|(_, mark)| matches!(mark, Mark::Chord(_)))) {
                    Some(all) => out.extend(all.into_iter().map(|(at, mark)| (start + 1 + at, mark))),
                    None => out.push((start, Mark::Note(inside.to_owned()))),
                },
            }
            continue;
        }
        if matches!(chars[at], '|' | ':') {
            while at < chars.len() && matches!(chars[at], '|' | ':') {
                at += 1;
            }
            let sign: String = chars[start..at].iter().collect();
            if !sign.contains('|') {
                return None;
            }
            if sign.starts_with(':') {
                out.push((start, Mark::Closes));
            }
            out.push((start, Mark::Bar));
            if sign.ends_with(':') {
                out.push((start, Mark::Opens));
            }
            continue;
        }
        while at < chars.len() && !matches!(chars[at], ' ' | '|') {
            at += 1;
        }
        // `Am:|` ends at its repeat sign.
        if at < chars.len() && chars[at] == '|' && chars[at - 1] == ':' && at - 1 > start {
            at -= 1;
        }
        let word: String = chars[start..at].iter().collect();
        match mark(&word).or_else(|| over_bass(&word, &out)) {
            Some(all) => out.extend(all.into_iter().map(|mark| (start, mark))),
            None if remarks => match out.last_mut() {
                Some((_, Mark::Note(said))) => {
                    said.push(' ');
                    said.push_str(&word);
                }
                _ => out.push((start, Mark::Note(word))),
            },
            None => return None,
        }
    }
    Some(out)
}

/// `marks` with each part between repeat signs written out, where they are
/// round only some of the line (`|: G | D :| Em |`); none where they're round
/// all of it, or none. The part played again is at no column: the words are the
/// first time's.
fn unrolled(marks: &[(usize, Mark)]) -> Option<Vec<(usize, Mark)>> {
    let sounds = |mark: &Mark| matches!(mark, Mark::Chord(_) | Mark::NoChord | Mark::Again);
    let mut out: Vec<(usize, Mark)> = Vec::new();
    // Where the part being repeated starts in `out`, and a count written in it.
    let mut from: Option<usize> = None;
    let mut inside: Option<usize> = None;
    let (mut parts, mut outside) = (0, false);
    let mut at = 0;
    while let Some((column, mark)) = marks.get(at) {
        at += 1;
        match mark {
            Mark::Opens if from.is_some() => return None,
            Mark::Opens => from = Some(out.len()),
            Mark::Times(times) if from.is_some() => inside = Some(*times),
            Mark::Closes => {
                let from = from.take()?;
                let mut part: Vec<Mark> = out[from..].iter().map(|(_, mark)| mark.clone()).collect();
                // `%` first is the bar before the sign, the second time too.
                if let Some(first) = part
                    .iter()
                    .position(|mark| *mark != Mark::Bar)
                    .filter(|at| part[*at] == Mark::Again)
                {
                    let mut bars = out[..from].split(|(_, mark)| *mark == Mark::Bar);
                    if let Some(bar) = bars.rfind(|bar| bar.iter().any(|(_, mark)| sounds(mark))) {
                        part.splice(first..=first, bar.iter().map(|(_, mark)| mark.clone()));
                    }
                }
                // `:| x3`: the count is this part's.
                let counted = marks[at..].iter().take(2).position(|(_, mark)| matches!(mark, Mark::Times(_)));
                let said = counted.and_then(|after| match marks[at + after].1 {
                    Mark::Times(times) => Some(times),
                    _ => None,
                });
                at += counted.map_or(0, |after| after + 1);
                let times = said.or(inside.take()).unwrap_or(2);
                if times > MOST_TIMES {
                    return None;
                }
                parts += 1;
                for _ in 1..times {
                    out.push((usize::MAX, Mark::Bar));
                    out.extend(part.iter().map(|mark| (usize::MAX, mark.clone())));
                }
                out.push((usize::MAX, Mark::Bar));
            }
            // Any other count is the whole line's.
            mark => {
                outside |= from.is_none() && sounds(mark);
                out.push((*column, mark.clone()));
            }
        }
    }
    (from.is_none() && parts > 0 && (outside || parts > 1)).then_some(out)
}

/// `/B` after `C`: the chord before, over another bass.
fn over_bass(word: &str, before: &[(usize, Mark)]) -> Option<Vec<Mark>> {
    let named = |bass: &str| bass.starts_with(|c| matches!(c, 'A'..='G'));
    let bass = word.strip_prefix('/').filter(|bass| named(bass))?;
    let chord = before.iter().rev().find_map(|(_, mark)| match mark {
        Mark::Chord(chord) => Some(chord.as_str()),
        _ => None,
    })?;
    let chord = chord
        .rsplit_once('/')
        .filter(|(_, bass)| named(bass))
        .map_or(chord, |(chord, _)| chord);
    let whole = format!("{chord}/{}", bass.trim_end_matches([',', '*', '.', '~']));
    is_chord(&whole).then(|| vec![Mark::Chord(whole)])
}

/// `N.C.`, `NC`, `N/C`.
fn no_chord(word: &str) -> bool {
    matches!(
        word.trim_end_matches([',', '*', '.']).to_ascii_uppercase().as_str(),
        "N.C" | "NC" | "N/C"
    )
}

/// What one word of a line of chords is.
fn mark(word: &str) -> Option<Vec<Mark>> {
    let one = |mark: Mark| Some(vec![mark]);
    if let Some(times) = times(word) {
        return one(Mark::Times(times));
    }
    match word {
        "%" => return one(Mark::Again),
        "." | "-" | "–" => return one(Mark::Dot),
        "—" | "->" | "→" | "," | "..." | "…" | "~" | "*" => return Some(Vec::new()),
        "x" | "X" => return one(Mark::NoChord),
        _ if no_chord(word) => return one(Mark::NoChord),
        _ => {}
    }
    if word.chars().all(|c| c == '/') {
        return Some(vec![Mark::Beat; word.len()]);
    }
    // `G,` and `Am*` are the chord; `G-D-Em` is three.
    let plain = word.trim_end_matches([',', '*', '.', '~']);
    if is_chord(plain) {
        return one(Mark::Chord(plain.to_owned()));
    }
    let parts: Vec<&str> = plain.split(['-', '–', '>']).filter(|part| !part.is_empty()).collect();
    (parts.len() > 1 && parts.iter().all(|part| is_chord(part)))
        .then(|| parts.into_iter().map(|part| Mark::Chord(part.to_owned())).collect())
}

/// `x2`, `2x`, `×2`, `(x2)`.
fn times(word: &str) -> Option<usize> {
    let word = word.trim().trim_matches(['(', ')', '[', ']']).trim();
    let digits = word.strip_prefix(['x', 'X', '×']).or_else(|| word.strip_suffix(['x', 'X', '×']))?;
    digits.trim().parse().ok().filter(|times| *times > 0)
}

/// Whether `line` is chords: at least one, and nothing that isn't a chord's.
fn chord_line(line: &str) -> Option<Vec<(usize, Mark)>> {
    only_chords(line).or_else(|| among_bars(line))
}

/// `|1. Em  C |`, `| Am | F | 4 times`: between bar lines, a word or two nobody
/// here reads are remarks. More of them than chords are words after all.
fn among_bars(line: &str) -> Option<Vec<(usize, Mark)>> {
    let marks = marks_and(&counts_joined(line), true).filter(|_| line.contains('|'))?;
    let count = |of: fn(&Mark) -> usize| marks.iter().map(|(_, mark)| of(mark)).sum::<usize>();
    let chords = count(|mark| usize::from(matches!(mark, Mark::Chord(_))));
    let said = count(|mark| match mark {
        Mark::Note(said) => said.split(' ').count(),
        _ => 0,
    });
    // `G | 320003` is a fingering.
    let of_bars = chords > 1 || chords == 1 && line.trim_start().starts_with('|');
    (of_bars && chords >= said).then_some(marks)
}

/// `x 2` apart is `x2`.
fn counts_joined(line: &str) -> String {
    line.replace(" x ", " x").replace(" X ", " x")
}

/// `chord_line`, with no word in it that isn't known.
fn only_chords(line: &str) -> Option<Vec<(usize, Mark)>> {
    let line = counts_joined(line);
    marks(&line).or_else(|| with_a_word_after(&line)).filter(|marks| {
        marks
            .iter()
            .any(|(_, mark)| matches!(mark, Mark::Chord(_) | Mark::NoChord | Mark::Again))
    })
}

/// `Am  F  C  G  riff`: a line of chords with a remark at its end. Three chords
/// or more, not all one: fewer may be words that happen to be chords.
fn with_a_word_after(line: &str) -> Option<Vec<(usize, Mark)>> {
    let line = line.trim_end();
    let (chords, word) = line.rsplit_once(' ')?;
    if !word.chars().all(char::is_alphabetic) {
        return None;
    }
    let mut read = marks(chords)?;
    let named: Vec<&String> = read
        .iter()
        .filter_map(|(_, mark)| if let Mark::Chord(chord) = mark { Some(chord) } else { None })
        .collect();
    if named.len() < 3 || named.iter().all(|chord| *chord == named[0]) {
        return None;
    }
    read.push((chords.chars().count() + 1, Mark::Note(word.to_owned())));
    Some(read)
}

/// Whether `text` has a line of words straight under a line of chords. Keyflow's own
/// text has its words in a lane, `[lyrics]`, and would take these for music.
pub(crate) fn is_sung(text: &str) -> bool {
    let words = |line: &str| {
        let plain = |word: &str| word.chars().all(|c| c.is_alphabetic() || "'’,.!?-".contains(c));
        // `ii V I` is chords by degree.
        let degree = |word: &str| word.chars().all(|c| matches!(c, 'i' | 'v' | 'I' | 'V'));
        let mut all = line.split_whitespace();
        all.clone().count() > 1
            && all.clone().all(plain)
            && !all.clone().all(|word| degree(word) || is_chord(word))
            && !matches!(all.next(), Some("dyn" | "hairpin"))
            && heads(line).is_none()
    };
    let lines: Vec<&str> = text.lines().collect();
    !text.to_lowercase().contains("[lyrics") && lines.windows(2).any(|two| words(two[1]) && only_chords(two[0]).is_some())
}

/// Whether `line` is a string of guitar tablature: `e|---0---|`, `B:--1--2--`.
fn is_tablature(line: &str) -> bool {
    let line = line.trim();
    let body = line
        .trim_start_matches(|c: char| matches!(c, 'A'..='G' | 'a'..='g' | '#' | ' '))
        .trim_start();
    let dashes = body.chars().filter(|c| matches!(c, '-' | '–' | '—')).count();
    let named = line.len() - body.len() <= 3;
    named
        && dashes >= 4
        && body.starts_with(['|', '-', ':', '–', '—'])
        && body
            .chars()
            .all(|c| c.is_ascii_digit() || c.is_whitespace() || "-–—|:hpbrtsvxXmPMH/\\~()<>=.*^x+oOT[]".contains(c))
}

/// A line that heads a section: its head, how often it's played, and what follows
/// on the same line.
fn heads(line: &str) -> Option<(Head, usize, &str)> {
    let line = line.trim();
    let (name, rest, sure) = if let Some((name, rest)) = line.strip_prefix('[').and_then(|line| line.split_once(']')) {
        (
            name,
            rest.trim_start_matches(':'),
            !is_chord(name.trim()) && !name.trim().is_empty(),
        )
    } else if let Some((name, rest)) = line.split_once(':').filter(|(_, rest)| !rest.starts_with('|')) {
        // `Chorus:` alone is a heading; so is `Guitar Solo:`, but not any words with a colon in them.
        // `Riff 1: Am G` is one with its chords; `Break it down: A` is words.
        let chords = chord_line(rest).is_some_and(|marks| marks.iter().filter(|(_, mark)| matches!(mark, Mark::Chord(_))).count() > 1);
        let short = (rest.trim().is_empty() || chords) && name.split_whitespace().count() <= 3 && !name.contains([',', '.']);
        (name, rest, short && last_word_heads(name))
    } else {
        (line, "", false)
    };
    let (name, before) = parted(name);
    // `[Chorus] x2`
    let (rest, after) = match times(rest) {
        Some(times) => ("", times),
        None => (rest, 1),
    };
    let known = heading_of(&name).is_some() || name.split_once('(').is_some_and(|(kind, _)| heading_of(kind).is_some());
    if !known && !sure {
        return None;
    }
    // More on the line has to be chords, or it's words.
    let bracketed = line.starts_with('[');
    if !bracketed && !rest.trim().is_empty() && chord_line(rest).is_none() {
        return None;
    }
    Some((Head::called(&name)?, before.max(after).min(MOST_TIMES), rest))
}

/// The heading that `[name]` alone on a line is, with `after` behind it; none
/// when it's a chord, or more than a heading.
pub(crate) fn bracketed_head(name: &str, after: &str) -> Option<Head> {
    // `H7`, `X/Y`: a chord nobody here reads, and no section's name.
    let odd_chord = heading_of(name).is_none() && !name.contains(char::is_whitespace) && looks_like_a_chord(name);
    if after.trim().is_empty() && !odd_chord && !matches!(mark(name).as_deref(), Some([Mark::NoChord])) {
        heads(&format!("[{name}]")).map(|(head, _, _)| head)
    } else {
        None
    }
}

/// `H7`, `Hm`, `Cis`, `am`, `X/Y`, but not `End`, `V1` or `B-part`.
fn looks_like_a_chord(name: &str) -> bool {
    if name.find(['/', '#']).is_some_and(|at| at <= 3) {
        return true;
    }
    let mut letters = name.chars();
    let rest = match letters.next() {
        Some('A'..='H') => letters.as_str(),
        // `am`: the minor chord, as German sheets write it.
        Some('a'..='h') => return matches!(letters.as_str(), "" | "m" | "is" | "es" | "s"),
        _ => return false,
    };
    // `Cis`, `Des`, `Es`.
    let bent = ["is", "es", "s", "b"]
        .iter()
        .find_map(|sign| rest.strip_prefix(sign).filter(|after| !after.starts_with("us")));
    [Some(rest), bent].into_iter().flatten().any(|kind| {
        let size = kind.trim_start_matches(|c: char| c.is_ascii_alphabetic());
        let known = matches!(
            &kind[..kind.len() - size.len()],
            "" | "m" | "M" | "maj" | "min" | "sus" | "dim" | "aug" | "add"
        );
        let figure = ["2", "4", "5", "6", "7", "9", "11", "13", "(", "+", "°", "ø"];
        known && (size.is_empty() || figure.iter().any(|sign| size.starts_with(sign)))
    })
}

/// `Guitar Solo`, `Last Chorus`: words that end in a section's kind, or begin with one.
fn last_word_heads(name: &str) -> bool {
    let mut words = name.split_whitespace();
    let kind = |word: Option<&str>| {
        word.is_some_and(|word| heading_of(word).is_some() || matches!(word.to_lowercase().as_str(), "riff" | "break" | "hook"))
    };
    kind(words.clone().next_back()) || kind(words.next())
}

/// `Chorus x2`, `Chorus (x2)`: the name, and how many times.
fn parted(name: &str) -> (String, usize) {
    let name = name.trim();
    if let Some((first, last)) = name.rsplit_once(' ')
        && let Some(times) = times(last)
    {
        return (first.trim().trim_end_matches(':').to_owned(), times);
    }
    (name.to_owned(), 1)
}

#[derive(Default)]
struct Reader {
    song: Song,
    symbols: Symbols,
    /// Chords waiting for the words under them.
    over: Option<Vec<(usize, Mark)>>,
    /// The last bar written with bar lines, for `%`.
    last_bar: Option<String>,
    /// What sounds at the end of the last bar with bar lines.
    sounding: Option<Sound>,
    capo: Option<String>,
    /// The key and tempo last said.
    key_now: Option<String>,
    tempo_now: Option<u32>,
    /// Lines over the music that are none of the header's.
    aside: Vec<String>,
    titled: bool,
    tabs: usize,
    in_tab: bool,
    tab_blocks: usize,
    /// Some line had bar lines; some line had none.
    barred: bool,
    loose: bool,
    too_often: bool,
    open_repeats: usize,
    headed: bool,
    /// Sections played again straight away (`Chorus x2`): the one before the one with the rows.
    doubled: Vec<usize>,
    /// Bars and sections made so far.
    bars: usize,
}

impl Reader {
    fn line(&mut self, line: &str) {
        if line.trim().is_empty() {
            self.flush("");
            self.in_tab = false;
            return;
        }
        if is_tablature(line) {
            self.flush("");
            self.tabs += 1;
            self.tab_blocks += usize::from(!self.in_tab);
            self.in_tab = true;
            return;
        }
        self.in_tab = false;
        if self.header(line) || self.chart_header(line) {
            return;
        }
        // `4/4 | Am | F |`: the song's meter, over its first bars.
        if let Some((before, _)) = line.split_once('|')
            && let Some(meter) = meter_of(before.trim())
            && self.over.is_none()
            && self.song.sections.iter().all(|section| section.rows.is_empty())
            && let line = format!("{}{}", " ".repeat(before.chars().count()), &line[before.len()..])
            && chord_line(&line).is_some()
        {
            self.song.meter = Some(meter);
            return self.line(&line);
        }
        if let Some((head, times, rest)) = heads(line) {
            self.flush("");
            self.headed = true;
            self.open(head, times);
            if let Some(marks) = chord_line(rest) {
                self.over = Some(marks);
            } else if !rest.trim().is_empty() {
                self.row(Row::Cue(rest.trim().to_owned()));
            }
            return;
        }
        if let Some(marks) = chord_line(line) {
            self.flush("");
            self.over = Some(marks);
            return;
        }
        // `x2` on a line of its own, under the chords it's about.
        if let Some(times) = times(line) {
            match &mut self.over {
                Some(marks) => marks.push((0, Mark::Times(times))),
                None => self.aside.push(line.trim().to_owned()),
            }
            return;
        }
        if self.over.is_some() {
            self.flush(line);
        } else if self.song.sections.is_empty() {
            self.preface(line.trim());
        } else {
            self.row(Row::Line(vec![Chunk {
                words: line.to_owned(),
                ..Chunk::default()
            }]));
        }
    }

    /// `Key: G` and its like, wherever they are.
    fn header(&mut self, line: &str) -> bool {
        let line = line.trim();
        let lower = line.to_lowercase();
        let value = |names: &[&str]| {
            names.iter().find_map(|name| {
                let rest = lower.strip_prefix(name)?;
                let rest = rest.trim_start();
                let value = rest.strip_prefix([':', '='])?;
                // Cut from the line as it was written: capitals matter in a key. A letter whose
                // small form is longer would move the place: those lines are read in small.
                Some(
                    if lower.len() == line.len() {
                        &line[line.len() - value.len()..]
                    } else {
                        value
                    }
                    .trim()
                    .to_owned(),
                )
            })
        };
        if let Some(title) = value(&["title", "song"]) {
            self.titled = true;
            self.song.title = Some(title);
        } else if let Some(artist) = value(&["artist", "band", "by"]) {
            self.song.artist = Some(artist);
        } else if let Some(key) = value(&["key", "tonality", "original key"]) {
            let first = key.split_whitespace().next().unwrap_or_default();
            // `Key: A minor`, `Key: Am`, `Key: G (capo 2)`.
            let read = key_syntax(&key.replace(' ', "")).or_else(|| key_syntax(first));
            match read {
                // `Original key:` is the song's, not where this chart goes.
                Some(key) if lower.starts_with("original") => self.song.key = self.song.key.take().or(Some(key)),
                Some(key) => match self.key_now.replace(key.clone()) {
                    // The first is the song's, wherever it is written.
                    None => self.song.key = self.song.key.take().or(Some(key)),
                    Some(before) if before != key && self.begun() => self.changes(key),
                    Some(_) => {}
                },
                None => self.aside.push(line.to_owned()),
            }
            if let Some((_, fret)) = key.to_lowercase().split_once("capo")
                && let Some(Some(capo)) = capo_of(fret.trim_matches([' ', ':', '=', ')', ']']))
            {
                self.capo = self.capo.take().or(Some(capo));
            }
        } else if let Some(tempo) = value(&["tempo", "bpm"]) {
            let digits: String = tempo
                .chars()
                .skip_while(|c| !c.is_ascii_digit())
                .take_while(char::is_ascii_digit)
                .collect();
            match digits.parse::<u32>().ok().filter(|bpm| (20..=400).contains(bpm)) {
                Some(bpm) => match self.tempo_now.replace(bpm) {
                    None => self.song.tempo = self.song.tempo.or(Some(bpm)),
                    Some(before) if before != bpm && self.begun() => self.changes(format!("->{bpm}bpm")),
                    Some(_) => {}
                },
                None => self.aside.push(line.to_owned()),
            }
        } else if let Some(time) = value(&["time signature", "time", "meter", "metre"]) {
            match meter_of(&time) {
                // Bars already written are in the meter before.
                Some(meter) if self.song.sections.is_empty() => self.song.meter = Some(meter),
                _ => self.aside.push(line.to_owned()),
            }
        } else if let Some(fret) = value(&["capo"]).or_else(|| lower.strip_prefix("capo ").map(|fret| fret.trim().to_owned())) {
            match capo_of(&fret) {
                Some(None) => {}
                // One cue, at the start: a later capo isn't it.
                Some(Some(capo)) if self.capo.as_ref().is_none_or(|first| *first == capo) => self.capo = Some(capo),
                None if value(&["capo"]).is_none() => return false,
                _ => self.aside.push(line.to_owned()),
            }
        } else {
            return false;
        }
        true
    }

    /// `96 bpm`, `#G 96bpm 3/4`: a header as Keyflow writes it, over the first chords.
    fn chart_header(&mut self, line: &str) -> bool {
        if !self.song.sections.is_empty() || self.over.is_some() {
            return false;
        }
        let line = line.to_lowercase().replace(" bpm", "bpm");
        let (mut tempo, mut meter, mut key) = (None, None, None);
        for word in line.split_whitespace() {
            let bpm = word.strip_suffix("bpm").and_then(|bpm| bpm.parse::<f32>().ok());
            if let Some(bpm) = bpm.filter(|bpm| (20.0..=400.0).contains(bpm)) {
                tempo = Some(bpm.round() as u32);
            } else if let Some(read) = meter_of(word) {
                meter = Some(read);
            } else if let Some(name) = word.strip_prefix(['#', 'b']) {
                let mut name = name.to_owned();
                if let Some(letter) = name.get_mut(..1) {
                    letter.make_ascii_uppercase();
                }
                let Some(read) = key_syntax(&name) else { return false };
                key = Some(read);
            } else {
                return false;
            }
        }
        if tempo.is_none() && meter.is_none() {
            return false;
        }
        self.song.tempo = self.song.tempo.or(tempo);
        self.song.meter = self.song.meter.or(meter);
        self.song.key = self.song.key.take().or(key);
        true
    }

    /// A line over the first chords: the title, who it's by, or neither.
    fn preface(&mut self, line: &str) {
        if let Some(artist) = line.strip_prefix("by ").or_else(|| line.strip_prefix("By ")) {
            self.song.artist = self.song.artist.take().or(Some(artist.trim().to_owned()));
        } else if !self.titled {
            self.titled = true;
            // `Song Chords by Band`, `Song by Band`, `Song - Band`.
            let parts = line
                .split_once(" by ")
                .or_else(|| line.split_once(" - "))
                .or_else(|| line.split_once(" – "));
            let (title, artist) = parts.map_or((line, None), |(title, artist)| (title, Some(artist.trim().to_owned())));
            let title = title.trim();
            let title = [" Chords", " chords", " Tab", " tab"]
                .into_iter()
                .find_map(|end| title.strip_suffix(end))
                .unwrap_or(title);
            self.song.title = Some(title.to_owned());
            self.song.artist = self.song.artist.take().or(artist);
        } else {
            self.aside.push(line.to_owned());
        }
    }

    fn open(&mut self, head: Head, times: usize) {
        self.bars += times;
        for nth in 1..=times {
            if nth < times {
                self.doubled.push(self.song.sections.len());
            }
            self.song.sections.push(Section {
                head: head.clone(),
                rows: Vec::new(),
                recall: false,
                stanza: false,
            });
        }
    }

    fn row(&mut self, row: Row) {
        if self.song.sections.is_empty() {
            self.open(Head::known("VS"), 1);
        }
        self.bars += bars_in(&row);
        if let Some(section) = self.song.sections.last_mut() {
            section.rows.push(row);
        }
    }

    /// Whether there are chords already.
    fn begun(&self) -> bool {
        self.bars > 0 || self.over.is_some()
    }

    /// From here on, `written`: a key or a tempo.
    fn changes(&mut self, written: String) {
        self.flush("");
        self.row(Row::Change { written, meter: None });
    }

    /// The chords waiting are written, over `words`.
    fn flush(&mut self, words: &str) {
        let Some(marks) = self.over.take() else { return };
        let marks = unrolled(&marks).unwrap_or(marks);
        let repeats: usize = marks
            .iter()
            .filter_map(|(_, mark)| if let Mark::Times(times) = mark { Some(*times) } else { None })
            .max()
            .unwrap_or(1);
        let closes = marks.iter().filter(|(_, mark)| *mark == Mark::Closes).count();
        let opens = marks.iter().filter(|(_, mark)| *mark == Mark::Opens).count();
        self.open_repeats += opens.abs_diff(closes);
        let repeats = if closes > 0 && opens == closes { repeats.max(2) } else { repeats };
        self.too_often |= repeats > MOST_TIMES;
        let repeats = if repeats > MOST_TIMES { 1 } else { repeats };

        let barred = marks.iter().any(|(_, mark)| *mark == Mark::Bar);
        self.barred |= barred;
        self.loose |= !barred;
        let mut chunks = if barred { self.barred(&marks) } else { self.loose(&marks) };
        let again: Vec<Chunk> = chunks
            .iter()
            .map(|(_, chunk)| chunk.clone())
            .filter(|chunk| chunk.chord.is_some() || chunk.bar.is_some())
            .collect();
        lay(words, &mut chunks);
        self.row(Row::Line(chunks.into_iter().map(|(_, chunk)| chunk).collect()));
        for _ in 1..repeats {
            self.row(Row::Line(again.clone()));
        }
    }

    /// Chords with no bar lines: a chunk each.
    fn loose(&mut self, marks: &[(usize, Mark)]) -> Vec<(usize, Chunk)> {
        let mut out: Vec<(usize, Chunk)> = Vec::new();
        let mut cue: Option<String> = None;
        for (column, mark) in marks {
            let chord = match mark {
                Mark::Chord(chord) => self.symbols.read(chord),
                Mark::NoChord => Some("N.C.".to_owned()),
                Mark::Again => out.iter().rev().find_map(|(_, chunk)| chunk.chord.clone()),
                Mark::Note(note) => {
                    cue = Some(note.clone());
                    None
                }
                _ => None,
            };
            if let Some(chord) = chord {
                out.push((
                    *column,
                    Chunk {
                        chord: Some(chord),
                        cue: cue.take(),
                        ..Chunk::default()
                    },
                ));
            }
        }
        left_over(&mut out, cue);
        out
    }

    /// Chords between bar lines: a chunk for each bar.
    fn barred(&mut self, marks: &[(usize, Mark)]) -> Vec<(usize, Chunk)> {
        let mut out: Vec<(usize, Chunk)> = Vec::new();
        let mut cue: Option<String> = None;
        for bar in marks.split(|(_, mark)| *mark == Mark::Bar) {
            // Dots and dashes are beats where the bar has as many cells with them as beats.
            let drawn = bar
                .iter()
                .filter(|(_, mark)| matches!(mark, Mark::Chord(_) | Mark::NoChord | Mark::Beat | Mark::Dot))
                .count();
            let dots = drawn == usize::from(self.song.meter.unwrap_or((4, 4)).0);
            let mut cells = 0;
            let mut struck: Vec<(usize, Sound)> = Vec::new();
            let mut again = false;
            let mut starts: Option<usize> = None;
            for (column, mark) in bar {
                match mark {
                    Mark::Chord(chord) => {
                        struck.extend(self.symbols.read(chord).map(|chord| (cells, Sound::Chord(chord))));
                        cells += 1;
                    }
                    Mark::NoChord => {
                        struck.push((cells, Sound::NoChord));
                        cells += 1;
                    }
                    Mark::Beat => cells += 1,
                    Mark::Dot if dots => cells += 1,
                    Mark::Again => again = true,
                    Mark::Note(note) => {
                        cue = Some(note.clone());
                        continue;
                    }
                    _ => continue,
                }
                starts = starts.or(Some(*column));
            }
            let Some(column) = starts else { continue };
            let text = if struck.is_empty() {
                if !again && cells == 0 {
                    continue;
                }
                match self.sounding.clone().filter(|_| !again) {
                    // Slashes and no chord: the last one goes on.
                    Some(held) => self.bar_text(vec![(0, held)], cells),
                    None => self.last_bar.clone().unwrap_or_else(|| bar_rest(self.song.meter.unwrap_or((4, 4)))),
                }
            } else {
                // Slashes before the first chord: the bar before's last one goes on.
                if let Some(held) = self.sounding.clone().filter(|_| struck[0].0 > 0) {
                    struck.insert(0, (0, held));
                }
                self.sounding = struck.last().map(|(_, sound)| sound.clone());
                self.bar_text(struck, cells)
            };
            self.last_bar = Some(text.clone());
            out.push((
                column,
                Chunk {
                    bar: Some(text),
                    cue: cue.take(),
                    ..Chunk::default()
                },
            ));
        }
        left_over(&mut out, cue);
        out
    }

    /// A bar of several chords, each at its beat.
    fn bar_text(&self, struck: Vec<(usize, Sound)>, cells: usize) -> String {
        let mut bar = Bar::new(self.song.meter.unwrap_or((4, 4)));
        let lead = struck.first().map_or(0, |(at, _)| *at);
        let onsets: Vec<usize> = struck.iter().map(|(at, _)| at - lead).collect();
        let (parts, places) = placed(&onsets, cells - lead, bar.meter);
        bar.parts = parts;
        bar.struck = struck
            .into_iter()
            .zip(places)
            .map(|((_, sound), at)| Struck::new(at, sound))
            .collect();
        bar.chords(false)
    }

    /// The sheet as a song, whether all its bars are its own, and whether it has headings.
    fn song(mut self) -> (Song, bool, bool) {
        self.flush("");
        let mut song = self.song;
        // `Chorus x2` with its rows under it: they're the first's, and the second is it again.
        for at in self.doubled.into_iter().rev() {
            let (before, after) = song.sections.split_at_mut(at + 1);
            let (Some(one), Some(two)) = (before.last_mut(), after.first_mut()) else {
                continue;
            };
            if !two.rows.is_empty() {
                std::mem::swap(&mut one.rows, &mut two.rows);
            }
        }
        // Nothing under a heading: the last of its kind again.
        let mut seen: Vec<String> = Vec::new();
        for section in &mut song.sections {
            section.recall = section.rows.is_empty() && seen.contains(&section.head.kind);
            if !section.rows.is_empty() {
                seen.push(section.head.kind.clone());
            }
        }
        if let Some(capo) = &self.capo
            && let Some(first) = song.sections.first_mut()
        {
            first.rows.insert(0, Row::Cue(capo.clone()));
        }
        song.losses.extend(self.symbols.losses());
        if self.tabs > 0 {
            song.losses.push(format!(
                "{} of guitar tablature ({}): tablature isn't read",
                plural(self.tab_blocks, "block"),
                plural(self.tabs, "line")
            ));
        }
        if self.too_often {
            song.losses
                .push(format!("A repeat of more than {MOST_TIMES} times: its line is written once"));
        }
        if self.open_repeats > 0 {
            song.losses
                .push("Repeat signs that open on one line and close on another: the bars are written once".to_owned());
        }
        if !self.aside.is_empty() {
            let shown: Vec<String> = self
                .aside
                .iter()
                .take(4)
                .map(|line| format!("“{}”", line.chars().take(60).collect::<String>()))
                .collect();
            song.losses.push(format!(
                "{} the chart has no place for: {}{}",
                plural(self.aside.len(), "line"),
                shown.join(", "),
                if self.aside.len() > 4 { "…" } else { "" }
            ));
        }
        (song, self.barred && !self.loose, self.headed)
    }
}

/// A note after the last chord is said on it.
fn left_over(out: &mut [(usize, Chunk)], cue: Option<String>) {
    if let (Some(cue), Some((_, last))) = (cue, out.last_mut()) {
        last.cue = last.cue.take().or(Some(cue));
    }
}

/// `words` under `chunks`: each word whole, with the last chord that stands at or
/// before its middle; those before the first chord in a chunk of their own.
fn lay(words: &str, chunks: &mut Vec<(usize, Chunk)>) {
    let mut lead = String::new();
    let mut column = 0;
    for word in words.split(' ') {
        let length = word.chars().count();
        if length > 0 {
            let middle = column + length / 2;
            let into = match chunks.iter_mut().rev().find(|(at, _)| *at <= middle) {
                Some((_, chunk)) => &mut chunk.words,
                None => &mut lead,
            };
            into.push_str(word);
            into.push(' ');
        }
        column += length + 1;
    }
    if !lead.is_empty() {
        chunks.insert(
            0,
            (
                0,
                Chunk {
                    words: lead,
                    ..Chunk::default()
                },
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chords_are_told_from_words() {
        for line in [
            "G  D/F#  Em7   C",
            "      Am",
            "| G | D  Em | C |",
            "|: G / D / | Em :| x3",
            "G D Em C x2",
            "N.C.  E7#9",
            "G - D - Em",
            "Am  (let ring)  F",
            "G-D-Em",
            "|1. Em  C |",
            "| Am | F | 4 times",
            "C  /B  Am  /G",
            "(N.C.)  G",
            "N/C  G",
        ] {
            assert!(chord_line(line).is_some(), "{line}");
        }
        for line in [
            "A day by the water",
            "Am I the only one",
            "Go",
            "Do be good",
            "x2",
            "|  |",
            "Baby come back",
            "Capo 2",
            "| Am | F | well I never |",
            "Emma, Emma",
            "Hey /B Am",
            "G | 320003",
            "D | xx0232",
            "/G",
        ] {
            assert!(chord_line(line).is_none(), "{line}");
        }
    }

    #[test]
    fn words_under_chords_are_told_from_a_chart() {
        for text in ["G  C\nla la\n", "VS\nAm F\nWell, don't go\n"] {
            assert!(is_sung(text), "{text}");
        }
        for text in [
            "VS 4\nG C\ndyn mf\nG C\n",
            "VS 4\nG C\nii V\nChorus\n",
            "VS 2\nG C\n\nGuitar Solo:\nG C\n",
            "VS 2\nG C\n[lyrics]\nG\nla la\n",
        ] {
            assert!(!is_sung(text), "{text}");
        }
    }

    #[test]
    fn tablature_is_told_from_chords_and_words() {
        for line in [
            "e|---0-2--|",
            "B|--1h3---1---|",
            "G -----2-----",
            "|-----3/5---|",
            "Eb|---5---5b7--|",
        ] {
            assert!(is_tablature(line), "{line}");
        }
        for line in ["| G | D |", "well--I never", "G - D - Em - C", "---", "e"] {
            assert!(!is_tablature(line), "{line}");
        }
    }

    #[test]
    fn headings_are_told_from_words() {
        let head = |line: &str| heads(line).map(|(head, times, rest)| (head.kind, times, rest.trim().to_owned()));
        assert_eq!(head("[Verse 1]"), Some(("VS".into(), 1, String::new())));
        assert_eq!(head("Chorus:"), Some(("CH".into(), 1, String::new())));
        assert_eq!(head("PRE-CHORUS"), Some(("PRE".into(), 1, String::new())));
        assert_eq!(head("[Pre Chorus]"), Some(("PRE".into(), 1, String::new())));
        assert_eq!(head("[Chorus] x2"), Some(("CH".into(), 2, String::new())));
        assert_eq!(head("Chorus (x3)"), Some(("CH".into(), 3, String::new())));
        assert_eq!(head("Intro: G D Em"), Some(("IN".into(), 1, "G D Em".into())));
        assert_eq!(head("Guitar Solo:"), Some(("Guitar Solo".into(), 1, String::new())));
        assert_eq!(head("[Slow part]"), Some(("Slow part".into(), 1, String::new())));
        assert_eq!(head("She said:"), None);
        assert_eq!(head("Verse after verse we sing"), None);
        assert_eq!(head("[Am]"), None);
    }

    #[test]
    fn a_word_goes_with_the_chord_over_its_first_half() {
        let chunk = |column: usize| (column, Chunk::default());
        let mut chunks = vec![chunk(4), chunk(13)];
        //    0123456789012345
        lay("The river runs on", &mut chunks);
        let words: Vec<&str> = chunks.iter().map(|(_, chunk)| chunk.words.trim()).collect();
        assert_eq!(words, ["The", "river runs", "on"]);
    }
}

/// `2`, `on 2nd fret`, `III` as a cue; none in it for no capo at all, and
/// nothing for what isn't a fret.
fn capo_of(said: &str) -> Option<Option<String>> {
    let said = said.to_lowercase();
    let fret = said
        .trim_start_matches("on ")
        .trim_start_matches("at ")
        .trim_start_matches("fret ")
        .trim();
    if fret.is_empty() || fret.starts_with("no") || fret.starts_with('0') {
        return Some(None);
    }
    if fret.split_whitespace().count() > 3 {
        return None;
    }
    let romans = ["i", "ii", "iii", "iv", "v", "vi", "vii", "viii", "ix", "x", "xi", "xii"];
    if let Some(at) = romans.iter().position(|roman| *roman == fret) {
        return Some(Some(format!("Capo {}", at + 1)));
    }
    let digits = &fret[..fret.len() - fret.trim_start_matches(|c: char| c.is_ascii_digit()).len()];
    let on_the_neck = digits.parse().is_ok_and(|at: u32| (1..=12).contains(&at));
    on_the_neck.then(|| Some(format!("Capo {fret}")))
}
