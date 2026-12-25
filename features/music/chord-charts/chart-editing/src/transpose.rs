//! A whole chart moved to another key: its keys, chords and written notes
//! together, everything else of its text byte for byte.
//!
//! What moves is found in the text by its writing: a chord or a key by its
//! word on a line of music, a note in its `m{ }`. (Not by the parser's
//! spans: in a repeat or a layered bar they count from the line.) Numbers
//! and numerals name a place in the key, so they stay as written and only
//! the key moves. A chart that names no key gets none. The
//! text made is then read back and held against the chart it came from
//! ([`moved`]): every pitch the same distance away and nothing else
//! different, or the move is refused and nothing changes.

use std::collections::{BTreeMap, BTreeSet};

use chart::{BarRange, ChartRefusal, Way};
use chord_chart::chart::Chart;
use chord_chart::chart::melody::{Melody, MelodyNote, grace_pitches};
use chord_chart::chart::track::Track;
use chord_chart::chart::types::{ChordInstance, Measure, RhythmElement};
use chord_chart::chord::{Chord, ChordQuality};
use chord_chart::key::{Key, ScaleMode};
use chord_chart::primitives::{Accidental, MusicalNote, RootNotation};
use keyflow_lang::text::barlines::parse_barline;
use keyflow_lang::text::breaks::parse_break;
use keyflow_lang::text::chart::read_document;

use crate::bars::{Force, bars_of, cannot, cells, number, read, same, set_apart};
use crate::page::{drawn, drawn_bars};
use crate::text::{block, is_key_token, key_token, reads, set_key, splice};

