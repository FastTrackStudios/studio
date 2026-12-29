//! What the list says of each comment, and which one is playing.

use comment::{Comment, CommentId, Comments, Thread, Writer};
use mix_wave::clock;

/// A comment about one moment is the playing one for this long, seconds.
const LASTS: f64 = 4.0;

/// A comment or a reply, as its row says it.
#[derive(Debug, Clone, PartialEq)]
pub struct Said {
    pub id: CommentId,
    pub who: String,
    /// What stands for them on a pin.
    pub letter: String,
    /// Everyone's own, the same on every device.
    pub colour: String,
    /// Written by whoever looks at it: theirs to change.
    pub own: bool,
    pub text: String,
}

impl Said {
    fn of(comment: &Comment, me: &Writer) -> Said {
        let own = comment.by.id == me.id;
        let who = if own { "You".to_owned() } else { comment.by.name.trim().to_owned() };
        Said {
            id: comment.id.clone(),
            letter: who
                .chars()
                .next()
                .map_or_else(|| "?".to_owned(), |first| first.to_uppercase().collect()),
            who,
            colour: theme::pages::writer_color(&comment.by.id, comment.by.agent).css(),
            own,
            text: comment.text.clone(),
        }
    }
}

/// A comment with the replies under it.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub said: Said,
    /// Seconds along the song.
    pub at: f64,
    /// Where its range ends.
    pub until: Option<f64>,
    pub done: bool,
    pub replies: Vec<Said>,
}

impl Row {
    fn of(thread: Thread, me: &Writer) -> Row {
        let comment = thread.comment;
        Row {
            said: Said::of(comment, me),
            at: comment.at.seconds,
            until: comment.until.map(|until| until.seconds),
            done: comment.done,
            replies: thread.replies.iter().map(|reply| Said::of(reply, me)).collect(),
        }
    }

    /// `0:45 – 0:54`, from the song's `start`.
    pub fn time(&self, start: f64) -> String {
        let from = clock(self.at - start);
        match self.until {
            Some(until) => format!("{from} – {}", clock(until - start)),
            None => from,
        }
    }

    /// Whether `id` is this comment or a reply under it.
    pub fn has(&self, id: &CommentId) -> bool {
        self.said.id == *id || self.replies.iter().any(|reply| reply.id == *id)
    }
}

/// The comments in song order, as `me` sees them.
pub fn rows(comments: &Comments, me: &Writer) -> Vec<Row> {
    comments.threads().map(|thread| Row::of(thread, me)).collect()
}

/// The comment heard at `seconds`: the range it's in, or the moment just
/// passed; of several, the one that began last.
pub fn playing(rows: &[Row], seconds: f64) -> Option<&Row> {
    let heard = |row: &&Row| row.at <= seconds + 1e-6 && seconds < row.until.unwrap_or(row.at + LASTS);
    rows.iter().rfind(heard)
}

/// The comment whose pin is nearest `seconds`, none further than `reach`.
pub fn nearest(rows: &[Row], seconds: f64, reach: f64) -> Option<&Row> {
    let far = |row: &Row| (row.at - seconds).abs();
    rows.iter().filter(|row| far(row) <= reach).min_by(|a, b| far(a).total_cmp(&far(b)))
}
