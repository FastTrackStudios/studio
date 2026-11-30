//! Every enum the text names by a word, both ways. Writing is an
//! exhaustive `match`, so a new variant doesn't compile until it has a
//! word; reading looks the word up among every variant.

use automation::{Mode, Shape};
use mixer::Monitoring;
use recording::LanePolicy;
use routing::Tap;
use tempo_map::TempoShape;

/// An enum written as one word.
pub trait Word: Sized + Copy + 'static {
    /// Every variant, for reading.
    const ALL: &'static [Self];
    /// What this kind of thing is called, in an error.
    const WHAT: &'static str;
    fn word(self) -> &'static str;

    fn from_word(word: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|value| value.word() == word)
    }
}

impl Word for Monitoring {
    const ALL: &'static [Self] = &[Monitoring::Off, Monitoring::On, Monitoring::Auto];
    const WHAT: &'static str = "monitoring (off, on or auto)";
    fn word(self) -> &'static str {
        match self {
            Monitoring::Off => "off",
            Monitoring::On => "on",
            Monitoring::Auto => "auto",
        }
    }
}

impl Word for Tap {
    const ALL: &'static [Self] = &[Tap::PostFader, Tap::PreFader, Tap::PreFx];
    const WHAT: &'static str = "a tap (post-fader, pre-fader or pre-fx)";
    fn word(self) -> &'static str {
        match self {
            Tap::PostFader => "post-fader",
            Tap::PreFader => "pre-fader",
            Tap::PreFx => "pre-fx",
        }
    }
}

impl Word for TempoShape {
    const ALL: &'static [Self] = &[TempoShape::Hold, TempoShape::Linear, TempoShape::Bezier];
    const WHAT: &'static str = "a tempo shape (hold, linear or bezier)";
    fn word(self) -> &'static str {
        match self {
            TempoShape::Hold => "hold",
            TempoShape::Linear => "linear",
            TempoShape::Bezier => "bezier",
        }
    }
}

impl Word for Shape {
    const ALL: &'static [Self] = &[
        Shape::Linear,
        Shape::Square,
        Shape::SlowStartEnd,
        Shape::FastStart,
        Shape::FastEnd,
        Shape::Bezier,
    ];
    const WHAT: &'static str = "a point shape (linear, square, slow-start-end, fast-start, fast-end or bezier)";
    fn word(self) -> &'static str {
        match self {
            Shape::Linear => "linear",
            Shape::Square => "square",
            Shape::SlowStartEnd => "slow-start-end",
            Shape::FastStart => "fast-start",
            Shape::FastEnd => "fast-end",
            Shape::Bezier => "bezier",
        }
    }
}

impl Word for Mode {
    const ALL: &'static [Self] = &[
        Mode::TrimRead,
        Mode::Read,
        Mode::Touch,
        Mode::Latch,
        Mode::LatchPreview,
        Mode::Write,
        Mode::Off,
    ];
    const WHAT: &'static str = "an automation mode (trim-read, read, touch, latch, latch-preview, write or off)";
    fn word(self) -> &'static str {
        match self {
            Mode::TrimRead => "trim-read",
            Mode::Read => "read",
            Mode::Touch => "touch",
            Mode::Latch => "latch",
            Mode::LatchPreview => "latch-preview",
            Mode::Write => "write",
            Mode::Off => "off",
        }
    }
}

impl Word for LanePolicy {
    const ALL: &'static [Self] = &[LanePolicy::LowestFree, LanePolicy::AlwaysNew];
    const WHAT: &'static str = "where takes go (lowest-free or always-new)";
    fn word(self) -> &'static str {
        match self {
            LanePolicy::LowestFree => "lowest-free",
            LanePolicy::AlwaysNew => "always-new",
        }
    }
}
