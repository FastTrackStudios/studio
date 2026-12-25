//! Where a set is playing, for whoever follows it: a song's chart lighting
//! the bar playing, its lyrics the line sung, its progress bar the playhead.
//! It's the same whoever plays: the web's own audio engine, another device
//! holding Tracks (followed over the network), or nothing at all (the
//! clock alone, a set read along with no sound).
//!
//! - [`ShowPosition`]: a set's song, where in it, playing or not, and
//!   *when* that was, in the sender's clock: a position without its time is
//!   stale by the time it's drawn. [`ShowPosition::at`] projects it to now.
//! - [`ShowPlayer`]: whatever plays (or follows) the set, told actions and
//!   asked its position.
//! - [`ShowAction`]: what a transport does (play, pause, a song from a
//!   place, the guide on or off), and [`ShowPosition::apply`], its rule.
//!   A device that plays runs it and publishes what follows; a controller
//!   sends the action to the one that plays.
//!
//! Times are milliseconds in one clock (the player's, or the session's
//! shared clock once a follower has estimated its offset to it:
//! `transport-sync`), seconds into a song for positions.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use serde::{Deserialize, Serialize};

/// A song of a set, by its setlist and its entry (the setlist's own ids,
/// as text: a follower needn't hold the setlist's types to follow it).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SongOf {
    pub setlist: alloc::string::String,
    /// Which song of the set's songs, from 0.
    pub song: usize,
}

/// Where a set is, at an instant.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShowPosition {
    /// The song; none: nothing open.
    pub song: Option<SongOf>,
    /// Seconds into the song at `stamp`.
    pub seconds: f64,
    /// When `seconds` was true, ms in the clock positions are stamped in.
    pub stamp: f64,
    pub playing: bool,
    /// Playback speed: 1 is as recorded (a follower nudging toward the
    /// leader runs a fraction off it).
    #[serde(default = "one")]
    pub rate: f64,
    /// Listening with the guide (count-ins, cues).
    #[serde(default)]
    pub guide: bool,
}

fn one() -> f64 {
    1.0
}

impl Default for ShowPosition {
    fn default() -> ShowPosition {
        ShowPosition {
            song: None,
            seconds: 0.0,
            stamp: 0.0,
            playing: false,
            rate: 1.0,
            guide: false,
        }
    }
}

/// What a transport does to a set.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum ShowAction {
    /// Play `song` from `seconds`.
    PlayFrom {
        song: SongOf,
        seconds: f64,
    },
    /// Show `song` at `seconds`, stopped (open a song, or seek while stopped).
    Cue {
        song: SongOf,
        seconds: f64,
    },
    Play,
    Pause,
    /// Go to `seconds` in the song open, playing on if it was.
    Seek {
        seconds: f64,
    },
    Guide {
        on: bool,
    },
    /// The song ended (`length` seconds) and the set goes on to the next
    /// of its `songs` songs, playing from its start (roll-on); the last
    /// one stops at its end.
    Ended {
        length: f64,
        songs: usize,
        /// How long ago, seconds, when nobody looked till now (a phone's
        /// screen off): the next song is that far in.
        #[serde(default)]
        late: f64,
    },
}

/// Why an action was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
pub enum ShowError {
    #[error("no song is open")]
    NothingOpen,
    #[error("a position is never before a song's start")]
    BeforeTheStart,
}

impl ShowPosition {
    /// Seconds into the song at `now` (ms, the same clock as `stamp`):
    /// where it was, plus the time since while playing.
    pub fn at(&self, now: f64) -> f64 {
        match self.playing {
            true => self.seconds + ((now - self.stamp).max(0.0) / 1_000.0) * self.rate,
            false => self.seconds,
        }
    }

    /// The position after `action` at `now`, or why it's refused.
    ///
    /// # Errors
    ///
    /// Playing, pausing or seeking with no song open; a place before a
    /// song's start.
    pub fn apply(&self, action: &ShowAction, now: f64) -> Result<ShowPosition, ShowError> {
        let here = |seconds: f64, playing: bool| ShowPosition {
            seconds,
            stamp: now,
            playing,
            ..self.clone()
        };
        let place = |seconds: f64| {
            if seconds < 0.0 {
                Err(ShowError::BeforeTheStart)
            } else {
                Ok(seconds)
            }
        };
        let open = || self.song.as_ref().ok_or(ShowError::NothingOpen);
        match action {
            ShowAction::PlayFrom { song, seconds } => Ok(ShowPosition {
                song: Some(song.clone()),
                ..here(place(*seconds)?, true)
            }),
            ShowAction::Cue { song, seconds } => Ok(ShowPosition {
                song: Some(song.clone()),
                ..here(place(*seconds)?, false)
            }),
            ShowAction::Play => open().map(|_| here(self.at(now), true)),
            ShowAction::Pause => open().map(|_| here(self.at(now), false)),
            ShowAction::Seek { seconds } => {
                open()?;
                Ok(here(place(*seconds)?, self.playing))
            }
            ShowAction::Guide { on } => Ok(ShowPosition {
                guide: *on,
                ..self.clone()
            }),
            ShowAction::Ended { length, songs, late } => {
                let song = open()?;
                match song.song + 1 < *songs {
                    true => Ok(ShowPosition {
                        song: Some(SongOf {
                            song: song.song + 1,
                            ..song.clone()
                        }),
                        ..here(late.max(0.0), self.playing)
                    }),
                    false => Ok(here(length.max(0.0), false)),
                }
            }
        }
    }
}

