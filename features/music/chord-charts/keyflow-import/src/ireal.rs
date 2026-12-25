//! An iReal Pro song: an `irealb://` or `irealbook://` link, alone or in the web
//! page iReal Pro exports.
//!
//! Written from iReal Pro's published description of its links ("Custom Chord Chart
//! Protocol", irealpro.com) and what is publicly documented of the scrambled
//! `irealb://` form.
//!
//! A song is fields joined by `=`; its music is a run of cells. A chord, a space, a
//! slash (`p`) and N.C. (`n`) are a cell each, and a bar of four cells in 4/4 has a
//! cell a beat. Bar lines, `T34`, `*A`, `N1` and `<words>` stand between them.
//!
//! | iReal Pro | Chart |
//! |---|---|
//! | `*A` `*i` `*V` | `[A]`, `IN`, `VS` |
//! | `{ }`, `N1` `N2`, `<3x>` | `|: :|`, `[1]` `[2]`, `:|x3`; written out when it runs over more than one section |
//! | `S`, `Q`, `<D.C. al Fine>` | the road signs (of two `Q`s the last is the coda, the others the way to it) |
//! | `x`, `r` | `%`, the two bars before again |
//! | `<words>`, the style | text cues |
//! | `(C7)` over a chord, backing style, transposition | said in the losses |

use crate::bars::{Bar, Song, Sound, Struck, placed};
use crate::chordpro::{Head, key_syntax, plural};
use crate::keyflow::MOST_BARS;
use crate::symbols::Symbols;
use crate::{Format, Imported, Refused};

/// What a scrambled song's music starts with.
const SCRAMBLED: &str = "1r34LbKcu7";

/// The most times a repeat is taken.
const MOST_PASSES: u32 = 16;

/// Whether `text` has an iReal Pro link in it.
pub(crate) fn is_link(text: &str) -> bool {
    link(text).is_some()
}

pub(crate) fn import(stem: &str, text: &str) -> Result<Imported, Refused> {
    let unreadable = |why: &str| Refused::DoesNotRead {
        format: Format::IReal,
        why: why.to_owned(),
    };
    let (scrambled, address) = link(text).ok_or_else(|| unreadable("it has no iReal Pro song in it (an irealb:// link)"))?;
    let (songs, playlist) = if scrambled { exported(&address) } else { typed(&address) };
    let mut songs = songs.into_iter();
    let record = songs
        .next()
        .ok_or_else(|| unreadable("its link is cut short: the song's chords aren't there"))?;
    let others: Vec<String> = songs.map(|song| song.title).collect();

    let mut reader = Reader::default();
    reader.read(&record.music);
    let mut losses = Vec::new();
    if !others.is_empty() {
        losses.push(others_said(&others, playlist.as_deref()));
    }
    let mut bars = reader.bars(&mut losses);
    if !bars.iter().any(|bar| bar.struck.iter().any(|struck| struck.sound != Sound::Silent)) {
        return Err(unreadable("it has no chords to bring over"));
    }
    if let Some(style) = &record.style
        && let Some(first) = bars.first_mut()
    {
        first.cues.insert(0, style.clone());
    }
    let key = record.key.as_deref().and_then(|key| key_syntax(&key.replacen('-', "m", 1)));
    if let (None, Some(key)) = (&key, &record.key) {
        losses.push(format!("The key “{key}” isn't one Keyflow reads"));
    }
    losses.extend(record.losses);
    Song {
        title: Some(record.title),
        artist: record.composer,
        key,
        tempo: record.tempo.map(f64::from),
        bars,
    }
    .finish(Format::IReal, stem, losses, Vec::new())
}

