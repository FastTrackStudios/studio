//! Which moment of the song is where on the wave, and what a finger does.

/// How much of the wave, from each edge, it fades over.
pub const EDGE: f64 = 0.16;
/// Something at a moment this far out of the wave, px, may still be seen.
const REACH: f64 = 90.0;
/// A finger moved this far, px, moves the song; less is a press.
const SLIDES: f64 = 6.0;

fn to_a_tenth(px: f64) -> f64 {
    (px * 10.0).round() / 10.0
}

/// What of the song is on the wave: the moment at the line, in the middle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    song: (f64, f64),
    at: f64,
    width: f64,
    scale: f64,
}

impl View {
    /// The `song`, from and to these seconds, at `at`, on a wave `width` px
    /// wide with `scale` px a second.
    pub fn new((start, end): (f64, f64), at: f64, width: f64, scale: f64) -> View {
        let end = end.max(start);
        // No finer than is seen: less moves, less is drawn again.
        let along = to_a_tenth((at.clamp(start, end) - start) * scale);
        View {
            song: (start, end),
            at: start + along / scale,
            width,
            scale,
        }
    }

    pub fn start(&self) -> f64 {
        self.song.0
    }

    pub fn end(&self) -> f64 {
        self.song.1
    }

    pub fn at(&self) -> f64 {
        self.at
    }

    pub fn width(&self) -> f64 {
        self.width
    }

    /// Where `seconds` are, px from the wave's left.
    pub fn x(&self, seconds: f64) -> f64 {
        to_a_tenth(self.width / 2.0 + (seconds - self.at) * self.scale)
    }

    /// The moment at `x`, inside the song.
    pub fn second(&self, x: f64) -> f64 {
        self.beside(self.at, x - self.width / 2.0)
    }

    /// The moment `by` px to the right of `seconds`, inside the song.
    fn beside(&self, seconds: f64, by: f64) -> f64 {
        (seconds + by / self.scale).clamp(self.song.0, self.song.1)
    }

    /// Whether something at `seconds` may be seen.
    pub fn sees(&self, seconds: f64) -> bool {
        (-REACH..=self.width).contains(&self.x(seconds))
    }

    /// How much of something at `x` is seen: all of it but near the edges.
    pub fn fade(&self, x: f64) -> f64 {
        let edge = (self.width * EDGE).max(1.0);
        (x.min(self.width - x) / edge).clamp(0.0, 1.0)
    }
}

/// A finger on the wave.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Finger {
    pub pointer: i32,
    /// Where it came down in the window, px.
    x: f64,
    /// The moment under it there.
    pub on: f64,
    /// Since it moves the song: from where it does, px, and the moment that
    /// was at the line then.
    slides: Option<(f64, f64)>,
}

impl Finger {
    pub fn new(pointer: i32, x: f64, on: f64) -> Finger {
        Finger {
            pointer,
            x,
            on,
            slides: None,
        }
    }

    pub fn slides(&self) -> bool {
        self.slides.is_some()
    }

    /// It is at `x` now: the moment it brings to the line, none while it's
    /// still a press.
    pub fn moved(&mut self, view: &View, x: f64) -> Option<f64> {
        let by = x - self.x;
        if self.slides.is_none() && by.abs() >= SLIDES {
            // It goes on from here, without a jump.
            self.slides = Some((self.x + SLIDES.copysign(by), view.at()));
        }
        self.slides.map(|(from, at)| view.beside(at, from - x))
    }
}
