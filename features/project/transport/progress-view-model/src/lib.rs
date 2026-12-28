//! The song progress bar as values: what the performer's bar draws, from
//! the project and the playhead and nothing else. Old Studio's
//! `SongProgressBar` and `SectionProgressBar` (`kit/transport-ui` and
//! `kit/studio-ui/src/components/section_progress.rs` at `6985ad98f`), with
//! what they were handed worked out here instead of in the screen
//! (`layouts/performance.rs:470-560`, `kit/panels/src/progress.rs`).
//!
//! Split by how often each part changes, so a screen can give each its own
//! signal and redraw only what moved:
//!
//! - [`song`]: what changes only when the project does: the song's span,
//!   its [`Section`]s as spans of the bar, each with its name, colour and
//!   bars, and the tempo and meter [`Card`]s.
//! - [`place`]: what moves with the playhead: how far through the song,
//!   which section, how far through it.
//! - [`heading`] and [`strip`]: what changes when the section does: its
//!   name, the next one's, and the bars of the section bar.
//! - [`seek_to_section`] and [`seek_to_bar`]: the bar's two taps, as the
//!   time to seek to.
//!
//! **The song** runs from its start (`=START`, or 0) to `project.end()`,
//! as a whole-song render does: a count-in before the first section shows
//! as a stretch of bar with no section on it. (Old Studio ran it from the
//! first section's start to the last one's end, so the count-in was off
//! the bar.)
//!
//! **The sections** are the regions on the ruler lane holding the most
//! regions (the lowest such lane on a tie): one lane of song parts, as
//! old Studio's chart import stamped them, and a song-long region on
//! another lane isn't taken for a section. (Old Studio read lane 1, the
//! `SECTIONS` row, by number.)

use project::ProjectState;
use tempo_map::{BarPosition, TempoMap};
use time::Seconds;

/// A section's colour when its region has none: old Studio's
/// (`kit/panels/src/progress.rs:60`).
pub const NO_COLOUR: &str = "#4b5563";
/// The section bar's colour where there's no section: old Studio's
/// (`section_progress.rs:76`).
pub const NO_SECTION_COLOUR: &str = "rgb(100, 100, 100)";
/// Bars in a phrase: the section bar draws a heavier line after each
/// (`section_progress.rs:192`).
pub const PHRASE_BARS: usize = 4;
/// The most bars a section's bar is divided into, however slow or long.
pub const MOST_BARS: usize = 512;
/// A tempo or meter change this close to the song's start (as a fraction)
/// is the opening card's, not a card of its own (old `performance.rs:623`).
const AT_THE_START: f64 = 0.005;
/// Two times closer than this, in seconds, are the same place.
const SAME_TIME: f64 = 1e-6;

/// The song as the bar draws it: everything that changes only when the
/// project does.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Song {
    /// Where the song starts and ends, in seconds.
    pub start: f64,
    pub end: f64,
    /// In time order.
    pub sections: Vec<Section>,
    /// The tempo and meter at the start, and each change, in time order.
    pub cards: Vec<Card>,
}

impl Song {
    /// How long it is, in seconds: never negative.
    pub fn length(&self) -> f64 {
        (self.end - self.start).max(0.0)
    }
}

/// One section: a span of the bar.
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub name: String,
    /// A CSS colour: the region's, or [`NO_COLOUR`].
    pub colour: String,
    /// Where it is in the song, in seconds.
    pub start: f64,
    pub end: f64,
    /// Where it is along the bar, 0 to 1.
    pub from: f64,
    pub to: f64,
    /// Where each bar starts, as a fraction through the section: the first
    /// at 0 (a section starting part-way through a bar begins with what's
    /// left of it), from the tempo map, so a tempo or meter change moves
    /// them.
    pub bars: Vec<f64>,
}

impl Section {
    /// How much of the bar it spans, 0 to 1.
    pub fn width(&self) -> f64 {
        (self.to - self.from).max(0.0)
    }
}

