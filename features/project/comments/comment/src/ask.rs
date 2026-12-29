//! The comments as an agent asks for them: a place by bar, section or
//! clock, its own name, no ids and no dates to make up. `review.*` changes
//! them ([`ReviewAction`], each one [`crate::CommentAction`]), `review_read.*`
//! reads them ([`ReviewQuery`]).

use alloc::string::String;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;

use crate::CommentId;

/// How long [`ReviewQuery::WaitForComments`] waits when it isn't told, and
/// the longest one request may, in seconds. (Longer is asked again by the
/// caller's side: a relay between two machines gives up at 30.)
pub const LONGEST_WAIT: u32 = 25;

/// A place in the song, as it's easiest to say. Where a range ends
/// (`until`), a section named alone is its end.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(
    untagged,
    expecting = "a place is seconds (72.4), the clock (\"1:12.4\"), {\"bar\": 33, \"beat\": 2} or {\"section\": \"Chorus\", \"nth\": 2}"
)]
pub enum Place {
    /// Seconds from the start: `72.4`.
    Seconds(f64),
    /// On the clock: `"1:12.4"`.
    Clock(String),
    /// By the music: a bar and beat, or a section.
    Music(InMusic),
}

/// `{"bar": 33, "beat": 2.5}`, `{"section": "Chorus", "nth": 2}` (where the
/// 2nd Chorus starts) or `{"section": "Chorus", "nth": 2, "bar": 3}` (its
/// 3rd bar).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InMusic {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    /// Which section of that name: 1 when not given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nth: Option<u32>,
    /// The bar, from 1: the song's, or with a section that section's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bar: Option<i32>,
    /// The beat in the bar, from 1, with its fraction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beat: Option<f64>,
}

/// Which track, by its number or its name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged, expecting = "a track is its number or its name")]
pub enum WhichTrack {
    Id(TrackId),
    Name(String),
}

/// What an agent does to the comments on the mix (`review.*`). `name` is
/// the agent's own name, as people see it beside what it wrote.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ReviewAction {
    /// Leave a comment on the mix at a place, or through a range (`until`),
    /// about one `track` or about the whole mix. Answers with its id.
    Comment {
        text: String,
        at: Place,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        until: Option<Place>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        track: Option<WhichTrack>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    /// Answer a comment: say what you changed. `done: true` ticks it off
    /// too. Answers with the reply's id.
    Reply {
        to: CommentId,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        done: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    /// Tick a comment off, or with `done: false` open it again.
    MarkDone {
        id: CommentId,
        #[serde(default = "yes")]
        done: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    /// Change the words of a comment or reply of your own.
    Rewrite {
        id: CommentId,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    /// Take a comment or reply of your own away.
    TakeAway {
        id: CommentId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
}

fn yes() -> bool {
    true
}

impl ReviewAction {
    /// The agent's name, as it gave it.
    #[must_use]
    pub fn name(&self) -> Option<&str> {
        match self {
            ReviewAction::Comment { name, .. }
            | ReviewAction::Reply { name, .. }
            | ReviewAction::MarkDone { name, .. }
            | ReviewAction::Rewrite { name, .. }
            | ReviewAction::TakeAway { name, .. } => name.as_deref(),
        }
    }
}

/// What can be asked about the comments (`review_read.*`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ReviewQuery {
    /// The comments on the mix still open, in song order. Each has its id,
    /// text, who wrote it and when, where it is (`at`, and `until` for a
    /// range: clock, seconds, bar and beat), the `section`, the `track` it's
    /// about, what was `playing` there (the tracks heard, by folder) and its
    /// `replies`. With `next`, to wait for the ones after these.
    ListComments {
        /// The ones ticked off too.
        #[serde(default)]
        done: bool,
        /// Leave out what was playing at each.
        #[serde(default)]
        brief: bool,
    },
    /// Wait until somebody else says something new about the mix: a
    /// comment, a reply, changed words, one opened again. Answers at once
    /// with what came since `next` (from `list_comments`, or from the last
    /// wait); without it, with the open comments nobody has answered.
    /// `timed_out` says nothing came. Your own are never news.
    WaitForComments {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        next: Option<String>,
        /// How long, in seconds (25 when not given).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        within: Option<u32>,
        /// Your own name, as you sign what you write.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
}

/// The JSON Schema of [`ReviewAction`].
#[must_use]
pub fn review_action_schema() -> schemars::Schema {
    schemars::schema_for!(ReviewAction)
}

/// The JSON Schema of [`ReviewQuery`].
#[must_use]
pub fn review_query_schema() -> schemars::Schema {
    schemars::schema_for!(ReviewQuery)
}
