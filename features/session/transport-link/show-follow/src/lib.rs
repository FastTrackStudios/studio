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
    /// Which of the song's sections of that name it is, from 1 (its second
    /// Chorus: 2), when the coordinator says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nth: Option<u32>,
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
}

/// What a follower sends.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ToHost {
    Ping { sent: f64 },
    Ask(Ask),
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
    },
    /// The song of this setlist entry, at its start.
    GoToSong {
        entry: u64,
    },
    NextSong,
    PreviousSong,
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
