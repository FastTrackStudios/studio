//! Following a coordinator (docs/apps.md: Session coordinates; Ignition and
//! Signal play their own timelines locked to it), as values: what travels
//! between them, and the rule a follower's engine follows.
//!
//! - [`Cue`]: where the coordinator's set is (the setlist entry of the song
//!   open, and the [`ShowPosition`] stamped in its clock); [`ToFollower`]
//!   and [`ToHost`]: the messages each way.
//! - [`Ask`]: a follower's press (play, stop, a seek, another song), for
//!   the coordinator to do instead of the follower.
//! - [`steer`]: what a follower's engine does to be where the coordinator
//!   is: open the song, play or stop, seek when it's out by more than
//!   [`SEEK_AFTER`].
//!
//! The song is told by its setlist entry id, the setlist file's own (the
//! same on every machine), so a song missing on one machine doesn't shift
//! the others. The carrier is `show-link`'s.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::vec;
use alloc::vec::Vec;

use serde::{Deserialize, Serialize};
use show_position::ShowPosition;

/// How far a follower may be from the coordinator, seconds, before it
/// seeks: closer, it plays on (a seek re-cues the lights).
pub const SEEK_AFTER: f64 = 0.040;
/// A follower stopped is put on the coordinator's place this closely.
pub const PARKED_WITHIN: f64 = 0.005;

/// Where the coordinator's set is: the setlist entry of the song open (the
/// setlist file's id) and the position, stamped in the host's clock.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cue {
    pub entry: Option<u64>,
    pub position: ShowPosition,
    /// The song's section at the position, by name (its marker region's),
    /// when the coordinator knows it: a follower with no copy of the song
    /// (Signal on a phone) still knows which part is playing. Optional on
    /// the wire, so a follower or host from before it reads the rest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<alloc::string::String>,
    /// The part of the song it goes round while it plays, seconds, from and
    /// to: a follower turns back there by itself, not a moment late. As
    /// optional on the wire as the section.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub looping: Option<(f64, f64)>,
    /// Which of the song's sections of that name it is, from 1 (its second
    /// Chorus: 2), when the coordinator says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nth: Option<u32>,
    /// The move within the song that's coming, on its bar line: what stands
    /// by for the host makes it itself, on the same one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queued: Option<setlist::QueuedMove>,
}

/// What the songs of the host's set are made of, each by its setlist entry:
/// the same on two machines, the same is played. (A host or a follower from
/// before it neither asks nor answers.)
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SetFiles {
    pub setlist: alloc::string::String,
    /// None: the song isn't there.
    pub songs: Vec<(u64, Option<alloc::string::String>)>,
}

impl SetFiles {
    /// The entries of `self`, the host's, that aren't the same in `here`.
    #[must_use]
    pub fn unlike(&self, here: &SetFiles) -> Vec<u64> {
        let same = |entry: &u64, made: &Option<alloc::string::String>| {
            made.is_some() && here.songs.iter().any(|(other, there)| other == entry && there == made)
        };
        let unlike = self.songs.iter().filter(|(entry, made)| !same(entry, made));
        unlike.map(|(entry, _)| *entry).collect()
    }
}

impl Cue {
    /// Seconds into the song at `now` (ms, the stamp's clock): on from the
    /// position, and round the loop it's in.
    #[must_use]
    pub fn at(&self, now: f64) -> f64 {
        let at = self.position.at(now);
        match self.looping {
            Some((start, end)) if self.position.playing && end > start && self.position.seconds < end && at >= end => {
                start + (at - end) % (end - start)
            }
            _ => at,
        }
    }
}

/// What the coordinator sends.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ToFollower {
    Cue(Cue),
    /// A ping's answer: its own time, and the host's clock then.
    Pong {
        sent: f64,
        host: f64,
    },
    /// The set open, as [`ToHost::AskFiles`] asked.
    Files(SetFiles),
}

/// What a follower sends.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ToHost {
    Ping {
        sent: f64,
    },
    Ask(Ask),
    /// What its songs are made of: working it out takes it a moment.
    AskFiles,
}

/// A follower's press, for the coordinator to do: the follower's transport
/// and setlist moves while it follows. Seconds are the song's own session's,
/// as a [`Cue`]'s position.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Ask {
    Play,
    Stop,
    Seek {
        seconds: f64,
        /// The song it was pressed in: another open, it isn't made there.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<u64>,
    },
    /// The song of this setlist entry, at its start.
    GoToSong {
        entry: u64,
        /// Pressed as the song before or after another. As optional on the
        /// wire as a cue's section: a host from before it goes to `entry`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        beside: Option<Beside>,
    },
    NextSong,
    PreviousSong,
}

/// A press of next (`after`) or previous in the song `from`: come late or
/// twice (a link that stalled), it takes the set no further than one song.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Beside {
    pub from: u64,
    pub after: bool,
}

impl Ask {
    /// A seek, next or previous pressed in the song `from`, said with the song it
    /// was pressed in and the one it means in `songs` (the set's, in order);
    /// as it was when that isn't known.
    #[must_use]
    pub fn pressed_in(self, from: Option<u64>, songs: &[u64]) -> Ask {
        if let Ask::Seek { seconds, .. } = self {
            return Ask::Seek { seconds, from };
        }
        let (Ask::NextSong | Ask::PreviousSong, Some(from)) = (self, from) else {
            return self;
        };
        let after = self == Ask::NextSong;
        let at = songs.iter().position(|song| *song == from);
        let beside = at.and_then(|at| match after {
            true => songs.get(at + 1),
            false => at.checked_sub(1).and_then(|before| songs.get(before)),
        });
        Ask::GoToSong {
            // Which is beside it isn't known here: the show's own set says.
            entry: beside.copied().unwrap_or(from),
            beside: Some(Beside { from, after }),
        }
    }
}

/// Where the coordinator is, on the follower's clock.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wanted {
    pub entry: Option<u64>,
    pub seconds: f64,
    pub playing: bool,
}

/// Where the follower's own engine is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Here {
    /// The setlist entry open, if a set is.
    pub entry: Option<u64>,
    pub seconds: f64,
    pub playing: bool,
}

/// One thing the follower's engine does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    /// Open the set's song `entry` (once it's open, the rest follows).
    GoToSong {
        entry: u64,
    },
    /// Put the playhead at `seconds`.
    Seek {
        seconds: f64,
    },
    Play,
    Stop,
}

/// What the follower does to be where the coordinator is: its song first
/// (nothing else until it's open); then playing or stopped as it is; a
/// seek when the playhead is out by more than [`SEEK_AFTER`] playing,
/// [`PARKED_WITHIN`] stopped. Nothing when it's there.
#[must_use]
pub fn steer(here: Here, wanted: Wanted) -> Vec<Step> {
    if let Some(entry) = wanted.entry
        && here.entry != Some(entry)
    {
        return vec![Step::GoToSong { entry }];
    }
    let out = (here.seconds - wanted.seconds).abs();
    match (here.playing, wanted.playing) {
        (false, true) => vec![Step::Seek { seconds: wanted.seconds }, Step::Play],
        (true, false) => vec![Step::Stop, Step::Seek { seconds: wanted.seconds }],
        (true, true) if out > SEEK_AFTER => vec![Step::Seek { seconds: wanted.seconds }],
        (false, false) if out > PARKED_WITHIN => vec![Step::Seek { seconds: wanted.seconds }],
        (true, true) | (false, false) => Vec::new(),
    }
}

#[cfg(test)]
mod tests;