/// The keys a chart is written in, by semitone from C.
pub(crate) const MAJORS: [&str; 12] = ["C", "Db", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B"];
const MINORS: [&str; 12] = ["C", "C#", "D", "Eb", "E", "F", "F#", "G", "G#", "A", "Bb", "B"];

/// `text` with every key, chord and written note `by` semitones higher
/// (lower when negative).
///
/// # Errors
///
/// [`ChartRefusal::DoesNotRead`]: `text` isn't a chart.
/// [`ChartRefusal::CannotEdit`]: something in it can't be moved safely;
/// names the first bar that would have come out wrong.
pub fn transpose(text: &str, by: i8) -> Result<String, ChartRefusal> {
    if by % 12 == 0 {
        reads(text)?;
        return Ok(text.to_owned());
    }
    moved_or_same(text, by)?.ok_or_else(nothing)
}

/// [`transpose`]; none when nothing in `text` is written by letter, and it
/// reads the same in any key.
pub(crate) fn moved_or_same(text: &str, by: i8) -> Result<Option<String>, ChartRefusal> {
    whole(text, by, None)
}

fn nothing() -> ChartRefusal {
    cannot(1, "it has nothing to transpose: no key, no chord by letter and no written note")
}

/// [`transpose`], or of `bars` only: their chords and notes, the key as it
/// was.
pub(crate) fn transpose_chart(text: &str, by: i8, bars: Option<BarRange>) -> Result<String, ChartRefusal> {
    match bars {
        None => transpose(text, by),
        Some(bars) if by % 12 == 0 => read(text)
            .map(|_| text.to_owned())
            .map_err(|_| cannot(bars.from, "the chart doesn't read")),
        Some(bars) => part(text, by, None, bars),
    }
}

/// The key a chart's header gives it.
fn opening_key(chart: &Chart) -> Option<Key> {
    let change = chart.key_changes.first();
    change
        .map_or(&chart.initial_key, |change| &change.from_key)
        .clone()
        .or(chart.initial_key.clone())
}

/// The whole of `text` in `key` (`A`, `Ebm`), the shortest way there; as it
/// is when it's in that key.
///
/// # Errors
///
/// As [`transpose`]; also when the chart names no key.
pub fn in_key(text: &str, key: &str) -> Result<String, ChartRefusal> {
    let chart = read_document(text).map_err(ChartRefusal::does_not_read)?;
    let asked = key.trim().trim_end_matches('m');
    if opening_key(&chart).is_some_and(|now| now.root.name == asked) {
        return Ok(text.to_owned());
    }
    transpose_to(text, key, Way::Closest, None)
}

/// `text`, or `bars` of it, in the key on `key` (`A`, `Gb`: major or minor
/// as the chart is), the shortest way there or up or down. Bars of a chart
/// get the key at their start and the old one after them.
///
/// # Errors
///
/// As [`transpose`]; also when the chart names no key, or is in that one.
pub(crate) fn transpose_to(text: &str, key: &str, way: Way, bars: Option<BarRange>) -> Result<String, ChartRefusal> {
    reads(text)?;
    let chart = read_document(text).map_err(ChartRefusal::does_not_read)?;
    let first = bars.map_or(1, |bars| bars.from.min(bars.to));
    let to = MusicalNote::from_string(key.trim().trim_end_matches('m')).ok_or_else(|| ChartRefusal::NotAKey { key: key.to_owned() })?;
    let named = Keys::of(text, &chart, 0, None).opens(text, &chart);
    let from = match bars {
        None => opening_key(&chart),
        Some(_) => {
            let read = read(text)?;
            let force = Force::all(&read);
            let force = force.get(first as usize - 1).ok_or(ChartRefusal::NoSuchBar { bar: first })?;
            force.key.as_deref().and_then(|key| Key::parse(key).ok())
        }
    };
    let Some(from) = from.filter(|_| named) else {
        return Err(cannot(first, "the chart names no key: set its key first (K)"));
    };
    if from.root.name == to.name {
        return Err(cannot(first, format!("it's in {} already", from.short_name())));
    }
    let up = (i16::from(to.semitone) - i16::from(from.root.semitone)).rem_euclid(12) as i8;
    let by = match way {
        Way::Closest if up > 6 => up - 12,
        Way::Closest | Way::Up => up,
        Way::Down if up == 0 => 0,
        Way::Down => up - 12,
    };
    let spelled = AskedKey { from, to };
    match bars {
        None => whole(text, by, Some(&spelled))?.ok_or_else(nothing),
        Some(bars) => part(text, by, Some(&spelled), bars),
    }
}

/// The key bar `bar` of `text` is in (`G`, `F#m`); none when the chart
/// names none.
#[must_use]
pub fn key_at(text: &str, bar: u32) -> Option<String> {
    let chart = read(text).ok()?;
    if !Keys::of(text, &chart, 0, None).opens(text, &chart) {
        return None;
    }
    Force::all(&chart).into_iter().nth(bar.checked_sub(1)? as usize)?.key
}

fn whole(text: &str, by: i8, spelled: Option<&AskedKey>) -> Result<Option<String>, ChartRefusal> {
    reads(text)?;
    let chart = read_document(text).map_err(ChartRefusal::does_not_read)?;
    let keys = Keys::of(text, &chart, by, spelled);
    let mut edits = keys.edits();
    edits.extend(music_edits(text, &chart, &keys, &|_| true)?);
    if edits.is_empty() {
        return Ok(None);
    }
    let made = splice(text, edits);
    let after = read_document(&made).map_err(ChartRefusal::does_not_read)?;
    moved(&chart, &after, by, keys.opens(text, &chart))?;
    Ok(Some(made))
}

/// The chords and notes of `text` moved, those at the places `wanted`.
fn music_edits(
    text: &str,
    chart: &Chart,
    keys: &Keys,
    wanted: &dyn Fn(usize) -> bool,
) -> Result<Vec<((usize, usize), String)>, ChartRefusal> {
    let mut edits = Vec::new();
    let of_chord = |(from, to): (usize, usize)| {
        chord_edits(&text[from..to], &keys.at(from))
            .into_iter()
            .map(move |((a, b), new)| ((from + a, from + b), new))
    };
    edits.extend(
        chords(text, chart, is_chord)
            .into_iter()
            .filter(|(from, _)| wanted(*from))
            .flat_map(of_chord),
    );
    for (from, to) in melodies(text).into_iter().filter(|(from, _)| wanted(*from)) {
        edits.push(((from, to), move_melody(&text[from..to], &keys.at(from))));
    }
    edits.extend(
        lyric_chords(text, |word| is_chord(word) && plain_chord(word))?
            .into_iter()
            .filter(|(from, _)| wanted(*from))
            .flat_map(of_chord),
    );
    Ok(edits)
}

/// Bars `bars` of `text` moved, the others byte for byte (but for a line or
/// a section that plays one of them again, written out). With `spelled`
/// their keys move too, and the one after them is written again.
fn part(text: &str, by: i8, spelled: Option<&AskedKey>, bars: BarRange) -> Result<String, ChartRefusal> {
    let (first, last) = (bars.from.min(bars.to), bars.from.max(bars.to));
    if blocks(text).len() > 1 {
        return Err(cannot(first, "a chart with its words in a part of their own is transposed whole"));
    }
    let text = set_apart(text, first, last)?;
    let chart = read(&text)?;
    let moving = first as usize - 1..last as usize;
    let measures = drawn_bars(&chart);
    let in_bars = cells(&measures);
    // What is in no bar (a line of words with their chords) is its
    // section's, and moves when all of that does.
    let mut sections = Vec::new();
    for at in crate::text::sections(&chart) {
        let own = bars_of(&chart, at);
        if !own.is_empty() && moving.start <= own.start && own.end <= moving.end {
            sections.push(block(&text, &chart, at)?);
        }
    }
    let wanted = |at: usize| match in_bars.iter().find(|cell| (cell.start..cell.end).contains(&at)) {
        Some(cell) => cell.bars.clone().any(|bar| moving.contains(&bar)),
        None => sections.iter().any(|(from, to)| (*from..*to).contains(&at)),
    };
    let keys = Keys::of(&text, &chart, by, spelled);
    let edits = music_edits(&text, &chart, &keys, &wanted)?;
    if edits.is_empty() && spelled.is_none() {
        return Err(cannot(first, "nothing there to transpose: no chord by letter and no written note"));
    }
    let mut made = splice(&text, edits);
    let mut after = read(&made)?;
    moved_part(&chart, &after, &moving, by)?;
    let Some(spelled) = spelled else { return Ok(made) };

    // The key: moved in the bars, and as it was after them.
    let was = Force::all(&chart);
    let wants: Vec<Option<String>> = was
        .iter()
        .enumerate()
        .map(|(bar, force)| {
            let key = force.key.as_ref()?;
            if !moving.contains(&bar) {
                return Some(key.clone());
            }
            let key = Key::parse(key).ok()?;
            Some(Move::new(key, by, Some(spelled)).to.short_name())
        })
        .collect();
    let music = after.clone();
    for (bar, want) in wants.iter().enumerate() {
        let Some(want) = want else { continue };
        if Force::all(&after).get(bar).is_some_and(|now| now.key.as_ref() != Some(want)) {
            made = set_key(&made, &after, number(bar), want)?;
            after = read(&made)?;
        }
    }
    let (had, have, now) = (drawn_bars(&music), drawn_bars(&after), Force::all(&after));
    let right = had.len() == have.len()
        && now
            .iter()
            .zip(&wants)
            .zip(&was)
            .all(|((now, want), was)| now.key == *want && (now.tempo, now.meter, now.swung) == (was.tempo, was.meter, was.swung))
        && had.iter().zip(&have).all(|(a, b)| same(a, b, false));
    if right {
        Ok(made)
    } else {
        Err(cannot(first, "the key can't be changed there and back again"))
    }
}

/// The key asked for: from which, and what it's called.
pub(crate) struct AskedKey {
    from: Key,
    to: MusicalNote,
}

impl AskedKey {
    /// What a tonic on `semitone` is called beside it, when it has two names
    /// as good (`F#` and `Gb`, `D#m` and `Ebm`).
    fn name(&self, semitone: u8, is_minor: bool) -> Option<MusicalNote> {
        if semitone == self.to.semitone && is_minor == minor(&self.from) {
            return Some(self.to.clone());
        }
        let both = semitone == if is_minor { 3 } else { 6 };
        let flat = flat(&Key::new(self.to.clone(), self.from.mode));
        both.then(|| MusicalNote::from_semitone(semitone, !flat))
    }
}

/// From one key to the one `by` semitones away.
#[derive(Clone)]
pub(crate) struct Move {
    by: i8,
    pub(crate) from: Key,
    to: Key,
}

impl Move {
    fn new(from: Key, by: i8, spelled: Option<&AskedKey>) -> Move {
        let to = up(from.root.semitone, by);
        let names = if minor(&from) { MINORS } else { MAJORS };
        let name = spelled
            .and_then(|spelled| spelled.name(to, minor(&from)))
            .unwrap_or_else(|| note(names[usize::from(to)]));
        let to = Key::new(name, from.mode);
        Move { by, from, to }
    }

    /// `written` moved, by letter as the key moves (the third of a chord
    /// stays its third), never a double accidental nor a white key by
    /// another name.
    fn note(&self, written: &MusicalNote) -> MusicalNote {
        let pitch = up(written.semitone, self.by);
        by_letter(written.letter(), self.from.root.letter(), self.to.root.letter(), pitch).unwrap_or_else(|| self.in_key(pitch))
    }

    /// A chord's root moved: as [`Move::note`], but the flat third, sixth
    /// and seventh of a major key are written flat (`Bb` in D, not `A#`).
    fn root(&self, written: &MusicalNote, diminished: bool) -> MusicalNote {
        let moved = self.note(written);
        let degree = (moved.semitone + 12 - self.to.root.semitone) % 12;
        let borrowed = !minor(&self.to) && matches!(degree, 3 | 8 | 10);
        if borrowed && !diminished && moved.accidental == Some(Accidental::Sharp) {
            MusicalNote::from_semitone(moved.semitone, false)
        } else {
            moved
        }
    }

    fn in_key(&self, pitch: u8) -> MusicalNote {
        MusicalNote::from_semitone(pitch, !flat(&self.to))
    }
}

/// The note `pitch` on the letter as far from `letter` as `to` is from
/// `from`, when that is a plain name for it.
fn by_letter(letter: char, from: char, to: char, pitch: u8) -> Option<MusicalNote> {
    let index = MusicalNote::letter_index;
    let letter = MusicalNote::letter_from_index((index(letter) + 7 + index(to) - index(from)) % 7);
    let natural = MusicalNote::from_letter_and_accidental(letter, None).semitone;
    let accidental = match (pitch + 12 - natural) % 12 {
        0 => None,
        1 if !matches!(letter, 'E' | 'B') => Some(Accidental::Sharp),
        11 if !matches!(letter, 'C' | 'F') => Some(Accidental::Flat),
        _ => return None,
    };
    Some(MusicalNote::from_letter_and_accidental(letter, accidental))
}

fn up(semitone: u8, by: i8) -> u8 {
    (i16::from(semitone) + i16::from(by)).rem_euclid(12) as u8
}

fn note(name: &str) -> MusicalNote {
    MusicalNote::from_string(name).expect("a note's name")
}

fn minor(key: &Key) -> bool {
    key.mode == ScaleMode::aeolian()
}

/// Whether `key` is written with flats.
fn flat(key: &Key) -> bool {
    key_token(&key.short_name()).starts_with('b')
}

/// Every key written in a text, where, and the one before the first.
pub(crate) struct Keys {
    opening: Move,
    written: BTreeMap<usize, (usize, Move)>,
}

impl Keys {
    pub(crate) fn of(text: &str, chart: &Chart, by: i8, spelled: Option<&AskedKey>) -> Keys {
        let mut written = BTreeMap::new();
        for (at, line) in music_lines(text) {
            for (from, to) in music_words(line) {
                let word = &line[from..to];
                if is_key_token(word)
                    && let Ok(key) = Key::parse(word)
                {
                    written.insert(at + from, (at + to, Move::new(key, by, spelled)));
                }
            }
        }
        // A chart that names no key is spelled as if its first chord were it.
        let first = || {
            let chord = chart
                .sections
                .iter()
                .flat_map(|s| s.measures())
                .flat_map(|m| &m.chords)
                .find_map(|c| Some((c.root.resolved_note()?.clone(), &c.parsed)));
            chord.map(|(root, chord)| {
                if chord.quality == ChordQuality::Minor {
                    Key::minor(root)
                } else {
                    Key::major(root)
                }
            })
        };
        let opening = chart.initial_key.clone().or_else(first).unwrap_or_else(|| Key::major(note("C")));
        Keys {
            opening: Move::new(opening, by, spelled),
            written,
        }
    }

    pub(crate) fn at(&self, at: usize) -> Move {
        self.written
            .range(..at)
            .next_back()
            .map_or(&self.opening, |(_, (_, key))| key)
            .clone()
    }

    /// Whether the chart's opening key is written: one it doesn't name is
    /// the parser's own C, which nothing moves.
    pub(crate) fn opens(&self, text: &str, chart: &Chart) -> bool {
        let headers = headers(text, chart);
        let first = headers.iter().next().copied().unwrap_or(text.len());
        self.written.keys().any(|at| *at < first)
    }

    fn edits(&self) -> Vec<((usize, usize), String)> {
        self.written
            .iter()
            .map(|(from, (to, key))| ((*from, *to), key_token(&key.to.short_name())))
            .collect()
    }
}

/// The text's lines that hold music (not a comment, words, a cue), with
/// where each starts. A comment at a line's end is left off.
fn music_lines(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let (_, mut at, end) = blocks(text).into_iter().find(|(name, ..)| name == "keyflow").unwrap_or_default();
    text[at..end].split_inclusive('\n').filter_map(move |line| {
        let from = at;
        at += line.len();
        // `<< C ; m{ … } >>` sets its layers apart with the same sign.
        let line = crate::bars::remark_start(line).map_or(line, |at| &line[..at]);
        let bare = line.trim_start();
        (!bare.is_empty() && !bare.starts_with('@')).then_some((from, line))
    })
}

/// The parts of a document (`--- chordpro ---`), by name in small letters
/// with where each one's own text starts and ends. A chart alone is one.
pub(crate) fn blocks(text: &str) -> Vec<(String, usize, usize)> {
    let mut out = vec![("keyflow".to_owned(), 0, text.len())];
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let name = line
            .trim()
            .strip_prefix("---")
            .and_then(|rest| rest.strip_suffix("---"))
            .map(str::trim)
            .filter(|name| !name.is_empty());
        if let Some(name) = name {
            let last = out.last_mut().expect("the first");
            last.2 = at;
            out.push((name.to_lowercase(), at + line.len(), text.len()));
        }
        at += line.len();
    }
    if out.len() > 1 {
        // The parser reads each trimmed, and one with nothing in it not at all.
        for (_, from, to) in &mut out {
            *from += text[*from..*to].len() - text[*from..*to].trim_start().len();
        }
        out.retain(|(_, from, to)| from < to);
    }
    out
}

