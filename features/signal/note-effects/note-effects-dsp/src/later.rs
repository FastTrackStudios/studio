//! Notes that start or end later than now: a strum's, an echo's, a gate's.

use midi::Turn;

use crate::CLOSE;

/// How many can be waiting. The last quarter is kept for ends, so what has
/// started can always be ended.
const MOST: usize = 1024;
const MOST_STARTS: usize = MOST / 4 * 3;

/// A note to start.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Strike {
    /// What it's ended by.
    pub tag: u32,
    pub channel: u8,
    pub key: u8,
    pub velocity: u8,
    pub turn: Option<Turn>,
}

/// When, on the core's own clock: a frame, or a place in quarter notes
/// (which a tempo change moves).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Due {
    Frame(u64),
    Quarter(f64),
}

/// A frame as both, to compare a [`Due`] with.
#[derive(Clone, Copy)]
pub(crate) struct Reached {
    frame: u64,
    quarter: f64,
}

impl Due {
    /// Everything due by frame `into` of a span that began at `frame` and
    /// `quarter`.
    pub(crate) fn by(frame: u64, quarter: f64, into: u32, per_frame: f64) -> Reached {
        Reached {
            frame: frame + u64::from(into),
            quarter: quarter + (f64::from(into) + CLOSE) * per_frame,
        }
    }

    fn reached(self, now: Reached) -> bool {
        match self {
            Due::Frame(frame) => frame <= now.frame,
            Due::Quarter(quarter) => quarter <= now.quarter,
        }
    }

    /// A frame after `self`.
    fn next(self, per_frame: f64) -> Due {
        match self {
            Due::Frame(frame) => Due::Frame(frame + 1),
            Due::Quarter(quarter) => Due::Quarter(quarter + per_frame),
        }
    }

    fn before(self, other: Due) -> bool {
        match (self, other) {
            (Due::Frame(a), Due::Frame(b)) => a < b,
            (Due::Quarter(a), Due::Quarter(b)) => a < b,
            // One note's start and end are always counted alike.
            _ => false,
        }
    }
}

pub(crate) struct Later {
    starts: Vec<(Due, Strike)>,
    ends: Vec<(Due, u32)>,
}

impl Later {
    pub(crate) fn new() -> Later {
        Later {
            starts: Vec::with_capacity(MOST_STARTS),
            ends: Vec::with_capacity(MOST),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.starts.is_empty() && self.ends.is_empty()
    }

    pub(crate) fn clear(&mut self) {
        self.starts.clear();
        self.ends.clear();
    }

    /// Start `strike` at `due`; with no room it isn't played.
    pub(crate) fn start(&mut self, due: Due, strike: Strike) {
        if self.starts.len() < MOST_STARTS {
            self.starts.push((due, strike));
        }
    }

    /// End `tag` at `due`, or a frame after it starts if that's later.
    /// `false`: there's no room.
    pub(crate) fn end(&mut self, due: Due, tag: u32, per_frame: f64) -> bool {
        if self.ends.len() == MOST {
            return false;
        }
        let start = self
            .starts
            .iter()
            .find(|(_, strike)| strike.tag == tag)
            .map(|(due, _)| due.next(per_frame));
        self.ends.push((start.filter(|start| due.before(*start)).unwrap_or(due), tag));
        true
    }

    pub(crate) fn will_start(&self, tag: u32) -> bool {
        self.starts.iter().any(|(_, strike)| strike.tag == tag)
    }

    /// Don't start `tag` after all: whether it was still to start.
    pub(crate) fn forget_start(&mut self, tag: u32) -> bool {
        let at = self.starts.iter().position(|(_, strike)| strike.tag == tag);
        at.map(|n| self.starts.remove(n)).is_some()
    }

    pub(crate) fn forget_starts(&mut self) {
        self.starts.clear();
    }

    /// The first frame something is due on, of a span that began at `frame`
    /// and `quarter`.
    pub(crate) fn next(&self, frame: u64, quarter: f64, per_frame: f64) -> Option<u32> {
        let starts = self.starts.iter().map(|(due, _)| *due);
        let all = starts.chain(self.ends.iter().map(|(due, _)| *due));
        all.map(|due| match due {
            Due::Frame(at) => u32::try_from(at.saturating_sub(frame)).unwrap_or(u32::MAX),
            Due::Quarter(at) => frame_of(at - quarter, per_frame),
        })
        .min()
    }

    pub(crate) fn take_start(&mut self, now: Reached) -> Option<Strike> {
        let at = self.starts.iter().position(|(due, _)| due.reached(now))?;
        Some(self.starts.remove(at).1)
    }

    pub(crate) fn take_end(&mut self, now: Reached) -> Option<u32> {
        let at = self.ends.iter().position(|(due, _)| due.reached(now))?;
        Some(self.ends.remove(at).1)
    }

    /// The next end, however far off.
    pub(crate) fn take_any_end(&mut self) -> Option<u32> {
        self.ends.pop().map(|(_, tag)| tag)
    }
}

/// The first frame at or past `quarters` on, at `per_frame` a frame.
pub(crate) fn frame_of(quarters: f64, per_frame: f64) -> u32 {
    if per_frame <= 0.0 {
        return u32::MAX;
    }
    // `as` holds it inside a u32: before now is now.
    (quarters / per_frame - CLOSE).ceil() as u32
}
