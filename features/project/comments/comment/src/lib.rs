//! Comments on a song's mix: what someone heard at a place or through a
//! range ([`Comment::at`], [`Comment::until`]), who wrote it, the replies
//! under it and whether it's done. They're the song's, kept in its document,
//! so every joined device has them at once and they're there tomorrow.
//!
//! - **One flat list** ([`Comments`]): a reply is a comment too, one with
//!   [`Comment::to`]. Two people answering at once each add a record of
//!   their own, so both stay. A reply whose comment is gone (its writer took
//!   it back while someone answered) is shown as a comment of its own, at
//!   the place it was about: nobody's words disappear with someone else's.
//! - **An id nobody else makes** ([`CommentId::of`]): it comes from who
//!   wrote what and when, so two people writing at once never take one id
//!   for two comments, on however many devices.
//! - **A place in the music and in seconds** ([`Moment`]): after a tempo
//!   edit it stays on its beat when the song's items do, else at its second
//!   ([`Comments::pinned`]).
//! - **Your own** ([`Writer::id`]): only who wrote a comment changes its
//!   words or removes it. Anyone replies, and ticks it off.
//! - **What an agent writes is no step of the person's undo**
//!   ([`CommentAction::is_an_agents`]): it runs in their window, and their
//!   undo must not take back what somebody else said.
//!
//! [`ask`] is the same as an agent asks it: a place by bar, section or
//! clock, its own name, no ids to make up.
//!
//! **Room for later**, each a field more on [`Comment`] or [`Writer`] that
//! an older app leaves alone: a voice note's recording, which version of the
//! mix it's about, what a reply changed in it (before and after), a guest
//! with a link and no account.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod ask;
#[cfg(test)]
mod tests;

use alloc::{
    collections::BTreeMap,
    format,
    string::{String, ToString},
    vec::Vec,
};

pub use ask::{ReviewAction, ReviewQuery};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tempo_map::TempoMap;
use time::{Beats, Seconds};
use track::TrackId;

/// Closer than this, two times are the same (seconds, or beats).
const SAME: f64 = 1e-9;
/// A range shorter than this (seconds) is a moment: the same press twice.
pub const SHORTEST_RANGE: f64 = 0.05;

/// A comment's id: the same on every device, and no other comment's.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct CommentId(pub String);

