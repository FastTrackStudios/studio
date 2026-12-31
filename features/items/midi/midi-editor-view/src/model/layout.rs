//! Where each part of the editor sits under its tool bar, and which part a
//! pointer is over.

/// The keyboard's width, pixels.
pub const KEYS_W: f64 = 56.0;
/// The ruler's height, pixels.
pub const RULER_H: f64 = 24.0;
/// The velocity lane's height, pixels.
pub const VELOCITY_H: f64 = 64.0;
/// A controller lane's height, pixels.
pub const LANE_H: f64 = 72.0;
/// A row of the tool bar, pixels: the bar is one, and more under it while
/// a panel is open.
pub const BAR_H: f64 = 28.0;
/// The size the editor lays out at until it's measured.
pub const UNMEASURED: (f64, f64) = (1280.0, 760.0);

/// The editor's body (all of it under the tool bar), `width` by `height`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    pub width: f64,
    pub height: f64,
    /// How tall the tool bar over it is.
    pub bar: f64,
    /// Whether a controller lane is shown.
    pub lane: bool,
}

/// A box: left, top, width, height, pixels.
pub type Area = (f64, f64, f64, f64);

/// What part of the editor a point is over, and the point inside that part.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Spot {
    Keys {
        y: f64,
    },
    Ruler {
        x: f64,
    },
    Roll {
        x: f64,
        y: f64,
    },
    Velocity {
        x: f64,
        y: f64,
    },
    Lane {
        x: f64,
        y: f64,
    },
    /// The corners left of the ruler and the lanes.
    Gutter,
}

impl Layout {
    fn lanes_h(&self) -> f64 {
        VELOCITY_H + if self.lane { LANE_H } else { 0.0 }
    }

    pub fn roll(&self) -> Area {
        (
            KEYS_W,
            RULER_H,
            (self.width - KEYS_W).max(0.0),
            (self.height - RULER_H - self.lanes_h()).max(0.0),
        )
    }

    pub fn keys(&self) -> Area {
        let (_, y, _, h) = self.roll();
        (0.0, y, KEYS_W, h)
    }

    pub fn ruler(&self) -> Area {
        (KEYS_W, 0.0, (self.width - KEYS_W).max(0.0), RULER_H)
    }

    pub fn velocity(&self) -> Area {
        let (x, y, w, h) = self.roll();
        (x, y + h, w, VELOCITY_H)
    }

    pub fn lane_area(&self) -> Option<Area> {
        let (x, y, w, h) = self.velocity();
        self.lane.then_some((x, y + h, w, LANE_H))
    }

    /// The part at `x`, `y` (the body's pixels), and where in it.
    pub fn locate(&self, x: f64, y: f64) -> Option<Spot> {
        let inside = |(left, top, w, h): Area| (left..left + w).contains(&x) && (top..top + h).contains(&y);
        let within = |(left, top, _, _): Area| (x - left, y - top);
        if !(0.0..self.width).contains(&x) || !(0.0..self.height).contains(&y) {
            return None;
        }
        Some(if inside(self.roll()) {
            let (x, y) = within(self.roll());
            Spot::Roll { x, y }
        } else if inside(self.keys()) {
            Spot::Keys { y: within(self.keys()).1 }
        } else if inside(self.ruler()) {
            Spot::Ruler { x: within(self.ruler()).0 }
        } else if inside(self.velocity()) {
            let (x, y) = within(self.velocity());
            Spot::Velocity { x, y }
        } else if let Some(lane) = self.lane_area().filter(|lane| inside(*lane)) {
            let (x, y) = within(lane);
            Spot::Lane { x, y }
        } else {
            Spot::Gutter
        })
    }
}