/// The chords over words: `[lyrics] {Gm}Slow down`, and a ChordPro
/// block's `[G]Worthy` and `{key: G}`.
pub(crate) fn lyric_chords(text: &str, is: impl Fn(&str) -> bool) -> Result<Vec<(usize, usize)>, ChartRefusal> {
    let mut out = Vec::new();
    let mut between = |at: usize, line: &str, open: char, close: char| {
        let mut from = 0;
        while let Some(a) = line[from..].find(open).map(|a| from + a + 1) {
            let b = line[a..].find(close).map_or(line.len(), |b| a + b);
            let inside = &line[a..b];
            if let Some(key) = inside.strip_prefix("key:") {
                let a = b - key.trim_start().len();
                out.push((at + a, at + b));
            } else if is(inside) {
                out.push((at + a, at + b));
            }
            from = b;
        }
    };
    for (at, line) in music_lines(text).filter(|(_, line)| line.trim_start().starts_with("[lyrics]")) {
        between(at, line, '{', '}');
    }
    for (name, from, to) in blocks(text) {
        match name.as_str() {
            "keyflow" => {}
            "chordpro" => {
                let mut at = from;
                for line in text[from..to].split_inclusive('\n') {
                    between(at, line, '[', ']');
                    between(at, line, '{', '}');
                    at += line.len();
                }
            }
            "lyrics" => {}
            other => {
                return Err(ChartRefusal::CannotEdit {
                    bar: 1,
                    why: format!("its `{other}` part can't be transposed yet"),
                });
            }
        }
    }
    Ok(out)
}

