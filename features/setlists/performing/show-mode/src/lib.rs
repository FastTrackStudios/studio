//! Show mode: while it's on, nothing anybody does by accident changes the
//! songs, and nothing works in the background; and the check before it,
//! which names everything that would stop the set or spoil it.
//!
//! - [`Mode`]: whether it's on, and since when.
//! - [`Class`]: what an action is to a show (the table gives each its own:
//!   `actions::Action::class`), and [`Mode::lets`].
//! - [`check::Facts`] and [`check::findings`]: what was looked at, and what
//!   it comes to.
//! - [`ShowModeAction`] and [`ShowModeError`]: entering, leaving, checking.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub mod check;
#[cfg(test)]
mod tests;

pub use check::Report;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Rehearsal,
    /// Since then, milliseconds since 1970, UTC.
    Show { since: i64 },
}

/// What an action is to a show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    /// Part of playing it, or changes nothing that's heard or kept.
    Live,
    /// Changes the songs, the sets or how the app is set up.
    Edit,
    /// Works long, beside the sound.
    Background,
    /// Writes the song to the disk: between songs.
    Save,
}

impl Mode {
    pub fn is_show(self) -> bool {
        matches!(self, Mode::Show { .. })
    }

    /// Whether an action of `class` is done now, a song `playing` or not.
    pub fn lets(self, class: Class, playing: bool) -> bool {
        match class {
            Class::Live => true,
            Class::Edit | Class::Background => !self.is_show(),
            Class::Save => !(self.is_show() && playing),
        }
    }

    /// Show mode from `now` on, by what the check found.
    ///
    /// # Errors
    /// It's on already, or something found would stop the show.
    pub fn enter(self, now: i64, found: &Report) -> Result<Mode, ShowModeError> {
        if self.is_show() {
            return Err(ShowModeError::AlreadyInShow);
        }
        let blocking: Vec<String> = found.blocking().map(|finding| finding.said()).collect();
        if blocking.is_empty() {
            Ok(Mode::Show { since: now })
        } else {
            Err(ShowModeError::CheckFailed { blocking })
        }
    }

    /// # Errors
    /// It isn't on.
    pub fn leave(self) -> Result<Mode, ShowModeError> {
        if self.is_show() {
            Ok(Mode::Rehearsal)
        } else {
            Err(ShowModeError::NotInShow)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ShowModeAction {
    /// Check the set, and lock it: refused while anything found would stop
    /// the show, naming it. Edits are refused and background work waits
    /// until `leave_show`; playing the set, the faders and the recorder go on.
    EnterShow,
    /// Edits and background work again.
    LeaveShow,
    /// The check alone: read it with `read.get_show_mode`.
    CheckShow,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum ShowModeError {
    #[error("the show can't start yet: {}", blocking.join("; "))]
    CheckFailed { blocking: Vec<String> },
    #[error("show mode is on already")]
    AlreadyInShow,
    #[error("show mode isn't on")]
    NotInShow,
    #[error("a check is being made")]
    Checking,
}

/// What `read.get_show_mode` answers.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ShowModeNow {
    #[serde(flatten)]
    pub mode: Mode,
    /// A check is being made now.
    pub checking: bool,
    /// The last check of this run of the app.
    pub report: Option<Report>,
}

pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(ShowModeAction)
}
