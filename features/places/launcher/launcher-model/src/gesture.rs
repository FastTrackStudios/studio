//! A hold-type button (FILL, BUILD, STOP, STOP GROOVE, the ENDING's swell,
//! a HIT held) as one gesture, the same with a finger or a mouse:
//!
//! - pressed and held, it acts until let go;
//! - pressed and slid up past the lock mark ([`LOCK_DISTANCE`]), it LOCKS:
//!   the pointer lifts and it goes on, until LET GO in the dock;
//! - tapped (let go soon, not slid), it's its single press (the ending's
//!   whole end, one hit).
//!
//! While one is on (held or locked), its controls take the page's dock
//! ([`Dock`]).

/// How far up a press slides to lock, points.
pub const LOCK_DISTANCE: f64 = 64.0;
/// Shorter than this, unmoved, a press is a tap, milliseconds.
pub const TAP_MS: f64 = 300.0;

/// What a hold-type button is, for its dock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Dock {
    Fill,
    Build,
    Stop,
    Groove,
    Ending,
    Hit,
}

impl Dock {
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Dock::Fill => "Fill",
            Dock::Build => "Build",
            Dock::Stop => "Stop",
            Dock::Groove => "Stop groove",
            Dock::Ending => "Ending",
            Dock::Hit => "Hit",
        }
    }
}

/// Where a gesture is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Gesture {
    /// Down at `y` (points), at `at` (milliseconds); `armed`: slid past
    /// the lock mark, it locks when let go there.
    Held { y: f64, at: f64, armed: bool },
    /// Locked on: goes on with no pointer down.
    Locked,
}

/// What letting go (or LET GO) does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Release {
    /// A tap: the button's single press.
    Tap,
    /// The action ends.
    End,
    /// Slid past the mark: it stays on.
    Lock,
}

impl Gesture {
    /// Pressed at `y`, `at`.
    #[must_use]
    pub fn down(y: f64, at: f64) -> Gesture {
        Gesture::Held { y, at, armed: false }
    }

    /// The pointer at `y`: past the mark up, armed to lock; back under it,
    /// not.
    #[must_use]
    pub fn moved(self, now_y: f64) -> Gesture {
        match self {
            Gesture::Held { y, at, .. } => Gesture::Held {
                y,
                at,
                armed: y - now_y >= LOCK_DISTANCE,
            },
            Gesture::Locked => Gesture::Locked,
        }
    }

    /// How far toward the lock mark it's slid, 0 to 1 (for the mark).
    #[must_use]
    pub fn toward_lock(self, now_y: f64) -> f64 {
        match self {
            Gesture::Held { y, .. } => ((y - now_y) / LOCK_DISTANCE).clamp(0.0, 1.0),
            Gesture::Locked => 1.0,
        }
    }

    /// Let go at `at`: a tap, the end, or locked.
    #[must_use]
    pub fn up(self, at: f64) -> Release {
        match self {
            Gesture::Held { armed: true, .. } => Release::Lock,
            Gesture::Held { at: since, .. } if at - since < TAP_MS => Release::Tap,
            Gesture::Held { .. } | Gesture::Locked => Release::End,
        }
    }

    #[must_use]
    pub fn locked(self) -> bool {
        self == Gesture::Locked
    }
}
