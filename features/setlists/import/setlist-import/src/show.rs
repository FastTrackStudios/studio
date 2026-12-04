//! A show kept as one session, every song of it a stretch (old Studio's
//! songs of one project, each between its markers): where each song of a
//! setlist is in it. A song starts at the marker named for it and ends at
//! the next `SONG END` after that (else where the next song's marker is,
//! else the session's end).
//!
//! Names are matched as a person reads them: case and punctuation aside,
//! numbers as words (`7 Nation Army` is `Seven Nation Army`), a title's
//! `(Live)` or `(Extended)` aside, and a marker that is the end of the
//! title (`Cinematic Intro` for `DTLA Cinematic Intro`).
//!
//! A song of the show with a session of its own besides (a light show made
//! by `show-import`) is laid into the show where its part starts
//! ([`lay_in`]): the show stays one session.
//!
//! A show's sections are its section cards ([`cards`]), as old Studio read
//! them from the Live set (`adapters/ableton/src/setlist.rs` at
//! `6985ad98f`: AbleSet's cards, the clips on the track whose name starts
//! with `SECTION`, a song's those that start inside it): the REAPER project
//! made of the set keeps them as named, empty items on that track, which
//! the session keeps unnamed. They're made the show's section regions
//! ([`with_cards`]); a song laid in brings its own instead.

use marker::{MarkId, Marks};
use project::{Parts, ProjectState};
use setlist::Part;
use time::{Beats, Seconds};

/// The markers that end a song.
const SONG_END: &[&str] = &["song end", "songend"];

/// Where `title` is in `project`, if a marker names it.
pub fn part_of(project: &ProjectState, title: &str) -> Option<Part> {
    let mut markers: Vec<(&str, f64)> = project.marks.markers().iter().map(|m| (m.name.as_str(), m.at)).collect();
    markers.sort_by(|a, b| a.1.total_cmp(&b.1));
    let wanted = words(title);
    let bare = words(without_parenthesis(title));
    let (at, &(_, start)) = markers.iter().enumerate().find(|(_, (name, _))| {
        let name = words(name);
        !name.is_empty() && (name == wanted || name == bare || bare.ends_with(&format!(" {name}")))
    })?;
    let end = markers[at + 1..]
        .iter()
        .find(|(name, _)| SONG_END.contains(&name.trim().to_lowercase().as_str()) || is_a_song(name))
        .map(|(_, at)| *at)
        .or_else(|| project.items.all().iter().map(|item| item.position + item.length).reduce(f64::max))?;
    let part = Part { start, end };
    part.is_valid().then_some(part)
}

/// Not a song's own marker: the show's tempo and cue marks (`>`), the
/// song's markers (`=START`, `COUNT-IN`).
fn is_a_song(name: &str) -> bool {
    let name = name.trim();
    name.len() > 2 && name.chars().any(char::is_alphabetic) && !name.starts_with('=') && name.to_uppercase() != name
}

fn without_parenthesis(title: &str) -> &str {
    title.split_once('(').map_or(title, |(before, _)| before)
}

