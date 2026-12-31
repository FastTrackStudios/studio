//! The zones and what each does to the points captured under them.

/// Which transform a zone performs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Zone {
    /// Values drawn toward the selection's highest.
    CompressTop,
    /// Values drawn toward the selection's lowest.
    CompressBottom,
    /// The range made bigger or smaller, its lowest kept.
    ScaleTop,
    /// The range made bigger or smaller, its highest kept.
    ScaleBottom,
    /// Points bunched toward one end, both ends kept.
    Warp,
    /// Times scaled about the right end.
    StretchLeft,
    /// Times scaled about the left end.
    StretchRight,
    /// Values ramped up or down at the left, the right end kept.
    TiltLeft,
    /// Values ramped up or down at the right, the left end kept.
    TiltRight,
    /// Every time moved by as much.
    Move,
}

impl Zone {
    pub const ALL: [Zone; 10] = [
        Zone::CompressTop,
        Zone::CompressBottom,
        Zone::ScaleTop,
        Zone::ScaleBottom,
        Zone::Warp,
        Zone::StretchLeft,
        Zone::StretchRight,
        Zone::TiltLeft,
        Zone::TiltRight,
        Zone::Move,
    ];

    /// Its mark's name: unique among the zones.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Zone::CompressTop => "compress-top",
            Zone::CompressBottom => "compress-bottom",
            Zone::ScaleTop => "scale-top",
            Zone::ScaleBottom => "scale-bottom",
            Zone::Warp => "warp",
            Zone::StretchLeft => "stretch-left",
            Zone::StretchRight => "stretch-right",
            Zone::TiltLeft => "tilt-left",
            Zone::TiltRight => "tilt-right",
            Zone::Move => "move",
        }
    }

    /// What it says on screen.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Zone::CompressTop | Zone::CompressBottom => "Compress",
            Zone::ScaleTop | Zone::ScaleBottom => "Scale",
            Zone::Warp => "Warp",
            Zone::StretchLeft | Zone::StretchRight => "Stretch",
            Zone::TiltLeft | Zone::TiltRight => "Tilt",
            Zone::Move => "Move",
        }
    }

    /// Whether it changes times (dragged across) rather than values
    /// (dragged up and down).
    #[must_use]
    pub fn is_in_time(self) -> bool {
        match self {
            Zone::Warp | Zone::StretchLeft | Zone::StretchRight | Zone::Move => true,
            Zone::CompressTop | Zone::CompressBottom | Zone::ScaleTop | Zone::ScaleBottom | Zone::TiltLeft | Zone::TiltRight => false,
        }
    }
}

/// How a value transform fades across the selection, turned with the wheel
/// while dragging: 0 is all of it alike; above 0 it grows toward the right,
/// below 0 toward the left.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Taper(pub f64);

impl Taper {
    pub const MOST: f64 = 4.0;

    /// Turned by `lines` notches; it stops at 0 on its way across.
    #[must_use]
    pub fn turned(self, lines: f64) -> Taper {
        let next = self.0 - lines * 0.25;
        if self.0 * next < 0.0 {
            return Taper(0.0);
        }
        Taper(next.clamp(-Self::MOST, Self::MOST))
    }

    /// How much of the transform is done at `x` (0 the left end, 1 the
    /// right); `middle`: most in the middle, none at the ends.
    fn at(self, x: f64, middle: bool) -> f64 {
        if middle {
            return (1.0 - (2.0 * x - 1.0).abs()).powf(self.0.abs().max(1.0));
        }
        if self.0 >= 0.0 { x.powf(self.0) } else { (1.0 - x).powf(-self.0) }
    }
}

/// A point: its time and value, in the editor's own units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pt {
    pub t: f64,
    pub value: f64,
}

/// What a gesture transforms: the points at the press, and the lowest and
/// highest a value may be.
#[derive(Clone, Debug, PartialEq)]
pub struct Capture {
    pub points: Vec<Pt>,
    range: (f64, f64),
    times: (f64, f64),
    values: (f64, f64),
}

impl Capture {
    /// None: fewer than two points, or all of them at one time.
    #[must_use]
    pub fn new(points: Vec<Pt>, range: (f64, f64)) -> Option<Capture> {
        let ends = |of: fn(&Pt) -> f64| {
            points
                .iter()
                .map(of)
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), at| (low.min(at), high.max(at)))
        };
        let (times, values) = (ends(|point| point.t), ends(|point| point.value));
        (points.len() > 1 && times.1 > times.0).then_some(Capture {
            points,
            range,
            times,
            values,
        })
    }

    /// Where a transform of values holds still: the selection's `edge`, or
    /// the range's when every value is alike (else nothing would move).
    fn pivot(&self, highest: bool) -> f64 {
        let (low, high) = if self.values.1 > self.values.0 { self.values } else { self.range };
        if highest { high } else { low }
    }
}

/// `cap` with `zone` dragged by `amount` of the box (right and up are
/// above 0), in the capture's order: values kept inside the range, times at
/// 0 or later.
#[must_use]
pub fn apply(zone: Zone, cap: &Capture, amount: f64, taper: Taper, middle: bool) -> Vec<Pt> {
    let (t0, t1) = cap.times;
    let span = t1 - t0;
    let valued = |change: &dyn Fn(f64, f64) -> f64| {
        cap.points
            .iter()
            .map(|point| Pt {
                t: point.t,
                value: change((point.t - t0) / span, point.value).clamp(cap.range.0, cap.range.1),
            })
            .collect()
    };
    let timed = |change: &dyn Fn(f64) -> f64| {
        cap.points
            .iter()
            .map(|point| Pt {
                t: change(point.t).max(0.0),
                value: point.value,
            })
            .collect()
    };
    // A bottom zone is pulled down as a top one is pulled up.
    let outward = |top: bool| if top { amount } else { -amount };
    match zone {
        Zone::CompressTop | Zone::CompressBottom => {
            let top = zone == Zone::CompressTop;
            let edge = cap.pivot(top);
            let by = outward(top).clamp(-1.0, 1.0);
            valued(&|x, value| value + (edge - value) * by * taper.at(x, middle))
        }
        Zone::ScaleTop | Zone::ScaleBottom => {
            let top = zone == Zone::ScaleTop;
            let still = cap.pivot(!top);
            let by = outward(top).max(-1.0);
            valued(&|x, value| still + (value - still) * (1.0 + by * taper.at(x, middle)))
        }
        Zone::TiltLeft | Zone::TiltRight => {
            let by = amount * (cap.range.1 - cap.range.0);
            valued(&|x, value| {
                let along = if zone == Zone::TiltLeft { 1.0 - x } else { x };
                value + by * along.powf(taper.0.exp2())
            })
        }
        Zone::Warp => timed(&|t| t0 + span * ((t - t0) / span).powf((-2.0 * amount).exp2())),
        Zone::StretchLeft => {
            let factor = (1.0 - amount).clamp(0.01, t1 / span);
            timed(&|t| t1 + (t - t1) * factor)
        }
        Zone::StretchRight => {
            let factor = (1.0 + amount).max(0.01);
            timed(&|t| t0 + (t - t0) * factor)
        }
        Zone::Move => {
            let by = (amount * span).max(-t0);
            timed(&|t| t + by)
        }
    }
}