fn others_said(others: &[String], playlist: Option<&str>) -> String {
    const NAMED: usize = 5;
    let mut names = others
        .iter()
        .take(NAMED)
        .map(|name| format!("“{name}”"))
        .collect::<Vec<_>>()
        .join(", ");
    if others.len() > NAMED {
        names.push_str(&format!(" and {} more", others.len() - NAMED));
    }
    let of = playlist.map(|name| format!(" of the playlist “{name}”")).unwrap_or_default();
    format!(
        "Only the first song{of} is brought over: {} not ({names}); export each from iReal Pro by itself",
        plural(others.len(), "other song")
    )
}

// ---- the link ----

/// The first link in `text`, decoded, and whether its music is scrambled.
fn link(text: &str) -> Option<(bool, String)> {
    let at = find(text, "irealb")?;
    let (scrambled, start) = [(true, "irealb://"), (false, "irealbook://")]
        .into_iter()
        .find(|(_, scheme)| {
            text[at..]
                .get(..scheme.len())
                .is_some_and(|found| found.eq_ignore_ascii_case(scheme))
        })
        .map(|(scrambled, scheme)| (scrambled, at + scheme.len()))?;
    let rest = &text[start..];
    // In a page the link ends with its quote; by itself, with its line.
    let end = match text[..at].chars().next_back() {
        Some(quote @ ('"' | '\'')) => rest.find(quote),
        _ => rest.find(['\n', '\r', '"']),
    };
    let link = rest[..end.unwrap_or(rest.len())].trim();
    Some((scrambled, decoded(&unescaped(link))))
}

/// Where `scheme` followed by `://` or `ook://` is first, capitals or not.
fn find(text: &str, scheme: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    (0..bytes.len().saturating_sub(scheme.len())).find(|at| {
        bytes[*at..*at + scheme.len()].eq_ignore_ascii_case(scheme.as_bytes()) && {
            let rest = &bytes[at + scheme.len()..];
            rest.starts_with(b"://") || (rest.len() >= 6 && rest[..6].eq_ignore_ascii_case(b"ook://"))
        }
    })
}

/// A page's own escapes undone.
fn unescaped(text: &str) -> String {
    [
        ("&quot;", "\""),
        ("&#34;", "\""),
        ("&#39;", "'"),
        ("&apos;", "'"),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&amp;", "&"),
    ]
    .into_iter()
    .fold(text.to_owned(), |text, (escape, plain)| text.replace(escape, plain))
}