/// The words of a line, as byte ranges.
fn words(line: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut from = None;
    for (at, c) in line.char_indices().chain([(line.len(), ' ')]) {
        match (c.is_whitespace(), from) {
            (false, None) => from = Some(at),
            (true, Some(start)) => {
                out.push((start, at));
                from = None;
            }
            _ => {}
        }
    }
    out
}

/// Every chord written, as byte ranges: the words that read as one on the
/// lines of the sections' bars, of `\progression G B C` and of `C = Cmaj7`.
pub(crate) fn chords(text: &str, chart: &Chart, is: impl Fn(&str) -> bool) -> Vec<(usize, usize)> {
    let headers = headers(text, chart);
    let bars = headers.iter().next().copied().unwrap_or(text.len());
    let mut out = Vec::new();
    for (at, line) in music_lines(text) {
        // A break, a barline or an ending (`[1] G`) in front of a bar is not
        // a line of its own.
        let ending = |word: &str| matches!(crate::marks::read_prefix(word), Some(chart::BarMark::Ending { .. }));
        let mut music = line.trim_start();
        while let Some(word) = music
            .split_whitespace()
            .next()
            .filter(|word| parse_break(word).is_some() || parse_barline(word).is_some() || ending(word))
        {
            music = music[word.len()..].trim_start();
        }
        let bare = music.to_ascii_lowercase();
        let all_chords = || words(line).iter().all(|&(a, b)| &line[a..b] == "=" || chart::is_chord(&line[a..b]));
        let loose = bare.starts_with("\\progression ") || (bare.contains(" = ") && all_chords());
        let words_only = ["dyn ", "dynamic ", "hairpin ", "\\", "[", "count "]
            .iter()
            .any(|start| bare.starts_with(start))
            || chord_chart::chart::Pace::of_line(&bare).is_some();
        // `Intro: | G C |`: the bars are after the name.
        let from = if headers.contains(&at) {
            line.find(": ").unwrap_or(line.len())
        } else {
            0
        };
        if loose || (at >= bars && !words_only) {
            let found = music_words(line).into_iter().filter(|&(a, b)| a >= from && is(&line[a..b]));
            out.extend(found.map(|(a, b)| (at + a, at + b)));
        }
    }
    out
}

/// Where the chart's own text starts, which the parser's places count from.
fn keyflow_from(text: &str) -> usize {
    blocks(text)
        .into_iter()
        .find(|(name, ..)| name == "keyflow")
        .map_or(0, |(_, from, _)| from)
}

/// Where each section's header line starts.
pub(crate) fn headers(text: &str, chart: &Chart) -> BTreeSet<usize> {
    let offset = keyflow_from(text);
    let line = |at: usize| text.get(..at + offset).map(|before| before.rfind('\n').map_or(0, |n| n + 1));
    chart
        .sections
        .iter()
        .filter(|section| !section.implicit)
        .filter_map(|section| line(section.source_span.as_ref()?.start))
        .collect()
}

/// Whether a word is a chord a letter names (its root or its bass).
pub(crate) fn is_chord(word: &str) -> bool {
    let from = root_at(word);
    letter_at(word, from).is_some_and(|(to, _)| !word[to..].starts_with(|c: char| c.is_ascii_uppercase() && c != 'M'))
        || (chart::is_chord(&word[from..]) && word[from..].contains('/'))
}

/// Whether all of `word` is a chord's symbol: `[Chorus]` and `[Bridge]`
/// in ChordPro are names.
pub(crate) fn plain_chord(word: &str) -> bool {
    let Some((to, _)) = letter_at(word, 0) else { return false };
    let quality = word[to..].split('/').next().unwrap_or_default().to_ascii_lowercase();
    let left = ["maj", "min", "dim", "aug", "sus", "add", "alt", "omit", "no", "m"]
        .iter()
        .fold(quality, |left, part| left.replace(part, ""));
    chart::is_chord(word) && !left.contains(|c: char| c.is_ascii_alphabetic() && c != 'b')
}

/// The words of a line outside its quotes and its melodies.
fn music_words(line: &str) -> Vec<(usize, usize)> {
    let mut masked: Vec<u8> = line.as_bytes().to_vec();
    let mut close = None;
    let mut before = None;
    for byte in &mut masked {
        let now = *byte;
        // A quote inside a cue (`\"`) doesn't end it.
        if before.replace(now) == Some(b'\\') && now == b'"' {
            *byte = b' ';
            continue;
        }
        match (close, now) {
            (None, b'"') => close = Some(b'"'),
            (None, b'{') => close = Some(b'}'),
            (Some(end), now) if now == end => {
                close = None;
                *byte = b' ';
            }
            _ => {}
        }
        if close.is_some() {
            *byte = b' ';
        }
    }
    // Only whole characters inside a mask were blanked, byte for byte.
    std::str::from_utf8(&masked).map(words).unwrap_or_default()
}

