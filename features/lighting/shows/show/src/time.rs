//! Where a cue sits in a song: bars and beats, or a place relative to a
//! section. Moved here from `song-map` (`Bars`, `Position`); resolving a
//! position against a song map stays there (`song_map::Resolve`).

use alloc::string::{String, ToString};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A position in a song, in bars and beats, counted from 1 the way
/// musicians count.
///
/// `Bars { bar: 22, beat: 1.0 }` is "the downbeat of bar 22". `beat` is
/// fractional so a hit on the *and* of 3 is `beat: 3.5` rather than a
/// separate tick unit nobody says out loud.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
// r[impl song.position]
// r[impl song.position.never-seconds] - the stored form is bars and beats
pub struct Bars {
    pub bar: u32,
    #[serde(default = "one_beat")]
    pub beat: f64,
}

#[must_use]
pub(crate) const fn one_beat() -> f64 {
    1.0
}

impl Bars {
    pub const START: Self = Self { bar: 1, beat: 1.0 };

    #[must_use]
    pub const fn bar(bar: u32) -> Self {
        Self { bar, beat: 1.0 }
    }

    #[must_use]
    pub const fn new(bar: u32, beat: f64) -> Self {
        Self { bar, beat }
    }
}

impl PartialOrd for Bars {
    fn partial_cmp(&self, other: &Self) -> Option<core::cmp::Ordering> {
        (self.bar, self.beat).partial_cmp(&(other.bar, other.beat))
    }
}

/// Where a cue sits, as the author wrote it.
///
/// A show stores this, not the bar it resolves to: "4 bars into `CH 1`"
/// survives cutting two bars from the verse, and bar 27 does not. The
/// resolved [`Bars`] is what the engine runs on and is derived on load.
///
/// The JSON is deliberately compatible with a bare [`Bars`]: a file
/// that says `{"bar": 22, "beat": 1.0}` still loads, as `Absolute`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
// r[impl song.relative-position] - the stored form is relative to a section
pub enum Position {
    /// A bar number. What the older files say, and what a position
    /// outside any section has to be.
    Absolute(Bars),
    /// The last bar of the `ordinal`th section named `section` — where a
    /// build lands and a stab goes. Listed before `Relative` because the
    /// untagged decoder tries variants in order and this one carries a
    /// marker field the other does not.
    LastBar {
        section: String,
        #[serde(default)]
        ordinal: usize,
        /// Always `true`; it is what tells the two relative forms apart
        /// in JSON.
        last_bar: bool,
    },
    /// `bars` whole bars and a `beat` into the `ordinal`th section named
    /// `section`.
    Relative {
        section: String,
        #[serde(default)]
        ordinal: usize,
        #[serde(default)]
        bars: u32,
        #[serde(default = "one_beat")]
        beat: f64,
    },
}

impl From<Bars> for Position {
    fn from(bars: Bars) -> Self {
        Self::Absolute(bars)
    }
}

impl Position {
    /// `bars` into the first section with this name.
    #[must_use]
    pub fn at(section: &str, bars: u32) -> Self {
        Self::nth(section, 0, bars)
    }

    /// `bars` into the `ordinal`th section with this name.
    #[must_use]
    pub fn nth(section: &str, ordinal: usize, bars: u32) -> Self {
        Self::Relative {
            section: section.to_string(),
            ordinal,
            bars,
            beat: 1.0,
        }
    }

    /// The last bar of the first section with this name.
    #[must_use]
    pub fn last_bar(section: &str) -> Self {
        Self::LastBar {
            section: section.to_string(),
            ordinal: 0,
            last_bar: true,
        }
    }

}
