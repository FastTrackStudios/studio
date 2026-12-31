//! The music director's cue line: a short call ("Chorus again", "Out") that
//! every screen on stage shows, with the bars left until it happens.
//!
//! - [`Call`]: what's called, and where it happens and goes.
//! - [`Calls`]: the one that stands. Each computer of a session keeps it
//!   and says it again now and then, and the latest wins
//!   ([`Calls::merged`]): one said twice, lost or late comes to the same,
//!   and whoever joins late hears the one standing.
//! - [`bars_to_go`]: the count, the same on every screen.
//!
//! It's live: never in a song, a setlist or the undo history.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::format;
use alloc::string::{String, ToString};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tempo_map::{BarPosition, TempoMap};
use time::Seconds;

#[cfg(test)]
mod tests;

/// The most characters of a call: read at a glance, from across a stage.
pub const MOST_LETTERS: usize = 40;
/// How long a call that happens nowhere in particular stands, bars.
pub const STANDS_BARS: i32 = 8;
/// A place this near a bar's line is on it, seconds.
const ON_THE_LINE: f64 = 0.001;
/// Gone from this near the place it happens to somewhere else, it happened.
const JUST_BEFORE: f64 = 0.25;

/// What is called.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CallKind {
    /// This section once more.
    Again,
    /// Round and round.
    Vamp,
    Out,
    Bridge,
    Down,
    Build,
    LastTime,
    End,
    /// Words of one's own, or a section by its name.
    Custom,
}

impl CallKind {
    /// The ones a press says, in the order they're shown.
    pub const PRESETS: [CallKind; 8] = [
        CallKind::Again,
        CallKind::Vamp,
        CallKind::Bridge,
        CallKind::Out,
        CallKind::Down,
        CallKind::Build,
        CallKind::LastTime,
        CallKind::End,
    ];

    pub fn words(self) -> &'static str {
        match self {
            CallKind::Again => "Again",
            CallKind::Vamp => "Vamp",
            CallKind::Out => "Out",
            CallKind::Bridge => "Bridge",
            CallKind::Down => "Down",
            CallKind::Build => "Build",
            CallKind::LastTime => "Last time",
            CallKind::End => "End",
            CallKind::Custom => "",
        }
    }

    /// Whether it's about what comes after the section playing.
    fn is_next(self) -> bool {
        !matches!(self, CallKind::Vamp | CallKind::Down | CallKind::Build | CallKind::Custom)
    }
}

/// One call.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Call {
    pub text: String,
    pub kind: CallKind,
    /// Where in the song it happens, seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lands_at: Option<f64>,
    /// Where in the song it's over; not given: once it's cleared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub over_at: Option<f64>,
    /// The entry of the set it's said in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<u64>,
    /// Who said it, if they've a name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub by: String,
    /// The computer it was said on, whose song it's cleared by.
    pub at: u64,
    /// The set's own: its queued move, or its vamp. Nobody said it.
    #[serde(default)]
    pub queued: bool,
}

impl Call {
    /// Whether it's over in the song at `now`, which was at `before` when
    /// last looked at.
    pub fn is_over(&self, entry: Option<u64>, before: f64, now: f64) -> bool {
        let went = |over: f64| now + ON_THE_LINE >= over || (now < before && before + JUST_BEFORE >= over);
        self.entry != entry || self.over_at.is_some_and(went)
    }
}

/// The cue line, as every computer of the session has it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Calls {
    /// How many times it was changed: the latest wins.
    pub turn: u64,
    /// The computer that changed it last.
    pub at: u64,
    #[serde(default)]
    pub standing: Option<Call>,
    /// Calls are spoken too, where only the players hear it.
    #[serde(default)]
    pub spoken: bool,
}

/// The song as whoever says something has it.
#[derive(Debug, Clone, Copy)]
pub struct Here<'a> {
    /// Their computer in the session.
    pub at: u64,
    /// Their name.
    pub by: &'a str,
    pub entry: Option<u64>,
    /// Where the song is, seconds.
    pub now: f64,
    /// The section it's in, and where that ends.
    pub section: Option<(&'a str, f64)>,
    pub tempo: &'a TempoMap,
}

