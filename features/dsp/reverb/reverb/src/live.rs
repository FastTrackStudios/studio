//! What a panel draws of a reverb over time: how long each part of the tail
//! rings, on an axis even in proportion.

/// Where the axis starts, s.
pub const SOONEST_S: f64 = 0.02;
/// How far it may go, s, and what each is called.
pub const SHOWN_S: [f64; 4] = [2.0, 8.0, 30.0, 120.0];
pub const SHOWN_LABELS: [&str; 4] = ["2 s", "8 s", "30 s", "2 min"];
/// The one a panel starts with.
pub const FIRST_SHOWN: usize = 1;

/// What a tail that holds for ever reads, s: the longest there is on the
/// axis.
pub const FOR_EVER_S: f64 = 120.0;

/// The feed a panel makes of a reverb's spectrum: [`RIDGES`] rows of
/// [`POINTS`], how high each moment of the tail still stands at each
/// frequency (0 to 1), the latest first.
pub const PAST: &str = "tail_past";
pub const RIDGES: usize = 14;
pub const POINTS: usize = 120;
