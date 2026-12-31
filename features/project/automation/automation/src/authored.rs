//! Who wrote a point (automation 16), and the one rule for how a write by
//! intent (a leveler, a plug-in's own lanes, an agent, a by-section move)
//! meets what's there: [`plan_authored`], and [`plan_authored_over`] for a
//! writer that says what span it owns (a plug-in, through the CLAP host
//! automation extension, which is only the wire format).

use alloc::{string::String, vec::Vec};

use curve::Point;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{AutomationError, Envelope, PointId};

/// Who wrote a point. A point with no author recorded is the user's.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Author {
    User,
    /// A plug-in writing its own lanes, by its block.
    Plugin(u64),
    /// A vocal or drum leveler.
    Leveler,
    /// An agent, by name.
    Agent(String),
    /// A move made section by section.
    Sections,
}

impl Envelope {
    /// Who wrote point `point`.
    #[must_use]
    pub fn author_of(&self, point: PointId) -> Author {
        self.authors.get(&point).cloned().unwrap_or(Author::User)
    }
}

/// `envelope` with `points` written by `author` over the span they cover
/// (their first point's time to their last's): what was in the span goes,
/// but with `keep_user_edits` the user's own points stay, each with the
/// stretch it shapes (from the point before it to the point after it, as
/// the envelope was), and the new points inside such a stretch are left
/// out, so a redraw plays as the user drew it. New points get new ids, and
/// `author`. Refused for points out of time order.
pub fn plan_authored(envelope: &Envelope, author: &Author, points: &[Point], keep_user_edits: bool) -> Result<Envelope, AutomationError> {
    if points.windows(2).any(|pair| pair[1].at < pair[0].at) {
        return Err(AutomationError::OutOfOrder);
    }
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return Ok(envelope.clone());
    };
    let (from, to) = (first.at, last.at);
    Ok(replaced(envelope, author, points, keep_user_edits, |at| at >= from && at <= to))
}

/// [`plan_authored`] over the span `[from, to)`, whether or not `points`
/// reach its ends: what was there goes, and a point outside it is left out.
pub fn plan_authored_over(
    envelope: &Envelope,
    author: &Author,
    span: core::ops::Range<f64>,
    points: &[Point],
    keep_user_edits: bool,
) -> Result<Envelope, AutomationError> {
    if points.windows(2).any(|pair| pair[1].at < pair[0].at) {
        return Err(AutomationError::OutOfOrder);
    }
    let points: Vec<Point> = points.iter().filter(|point| span.contains(&point.at)).copied().collect();
    Ok(replaced(envelope, author, &points, keep_user_edits, |at| span.contains(&at)))
}

/// `envelope` with what is `inside` replaced by `points`, by `author`.
fn replaced(envelope: &Envelope, author: &Author, points: &[Point], keep_user_edits: bool, inside: impl Fn(f64) -> bool) -> Envelope {
    // The user's points kept, and the stretches they shape.
    let mut kept: Vec<usize> = Vec::new();
    let mut shaped: Vec<(f64, f64)> = Vec::new();
    if keep_user_edits {
        for (n, (id, point)) in envelope.identified().enumerate() {
            if inside(point.at) && envelope.author_of(id) == Author::User {
                kept.push(n);
                let before = n.checked_sub(1).map_or(f64::NEG_INFINITY, |b| envelope.points[b].at);
                let after = envelope.points.get(n + 1).map_or(f64::INFINITY, |a| a.at);
                shaped.push((before, after));
            }
        }
    }
    let mut next = envelope.clone();
    let mut n = 0;
    let mut index = 0;
    while n < next.points.len() {
        let at = next.points[n].at;
        if inside(at) && !kept.contains(&index) {
            let (id, _) = next.remove(n);
            next.authors.remove(&id);
        } else {
            n += 1;
        }
        index += 1;
    }
    for point in points
        .iter()
        .filter(|point| !shaped.iter().any(|(a, b)| point.at > *a && point.at < *b))
    {
        let id = next.next_point_id();
        next.insert(id, *point);
        if *author != Author::User {
            next.authors.insert(id, author.clone());
        }
    }
    next
}

/// `envelope` without the points `author` wrote.
#[must_use]
pub fn plan_clear_authored(envelope: &Envelope, author: &Author) -> Envelope {
    let mut next = envelope.clone();
    let mut n = 0;
    while n < next.points.len() {
        let id = next.point_ids[n];
        if next.author_of(id) == *author {
            next.remove(n);
            next.authors.remove(&id);
        } else {
            n += 1;
        }
    }
    next
}
