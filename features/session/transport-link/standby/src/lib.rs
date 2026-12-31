//! Standing by for the computer a show runs on (Main): this one plays the
//! same set at the same place, heard by nobody yet, and takes over when
//! it's told to, or once Main goes quiet if it was asked to by then.
//!
//! - [`Standby`]: whose turn it is here ([`Role`]), how Main is heard
//!   ([`Link`]) and whether its songs are the ones here ([`Files`]).
//! - [`StandbyAction`] and its rule, [`Standby::apply`]; the takeover
//!   nobody asks for is [`Standby::hears`].
//!
//! While it stands by, nothing leaves for the gear on stage (a clock, a
//! program change, the lights): Main sends those. Its sound does leave, for
//! the switcher both computers are plugged into. A takeover moves nothing:
//! what plays, plays on. The turn is given back only by hand, and stopped.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::string::{String, ToString as _};
use alloc::vec::Vec;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The least and the most Main may be quiet before its turn is taken, ms:
/// it's heard four times a second.
pub const QUIET_MS: core::ops::RangeInclusive<u32> = 500..=10_000;
/// The keep-alive tone's pitch, Hz, and its level, dBFS.
pub const TONE_HZ: f64 = 1_000.0;
pub const TONE_DB: f64 = -20.0;

/// How this computer stands by, kept by it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct StandbySettings {
    /// Main's address, as it was last stood by for.
    pub main: String,
    /// Taking over by itself once Main has been quiet for `quiet_ms`. Off
    /// till somebody turns it on: a show changes hands by a press.
    pub automatic: bool,
    pub quiet_ms: u32,
    /// The output of the sound card (from 1) a steady tone is sent to while
    /// this computer has the show, for a switcher that goes to the other
    /// computer when the tone stops. Nothing else is heard on it.
    pub tone: Option<u16>,
}

impl Default for StandbySettings {
    fn default() -> Self {
        StandbySettings {
            main: String::new(),
            automatic: false,
            quiet_ms: 1_000,
            tone: None,
        }
    }
}

/// Whose turn it is on this computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "role", rename_all = "snake_case")]
pub enum Role {
    /// It stands by for nobody.
    #[default]
    Alone,
    /// Playing along with Main, which has the show.
    Standby,
    /// It has the show, which was Main's.
    TookOver { why: Why },
}

/// Why it took over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "why", rename_all = "snake_case")]
pub enum Why {
    /// Main hadn't been heard for this long.
    Quiet {
        ms: u32,
    },
    Asked,
}

/// How Main is heard.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "link", rename_all = "snake_case")]
pub enum Link {
    /// Not yet, and why when it's known.
    #[default]
    Waiting,
    Trouble {
        why: String,
    },
    /// Heard. How far this one is behind it, ms (ahead of it: less than 0),
    /// while both play one song.
    Heard {
        behind_ms: Option<f64>,
    },
    /// Heard before, and not for this long.
    Quiet {
        ms: u32,
    },
}

/// Whether the songs of Main's set are the ones on this computer.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "files", rename_all = "snake_case")]
pub enum Files {
    /// Main hasn't said, or has no set open.
    #[default]
    Unknown,
    Same,
    /// These songs' sessions or recordings aren't what Main has.
    Differ {
        songs: Vec<String>,
    },
}

/// Whose turn it is, and what's known of Main.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Standby {
    pub role: Role,
    pub link: Link,
    pub files: Files,
    pub settings: StandbySettings,
    /// How many times it has begun to stand by: what was heard for the time
    /// before says nothing of this one.
    #[serde(skip)]
    pub turn: u32,
}

/// What anyone can do about it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum StandbyAction {
    /// Stand by for the computer at `main` (`host` or `host:port`), or for
    /// the one before with none said. Its pass is this computer's to know:
    /// it's typed on the Show page, never said here.
    StandBy {
        #[serde(default)]
        main: Option<String>,
    },
    /// Stand by for nobody: whatever plays, plays on.
    StandAlone,
    /// Take the show over now. Nothing playing moves.
    TakeOver,
    /// Give the show back to Main, and stand by for it again.
    GiveBack,
    /// When it takes over: by itself once Main has been quiet for `quiet_ms`,
    /// or only on a press; and the input Main's tone is heard on, from 0.
    SetPolicy {
        automatic: bool,
        quiet_ms: u32,
        #[serde(default)]
        tone: Option<u16>,
    },
}

