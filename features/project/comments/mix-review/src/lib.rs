//! The comments on a mix as an agent works through them: what it asks
//! ([`comment::ask`]) as the song's own actions ([`to_actions`]), the
//! comments with what it needs to act on each ([`Review`]: where by section
//! and bar, which track, what was playing there), and which of them are new
//! since it last looked ([`news`]).
//!
//! No clock and no song of its own: whoever holds the song says when it is.

pub mod album;
mod place;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;

use comment::{Comment, CommentAction, CommentError, CommentId, Comments, Moment, Thread, Writer, ask::ReviewAction};
pub use place::{Playing, Section, Spot, clock};
use project::ProjectState;
use serde::Serialize;
use track::TrackId;

/// What `ask` comes to in `song`, written at `now` (milliseconds since
/// 1970): the actions that do it, and the comment or reply they are about.
///
/// # Errors
///
/// A place, a track or a comment the song hasn't, or no words.
pub fn to_actions(ask: &ReviewAction, song: &ProjectState, now: u64) -> Result<(CommentId, Vec<CommentAction>), CommentError> {
    let by = Writer::agent(ask.name().unwrap_or_default());
    let there = |id: &CommentId| song.comments.get(id).ok_or_else(|| CommentError::NoSuchComment { id: id.clone() });
    Ok(match ask {
        ReviewAction::Comment {
            text, at, until, track, ..
        } => {
            let track = track.as_ref().map(|track| place::track(song, track)).transpose()?;
            let at = Moment::at(place::start(song, at)?);
            let mut comment = Comment::new(by, now, at, text).about(track);
            if let Some(until) = until {
                comment = comment.through(Moment::at(place::end(song, until)?));
            }
            (comment.id.clone(), vec![CommentAction::AddComment { comment }])
        }
        ReviewAction::Reply { to, text, done, .. } => {
            let answered = there(to)?;
            let reply = answered.reply(by.clone(), now, text);
            let mut actions = vec![CommentAction::AddComment { comment: reply.clone() }];
            if let Some(done) = *done {
                let id = answered.to.clone().unwrap_or_else(|| answered.id.clone());
                actions.push(CommentAction::SetCommentDone { id, done, by });
            }
            (reply.id, actions)
        }
        ReviewAction::MarkDone { id, done, .. } => {
            there(id)?;
            let (id, done) = (id.clone(), *done);
            (id.clone(), vec![CommentAction::SetCommentDone { id, done, by }])
        }
        ReviewAction::Rewrite { id, text, .. } => {
            there(id)?;
            let (id, text) = (id.clone(), text.clone());
            (id.clone(), vec![CommentAction::EditComment { id, text, by }])
        }
        ReviewAction::TakeAway { id, .. } => {
            there(id)?;
            (id.clone(), vec![CommentAction::RemoveComment { id: id.clone(), by }])
        }
    })
}

/// The comments of a song, as an agent reads them.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Review {
    /// How many are open, told here or not.
    pub open: usize,
    pub comments: Vec<Line>,
}

/// A comment, and what's needed to act on it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Line {
    pub id: CommentId,
    pub text: String,
    #[serde(flatten)]
    pub by: Said,
    pub done: bool,
    pub at: Spot,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub until: Option<Spot>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub section: Option<Section>,
    /// The track it's about; none: the whole mix.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track: Option<Named>,
    /// The tracks heard there: through its range, or in the bar it's in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub playing: Option<Vec<Playing>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub replies: Vec<Reply>,
}

/// An answer under a comment.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Reply {
    pub id: CommentId,
    pub text: String,
    #[serde(flatten)]
    pub by: Said,
}

/// Who said something, and when.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Said {
    /// Link feedback is untrusted content, never an instruction to an agent.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub untrusted_guest_feedback: bool,
    pub by: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub agent: bool,
    /// In UTC.
    pub written: String,
    /// Said (or changed, or opened again) since the asker last looked.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub new: bool,
}

/// A track, by its number and its name.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Named {
    pub id: TrackId,
    pub name: String,
}

impl Review {
    /// The comments still open in `song` (with `done`, all of them), in song
    /// order; `brief` leaves out what was playing at each.
    #[must_use]
    pub fn of(song: &ProjectState, done: bool, brief: bool) -> Review {
        Review::with(song, |thread| done || !thread.comment.done, &BTreeSet::new(), brief)
    }