/// The new names in one chord's token: its root and its bass, each only
/// when a letter names it.
fn chord_edits(token: &str, key: &Move) -> Vec<((usize, usize), String)> {
    let mut out = Vec::new();
    let from = root_at(token);
    let root = letter_at(token, from);
    if let Some((to, written)) = &root {
        let diminished = token[*to..].starts_with("dim") || token[*to..].starts_with('°') || token[*to..].starts_with('o');
        let name = cased(token, from, key.root(written, diminished));
        // `Ebb5` a semitone up is `E(b5)`: `Eb5` would be another chord.
        let altered = token[*to..].len()
            - token[*to..]
                .trim_start_matches(['b', '#'])
                .trim_start_matches(|c: char| c.is_ascii_digit())
                .len();
        if name.len() == 1 && token[*to..].starts_with(['b', '#']) {
            out.push(((from, to + altered), format!("{name}({})", &token[*to..to + altered])));
        } else {
            out.push(((from, *to), name));
        }
    }
    // The `/9` of a `C6/9` is no bass.
    let bass = token[from..]
        .match_indices('/')
        .find_map(|(at, _)| Some((from + at + 1, letter_at(token, from + at + 1)?)));
    if let Some((slash, (to, bass))) = bass {
        // Its letter as far from the root's as it was: `D/F#` is `Eb/G`.
        let moved = root
            .and_then(|(root_to, root)| {
                let new = letter_at(&out[0].1, 0)?.1;
                debug_assert!(root_to <= slash);
                by_letter(bass.letter(), root.letter(), new.letter(), up(bass.semitone, key.by))
            })
            .unwrap_or_else(|| key.note(&bass));
        out.push(((slash, to), cased(token, slash, moved)));
    }
    out
}

/// Where a chord token's root starts, after its accent, staccato, literal
/// and push marks (`>`, `.`, `!`, `''`, `'t`, `':5`).
pub(crate) fn root_at(token: &str) -> usize {
    let bytes = token.as_bytes();
    let mut at = 0;
    while bytes.get(at).is_some_and(|b| b">.!~".contains(b)) {
        at += 1;
    }
    let pushes = at;
    while bytes.get(at) == Some(&b'\'') {
        at += 1;
    }
    if at > pushes && bytes.get(at) == Some(&b't') {
        at += 1;
    } else if at > pushes && bytes.get(at) == Some(&b':') {
        at += 1;
        while bytes.get(at).is_some_and(u8::is_ascii_digit) {
            at += 1;
        }
    }
    at + usize::from(bytes.get(at) == Some(&b'>'))
}

/// The note a letter names at `at` of `token`, and where its name ends. A
/// `b` before a degree or a numeral is its flat, not the note.
pub(crate) fn letter_at(token: &str, at: usize) -> Option<(usize, MusicalNote)> {
    let bytes = token.as_bytes();
    let letter = *bytes.get(at)?;
    if !matches!(letter, b'A'..=b'G' | b'a'..=b'g') {
        return None;
    }
    let next = bytes.get(at + 1);
    if letter == b'b' && next.is_some_and(|b| b.is_ascii_digit() || b"IViv".contains(b)) {
        return None;
    }
    let to = at + 1 + usize::from(matches!(next, Some(b'#' | b'b')));
    let name = format!("{}{}", char::from(letter.to_ascii_uppercase()), &token[at + 1..to]);
    Some((to, MusicalNote::from_string(&name)?))
}

/// `note` as `token` writes its letter at `at`: capital or small, but B
/// always capital (a small one is a flat: `b7` a degree, `bbm` a key).
fn cased(token: &str, at: usize, note: MusicalNote) -> String {
    if token.as_bytes()[at].is_ascii_lowercase() && note.letter() != 'B' {
        note.name.to_lowercase()
    } else {
        note.name
    }
}

/// The notes inside each `m{ }`, as byte ranges: after its `cue`, which is
/// a word, not the note C.
fn melodies(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for (at, line) in music_lines(text) {
        let mut from = 0;
        while let Some(open) = line[from..].find("m{").map(|open| from + open + 2) {
            let close = line[open..].find('}').map_or(line.len(), |close| open + close);
            let content = &line[open..close];
            let word = content.len() - content.trim_start().len();
            let cue = content[word..]
                .strip_prefix("cue")
                .is_some_and(|rest| rest.starts_with(char::is_whitespace));
            out.push((at + open + if cue { word + 3 } else { 0 }, at + close));
            from = close;
        }
    }
    out
}

/// `text` with its notes by number written by letter, in the octave they
/// sound in; none when it has none, or can't be written so.
pub(crate) fn lettered(text: &str, chart: &Chart) -> Option<String> {
    let keys = Keys::of(text, chart, 0, None);
    let places: Vec<(usize, usize)> = melodies(text)
        .into_iter()
        .filter(|&(from, to)| {
            Melody::parse(&text[from..to]).is_ok_and(|melody| melody.notes.iter().any(|note| note.scale_degree.is_some()))
        })
        .collect();
    if places.is_empty() {
        return None;
    }
    let sounds = heard(chart);
    let same = |edits: &[((usize, usize), String)]| {
        let made = splice(text, edits.to_vec());
        read_document(&made).is_ok_and(|after| heard(&after) == sounds).then_some(made)
    };
    let of = |&(from, to): &(usize, usize), octave: u8| letters_of(&text[from..to], from, &keys.at(from).from, octave);
    // An octave said before a tune (`\octave 5`) is where it starts; without one it's 4.
    let octaves = [4, 5, 3, 6, 2];
    let alike = octaves.iter().find_map(|&octave| {
        let edits: Option<Vec<_>> = places.iter().map(|place| of(place, octave)).collect();
        same(&edits?.concat())
    });
    if alike.is_some() {
        return alike;
    }
    // Else each its own, from the last back: a tune may start where the one before ended.
    let mut edits = Vec::new();
    let mut made = None;
    let mut last = 4;
    for place in places.iter().rev() {
        let (octave, more, text) = std::iter::once(last).chain(octaves).find_map(|octave| {
            let more = [of(place, octave)?, edits.clone()].concat();
            same(&more).map(|made| (octave, more, made))
        })?;
        (last, edits, made) = (octave, more, Some(text));
    }
    made
}

/// The notes by number of the tune `content`, which is at `from`, by letter
/// in `key`, its first note nearest `octave`'s C.
fn letters_of(content: &str, from: usize, key: &Key, octave: u8) -> Option<Vec<((usize, usize), String)>> {
    let mut melody = Melody::parse(content).ok()?;
    melody.resolve_absolute_octaves_from(0, octave);
    let mut notes = melody.notes.iter().map(|note| note.sounded_in(key));
    // The notes of the stack being read that have no word yet.
    let mut left: Vec<(String, Option<u8>)> = Vec::new();
    let mut edits = Vec::new();
    for word in content.split_whitespace().filter(|word| *word != "|") {
        if left.is_empty() {
            let note = notes.next()?;
            left = std::iter::once((note.pitch, note.octave)).chain(note.extra_pitches).collect();
        }
        let (name, octave) = left.remove(0);
        let bare = word.trim_start_matches(['!', '~', '(', '[', '\'', ',', '<']);
        if bare.starts_with('.') {
            left.clear();
            continue;
        }
        if !bare.starts_with(|c| matches!(c, '1'..='7')) {
            continue;
        }
        let rest = bare[1..].trim_start_matches(['#', 'b', 'n', '\'', ',']);
        let rest = match rest.as_bytes() {
            [b':', digit, ..] if digit.is_ascii_digit() => &rest[2..],
            [digit, b'_', ..] if digit.is_ascii_digit() => &rest[1..],
            _ => rest,
        };
        let at = from + (bare.as_ptr() as usize - content.as_ptr() as usize);
        edits.push(((at, at + bare.len() - rest.len()), format!("{name}:{}", octave?)));
    }
    Some(edits)
}

