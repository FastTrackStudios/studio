//! The filters in the feedback loop: up to [`BANDS`], each on or off, with
//! a shape, a frequency, a gain, a Q, a slope and a pan. They sit after the
//! delay and before what comes back is recorded again, so every repeat is
//! filtered once more than the last.
//!
//! Their parameters are `delay::parameters`' ([`crate::id::FILTER_ON`] and
//! its neighbours, numbered from 1 by [`crate::numbered`]); this module is
//! what those numbers mean. What they do to sound, and the curve a panel
//! draws, are `delay-dsp`'s `loop_filter`.

/// How many filters the loop holds.
pub const BANDS: usize = 6;
/// Their frequencies' range, Hz.
pub const MIN_HZ: f64 = 20.0;
pub const MAX_HZ: f64 = 20_000.0;
/// Their gain's range either way, dB (bells and shelves).
pub const MAX_GAIN_DB: f64 = 24.0;
/// Their Q's range.
pub const MIN_Q: f64 = 0.1;
pub const MAX_Q: f64 = 24.0;
/// The Q a filter starts at: no bump at the corner.
pub const DEFAULT_Q: f64 = core::f64::consts::FRAC_1_SQRT_2;

/// What a filter does. Its place in [`Shape::ALL`] is its value
/// (persisted: only append).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Shape {
    LowCut,
    #[default]
    HighCut,
    Bell,
    LowShelf,
    HighShelf,
    BandPass,
    Notch,
}

impl Shape {
    pub const ALL: [Shape; 7] = [
        Shape::LowCut,
        Shape::HighCut,
        Shape::Bell,
        Shape::LowShelf,
        Shape::HighShelf,
        Shape::BandPass,
        Shape::Notch,
    ];
    pub const NAMES: [&str; 7] = ["Low Cut", "High Cut", "Bell", "Low Shelf", "High Shelf", "Band Pass", "Notch"];

    /// The shape value `at` picks; past the end, the last.
    #[must_use]
    pub fn from_index(at: usize) -> Shape {
        Shape::ALL[at.min(Shape::ALL.len() - 1)]
    }

    #[must_use]
    pub const fn to_index(self) -> usize {
        self as usize
    }

    /// Whether it lets the whole sound through and changes a part of it (a
    /// bell, a shelf, a notch), rather than picking a part out.
    #[must_use]
    pub const fn passes(self) -> bool {
        matches!(self, Shape::Bell | Shape::LowShelf | Shape::HighShelf | Shape::Notch)
    }

    /// Whether its gain does anything.
    #[must_use]
    pub const fn has_gain(self) -> bool {
        matches!(self, Shape::Bell | Shape::LowShelf | Shape::HighShelf)
    }
}

/// The slopes a filter picks from, dB an octave. A band pass spends half on
/// each side; a bell, a shelf and a notch get steeper sides.
pub const SLOPES: [u32; 6] = [6, 12, 18, 24, 36, 48];
pub const SLOPE_NAMES: [&str; 6] = ["6 dB", "12 dB", "18 dB", "24 dB", "36 dB", "48 dB"];
/// The slope a filter starts at (12 dB an octave), as an index into [`SLOPES`].
pub const DEFAULT_SLOPE: usize = 1;

/// How the filters are joined. Its place in [`Routing::NAMES`] is its value
/// (persisted: only append).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Routing {
    /// One into the next.
    #[default]
    Serial,
    /// All from the same input, summed.
    Parallel,
    /// Two chains: the odd ones on the left, the even ones on the right.
    PerChannel,
}

impl Routing {
    pub const NAMES: [&str; 3] = ["Serial", "Parallel", "Per Channel"];

    #[must_use]
    pub const fn from_index(at: usize) -> Routing {
        match at {
            0 => Routing::Serial,
            1 => Routing::Parallel,
            _ => Routing::PerChannel,
        }
    }
}

/// One filter as it's set.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Band {
    pub on: bool,
    pub shape: Shape,
    /// Its corner or its middle, Hz.
    pub hz: f64,
    /// dB; a cut, a band pass and a notch have none.
    pub gain_db: f64,
    pub q: f64,
    /// An index into [`SLOPES`].
    pub slope: usize,
    /// Which side it works on: 0 both, −1 the left only, 1 the right only.
    pub pan: f64,
}

/// Where the filters' frequencies start: a spread, all of them off.
pub const DEFAULT_HZ: [f64; BANDS] = [120.0, 400.0, 1_000.0, 2_500.0, 5_000.0, 10_000.0];
/// What each filter starts as.
pub const DEFAULT_SHAPES: [Shape; BANDS] = [Shape::LowCut, Shape::Bell, Shape::Bell, Shape::Bell, Shape::Bell, Shape::HighCut];

impl Band {
    /// Filter `at` (from 0) as a new delay has it: off.
    #[must_use]
    pub fn new(at: usize) -> Band {
        let at = at.min(BANDS - 1);
        Band {
            on: false,
            shape: DEFAULT_SHAPES[at],
            hz: DEFAULT_HZ[at],
            gain_db: 0.0,
            q: DEFAULT_Q,
            slope: DEFAULT_SLOPE,
            pan: 0.0,
        }
    }
}

/// How much of a filter panned to `pan` each side gets (left, right):
/// both in the middle, one at an end.
#[must_use]
pub fn sides(pan: f64) -> [f64; 2] {
    [(1.0 - pan).clamp(0.0, 1.0), (1.0 + pan).clamp(0.0, 1.0)]
}