/// `%20` and its like undone; what isn't one stays.
fn decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = |at: usize| bytes.get(at).and_then(|b| char::from(*b).to_digit(16));
        match (bytes[at], hex(at + 1), hex(at + 2)) {
            (b'%', Some(high), Some(low)) => {
                out.push((high * 16 + low) as u8);
                at += 3;
            }
            (byte, ..) => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A song's fields.
#[derive(Debug, Default)]
struct Record {
    title: String,
    composer: Option<String>,
    style: Option<String>,
    key: Option<String>,
    music: String,
    tempo: Option<u32>,
    losses: Vec<String>,
}

fn said(field: &str) -> Option<String> {
    let field = field.split_whitespace().collect::<Vec<_>>().join(" ");
    (!field.is_empty()).then_some(field)
}

/// `Kite, The` is filed under K: `The Kite`.
fn title(field: &str) -> String {
    let field = said(field).unwrap_or_default();
    match field.rsplit_once(", ") {
        Some((name, article @ ("The" | "A" | "An"))) => format!("{article} {name}"),
        _ => field,
    }
}

/// The songs of an `irealb://` link, and its playlist's name: `===` between songs,
/// the playlist last.
fn exported(address: &str) -> (Vec<Record>, Option<String>) {
    let mut songs = Vec::new();
    let mut held = String::new();
    for piece in address.split("===") {
        if !held.is_empty() {
            held.push_str("===");
        }
        held.push_str(piece);
        // Empty fields side by side aren't the end of a song: that has its music.
        if held.contains(SCRAMBLED) {
            songs.extend(record(&held));
            held.clear();
        }
    }
    let playlist = if songs.is_empty() { None } else { said(&held) };
    (songs, playlist)
}

/// Title, composer, a second composer, style, key, transposition, music, backing
/// style, tempo, times round.
fn record(song: &str) -> Option<Record> {
    let fields: Vec<&str> = song.split('=').collect();
    let at = fields.iter().position(|field| field.contains(SCRAMBLED))?;
    let (_, music) = fields[at].split_once(SCRAMBLED)?;
    let before = &fields[..at];
    let mut losses = Vec::new();
    // Older exports leave the empty fields out.
    let between: Vec<&str> = if let [_, _, second, rest @ ..] = before
        && rest.len() == 3
    {
        losses.extend(said(second).map(|name| format!("The second composer, “{name}”")));
        rest.to_vec()
    } else {
        before.iter().skip(2).copied().filter(|field| !field.trim().is_empty()).collect()
    };
    if let Some(steps) = between
        .get(2)
        .and_then(|steps| steps.trim().parse::<i32>().ok())
        .filter(|steps| *steps != 0)
    {
        losses.push(format!("Its transposition by {steps} semitones: the chords are as written"));
    }
    if let Some(backing) = fields.get(at + 1).and_then(|field| said(field)) {
        losses.push(format!("The backing style, “{backing}”"));
    }
    if let Some(times) = fields
        .get(at + 3)
        .and_then(|times| times.trim().parse::<u32>().ok())
        .filter(|times| *times > 1)
    {
        losses.push(format!("How many times the player goes round it ({times})"));
    }
    Some(Record {
        title: before.first().map(|field| title(field)).unwrap_or_default(),
        composer: before.get(1).and_then(|field| said(field)),
        style: between.first().and_then(|field| said(field)),
        key: between.get(1).and_then(|field| said(field)),
        music: unscrambled(music),
        tempo: fields
            .get(at + 2)
            .and_then(|tempo| tempo.trim().parse::<u32>().ok())
            .filter(|tempo| (20..=400).contains(tempo)),
        losses,
    })
}

/// The songs of an `irealbook://` link: title, composer, style, key, `n`, music, in
/// the clear, one song after another.
fn typed(address: &str) -> (Vec<Record>, Option<String>) {
    let split: Vec<&str> = address.split('=').collect();
    // Some programs put `===` between songs here too.
    let fields: Vec<&str> = if address.contains("===") {
        address
            .split("===")
            .flat_map(|song| {
                let fields: Vec<&str> = song.split('=').collect();
                if fields.len() >= 6 { fields[..6].to_vec() } else { fields }
            })
            .collect()
    } else {
        split
    };
    let mut songs = Vec::new();
    let mut playlist = None;
    for song in fields.chunks(6) {
        match song {
            [name, composer, style, key, _, music] if !music.trim().is_empty() => songs.push(Record {
                title: title(name),
                composer: said(composer),
                style: said(style),
                key: said(key),
                music: (*music).to_owned(),
                ..Record::default()
            }),
            [name] if !songs.is_empty() => playlist = said(name),
            _ => {}
        }
    }
    (songs, playlist)
}

/// Music as `irealb://` has it, put back in order: in every fifty characters some
/// change places with the ones as far from the end, and three runs have short names.
fn unscrambled(music: &str) -> String {
    let mut music: Vec<char> = music.chars().collect();
    let mut at = 0;
    while music.len() - at > 51 {
        for from in (0..5).chain(10..24) {
            music.swap(at + from, at + 49 - from);
        }
        at += 50;
    }
    let music: String = music.into_iter().collect();
    music.replace("Kcl", "| x").replace("LZ", " |").replace("XyQ", "   ")
}

// ---- the music ----

/// One cell of a bar.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Cell {
    Space,
    /// `p`: the chord before again.
    Slash,
    NoChord,
    Chord {
        name: String,
        fermata: bool,
    },
    /// The bar before again; the two before.
    Again,
    AgainTwo,
}