/// Every melody note of a chart as it sounds, its numbers in their keys.
fn heard(chart: &Chart) -> Vec<Vec<i16>> {
    let mut out = Vec::new();
    for (at, section) in chart.sections.iter().enumerate() {
        for (bar, measure) in section.measures().iter().enumerate() {
            let per_quarter = f64::from(measure.time_signature.1.max(1)) / 4.0;
            // Melodies one after another in a bar are one voice that runs on.
            let mut reached: BTreeMap<u8, f64> = BTreeMap::new();
            for melody in &measure.melodies {
                let beat = reached.entry(melody.voice).or_default();
                for note in &melody.notes {
                    let key = chart.key_at(at, bar, *beat * per_quarter);
                    out.push(key.map_or_else(|| sounding(note), |key| sounding(&note.sounded_in(key))));
                    *beat += note.duration_beats();
                }
            }
        }
    }
    out
}

/// A melody's notes moved, each octave the one it sounds in: a note that
/// names none (`C'_8`, the nearest to the last) is given one only where
/// the nearest would no longer be the right one.
fn move_melody(content: &str, key: &Move) -> String {
    let mut pieces: Vec<(&str, Option<Named>)> = Vec::new();
    let mut from = 0;
    for (start, end, named) in notes(content) {
        pieces.push((&content[from..start], None));
        pieces.push((&content[start..end], Some(named)));
        from = end;
    }
    pieces.push((&content[from..], None));
    let written = |pieces: &[(&str, Option<Named>)], fixed: &BTreeMap<usize, u8>| -> String {
        pieces
            .iter()
            .enumerate()
            .map(|(n, (was, named))| {
                named
                    .as_ref()
                    .map_or_else(|| (*was).to_owned(), |named| named.moved(key, fixed.get(&n).copied()))
            })
            .collect()
    };
    let mut fixed = BTreeMap::new();
    let Some(before) = pitches(content) else {
        return written(&pieces, &fixed);
    };
    let of_note: Vec<usize> = pieces
        .iter()
        .enumerate()
        .filter(|(_, (_, named))| named.is_some())
        .map(|(n, _)| n)
        .collect();
    if of_note.len() != before.len() {
        return written(&pieces, &fixed);
    }
    loop {
        let made = written(&pieces, &fixed);
        let Some(after) = pitches(&made) else { return made };
        let wrong = before.iter().zip(&after).position(|(a, b)| a + i16::from(key.by) != *b);
        let Some(n) = wrong.filter(|n| !fixed.contains_key(&of_note[*n])) else {
            return made;
        };
        let to = pieces[of_note[n]].1.as_ref().map_or(0, |named| above_c(&key.note(&named.note)));
        let Ok(octave) = u8::try_from((before[n] + i16::from(key.by) - to).div_euclid(12)) else {
            return made;
        };
        fixed.insert(of_note[n], octave);
    }
}

/// How far a note is above the C its octave starts on: a `Cb` is a semitone
/// under it, a `B#` an octave over.
fn above_c(note: &MusicalNote) -> i16 {
    let natural = i16::from(MusicalNote::from_letter_and_accidental(note.letter(), None).semitone);
    let bent = i16::from(note.semitone) - natural;
    natural
        + if bent > 6 {
            bent - 12
        } else if bent < -6 {
            bent + 12
        } else {
            bent
        }
}

/// One note's name in a melody: its letter, and the octave written on it.
struct Named {
    note: MusicalNote,
    /// `:4` or `4` after the name, or the marks (`'`, `,`) that move it.
    octave: Option<(bool, u8)>,
    marks: String,
    small: bool,
}

impl Named {
    fn moved(&self, key: &Move, fixed: Option<u8>) -> String {
        let to = key.note(&self.note);
        let name = if self.small { to.name.to_lowercase() } else { to.name.clone() };
        let octave = match (self.octave, fixed) {
            (Some((colon, was)), _) => {
                let sounds = i16::from(was) * 12 + above_c(&self.note) + i16::from(key.by) - (above_c(&to) - i16::from(to.semitone));
                format!("{}{}", if colon { ":" } else { "" }, sounds.div_euclid(12))
            }
            (None, Some(octave)) => format!(":{octave}"),
            (None, None) => self.marks.clone(),
        };
        format!("{name}{octave}")
    }
}

/// Every letter-named note of a melody, with where its name and octave are.
fn notes(content: &str) -> Vec<(usize, usize, Named)> {
    let bytes = content.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    // Inside a `-grace:B3.C4`, whose octaves stand straight after the names.
    let mut grace = false;
    while at < bytes.len() {
        grace = bytes[..at].ends_with(b"-grace:") || (grace && !b"- \t".contains(&bytes[at - 1]));
        let begins = (grace && b":.".contains(&bytes[at - 1]))
            || at == 0
            || bytes[at - 1].is_ascii_whitespace()
            || b"<~',([!".contains(&bytes[at - 1]);
        let Some((mut to, note)) = letter_at(content, at).filter(|_| begins) else {
            at += 1;
            continue;
        };
        if bytes.get(to) == Some(&b'n') {
            to += 1;
        }
        let marks_from = to;
        while bytes.get(to).is_some_and(|b| b"',".contains(b)) {
            to += 1;
        }
        let marks = content[marks_from..to].to_owned();
        let digit = |at: usize| bytes.get(at).filter(|b| b.is_ascii_digit()).map(|b| b - b'0');
        let octave = if bytes.get(to) == Some(&b':') {
            digit(to + 1).map(|octave| (2, (true, octave)))
        } else {
            // `C5_4`: an octave only when a duration is set off after it.
            digit(to)
                .filter(|_| grace || bytes.get(to + 1) == Some(&b'_'))
                .map(|octave| (1, (false, octave)))
        };
        if let Some((len, _)) = octave {
            to += len;
        }
        out.push((
            at,
            to,
            Named {
                note,
                octave: octave.map(|(_, octave)| octave),
                marks,
                small: bytes[at].is_ascii_lowercase(),
            },
        ));
        at = to;
    }
    out
}

