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
//! - Where each song's start lands in its own session (`session_start`):
//!   a part's start for a show kept as one session; else from the audio
//!   both share (a file that is a clip of the song in the set and an item
//!   of its session: the median over the files); else the session's
//!   SONGSTART marker, Live's song locator being bar 1. A song whose
//!   count-in sits before the session's 0 s has a negative start.

use ableton::{AbletonLiveSet, tempo::TempoMap};
use setlist::{EntryId, Piece, Setlist};
use transport_link::{Arrangement, ArrangementError, OutsideSong, TempoPoint};

/// Inside a tempo ramp, a breakpoint this often, in beats: the tempo map
/// is linear in seconds between breakpoints.
pub const RAMP_STEP_BEATS: f64 = 0.125;

/// A part's start and a song's start this close, in seconds, are one place.
const SAME_PLACE_SECONDS: f64 = 0.01;

/// A file and seconds this close name one place in it.
const SAME_AUDIO_SECONDS: f64 = 0.001;

/// One audio item of a song's own session, as far as placing it needs.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionAudio {
    /// The file's name (no folder): what a clip of the set is matched by.
    pub file: String,
    /// Where it starts in the session, seconds.
    pub position: f64,
    /// How far into the file it starts, seconds.
    pub offset: f64,
    /// How fast it plays its file.
    pub rate: f64,
}

/// What a song's own session says about where its song starts.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SessionView {
    pub items: Vec<SessionAudio>,
    /// Its SONGSTART marker, seconds.
    pub song_start: Option<f64>,
}

/// How a song's `session_start` was found.
#[derive(Debug, Clone, PartialEq)]
pub enum StartFrom {
    /// The part of the show the entry plays.
    Part,
    /// The audio set and session share: the median over `files` files,
    /// and the ones more than a millisecond from it, with how far.
    Audio { files: usize, disagree: Vec<(String, f64)> },
    /// The session's SONGSTART marker.
    SongStart,
    /// Nothing to find it by: 0.
    Unknown,
}

/// The table, and what couldn't be matched.
#[derive(Debug, Clone, PartialEq)]
pub struct Derived {
    pub arrangement: Arrangement,
    /// Songs of the set no entry of the setlist plays, by name.
    pub songs_unmatched: Vec<String>,
    /// Song entries of the setlist no song of the set is, with their title.
    pub entries_unmatched: Vec<(EntryId, String)>,
    /// How each song's `session_start` was found, in the table's order.
    pub starts: Vec<(EntryId, StartFrom)>,
}

/// An audio clip of the set, placed: its file, where it starts on the
/// arrangement (beats) and how far into its file, seconds.
struct SetAudio {
    file: String,
    beats: f64,
    offset: f64,
}

fn file_name(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or(path).to_owned()
}

/// Every audio clip of the set's arrangement, where it starts playing its file.
fn set_audio(set: &AbletonLiveSet, map: &TempoMap) -> Vec<SetAudio> {
    let mut found = Vec::new();
    for clip in set
        .audio_tracks
        .iter()
        .flat_map(|track| &track.arrangement_clips)
        .filter(|clip| !clip.common.disabled)
    {
        let Some(sample) = &clip.sample_ref else { continue };
        let Some(file) = sample
            .path
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .or_else(|| sample.relative_path.clone())
            .or_else(|| sample.name.clone())
        else {
            continue;
        };
        // As the import reads it (daw-convert-ableton): a warped clip's file
        // through its warp markers, an unwarped one's in seconds.
        let lead = (clip.common.current_start - clip.common.time).max(0.0);
        let beats = clip.common.current_end - clip.common.current_start;
        let loops = clip.common.loop_settings.as_ref();
        let warped = clip.is_warped.then(|| {
            let content = loops.map_or(0.0, |l| l.loop_start + if l.loop_on { l.start_relative } else { 0.0 }) + lead;
            ableton::tempo::warp_pins(map, &clip.warp_markers, clip.common.time, content, beats)
                .and_then(|pins| pins.first().map(|pin| pin.1))
        });
        let offset = warped
            .flatten()
            .unwrap_or_else(|| loops.map_or(0.0, |l| l.loop_start) + lead * 60.0 / map.bpm_at(clip.common.time));
        found.push(SetAudio {
            file: file_name(&file),
            beats: clip.common.current_start,
            offset,
        });
    }
    found
}