/// A bar as it's read.
#[derive(Debug, Clone, Default)]
struct Read {
    cells: Vec<Cell>,
    meter: (u8, u8),
    opens: Option<Head>,
    forward: bool,
    backward: bool,
    /// `<3x>` in it.
    times: Option<u32>,
    ending: Option<u8>,
    /// A double or final bar line ends it.
    closes: bool,
    cues: Vec<String>,
    segno: bool,
    /// A coda sign in it.
    coda: bool,
}

impl Read {
    fn has_music(&self) -> bool {
        self.cells.iter().any(|cell| *cell != Cell::Space)
    }
}

#[derive(Default)]
struct Reader {
    done: Vec<Read>,
    now: Read,
    /// A bar line opened the bar: spaces up to the next are an empty bar.
    open: bool,
    fermata: bool,
    /// The chord last read, without its bass.
    root: Option<String>,
    symbols: Symbols,
    alternates: Vec<String>,
    unknown: Vec<char>,
    crowded: usize,
}

impl Reader {
    fn read(&mut self, music: &str) {
        self.now.meter = (4, 4);
        let mut rest = music;
        while let Some(c) = rest.chars().next() {
            // The most bars a chart may have, and what a repeat may make of them.
            if self.done.len() > MOST_BARS {
                return;
            }
            let after = &rest[c.len_utf8()..];
            rest = after;
            match c {
                '|' | '[' | ']' | '{' | '}' | 'Z' => self.line(c),
                ' ' => self.now.cells.push(Cell::Space),
                'p' => self.now.cells.push(Cell::Slash),
                'n' => self.now.cells.push(Cell::NoChord),
                'x' => self.now.cells.push(Cell::Again),
                'r' => self.now.cells.push(Cell::AgainTwo),
                // Small and large symbols, room between lines, the player's end.
                ',' | 's' | 'l' | 'Y' | 'U' | '\n' | '\r' | '\t' => {}
                'S' => self.now.segno = true,
                'Q' => self.now.coda = true,
                'f' => self.fermata = true,
                '*' => {
                    if let Some(mark) = after.chars().next() {
                        rest = &after[mark.len_utf8()..];
                        self.section(mark);
                    }
                }
                'T' => {
                    if let Some(meter) = after.get(..2).and_then(meter) {
                        rest = &after[2..];
                        self.now.meter = meter;
                    }
                }
                'N' => {
                    if let Some(number) = after.chars().next().and_then(|c| c.to_digit(10)) {
                        rest = &after[1..];
                        // `N0` is an ending with no number.
                        self.now.ending = u8::try_from(number).ok().filter(|number| *number > 0);
                    }
                }
                '<' => {
                    let (words, after) = after.split_once('>').unwrap_or((after, ""));
                    rest = after;
                    self.words(words);
                }
                '(' => {
                    let (chord, after) = after.split_once(')').unwrap_or((after, ""));
                    rest = after;
                    if !chord.trim().is_empty() {
                        self.alternates.push(chord.trim().chars().take(16).collect());
                    }
                }
                'A'..='G' | 'W' => rest = self.chord(after, c),
                other => {
                    if !self.unknown.contains(&other) {
                        self.unknown.push(other);
                    }
                }
            }
        }
        self.end();
    }

    /// A bar line: the bar before it is done, unless it's only room on the page.
    fn line(&mut self, line: char) {
        let room = self.now.cells.is_empty() || !self.open || matches!(line, '[' | '{');
        if self.now.has_music() || !room {
            self.close();
        } else {
            self.now.cells.clear();
        }
        match line {
            '{' => self.now.forward = true,
            '}' => {
                if let Some(last) = self.done.last_mut() {
                    last.backward = true;
                    last.closes = true;
                    last.times = last.times.or(self.now.times.take());
                }
            }
            ']' | 'Z' => {
                if let Some(last) = self.done.last_mut() {
                    last.closes = true;
                }
            }
            _ => {}
        }
        self.open = matches!(line, '|' | '[' | '{');
    }

