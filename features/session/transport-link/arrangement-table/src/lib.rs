//! The table following needs, read from the outside player's own file: an
//! Ableton set kept as one long arrangement (the whole show), and the
//! setlist that plays it, into a [`transport_link::Arrangement`].
//!
//! - The songs: `ableton::setlist::songs` (a locator naming each song where
//!   it starts, `SONG END` where it ends), each matched to the setlist's
//!   song entry that plays it: by its part's start (a show kept as one
//!   session, so the session's seconds are the set's), else by its title.
//!   A song or entry matched to nothing is reported, not guessed.
//! - The tempo map: a breakpoint at every tempo change of the set, its
//!   seconds through `ableton::tempo::TempoMap` (ramps included); inside a
//!   ramp, breakpoints every [`RAMP_STEP_BEATS`].
//! - The song notes, when the set has a note track (a MIDI track of that
//!   name holding one long note per song): each song's note is the first
//!   enabled note starting inside it.

use ableton::{AbletonLiveSet, tempo::TempoMap};
use setlist::{EntryId, Piece, Setlist};
use transport_link::{Arrangement, ArrangementError, OutsideSong, TempoPoint};

/// Inside a tempo ramp, a breakpoint this often, in beats: the tempo map
/// is linear in seconds between breakpoints.
pub const RAMP_STEP_BEATS: f64 = 0.125;

/// A part's start and a song's start this close, in seconds, are one place.
const SAME_PLACE_SECONDS: f64 = 0.01;

/// The table, and what couldn't be matched.
#[derive(Debug, Clone, PartialEq)]
pub struct Derived {
    pub arrangement: Arrangement,
    /// Songs of the set no entry of the setlist plays, by name.
    pub songs_unmatched: Vec<String>,
    /// Song entries of the setlist no song of the set is, with their title.
    pub entries_unmatched: Vec<(EntryId, String)>,
}

/// The words of the numbers a title may spell either way, 0 to 20.
const NUMBERS: [&str; 21] = [
    "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen", "fourteen", "fifteen",
    "sixteen", "seventeen", "eighteen", "nineteen", "twenty",
];

/// Letters and digits, lower case, a number 0 to 20 as its word ("7 Nation
/// Army" and "Seven Nation Army" are one): what two titles are compared by.
fn plain(title: &str) -> String {
    let mut out = String::new();
    let mut digits = String::new();
    let flush = |digits: &mut String, out: &mut String| {
        match digits.parse::<usize>().ok().and_then(|n| NUMBERS.get(n)) {
            Some(word) => out.push_str(word),
            None => out.push_str(digits),
        }
        digits.clear();
    };
    for c in title.chars().filter(char::is_ascii_alphanumeric) {
        if c.is_ascii_digit() {
            digits.push(c);
        } else {
            flush(&mut digits, &mut out);
            out.extend(c.to_lowercase());
        }
    }
    flush(&mut digits, &mut out);
    out
}

/// Whether two titles name one song: the same, or one inside the other
/// ("Know Me" and "Know Me (Extended)").
fn same_title(a: &str, b: &str) -> bool {
    let (a, b) = (plain(a), plain(b));
    !a.is_empty() && !b.is_empty() && (a == b || a.contains(&b) || b.contains(&a))
}

/// The breakpoints of `set`'s tempo map.
fn tempo_points(set: &AbletonLiveSet) -> Vec<TempoPoint> {
    let map = TempoMap::of(set);
    let mut beats: Vec<f64> = set.tempo_automation.iter().map(|p| p.time).filter(|t| *t > 0.0).collect();
    beats.push(0.0);
    beats.sort_by(f64::total_cmp);
    beats.dedup();
    let mut points: Vec<TempoPoint> = Vec::new();
    for (n, at) in beats.iter().enumerate() {
        let next = beats.get(n + 1).copied();
        // The tempo just after the breakpoint (a step's new value).
        let bpm = map.bpm_at(*at + 1e-9);
        let ramp = next.is_some_and(|next| (map.bpm_at(next - 1e-9) - bpm).abs() > 1e-6);
        points.push(TempoPoint { beats: *at, seconds: map.seconds_at(*at), bpm });
        if let (true, Some(next)) = (ramp, next) {
            let mut b = *at + RAMP_STEP_BEATS;
            while b < next - 1e-9 {
                points.push(TempoPoint { beats: b, seconds: map.seconds_at(b), bpm: map.bpm_at(b) });
                b += RAMP_STEP_BEATS;
            }
        }
    }
    // Each breakpoint's tempo is what reaches the next one's seconds.
    for n in 0..points.len().saturating_sub(1) {
        let (here, next) = (points[n], points[n + 1]);
        if next.beats > here.beats && next.seconds > here.seconds {
            points[n].bpm = 60.0 * (next.beats - here.beats) / (next.seconds - here.seconds);
        }
    }
    points
}

/// The song note of each span, from the MIDI track named `track`.
fn notes(set: &AbletonLiveSet, track: &str) -> Vec<(f64, u8)> {
    let mut found = Vec::new();
    for midi in set.midi_tracks.iter().filter(|t| t.common.effective_name.trim() == track.trim()) {
        for clip in &midi.arrangement_clips {
            for key in &clip.key_tracks {
                for note in key.notes.iter().filter(|n| n.is_enabled) {
                    found.push((clip.common.time + note.time, key.midi_key));
                }
            }
        }
    }
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found
}

/// The table of `set` played by `setlist`, the song notes read from the
/// MIDI track named `note_track` when given. Refused when it can't be
/// followed ([`Arrangement::check`]).
pub fn derive(set: &AbletonLiveSet, setlist: &Setlist, note_track: Option<&str>) -> Result<Derived, ArrangementError> {
    let tempo = tempo_points(set);
    let notes = note_track.map(|track| notes(set, track)).unwrap_or_default();
    let mut entries: Vec<(EntryId, String, Option<f64>)> = setlist
        .entries
        .iter()
        .filter_map(|entry| match &entry.piece {
            Piece::Song { title, part, .. } => Some((entry.id, title.clone(), part.map(|part| part.start))),
            Piece::Section { .. } | Piece::Item { .. } => None,
        })
        .collect();
    let mut songs = Vec::new();
    let mut songs_unmatched = Vec::new();
    for song in ableton::setlist::songs(set) {
        let by_place = entries.iter().position(|(_, _, start)| start.is_some_and(|start| (start - song.start_seconds).abs() < SAME_PLACE_SECONDS));
        let by_title = || entries.iter().position(|(_, title, _)| same_title(title, &song.name));
        let Some(at) = by_place.or_else(by_title) else {
            songs_unmatched.push(song.name.clone());
            continue;
        };
        let (entry, title, start) = entries.remove(at);
        let note = notes.iter().find(|(beats, _)| *beats >= song.start_beats && *beats < song.end_beats).map(|(_, key)| *key);
        songs.push(OutsideSong {
            entry: entry.0,
            title,
            start_beats: song.start_beats,
            end_beats: song.end_beats,
            session_start: start.unwrap_or(0.0),
            note,
        });
    }
    let arrangement = Arrangement { tempo, songs, follow_offset_ms: 0.0 };
    arrangement.check()?;
    Ok(Derived {
        arrangement,
        songs_unmatched,
        entries_unmatched: entries.into_iter().map(|(entry, title, _)| (entry, title)).collect(),
    })
}

#[cfg(test)]
mod tests;