/// A tempo or a meter, where it starts.
#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    /// Where along the bar, 0 to 1.
    pub at: f64,
    /// What it says: `120 bpm`, `4/4`.
    pub label: String,
    pub kind: CardKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardKind {
    /// Drawn under the bar.
    Tempo,
    /// Drawn over the bar, as a fraction.
    Meter,
}

/// Where the playhead is: what moves while the song plays.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    /// How far through the song, 0 to 1.
    pub through_song: f64,
    /// The section it's in: none before the first, after the last and
    /// between two.
    pub section: Option<usize>,
    /// How far through that section, 0 to 1; 0 when in none.
    pub through_section: f64,
}

/// What the line over the section bar says: changes when the section does.
#[derive(Debug, Clone, PartialEq)]
pub struct Heading {
    /// The section the playhead is in.
    pub current: Option<String>,
    /// Its colour, or [`NO_SECTION_COLOUR`].
    pub colour: String,
    /// The next section to start after the playhead.
    pub next: Option<String>,
}

/// The section bar: the current section's bars.
#[derive(Debug, Clone, PartialEq)]
pub struct Strip {
    /// The section's colour, or [`NO_SECTION_COLOUR`].
    pub colour: String,
    /// Where each bar starts, 0 to 1 (the section's [`Section::bars`]).
    pub bars: Vec<f64>,
    /// Where the heavier line after every [`PHRASE_BARS`] bars goes, 0 to 1;
    /// none at the very end.
    pub phrases: Vec<f64>,
}

/// The bar's song, from the project.
pub fn song(project: &ProjectState) -> Song {
    let start = render::song_start(&project.marks);
    let end = project.end().max(start);
    let sections = song_base::sections(&project.marks)
        .into_iter()
        .map(|region| Section {
            name: region.name.clone(),
            colour: region.color.map_or_else(|| NO_COLOUR.to_owned(), css_colour),
            start: region.start,
            end: region.end,
            from: fraction(region.start, start, end),
            to: fraction(region.end, start, end),
            bars: bars(&project.tempo, region.start, region.end),
        })
        .collect();
    Song {
        start,
        end,
        sections,
        cards: cards(&project.tempo, start, end),
    }
}

/// Where the playhead at `seconds` is on the bar.
pub fn place(song: &Song, seconds: f64) -> Place {
    let section = current(song, seconds);
    Place {
        through_song: fraction(seconds, song.start, song.end),
        section,
        through_section: section
            .and_then(|index| song.sections.get(index))
            .map_or(0.0, |section| fraction(seconds, section.start, section.end)),
    }
}

/// The section `seconds` is in: from its start up to its end. Of two that
/// overlap, the one that started later.
pub fn current(song: &Song, seconds: f64) -> Option<usize> {
    song.sections
        .iter()
        .rposition(|section| section.start <= seconds && seconds < section.end)
}

/// What the line over the section bar says with the playhead at `seconds`.
pub fn heading(song: &Song, seconds: f64) -> Heading {
    let current = current(song, seconds).and_then(|index| song.sections.get(index));
    // After this section, or, between sections, the next to start.
    let after = current.map_or(seconds, |section| section.start);
    let next = song.sections.iter().find(|section| section.start > after + SAME_TIME);
    Heading {
        current: current.map(|section| section.name.clone()),
        colour: current.map_or_else(|| NO_SECTION_COLOUR.to_owned(), |section| section.colour.clone()),
        next: next.map(|section| section.name.clone()),
    }
}