/// Where the song from `start_beats` to `end_beats` starts in `session`, by
/// the audio both play: per file, the item and clip starting nearest one
/// place in it; the median over the files, and the files off it.
fn start_by_audio(
    table: &Arrangement,
    clips: &[SetAudio],
    start_beats: f64,
    end_beats: f64,
    session: &SessionView,
) -> Option<(f64, StartFrom)> {
    let song_seconds = table.seconds_at(start_beats);
    let mut by_file: Vec<(String, f64, f64)> = Vec::new();
    for item in session.items.iter().filter(|item| item.rate > 0.0) {
        for clip in clips
            .iter()
            .filter(|clip| clip.file == item.file && clip.beats >= start_beats - 1e-6 && clip.beats < end_beats)
        {
            let gap = (item.offset - clip.offset).abs();
            let at = item.offset.max(clip.offset);
            let in_session = item.position + (at - item.offset) / item.rate;
            let in_set = table.seconds_at(clip.beats) + (at - clip.offset);
            let start = in_session - (in_set - song_seconds);
            match by_file.iter_mut().find(|(file, ..)| *file == item.file) {
                Some(best) if best.2 <= gap => {}
                Some(best) => *best = (item.file.clone(), start, gap),
                None => by_file.push((item.file.clone(), start, gap)),
            }
        }
    }
    if by_file.is_empty() {
        return None;
    }
    let mut starts: Vec<f64> = by_file.iter().map(|(_, start, _)| *start).collect();
    starts.sort_by(f64::total_cmp);
    let median = if starts.len() % 2 == 1 {
        starts[starts.len() / 2]
    } else {
        (starts[starts.len() / 2 - 1] + starts[starts.len() / 2]) / 2.0
    };
    let disagree = by_file
        .iter()
        .filter(|(_, start, _)| (start - median).abs() > SAME_AUDIO_SECONDS)
        .map(|(file, start, _)| (file.clone(), start - median))
        .collect();
    Some((
        median,
        StartFrom::Audio {
            files: by_file.len(),
            disagree,
        },
    ))
}

/// The words of the numbers a title may spell either way, 0 to 20.
const NUMBERS: [&str; 21] = [
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
    "twenty",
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
        points.push(TempoPoint {
            beats: *at,
            seconds: map.seconds_at(*at),
            bpm,
        });
        if let (true, Some(next)) = (ramp, next) {
            let mut b = *at + RAMP_STEP_BEATS;
            while b < next - 1e-9 {
                points.push(TempoPoint {
                    beats: b,
                    seconds: map.seconds_at(b),
                    bpm: map.bpm_at(b),
                });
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
    derive_with(set, setlist, note_track, &|_| None)
}

/// [`derive`], each song's start in its own session found from that
/// session (`session` of its entry, when it has one): see the module docs.
pub fn derive_with(
    set: &AbletonLiveSet,
    setlist: &Setlist,
    note_track: Option<&str>,
    session: &dyn Fn(EntryId) -> Option<SessionView>,
) -> Result<Derived, ArrangementError> {
    let tempo = tempo_points(set);
    let map = TempoMap::of(set);
    let clips = set_audio(set, &map);
    let timing = Arrangement {
        tempo: tempo.clone(),
        songs: Vec::new(),
        follow_offset_ms: 0.0,
    };
    let mut starts = Vec::new();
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
        let by_place = entries
            .iter()
            .position(|(_, _, start)| start.is_some_and(|start| (start - song.start_seconds).abs() < SAME_PLACE_SECONDS));
        let by_title = || entries.iter().position(|(_, title, _)| same_title(title, &song.name));
        let Some(at) = by_place.or_else(by_title) else {
            songs_unmatched.push(song.name.clone());
            continue;
        };
        let (entry, title, start) = entries.remove(at);
        let note = notes
            .iter()
            .find(|(beats, _)| *beats >= song.start_beats && *beats < song.end_beats)
            .map(|(_, key)| *key);
        let (session_start, from) = match start {
            Some(start) => (start, StartFrom::Part),
            None => {
                let view = session(entry);
                let by_audio = view
                    .as_ref()
                    .and_then(|view| start_by_audio(&timing, &clips, song.start_beats, song.end_beats, view));
                let by_marker = || view.as_ref().and_then(|view| view.song_start).map(|at| (at, StartFrom::SongStart));
                by_audio.or_else(by_marker).unwrap_or((0.0, StartFrom::Unknown))
            }
        };
        starts.push((entry, from));
        songs.push(OutsideSong {
            entry: entry.0,
            title,
            start_beats: song.start_beats,
            end_beats: song.end_beats,
            session_start,
            note,
        });
    }
    let arrangement = Arrangement {
        tempo,
        songs,
        follow_offset_ms: 0.0,
    };
    arrangement.check()?;
    Ok(Derived {
        arrangement,
        songs_unmatched,
        entries_unmatched: entries.into_iter().map(|(entry, title, _)| (entry, title)).collect(),
        starts,
    })
}

#[cfg(test)]
mod tests;