/// What plays a set, or follows one playing elsewhere: told what to do,
/// asked where it is. The web's audio engine is one (its position from the
/// audio clock); a device following another is one (its position from the
/// network); a page with no sound runs the clock alone. Positions are
/// stamped in the asking page's clock, the one it passes as `now` to
/// [`ShowPosition::at`]; asked every frame, so cheap.
pub trait ShowPlayer {
    /// # Errors
    ///
    /// The action is refused ([`ShowPosition::apply`]'s rule).
    fn act(&self, action: &ShowAction) -> Result<(), ShowError>;
    fn position(&self) -> ShowPosition;
    /// The setlist was changed and the song open is its number `to` now:
    /// what plays goes on. Nothing for one that is told its position.
    fn renumbered(&self, _to: usize) {}
    /// Whether what it's told goes to another device's show, which plays on
    /// whatever this one does.
    fn is_remote(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::ToString;

    fn song(n: usize) -> SongOf {
        SongOf {
            setlist: "recital".to_string(),
            song: n,
        }
    }

    fn playing() -> ShowPosition {
        ShowPosition::default()
            .apply(
                &ShowAction::PlayFrom {
                    song: song(0),
                    seconds: 10.0,
                },
                1_000.0,
            )
            .unwrap()
    }

    #[test]
    fn a_playing_position_moves_on_with_the_clock_and_a_stopped_one_stays() {
        let at = playing();
        assert_eq!(at.at(1_000.0), 10.0);
        assert_eq!(at.at(3_500.0), 12.5);
        assert_eq!(at.at(500.0), 10.0, "never before when it was stamped");
        let stopped = at.apply(&ShowAction::Pause, 3_000.0).unwrap();
        assert_eq!((stopped.at(9_000.0), stopped.playing), (12.0, false));
        let half = ShowPosition { rate: 0.5, ..at };
        assert_eq!(half.at(3_000.0), 11.0);
    }

    #[test]
    fn play_pause_and_seek_need_a_song_open() {
        let none = ShowPosition::default();
        for action in [ShowAction::Play, ShowAction::Pause, ShowAction::Seek { seconds: 1.0 }] {
            assert_eq!(none.apply(&action, 0.0), Err(ShowError::NothingOpen), "{action:?}");
        }
        assert_eq!(
            none.apply(
                &ShowAction::Ended {
                    length: 1.0,
                    songs: 2,
                    late: 0.0
                },
                0.0
            ),
            Err(ShowError::NothingOpen)
        );
    }

    #[test]
    fn a_place_before_the_start_is_refused() {
        assert_eq!(
            playing().apply(&ShowAction::Seek { seconds: -1.0 }, 0.0),
            Err(ShowError::BeforeTheStart)
        );
        assert_eq!(
            ShowPosition::default().apply(
                &ShowAction::Cue {
                    song: song(1),
                    seconds: -0.5
                },
                0.0
            ),
            Err(ShowError::BeforeTheStart)
        );
    }

    #[test]
    fn a_seek_keeps_playing_or_stopped_and_a_cue_stops() {
        let sought = playing().apply(&ShowAction::Seek { seconds: 40.0 }, 2_000.0).unwrap();
        assert_eq!((sought.at(3_000.0), sought.playing), (41.0, true));
        let cued = playing()
            .apply(
                &ShowAction::Cue {
                    song: song(2),
                    seconds: 5.0,
                },
                2_000.0,
            )
            .unwrap();
        assert_eq!((cued.song.clone(), cued.at(9_000.0), cued.playing), (Some(song(2)), 5.0, false));
        let resumed = cued.apply(&ShowAction::Play, 4_000.0).unwrap();
        assert_eq!(resumed.at(5_000.0), 6.0);
    }

    #[test]
    fn the_guide_turns_on_and_off_without_moving() {
        let at = playing();
        let guided = at.apply(&ShowAction::Guide { on: true }, 9_999.0).unwrap();
        assert!(guided.guide);
        assert_eq!(guided.at(2_000.0), at.at(2_000.0));
        assert!(!guided.apply(&ShowAction::Guide { on: false }, 0.0).unwrap().guide);
    }

    #[test]
    fn a_song_ending_rolls_on_to_the_next_and_the_last_stops_at_its_end() {
        let ended = playing()
            .apply(
                &ShowAction::Ended {
                    length: 200.0,
                    songs: 3,
                    late: 0.0,
                },
                5_000.0,
            )
            .unwrap();
        assert_eq!((ended.song.clone(), ended.at(6_000.0), ended.playing), (Some(song(1)), 1.0, true));
        let slept = playing()
            .apply(
                &ShowAction::Ended {
                    length: 200.0,
                    songs: 3,
                    late: 60.0,
                },
                5_000.0,
            )
            .unwrap();
        assert_eq!((slept.at(6_000.0), slept.song), (61.0, Some(song(1))));
        let last = ShowPosition {
            song: Some(song(2)),
            ..playing()
        };
        let done = last
            .apply(
                &ShowAction::Ended {
                    length: 200.0,
                    songs: 3,
                    late: 0.0,
                },
                5_000.0,
            )
            .unwrap();
        assert_eq!((done.song.clone(), done.at(9_000.0), done.playing), (Some(song(2)), 200.0, false));
    }

    #[test]
    fn positions_and_actions_travel_as_json_with_defaults() {
        let action: ShowAction = serde_json::from_str(r#"{"do":"seek","seconds":3.5}"#).unwrap();
        assert_eq!(action, ShowAction::Seek { seconds: 3.5 });
        let at: ShowPosition =
            serde_json::from_str(r#"{"song":{"setlist":"recital","song":1},"seconds":2,"stamp":10,"playing":true}"#).unwrap();
        assert_eq!((at.rate, at.guide), (1.0, false));
    }
}
