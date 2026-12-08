//! The outside player's arrangement: where each song of the set sits on
//! it, so a position the outside clock says (beats from MIDI clock and
//! Song Position Pointer, seconds from timecode) is a song and a place in
//! it, or between songs, or not known.
//!
//! Read from the player's own file (an Ableton set: its locators and tempo
//! map), never typed. Each song may name a MIDI **note**: one long note per
//! song on a track of its own, held for the whole song (Live's "Chase MIDI
//! Notes" sounds it when play starts inside it). The note is the song's
//! identity. It's needed because a Song Position Pointer only reaches beat
//! [`POINTER_BEATS`]: past it, the beats heard are known only modulo that,
//! and the held note says which song, so which of those beats.
//!
//! The rule never guesses: when the beats and the note disagree, or the
//! beats could be in more than one place and no note says which, the place
//! is [`Place::Unknown`] and the lights hold.

use alloc::{string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// How far a Song Position Pointer reaches: 14 bits of sixteenths,
/// 16,384 of them, is 4,096 beats.
pub const POINTER_BEATS: f64 = 4_096.0;

/// A breakpoint of the outside arrangement's tempo: at `beats` (seconds
/// `seconds` from its start), `bpm` from here to the next.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TempoPoint {
    pub beats: f64,
    pub seconds: f64,
    pub bpm: f64,
}

/// A song of the set where the outside arrangement plays it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OutsideSong {
    /// The setlist entry that plays it.
    pub entry: u64,
    pub title: String,
    /// Where it starts and ends on the outside arrangement, in beats.
    pub start_beats: f64,
    pub end_beats: f64,
    /// Where its start is in the session that plays it, in seconds: the
    /// entry's part's start, or 0 for a session of its own.
    #[serde(default)]
    pub session_start: f64,
    /// The note that is held for the whole song, when the set has a note
    /// track.
    #[serde(default)]
    pub note: Option<u8>,
}

/// The outside arrangement: its tempo map and its songs, in order.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Arrangement {
    /// Breakpoints in order, the first at beat 0.
    pub tempo: Vec<TempoPoint>,
    pub songs: Vec<OutsideSong>,
    /// The outside player's output latency, ms
    /// ([`Link::follow_offset_ms`](crate::Link::follow_offset_ms)), kept
    /// with the table as the setlist's follow settings.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub follow_offset_ms: f64,
}

fn is_zero(ms: &f64) -> bool {
    *ms == 0.0
}

/// Where a position of the outside arrangement is.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "place", rename_all = "snake_case")]
pub enum Place {
    /// In a song: the entry, and where in its session.
    Song { entry: u64, seconds: f64 },
    /// Outside every song.
    Between,
    /// Not known, and why: the lights hold.
    Unknown { why: NotKnown },
}

/// Why a position can't be placed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NotKnown {
    /// The beats could be in more than one place (a pointer past
    /// [`POINTER_BEATS`]) and no note says which.
    PastThePointer,
    /// A note is held that no song has.
    NoSuchNote { note: u8 },
    /// The note held is a song the beats aren't in.
    NoteAndPositionDisagree { note: u8 },
    /// The set has a note track, no note is held, and every place the beats
    /// could be is inside a song.
    NoSongNote,
}

/// Why an arrangement can't be followed.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum ArrangementError {
    #[error("the tempo map needs a first breakpoint at beat 0, in order, every tempo above 0")]
    BadTempo,
    #[error("song `{title}` doesn't end after it starts")]
    Empty { title: String },
    #[error("song `{title}` is {beats} beats long: a pointer couldn't place it (it reaches {POINTER_BEATS})")]
    TooLong { title: String, beats: f64 },
    #[error("song `{title}` starts before the one before it ends")]
    Overlaps { title: String },
    #[error("note {note} names two songs")]
    NoteTwice { note: u8 },
}

