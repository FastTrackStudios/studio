//! Where the editor looks: seconds across, lanes down, and how tall the
//! waveforms are drawn. Every zoom keeps what's under the pointer there.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The closest zoom: at 48 kHz, eight pixels a sample.
pub const MAX_ZOOM: f64 = 384_000.0;
/// A lane's height, pixels: from a strip to most of a screen.
pub const LANE: (f64, f64) = (18.0, 900.0);
/// How far waveforms are drawn over their size.
pub const GAIN: (f64, f64) = (0.25, 64.0);

/// Where the editor looks.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Camera {
    /// The project second at the lanes' left edge.
    pub from: f64,
    /// Pixels a second.
    pub zoom: f64,
    /// Pixels the lanes are scrolled down.
    pub top: f64,
    /// How tall a lane is, pixels.
    pub lane: f64,
    /// How tall waveforms are drawn: 1, full scale fills the lane.
    pub gain: f64,
}

/// What there is to look at, and the room to: the lanes' box in pixels, the
/// first and last second, how many lanes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Extent {
    pub width: f64,
    pub height: f64,
    pub start: f64,
    pub end: f64,
    pub lanes: u32,
}

impl Extent {
    /// The furthest out it zooms: everything, with a little room either side.
    fn least_zoom(&self) -> f64 {
        self.width.max(1.0) / ((self.end - self.start).max(0.05) * 1.1)
    }

    /// The shortest its lanes go: a strip, and never so short that there's
    /// empty room under the last.
    fn least_lane(&self) -> f64 {
        (self.height / f64::from(self.lanes.max(1))).clamp(LANE.0, LANE.1)
    }
}

impl Camera {
    /// Everything there is: every second across, every lane down.
    #[must_use]
    pub fn all(extent: &Extent) -> Camera {
        let lane = extent.height / f64::from(extent.lanes.max(1));
        Camera {
            from: 0.0,
            zoom: 1.0,
            top: 0.0,
            lane: lane.clamp(LANE.0 * 2.0, LANE.1),
            gain: 1.0,
        }
        .spanning(extent.start, extent.end, extent)
    }

    #[must_use]
    pub fn x_of(&self, at: f64) -> f64 {
        (at - self.from) * self.zoom
    }

    #[must_use]
    pub fn time_at(&self, x: f64) -> f64 {
        self.from + x / self.zoom
    }

    /// The seconds a box `width` wide shows.
    #[must_use]
    pub fn shown(&self, width: f64) -> (f64, f64) {
        (self.from, self.time_at(width))
    }

    /// Where lane `n`'s top is.
    #[must_use]
    pub fn y_of(&self, n: usize) -> f64 {
        n as f64 * self.lane - self.top
    }

    /// The lane under `y`, whether or not there is one that far down.
    #[must_use]
    pub fn lane_at(&self, y: f64) -> Option<usize> {
        let down = (y + self.top) / self.lane;
        (down >= 0.0).then_some(down as usize)
    }

    /// Kept to what there is.
    #[must_use]
    pub fn held(self, extent: &Extent) -> Camera {
        let zoom = self.zoom.clamp(extent.least_zoom().min(MAX_ZOOM), MAX_ZOOM);
        let lane = self.lane.clamp(extent.least_lane(), LANE.1);
        let shown = extent.width / zoom;
        // A twentieth of the view past either end, so an end can be worked on.
        let (first, last) = (extent.start - shown * 0.05, extent.end - shown * 0.95);
        let from = if last <= first {
            (first + last) / 2.0
        } else {
            self.from.clamp(first, last)
        };
        let most = (lane * f64::from(extent.lanes) - extent.height).max(0.0);
        Camera {
            from,
            zoom,
            top: self.top.clamp(0.0, most),
            lane,
            gain: self.gain.clamp(GAIN.0, GAIN.1),
        }
    }

    /// Zoomed `factor` across, the second at `x` staying there.
    #[must_use]
    pub fn zoomed(self, factor: f64, x: f64, extent: &Extent) -> Camera {
        let at = self.time_at(x);
        let zoom = (self.zoom * factor).clamp(extent.least_zoom().min(MAX_ZOOM), MAX_ZOOM);
        Camera {
            from: at - x / zoom,
            zoom,
            ..self
        }
        .held(extent)
    }

    /// Lanes `factor` taller, what's at `y` staying there.
    #[must_use]
    pub fn lanes_zoomed(self, factor: f64, y: f64, extent: &Extent) -> Camera {
        let lane = (self.lane * factor).clamp(extent.least_lane(), LANE.1);
        Camera {
            top: (self.top + y) / self.lane * lane - y,
            lane,
            ..self
        }
        .held(extent)
    }

    #[must_use]
    pub fn gained(self, factor: f64, extent: &Extent) -> Camera {
        Camera {
            gain: self.gain * factor,
            ..self
        }
        .held(extent)
    }

    /// Moved by pixels: right and down positive.
    #[must_use]
    pub fn scrolled(self, across: f64, down: f64, extent: &Extent) -> Camera {
        Camera {
            from: self.from + across / self.zoom,
            top: self.top + down,
            ..self
        }
        .held(extent)
    }

    /// `from` to `to` across the view, with a little room either side.
    #[must_use]
    pub fn spanning(self, from: f64, to: f64, extent: &Extent) -> Camera {
        let zoom = (extent.width / ((to - from).max(1e-6) * 1.04)).clamp(extent.least_zoom().min(MAX_ZOOM), MAX_ZOOM);
        let middle = (from + to) / 2.0;
        Camera {
            from: middle - extent.width / zoom / 2.0,
            zoom,
            ..self
        }
        .held(extent)
    }

    /// `at` in the middle, the zoom as it is.
    #[must_use]
    pub fn centred(self, at: f64, extent: &Extent) -> Camera {
        Camera {
            from: at - extent.width / self.zoom / 2.0,
            ..self
        }
        .held(extent)
    }

    /// Moved only if `at` isn't comfortably in view, and then to put it a
    /// quarter of the way in.
    #[must_use]
    pub fn showing(self, at: f64, extent: &Extent) -> Camera {
        let x = self.x_of(at);
        if x >= extent.width * 0.05 && x <= extent.width * 0.9 {
            return self;
        }
        Camera {
            from: at - extent.width / self.zoom / 4.0,
            ..self
        }
        .held(extent)
    }
}
