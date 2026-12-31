//! The strip's gestures as plain values: a press, a drag and a wheel on it,
//! each the stretch of the song to look at.

use project::ProjectState;

/// How near an edge of the stretch on show takes hold of it, px: a mouse's
/// and a finger's.
pub const MOUSE: f64 = 5.0;
pub const FINGER: f64 = 14.0;
/// How far a press may wander and still be a click, px.
const STILL: f64 = 3.0;
/// Dragged this far up it's twice as near, px.
const TWICE: f64 = 60.0;
/// The shortest stretch the strip asks for, seconds.
pub const LEAST: f64 = 0.05;
/// The longest, in times the song's length.
const MOST: f64 = 2.0;
/// Two presses closer than this are one double press, ms.
const DOUBLE_MS: f64 = 400.0;
/// How many columns the song's busyness is counted in.
pub const COLUMNS: usize = 240;

/// A stretch of the song, seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stretch {
    pub from: f64,
    pub to: f64,
}

impl Stretch {
    #[must_use]
    pub fn length(self) -> f64 {
        self.to - self.from
    }

    #[must_use]
    pub fn middle(self) -> f64 {
        f64::midpoint(self.from, self.to)
    }

    /// As long, its middle at `at`: never before the song.
    #[must_use]
    fn about(self, at: f64) -> Stretch {
        let from = (at - self.length() / 2.0).max(0.0);
        Stretch {
            from,
            to: from + self.length(),
        }
    }

    /// `length` long about the same middle.
    #[must_use]
    fn sized(self, length: f64) -> Stretch {
        let from = (self.middle() - length / 2.0).max(0.0);
        Stretch { from, to: from + length }
    }
}

/// The strip: `wide` px for `length` seconds of song.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Strip {
    pub wide: f64,
    pub length: f64,
}

impl Strip {
    #[must_use]
    pub fn time_at(self, x: f64) -> f64 {
        x.clamp(0.0, self.wide) / self.wide.max(1.0) * self.length
    }

    #[must_use]
    pub fn x_of(self, at: f64) -> f64 {
        at / self.length.max(f64::EPSILON) * self.wide
    }

    fn kept(self, length: f64) -> f64 {
        length.clamp(LEAST, (self.length * MOST).max(LEAST))
    }
}

/// What of the stretch on show a press took hold of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Body,
    Start,
    End,
}

/// A press on the strip.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Press {
    part: Part,
    at: (f64, f64),
    /// What was on show then.
    shown: Stretch,
    moved: bool,
}

/// What a gesture asks for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Ask {
    /// Show this stretch.
    Look(Stretch),
    /// Play from here.
    Seek(f64),
}

/// The strip's pointer, from press to release.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Grip {
    held: Option<Press>,
    /// The last click: where and when, ms.
    clicked: Option<(f64, f64)>,
}

impl Grip {
    /// Pressed at `at` with `shown` on show. `slop`: how near an edge is on
    /// it. The second of a double press seeks there; one outside what's on
    /// show takes it there and holds it.
    pub fn press(&mut self, strip: Strip, shown: Stretch, at: (f64, f64), slop: f64, now_ms: f64) -> Option<Ask> {
        let (x, _) = at;
        if let Some((was, when)) = self.clicked.take()
            && now_ms - when < DOUBLE_MS
            && (x - was).abs() <= slop
        {
            self.held = None;
            return Some(Ask::Seek(strip.time_at(x)));
        }
        let (start, end) = (strip.x_of(shown.from), strip.x_of(shown.to));
        // A stretch too narrow for edges of its own is all body.
        let edges = end - start > slop * 3.0;
        let part = match x {
            x if edges && (x - start).abs() <= slop => Part::Start,
            x if edges && (x - end).abs() <= slop => Part::End,
            _ => Part::Body,
        };
        let outside = part == Part::Body && !(start - slop..=end + slop).contains(&x);
        let shown = if outside { shown.about(strip.time_at(x)) } else { shown };
        self.held = Some(Press {
            part,
            at,
            shown,
            moved: false,
        });
        outside.then_some(Ask::Look(shown))
    }

