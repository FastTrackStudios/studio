//! Fingers on the lanes: one pans, two pinch, a tap is a click.

use timeline_editing::scroll::pinch_step;

/// How far a finger wanders and is still a tap, px.
const TAP: f64 = 8.0;

type At = (f64, f64);

/// What the fingers ask for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Touched {
    Nothing,
    Tap(At),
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
    /// It has moved, or a second finger came: no tap.
    moved: bool,
}

impl Fingers {
    pub fn press(&mut self, id: i32, at: At) {
        self.down.retain(|(held, _)| *held != id);
        if self.down.is_empty() {
            (self.started, self.moved) = (Some(at), false);
        } else {
            self.moved = true;
        }
        self.down.push((id, at));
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

    pub fn lift(&mut self, id: i32) -> Touched {
        self.down.retain(|(held, _)| *held != id);
        match self.started.take_if(|_| self.down.is_empty()) {
            Some(at) if !self.moved => Touched::Tap(at),
            _ => Touched::Nothing,
        }
    }

    pub fn gone(&mut self) {
        *self = Fingers::default();
    }
}