    fn close(&mut self) {
        // A hold written after its chord.
        if self.fermata
            && let Some(Cell::Chord { fermata, .. }) = self.now.cells.iter_mut().rev().find(|cell| matches!(cell, Cell::Chord { .. }))
        {
            *fermata = true;
            self.fermata = false;
        }
        let next = Read {
            meter: self.now.meter,
            ..Read::default()
        };
        self.done.push(std::mem::replace(&mut self.now, next));
    }

    /// The music's end: what was said after its last bar is that bar's.
    fn end(&mut self) {
        if self.now.has_music() {
            self.close();
        }
        if let Some(last) = self.done.last_mut() {
            last.closes = true;
            last.cues.append(&mut self.now.cues);
            last.coda |= self.now.coda;
        }
    }

    /// `*A`, `*i`: a section starts with this bar.
    fn section(&mut self, mark: char) {
        if self.now.has_music() {
            self.close();
        } else {
            self.now.cells.clear();
        }
        self.now.opens = Some(match mark {
            'i' | 'I' => Head::known("IN"),
            'V' | 'v' => Head::known("VS"),
            mark => Head::called(&mark.to_string()).unwrap_or_else(|| Head::known("VS")),
        });
    }

    /// Words over the staff: `<*36D.C. al Coda>`, `<3x>`.
    fn words(&mut self, words: &str) {
        let raised = words
            .strip_prefix('*')
            .filter(|rest| rest.get(..2).is_some_and(|height| height.bytes().all(|b| b.is_ascii_digit())))
            .map_or(words, |rest| &rest[2..]);
        let words = raised.trim();
        let times = words
            .strip_suffix(['x', 'X'])
            .and_then(|times| times.trim().parse::<u32>().ok())
            .filter(|times| *times > 0);
        match times {
            Some(times) => self.now.times = Some(times),
            None if words.is_empty() => {}
            None => self.now.cues.push(words.to_owned()),
        }
    }

