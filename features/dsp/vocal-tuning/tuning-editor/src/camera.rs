//! Where the editor looks: seconds of the song across, pitch up.

/// The closest zoom, pixels a second: a millisecond is two pixels.
pub const MAX_ZOOM: f64 = 2_000.0;
/// A semitone's height, pixels.
pub const ROW: (f64, f64) = (7.0, 160.0);
/// How far past the highest and lowest note it looks, in semitones.
const PAST: f64 = 12.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    /// The song's second at the left edge.
    pub from: f64,
    /// Pixels a second.
    pub zoom: f64,
    /// The pitch at the top edge, a MIDI note number.
    pub top: f64,
    /// Pixels a semitone.
    pub row: f64,
}

/// What there is to look at, and the room to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Extent {
    pub width: f64,
    pub height: f64,
    /// The first and last second.
    pub start: f64,
    pub end: f64,
    /// The lowest and highest pitch sung or played.
    pub low: f64,
    pub high: f64,
}

impl Extent {
    fn least_zoom(&self) -> f64 {
        (self.width.max(1.0) / ((self.end - self.start).max(0.05) * 1.1)).min(MAX_ZOOM)
    }
}

impl Camera {
    /// Every note from `from` to `to`, seconds, and `low` to `high`, pitches.
    #[must_use]
    pub fn on((from, to): (f64, f64), (low, high): (f64, f64), extent: &Extent) -> Camera {
        let row = (extent.height / (high - low + 3.0)).clamp(ROW.0, 40.0);
        let zoom = extent.width.max(1.0) / ((to - from).max(0.05) * 1.04);
        let middle = (low + high) / 2.0;
        Camera {
            from: (from + to) / 2.0 - extent.width / zoom / 2.0,
            zoom,
            top: middle + extent.height / row / 2.0,
            row,
        }
        .held(extent)
    }

    #[must_use]
    pub fn x_of(&self, at: f64) -> f64 {
        (at - self.from) * self.zoom
    }

    #[must_use]
    pub fn time_at(&self, x: f64) -> f64 {
        self.from + x / self.zoom
    }

    /// Where a pitch is: the middle of its semitone's row, on the note.
    #[must_use]
    pub fn y_of(&self, pitch: f64) -> f64 {
        (self.top - pitch) * self.row
    }

    #[must_use]
    pub fn pitch_at(&self, y: f64) -> f64 {
        self.top - y / self.row
    }

    /// Kept to what there is.
    #[must_use]
    pub fn held(self, extent: &Extent) -> Camera {
        let zoom = self.zoom.clamp(extent.least_zoom(), MAX_ZOOM);
        let row = self.row.clamp(ROW.0, ROW.1);
        let shown = extent.width / zoom;
        let (first, last) = (extent.start - shown * 0.05, extent.end - shown * 0.95);
        let from = if last <= first {
            (first + last) / 2.0
        } else {
            self.from.clamp(first, last)
        };
        let tall = extent.height / row;
        let (foot, head) = (extent.low - PAST + tall, extent.high + PAST);
        let top = if foot >= head {
            (foot + head) / 2.0
        } else {
            self.top.clamp(foot, head)
        };
        Camera { from, zoom, top, row }
    }

    /// Zoomed `factor` across, the second at `x` staying there.
    #[must_use]
    pub fn zoomed(self, factor: f64, x: f64, extent: &Extent) -> Camera {
        let zoom = (self.zoom * factor).clamp(extent.least_zoom(), MAX_ZOOM);
        Camera {
            from: self.time_at(x) - x / zoom,
            zoom,
            ..self
        }
        .held(extent)
    }

    /// Rows `factor` taller, the pitch at `y` staying there.
    #[must_use]
    pub fn rows_zoomed(self, factor: f64, y: f64, extent: &Extent) -> Camera {
        let row = (self.row * factor).clamp(ROW.0, ROW.1);
        Camera {
            top: self.pitch_at(y) + y / row,
            row,
            ..self
        }
        .held(extent)
    }

    /// Moved by pixels: right and down positive.
    #[must_use]
    pub fn scrolled(self, across: f64, down: f64, extent: &Extent) -> Camera {
        Camera {
            from: self.from + across / self.zoom,
            top: self.top - down / self.row,
            ..self
        }
        .held(extent)
    }

    /// Moved only if `at` isn't comfortably in view, and then to put it a
    /// quarter of the way in.
    #[must_use]
    pub fn showing(self, at: f64, extent: &Extent) -> Camera {
        let x = self.x_of(at);
        if (extent.width * 0.05..=extent.width * 0.9).contains(&x) {
            return self;
        }
        Camera {
            from: at - extent.width / self.zoom / 4.0,
            ..self
        }
        .held(extent)
    }

    /// Moved only as far up or down as shows `pitch`.
    #[must_use]
    pub fn reaching(self, pitch: f64, extent: &Extent) -> Camera {
        let tall = extent.height / self.row;
        let top = self.top.clamp(pitch + 1.5, (pitch - 1.5 + tall).max(pitch + 1.5));
        Camera { top, ..self }.held(extent)
    }
}
