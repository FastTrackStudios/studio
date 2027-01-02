//! The arrangement by finger: what the fingers on the lanes mean.
//!
//! [`Fingers`] is told of each finger that comes, moves and goes, and says
//! what it is ([`Said`]): a tap, two taps, a rest, a scroll and the fling it
//! ends in, a pinch, a hold on what's selected, or a level slid along its
//! line. It knows nothing of what is drawn; the view says how what's under
//! the first finger can be taken ([`Holds`]), and does what's said with the
//! tools the mouse uses.
//!
//! **A scroll never moves an item.** What's under a finger is taken only
//! when the view says it can be (it's selected) *and* the finger was still
//! on it for [`HOLD_MS`]; a finger that moves sooner scrolls, whatever it
//! came down on. A level is taken only by a finger that sets off along its
//! line, at once or after a rest; one that sets off up or down scrolls, or
//! after a rest takes the track. A second finger lets go of
//! what was held, unchanged.

use tool::Point;

pub mod aim;
pub mod offers;
pub mod seen;

/// How long a finger is still on what's selected before a move takes it,
/// milliseconds: any sooner it's a scroll (UIKit waits as long).
pub const HOLD_MS: f64 = 150.0;
/// How long a finger rests to be a long press, milliseconds.
pub const REST_MS: u64 = 450;
/// How far a fingertip rolls and is still where it was, pixels.
pub const STILL_PX: f64 = 10.0;
/// How soon after a tap another makes two, milliseconds, and how near it.
pub const TWICE_MS: f64 = 300.0;
const TWICE_PX: f64 = 40.0;
/// How far two fingers spread or slide before it's said which they do, pixels.
const TELLS_PX: f64 = 8.0;
/// Fingers nearer than this along an axis are taken as this far apart
/// there, pixels: a pinch from nearly nothing isn't a leap.
const NEAREST_PX: f64 = 32.0;
/// A scroll that begins this much straighter than it is wide keeps to its
/// line, until it has gone [`LEAVES_PX`] off it.
const STRAIGHT: f64 = 2.5;
const LEAVES_PX: f64 = 36.0;
/// A finger that sets off this much more across than down goes along a
/// level's line.
const ALONG: f64 = 1.5;
/// What a lifted finger's speed is taken from, milliseconds before.
const RECENT_MS: f64 = 90.0;
/// The slowest that flings, pixels a millisecond.
const FLINGS: f64 = 0.12;

/// How what's under the first finger can be taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Holds {
    /// Only after a rest ([`REST_MS`]).
    #[default]
    Rested,
    /// It's selected: once the finger has been still on it for [`HOLD_MS`].
    Still,
    /// It's a level along a line: at once, by a finger that goes along it.
    Along,
}

/// What the fingers just said, at places in the window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Said {
    Nothing,
    /// One is down: ask [`Fingers::rested`] with this after [`REST_MS`].
    Wait(u32),
    /// What's drawn goes along by this much.
    Scrolled(Point),
    /// The scroll was let go at this speed, pixels a millisecond.
    Flung(Point),
    /// Two moved: what was under the middle of them at `from` is at `to`
    /// now, `across` and `down` times as wide and as tall.
    Pinched {
        across: f64,
        down: f64,
        from: Point,
        to: Point,
    },
    /// What's selected is taken, where the finger came down on it.
    Took(Point),
    /// A level is taken, by the finger that came down at `from` and goes
    /// along its line: it's at `to` now, and the level is already on its way.
    Slid {
        from: Point,
        to: Point,
    },
    /// It's held here now.
    Moved(Point),
    /// It's let go here.
    LetGo(Point),
    /// It's let go where it was: nothing is changed.
    Dropped,
    /// One rested here: a long press. Moved on from here, it takes what's
    /// under it ([`Said::Took`]), or slides a level it goes along.
    Rested(Point),
    Tapped(Point),
    /// The second of two taps, after [`Said::Tapped`] for the first.
    TappedTwice(Point),
}

/// Which way a pinch zooms, once it's told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Zooms {
    Untold,
    Across,
    Down,
}