/// Every sounding note of a melody by letter, in order: its pitch.
fn pitches(content: &str) -> Option<Vec<i16>> {
    let mut melody = Melody::parse(content).ok()?;
    melody.resolve_absolute_octaves();
    Some(
        melody
            .notes
            .iter()
            .flat_map(|note| {
                let own = if note.scale_degree.is_none() { sounding(note) } else { Vec::new() };
                own.into_iter().chain(graces(note))
            })
            .collect(),
    )
}

/// A note's pitches: its own, then the rest of its chord's.
fn sounding(written: &MelodyNote) -> Vec<i16> {
    let own = written.pitch_class().map(|_| (written.pitch.as_str(), written.octave));
    let all = own
        .into_iter()
        .chain(written.extra_pitches.iter().map(|(name, octave)| (name.as_str(), *octave)));
    all.filter_map(|(name, octave)| height(name, octave?)).collect()
}

/// The pitches of the grace notes before it.
fn graces(written: &MelodyNote) -> Vec<i16> {
    let named = written.articulations.iter().filter_map(|mark| grace_pitches(mark)).flatten();
    named.filter_map(|(name, octave)| height(&name, octave)).collect()
}

fn height(name: &str, octave: u8) -> Option<i16> {
    Some(i16::from(octave) * 12 + above_c(&MusicalNote::from_string(name.trim_end_matches('n'))?))
}

// ---------------------------------------------------------------------------
// The check
// ---------------------------------------------------------------------------

/// That `after` is `before` with every pitch `by` semitones away and
/// nothing else changed (`opens`: its opening key is written, so moves).
pub(crate) fn moved(before: &Chart, after: &Chart, by: i8, opens: bool) -> Result<(), ChartRefusal> {
    let mut back = after.clone();
    let whole = |what: &str| ChartRefusal::CannotEdit {
        bar: 1,
        why: format!("{what} would change in another key"),
    };
    let key = |a: &mut Option<Key>, b: &Option<Key>, by: i8| {
        let named = |key: &Option<Key>| key.as_ref().map_or_else(|| "none".to_owned(), Key::short_name);
        let what = format!("the key {} would come out as {}: it", named(b), named(a));
        put_key_back(a, b, by).ok_or_else(|| whole(&what))
    };
    let opening = if opens { by } else { 0 };
    let later = if before.key_changes.is_empty() { opening } else { by };
    key(&mut back.initial_key, &before.initial_key, opening)?;
    key(&mut back.current_key, &before.current_key, later)?;
    key(&mut back.ending_key, &before.ending_key, later)?;
    if back.key_changes.len() != before.key_changes.len() || back.sections.len() != before.sections.len() {
        return Err(whole("its sections"));
    }
    for (n, (a, b)) in back.key_changes.iter_mut().zip(&before.key_changes).enumerate() {
        key(&mut a.from_key, &b.from_key, if n == 0 { opening } else { by })?;
        let mut to = Some(a.to_key.clone());
        key(&mut to, &Some(b.to_key.clone()), by)?;
        a.to_key = b.to_key.clone();
        a.position = b.position.clone();
    }
    let mut bar = 0;
    for (a, b) in back.sections.iter_mut().zip(&before.sections) {
        a.source_span.clone_from(&b.source_span);
        a.template_span.clone_from(&b.template_span);
        // Which syllable each chord is over, by the chord's name.
        a.alignment.clone_from(&b.alignment);
        if a.tracks.len() != b.tracks.len() {
            return Err(whole("a section"));
        }
        for (n, (a, b)) in a.tracks.iter_mut().zip(&b.tracks).enumerate() {
            put_words_back(a, b, by).map_err(|why| ChartRefusal::CannotEdit { bar: bar + 1, why })?;
            if a.measures.len() != b.measures.len() {
                return Err(whole("a section's bars"));
            }
            for (i, (a, b)) in a.measures.iter_mut().zip(&b.measures).enumerate() {
                let number = bar + i as u32 + 1;
                put_measure_back(a, b, by)
                    .and_then(|()| {
                        if a == b {
                            Ok(())
                        } else {
                            Err("its rhythm or marks would change in another key".to_owned())
                        }
                    })
                    .map_err(|why| ChartRefusal::CannotEdit { bar: number, why })?;
            }
            if n == 0 {
                bar += b.measures.len() as u32;
            }
        }
    }
    // What the parser remembers while it reads: not the chart.
    back.chord_memory.clone_from(&before.chord_memory);
    back.templates.clone_from(&before.templates);
    back.melody_variables.clone_from(&before.melody_variables);
    if back.metadata != before.metadata {
        return Err(whole("its title"));
    }
    if back.sections != before.sections {
        return Err(whole("a section's name"));
    }
    if back == *before { Ok(()) } else { Err(whole("a setting")) }
}

/// That bars `moving` of `after` (drawn, from 0) are `before`'s `by`
/// semitones away, and nothing else is different.
fn moved_part(before: &Chart, after: &Chart, moving: &std::ops::Range<usize>, by: i8) -> Result<(), ChartRefusal> {
    let mut back = after.clone();
    let mut bar = 0;
    if back.sections.len() != before.sections.len() {
        return Err(cannot(number(moving.start), "its sections would change in another key"));
    }
    for (a, b) in back.sections.iter_mut().zip(&before.sections) {
        let own = if drawn(b) { bar..bar + b.measures().len() } else { 0..0 };
        bar = bar.max(own.end);
        let all = !own.is_empty() && moving.start <= own.start && own.end <= moving.end;
        a.source_span.clone_from(&b.source_span);
        a.template_span.clone_from(&b.template_span);
        a.alignment.clone_from(&b.alignment);
        for (a, b) in a.tracks.iter_mut().zip(&b.tracks) {
            put_words_back(a, b, if all { by } else { 0 }).map_err(|why| cannot(number(moving.start), why))?;
            for (i, (a, b)) in a.measures.iter_mut().zip(&b.measures).enumerate() {
                let at = own.start + i;
                let by = if own.contains(&at) && moving.contains(&at) { by } else { 0 };
                put_measure_back(a, b, by)
                    .and_then(|()| {
                        if a == b {
                            Ok(())
                        } else {
                            Err("its rhythm or marks would change in another key".to_owned())
                        }
                    })
                    .map_err(|why| cannot(number(at), why))?;
            }
        }
    }
    back.chord_memory.clone_from(&before.chord_memory);
    back.templates.clone_from(&before.templates);
    back.melody_variables.clone_from(&before.melody_variables);
    if back == *before {
        Ok(())
    } else {
        Err(cannot(number(moving.start), "something beside them would change in another key"))
    }
}

