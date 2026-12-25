//! A ChordPro file, read by `keyflow_lang::chordpro` and written as `.kf` text.
//!
//! ChordPro puts chords inside the words and says nothing of rhythm; a Keyflow
//! chart is bars. So each chord becomes a bar of its own, and the words go on
//! the chart's lyric lane (`[lyrics lrc]`), each in the bar of the chord it
//! was sung over, placed by the same code `kf lyrics-sheet` uses
//! (`lyric_lane::place_bar_words`).
//!
//! Sections come from `{start_of_verse}`-style environments, from headings
//! (`{comment: Chorus}`, `Verse 1:`), and, with none, from the file's blank
//! lines (each stanza a verse). Everything else the file holds is said in
//! [`Imported::losses`](crate::Imported::losses).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use keyflow_lang::chordpro::{Directive, DirectiveKind, Document, Environment, Line};
use keyflow_lang::text::chart::parse_chart;
use keyflow_lang::text::lyric_lane::{BarWord, PlaceOptions, place_bar_words, write_lanes};
use keyflow_lang::text::rests::bar_rest;

use crate::symbols::Symbols;
use crate::title::{song_name, title_apart};
use crate::{Format, Imported, Refused};

/// Every chord of one source line, the most a line of the chart holds.
const BARS_A_LINE: usize = 8;

pub(crate) fn import(stem: &str, text: &str) -> Result<Imported, Refused> {
    let document = keyflow_lang::chordpro::parse(text).map_err(|why| Refused::DoesNotRead {
        format: Format::ChordPro,
        why: why.to_string(),
    })?;
    bring(
        &Song::read(&document),
        Format::ChordPro,
        stem,
        Some("ChordPro has no rhythm: each chord became a bar of its own, the words in the bar of the chord they were sung over"),
    )
}

/// `song` written as a chart, its words laid over the bars of their chords;
/// `rhythm` is said of how its bars were made.
pub(crate) fn bring(song: &Song, format: Format, stem: &str, rhythm: Option<&str>) -> Result<Imported, Refused> {
    let mut losses = song.losses.clone();
    let mut chords = ChordCheck::default();
    // A title with a dash or a bracket in it is written on a line of its own as well.
    let mut written = song.write(&mut chords, false);
    let whole = |text: &str| {
        parse_chart(text).is_ok_and(|chart| {
            // On a line of its own a title has no `"` and no `;`.
            let plain = |text: &String| text.replace('"', "'").replace(';', ",");
            let said =
                |read: &Option<String>, wanted: Option<String>| wanted.is_none() || *read == wanted || *read == wanted.as_ref().map(plain);
            said(&chart.metadata.title, song.title.as_deref().map(|title| song_name(Some(title), "")))
                && said(&chart.metadata.artist, song.artist.as_deref().and_then(clean_label))
        })
    };
    if (song.title.is_some() || song.artist.is_some()) && !whole(&written.text) {
        let apart = song.write(&mut chords, true);
        if whole(&apart.text) || parse_chart(&written.text).is_err() {
            written = apart;
        }
    }
    for chord in &chords.refused {
        losses.push(format!("The chord “{chord}” isn't one Keyflow reads: its bar is left empty"));
    }
    let title = song_name(song.title.as_deref(), stem);
    let mut notes = Vec::new();
    if written.chords > 0 {
        notes.extend(rhythm.map(str::to_owned));
    }
    if song.stanzas > 0 {
        notes.push(format!(
            "The file has no section headings: each of its {} blank-line-separated stanzas became a verse",
            song.stanzas
        ));
    }
    notes.extend(
        written
            .over
            .iter()
            .map(|name| format!("“{name}” has words and no chords: they are laid over the chords of the one before it")),
    );
    if written.bars == 0 {
        return Err(Refused::DoesNotRead {
            format,
            why: "it has no chords or words to bring over".to_owned(),
        });
    }
    // The skeleton (chords only) must read; the words are then laid over it.
    if written.bars > crate::keyflow::MOST_BARS {
        return Err(Refused::DoesNotRead {
            format,
            why: format!(
                "it would be {} bars, over the {} a chart may have here",
                written.bars,
                crate::keyflow::MOST_BARS
            ),
        });
    }
    let chart = parse_chart(&written.text).map_err(|why| Refused::DoesNotRead {
        format,
        why: format!("its chords don't make a chart: {}", first_words(&why)),
    })?;
    let mut out = written.text.clone();
    if !written.words.is_empty() {
        let placement = place_bar_words(&chart, &written.words, &PlaceOptions::default());
        match write_lanes(&written.text, &chart, &placement) {
            Ok(with) if bars_of(&with) == Some(bars_of_chart(&chart)) => {
                out = with;
                if !placement.unplaced.is_empty() {
                    losses.push(format!(
                        "{} lyric words didn't find a place in the chart's bars and are left out",
                        placement.unplaced.len()
                    ));
                }
            }
            Ok(_) => losses.push("The lyrics are not brought over: laying them on the chart would have changed its bars".to_owned()),
            Err(why) => losses.push(format!("The lyrics are not brought over: {}", first_words(&why))),
        }
    }
    Ok(Imported {
        format,
        title,
        text: out,
        losses,
        notes,
    })
}