/// The way a scroll keeps to.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Line {
    Free,
    /// Along it only, and how far it has strayed.
    Across(f64),
    Down(f64),
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Doing {
    #[default]
    Nothing,
    /// One is down since `since`, not moved yet. `holds`: how it can take
    /// what's under it. `stops`: it stopped a fling, and is no tap.
    Waiting {
        at: Point,
        since: f64,
        holds: Holds,
        stops: bool,
    },
    Scrolling {
        last: Point,
        line: Line,
    },
    Resting {
        at: Point,
        holds: Holds,
    },
    Holding {
        at: Point,
    },
    Pinching {
        spread: Point,
        middle: Point,
        zooms: Zooms,
    },
    /// Nothing more until they're all gone.
    Done,
}

/// The fingers on the lanes. One value for each view, kept between events.
#[derive(Debug, Clone, Default)]
pub struct Fingers {
    doing: Doing,
    turn: u32,
    /// The last tap: where, and when it lifted.
    tapped: Option<(Point, f64)>,
    /// Where the scrolling finger has just been.
    recent: Vec<(Point, f64)>,
}

fn middle(a: Point, b: Point) -> Point {
    Point {
        x: (a.x + b.x) / 2.0,
        y: (a.y + b.y) / 2.0,
    }
}

fn spread(a: Point, b: Point) -> Point {
    Point {
        x: (a.x - b.x).abs(),
        y: (a.y - b.y).abs(),
    }
}

/// Whether a finger from `a` to `b` goes along a level's line.
fn goes_along(a: Point, b: Point) -> bool {
    let gone = spread(a, b);
    gone.x > gone.y * ALONG
}

fn far(a: Point, b: Point) -> f64 {
    (a.x - b.x).hypot(a.y - b.y)
}

impl Fingers {
    /// The fingers down now, one of them just come, at `now` milliseconds.
    /// `holds`: how what's under the first can be taken; `stops`: the lanes
    /// were still flying, and this finger caught them.
    pub fn down(&mut self, fingers: &[Point], now: f64, holds: Holds, stops: bool) -> Said {
        self.turn = self.turn.wrapping_add(1);
        let was = self.doing;
        match *fingers {
            [] => Said::Nothing,
            [at] => {
                self.doing = Doing::Waiting {
                    at,
                    since: now,
                    holds,
                    stops,
                };
                Said::Wait(self.turn)
            }
            [a, b, ..] => {
                self.tapped = None;
                if was == Doing::Done {
                    return Said::Nothing;
                }
                self.doing = Doing::Pinching {
                    spread: spread(a, b),
                    middle: middle(a, b),
                    zooms: Zooms::Untold,
                };
                if matches!(was, Doing::Holding { .. }) {
                    Said::Dropped
                } else {
                    Said::Nothing
                }
            }
        }
    }

    /// [`REST_MS`] after [`Said::Wait`]`(turn)`: a long press, if that
    /// finger is where it was.
    pub fn rested(&mut self, turn: u32) -> Said {
        match self.doing {
            Doing::Waiting { at, holds, .. } if turn == self.turn => {
                self.doing = Doing::Resting { at, holds };
                self.tapped = None;
                Said::Rested(at)
            }
            _ => Said::Nothing,
        }
    }