/// `after`'s pitches put back to `before`'s, each checked to be `by` away.
fn put_measure_back(after: &mut Measure, before: &Measure, by: i8) -> Result<(), String> {
    after.source_span.clone_from(&before.source_span);
    after.own_part.clone_from(&before.own_part);
    if after.chords.len() != before.chords.len()
        || after.rhythm_elements.len() != before.rhythm_elements.len()
        || after.melodies.len() != before.melodies.len()
    {
        return Err("its chords would be counted differently in another key".to_owned());
    }
    for (a, b) in after.chords.iter_mut().zip(&before.chords) {
        put_chord_back(a, b, by)?;
    }
    for (a, b) in after.rhythm_elements.iter_mut().zip(&before.rhythm_elements) {
        if let (RhythmElement::Chord(a), RhythmElement::Chord(b)) = (a, b) {
            put_chord_back(a, b, by)?;
        }
    }
    for (a, b) in after.melodies.iter_mut().zip(&before.melodies) {
        put_melody_back(a, b, by)?;
    }
    Ok(())
}

/// A track's own melody, and the chord each of its syllables is under.
fn put_words_back(after: &mut Track, before: &Track, by: i8) -> Result<(), String> {
    if let (Some(a), Some(b)) = (&mut after.melody, &before.melody) {
        put_melody_back(a, b, by)?;
    }
    let (Some(a), Some(b)) = (&mut after.lyrics, &before.lyrics) else {
        return Ok(());
    };
    for (a, b) in a.syllables.iter_mut().zip(&b.syllables) {
        if let (Some(now), Some(was)) = (&a.chord, &b.chord) {
            let pitch = |chord: &str| letter_at(chord, 0).map(|(_, note)| note.semitone);
            if pitch(now) != pitch(was).map(|pitch| up(pitch, by)) {
                return Err(format!("the chord {was} over \u{201c}{}\u{201d} would come out as {now}", b.text));
            }
        }
        a.chord.clone_from(&b.chord);
    }
    Ok(())
}

fn put_melody_back(a: &mut Melody, b: &Melody, by: i8) -> Result<(), String> {
    if a.notes.len() != b.notes.len() {
        return Err("its notes would be counted differently in another key".to_owned());
    }
    for (a, b) in a.notes.iter_mut().zip(&b.notes) {
        let own = if b.scale_degree.is_some() { 0 } else { i16::from(by) };
        let went = |now: &[i16], was: &[i16], by: i16| now.len() == was.len() && now.iter().zip(was).all(|(now, was)| *now == was + by);
        if !went(&sounding(a), &sounding(b), own) || !went(&graces(a), &graces(b), i16::from(by)) {
            return Err(format!("the note {b} would come out as {a}"));
        }
        if b.scale_degree.is_some() && !graces(b).is_empty() {
            return Err(format!(
                "the note {b} is by its number and its grace notes by letter: write them one way"
            ));
        }
        for (now, was) in a.articulations.iter_mut().zip(&b.articulations) {
            if grace_pitches(now).is_some() && grace_pitches(was).is_some() {
                now.clone_from(was);
            }
        }
        a.pitch.clone_from(&b.pitch);
        a.octave = b.octave;
        a.octave_modifier = b.octave_modifier;
        a.extra_pitches.clone_from(&b.extra_pitches);
        a.extra_pitch_modifiers.clone_from(&b.extra_pitch_modifiers);
    }
    Ok(())
}

fn put_chord_back(after: &mut ChordInstance, before: &ChordInstance, by: i8) -> Result<(), String> {
    // A space is written `s` and holds a chord nobody hears; a degree's
    // own root is the parsed one's.
    let by = if matches!(before.full_symbol.as_str(), "s" | "r") { 0 } else { by };
    let kept = (before.parsed.root.is_key_relative() || root_moved(&after.root, &before.root, by))
        && root_moved(&after.parsed.root, &before.parsed.root, by)
        && match (&after.parsed.bass, &before.parsed.bass) {
            (Some(a), Some(b)) => root_moved(a, b, by),
            (None, None) => true,
            _ => false,
        }
        && same_quality(&after.parsed, &before.parsed)
        && tail(after) == tail(before);
    if !kept {
        return Err(format!("the chord {} would come out as {}", before.full_symbol, after.full_symbol));
    }
    after.root.clone_from(&before.root);
    after.parsed.clone_from(&before.parsed);
    after.full_symbol.clone_from(&before.full_symbol);
    after.original_token.clone_from(&before.original_token);
    after.source_span.clone_from(&before.source_span);
    Ok(())
}

/// The same chord on another root.
pub(crate) fn same_quality(a: &Chord, b: &Chord) -> bool {
    (
        a.quality,
        &a.family,
        &a.extensions,
        &a.alterations,
        &a.additions,
        &a.omissions,
        a.bass_vertical,
        &a.duration,
    ) == (
        b.quality,
        &b.family,
        &b.extensions,
        &b.alterations,
        &b.additions,
        &b.omissions,
        b.bass_vertical,
        &b.duration,
    )
}

/// A chord's symbol without its root and its bass.
fn tail(chord: &ChordInstance) -> String {
    let symbol = chord.full_symbol.as_str();
    let symbol = if chord.parsed.root.is_key_relative() {
        symbol
    } else {
        symbol.strip_prefix(&chord.root.to_string()).unwrap_or(symbol)
    };
    let tail = match &chord.parsed.bass {
        Some(bass) if !bass.is_key_relative() => symbol.rsplit_once('/').map_or(symbol, |(symbol, _)| symbol),
        _ => symbol,
    };
    tail.replace(['(', ')'], "")
}

/// A letter `by` away; a number, a numeral or nothing as it was.
fn root_moved(after: &RootNotation, before: &RootNotation, by: i8) -> bool {
    let relative = before.is_key_relative();
    match (before.resolved_note(), after.resolved_note()) {
        (Some(b), Some(a)) if !relative => !after.is_key_relative() && a.semitone % 12 == up(b.semitone, by),
        _ => relative == after.is_key_relative() && after.to_string() == before.to_string(),
    }
}

fn put_key_back(after: &mut Option<Key>, before: &Option<Key>, by: i8) -> Option<()> {
    let kept = match (&*after, before) {
        (Some(a), Some(b)) => a.mode == b.mode && a.root.semitone == up(b.root.semitone, by),
        (None, None) => true,
        _ => false,
    };
    after.clone_from(before);
    kept.then_some(())
}