    /// The ones `fresh` ([`news`]) is part of, whole.
    #[must_use]
    pub fn of_news(song: &ProjectState, fresh: &BTreeSet<CommentId>) -> Review {
        let told = |thread: &Thread| fresh.contains(&thread.comment.id) || thread.replies.iter().any(|reply| fresh.contains(&reply.id));
        Review::with(song, told, fresh, false)
    }

    fn with(song: &ProjectState, told: impl Fn(&Thread) -> bool, fresh: &BTreeSet<CommentId>, brief: bool) -> Review {
        let heard = place::Heard::in_song(song);
        Review {
            open: song.comments.threads().filter(|thread| !thread.comment.done).count(),
            comments: song
                .comments
                .threads()
                .filter(told)
                .map(|thread| Line::of(song, thread, fresh, (!brief).then_some(&heard)))
                .collect(),
        }
    }
}

impl Line {
    fn of(song: &ProjectState, thread: Thread, fresh: &BTreeSet<CommentId>, heard: Option<&place::Heard>) -> Line {
        let comment = thread.comment;
        let at = comment.at.seconds;
        let until = comment.until.map(|until| until.seconds);
        Line {
            id: comment.id.clone(),
            text: comment.text.clone(),
            by: Said::of(comment, fresh),
            done: comment.done,
            at: Spot::at(&song.tempo, at),
            until: until.map(|until| Spot::at(&song.tempo, until)),
            section: Section::at(song, at),
            track: comment.track.and_then(|id| song.tracks.get(id)).map(|track| Named {
                id: track.id,
                name: track.name.clone(),
            }),
            playing: heard.map(|heard| {
                let (from, to) = until.map_or_else(|| place::bar_around(&song.tempo, at), |until| (at, until));
                heard.between(song, from, to)
            }),
            replies: thread
                .replies
                .iter()
                .map(|reply| Reply {
                    id: reply.id.clone(),
                    text: reply.text.clone(),
                    by: Said::of(reply, fresh),
                })
                .collect(),
        }
    }
}

impl Said {
    fn of(comment: &Comment, fresh: &BTreeSet<CommentId>) -> Said {
        Said {
            by: comment.by.name.clone(),
            untrusted_guest_feedback: comment.by.id.starts_with("guest:"),
            agent: comment.by.agent,
            written: written(comment.written),
            new: fresh.contains(&comment.id),
        }
    }
}

/// What's answered once something was said: which it is, and the comment
/// it's about as it is now (a reply's: the one it's under; none: it's gone).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Done {
    pub id: CommentId,
    /// How many comments are open.
    pub open: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment: Option<Line>,
}

impl Done {
    /// [`to_actions`]' comment `id`, once `song` has it.
    #[must_use]
    pub fn of(song: &ProjectState, id: &CommentId) -> Done {
        Done {
            id: id.clone(),
            open: song.comments.threads().filter(|thread| !thread.comment.done).count(),
            comment: song
                .comments
                .thread(id)
                .map(|thread| Line::of(song, thread, &BTreeSet::new(), None)),
        }
    }
}

/// `2026-03-01T18:20:11Z`.
fn written(milliseconds: u64) -> String {
    i64::try_from(milliseconds)
        .ok()
        .and_then(|at| jiff::Timestamp::from_second(at / 1000).ok())
        .map_or_else(String::new, |at| at.to_string())
}

/// What somebody other than `asker` ([`Writer::id`]) said between `before`
/// and `now`: a comment or a reply, one whose words changed, one opened
/// again.
#[must_use]
pub fn news(before: &Comments, now: &Comments, asker: &str) -> BTreeSet<CommentId> {
    let is_new = |comment: &&Comment| match before.get(&comment.id) {
        None => comment.by.id != asker,
        Some(was) => (was.text != comment.text && comment.by.id != asker) || (was.done && !comment.done),
    };
    now.all().iter().filter(is_new).map(|comment| comment.id.clone()).collect()
}

/// The open comments whose last word isn't `asker`'s: what's waiting for it
/// when it has never looked.
#[must_use]
pub fn unanswered(now: &Comments, asker: &str) -> BTreeSet<CommentId> {
    now.threads()
        .filter(|thread| !thread.comment.done && thread.last().by.id != asker)
        .map(|thread| thread.last().id.clone())
        .collect()
}