    /// The chord that starts with `letter`, `rest` after it; what's left is returned.
    fn chord<'t>(&mut self, rest: &'t str, letter: char) -> &'t str {
        let mut taken = 0;
        let mut starred = false;
        while let Some(c) = rest[taken..].chars().next() {
            let ahead = &rest[taken..];
            let word = ["sus", "alt", "add", "maj", "min", "(add", "(b", "(#"]
                .into_iter()
                .find(|word| ahead.starts_with(word));
            taken += match (c, word) {
                // `*…*` round a quality iReal Pro has no name for.
                ('*', _) if starred || (taken <= 1 && custom(ahead)) => {
                    starred = !starred;
                    1
                }
                (c, _) if starred => c.len_utf8(),
                // In brackets after a chord is part of it, or another chord altogether.
                ('(', Some(_)) => ahead.find(')').map_or(ahead.len(), |end| end + 1),
                (_, Some(word)) => word.len(),
                ('^' | '-' | '+' | 'h' | 'o' | '#' | 'b' | '0'..='9', None) => 1,
                ('/', None) if ahead[1..].starts_with(|c: char| ('A'..='G').contains(&c)) => {
                    let sign = ahead[2..].starts_with(['b', '#']);
                    taken += if sign { 3 } else { 2 };
                    break;
                }
                ('/', None) if ahead.starts_with("/9") => 2,
                _ => break,
            };
        }
        let (rest_of_it, after) = rest.split_at(taken);
        let raw = match (letter, &self.root) {
            // An unseen root: the chord before, over another bass.
            ('W', Some(root)) => format!("{root}{rest_of_it}"),
            ('W', None) => {
                self.now.cells.push(Cell::Space);
                return after;
            }
            _ => format!("{letter}{rest_of_it}"),
        };
        let name = match self.symbols.read(&raw) {
            Some(name) => name,
            None => {
                // Not one that reads: its root is.
                let signed = raw[1..].starts_with(['b', '#']);
                let root = &raw[..1 + usize::from(signed)];
                self.symbols.lessen(&raw, root);
                root.to_owned()
            }
        };
        self.root = Some(match raw.rsplit_once('/') {
            Some((bare, bass)) if !bass.starts_with('9') => bare.to_owned(),
            _ => raw,
        });
        self.now.cells.push(Cell::Chord {
            name,
            fermata: std::mem::take(&mut self.fermata),
        });
        after
    }

    /// The bars of the chart: every chord at its place, the repeats a section can
    /// hold as signs, the others played out.
    fn bars(mut self, losses: &mut Vec<String>) -> Vec<Bar> {
        let last_coda = self.done.iter().rposition(|read| read.coda);
        let codas = self.done.iter().filter(|read| read.coda).count();
        let reads = in_twos(std::mem::take(&mut self.done));
        let mut bars: Vec<Bar> = Vec::with_capacity(reads.len());
        let mut sounding = Sound::Silent;
        for (at, read) in reads.iter().enumerate() {
            let mut bar = Bar::new(read.meter);
            bar.opens = read.opens.clone();
            if read.segno {
                bar.cues.push("Segno".to_owned());
            }
            if read.coda {
                let way = codas > 1 && Some(at) != last_coda;
                bar.cues.push(if way { "To Coda" } else { "Coda" }.to_owned());
            }
            bar.cues.extend(read.cues.iter().cloned());
            let source = if read.cells.contains(&Cell::AgainTwo) {
                at.checked_sub(2)
            } else if read.cells.contains(&Cell::Again) {
                at.checked_sub(1)
            } else {
                None
            };
            if let Some(source) = source
                .map(|source| bars[source].clone())
                .filter(|source| source.meter == read.meter)
            {
                bar.parts = source.parts;
                bar.struck = source.struck;
                bar.again = true;
            } else {
                self.place(&read.cells, &mut bar, &sounding);
            }
            if let Some(last) = bar.struck.last() {
                sounding = last.sound.clone();
            }
            bars.push(bar);
        }
        losses.extend(self.said());
        repeats(&reads, bars, losses)
    }

    /// A bar's cells at their places in it.
    fn place(&mut self, cells: &[Cell], bar: &mut Bar, sounding: &Sound) {
        let struck: Vec<(usize, Struck)> = cells
            .iter()
            .enumerate()
            .filter_map(|(at, cell)| {
                let (sound, fermata) = match cell {
                    Cell::Chord { name, fermata } => (Sound::Chord(name.clone()), *fermata),
                    Cell::NoChord => (Sound::NoChord, false),
                    _ => return None,
                };
                Some((at, Struck { at: 0, sound, fermata }))
            })
            .collect();
        let onsets: Vec<usize> = struck.iter().map(|(at, _)| *at).collect();
        // Room before the song's first chord is only room.
        let lead = if *sounding == Sound::Silent && !cells.contains(&Cell::Slash) {
            onsets.first().copied().unwrap_or(0)
        } else {
            0
        };
        let onsets: Vec<usize> = onsets.into_iter().map(|at| at - lead).collect();
        let (parts, places) = placed(&onsets, cells.len() - lead, bar.meter);
        self.crowded += onsets.len() - places.len();
        bar.parts = parts;
        if places.first() != Some(&0) && !(places.is_empty() && *sounding == Sound::Silent) {
            bar.struck.push(Struck::new(0, sounding.clone()));
        }
        for ((_, struck), at) in struck.into_iter().zip(places) {
            bar.struck.push(Struck { at, ..struck });
        }
    }

    fn said(&self) -> Vec<String> {
        let mut said = self.symbols.losses();
        if !self.alternates.is_empty() {
            let mut names: Vec<&str> = Vec::new();
            for name in &self.alternates {
                if !names.contains(&name.as_str()) && names.len() < 8 {
                    names.push(name);
                }
            }
            said.push(format!(
                "{} over the chords ({}): a chart has one chord at a time",
                plural(self.alternates.len(), "alternate chord"),
                names.join(", ")
            ));
        }
        if self.crowded > 0 {
            said.push(format!("{} in bars too full for them", plural(self.crowded, "chord")));
        }
        if !self.unknown.is_empty() {
            let marks: String = self.unknown.iter().take(12).collect();
            said.push(format!("Marks that aren't in iReal Pro's description of its songs: {marks}"));
        }
        said
    }
}