impl CommentId {
    /// The id of what `writer` wrote at `written`. The first letter is
    /// always a `c`, so it never reads as a number.
    #[must_use]
    pub fn of(writer: &str, written: u64, text: &str) -> CommentId {
        const LETTERS: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";
        let mut hash: u64 = 0xCBF2_9CE4_8422_2325;
        let mut take = |bytes: &[u8]| {
            for byte in bytes {
                hash = (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01B3);
            }
        };
        take(writer.as_bytes());
        take(&[0]);
        take(&written.to_le_bytes());
        take(text.as_bytes());
        // The last bytes reach every bit (splitmix's end).
        hash = (hash ^ (hash >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        hash = (hash ^ (hash >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        hash ^= hash >> 31;
        let mut id = String::from("c");
        id.extend((0..8).map(|n| char::from(LETTERS[(hash >> (n * 5)) as usize & 31])));
        CommentId(id)
    }
}

impl core::fmt::Display for CommentId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Who wrote something.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Writer {
    /// The same for the same person on every device and every day: what
    /// says a comment is one's own.
    pub id: String,
    /// The name it's shown under, as it was when it was written.
    pub name: String,
    /// An agent, writing under its own name.
    #[serde(default, skip_serializing_if = "is_false")]
    pub agent: bool,
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde's skip_serializing_if hands a reference")]
fn is_false(value: &bool) -> bool {
    !value
}

impl Writer {
    /// Someone signed in: `person` is their account's number.
    #[must_use]
    pub fn person(person: u64, name: &str) -> Writer {
        Writer {
            id: format!("person:{person}"),
            name: name.to_string(),
            agent: false,
        }
    }

    /// Someone signed out, on the computer called `machine`: the same
    /// every day there, and nobody on another.
    #[must_use]
    pub fn signed_out(machine: &str, name: &str) -> Writer {
        // Songs are shared: a number for the computer, not its name.
        let CommentId(machine) = CommentId::of(machine, 0, "");
        Writer {
            id: format!("here:{machine}:{}", name.trim().to_lowercase()),
            name: name.to_string(),
            agent: false,
        }
    }

    /// The agent called `name`.
    #[must_use]
    pub fn agent(name: &str) -> Writer {
        let name = match name.trim() {
            "" => "Agent",
            name => name,
        };
        Writer {
            id: format!("agent:{}", name.to_lowercase()),
            name: name.to_string(),
            agent: true,
        }
    }
}

/// A place in the song: in seconds, and on its beat.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Moment {
    /// Seconds from the start.
    pub seconds: f64,
    /// The same place in quarter notes from the start. The song's tempo
    /// says it: leave it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beat: Option<f64>,
}

impl Moment {
    #[must_use]
    pub fn at(seconds: f64) -> Moment {
        Moment { seconds, beat: None }
    }

    /// This moment with its beat, by `tempo`. Where the two disagree its
    /// beat is right when `on_beats`, else its second.
    #[must_use]
    fn pinned(self, tempo: &TempoMap, on_beats: bool) -> Moment {
        let seconds = match self.beat {
            // Before the first beat there are none to keep.
            Some(beat) if on_beats && beat > 0.0 => near(self.seconds, tempo.seconds_at(Beats(beat)).0),
            _ => self.seconds,
        };
        let beat = tempo.beats_at(Seconds(seconds)).0;
        Moment {
            seconds,
            beat: Some(self.beat.map_or(beat, |was| near(was, beat))),
        }
    }

    fn is_a_time(self) -> bool {
        self.seconds.is_finite() && self.beat.is_none_or(f64::is_finite)
    }
}

/// `now`, or `was` when it's the same: a place that didn't move keeps the
/// number it had.
fn near(was: f64, now: f64) -> f64 {
    let far = if was > now { was - now } else { now - was };
    if far <= SAME * now.max(1.0) { was } else { now }
}

/// Something said about the mix, or an answer to it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Comment {
    pub id: CommentId,
    /// The comment this answers. None: it's one of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<CommentId>,
    /// Where in the song it was heard (a reply: where its comment is).
    pub at: Moment,
    /// Where the range it's about ends. None: it's about one moment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Moment>,
    /// The track it's about, when it's about one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<TrackId>,
    pub text: String,
    pub by: Writer,
    /// When, in milliseconds since 1970 (UTC).
    pub written: u64,
    /// Dealt with.
    #[serde(default, skip_serializing_if = "is_false")]
    pub done: bool,
}

impl Comment {
    /// What `by` says at `at`, now (`written`).
    #[must_use]
    pub fn new(by: Writer, written: u64, at: Moment, text: &str) -> Comment {
        let text = text.trim().to_string();
        Comment {
            id: CommentId::of(&by.id, written, &text),
            to: None,
            at,
            until: None,
            track: None,
            text,
            by,
            written,
            done: false,
        }
    }

    /// The same about a range, from `at` to `until`, whichever came first.
    /// Hardly any range at all is the one moment.
    #[must_use]
    pub fn through(mut self, until: Moment) -> Comment {
        let (from, to) = if until.seconds < self.at.seconds {
            (until, self.at)
        } else {
            (self.at, until)
        };
        self.at = from;
        self.until = (to.seconds - from.seconds >= SHORTEST_RANGE).then_some(to);
        self
    }

    #[must_use]
    pub fn about(self, track: Option<TrackId>) -> Comment {
        Comment { track, ..self }
    }

    /// What `by` answers to this, now (`written`).
    #[must_use]
    pub fn reply(&self, by: Writer, written: u64, text: &str) -> Comment {
        Comment {
            to: Some(self.to.clone().unwrap_or_else(|| self.id.clone())),
            until: self.until,
            ..Comment::new(by, written, self.at, text)
        }
    }

    pub fn is_reply(&self) -> bool {
        self.to.is_some()
    }

    fn moments(&mut self) -> impl Iterator<Item = &mut Moment> {
        core::iter::once(&mut self.at).chain(self.until.as_mut())
    }

    fn is_kept(&self) -> bool {
        !self.text.trim().is_empty() && self.at.is_a_time() && self.until.is_none_or(Moment::is_a_time)
    }
}

/// A comment and its replies, oldest first.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Thread<'a> {
    pub comment: &'a Comment,
    pub replies: &'a [Comment],
}

impl Thread<'_> {
    /// The last one to say something here.
    #[must_use]
    pub fn last(&self) -> &Comment {
        self.replies.last().unwrap_or(self.comment)
    }
}

/// The song's comments, in song order, each followed by its replies.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct Comments {
    list: Vec<Comment>,
}

