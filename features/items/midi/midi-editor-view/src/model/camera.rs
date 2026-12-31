//! Where the piano roll looks: content ticks across, pitches down, both
//! zoomed and scrolled. Pixels are the roll's own (0, 0 at its top left).

use super::TPQ;

/// The fewest and most pixels a quarter note is drawn.
pub const ZOOM: (f64, f64) = (4.0, 2000.0);
/// The shortest and tallest a key's row is drawn, pixels.
pub const ROW: (f64, f64) = (4.0, 40.0);
/// The shortest and tallest a named row opens, pixels.
const NAMED: (f64, f64) = (18.0, 28.0);
/// MIDI's pitches: 0 to 127, a row each.
pub const PITCHES: f64 = 128.0;

/// The roll's view: view state, this window's only.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    /// Pixels a quarter note.
    pub zoom: f64,
    /// Pixels a key's row is tall.
    pub row: f64,
    /// The content tick at the roll's left edge, `first` or more.
    pub left: f64,
    /// The pitch line at the roll's top edge: 128 puts 127's row first.
    pub top: f64,
    /// How many rows there are: [`PITCHES`], or a note map's lines.
    pub lines: f64,
    /// The least `left` can be: 0, or where another open item starts before it.
    pub first: f64,
}

impl Default for Camera {
    fn default() -> Camera {
        Camera {
            zoom: 80.0,
            row: 12.0,
            left: 0.0,
            top: 96.0,
            lines: PITCHES,
            first: 0.0,
        }
    }
}

impl Camera {
    /// Where content tick `ticks` is across the roll, pixels.
    pub fn x_of(&self, ticks: f64) -> f64 {
        (ticks - self.left) / TPQ * self.zoom
    }

    /// The content tick at `x` pixels across: [`Camera::x_of`]'s inverse.
    pub fn ticks_at(&self, x: f64) -> f64 {
        self.left + x * TPQ / self.zoom
    }

    /// The top of `pitch`'s row, pixels down the roll.
    pub fn y_of(&self, pitch: u8) -> f64 {
        (self.top - f64::from(pitch) - 1.0) * self.row
    }

    /// The pitch whose row is at `y` pixels down, if it's one (0 to 127).
    pub fn pitch_at(&self, y: f64) -> Option<u8> {
        let pitch = (self.top - y / self.row).ceil() - 1.0;
        (0.0..self.lines).contains(&pitch).then_some(pitch as u8)
    }

    /// Zoomed across by `factor`, the tick under `x` staying there; the zoom
    /// kept inside [`ZOOM`], never scrolled before the content.
    pub fn zoom_around(self, factor: f64, x: f64) -> Camera {
        let at = self.ticks_at(x);
        let zoom = (self.zoom * factor).clamp(ZOOM.0, ZOOM.1);
        Camera {
            zoom,
            left: (at - x * TPQ / zoom).max(self.first),
            ..self
        }
    }

    /// Rows made taller by `factor`, the pitch under `y` staying there, in
    /// a roll `height` pixels tall.
    pub fn rows_around(self, factor: f64, y: f64, height: f64) -> Camera {
        let at = self.top - y / self.row;
        let row = (self.row * factor).clamp(ROW.0, ROW.1);
        Camera {
            row,
            top: at + y / row,
            ..self
        }
        .held(height)
    }

    /// Scrolled `dx` pixels right and `dy` pixels down, in a roll `height`
    /// pixels tall.
    pub fn scrolled(self, dx: f64, dy: f64, height: f64) -> Camera {
        Camera {
            left: (self.left + dx * TPQ / self.zoom).max(self.first),
            top: self.top - dy / self.row,
            ..self
        }
        .held(height)
    }

    /// This one moved as little as shows tick `at` and `row`, in a roll
    /// `width` by `height`; the same when they're shown.
    #[must_use]
    pub fn showing(self, (at, row): (f64, u8), (width, height): (f64, f64)) -> Camera {
        // A little of what's round it with it.
        let room = (width * 0.1).min(48.0);
        let x = self.x_of(at);
        let dx = if x < 0.0 {
            x - room
        } else if x > width - room {
            x - (width - room)
        } else {
            0.0
        };
        let y = self.y_of(row);
        let dy = if y < 0.0 { y } else { (y + self.row - height).max(0.0) };
        if dx == 0.0 && dy == 0.0 {
            return self;
        }
        self.scrolled(dx, dy, height)
    }

    /// The pitch or line whose row is nearest `y` pixels down.
    pub fn row_near(&self, y: f64) -> u8 {
        let last = (self.lines - 1.0).max(0.0);
        self.pitch_at(y).unwrap_or(if y < 0.0 { last as u8 } else { 0 })
    }

    /// Kept so the rows fill `height`: never above the first, never below the last.
    pub fn held(self, height: f64) -> Camera {
        let shown = height / self.row;
        let top = if shown >= self.lines {
            self.lines
        } else {
            self.top.clamp(shown, self.lines)
        };
        Camera { top, ..self }
    }

    /// A camera showing ticks `start` to `end` and pitches `low` to `high`
    /// in a roll `width` by `height`: what an editor opens on.
    pub fn fitting(start: i64, end: i64, low: u8, high: u8, width: f64, height: f64) -> Camera {
        let quarters = ((end - start).max(1) as f64 / TPQ).max(1.0);
        let zoom = (width * 0.94 / quarters).clamp(ZOOM.0, ZOOM.1);
        let rows = f64::from(high.saturating_sub(low)) + 9.0;
        let row = (height / rows).clamp(ROW.0, Camera::default().row.max(ROW.0));
        let middle = (f64::from(low) + f64::from(high) + 1.0) / 2.0;
        let left = (start as f64 - width * 0.03 * TPQ / zoom).max(0.0);
        Camera {
            zoom,
            row,
            left,
            top: middle + height / row / 2.0,
            lines: PITCHES,
            first: 0.0,
        }
        .held(height)
    }

    /// This one over `lines` rows of names, all in `height` pixels when
    /// they can be read there.
    pub fn over(self, lines: usize, height: f64) -> Camera {
        let lines = lines as f64;
        Camera {
            row: (height / lines.max(1.0)).floor().clamp(NAMED.0, NAMED.1),
            top: lines,
            lines,
            ..self
        }
    }
}