    /// The fingers down now, where they've moved to.
    pub fn moved(&mut self, fingers: &[Point], now: f64) -> Said {
        let Some(&first) = fingers.first() else {
            return Said::Nothing;
        };
        match self.doing {
            Doing::Waiting { at, since, holds, .. } if far(at, first) > STILL_PX => {
                let (across, down) = ((first.x - at.x).abs(), (first.y - at.y).abs());
                let taken = match holds {
                    Holds::Still if now - since >= HOLD_MS => Some(Said::Took(at)),
                    Holds::Along if goes_along(at, first) => Some(Said::Slid { from: at, to: first }),
                    Holds::Rested | Holds::Still | Holds::Along => None,
                };
                if let Some(taken) = taken {
                    self.doing = Doing::Holding { at: first };
                    self.tapped = None;
                    return taken;
                }
                let line = if across > down * STRAIGHT {
                    Line::Across(0.0)
                } else if down > across * STRAIGHT {
                    Line::Down(0.0)
                } else {
                    Line::Free
                };
                self.scrolls(first, line, now);
                Said::Nothing
            }
            // A page that draws slowly sees a finger's first moves late: a
            // level it goes along is still what it came for, rested or not.
            Doing::Resting { at, holds } if far(at, first) > STILL_PX => {
                self.doing = Doing::Holding { at: first };
                if holds == Holds::Along && goes_along(at, first) {
                    Said::Slid { from: at, to: first }
                } else {
                    Said::Took(at)
                }
            }
            Doing::Holding { .. } => {
                self.doing = Doing::Holding { at: first };
                Said::Moved(first)
            }
            Doing::Scrolling { last, line } => {
                let by = Point {
                    x: first.x - last.x,
                    y: first.y - last.y,
                };
                let (by, line) = kept_to(line, by);
                self.doing = Doing::Scrolling { last: first, line };
                self.keep(first, now);
                Said::Scrolled(by)
            }
            Doing::Pinching {
                spread: was,
                middle: from,
                zooms,
            } => {
                // One has gone, and the other scrolls on from where it is.
                let &[a, b, ..] = fingers else {
                    self.scrolls(first, Line::Free, now);
                    return Said::Nothing;
                };
                self.pinched((was, from, zooms), (spread(a, b), middle(a, b)))
            }
            _ => Said::Nothing,
        }
    }

    fn pinched(&mut self, (was, from, zooms): (Point, Point, Zooms), (is, to): (Point, Point)) -> Said {
        let (wider, taller) = ((is.x - was.x).abs(), (is.y - was.y).abs());
        let zooms = match zooms {
            Zooms::Untold if wider.max(taller) > TELLS_PX && wider >= taller => Zooms::Across,
            Zooms::Untold if wider.max(taller) > TELLS_PX => Zooms::Down,
            told => told,
        };
        // Not told yet: they slide together, and the spread waits.
        if zooms == Zooms::Untold {
            if far(from, to) <= 1.0 {
                return Said::Nothing;
            }
            self.doing = Doing::Pinching {
                spread: was,
                middle: to,
                zooms,
            };
            return Said::Pinched {
                across: 1.0,
                down: 1.0,
                from,
                to,
            };
        }
        self.doing = Doing::Pinching {
            spread: is,
            middle: to,
            zooms,
        };
        let by = |was: f64, is: f64| is.max(NEAREST_PX) / was.max(NEAREST_PX);
        Said::Pinched {
            across: if zooms == Zooms::Across { by(was.x, is.x) } else { 1.0 },
            down: if zooms == Zooms::Down { by(was.y, is.y) } else { 1.0 },
            from,
            to,
        }
    }

    /// A finger has gone; `left` are still down.
    pub fn up(&mut self, left: usize, now: f64) -> Said {
        if left > 0 {
            // A pinch's other finger scrolls on once it moves; whatever else
            // was going on with more than one down is over.
            if !matches!(self.doing, Doing::Pinching { .. } | Doing::Scrolling { .. }) {
                self.doing = Doing::Done;
            }
            return Said::Nothing;
        }
        let was = std::mem::take(&mut self.doing);
        match was {
            Doing::Waiting { stops: true, .. } => Said::Nothing,
            // A busy page can deliver the lift before the long-press timer.
            Doing::Waiting { at, since, .. } if now - since >= REST_MS as f64 => {
                self.tapped = None;
                Said::Rested(at)
            }
            Doing::Waiting { at, .. } => {
                let first = self.tapped.take();
                if first.is_some_and(|(was, when)| now - when <= TWICE_MS && far(was, at) <= TWICE_PX) {
                    return Said::TappedTwice(at);
                }
                self.tapped = Some((at, now));
                Said::Tapped(at)
            }
            Doing::Holding { at } => Said::LetGo(at),
            Doing::Scrolling { line, .. } => {
                let speed = self.speed(now);
                let speed = match line {
                    Line::Free => speed,
                    Line::Across(_) => Point { y: 0.0, ..speed },
                    Line::Down(_) => Point { x: 0.0, ..speed },
                };
                if speed.x.hypot(speed.y) < FLINGS {
                    Said::Nothing
                } else {
                    Said::Flung(speed)
                }
            }
            Doing::Nothing | Doing::Resting { .. } | Doing::Pinching { .. } | Doing::Done => Said::Nothing,
        }
    }