impl Calls {
    /// What `action` makes of it, done `here`.
    ///
    /// # Errors
    /// Nothing to say or too much of it, a place that's gone by, or
    /// nothing standing to clear.
    pub fn apply(&self, action: &CallAction, here: &Here) -> Result<Calls, CallError> {
        match action {
            CallAction::Say { kind, text, lands_at } => {
                let given = text.as_deref().map(str::trim).filter(|text| !text.is_empty());
                let text = match (given, kind, here.section) {
                    (Some(text), ..) => text.to_string(),
                    (None, CallKind::Custom, _) => return Err(CallError::NoWords),
                    // A long name is only cut where it's ours to cut.
                    (None, CallKind::Again, Some((section, _))) => format!("{section} again").chars().take(MOST_LETTERS).collect(),
                    (None, kind, _) => kind.words().to_string(),
                };
                if text.chars().count() > MOST_LETTERS {
                    return Err(CallError::TextTooLong { most: MOST_LETTERS });
                }
                if lands_at.is_some_and(|at| !at.is_finite() || at <= here.now) {
                    return Err(CallError::GoneBy);
                }
                let next = here.section.map(|(_, end)| end).filter(|_| kind.is_next());
                let lands_at = lands_at.or(next);
                let call = Call {
                    text,
                    kind: *kind,
                    lands_at,
                    over_at: lands_at.or_else(|| Some(bars_on(here.tempo, here.now, STANDS_BARS))),
                    entry: here.entry,
                    by: here.by.to_string(),
                    at: here.at,
                    queued: false,
                };
                Ok(self.changed(here.at, Some(call), self.spoken))
            }
            CallAction::Clear if self.standing.is_none() => Err(CallError::NothingStanding),
            CallAction::Clear => Ok(self.cleared(here.at)),
            CallAction::SetSpoken { on } => Ok(self.changed(here.at, self.standing.clone(), *on)),
        }
    }

    fn changed(&self, at: u64, standing: Option<Call>, spoken: bool) -> Calls {
        Calls {
            turn: self.turn.saturating_add(1),
            at,
            standing,
            spoken,
        }
    }

    /// Nothing standing, by computer `at`.
    #[must_use]
    pub fn cleared(&self, at: u64) -> Calls {
        self.changed(at, None, self.spoken)
    }

    /// The set's own `call` standing, by computer `at`.
    #[must_use]
    pub fn with(&self, call: Call, at: u64) -> Calls {
        self.changed(at, Some(call), self.spoken)
    }

    /// The later of this and `theirs`: the same whoever hears whom first.
    #[must_use]
    pub fn merged(self, theirs: Calls) -> Calls {
        if (theirs.turn, theirs.at) > (self.turn, self.at) {
            theirs
        } else {
            self
        }
    }
}

/// The start of the bar `bars` after the one at `now`, seconds.
pub fn bars_on(tempo: &TempoMap, now: f64, bars: i32) -> f64 {
    let here = tempo.bar_at(Seconds(now + ON_THE_LINE));
    let bar = BarPosition {
        bar: here.bar + bars,
        beat: 1,
        fraction: 0.0,
    };
    tempo.seconds_at_bar(bar).0
}

/// How many bars there are until `call` happens, the one playing counted,
/// with the song at `now`; none left as it happens.
pub fn bars_to_go(call: &Call, now: f64, tempo: &TempoMap) -> Option<i32> {
    let bar = |at: f64| tempo.bar_at(Seconds(at)).bar;
    let lands = call.lands_at?;
    Some((bar(lands - ON_THE_LINE) - bar(now + ON_THE_LINE) + 1).max(0))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum CallAction {
    /// Show a call on every screen of the session, in place of the one
    /// standing. It goes as the song gets to where it happens.
    Say {
        kind: CallKind,
        /// At most 40 characters; not given: what its kind says.
        #[serde(default)]
        text: Option<String>,
        /// Where in the song it happens, seconds. Not given: the end of the
        /// section playing for what comes next; for the others nowhere, and
        /// they stand for eight bars.
        #[serde(default)]
        lands_at: Option<f64>,
    },
    /// Take the call standing off every screen.
    Clear,
    /// Speak calls into the guide a bar before they happen, or not: heard
    /// where the song's guide is, by the players alone.
    SetSpoken { on: bool },
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum CallError {
    #[error("a call is at most {most} characters")]
    TextTooLong { most: usize },
    #[error("a call of one's own needs its words")]
    NoWords,
    #[error("the song is past the place that call is for")]
    GoneBy,
    #[error("no call is standing")]
    NothingStanding,
}

/// What `read.get_call` answers.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CallNow {
    #[serde(flatten)]
    pub calls: Calls,
    /// Bars until it happens, the one playing counted.
    pub bars_to_go: Option<i32>,
    /// Why the last call to be spoken here wasn't.
    pub unsaid: Option<String>,
}

pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(CallAction)
}