impl Comments {
    /// What a merged document or an importer holds, in order: a repeated
    /// id keeps its first, one with no words or no place is left out, a
    /// reply to a reply answers the comment above both, and a reply whose
    /// comment is gone stands on its own.
    pub fn from_parts(comments: impl IntoIterator<Item = Comment>) -> Comments {
        let mut by_id: BTreeMap<CommentId, Comment> = BTreeMap::new();
        for comment in comments.into_iter().filter(Comment::is_kept) {
            by_id.entry(comment.id.clone()).or_insert(comment);
        }
        // What each answers, up to the one that answers nothing. (Two that
        // answer each other answer nothing.)
        let root = |comment: &Comment| {
            let mut at = comment;
            for _ in 0..by_id.len() {
                match at.to.as_ref().and_then(|to| by_id.get(to)) {
                    Some(above) => at = above,
                    None => break,
                }
            }
            (at.id != comment.id && at.to.as_ref().is_none_or(|to| !by_id.contains_key(to))).then(|| at.id.clone())
        };
        let answers: Vec<Option<CommentId>> = by_id.values().map(root).collect();
        let mut comments = Comments {
            list: by_id
                .into_values()
                .zip(answers)
                .map(|(comment, to)| Comment { to, ..comment })
                .collect(),
        };
        comments.sort();
        comments
    }

    fn sort(&mut self) {
        let mut list = core::mem::take(&mut self.list);
        let written = |a: &Comment, b: &Comment| a.written.cmp(&b.written).then_with(|| a.id.cmp(&b.id));
        list.sort_by(|a, b| a.at.seconds.total_cmp(&b.at.seconds).then_with(|| written(a, b)));
        let (mut replies, comments): (Vec<Comment>, Vec<Comment>) = list.into_iter().partition(Comment::is_reply);
        replies.sort_by(written);
        for comment in comments {
            let (own, rest) = replies.into_iter().partition(|reply| reply.to.as_ref() == Some(&comment.id));
            replies = rest;
            self.list.push(comment);
            self.list.extend::<Vec<Comment>>(own);
        }
    }

    /// Every comment and reply, in song order, a comment's replies after it.
    #[must_use]
    pub fn all(&self) -> &[Comment] {
        &self.list
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    #[must_use]
    pub fn get(&self, id: &CommentId) -> Option<&Comment> {
        self.list.iter().find(|comment| comment.id == *id)
    }

    /// Each comment with its replies, in song order.
    pub fn threads(&self) -> impl Iterator<Item = Thread<'_>> {
        self.list
            .iter()
            .enumerate()
            .filter(|(_, comment)| !comment.is_reply())
            .map(|(n, comment)| {
                let after = &self.list[n + 1..];
                let end = after.iter().position(|next| !next.is_reply()).unwrap_or(after.len());
                Thread {
                    comment,
                    replies: &after[..end],
                }
            })
    }