/// Why not.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum StandbyError {
    #[error("say which computer to stand by for: its name or its address")]
    NoMain,
    #[error("this computer is playing: stop it first")]
    Playing,
    #[error("this computer doesn't stand by for another")]
    NotStandingBy,
    #[error("this computer hasn't taken a show over")]
    NotTakenOver,
    #[error("the computer the show would go back to isn't heard")]
    MainNotHeard,
    #[error("a computer can be quiet for {least} to {most} ms before its show is taken over, not {quiet_ms}")]
    BadQuiet { quiet_ms: u32, least: u32, most: u32 },
    #[error("outputs count from 1")]
    BadTone,
}

impl Standby {
    /// What's so once `action` is done, this computer `playing` or not.
    ///
    /// # Errors
    /// It isn't done now, and nothing changes.
    pub fn apply(&self, action: &StandbyAction, playing: bool) -> Result<Standby, StandbyError> {
        let mut next = self.clone();
        match action {
            StandbyAction::StandBy { main } => {
                let main = main.as_deref().unwrap_or(&self.settings.main).trim();
                if main.is_empty() {
                    return Err(StandbyError::NoMain);
                }
                if playing {
                    return Err(StandbyError::Playing);
                }
                next.settings.main = main.to_string();
                next.role = Role::Standby;
                next.link = Link::Waiting;
                next.files = Files::Unknown;
                next.turn = self.turn.wrapping_add(1);
            }
            StandbyAction::StandAlone => {
                next.role = Role::Alone;
                next.link = Link::Waiting;
                next.files = Files::Unknown;
            }
            StandbyAction::TakeOver => {
                if self.role != Role::Standby {
                    return Err(StandbyError::NotStandingBy);
                }
                next.role = Role::TookOver { why: Why::Asked };
            }
            StandbyAction::GiveBack => {
                if !matches!(self.role, Role::TookOver { .. }) {
                    return Err(StandbyError::NotTakenOver);
                }
                if playing {
                    return Err(StandbyError::Playing);
                }
                if !matches!(self.link, Link::Heard { .. }) {
                    return Err(StandbyError::MainNotHeard);
                }
                next.role = Role::Standby;
            }
            StandbyAction::SetPolicy { automatic, quiet_ms, tone } => {
                if !QUIET_MS.contains(quiet_ms) {
                    return Err(StandbyError::BadQuiet {
                        quiet_ms: *quiet_ms,
                        least: *QUIET_MS.start(),
                        most: *QUIET_MS.end(),
                    });
                }
                if *tone == Some(0) {
                    return Err(StandbyError::BadTone);
                }
                next.settings.automatic = *automatic;
                next.settings.quiet_ms = *quiet_ms;
                next.settings.tone = *tone;
            }
        }
        Ok(next)
    }

    /// What's so now that Main is heard as `link` says: the show taken over
    /// when it has been quiet for as long as was set. One never heard has
    /// no show to take.
    #[must_use]
    pub fn hears(&self, link: Link) -> Standby {
        let mut next = self.clone();
        if self.role == Role::Alone {
            return next;
        }
        if let (Role::Standby, Link::Quiet { ms }, true) = (self.role, &link, self.settings.automatic)
            && *ms >= self.settings.quiet_ms
        {
            next.role = Role::TookOver {
                why: Why::Quiet { ms: *ms },
            };
        }
        next.link = link;
        next
    }

    /// Whether what goes to the gear on stage is kept in: Main sends it.
    #[must_use]
    pub fn is_held(&self) -> bool {
        self.role == Role::Standby
    }

    /// The output the keep-alive tone is on now, from 1.
    #[must_use]
    pub fn tone(&self) -> Option<u16> {
        self.settings.tone.filter(|_| !self.is_held())
    }
}

#[cfg(test)]
mod tests;
