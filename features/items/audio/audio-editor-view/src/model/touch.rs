//! Fingers on the lanes: one pans, or carries the hit it came down on; two
//! pinch; a tap is a click, and a long one opens the menu.

use timeline_editing::scroll::pinch_step;

/// How far a finger wanders and is still a tap, px.
const TAP: f64 = 8.0;
/// How long a finger rests to be a long press, ms.
const LONG: f64 = 450.0;

type At = (f64, f64);

/// What the fingers ask for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Touched {
    Nothing,
    Tap(At),
    /// Rested, then lifted.
    Long(At),
    /// The hit it came down on, carried here from where it started.
    Carry {
        from: At,
        to: At,
    },
    /// And let go here.
    Drop(At),
    /// And let go of, for a second finger.
    Dropped,
    /// The lanes moved with the finger, by so much.
    Pan(f64, f64),
    /// Spread by so much across and down about `at`, and moved by `by`.
    Pinch {
        across: f64,
        down: f64,
        at: At,
        by: At,
    },
}

/// The fingers down.
#[derive(Debug, Clone, Default)]
pub struct Fingers {
    down: Vec<(i32, At)>,
    started: Option<At>,
    /// When the first came down, ms.
    since: f64,
    /// It has moved, or a second finger came: no tap.
    moved: bool,
    /// The first came down on a hit.
    on_hit: bool,
}

impl Fingers {
    /// A finger down at `now` ms, on a hit or not.
    pub fn press(&mut self, id: i32, at: At, now: f64, on_hit: bool) -> Touched {
        self.down.retain(|(held, _)| *held != id);
        let first = self.down.is_empty();
        self.down.push((id, at));
        if first {
            (self.started, self.since, self.moved, self.on_hit) = (Some(at), now, false, on_hit);
            return Touched::Nothing;
        }
        let carrying = self.moved && self.on_hit;
        (self.moved, self.on_hit) = (true, false);
        if carrying { Touched::Dropped } else { Touched::Nothing }
    }

    pub fn slide(&mut self, id: i32, at: At) -> Touched {
        let Some(n) = self.down.iter().position(|(held, _)| *held == id) else {
            return Touched::Nothing;
        };
        let was: Vec<At> = self.down.iter().map(|(_, at)| *at).collect();
        if let ([_], Some(started)) = (&was[..], self.started)
            && !self.moved
        {
            if (at.0 - started.0).hypot(at.1 - started.1) < TAP {
                return Touched::Nothing;
            }
            self.moved = true;
        }
        self.down[n].1 = at;
        if let Some(from) = self.started.filter(|_| self.on_hit) {
            return Touched::Carry { from, to: at };
        }
        match (&was[..], &self.down[..]) {
            ([from], [_]) => Touched::Pan(at.0 - from.0, at.1 - from.1),
            ([a, b, ..], [(_, c), (_, d), ..]) => {
                let step = pinch_step(*a, *b, *c, *d);
                Touched::Pinch {
                    across: step.sx,
                    down: step.sy,
                    at: step.mid,
                    by: (step.dx, step.dy),
                }
            }
            _ => Touched::Nothing,
        }
    }

    pub fn lift(&mut self, id: i32, at: At, now: f64) -> Touched {
        self.down.retain(|(held, _)| *held != id);
        match self.started.take_if(|_| self.down.is_empty()) {
            Some(started) if !self.moved && now - self.since >= LONG => Touched::Long(started),
            Some(started) if !self.moved => Touched::Tap(started),
            Some(_) if self.on_hit => Touched::Drop(at),
            _ => Touched::Nothing,
        }
    }

    pub fn gone(&mut self) {
        *self = Fingers::default();
    }
}