/// Whether `text` starts with a quality of the writer's own, `*…*`, and not a
/// section's mark.
fn custom(text: &str) -> bool {
    text[1..]
        .split_once('*')
        .is_some_and(|(quality, _)| quality.len() <= 12 && !quality.contains(['|', '[', ']', '{', '}', ' ', ',']))
}

/// `44`, `34`, `12` (twelve eight).
fn meter(digits: &str) -> Option<(u8, u8)> {
    let digits = digits.as_bytes();
    if digits == b"12" {
        return Some((12, 8));
    }
    let (over, under) = (digits[0].checked_sub(b'0')?, digits[1].checked_sub(b'0')?);
    ((1..=9).contains(&over) && matches!(under, 2 | 4 | 8)).then_some((over, under))
}

/// Each `r` on the two bars it stands for: with the empty bar drawn after it, or
/// before it, or, drawn alone, one more.
fn in_twos(reads: Vec<Read>) -> Vec<Read> {
    let mut out: Vec<Read> = Vec::with_capacity(reads.len());
    let mut reads = reads.into_iter().peekable();
    while let Some(mut read) = reads.next() {
        let two = read.cells.contains(&Cell::AgainTwo);
        if !two {
            out.push(read);
        } else if let Some(mut next) = reads.next_if(|next| !next.has_music() && next.opens.is_none()) {
            next.cells = vec![Cell::AgainTwo];
            out.extend([read, next]);
        } else if let Some(last) = out.last_mut().filter(|last| !last.has_music()) {
            last.cells = vec![Cell::AgainTwo];
            out.push(read);
        } else {
            let second = Read {
                cells: vec![Cell::AgainTwo],
                meter: read.meter,
                backward: std::mem::take(&mut read.backward),
                closes: std::mem::take(&mut read.closes),
                ..Read::default()
            };
            out.extend([read, second]);
        }
    }
    out
}

/// A repeat: its first bar, the one its first `}` ends, and its endings.
struct Repeat {
    from: usize,
    to: usize,
    /// Each ending's number and its bars.
    endings: Vec<(u8, std::ops::Range<usize>)>,
    times: u32,
}

impl Repeat {
    fn end(&self) -> usize {
        self.endings.last().map_or(self.to + 1, |(_, bars)| bars.end.max(self.to + 1))
    }
}

/// Where the repeats are.
fn found(reads: &[Read]) -> Vec<Repeat> {
    let mut out: Vec<Repeat> = Vec::new();
    let mut from = 0;
    let mut at = 0;
    while at < reads.len() {
        if reads[at].forward {
            from = at;
        }
        if !reads[at].backward {
            at += 1;
            continue;
        }
        let ending = |start: usize| {
            let end = (start..reads.len())
                .find(|end| reads[*end].closes || reads.get(end + 1).is_none_or(|next| next.ending.is_some() || next.opens.is_some()))
                .unwrap_or(start);
            start..end + 1
        };
        let mut endings: Vec<(u8, std::ops::Range<usize>)> = (from..=at)
            .filter_map(|start| Some((reads[start].ending?, ending(start))))
            .collect();
        // The endings after it: one straight after another.
        let mut next = at + 1;
        while !endings.is_empty()
            && let Some(number) = reads.get(next).and_then(|read| read.ending)
        {
            let bars = ending(next);
            next = bars.end;
            endings.push((number, bars));
        }
        let said = reads[from..next].iter().find_map(|read| read.times);
        let most = endings.iter().map(|(number, _)| u32::from(*number)).max().unwrap_or(0);
        out.push(Repeat {
            from,
            to: at,
            times: said.unwrap_or(2).max(most).clamp(1, MOST_PASSES),
            endings,
        });
        (from, at) = (next, next);
    }
    out
}