/// The bars of each section of `text`'s chart, when it reads.
fn bars_of(text: &str) -> Option<Vec<usize>> {
    parse_chart(text).ok().map(|chart| bars_of_chart(&chart))
}

fn bars_of_chart(chart: &chord_chart::Chart) -> Vec<usize> {
    chart.sections.iter().map(|section| section.measures().len()).collect()
}

/// `text` cut to its first line and a sensible length: what a parser says of
/// a file can be long, and is for a person to read at a glance.
pub(crate) fn first_words(text: &str) -> String {
    let line = text.lines().find(|line| !line.trim().is_empty()).unwrap_or(text).trim();
    let cut: String = line.chars().take(160).collect();
    if cut.len() < line.len() { format!("{cut}…") } else { cut }
}

/// `n` of `what`, with an s unless there is one.
pub(crate) fn plural(n: usize, what: &str) -> String {
    if n == 1 { format!("1 {what}") } else { format!("{n} {what}s") }
}

/// One chunk of a lyric line: a chord, a note to the player, and the words after them.
#[derive(Debug, Clone, Default)]
pub(crate) struct Chunk {
    pub chord: Option<String>,
    /// A bar already written out, instead of a chord: the sheet has bar lines.
    pub bar: Option<String>,
    pub cue: Option<String>,
    pub words: String,
}

/// What a section's rows are.
#[derive(Debug, Clone)]
pub(crate) enum Row {
    /// A line of the song: chords with words.
    Line(Vec<Chunk>),
    /// A comment inside the section: a text cue on the next chord.
    Cue(String),
    /// A change of key, tempo or meter from the next bar on, as it stands on
    /// a line of its own; `meter` where it is one.
    Change { written: String, meter: Option<(u8, u8)> },
}

/// A section's name as Keyflow heads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Head {
    /// `VS`, `CH`, `BR`, `IN`…, or a name of its own.
    pub kind: String,
    /// Words the header carries beside the kind: `CH 8 (Final)`.
    pub sub: Option<String>,
    pub custom: bool,
}

impl Head {
    /// One of Keyflow's own kinds (`VS`).
    pub(crate) fn known(kind: &str) -> Head {
        Head {
            kind: kind.to_owned(),
            sub: None,
            custom: false,
        }
    }