    /// The comment `id` is, or is a reply to, with its replies.
    #[must_use]
    pub fn thread(&self, id: &CommentId) -> Option<Thread<'_>> {
        self.threads()
            .find(|thread| thread.comment.id == *id || thread.replies.iter().any(|reply| reply.id == *id))
    }

    /// Every place with both its numbers, by `tempo`: where they disagree
    /// (the tempo was edited, here or by someone else at the same time) the
    /// beat is right when the song's items stay on their beats (`on_beats`),
    /// else the second.
    #[must_use]
    pub fn pinned(mut self, tempo: &TempoMap, on_beats: bool) -> Comments {
        for moment in self.list.iter_mut().flat_map(Comment::moments) {
            *moment = moment.pinned(tempo, on_beats);
        }
        self.sort();
        self
    }

    /// The comments with those on `track` on none: it's gone, and its
    /// number may be another's one day.
    #[must_use]
    pub fn without_track(mut self, track: TrackId) -> Comments {
        for comment in self.list.iter_mut().filter(|comment| comment.track == Some(track)) {
            comment.track = None;
        }
        self
    }

    /// The tracks comments are about.
    pub fn tracks(&self) -> impl Iterator<Item = TrackId> {
        self.list.iter().filter_map(|comment| comment.track)
    }

    /// The comments after `action`, or why it's refused.
    ///
    /// # Errors
    ///
    /// No such comment, one there already, no words, no place, or somebody
    /// else's to change.
    pub fn apply(&self, action: &CommentAction) -> Result<Comments, CommentError> {
        let mut next = self.clone();
        match action {
            CommentAction::AddComment { comment } => {
                if comment.text.trim().is_empty() {
                    return Err(CommentError::NoWords);
                }
                if !comment.is_kept() {
                    return Err(CommentError::NotATime);
                }
                if self.get(&comment.id).is_some() {
                    return Err(CommentError::CommentExists { id: comment.id.clone() });
                }
                if let Some(to) = comment.to.as_ref().filter(|to| self.get(to).is_none()) {
                    return Err(CommentError::NoSuchComment { id: to.clone() });
                }
                next.list.push(comment.clone());
                return Ok(Comments::from_parts(next.list));
            }
            CommentAction::EditComment { id, text, by } => {
                let text = text.trim();
                if text.is_empty() {
                    return Err(CommentError::NoWords);
                }
                next.own(id, by)?.text = text.to_string();
            }
            CommentAction::SetCommentDone { id, done, .. } => {
                // A reply is ticked with its comment.
                let comment = self
                    .thread(id)
                    .ok_or_else(|| CommentError::NoSuchComment { id: id.clone() })?
                    .comment;
                let id = comment.id.clone();
                next.find(&id)?.done = *done;
            }
            CommentAction::RemoveComment { id, by } => {
                next.own(id, by)?;
                next.list.retain(|comment| comment.id != *id);
                // A reply has its own author and place, just as when the
                // original is undone on another device.
                for reply in &mut next.list {
                    if reply.to.as_ref() == Some(id) {
                        reply.to = None;
                    }
                }
                next.sort();
            }
        }
        Ok(next)
    }

    fn find(&mut self, id: &CommentId) -> Result<&mut Comment, CommentError> {
        self.list
            .iter_mut()
            .find(|comment| comment.id == *id)
            .ok_or_else(|| CommentError::NoSuchComment { id: id.clone() })
    }

    fn own(&mut self, id: &CommentId, by: &Writer) -> Result<&mut Comment, CommentError> {
        let comment = self.find(id)?;
        if comment.by.id == by.id {
            Ok(comment)
        } else {
            Err(CommentError::NotYours {
                id: id.clone(),
                name: comment.by.name.clone(),
            })
        }
    }

    /// The actions that make these comments `to`, each as whoever wrote
    /// what it changes.
    #[must_use]
    pub fn actions_to(&self, to: &Comments) -> Vec<CommentAction> {
        let mut now = self.clone();
        let mut actions = Vec::new();
        let mut run = |now: &mut Comments, action: CommentAction| {
            // Never refused: what's named is there, and it's asked as its writer.
            if let Ok(next) = now.apply(&action) {
                *now = next;
                actions.push(action);
            }
        };
        for gone in &self.list {
            if to.get(&gone.id).is_none() && now.get(&gone.id).is_some() {
                let (id, by) = (gone.id.clone(), gone.by.clone());
                run(&mut now, CommentAction::RemoveComment { id, by });
            }
        }
        for comment in &to.list {
            let (id, by) = (comment.id.clone(), comment.by.clone());
            let alike = now.get(&id).map(|had| Comment {
                text: comment.text.clone(),
                done: comment.done,
                ..had.clone()
            });
            if alike.as_ref().is_some_and(|alike| alike != comment) {
                // More than its words and its tick: put in again, whole.
                let (id, by) = (id.clone(), now.get(&id).map_or_else(|| by.clone(), |had| had.by.clone()));
                run(&mut now, CommentAction::RemoveComment { id, by });
            }
            let Some(had) = now.get(&id).cloned() else {
                run(&mut now, CommentAction::AddComment { comment: comment.clone() });
                continue;
            };
            if had.text != comment.text {
                let (id, by, text) = (id.clone(), by.clone(), comment.text.clone());
                run(&mut now, CommentAction::EditComment { id, text, by });
            }
            if had.done != comment.done {
                let done = comment.done;
                run(&mut now, CommentAction::SetCommentDone { id, done, by });
            }
        }
        actions
    }
}

