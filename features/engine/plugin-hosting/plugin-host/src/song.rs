//! Where the song is for one block, as every format tells a plug-in:
//! CLAP's transport event, VST3's `ProcessContext`, an Audio Unit's
//! beat-and-tempo and musical-time callbacks. One value, worked out once
//! per block on the audio thread, so each format reads the same answer.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A time signature: `numerator` beats of `1 / denominator` notes to a bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TimeSignature {
    pub numerator: u16,
    pub denominator: u16,
}

impl TimeSignature {
    /// 4/4.
    pub const COMMON: TimeSignature = TimeSignature {
        numerator: 4,
        denominator: 4,
    };

    /// How many quarter notes a bar holds (6/8: 3). `None` for a signature
    /// with a zero in it, which no bar can have.
    pub fn quarters_per_bar(self) -> Option<f64> {
        (self.numerator > 0 && self.denominator > 0).then(|| f64::from(self.numerator) * 4.0 / f64::from(self.denominator))
    }
}

/// The song's bars: its signature, and the quarter note bar 0 starts on.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Meter {
    pub signature: TimeSignature,
    /// Where bar 0 starts, in quarter notes from the song's start (a
    /// pickup puts it after 0).
    pub origin: f64,
}

/// A bar: its number (0 is the first) and the quarter note it starts on.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Bar {
    pub number: i32,
    pub start: f64,
}

/// A loop being played, in quarter notes from the song's start.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LoopRange {
    pub start: f64,
    pub end: f64,
}

/// Where the song is on a block's first frame. Beats run from the
/// song's start through its tempo changes ([`quarters_past`](Self::quarters_past));
/// the meter and the loop are given when the caller knows them.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct SongPosition {
    /// The block's first frame on the timeline, in samples.
    pub frame: i64,
    /// Samples a second.
    pub rate: f64,
    /// Quarter notes a minute.
    pub tempo: f64,
    /// What the song's tempo changes before here add to its beats, counted
    /// at [`tempo`](Self::tempo): 0 in a song at one tempo.
    #[serde(default)]
    pub quarters_past: f64,
    pub playing: bool,
    #[serde(default)]
    pub meter: Option<Meter>,
    #[serde(default)]
    pub looping: Option<LoopRange>,
}

impl SongPosition {
    /// Seconds from the song's start (0 with no rate).
    #[must_use]
    pub fn seconds(&self) -> f64 {
        if self.rate > 0.0 { self.frame as f64 / self.rate } else { 0.0 }
    }

    /// Quarter notes from the song's start, through its tempo changes.
    #[must_use]
    pub fn beats(&self) -> f64 {
        self.seconds() * self.tempo / 60.0 + self.quarters_past
    }

    /// The bar the block starts in, when the meter is known.
    #[must_use]
    pub fn bar(&self) -> Option<Bar> {
        let meter = self.meter?;
        let length = meter.signature.quarters_per_bar()?;
        let number = floor((self.beats() - meter.origin) / length);
        Some(Bar {
            number: number as i32,
            start: meter.origin + number * length,
        })
    }
}

/// `floor` without `std` (`f64::floor` isn't in `core`): exact for the
/// bar counts a song has.
fn floor(value: f64) -> f64 {
    let truncated = value as i64 as f64;
    if truncated > value { truncated - 1.0 } else { truncated }
}
