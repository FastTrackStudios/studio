//! The row that writes: which moment or range what's written is about, and
//! what sending it does.
//!
//! The song plays on while someone types, so the moment is the one at which
//! they began ([`Writing::begin`]: the field pressed, or the first letter),
//! until it's sent or left empty.

use comment::{Comment, CommentAction, CommentId, Moment, Writer};
use mix_wave::clock;
use project::ProjectState;

use crate::list::Row;

/// A range as it's pressed.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Range {
    #[default]
    Not,
    /// Its start; it ends where the song is.
    From(f64),
    Through(f64, f64),
}

/// What the words will be.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum About {
    /// A comment on a place in the song.
    #[default]
    Place,
    /// A reply to a comment, to whoever's named.
    Reply(CommentId, String),
    /// One's own words, changed.
    Words(CommentId),
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Writing {
    pub text: String,
    about: About,
    range: Range,
    /// The moment it began, seconds along the song.
    began: Option<f64>,
}

impl Writing {
    /// Someone begins to write, the song at `at`.
    pub fn begin(&mut self, at: f64) {
        if self.began.is_none() {
            self.began = Some(at);
        }
    }

    /// The field is left: with nothing in it, nothing has begun.
    pub fn rest(&mut self) {
        if self.text.trim().is_empty() {
            self.began = None;
        }
    }

    /// The field says `text`, the song at `at`.
    pub fn typed(&mut self, text: String, at: f64) {
        if self.text.is_empty() {
            self.begin(at);
        }
        self.text = text;
    }

    /// Range pressed, the song at `at`: its start, then its end, then none.
    /// Words begun already are about their own moment on.
    pub fn press_range(&mut self, at: f64) {
        self.range = match self.range {
            Range::Not => Range::From(self.began.take().unwrap_or(at)),
            Range::From(from) => Range::Through(from.min(at), from.max(at)),
            Range::Through(..) => Range::Not,
        };
    }

    pub fn has_range(&self) -> bool {
        self.range != Range::Not
    }

    /// Whether it's about a place, not somebody's comment.
    pub fn is_new(&self) -> bool {
        self.about == About::Place
    }

    /// The moment, and a range's end, what's written now is about, the song
    /// at `at`.
    pub fn place(&self, at: f64) -> (f64, Option<f64>) {
        let now = self.began.unwrap_or(at);
        match self.range {
            Range::Not => (now, None),
            Range::From(from) => (from.min(now), Some(from.max(now))),
            Range::Through(from, to) => (from, Some(to)),
        }
    }

    /// The range that's being pressed, lit on the wave while it is, the song
    /// at `at`.
    pub fn lit(&self, at: f64) -> Option<(f64, f64)> {
        match (self.is_new() && self.has_range()).then(|| self.place(at)) {
            Some((from, Some(to))) => Some((from, to)),
            _ => None,
        }
    }

    /// A reply to `row` begins.
    pub fn reply(&mut self, row: &Row) {
        *self = Writing {
            about: About::Reply(row.said.id.clone(), row.replies.last().unwrap_or(&row.said).who.clone()),
            ..Writing::default()
        };
    }

    /// One's own words `text` are changed.
    pub fn change(&mut self, id: CommentId, text: String) {
        *self = Writing {
            text,
            about: About::Words(id),
            ..Writing::default()
        };
    }

    /// What the empty field asks for, the song at `at` and from `start`.
    pub fn asks(&self, at: f64, start: f64) -> String {
        match &self.about {
            About::Place => match self.place(at) {
                (at, None) => format!("Comment at {}", clock(at - start)),
                (from, Some(to)) => format!("From {} to {}", clock(from - start), clock(to - start)),
            },
            About::Reply(_, who) if who == "You" => "Reply".to_owned(),
            About::Reply(_, who) => format!("Reply to {who}"),
            About::Words(_) => String::new(),
        }
    }

    /// Sent by `me` at `today`, the song at `at`: what it does, and the
    /// comment to show. None while there's nothing to send.
    pub fn send(&mut self, song: &ProjectState, me: Writer, today: u64, at: f64) -> Option<(CommentId, CommentAction)> {
        let text = self.text.trim();
        if text.is_empty() {
            return None;
        }
        let said = match &self.about {
            About::Place => {
                let (from, to) = self.place(at);
                let comment = Comment::new(me, today, Moment::at(from), text);
                Some(to.map_or_else(|| comment.clone(), |to| comment.clone().through(Moment::at(to))))
            }
            About::Reply(to, _) => song.comments.get(to).map(|to| to.reply(me.clone(), today, text)),
            About::Words(id) => {
                let (id, text) = (id.clone(), text.to_owned());
                *self = Writing::default();
                return Some((id.clone(), CommentAction::EditComment { id, text, by: me }));
            }
        };
        // The comment was taken away meanwhile: the words stay, to be said
        // some other way.
        let Some(comment) = said else {
            self.about = About::Place;
            return None;
        };
        *self = Writing::default();
        Some((comment.id.clone(), CommentAction::AddComment { comment }))
    }
}