/// The repeats put on `bars`: as signs inside one section, else played out.
fn repeats(reads: &[Read], mut bars: Vec<Bar>, losses: &mut Vec<String>) -> Vec<Bar> {
    let found = found(reads);
    let taken: usize = found.iter().map(|repeat| repeat.endings.len()).sum();
    let endings = reads.iter().filter(|read| read.ending.is_some()).count();
    if endings > taken {
        losses.push(format!("{} outside any repeat", plural(endings - taken, "ending")));
    }
    let mut out: Vec<Bar> = Vec::with_capacity(bars.len());
    let mut done = 0;
    let mut written_out = 0;
    for repeat in &found {
        let end = repeat.end().min(bars.len());
        // A repeat goes back inside its section.
        if !bars[repeat.from + 1..end].iter().any(|bar| bar.opens.is_some()) {
            bars[repeat.from].forward = true;
            bars[repeat.to].backward = Some(repeat.times);
            for (nth, (number, range)) in repeat.endings.iter().enumerate() {
                bars[range.start].ending = Some((vec![*number], range.len()));
                // Every ending but the last goes back.
                if nth + 1 < repeat.endings.len() {
                    bars[range.end - 1].backward = Some(repeat.times);
                }
            }
            continue;
        }
        written_out += 1;
        out.extend(bars[done..repeat.from].iter().cloned());
        let head = bars[..=repeat.from].iter().rev().find_map(|bar| bar.opens.clone());
        for pass in 1..=repeat.times {
            for at in repeat.from..end {
                let ending = repeat.endings.iter().find(|(_, range)| range.contains(&at));
                let mut bar = bars[at].clone();
                if at == repeat.from && pass > 1 {
                    bar.opens = bar.opens.or_else(|| head.clone());
                }
                if ending.is_none_or(|(number, _)| u32::from(*number) == pass) {
                    out.push(bar);
                }
            }
        }
        done = end;
        if out.len() > MOST_BARS {
            return out;
        }
    }
    out.extend(bars[done..].iter().cloned());
    if written_out > 0 {
        losses.push(format!(
            "{} over more than one section: written out instead, each time round",
            plural(written_out, "repeat sign")
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scramble_is_undone_and_is_its_own_undoing() {
        let music: String = ('!'..='~').cycle().take(130).collect();
        let scrambled = unscrambled(&music);
        assert_ne!(scrambled, music);
        assert_eq!(&scrambled[100..], &music[100..], "the last fifty or fewer stand as they are");
        assert_eq!(scrambled.chars().next(), music.chars().nth(49));
        assert_eq!(unscrambled(&scrambled), music);
        assert_eq!(unscrambled("C7XyQKclLZ"), "C7   | x |");
    }

    #[test]
    fn a_link_is_found_in_a_page_or_alone() {
        let page = "<html><a href=\"irealb://One%20Way=Me&amp;You\">x</a></html>";
        assert_eq!(link(page), Some((true, "One Way=Me&You".to_owned())));
        assert_eq!(link("try IREALBOOK://A=B C\nmore"), Some((false, "A=B C".to_owned())));
        assert_eq!(link("irealbooks are nice"), None);
        assert_eq!(decoded("100%25 %zz é%"), "100% %zz é%");
    }

    #[test]
    fn a_filed_title_is_said_the_way_it_is_spoken() {
        assert_eq!(title("Paper Kite, The"), "The Paper Kite");
        assert_eq!(title("Come, Go"), "Come, Go");
    }
}