/// Everything anyone can do to the comments. As JSON
/// `{"action": "set_comment_done", "id": "c7f3k9x2m", "done": true, "by": {…}}`.
///
/// These are the document's: whoever sends one says who is writing and
/// when. An agent asks with [`ask::ReviewAction`] (`review.*`), which fills
/// those in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum CommentAction {
    /// Say something about a place in the song, or answer someone (`to`).
    AddComment { comment: Comment },
    /// Change the words of a comment or reply of one's own.
    EditComment { id: CommentId, text: String, by: Writer },
    /// Tick a comment off, or open it again. Anyone may.
    SetCommentDone { id: CommentId, done: bool, by: Writer },
    /// Remove one's own comment or reply. Replies stay at their original place.
    RemoveComment { id: CommentId, by: Writer },
}

impl CommentAction {
    /// Who does it.
    #[must_use]
    pub fn by(&self) -> &Writer {
        match self {
            CommentAction::AddComment { comment } => &comment.by,
            CommentAction::EditComment { by, .. } | CommentAction::SetCommentDone { by, .. } | CommentAction::RemoveComment { by, .. } => {
                by
            }
        }
    }

    /// Whether an agent does it: no step of the undo of the person whose
    /// window it runs in.
    #[must_use]
    pub fn is_an_agents(&self) -> bool {
        self.by().agent
    }
}

/// Why something about the comments was refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum CommentError {
    #[error("there's no comment {id}")]
    NoSuchComment { id: CommentId },
    #[error("comment {id} is there already")]
    CommentExists { id: CommentId },
    #[error("a comment needs words")]
    NoWords,
    #[error("that isn't a place in a song")]
    NotATime,
    #[error("that comment is {name}'s: only they change or remove it")]
    NotYours { id: CommentId, name: String },
    #[error("{why}")]
    NoSuchPlace { why: String },
    #[error("{why}")]
    NoOneTrack { why: String },
}

/// The JSON Schema of [`CommentAction`].
#[must_use]
pub fn comment_action_schema() -> schemars::Schema {
    schemars::schema_for!(CommentAction)
}