impl Arrangement {
    /// Whether it can be followed: a tempo map from beat 0, songs in
    /// order, none overlapping, each shorter than a pointer reaches (so a
    /// song and the beats modulo [`POINTER_BEATS`] are one place), no note
    /// twice.
    pub fn check(&self) -> Result<(), ArrangementError> {
        let tempo_ok = self.tempo.first().is_some_and(|first| first.beats == 0.0 && first.seconds == 0.0)
            && self
                .tempo
                .iter()
                .all(|p| p.bpm > 0.0 && p.bpm.is_finite() && p.beats.is_finite() && p.seconds.is_finite())
            && self
                .tempo
                .windows(2)
                .all(|pair| pair[1].beats >= pair[0].beats && pair[1].seconds >= pair[0].seconds);
        if !tempo_ok {
            return Err(ArrangementError::BadTempo);
        }
        let mut before: Option<&OutsideSong> = None;
        for song in &self.songs {
            let title = || song.title.clone();
            if !(song.start_beats.is_finite() && song.end_beats.is_finite() && song.end_beats > song.start_beats) {
                return Err(ArrangementError::Empty { title: title() });
            }
            let beats = song.end_beats - song.start_beats;
            if beats >= POINTER_BEATS {
                return Err(ArrangementError::TooLong { title: title(), beats });
            }
            if before.is_some_and(|before| song.start_beats < before.end_beats) {
                return Err(ArrangementError::Overlaps { title: title() });
            }
            if let Some(note) = song.note
                && self.songs.iter().filter(|other| other.note == Some(note)).count() > 1
            {
                return Err(ArrangementError::NoteTwice { note });
            }
            before = Some(song);
        }
        Ok(())
    }

    /// The breakpoint in force at `beats`.
    fn point_at_beats(&self, beats: f64) -> TempoPoint {
        let first = TempoPoint {
            beats: 0.0,
            seconds: 0.0,
            bpm: 120.0,
        };
        self.tempo
            .iter()
            .rev()
            .find(|p| p.beats <= beats)
            .or(self.tempo.first())
            .copied()
            .unwrap_or(first)
    }

    /// Seconds from the arrangement's start to `beats`.
    pub fn seconds_at(&self, beats: f64) -> f64 {
        let point = self.point_at_beats(beats);
        point.seconds + (beats - point.beats) * 60.0 / point.bpm
    }

    /// Beats from the arrangement's start to `seconds`.
    pub fn beats_at(&self, seconds: f64) -> f64 {
        let first = TempoPoint {
            beats: 0.0,
            seconds: 0.0,
            bpm: 120.0,
        };
        let point = self
            .tempo
            .iter()
            .rev()
            .find(|p| p.seconds <= seconds)
            .or(self.tempo.first())
            .copied()
            .unwrap_or(first);
        point.beats + (seconds - point.seconds) * point.bpm / 60.0
    }

    /// Whether the set has a note track: some song names a note.
    pub fn has_notes(&self) -> bool {
        self.songs.iter().any(|song| song.note.is_some())
    }

    /// The set's beats at `seconds` of song `entry`'s session: where to send
    /// the outside player to be there (the other way from [`Self::place_beats`]).
    /// `None` for no such song.
    pub fn beats_in(&self, entry: u64, seconds: f64) -> Option<f64> {
        let song = self.songs.iter().find(|song| song.entry == entry)?;
        Some(self.beats_at(self.seconds_at(song.start_beats) + seconds - song.session_start))
    }

    /// The song after (`forward`) or before the one `beats` is in, in the
    /// set's order; between songs, the one after or before the place.
    pub fn song_beside(&self, beats: f64, forward: bool) -> Option<&OutsideSong> {
        let here = self.song_at(beats).map_or(beats, |song| song.start_beats);
        let songs = self.songs.iter();
        if forward {
            songs
                .filter(|song| song.start_beats > here)
                .min_by(|a, b| a.start_beats.total_cmp(&b.start_beats))
        } else {
            songs
                .filter(|song| song.start_beats < here)
                .max_by(|a, b| a.start_beats.total_cmp(&b.start_beats))
        }
    }

    fn song_at(&self, beats: f64) -> Option<&OutsideSong> {
        self.songs.iter().find(|song| beats >= song.start_beats && beats < song.end_beats)
    }

    fn in_song(&self, song: &OutsideSong, beats: f64) -> Place {
        let seconds = song.session_start + self.seconds_at(beats) - self.seconds_at(song.start_beats);
        Place::Song {
            entry: song.entry,
            seconds,
        }
    }

