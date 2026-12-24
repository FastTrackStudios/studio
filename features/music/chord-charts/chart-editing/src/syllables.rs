//! Syllables written into a section's lyric lanes, each at its own place:
//! every other word of the lane, and every other lane, stays where it is.
//!
//! A lane writes a word after its place (`@3:2.5 Ho-`), and a word with no
//! place of its own is sung with the one before it. So a lane is read as
//! its words, each with its place, and written with a place wherever it
//! differs from the word before.

use chart::{ChartRefusal, Syllable, TICKS_PER_WHOLE};
use chord_chart::Chart;

use crate::page::drawn;
use crate::text::{block, header, lanes, line_of, splice};

/// Two places closer than this, in beats, are one: a lane writes three decimals.
const SAME: f64 = 0.01;

/// `syllables` written into `verse` (from 1) of their bars' sections.
pub(crate) fn set_syllables(text: &str, chart: &Chart, verse: u32, syllables: &[Syllable]) -> Result<String, ChartRefusal> {
    // Each drawn bar's section and its place in it.
    let bars: Vec<(usize, usize)> = chart
        .sections
        .iter()
        .enumerate()
        .filter(|(_, section)| drawn(section))
        .flat_map(|(s, section)| (0..section.measures().len()).map(move |i| (s, i)))
        .collect();
    let mut sections: Vec<(usize, Vec<(usize, &Syllable)>)> = Vec::new();
    for syllable in syllables {
        let (section, index) = *bars
            .get(syllable.bar.wrapping_sub(1) as usize)
            .ok_or(ChartRefusal::NoSuchBar { bar: syllable.bar })?;
        match sections.iter_mut().find(|(s, _)| *s == section) {
            Some((_, theirs)) => theirs.push((index, syllable)),
            None => sections.push((section, vec![(index, syllable)])),
        }
    }
    let mut edits = Vec::new();
    for (section, theirs) in sections {
        edits.extend(section_edit(text, chart, section, verse as usize, &theirs)?);
    }
    Ok(splice(text, edits))
}

/// What writes `syllables` (each with its bar's index) into section `s`'s
/// lane of `verse`; None when there is nothing to change.
fn section_edit(
    text: &str,
    chart: &Chart,
    s: usize,
    verse: usize,
    syllables: &[(usize, &Syllable)],
) -> Result<Option<((usize, usize), String)>, ChartRefusal> {
    let bar = syllables.first().map_or(0, |(_, syllable)| syllable.bar);
    let block = block(text, chart, s)?;
    let verses = lanes(text, block);
    let write = |lane: &mut Lane| {
        for (index, syllable) in syllables {
            let meter = chart.sections[s].measures()[*index].time_signature.1;
            let beat = f64::from(syllable.at) / f64::from(TICKS_PER_WHOLE / u32::from(if meter == 0 { 4 } else { meter })) + 1.0;
            lane.set((index + 1, beat), &syllable.word, syllable.starts_line);
        }
    };
    if let Some(&(from, to)) = verses.get(verse - 1) {
        let (head, words, after) = parts(&text[from..to]);
        let mut lane = Lane::read(&words);
        if !lane.words.is_empty() && !words.split_whitespace().any(|word| stamp(word).is_some()) {
            return Err(ChartRefusal::CannotEdit {
                bar,
                why: "its section's words aren't placed on beats".to_owned(),
            });
        }
        write(&mut lane);
        let written = lane.to_text();
        let head = if lane.words.is_empty() {
            String::new()
        } else {
            format!("{head}\n")
        };
        return Ok(Some(((from, to), format!("{head}{written}{after}"))));
    }
    let mut lane = Lane::default();
    write(&mut lane);
    if lane.words.is_empty() {
        return Ok(None);
    }
    if verse > verses.len() + 1 {
        return Err(ChartRefusal::CannotEdit {
            bar,
            why: format!("its section has no verse {} yet", verse - 1),
        });
    }
    // Under the verse before, else after the section's last bar (a section
    // that is only its header plays another's bars: after that).
    let (at, name) = match verses.last() {
        Some(&(from, to)) => (from + text[from..to].len() - parts(&text[from..to]).2.len(), verse.to_string()),
        None => {
            let own = chart.sections[s]
                .measures()
                .iter()
                .filter_map(|measure| measure.source_span)
                .map(|span| line_of(text, span.start));
            let last = own.filter(|(from, to)| *from >= block.0 && *to <= block.1).map(|(_, to)| to).max();
            // Its header, and any line under it (`bar 2: Am`).
            let headed = || -> Result<usize, ChartRefusal> {
                let from = header(text, chart, s)?.0;
                Ok(text[from..block.1].find("\n\n").map_or(block.1, |at| from + at + 1))
            };
            (last.map_or_else(headed, Ok)?, "lrc".to_owned())
        }
    };
    let line = if at == 0 || text[..at].ends_with('\n') { "" } else { "\n" };
    Ok(Some(((at, at), format!("{line}[lyrics {name}]\n{}", lane.to_text()))))
}

/// A lane's text as its `[lyrics …]`, its words, and what follows them (from
/// the first blank line on: not the lane's).
fn parts(lane: &str) -> (&str, String, &str) {
    let (first, lines) = lane.split_once('\n').unwrap_or((lane, ""));
    let (own, after) = match lines.find("\n\n") {
        _ if lines.starts_with('\n') => ("", lines),
        Some(at) => lines.split_at(at + 1),
        None => (lines, ""),
    };
    // Words on the `[lyrics]` line itself are the lane's first.
    match first.find(']') {
        Some(at) if !first[at + 1..].trim().is_empty() => (&first[..=at], format!("{}\n{own}", first[at + 1..].trim()), after),
        _ => (first, own.to_owned(), after),
    }
}