/// A name as words: lower case, letters and digits, numbers spelled.
fn words(name: &str) -> String {
    let cleaned: String = name.chars().map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { ' ' }).collect();
    cleaned
        .split_whitespace()
        .map(|word| match word {
            "1" => "one",
            "2" => "two",
            "3" => "three",
            "4" => "four",
            "5" => "five",
            "6" => "six",
            "7" => "seven",
            "8" => "eight",
            "9" => "nine",
            "10" => "ten",
            other => other,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A section card: its stretch of the show, seconds, and its name.
#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    pub start: f64,
    pub end: f64,
    pub name: String,
}

/// The show's section cards in `text` (its `.rpp`): the named items on
/// every track whose name starts with `SECTION`, in time order. None when
/// the text doesn't read.
#[must_use]
pub fn cards(text: &str) -> Vec<Card> {
    let Ok(file) = rpp::parse_project_text(text) else { return Vec::new() };
    let mut cards: Vec<Card> = file
        .tracks
        .iter()
        .filter(|track| track.name.trim().to_ascii_uppercase().starts_with("SECTION"))
        .flat_map(|track| &track.items)
        .filter(|item| !item.name.trim().is_empty() && item.length > 0.0)
        .map(|item| Card { start: item.position, end: item.position + item.length, name: item.name.trim().to_owned() })
        .collect();
    cards.sort_by(|a, b| a.start.total_cmp(&b.start));
    cards
}

/// `project` with `cards` as its section regions (on no lane, as a REAPER
/// project's are), after the regions it has; and how many.
#[must_use]
pub fn with_cards(project: &ProjectState, cards: &[Card]) -> (ProjectState, usize) {
    if cards.is_empty() {
        return (project.clone(), 0);
    }
    let next = project.marks.markers().iter().map(|m| m.id.0).chain(project.marks.regions().iter().map(|r| r.id.0)).max().unwrap_or(0);
    let regions = cards.iter().enumerate().map(|(n, card)| marker::Region::new(MarkId(next + 1 + n as u64), card.start, card.end, card.name.clone()));
    let mut parts = Parts::from(project.clone());
    parts.marks = Marks::from_parts(project.marks.markers().to_vec(), project.marks.regions().iter().cloned().chain(regions), project.marks.lanes().to_vec());
    (ProjectState::from(parts), cards.len())
}

/// What the show's `.rpp` (`text`) holds for its tracks' look, in words:
/// colours set by hand (`PEAKCOL` with REAPER's custom-colour flag, the
/// only ones old Studio read: `project_loader.rs` `custom_color`), item
/// colours, folders opened and closed (`ISBUS`), heights (`TRACKHEIGHT`)
/// and tracks hidden from the track list (`SHOWINMIX`). For the import
/// report: what the session keeps of them and what it can't.
#[must_use]
pub fn track_look_notes(text: &str) -> Vec<String> {
    let Ok(file) = rpp::parse_project_text(text) else { return Vec::new() };
    const CUSTOM: i32 = 0x0100_0000;
    let tracks = &file.tracks;
    let own_colour = tracks.iter().filter(|t| t.peak_color.is_some_and(|c| c & CUSTOM != 0)).count();
    let default_colour = tracks.iter().filter(|t| t.peak_color.is_some_and(|c| c & CUSTOM == 0)).count();
    let item_colours = tracks.iter().flat_map(|t| &t.items).filter(|i| i.color.is_some_and(|c| c & CUSTOM != 0)).count();
    let opened = tracks.iter().filter(|t| t.folder.as_ref().is_some_and(|f| f.indentation > 0)).count();
    let closed: i32 = tracks.iter().filter_map(|t| t.folder.as_ref()).filter(|f| f.indentation < 0).map(|f| -f.indentation).sum();
    let heights = tracks.iter().filter(|t| t.track_height.as_ref().is_some_and(|h| h.height > 0)).count();
    let hidden = tracks.iter().filter(|t| t.show_in_mixer.as_ref().is_some_and(|m| !m.show_in_track_list)).count();
    vec![
        format!("track colours: {own_colour} of {} set by hand; {default_colour} REAPER's default (PEAKCOL without the custom flag, which old Studio ignored too): every track coloured by its group", tracks.len()),
        format!("item colours: {item_colours} set (old Studio carried none)"),
        format!("folders: {opened} opened, {closed} closed{}", if opened as i32 > closed { " (folders never closed: the Live set's groups didn't survive its conversion; the template's folders instead)" } else { "" }),
        format!("track heights: {heights} set (the look's otherwise)"),
        format!("hidden from the track list: {hidden}"),
    ]
}

/// How far apart two tempo maps may put the same song beat before a song
/// laid by one would land off the show's audio, seconds.
pub const TEMPO_TOLERANCE: f64 = 0.010;

/// A song's session laid into a show: the show with it, and what it took.
#[derive(Debug, Clone)]
pub struct Laid {
    pub project: ProjectState,
    /// The song's tracks carried (named), and those left (they hold audio:
    /// the show plays its own).
    pub tracks: Vec<String>,
    pub left: Vec<String>,
    pub items: usize,
    pub regions: usize,
    pub markers: usize,
    /// The show's sections (its cards) in the song's stretch, which the
    /// song's own took the place of.
    pub replaced: usize,
    /// Whether the song's fixtures, patch and show library came with it.
    pub lighting: bool,
    /// The most the show's tempo map and the song's (moved to `at`) put a
    /// song beat apart, seconds.
    pub tempo_apart: f64,
}

/// Why a song couldn't be laid into a show.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum LayError {
    /// The two clocks disagree: the song's items would land off the show's audio.
    #[error("the show's tempo map and the song's put a beat {apart:.3} s apart (at most {TEMPO_TOLERANCE} s)")]
    Tempo { apart: f64 },
    /// The show has its own fixtures, patch or show library, not the song's.
    #[error("the show has lighting of its own ({0}), not the song's")]
    Lighting(&'static str),
}

/// `song` (a session of its own) laid into `show` from `at` seconds: its
/// tracks with no audio on them, in a folder as they were, each with its
/// items moved by `at`; its regions and markers moved by `at`; its
/// fixtures, patch and show library, when the show has none. The show's
/// tempo map is kept (its audio is placed by it): refused when the song's
/// own puts a beat more than [`TEMPO_TOLERANCE`] off it.
///
/// # Errors
///
/// [`LayError`]: the clocks disagree, or the show's lighting isn't the song's.
pub fn lay_in(show: &ProjectState, song: &ProjectState, at: f64) -> Result<Laid, LayError> {
    let tempo_apart = tempo_apart(show, song, at);
    if tempo_apart > TEMPO_TOLERANCE {
        return Err(LayError::Tempo { apart: tempo_apart });
    }
    let mut into = Parts::from(show.clone());
    let from = Parts::from(song.clone());
    let lighting = !(from.fixtures == Default::default() && from.patch == Default::default() && from.show == Default::default());
    if lighting {
        for (name, same, empty) in [
            ("fixtures", into.fixtures == from.fixtures, into.fixtures == Default::default()),
            ("patch", into.patch == from.patch, into.patch == Default::default()),
            ("show library", into.show == from.show, into.show == Default::default()),
        ] {
            if !same && !empty {
                return Err(LayError::Lighting(name));
            }
        }
        (into.fixtures, into.patch, into.show) = (from.fixtures.clone(), from.patch.clone(), from.show.clone());
    }
    let audio: Vec<track::TrackId> = from.items.iter().filter(|item| item.kind == "audio").map(|item| item.track).collect();
    let next_track = into.tracks.iter().map(|entry| entry.track.id.0).max().unwrap_or(0);
    let moved = |id: track::TrackId| track::TrackId(next_track + id.0);
    let (mut tracks, mut left) = (Vec::new(), Vec::new());
    for entry in &from.tracks {
        if audio.contains(&entry.track.id) {
            left.push(entry.track.name.clone());
            continue;
        }
        let mut entry = entry.clone();
        entry.track.id = moved(entry.track.id);
        entry.track.parent = entry.track.parent.map(moved);
        tracks.push(entry.track.name.clone());
        into.tracks.push(entry);
    }
    let next_item = into.items.iter().map(|item| item.id.0).max().unwrap_or(0);
    let mut items = 0;
    for item in from.items.iter().filter(|item| !audio.contains(&item.track)) {
        let mut item = item.clone();
        (item.id, item.track, item.position) = (item::ItemId(next_item + item.id.0), moved(item.track), item.position + at);
        into.items.push(item);
        items += 1;
    }
    // The song's own sections take its stretch: the show's (its cards) there go.
    let span_end = at + song.items.all().iter().map(|item| item.position + item.length).chain(song.marks.regions().iter().map(|r| r.end)).fold(0.0_f64, f64::max);
    let regions_kept: Vec<marker::Region> = into.marks.regions().iter().filter(|r| !(r.start >= at - 1e-6 && r.start < span_end - 1e-6)).cloned().collect();
    let replaced = into.marks.regions().len() - regions_kept.len();
    into.marks = Marks::from_parts(into.marks.markers().to_vec(), regions_kept, into.marks.lanes().to_vec());
    let next_mark = into.marks.markers().iter().map(|m| m.id.0).chain(into.marks.regions().iter().map(|r| r.id.0)).max().unwrap_or(0);
    let mark = |id: MarkId| MarkId(next_mark + id.0);
    let markers = from.marks.markers().iter().map(|m| marker::Marker { id: mark(m.id), at: m.at + at, ..m.clone() });
    let regions = from.marks.regions().iter().map(|r| marker::Region { id: mark(r.id), start: r.start + at, end: r.end + at, ..r.clone() });
    let (markers, regions): (Vec<_>, Vec<_>) = (markers.collect(), regions.collect());
    let (marker_count, region_count) = (markers.len(), regions.len());
    into.marks = Marks::from_parts(
        into.marks.markers().iter().cloned().chain(markers),
        into.marks.regions().iter().cloned().chain(regions),
        into.marks.lanes().to_vec(),
    );
    Ok(Laid { project: ProjectState::from(into), tracks, left, items, regions: region_count, markers: marker_count, lighting, tempo_apart, replaced })
}

/// The most `show`'s tempo map and `song`'s, moved to `at`, put one of the
/// song's beats apart, seconds: each whole beat, and its last item's end
/// (never past it: the show's next song has a clock of its own).
pub fn tempo_apart(show: &ProjectState, song: &ProjectState, at: f64) -> f64 {
    let end = song.items.all().iter().map(|item| item.position + item.length).fold(0.0_f64, f64::max);
    let last = song.tempo.beats_at(Seconds(end)).0;
    let first = show.tempo.beats_at(Seconds(at)).0;
    let apart_at = |beat: f64| (show.tempo.seconds_at(Beats(first + beat)).0 - (at + song.tempo.seconds_at(Beats(beat)).0)).abs();
    let mut beat = 0.0;
    let mut apart = apart_at(last);
    while beat < last {
        apart = apart.max(apart_at(beat));
        beat += 1.0;
    }
    apart
}