    /// Where `beats` heard is, with `note` held. `wrapped`: the beats came
    /// from a Song Position Pointer, so are known only modulo
    /// [`POINTER_BEATS`] (from a Start, they're exact).
    pub fn place_beats(&self, beats: f64, note: Option<u8>, wrapped: bool) -> Place {
        let end = self.songs.iter().map(|song| song.end_beats).fold(0.0, f64::max);
        let mut candidates: Vec<f64> = Vec::new();
        if wrapped {
            let mut at = beats % POINTER_BEATS;
            while at < end.max(POINTER_BEATS) {
                candidates.push(at);
                at += POINTER_BEATS;
            }
        } else {
            candidates.push(beats);
        }
        if self.has_notes() {
            return match note {
                Some(note) => match self.songs.iter().find(|song| song.note == Some(note)) {
                    None => Place::Unknown {
                        why: NotKnown::NoSuchNote { note },
                    },
                    Some(song) => match candidates.iter().find(|at| **at >= song.start_beats && **at < song.end_beats) {
                        Some(at) => self.in_song(song, *at),
                        None => Place::Unknown {
                            why: NotKnown::NoteAndPositionDisagree { note },
                        },
                    },
                },
                // No note: the note track says no song plays. Between, unless
                // every place the beats could be is inside a song.
                None if candidates.iter().all(|at| self.song_at(*at).is_some()) => Place::Unknown { why: NotKnown::NoSongNote },
                None => Place::Between,
            };
        }
        match candidates.as_slice() {
            [at] => self.song_at(*at).map_or(Place::Between, |song| self.in_song(song, *at)),
            _ => Place::Unknown {
                why: NotKnown::PastThePointer,
            },
        }
    }