/// A place as a lane writes it: the bar of its section and the beat, both from 1.
type Place = (usize, f64);

fn same(a: Place, b: Place) -> bool {
    a.0 == b.0 && (a.1 - b.1).abs() < SAME
}

/// `@3:2.5` as its place.
fn stamp(word: &str) -> Option<Place> {
    let place = word.strip_prefix('@')?;
    let (bar, beat) = place.split_once(':').unwrap_or((place, "1"));
    Some((bar.parse().ok()?, beat.parse().ok().filter(|beat| *beat >= 1.0)?))
}

/// `place` as a lane writes it: beat 1 is the bar alone.
fn stamped((bar, beat): Place) -> String {
    let beat = format!("{beat:.3}");
    match beat.trim_end_matches('0').trim_end_matches('.') {
        "1" => format!("@{bar}"),
        beat => format!("@{bar}:{beat}"),
    }
}

/// A word of a lane.
struct Word {
    place: Place,
    /// Its place as written before it, when it is.
    stamp: Option<String>,
    word: String,
    /// The line ends after it, with this (a comment, or nothing).
    end: Option<String>,
}

/// A lyric lane as its words.
#[derive(Default)]
struct Lane {
    /// Comment lines before the first word.
    opening: String,
    words: Vec<Word>,
}

impl Lane {
    fn read(text: &str) -> Lane {
        let mut lane = Lane::default();
        let mut place = (1, 1.0);
        for line in text.lines() {
            let (words, comment) = line.split_at(line.find(';').unwrap_or(line.len()));
            let had = lane.words.len();
            let mut written = None;
            for word in words.split_whitespace() {
                if let Some(at) = stamp(word) {
                    place = at;
                    written = Some(word.to_owned());
                } else {
                    lane.words.push(Word {
                        place,
                        stamp: written.take(),
                        word: word.to_owned(),
                        end: None,
                    });
                }
            }
            let sung = lane.words.len() > had;
            match lane.words.last_mut() {
                Some(last) if sung => {
                    last.end = Some(if comment.is_empty() { String::new() } else { format!(" {comment}") });
                }
                _ if comment.is_empty() => {}
                Some(last) => last.end.get_or_insert_default().push_str(&format!("\n{comment}")),
                None => lane.opening.push_str(&format!("{comment}\n")),
            }
        }
        lane
    }

    fn to_text(&self) -> String {
        let mut out = self.opening.clone();
        let mut before: Option<Place> = None;
        for word in &self.words {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push(' ');
            }
            match &word.stamp {
                Some(stamp) => out.push_str(&format!("{stamp} ")),
                None if before.is_none_or(|before| !same(before, word.place)) => out.push_str(&format!("{} ", stamped(word.place))),
                None => {}
            }
            before = Some(word.place);
            out.push_str(&word.word);
            if let Some(end) = &word.end {
                out.push_str(end);
                out.push('\n');
            }
        }
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out
    }

    /// `text` sung at `place` and nothing else there; blank, nothing.
    fn set(&mut self, place: Place, text: &str, starts_line: bool) {
        let there: Vec<usize> = (0..self.words.len()).filter(|i| same(self.words[*i].place, place)).collect();
        let stamp = there.first().and_then(|i| self.words[*i].stamp.clone());
        // After the last word sung before it.
        let at = there.first().copied().unwrap_or_else(|| {
            self.words
                .iter()
                .rposition(|word| word.place.0 < place.0 || (word.place.0 == place.0 && word.place.1 < place.1))
                .map_or(0, |i| i + 1)
        });
        let was_there = !there.is_empty();
        let mut end: Option<String> = None;
        for i in there.into_iter().rev() {
            if let Some(theirs) = self.words.remove(i).end {
                end = Some(theirs + &end.unwrap_or_default());
            }
        }
        let new: Vec<&str> = text.split_whitespace().collect();
        if new.is_empty() {
            // Its line still ends where it did.
            if let (Some(end), Some(before)) = (end, at.checked_sub(1).map(|i| &mut self.words[i])) {
                let had = before.end.take();
                // The whole line went: the one before ends as it did.
                before.end = Some(had.map_or(end.clone(), |had| {
                    if end.is_empty() {
                        had
                    } else {
                        format!("{had}\n{}", end.trim_start())
                    }
                }));
            }
            return;
        }
        let next_in_bar = self.words.get(at).is_some_and(|next| next.place.0 == place.0);
        let empty = self.words.is_empty();
        match at.checked_sub(1).map(|i| &mut self.words[i]) {
            Some(before) => {
                let heads_next = next_in_bar && before.place.0 != place.0;
                if !was_there && !starts_line && !heads_next && before.end.is_some() {
                    // On at the end of the line before.
                    end = before.end.take();
                } else if starts_line && before.end.is_none() {
                    before.end = Some(String::new());
                } else if !was_there && starts_line {
                    end = Some(String::new());
                }
            }
            None if empty => end = end.or(Some(String::new())),
            None => {}
        }
        let last = new.len() - 1;
        let words = new.into_iter().enumerate().map(|(i, word)| Word {
            place,
            stamp: stamp.clone().filter(|_| i == 0),
            word: word.to_owned(),
            end: if i == last { end.take() } else { None },
        });
        let words: Vec<Word> = words.collect();
        self.words.splice(at..at, words);
    }
}