    /// The fingers were taken away (a call, the system's own gesture).
    pub fn cancelled(&mut self) -> Said {
        self.turn = self.turn.wrapping_add(1);
        self.tapped = None;
        match std::mem::take(&mut self.doing) {
            Doing::Holding { .. } => Said::Dropped,
            _ => Said::Nothing,
        }
    }

    /// Whether a tap at `now` could still become two.
    #[must_use]
    pub fn may_tap_again(&self, now: f64) -> bool {
        self.tapped.is_some_and(|(_, when)| now - when <= TWICE_MS)
    }

    fn scrolls(&mut self, at: Point, line: Line, now: f64) {
        self.tapped = None;
        self.recent.clear();
        self.doing = Doing::Scrolling { last: at, line };
        self.keep(at, now);
    }

    fn keep(&mut self, at: Point, now: f64) {
        self.recent.retain(|(_, when)| now - when <= RECENT_MS);
        self.recent.push((at, now));
    }

    /// How fast the finger that lifted at `now` was going, pixels a
    /// millisecond: nothing when it had stopped first.
    fn speed(&self, now: f64) -> Point {
        let recent = || self.recent.iter().filter(|(_, when)| now - when <= RECENT_MS);
        match (recent().next(), recent().next_back()) {
            (Some((from, began)), Some((to, _))) if now - began > 1.0 => Point {
                x: (to.x - from.x) / (now - began),
                y: (to.y - from.y) / (now - began),
            },
            _ => Point { x: 0.0, y: 0.0 },
        }
    }
}

/// `by` along `line`, and the line it's on after: strayed far enough off a
/// straight one, it's free.
fn kept_to(line: Line, by: Point) -> (Point, Line) {
    match line {
        Line::Free => (by, line),
        Line::Across(off) if (off + by.y).abs() <= LEAVES_PX => (Point { y: 0.0, ..by }, Line::Across(off + by.y)),
        Line::Down(off) if (off + by.x).abs() <= LEAVES_PX => (Point { x: 0.0, ..by }, Line::Down(off + by.x)),
        Line::Across(_) | Line::Down(_) => (by, Line::Free),
    }
}

/// The lanes let go at a speed: they slow as a phone's own lists do.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fling {
    speed: Point,
}

/// How long a fling takes to lose most of its speed, milliseconds
/// (UIScrollView's normal rate, 0.998 a millisecond).
const SLOWS_MS: f64 = 500.0;
/// The speed it has stopped at, pixels a millisecond.
const STOPPED: f64 = 0.015;

impl Fling {
    /// From a finger lifted at `speed`, pixels a millisecond.
    #[must_use]
    pub fn new(speed: Point) -> Fling {
        Fling { speed }
    }

    /// How far it has gone `ms` after it was let go, pixels.
    #[must_use]
    pub fn gone(&self, ms: f64) -> Point {
        let far = SLOWS_MS * (1.0 - (-ms.max(0.0) / SLOWS_MS).exp());
        Point {
            x: self.speed.x * far,
            y: self.speed.y * far,
        }
    }

    /// Whether it has as good as stopped by `ms`.
    #[must_use]
    pub fn is_over(&self, ms: f64) -> bool {
        self.speed.x.hypot(self.speed.y) * (-ms.max(0.0) / SLOWS_MS).exp() < STOPPED
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: f64, y: f64) -> Point {
        Point { x, y }
    }

    /// One finger down at `at` and dragged to `to` in ten moves, the first
    /// `still` ms after it came, each 8 ms on: all it said.
    fn dragged(fingers: &mut Fingers, (at, to): (Point, Point), still: f64, holds: Holds) -> Vec<Said> {
        let mut said = vec![fingers.down(&[at], 0.0, holds, false)];
        for n in 1..=10 {
            let along = f64::from(n) / 10.0;
            let here = p(at.x + (to.x - at.x) * along, at.y + (to.y - at.y) * along);
            said.push(fingers.moved(&[here], still + 8.0 * f64::from(n)));
        }
        said
    }