    /// Where `seconds` of the arrangement (timecode, offset taken off) is,
    /// with `note` held: timecode is never wrapped.
    pub fn place_seconds(&self, seconds: f64, note: Option<u8>) -> Place {
        self.place_beats(self.beats_at(seconds), note, false)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use alloc::{string::ToString, vec};

    use super::*;

    /// 120 bpm for 100 beats, then 60: beat 100 is 50 s.
    fn tempo() -> Vec<TempoPoint> {
        vec![
            TempoPoint {
                beats: 0.0,
                seconds: 0.0,
                bpm: 120.0,
            },
            TempoPoint {
                beats: 100.0,
                seconds: 50.0,
                bpm: 60.0,
            },
        ]
    }

    fn song(entry: u64, start_beats: f64, end_beats: f64, note: Option<u8>) -> OutsideSong {
        OutsideSong {
            entry,
            title: entry.to_string(),
            start_beats,
            end_beats,
            session_start: 0.0,
            note,
        }
    }

    /// Three songs, the last past where a pointer reaches.
    fn set(notes: bool) -> Arrangement {
        let note = |n| notes.then_some(n);
        Arrangement {
            tempo: tempo(),
            songs: vec![
                song(1, 8.0, 200.0, note(60)),
                song(2, 300.0, 600.0, note(61)),
                song(3, 4_200.0, 4_500.0, note(62)),
            ],
            ..Arrangement::default()
        }
    }

    #[test]
    fn beats_and_seconds_follow_the_tempo_map() {
        let set = set(false);
        assert_eq!(set.seconds_at(100.0), 50.0);
        assert_eq!(set.seconds_at(160.0), 110.0, "60 bpm after beat 100");
        assert_eq!(set.beats_at(110.0), 160.0);
        assert_eq!(set.beats_at(25.0), 50.0);
    }

    #[test]
    fn a_song_s_seconds_are_the_set_s_beats_and_back() {
        let set = set(false);
        // Song 2 starts at beat 300 (60 bpm there): 10 s in is beat 310.
        assert_eq!(set.beats_in(2, 10.0), Some(310.0));
        assert_eq!(set.place_beats(310.0, None, false), Place::Song { entry: 2, seconds: 10.0 });
        // Song 1 from beat 8 (4 s): 56 s in is 60 s, past the change at beat
        // 100 (50 s), 10 beats at 60 bpm.
        assert_eq!(set.beats_in(1, 56.0), Some(110.0));
        let parted = Arrangement {
            songs: vec![OutsideSong {
                session_start: 1_000.0,
                ..song(1, 8.0, 200.0, None)
            }],
            ..set.clone()
        };
        assert_eq!(parted.beats_in(1, 1_016.0), Some(40.0), "a part of a longer session");
        assert_eq!(set.beats_in(9, 0.0), None);
    }

    #[test]
    fn the_song_beside_a_place() {
        let set = set(false);
        let entry = |song: Option<&OutsideSong>| song.map(|song| song.entry);
        assert_eq!(entry(set.song_beside(310.0, true)), Some(3), "from inside song 2");
        assert_eq!(entry(set.song_beside(310.0, false)), Some(1));
        assert_eq!(entry(set.song_beside(250.0, true)), Some(2), "between songs");
        assert_eq!(entry(set.song_beside(250.0, false)), Some(1));
        assert_eq!(entry(set.song_beside(4_300.0, true)), None, "after the last");
        assert_eq!(entry(set.song_beside(20.0, false)), None, "before the first");
    }

    #[test]
    fn a_position_is_a_song_and_its_place_or_between() {
        let set = Arrangement {
            songs: vec![song(1, 8.0, 200.0, None), song(2, 300.0, 600.0, None)],
            ..set(false)
        };
        // Beat 40 is 20 s; the song starts at beat 8, 4 s.
        assert_eq!(set.place_beats(40.0, None, true), Place::Song { entry: 1, seconds: 16.0 });
        assert_eq!(set.place_beats(250.0, None, true), Place::Between);
        let parted = Arrangement {
            songs: vec![OutsideSong {
                session_start: 1_000.0,
                ..song(1, 8.0, 200.0, None)
            }],
            ..set.clone()
        };
        assert_eq!(
            parted.place_seconds(20.0, None),
            Place::Song {
                entry: 1,
                seconds: 1_016.0
            },
            "a part of a longer session"
        );
    }

    #[test]
    fn past_the_pointer_without_a_note_is_not_known() {
        let set = set(false);
        // A pointer of beat 104 could be beat 104 or 4,200 + 104 - 4,096 = beat 4,200 + 8.
        assert_eq!(
            set.place_beats(104.0, None, true),
            Place::Unknown {
                why: NotKnown::PastThePointer
            }
        );
        assert!(
            matches!(set.place_beats(104.0, None, false), Place::Song { entry: 1, .. }),
            "from a Start the beats are exact"
        );
        assert!(
            matches!(set.place_seconds(set.seconds_at(4_300.0), None), Place::Song { entry: 3, .. }),
            "timecode isn't wrapped"
        );
    }

    #[test]
    fn the_note_says_which_song_and_so_which_beats() {
        let set = set(true);
        // Pointer 204 (wrapped from 4,300): song 3's note places it at 4,300.
        let Place::Song { entry, seconds } = set.place_beats(204.0, Some(62), true) else {
            panic!()
        };
        assert_eq!((entry, seconds), (3, set.seconds_at(4_300.0) - set.seconds_at(4_200.0)));
        assert!(matches!(set.place_beats(150.0, Some(60), true), Place::Song { entry: 1, .. }));
        assert_eq!(
            set.place_beats(150.0, Some(61), true),
            Place::Unknown {
                why: NotKnown::NoteAndPositionDisagree { note: 61 }
            }
        );
        assert_eq!(
            set.place_beats(150.0, Some(70), true),
            Place::Unknown {
                why: NotKnown::NoSuchNote { note: 70 }
            }
        );
        assert_eq!(
            set.place_beats(4.0, None, true),
            Place::Between,
            "no note, outside every song wherever it wraps to (4, 4,100)"
        );
        assert_eq!(
            set.place_beats(250.0, None, true),
            Place::Between,
            "250 or 4,346 (inside song 3): the note track says no song, and 250 is no song's"
        );
        assert_eq!(set.place_beats(150.0, None, true), Place::Unknown { why: NotKnown::NoSongNote });
    }

    #[test]
    fn a_set_that_can_t_be_followed_is_refused() {
        assert_eq!(set(true).check(), Ok(()));
        let long = Arrangement {
            songs: vec![song(1, 0.0, 4_096.0, None)],
            ..set(false)
        };
        assert!(matches!(long.check(), Err(ArrangementError::TooLong { .. })));
        let twice = Arrangement {
            songs: vec![song(1, 0.0, 10.0, Some(5)), song(2, 20.0, 30.0, Some(5))],
            ..set(false)
        };
        assert_eq!(twice.check(), Err(ArrangementError::NoteTwice { note: 5 }));
        let overlapping = Arrangement {
            songs: vec![song(1, 0.0, 10.0, None), song(2, 5.0, 30.0, None)],
            ..set(false)
        };
        assert!(matches!(overlapping.check(), Err(ArrangementError::Overlaps { .. })));
        let no_tempo = Arrangement {
            tempo: vec![],
            ..set(false)
        };
        assert_eq!(no_tempo.check(), Err(ArrangementError::BadTempo));
    }
}