/// The section bar for `section`: its bars and phrase lines, in its colour.
pub fn strip(song: &Song, section: Option<usize>) -> Strip {
    let Some(section) = section.and_then(|index| song.sections.get(index)) else {
        return Strip {
            colour: NO_SECTION_COLOUR.to_owned(),
            bars: Vec::new(),
            phrases: Vec::new(),
        };
    };
    // After bars 4, 8, 12… of the section: where the next one starts.
    let phrases = section
        .bars
        .iter()
        .enumerate()
        .filter(|(index, _)| (index + 1) % PHRASE_BARS == 0)
        .filter_map(|(index, _)| section.bars.get(index + 1).copied())
        .collect();
    Strip {
        colour: section.colour.clone(),
        bars: section.bars.clone(),
        phrases,
    }
}

/// A tap on section `index` of the song bar: its start.
pub fn seek_to_section(song: &Song, index: usize) -> Option<f64> {
    song.sections.get(index).map(|section| section.start)
}

/// Within this of a section's start, [`back`] goes to the one before.
const BACK_SECONDS: f64 = 1.5;
/// A place this close under a start is on it.
const ON_THE_LINE: f64 = 1e-3;

/// Where a transport's Back goes: this section's start, or, just after it,
/// the one before's.
pub fn back(song: &Song, seconds: f64) -> f64 {
    let starts = song.sections.iter().map(|section| section.start);
    starts.filter(|start| *start < seconds - BACK_SECONDS).fold(song.start, f64::max)
}

/// Where its Forward goes: the next section's start, if there is one.
pub fn forward(song: &Song, seconds: f64) -> Option<f64> {
    song.sections
        .iter()
        .map(|section| section.start)
        .find(|start| *start > seconds + ON_THE_LINE)
}

/// A drag along the song bar let go `fraction` of the way across (0 at its
/// left, 1 at its right, held to the bar): that place in the song. None
/// for a song of no length.
pub fn seek_to_fraction(song: &Song, fraction: f64) -> Option<f64> {
    (song.length() > 0.0 && fraction.is_finite()).then(|| fraction.clamp(0.0, 1.0).mul_add(song.length(), song.start))
}

/// A tap on bar `bar` (from 0) of the section bar: where it starts.
pub fn seek_to_bar(song: &Song, section: usize, bar: usize) -> Option<f64> {
    let section = song.sections.get(section)?;
    let at = section.bars.get(bar)?;
    Some(at.mul_add(section.end - section.start, section.start))
}

/// A section's name as the bar writes it: the chart's short form of its
/// kind (chord-chart's `SectionType::abbreviation`: "VS", "CH", "BR",
/// "OUT"), its number kept, any pre-section just "PRE". "Chorus 1" is
/// "CH 1", "PreCh" and "Pre-Chorus 2" are "PRE" and "PRE 2". A name the bar
/// doesn't know (a section its author named) stays as it is.
pub fn short(name: &str) -> String {
    let name = name.trim();
    let (kind, number) = match name.rsplit_once(' ') {
        Some((kind, number)) if number.chars().all(|c| c.is_ascii_digit() || c.is_ascii_uppercase()) && number.len() <= 2 => {
            (kind, Some(number))
        }
        _ => (name, None),
    };
    let plain: String = kind
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_lowercase();
    let short = match plain.as_str() {
        "verse" | "vs" | "vers" => "VS",
        "chorus" | "ch" | "chor" => "CH",
        "bridge" | "br" => "BR",
        "intro" | "in" => "IN",
        "outro" | "out" => "OUT",
        "instrumental" | "inst" => "INST",
        "solo" => "SOLO",
        "interlude" | "int" => "INT",
        "breakdown" | "bd" => "BD",
        "vamp" => "VMP",
        "refrain" | "ref" => "REF",
        "tag" => "TAG",
        "turnaround" | "turn" => "TURN",
        "transition" | "trans" => "TRANS",
        "ending" | "end" => "END",
        "hits" => "HITS",
        "countin" | "count" => "COUNT",
        "opening" | "open" => "OPEN",
        pre if pre.starts_with("pre") && !pre.starts_with("prelude") => "PRE",
        post if post.starts_with("post") => "POST",
        _ => return name.to_owned(),
    };
    number.map_or_else(|| short.to_owned(), |number| format!("{short} {number}"))
}