    /// Dragged to `at`: the body scrolls, up nearer and down further; an
    /// edge is where the view starts or ends.
    pub fn drag(&mut self, strip: Strip, at: (f64, f64)) -> Option<Ask> {
        let press = self.held.as_mut()?;
        let (across, down) = (at.0 - press.at.0, at.1 - press.at.1);
        if !press.moved && across.hypot(down) <= STILL {
            return None;
        }
        press.moved = true;
        let shown = press.shown;
        Some(Ask::Look(match press.part {
            Part::Start => Stretch {
                from: strip.time_at(at.0).min(shown.to - LEAST).max(0.0),
                ..shown
            },
            Part::End => Stretch {
                to: strip.time_at(at.0).max(shown.from + LEAST),
                ..shown
            },
            Part::Body => {
                // A drag mostly along the strip only scrolls.
                let near = if down.abs() > across.abs() / 4.0 { down } else { 0.0 };
                let sized = strip.kept(shown.length() * (near / TWICE).exp2());
                shown
                    .about(shown.middle() + across / strip.wide.max(1.0) * strip.length)
                    .sized(sized)
            }
        }))
    }

    /// Let go at `x`: a press that never moved was a click, what's on show
    /// centred there.
    pub fn release(&mut self, strip: Strip, x: f64, now_ms: f64) -> Option<Ask> {
        let press = self.held.take()?;
        if press.moved {
            return None;
        }
        self.clicked = Some((x, now_ms));
        (press.part == Part::Body).then(|| Ask::Look(press.shown.about(strip.time_at(x))))
    }

    /// The pointer was taken away.
    pub fn lift(&mut self) {
        self.held = None;
    }

    #[must_use]
    pub fn holds(&self) -> bool {
        self.held.is_some()
    }
}

/// A wheel turned `lines` over the strip at `x`: along the song, or
/// (`zooming`) nearer and further about the place under it.
#[must_use]
pub fn wheel(strip: Strip, shown: Stretch, x: f64, lines: f64, zooming: bool) -> Stretch {
    if !zooming {
        return shown.about(shown.middle() + lines * shown.length() / 8.0);
    }
    let at = strip.time_at(x).clamp(shown.from, shown.to);
    let length = strip.kept(shown.length() * (lines / 4.0).exp2());
    let from = (at - (at - shown.from) / shown.length().max(f64::EPSILON) * length).max(0.0);
    Stretch { from, to: from + length }
}

/// How long the strip is: the song, a little at least.
#[must_use]
pub fn length(project: &ProjectState) -> f64 {
    project.end().max(1.0)
}

/// How busy the song is along its `length`, [`COLUMNS`] of 0 to 1: how many
/// items play in each, of the most that do.
#[must_use]
pub fn busy(project: &ProjectState, length: f64) -> Vec<f64> {
    let columns = COLUMNS as f64;
    // One in where an item starts, one out after it ends.
    let mut turns = vec![0_i64; COLUMNS + 1];
    for item in project.items.all() {
        let column = |at: f64| (at / length * columns).clamp(0.0, columns);
        let first = column(item.position).floor() as usize;
        let past = (column(item.position + item.length).ceil() as usize).max(first + 1);
        if first < COLUMNS {
            turns[first] += 1;
            turns[past.min(COLUMNS)] -= 1;
        }
    }
    let playing: Vec<i64> = turns[..COLUMNS]
        .iter()
        .scan(0, |now, turn| {
            *now += turn;
            Some(*now)
        })
        .collect();
    let most = playing.iter().copied().max().unwrap_or(0).max(1);
    playing.into_iter().map(|now| now as f64 / most as f64).collect()
}

/// `busy` as one closed SVG path in a box [`COLUMNS`] wide and 1 tall, its
/// columns standing on the foot.
#[must_use]
pub fn path(busy: &[f64]) -> String {
    use std::fmt::Write as _;
    let mut path = String::from("M0 1");
    for (column, tall) in busy.iter().enumerate() {
        let top = 1.0 - tall;
        write!(path, "V{top:.3}H{}", column + 1).expect("a string takes it");
    }
    path.push_str("V1Z");
    path
}