    fn scrolled(said: &[Said]) -> Point {
        said.iter().fold(p(0.0, 0.0), |sum, said| match said {
            Said::Scrolled(by) => p(sum.x + by.x, sum.y + by.y),
            _ => sum,
        })
    }

    #[test]
    fn a_finger_that_moves_at_once_scrolls_and_never_takes_what_is_selected() {
        let mut fingers = Fingers::default();
        let said = dragged(&mut fingers, (p(200.0, 300.0), p(80.0, 180.0)), 20.0, Holds::Still);
        assert!(!said.iter().any(|said| matches!(said, Said::Took(_) | Said::Moved(_))), "{said:?}");
        let by = scrolled(&said);
        assert!(by.x < -90.0 && by.y < -90.0, "both ways: {by:?}");
        assert!(matches!(fingers.up(0, 108.0), Said::Flung(speed) if speed.x < -0.5 && speed.y < -0.5));
    }

    #[test]
    fn a_finger_still_on_what_is_selected_takes_it_from_where_it_came_down() {
        let mut fingers = Fingers::default();
        let said = dragged(&mut fingers, (p(200.0, 300.0), p(300.0, 300.0)), HOLD_MS, Holds::Still);
        assert_eq!(said.iter().filter(|said| matches!(said, Said::Took(_))).count(), 1);
        assert!(said.contains(&Said::Took(p(200.0, 300.0))), "{said:?}");
        assert!(!said.iter().any(|said| matches!(said, Said::Scrolled(_))));
        assert_eq!(fingers.up(0, 400.0), Said::LetGo(p(300.0, 300.0)));
    }

    #[test]
    fn as_long_a_wait_on_what_is_not_selected_still_scrolls() {
        let mut fingers = Fingers::default();
        let said = dragged(&mut fingers, (p(200.0, 300.0), p(300.0, 300.0)), HOLD_MS * 2.0, Holds::Rested);
        assert!(!said.iter().any(|said| matches!(said, Said::Took(_))));
        assert_eq!(scrolled(&said).x, 80.0, "all but the step that told it from a tap");
    }

    #[test]
    fn a_finger_along_a_level_takes_it_at_once_and_one_down_it_scrolls() {
        let mut fingers = Fingers::default();
        // Along, as a thumb goes: not quite level.
        let said = dragged(&mut fingers, (p(100.0, 300.0), p(180.0, 330.0)), 0.0, Holds::Along);
        assert_eq!(said.iter().filter(|said| matches!(said, Said::Slid { .. })).count(), 1);
        let slid = Said::Slid {
            from: p(100.0, 300.0),
            to: p(116.0, 306.0),
        };
        assert!(said.contains(&slid), "{said:?}");
        assert!(!said.iter().any(|said| matches!(said, Said::Scrolled(_))), "{said:?}");
        assert_eq!(fingers.up(0, 100.0), Said::LetGo(p(180.0, 330.0)));
        // Down, leaning, and evenly both ways, however long it was still.
        for (to, still) in [(p(105.0, 200.0), 0.0), (p(150.0, 200.0), 0.0), (p(180.0, 380.0), HOLD_MS * 2.0)] {
            let mut fingers = Fingers::default();
            let said = dragged(&mut fingers, (p(100.0, 300.0), to), still, Holds::Along);
            let taken = |said: &Said| matches!(said, Said::Slid { .. } | Said::Took(_) | Said::Moved(_));
            assert!(!said.iter().any(taken), "to {to:?}: {said:?}");
            assert!(scrolled(&said).y.abs() > 60.0, "to {to:?}: {said:?}");
        }
    }

    #[test]
    fn a_level_rested_on_first_still_slides_along_and_a_drag_off_it_takes_the_track() {
        let at = p(100.0, 50.0);
        let rested = |to: Point| {
            let mut fingers = Fingers::default();
            let Said::Wait(turn) = fingers.down(&[at], 0.0, Holds::Along, false) else {
                panic!("it waits");
            };
            assert_eq!(fingers.rested(turn), Said::Rested(at));
            fingers.moved(&[to], 600.0)
        };
        for to in [p(60.0, 50.0), p(140.0, 60.0)] {
            assert_eq!(rested(to), Said::Slid { from: at, to });
        }
        for to in [p(100.0, 20.0), p(110.0, 80.0)] {
            assert_eq!(rested(to), Said::Took(at), "the track, to {to:?}");
        }
    }