    /// A section called `name`, whatever that is: the kind it names, else a
    /// name of its own; none when it says nothing.
    pub(crate) fn called(name: &str) -> Option<Head> {
        let name = name.trim().trim_end_matches(':').trim();
        // `Verse 1 (soft)`: the words in brackets go beside the kind.
        if let Some((kind, sub)) = name.strip_suffix(')').and_then(|name| name.split_once('('))
            && let Some(head) = heading_of(kind)
        {
            return Some(Head {
                sub: clean_label(sub),
                ..head
            });
        }
        heading_of(name).or_else(|| {
            let kind: String = clean_label(name)?.chars().take(40).collect();
            // A number in brackets is an ending, and these words head a track of the section before.
            let kind = match kind.chars().next() {
                Some(first) if !first.is_alphabetic() => format!("Section {kind}"),
                _ => kind,
            };
            Some(Head {
                kind,
                sub: None,
                custom: true,
            })
        })
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Section {
    pub head: Head,
    pub rows: Vec<Row>,
    /// `{chorus}`: the last section of this kind again.
    pub recall: bool,
    /// Made for lines with no heading of their own.
    pub stanza: bool,
}

impl Section {
    fn has_chords(&self) -> bool {
        let chords = |row: &Row| matches!(row, Row::Line(chunks) if chunks.iter().any(|chunk| chunk.chord.is_some()));
        self.rows.iter().any(chords)
    }
}

/// A ChordPro file, sorted into what a chart is made of.
#[derive(Debug, Default)]
pub(crate) struct Song {
    pub title: Option<String>,
    pub subtitle: Option<String>,
    pub artist: Option<String>,
    pub key: Option<String>,
    pub tempo: Option<u32>,
    pub meter: Option<(u8, u8)>,
    pub sections: Vec<Section>,
    pub losses: Vec<String>,
    /// How many stanzas were made sections for want of headings (0: headed).
    pub stanzas: usize,
}

impl Song {
    fn read(document: &Document) -> Song {
        let mut song = Song::default();
        let mut lost = Lost::default();
        // The open section, and whether a blank line ends it (a stanza made for want of a heading).
        let mut open: Option<usize> = None;
        let mut by_blank = false;
        // A section skipped (tab, grid) until its end, and what it held.
        let mut skipping: Option<(Environment, usize)> = None;
        let mut carried: Vec<Row> = Vec::new();
        // The end of a heading with chords after it on its own line (`Intro: [G] [D]`).
        let mut heading_ends: Option<usize> = None;
        let mut symbols = Symbols::default();
        let mut headed = false;
        // The key in force where the reading is.
        let mut key_now: Option<String> = None;
        let mut stanzas = 0usize;
        // Whether chords come after line `at`: a key said after them all is the song's.
        let more = |at: usize| {
            document.lines[at..]
                .iter()
                .any(|line| matches!(line, Line::Lyric { chunks, .. } if chunks.iter().any(|chunk| chunk_of(chunk).chord.is_some())))
        };
        for (at, line) in document.lines.iter().enumerate() {
            // A block nobody ended ends where the next begins.
            let begins = matches!(line, Line::Directive(directive) if match &directive.kind {
                // Not the parser's own, for words with a colon (`Solo: e|--3--`).
                DirectiveKind::StartOfEnvironment { label, .. } => label.as_deref().is_none_or(|label| !label.contains("sync=lines")),
                DirectiveKind::ChorusRecall { .. } | DirectiveKind::NewSong { .. } => true,
                DirectiveKind::Comment(text) | DirectiveKind::CommentBox(text) | DirectiveKind::CommentItalic(text) => {
                    // Inside a block that does end, a comment is only that.
                    let ends = |env: Environment| {
                        document.lines[at..]
                            .iter()
                            .find_map(|line| match line {
                                Line::Directive(directive) => match &directive.kind {
                                    DirectiveKind::StartOfEnvironment { .. } => Some(false),
                                    DirectiveKind::EndOfEnvironment { env: end } => Some(*end == env),
                                    _ => None,
                                },
                                _ => None,
                            })
                            .unwrap_or(false)
                    };
                    heading_of(text).is_some() && !skipping.as_ref().is_some_and(|(env, _)| ends(*env))
                }
                _ => false,
            });
            if begins && let Some((env, lines)) = skipping.take() {
                lost.blocks.push(format!("A {} block of {}", env.as_str(), plural(lines, "line")));
            }
            if let Some((env, lines)) = skipping.as_mut() {
                match line {
                    Line::Directive(directive) if matches!(&directive.kind, DirectiveKind::EndOfEnvironment { env: end } if end == env) => {
                        let (env, lines) = (*env, *lines);
                        lost.blocks.push(format!("A {} block of {}", env.as_str(), plural(lines, "line")));
                        skipping = None;
                    }
                    Line::Lyric { .. } => *lines += 1,
                    _ => {}
                }
                continue;
            }
            match line {
                Line::Directive(directive) => {
                    if directive.condition.is_some() {
                        lost.directive(directive);
                        continue;
                    }
                    match &directive.kind {
                        DirectiveKind::Title(title) => song.title = song.title.take().or_else(|| non_empty(title)),
                        DirectiveKind::Subtitle(subtitle) => song.subtitle = song.subtitle.take().or_else(|| non_empty(subtitle)),
                        DirectiveKind::Meta(meta) => match meta.item.as_str() {
                            "artist" => song.artist = song.artist.take().or_else(|| non_empty(&meta.value)),
                            "key" => match key_syntax(&meta.value) {
                                Some(key) if (key_now.is_some() && !song.sections.is_empty()) || (song.has_music() && more(at)) => {
                                    if key_now.as_ref() != Some(&key) {
                                        key_now = Some(key.clone());
                                        song.change(open, &mut carried, key, None);
                                    }
                                }
                                Some(key) => {
                                    song.key = song.key.take().or(Some(key));
                                    key_now.clone_from(&song.key);
                                }
                                None => lost.meta("key", &meta.value),
                            },
                            "tempo" => match meta.value.split_whitespace().next().and_then(|n| n.parse::<f32>().ok()) {
                                Some(bpm) if (20.0..=400.0).contains(&bpm) => {
                                    let bpm = bpm.round() as u32;
                                    if (song.tempo.is_some() && !song.sections.is_empty()) || (song.has_music() && more(at)) {
                                        song.change(open, &mut carried, format!("->{bpm}bpm"), None);
                                    } else {
                                        song.tempo = song.tempo.or(Some(bpm));
                                    }
                                }
                                _ => lost.meta("tempo", &meta.value),
                            },
                            "time" => match meter_of(&meta.value) {
                                Some(meter) if !song.sections.is_empty() => {
                                    song.change(open, &mut carried, format!("T{}/{}", meter.0, meter.1), Some(meter));
                                }
                                Some(meter) => song.meter = song.meter.or(Some(meter)),
                                None => lost.meta("time", &meta.value),
                            },
                            other => lost.meta(other, &meta.value),
                        },
                        DirectiveKind::StartOfEnvironment { env, label } => {
                            headed = true;
                            if matches!(env, Environment::Tab | Environment::Grid | Environment::Delegated) {
                                skipping = Some((*env, 0));
                                open = None;
                                continue;
                            }
                            let head = head_of(*env, label.as_deref());
                            // `{c: Chorus}` straight over `{soc}` heads the same one.
                            if song.sections.last().is_some_and(|last| {
                                open == Some(song.sections.len() - 1) && last.head.kind == head.kind && last.rows.is_empty() && !last.recall
                            }) {
                                song.sections.pop();
                            }
                            song.open(head, &mut carried);
                            open = Some(song.sections.len() - 1);
                            by_blank = false;
                            heading_ends = Some(directive.span.start + directive.span.len);
                        }
                        DirectiveKind::EndOfEnvironment { .. } => {
                            open = None;
                        }
                        DirectiveKind::ChorusRecall { label } => {
                            headed = true;
                            song.sections.push(Section {
                                head: Head {
                                    kind: "CH".to_owned(),
                                    sub: label.as_deref().and_then(clean_label),
                                    custom: false,
                                },
                                rows: std::mem::take(&mut carried),
                                recall: true,
                                stanza: false,
                            });
                            open = None;
                        }
                        DirectiveKind::Comment(text)
                        | DirectiveKind::CommentBox(text)
                        | DirectiveKind::CommentItalic(text)
                        | DirectiveKind::Highlight(text) => match heading_of(text) {
                            Some(head) => {
                                headed = true;
                                song.open(head, &mut carried);
                                open = Some(song.sections.len() - 1);
                                by_blank = false;
                            }
                            // `{cb}`, a column break to some, has no words.
                            None if text.trim().is_empty() => {}
                            None => match open {
                                Some(at) => song.sections[at].rows.push(Row::Cue(text.clone())),
                                None => carried.push(Row::Cue(text.clone())),
                            },
                        },
                        DirectiveKind::NewSong { .. } if !song.sections.is_empty() => {
                            lost.more_songs = true;
                            break;
                        }
                        _ => lost.directive(directive),
                    }
                }
                Line::Lyric { chunks, span } => {
                    let mut chunks: Vec<Chunk> = chunks.iter().map(chunk_of).collect();
                    // `[Chorus]` alone on its line is a heading, as chord sites write them.
                    if let [only] = chunks.as_slice()
                        && only.cue.is_none()
                        && let Some(head) = only
                            .chord
                            .as_deref()
                            .and_then(|name| crate::chordsheet::bracketed_head(name, &only.words))
                    {
                        headed = true;
                        song.open(head, &mut carried);
                        open = Some(song.sections.len() - 1);
                        by_blank = false;
                        continue;
                    }
                    for chunk in &mut chunks {
                        if let Some(written) = chunk.chord.as_deref().and_then(|chord| symbols.read(chord)) {
                            chunk.chord = Some(written);
                        }
                    }
                    if heading_ends.take() == Some(span.start + span.len) {
                        by_blank = true;
                    }
                    if chunks
                        .iter()
                        .all(|chunk| chunk.chord.is_none() && chunk.cue.is_none() && chunk.words.trim().is_empty())
                    {
                        continue;
                    }
                    if open.is_none() {
                        // No heading: a stanza of its own.
                        song.open(Head::known("VS"), &mut carried);
                        if let Some(made) = song.sections.last_mut() {
                            made.stanza = true;
                        }
                        open = Some(song.sections.len() - 1);
                        by_blank = true;
                        stanzas += 1;
                    }
                    if let Some(at) = open {
                        song.sections[at].rows.push(Row::Line(chunks));
                    }
                }
                Line::Empty { .. } => {
                    if by_blank {
                        open = None;
                    }
                }
                Line::HashComment { .. } => {}
            }
        }
        if let Some((env, lines)) = skipping {
            lost.blocks.push(format!("A {} block of {}", env.as_str(), plural(lines, "line")));
        }
        // What was said after the last section is said at its end.
        let said = carried.into_iter().filter(|row| matches!(row, Row::Cue(_)));
        let mut unsaid: Vec<String> = Vec::new();
        match song.sections.last_mut().filter(|last| last.has_chords()) {
            Some(last) => last.rows.extend(said),
            // Over chords recalled, it would stand on the first of them.
            None => unsaid.extend(said.filter_map(|row| match row {
                Row::Cue(text) => Some(format!("A comment after the last section: “{text}”")),
                _ => None,
            })),
        }
        // Stanzas are said to be made only when nothing was headed.
        song.stanzas = if headed { 0 } else { stanzas };
        song.losses = lost.said();
        song.losses.extend(unsaid);
        song.losses.extend(symbols.losses());
        song
    }

    /// Whether chords of it are read already.
    fn has_music(&self) -> bool {
        self.sections.iter().any(Section::has_chords)
    }

    /// A section headed `head` from here on, with what was said before it.
    fn open(&mut self, head: Head, carried: &mut Vec<Row>) {
        self.sections.push(Section {
            head,
            rows: std::mem::take(carried),
            recall: false,
            stanza: false,
        });
    }

    /// A change on the bar after the last one read: the open section's, or
    /// the next one's.
    fn change(&mut self, open: Option<usize>, carried: &mut Vec<Row>, written: String, meter: Option<(u8, u8)>) {
        let row = Row::Change { written, meter };
        match open {
            Some(at) => self.sections[at].rows.push(row),
            None => carried.push(row),
        }
    }

    /// The chart text, the words to lay on it, and how much it holds;
    /// `apart`: the title and subtitle said on lines of their own.
    fn write(&self, chords: &mut ChordCheck, apart: bool) -> Written {
        let mut text = String::new();
        let mut title = song_name(self.title.as_deref(), "");
        if title == "Imported chart" {
            title = "Untitled".to_owned();
        }
        let (mut header, own_line) = title_apart(&title, apart);
        let subtitle = self.subtitle.as_deref().and_then(clean_label);
        if let Some(subtitle) = subtitle.as_deref().filter(|_| !apart) {
            header.push_str(&format!(" ({subtitle})"));
        }
        if let Some(artist) = self.artist.as_deref().and_then(clean_label) {
            header.push_str(&format!(" - {artist}"));
        }
        text.push_str(&header);
        text.push('\n');
        let mut line = Vec::new();
        if let Some(key) = &self.key {
            line.push(key.clone());
        }
        if let Some(tempo) = self.tempo {
            line.push(format!("{tempo}bpm"));
        }
        let mut meter = self.meter.unwrap_or((4, 4));
        line.push(format!("{}/{}", meter.0, meter.1));
        text.push_str(&line.join(" "));
        text.push('\n');
        text.push_str(&own_line);
        if let Some(subtitle) = subtitle.filter(|_| apart) {
            text.push_str(&format!("\\subtitle \"{subtitle}\"\n"));
        }

        let mut words = Vec::new();
        let mut bars_so_far = 0usize;
        // The last section of each kind that had bars.
        let mut kinds: HashMap<String, Played> = HashMap::new();
        let mut chord_total = 0usize;
        let mut over = Vec::new();
        // Changes after a section's last bar: the next one's first bar has them.
        let mut waiting: Vec<String> = Vec::new();
        for section in &self.sections {
            let before = kinds.get(&section.head.kind);
            let plain = section.rows.is_empty() && waiting.is_empty();
            if section.recall
                && plain
                && let Some(before) = before
            {
                // The chorus (or another) again: as many bars as the last one had.
                text.push_str(&format!("\n{}\n", heading(&section.head, before.bars.len())));
                bars_so_far += before.bars.len();
                continue;
            }
            let mut read = section.bars(chords, meter, std::mem::take(&mut waiting));
            chord_total += read.chords;
            // Words with no chords of their own, or a heading and a remark: the
            // chords of the last one of its kind. A stanza nobody headed is
            // that only when it goes line for line with it.
            let again = before.filter(|before| read.marked == 0 && (!section.stanza || before.lines.len() == read.lines.len()));
            if let Some(before) = again {
                if !read.words.is_empty() {
                    over.push(section.head.kind.clone());
                }
                read.lay_over(before);
            }
            for word in read.words {
                words.push(BarWord {
                    bar: bars_so_far + word.0 + 1,
                    beat: None,
                    text: word.1,
                    line_end: word.2,
                });
            }
            text.push_str(&format!("\n{}\n", heading(&section.head, read.bars.len())));
            let mut line: Vec<String> = Vec::new();
            for bar in &read.bars {
                if !line.is_empty() && (line.len() == BARS_A_LINE || !bar.changes.is_empty()) {
                    text.push_str(&format!("{}\n", std::mem::take(&mut line).join(" ")));
                }
                for change in &bar.changes {
                    text.push_str(&format!("{change}\n"));
                }
                line.push(bar.token());
            }
            text.push_str(&format!("{}\n", line.join(" ")));
            meter = read.meter;
            waiting = std::mem::take(&mut read.waiting);
            bars_so_far += read.bars.len();
            for bar in &mut read.bars {
                bar.cues.clear();
                bar.changes.clear();
            }
            kinds.insert(
                section.head.kind.clone(),
                Played {
                    bars: read.bars,
                    lines: read.lines,
                },
            );
        }
        Written {
            text,
            words,
            bars: bars_so_far,
            chords: chord_total,
            over,
        }
    }
}

/// A section as it was written: its bars, and which of them each line of words had.
struct Played {
    bars: Vec<Bar>,
    lines: Vec<std::ops::Range<usize>>,
}

/// A section's rows as bars.
#[derive(Default)]
struct SectionBars {
    bars: Vec<Bar>,
    /// Each word: its bar, itself, and whether it ends its line.
    words: Vec<(usize, String, bool)>,
    /// The bars of each line with words.
    lines: Vec<std::ops::Range<usize>>,
    chords: usize,
    /// The bars it says something of: a chord, `N.C.`, a chord nobody reads.
    marked: usize,
    /// What changes after its last bar, and the meter from there on.
    waiting: Vec<String>,
    meter: (u8, u8),
}

impl SectionBars {
    /// The words over `before`'s bars, line on line where there are as many,
    /// and what was said here over the first of them.
    fn lay_over(&mut self, before: &Played) {
        let said = self.bars.iter_mut().fold((Vec::new(), Vec::new()), |mut said, bar| {
            said.0.append(&mut bar.cues);
            said.1.append(&mut bar.changes);
            said
        });
        let meter = self.bars.last().map(|bar| bar.meter);
        self.bars.clone_from(&before.bars);
        if let Some(first) = self.bars.first_mut() {
            (first.cues, first.changes) = said;
        }
        for bar in &mut self.bars {
            bar.meter = meter.unwrap_or(bar.meter);
        }
        let mut lines: Vec<Vec<String>> = vec![Vec::new()];
        for (_, word, ends) in std::mem::take(&mut self.words) {
            if let Some(line) = lines.last_mut() {
                line.push(word);
            }
            if ends {
                lines.push(Vec::new());
            }
        }
        lines.retain(|line| !line.is_empty());
        let total = lines.len();
        self.lines = if before.lines.len() == total {
            before.lines.clone()
        } else {
            let bars = self.bars.len();
            (0..total)
                .map(|nth| {
                    let start = (nth * bars / total).min(bars.saturating_sub(1));
                    start..((nth + 1) * bars / total).max(start + 1)
                })
                .collect()
        };
        for (line, bars) in lines.into_iter().zip(&self.lines) {
            let count = line.len();
            for (nth, word) in line.into_iter().enumerate() {
                self.words.push((bars.start + nth * bars.len() / count, word, nth + 1 == count));
            }
        }
    }
}

impl Section {
    /// The section's rows as bars, from a bar of `meter` on, `changes` on the first.
    fn bars(&self, chords: &mut ChordCheck, mut meter: (u8, u8), mut changes: Vec<String>) -> SectionBars {
        let mut read = SectionBars::default();
        let mut cues: Vec<String> = Vec::new();
        for row in &self.rows {
            let chunks = match row {
                Row::Cue(cue) => {
                    cues.push(cue.clone());
                    continue;
                }
                Row::Change { written, meter: to } => {
                    changes.push(written.clone());
                    meter = to.unwrap_or(meter);
                    continue;
                }
                Row::Line(chunks) => chunks,
            };
            let first_bar_of_line = read.bars.len();
            // The bar the words are sung in: none yet means the line's first.
            let mut current: Option<usize> = read.bars.len().checked_sub(1);
            let mut line_words: Vec<(Option<usize>, String)> = Vec::new();
            for (n, chunk) in chunks.iter().enumerate() {
                cues.extend(chunk.cue.clone());
                let sounds = chunk.bar.clone().map(|bar| (Some(bar), true)).or_else(|| {
                    chunk
                        .chord
                        .as_ref()
                        .map(|chord| (chords.reads(chord).then(|| chord.clone()), chords.reads(chord)))
                });
                if let Some((chord, counts)) = sounds {
                    read.chords += usize::from(counts);
                    read.marked += 1;
                    read.bars.push(Bar {
                        chord,
                        cues: std::mem::take(&mut cues),
                        changes: std::mem::take(&mut changes),
                        meter,
                    });
                    current = Some(read.bars.len() - 1);
                }
                let joined_on = chunks
                    .get(n + 1)
                    // `[G]love[C], oh` ends its word before the comma.
                    .is_some_and(|next| next.chord.is_some() && next.words.starts_with(|c: char| c.is_alphanumeric() || "'’-".contains(c)));
                let pieces: Vec<&str> = chunk.words.split_whitespace().collect();
                let last = pieces.len().saturating_sub(1);
                for (at, piece) in pieces.iter().enumerate() {
                    let mut word = (*piece).to_owned();
                    if at == last && joined_on && !chunk.words.ends_with(|c: char| c.is_whitespace() || c == '-') {
                        word.push('-');
                    }
                    line_words.push((current, word));
                }
            }
            if line_words.is_empty() {
                continue;
            }
            // Words of a line with no chord at all: a bar of their own when the
            // section has none yet, else the last bar's.
            if read.bars.is_empty() {
                read.bars.push(Bar {
                    chord: None,
                    cues: std::mem::take(&mut cues),
                    changes: std::mem::take(&mut changes),
                    meter,
                });
            }
            let total = line_words.len();
            let first = first_bar_of_line.min(read.bars.len() - 1);
            for (at, (bar, word)) in line_words.into_iter().enumerate() {
                read.words.push((bar.unwrap_or(first), word, at + 1 == total));
            }
            read.lines.push(first..read.bars.len());
        }
        if read.bars.is_empty() {
            read.bars.push(Bar {
                chord: None,
                cues,
                changes: std::mem::take(&mut changes),
                meter,
            });
        } else if let Some(last) = read.bars.last_mut() {
            // Cues after the last chord: on it.
            last.cues.append(&mut cues);
        }
        read.waiting = changes;
        read.meter = meter;
        read
    }
}

struct Written {
    text: String,
    words: Vec<BarWord>,
    bars: usize,
    chords: usize,
    /// The sections with words and no chords of their own, by kind.
    over: Vec<String>,
}

/// One bar of the chart: its chord (none: a rest), what is said above it, and
/// what changes at it.
#[derive(Debug, Clone)]
struct Bar {
    chord: Option<String>,
    cues: Vec<String>,
    changes: Vec<String>,
    meter: (u8, u8),
}

impl Bar {
    fn token(&self) -> String {
        let mut out = String::new();
        for cue in &self.cues {
            let cue: String = cue.chars().filter(|c| !matches!(c, '"' | ';' | '\n' | '\r')).collect();
            let cue = cue.split_whitespace().collect::<Vec<_>>().join(" ");
            if !cue.is_empty() {
                out.push_str(&format!("\"{cue}\" "));
            }
        }
        match &self.chord {
            Some(chord) => out.push_str(chord),
            None => out.push_str(&bar_rest(self.meter)),
        }
        out
    }
}

pub(crate) fn heading(head: &Head, bars: usize) -> String {
    // What follows a colon is the section's settings, and a comma parts them.
    let plain = |words: &str| words.replace([':', ','], " ").split_whitespace().collect::<Vec<_>>().join(" ");
    let name = if head.custom {
        format!("[{}]", plain(&head.kind))
    } else {
        head.kind.clone()
    };
    match head.sub.as_deref().map(plain).filter(|sub| !sub.is_empty()) {
        Some(sub) => format!("{name} {bars} ({sub})"),
        None => format!("{name} {bars}"),
    }
}

/// Which chords the chart reads: asked of the chart parser once for each.
#[derive(Default)]
struct ChordCheck {
    known: HashMap<String, bool>,
    /// The chords it doesn't read, in the order they were met.
    refused: Vec<String>,
}

impl ChordCheck {
    fn reads(&mut self, chord: &str) -> bool {
        if let Some(known) = self.known.get(chord) {
            return *known;
        }
        let symbol = chord.trim();
        // "No chord" marks are a rest, not a chord: nothing lost.
        let rest = matches!(symbol.to_ascii_uppercase().as_str(), "N.C." | "NC" | "N.C" | "*");
        let reads = !rest && is_one_chord(symbol);
        if !reads && !rest && !self.refused.iter().any(|seen| seen == chord) {
            self.refused.push(chord.to_owned());
        }
        self.known.insert(chord.to_owned(), reads);
        reads
    }
}

/// Whether the chart parser reads `symbol` as one chord filling a bar.
pub(crate) fn is_one_chord(symbol: &str) -> bool {
    if symbol.is_empty()
        || symbol.len() > 24
        || symbol.contains(|c: char| c.is_whitespace() || matches!(c, '"' | ';' | '[' | ']' | '{' | '}' | '|' | '@'))
    {
        return false;
    }
    // A chord is named by a letter from A to G; the chart parser would take other words as chords of its own.
    if !symbol.starts_with(|c: char| ('A'..='G').contains(&c)) {
        return false;
    }
    // `Fis`, `Des`, `As`: German names, that the chart parser takes for F, D and A.
    let german = |sign| symbol[1..].strip_prefix(sign).is_some_and(|after| !after.starts_with("us"));
    if ["is", "es", "s"].into_iter().any(german) {
        return false;
    }
    let chart = format!("T\n#C 120bpm 4/4\n\nVS 1\n{symbol}\n");
    match parse_chart(&chart) {
        Ok(chart) => chart
            .sections
            .first()
            .map(|section| section.measures())
            .is_some_and(|bars| bars.len() == 1 && bars[0].chords.len() == 1 && bars[0].chords[0].full_symbol.starts_with(&symbol[..1])),
        Err(_) => false,
    }
}

fn chunk_of(chunk: &keyflow_lang::chordpro::ChordChunk) -> Chunk {
    Chunk {
        chord: chunk
            .chord
            .as_deref()
            .map(str::trim)
            .filter(|chord| !chord.is_empty())
            .map(str::to_owned),
        bar: None,
        cue: chunk.annotation.as_ref().map(|annotation| annotation.text.clone()),
        words: chunk.text.clone(),
    }
}

fn non_empty(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// Words fit for a header's parentheses or a title line.
pub(crate) fn clean_label(text: &str) -> Option<String> {
    let clean: String = text
        .chars()
        .filter(|c| !matches!(c, '(' | ')' | '[' | ']' | '"' | ';' | '#') && !c.is_control())
        .collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    (!clean.is_empty()).then_some(clean)
}

/// A key as the chart's header writes it (`#G`, `bBb`, `#Em`): `{key: Bb}`, `{key: F#m}`.
pub(crate) fn key_syntax(value: &str) -> Option<String> {
    let value = value.trim();
    let mut chars = value.chars();
    let letter = chars.next().filter(|c| ('A'..='G').contains(c))?;
    let rest: String = chars.collect();
    let (accidental, rest) = match rest.chars().next() {
        Some('#') => ("#", &rest[1..]),
        Some('b') => ("b", &rest[1..]),
        _ => ("", rest.as_str()),
    };
    // `A Minor`, `F# min`; `AM` is major.
    let minor = match (rest, rest.trim().to_lowercase().as_str()) {
        ("" | "M", _) | (_, "maj" | "major") => false,
        ("m", _) | (_, "min" | "minor") => true,
        _ => return None,
    };
    let prefix = if accidental == "b" { 'b' } else { '#' };
    Some(format!(
        "{prefix}{letter}{}{}",
        if accidental == "b" {
            "b"
        } else if accidental == "#" {
            "#"
        } else {
            ""
        },
        if minor { "m" } else { "" }
    ))
}

/// `3/4` as a meter.
pub(crate) fn meter_of(value: &str) -> Option<(u8, u8)> {
    let (n, d) = value.trim().split_once('/')?;
    let (n, d): (u8, u8) = (n.trim().parse().ok()?, d.trim().parse().ok()?);
    ((1..=32).contains(&n) && matches!(d, 1 | 2 | 4 | 8 | 16)).then_some((n, d))
}

/// A section's header from an environment and its label.
fn head_of(env: Environment, label: Option<&str>) -> Head {
    // The plain headings (`Verse 1:`) carry a note of the parser's after the name.
    let label = label.map(|label| label.replace("sync=lines", ""));
    let label = label.as_deref().map(str::trim).filter(|label| !label.is_empty());
    let by_label = label.and_then(heading_of);
    match env {
        Environment::Verse => kind_head("VS", label, &["verse", "vs"]),
        Environment::Chorus => kind_head("CH", label, &["chorus", "ch", "refrain"]),
        Environment::Bridge => kind_head("BR", label, &["bridge", "br"]),
        Environment::Section | Environment::Tab | Environment::Grid | Environment::Delegated => by_label.unwrap_or_else(|| Head {
            kind: label.and_then(clean_label).unwrap_or_else(|| "Section".to_owned()),
            sub: None,
            custom: true,
        }),
    }
}

/// `VS`, with the label's words beside it when it says more than the kind and a number.
fn kind_head(kind: &str, label: Option<&str>, own: &[&str]) -> Head {
    let sub = label.and_then(|label| {
        let first = label
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .trim_end_matches(':')
            .to_lowercase();
        let rest: Vec<&str> = label.split_whitespace().skip(1).collect();
        let only_number = rest
            .iter()
            .all(|word| word.trim_end_matches(':').chars().all(|c| c.is_ascii_digit()));
        if own.contains(&first.as_str()) && only_number {
            None
        } else {
            clean_label(label)
        }
    });
    Head {
        kind: kind.to_owned(),
        sub,
        custom: false,
    }
}

/// A comment that names a section (`Chorus`, `Verse 2:`, `Bridge`, `Intro`), as its header.
pub(crate) fn heading_of(text: &str) -> Option<Head> {
    let text = text.trim().trim_end_matches(':').trim();
    // `Pre Chorus` is one word everywhere else.
    let joined = text
        .get(..4)
        .filter(|pre| pre.eq_ignore_ascii_case("pre "))
        .map(|_| format!("pre-{}", text[4..].trim_start()));
    let text = joined.as_deref().unwrap_or(text);
    if text.is_empty() || text.split_whitespace().count() > 4 {
        return None;
    }
    let mut words = text.split_whitespace();
    let first = words.next()?.to_lowercase();
    let rest: Vec<&str> = words.collect();
    let numbered = rest.iter().all(|word| word.chars().all(|c| c.is_ascii_digit()));
    let kind = match first.as_str() {
        "verse" | "vs" => "VS",
        "chorus" | "ch" | "refrain" => "CH",
        "bridge" | "br" => "BR",
        "intro" | "introduction" => "IN",
        "outro" | "ending" | "coda" => "OUT",
        "pre-chorus" | "prechorus" | "pre" => "PRE",
        "interlude" => "INT",
        "instrumental" | "inst" => "INST",
        "solo" => "SOLO",
        "tag" => "TAG",
        "vamp" => {
            return Some(Head {
                kind: "Vamp".to_owned(),
                sub: None,
                custom: true,
            });
        }
        _ => return None,
    };
    if !numbered {
        return None;
    }
    Some(Head {
        kind: kind.to_owned(),
        sub: None,
        custom: false,
    })
}

/// What the file holds that the chart doesn't: gathered while it is read, said once.
#[derive(Default)]
struct Lost {
    /// Layout and styling directives, by name.
    layout: BTreeSet<String>,
    diagrams: usize,
    images: usize,
    transposes: usize,
    /// Metadata kept nowhere: `capo 2`.
    meta: Vec<String>,
    /// Directives Keyflow doesn't know, by name.
    unknown: BTreeSet<String>,
    selected: BTreeMap<String, usize>,
    blocks: Vec<String>,
    more_songs: bool,
}

impl Lost {
    fn meta(&mut self, item: &str, value: &str) {
        let value: String = value.trim().chars().take(40).collect();
        self.meta.push(if value.is_empty() {
            item.to_owned()
        } else {
            format!("{item} {value}")
        });
    }

    fn directive(&mut self, directive: &Directive) {
        if let Some(selector) = &directive.condition {
            *self.selected.entry(format!("{}-{selector}", directive.name())).or_default() += 1;
            return;
        }
        match &directive.kind {
            DirectiveKind::Define { .. } => self.diagrams += 1,
            DirectiveKind::Image(_) => self.images += 1,
            DirectiveKind::Transpose(_) => self.transposes += 1,
            DirectiveKind::Custom { name, .. } => {
                self.unknown.insert(name.clone());
            }
            _ => {
                self.layout.insert(directive.name().to_owned());
            }
        }
    }

    fn said(self) -> Vec<String> {
        let mut said = Vec::new();
        let join = |names: Vec<String>| names.join(", ");
        if self.more_songs {
            said.push(
                "The file holds more than one song: only the first is brought over (import the others from their own files)".to_owned(),
            );
        }
        if !self.meta.is_empty() {
            said.push(format!("Not kept, the chart has no place for it: {}", join(self.meta)));
        }
        if self.diagrams > 0 {
            said.push(format!(
                "{} (from {{define}} and {{chord}})",
                plural(self.diagrams, "chord diagram")
            ));
        }
        if self.images > 0 {
            said.push(format!("{} ({{image}})", plural(self.images, "image")));
        }
        if self.transposes > 0 {
            said.push(format!(
                "{} ({{transpose}}): the chords are as written",
                plural(self.transposes, "transposition")
            ));
        }
        for block in self.blocks {
            said.push(format!("{block} (tablature and grids aren't read)"));
        }
        if !self.layout.is_empty() {
            said.push(format!(
                "Page layout and styling directives, as Keyflow lays the page out itself: {}",
                join(self.layout.into_iter().collect())
            ));
        }
        if !self.selected.is_empty() {
            said.push(format!(
                "Directives for one selector only (not read): {}",
                join(self.selected.into_iter().map(|(name, count)| format!("{name} ×{count}")).collect())
            ));
        }
        if !self.unknown.is_empty() {
            said.push(format!(
                "Directives Keyflow doesn't know: {}",
                join(self.unknown.into_iter().collect())
            ));
        }
        said
    }
}
