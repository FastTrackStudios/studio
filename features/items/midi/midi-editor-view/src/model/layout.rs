//! Where each part of the editor sits under its tool bar, and which part a
//! pointer is over.

/// The keyboard's width, pixels.
pub const KEYS_W: f64 = 56.0;
/// The width of rows' names in its place.
pub const NAMES_W: f64 = 108.0;
/// The ruler's height, pixels.
pub const RULER_H: f64 = 24.0;
/// How tall a band of the song's chords or markers is, pixels.
pub const BAND_H: f64 = 16.0;
/// The velocity lane's height, pixels.
pub const VELOCITY_H: f64 = 64.0;
/// How much of the roll the lanes leave, pixels.
const LEAST_ROLL: f64 = 80.0;
/// How close to a lane's top a press takes hold of it to resize, pixels.
const TOP: f64 = 4.0;
/// A row of the tool bar, pixels: the bar is one, and more under it while
/// a panel is open.
pub const BAR_H: f64 = 28.0;
/// The size the editor lays out at until it's measured.
pub const UNMEASURED: (f64, f64) = (1280.0, 760.0);

/// The editor's body (all of it under the tool bar), `width` by `height`.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub width: f64,
    pub height: f64,
    /// How wide the keys down the left are.
    pub keys: f64,
    /// How tall the tool bar over it is.
    pub bar: f64,
    /// How tall the ruler and the velocities are: neither in an item of
    /// the arrangement.
    pub ruler: f64,
    pub velocity: f64,
    /// How tall the song's bands under the ruler are, together.
    pub bands: f64,
    /// How tall the staff between them and the roll is; 0: not shown.
    pub staff: f64,
    /// How tall each lane under the velocities is.
    pub lanes: Vec<f64>,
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
    /// On the staff over the roll.
    Staff {
        x: f64,
        y: f64,
    },
    Velocity {
        x: f64,
        y: f64,
    },
    /// In the `lane`th lane.
    Lane {
        lane: usize,
        x: f64,
        y: f64,
    },
    /// On the `lane`th lane's top edge.
    LaneTop {
        lane: usize,
    },
    /// The `lane`th lane's name.
    LaneName {
        lane: usize,
    },
    /// The corners left of the ruler and the velocities, and the bands.
    Gutter,
}

impl Layout {
    fn lanes_h(&self) -> f64 {
        self.velocity + self.lanes.iter().sum::<f64>()
    }

    /// How tall what's between the tool bar and the roll is.
    pub fn over_roll(&self) -> f64 {
        self.ruler + self.bands + self.staff
    }

    /// The staff over the roll.
    pub fn staff_area(&self) -> Area {
        (self.keys, self.ruler + self.bands, (self.width - self.keys).max(0.0), self.staff)
    }

    pub fn roll(&self) -> Area {
        (
            self.keys,
            self.over_roll(),
            (self.width - self.keys).max(0.0),
            (self.height - self.over_roll() - self.lanes_h()).max(0.0),
        )
    }

    pub fn keys_area(&self) -> Area {
        let (_, y, _, h) = self.roll();
        (0.0, y, self.keys, h)
    }

    pub fn ruler(&self) -> Area {
        (self.keys, 0.0, (self.width - self.keys).max(0.0), self.ruler)
    }

    pub fn velocity(&self) -> Area {
        let (x, y, w, h) = self.roll();
        (x, y + h, w, self.velocity)
    }

    /// `lanes` as tall as there's room for under a roll, all by as much.
    #[must_use]
    pub fn fitted(height: f64, lanes: impl Iterator<Item = f64> + Clone) -> Vec<f64> {
        let room = (height - RULER_H - VELOCITY_H - LEAST_ROLL).max(0.0);
        let wanted: f64 = lanes.clone().sum();
        let by = if wanted > room { room / wanted } else { 1.0 };
        lanes.map(|lane| (lane * by).floor()).collect()
    }

    /// The lanes, top first.
    pub fn lane_areas(&self) -> impl Iterator<Item = Area> + '_ {
        let (x, y, w, h) = self.velocity();
        self.lanes.iter().scan(y + h, move |top, height| {
            let area = (x, *top, w, *height);
            *top += height;
            Some(area)
        })
    }

    /// The part at `x`, `y` (the body's pixels), and where in it.
    pub fn locate(&self, x: f64, y: f64) -> Option<Spot> {
        let inside = |(left, top, w, h): Area| (left..left + w).contains(&x) && (top..top + h).contains(&y);
        let within = |(left, top, _, _): Area| (x - left, y - top);
        if !(0.0..self.width).contains(&x) || !(0.0..self.height).contains(&y) {
            return None;
        }
        let on_top = |(_, top, _, _): Area| (y - top).abs() <= TOP;
        if let Some(lane) = self.lane_areas().position(on_top) {
            return Some(Spot::LaneTop { lane });
        }
        Some(if inside(self.roll()) {
            let (x, y) = within(self.roll());
            Spot::Roll { x, y }
        } else if inside(self.keys_area()) {
            Spot::Keys {
                y: within(self.keys_area()).1,
            }
        } else if inside(self.ruler()) {
            Spot::Ruler { x: within(self.ruler()).0 }
        } else if inside(self.staff_area()) {
            let (x, y) = within(self.staff_area());
            Spot::Staff { x, y }
        } else if inside(self.velocity()) {
            let (x, y) = within(self.velocity());
            Spot::Velocity { x, y }
        } else if let Some((lane, area)) = self
            .lane_areas()
            .enumerate()
            .find(|(_, (_, top, _, h))| (*top..top + h).contains(&y))
        {
            let (x, y) = within(area);
            if x < 0.0 {
                Spot::LaneName { lane }
            } else {
                Spot::Lane { lane, x, y }
            }
        } else {
            Spot::Gutter
        })
    }
}