    #[test]
    fn a_second_finger_lets_go_of_what_was_held_unchanged() {
        let mut fingers = Fingers::default();
        dragged(&mut fingers, (p(200.0, 300.0), p(300.0, 300.0)), HOLD_MS, Holds::Still);
        assert_eq!(
            fingers.down(&[p(300.0, 300.0), p(100.0, 300.0)], 400.0, Holds::Rested, false),
            Said::Dropped
        );
    }

    #[test]
    fn a_nearly_level_scroll_keeps_its_row_until_it_means_to_leave_it() {
        let mut fingers = Fingers::default();
        let level = dragged(&mut fingers, (p(300.0, 300.0), p(100.0, 320.0)), 0.0, Holds::Rested);
        assert_eq!(scrolled(&level).y, 0.0);
        let mut said = Vec::new();
        for n in 1..=10 {
            said.push(fingers.moved(&[p(100.0, 320.0 + 10.0 * f64::from(n))], 100.0 + 8.0 * f64::from(n)));
        }
        assert!(scrolled(&said).y > 60.0, "turned down, it goes down: {said:?}");
    }

    #[test]
    fn a_finger_that_stops_before_it_lifts_flings_nothing() {
        let mut fingers = Fingers::default();
        dragged(&mut fingers, (p(300.0, 300.0), p(100.0, 300.0)), 0.0, Holds::Rested);
        assert_eq!(fingers.up(0, 400.0), Said::Nothing);
    }

    #[test]
    fn two_taps_near_and_soon_are_two_and_others_are_one_each() {
        let mut fingers = Fingers::default();
        let mut tap = |at: Point, now: f64| {
            fingers.down(&[at], now, Holds::Rested, false);
            fingers.up(0, now + 60.0)
        };
        assert_eq!(tap(p(50.0, 50.0), 0.0), Said::Tapped(p(50.0, 50.0)));
        assert_eq!(tap(p(60.0, 55.0), 200.0), Said::TappedTwice(p(60.0, 55.0)));
        assert_eq!(tap(p(60.0, 55.0), 400.0), Said::Tapped(p(60.0, 55.0)), "a third begins again");
        assert_eq!(tap(p(200.0, 55.0), 600.0), Said::Tapped(p(200.0, 55.0)), "elsewhere");
        assert_eq!(tap(p(200.0, 55.0), 1200.0), Said::Tapped(p(200.0, 55.0)), "late");
    }

    #[test]
    fn a_long_press_survives_a_late_timer_and_opens_only_once() {
        let mut fingers = Fingers::default();
        let at = p(20.0, 40.0);
        let Said::Wait(turn) = fingers.down(&[at], 0.0, Holds::Rested, false) else {
            panic!("timer")
        };
        assert_eq!(fingers.up(0, REST_MS as f64), Said::Rested(at));
        assert_eq!(fingers.rested(turn), Said::Nothing);
    }

    #[test]
    fn a_finger_that_catches_a_fling_is_no_tap() {
        let mut fingers = Fingers::default();
        fingers.down(&[p(50.0, 50.0)], 0.0, Holds::Rested, true);
        assert_eq!(fingers.up(0, 60.0), Said::Nothing);
    }

    #[test]
    fn a_long_press_says_so_once_and_moved_on_takes_what_is_under_it() {
        let mut fingers = Fingers::default();
        let Said::Wait(turn) = fingers.down(&[p(50.0, 50.0)], 0.0, Holds::Rested, false) else {
            panic!("it waits");
        };
        assert_eq!(fingers.moved(&[p(54.0, 51.0)], 100.0), Said::Nothing, "a fingertip rolls");
        assert_eq!(fingers.rested(turn), Said::Rested(p(50.0, 50.0)));
        assert_eq!(fingers.rested(turn), Said::Nothing);
        assert_eq!(fingers.moved(&[p(80.0, 50.0)], 600.0), Said::Took(p(50.0, 50.0)));
        assert_eq!(fingers.moved(&[p(90.0, 50.0)], 610.0), Said::Moved(p(90.0, 50.0)));
        assert_eq!(fingers.up(0, 620.0), Said::LetGo(p(90.0, 50.0)));
    }