/// What a section's name says on a span `width` of a bar `bar_pixels` wide
/// (`width` 0 to 1): the whole name when it fits, else nothing, since an
/// illegible sliver of a name is noise (the heading and the span's hover
/// title name it). Old Studio's estimate (`transport-ui`
/// `SegmentedProgressBar`): 5.5 pixels a letter, 8 pixels of padding; a bar
/// not yet measured is its 1,200 pixels ([`BAR_PIXELS`]) unless its window
/// says how wide it'll be.
pub fn label(name: &str, width: f64, bar_pixels: f64) -> Option<&str> {
    const LETTER_PIXELS: f64 = 5.5;
    const PADDING_PIXELS: f64 = 8.0;
    let room = width.mul_add(bar_pixels, -PADDING_PIXELS);
    let needs = name.chars().count() as f64 * LETTER_PIXELS;
    (!name.is_empty() && needs <= room).then_some(name)
}

/// The bar's width a section's name is judged against before it's
/// measured: old Studio's 1,200 pixels.
pub const BAR_PIXELS: f64 = 1200.0;

/// How far `at` is from `from` to `to`, 0 to 1; 0 when they're the same.
fn fraction(at: f64, from: f64, to: f64) -> f64 {
    let span = to - from;
    if span <= 0.0 || !at.is_finite() {
        return 0.0;
    }
    ((at - from) / span).clamp(0.0, 1.0)
}

/// Where each bar starts between `start` and `end`, as fractions of it.
fn bars(tempo: &TempoMap, start: f64, end: f64) -> Vec<f64> {
    let length = end - start;
    if length <= SAME_TIME {
        return Vec::new();
    }
    let mut starts = vec![0.0];
    let mut bar = tempo.bar_at(Seconds(start)).bar;
    while starts.len() < MOST_BARS {
        bar += 1;
        let at = tempo
            .seconds_at_bar(BarPosition {
                bar,
                beat: 1,
                fraction: 0.0,
            })
            .0;
        if at >= end - SAME_TIME {
            break;
        }
        if at > start + SAME_TIME {
            starts.push((at - start) / length);
        }
    }
    starts
}

/// The opening tempo and meter, and each change of either inside the song.
fn cards(tempo: &TempoMap, start: f64, end: f64) -> Vec<Card> {
    let opening = Seconds(start.max(0.0));
    let (mut bpm, mut signature) = (tempo.tempo_at(opening), tempo.signature_at(opening));
    let mut cards = vec![
        Card {
            at: 0.0,
            label: bpm_label(bpm),
            kind: CardKind::Tempo,
        },
        Card {
            at: 0.0,
            label: meter_label(signature),
            kind: CardKind::Meter,
        },
    ];
    for point in tempo.points() {
        let at = fraction(point.at, start, end);
        if point.at <= start || point.at >= end || at <= AT_THE_START {
            continue;
        }
        if (point.bpm - bpm).abs() >= 0.5 {
            bpm = point.bpm;
            cards.push(Card {
                at,
                label: bpm_label(bpm),
                kind: CardKind::Tempo,
            });
        }
        if let Some(changed) = point.signature.filter(|changed| *changed != signature) {
            signature = changed;
            cards.push(Card {
                at,
                label: meter_label(signature),
                kind: CardKind::Meter,
            });
        }
    }
    cards
}

fn bpm_label(bpm: f64) -> String {
    format!("{bpm:.0} bpm")
}

fn meter_label(signature: tempo_map::TimeSignature) -> String {
    format!("{}/{}", signature.numerator, signature.denominator)
}

/// `0xRRGGBB` as CSS.
fn css_colour(colour: u32) -> String {
    format!("#{:06x}", colour & 0x00ff_ffff)
}

#[cfg(test)]
mod tests;
