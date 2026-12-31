//! Each player's own click. A drummer wants sixteenths where the singer wants
//! the beat: how finely the click goes ([`Every`]) is said for the outputs
//! only that player hears ([`ClickAction::SetPlayersClick`]), and the others'
//! stays as it was.
//!
//! A click is a track like any other, so a player's own is one too: made the
//! first time it's asked for, beside the one the others share, on that
//! player's outputs alone.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::string::String;

use routing::Channels;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;

/// How finely a click goes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Every {
    /// The beat, and eighths between where the song is slow.
    #[default]
    Auto,
    Beat,
    Eighth,
    Sixteenth,
    Triplet,
}

impl Every {
    pub const ALL: [Every; 5] = [Every::Auto, Every::Beat, Every::Eighth, Every::Sixteenth, Every::Triplet];

    /// Its word in a file.
    pub const fn name(self) -> &'static str {
        match self {
            Every::Auto => "auto",
            Every::Beat => "beat",
            Every::Eighth => "eighth",
            Every::Sixteenth => "sixteenth",
            Every::Triplet => "triplet",
        }
    }

    pub fn named(name: &str) -> Option<Every> {
        Every::ALL.into_iter().find(|every| every.name() == name)
    }

    /// What a screen calls it.
    pub const fn words(self) -> &'static str {
        match self {
            Every::Auto => "Automatic",
            Every::Beat => "Beats",
            Every::Eighth => "Eighths",
            Every::Sixteenth => "Sixteenths",
            Every::Triplet => "Triplets",
        }
    }
}

/// The click one player hears.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PlayersClick {
    /// The outputs it's heard on, which are the player's.
    pub outputs: Channels,
    /// The track that makes it.
    pub track: TrackId,
    pub every: Every,
    /// What the player's outputs are called: the bus or the track that goes
    /// to them.
    pub name: String,
    /// Other players hear the same track.
    pub shared: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ClickAction {
    /// How finely the click goes on these outputs, which only a player hears.
    /// One that others hear too stays theirs, and this player gets their own,
    /// at the level they had.
    SetPlayersClick { outputs: Channels, every: Every },
}

/// Why it was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum ClickError {
    #[error("outputs {} to {} aren't said to be a player's", outputs.start + 1, outputs.start + outputs.count)]
    NotAPlayers { outputs: Channels },
    #[error("no click is heard on outputs {} to {}", outputs.start + 1, outputs.start + outputs.count)]
    NoClick { outputs: Channels },
    #[error("other players hear the click through track {} too: give this one a way of their own first", through.0)]
    WayShared { through: TrackId },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_word_in_a_file_is_read_back() {
        for every in Every::ALL {
            assert_eq!(Every::named(every.name()), Some(every));
        }
        assert_eq!(Every::named("quintuplet"), None);
    }

    #[test]
    fn an_action_is_written_as_the_others_are() {
        let asked = ClickAction::SetPlayersClick {
            outputs: Channels { start: 2, count: 2 },
            every: Every::Sixteenth,
        };
        let json = serde_json::to_string(&asked).expect("plain data");
        assert_eq!(
            json,
            r#"{"action":"set_players_click","outputs":{"start":2,"count":2},"every":"sixteenth"}"#
        );
        assert_eq!(serde_json::from_str::<ClickAction>(&json).expect("read back"), asked);
    }
}