    #[test]
    fn an_old_wait_is_nothing_to_the_next_finger() {
        let mut fingers = Fingers::default();
        let Said::Wait(turn) = fingers.down(&[p(50.0, 50.0)], 0.0, Holds::Rested, false) else {
            panic!("it waits");
        };
        fingers.up(0, 60.0);
        fingers.down(&[p(50.0, 50.0)], 400.0, Holds::Rested, false);
        assert_eq!(fingers.rested(turn), Said::Nothing);
    }

    /// Two fingers from `from` to `to` in ten moves: the zoom across and
    /// down, and how far the middle went.
    fn pinched(from: [Point; 2], to: [Point; 2]) -> (f64, f64, Point) {
        let mut fingers = Fingers::default();
        fingers.down(&from[..1], 0.0, Holds::Rested, false);
        fingers.down(&from, 10.0, Holds::Rested, false);
        let (mut across, mut down, mut slid) = (1.0, 1.0, p(0.0, 0.0));
        for n in 1..=10 {
            let along = f64::from(n) / 10.0;
            let at = |n: usize| p(from[n].x + (to[n].x - from[n].x) * along, from[n].y + (to[n].y - from[n].y) * along);
            if let Said::Pinched {
                across: wider,
                down: taller,
                from,
                to,
            } = fingers.moved(&[at(0), at(1)], 10.0 + 8.0 * f64::from(n))
            {
                across *= wider;
                down *= taller;
                slid = p(slid.x + to.x - from.x, slid.y + to.y - from.y);
            }
        }
        (across, down, slid)
    }

    #[test]
    fn two_fingers_zoom_the_time_or_the_rows_and_never_both() {
        let (across, down, _) = pinched([p(150.0, 300.0), p(250.0, 320.0)], [p(100.0, 295.0), p(300.0, 330.0)]);
        assert!((across - 2.0).abs() < 0.01 && down == 1.0, "{across} {down}");
        let (across, down, _) = pinched([p(200.0, 250.0), p(210.0, 350.0)], [p(195.0, 200.0), p(215.0, 400.0)]);
        assert!((down - 2.0).abs() < 0.01 && across == 1.0, "{across} {down}");
    }

    #[test]
    fn two_fingers_together_slide_the_lanes_and_zoom_nothing() {
        let (across, down, slid) = pinched([p(150.0, 300.0), p(250.0, 300.0)], [p(100.0, 340.0), p(200.0, 340.0)]);
        assert_eq!((across, down), (1.0, 1.0));
        assert!((slid.x + 50.0).abs() < 1e-9 && (slid.y - 40.0).abs() < 1e-9, "{slid:?}");
    }

    #[test]
    fn a_pinch_let_go_by_one_finger_scrolls_on_with_the_other() {
        let mut fingers = Fingers::default();
        fingers.down(&[p(100.0, 300.0)], 0.0, Holds::Rested, false);
        fingers.down(&[p(100.0, 300.0), p(200.0, 300.0)], 10.0, Holds::Rested, false);
        fingers.moved(&[p(80.0, 300.0), p(220.0, 300.0)], 20.0);
        assert_eq!(fingers.up(1, 30.0), Said::Nothing);
        assert_eq!(
            fingers.moved(&[p(220.0, 300.0)], 40.0),
            Said::Nothing,
            "no leap to the other finger"
        );
        assert_eq!(fingers.moved(&[p(210.0, 290.0)], 48.0), Said::Scrolled(p(-10.0, -10.0)));
    }

    #[test]
    fn a_fling_slows_and_stops() {
        let fling = Fling::new(p(-2.0, 0.0));
        let gone: Vec<f64> = [16.0, 32.0, 48.0].map(|ms| fling.gone(ms).x).into();
        assert!(gone[0] < 0.0 && gone[1] - gone[0] < 0.0 && (gone[2] - gone[1]).abs() < (gone[1] - gone[0]).abs());
        assert!(!fling.is_over(500.0) && fling.is_over(3000.0));
        assert!((fling.gone(10_000.0).x + 1000.0).abs() < 1.0);
    }
}
