//! Why an edit is refused.

use alloc::string::String;

use note_range::{Span, Strength};

use crate::{LayerId, PartId};

/// A setting with a lowest and a highest value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setting {
    /// dB.
    Level,
    /// −1 left, 1 right.
    Pan,
    Bend,
    /// Semitones.
    Tune,
    /// Milliseconds, as are the next four.
    Start,
    Length,
    Fade,
    Shift,
    /// Hz.
    Cut,
}

impl Setting {
    pub const ALL: [Setting; 9] = [
        Setting::Level,
        Setting::Pan,
        Setting::Bend,
        Setting::Tune,
        Setting::Start,
        Setting::Length,
        Setting::Fade,
        Setting::Shift,
        Setting::Cut,
    ];

    /// Its lowest and its highest value. A level at its lowest is silence.
    #[must_use]
    pub const fn range(self) -> (f32, f32) {
        match self {
            Setting::Level => (-60.0, 24.0),
            Setting::Pan => (-1.0, 1.0),
            Setting::Bend => (-Strength::MAX_BEND, Strength::MAX_BEND),
            Setting::Tune => (-24.0, 24.0),
            Setting::Start => (0.0, 10_000.0),
            Setting::Length => (1.0, 60_000.0),
            Setting::Fade => (1.0, 10_000.0),
            Setting::Shift => (-50.0, 50.0),
            Setting::Cut => (10.0, 22_000.0),
        }
    }

    /// Whether it can be `value`.
    ///
    /// # Errors
    ///
    /// [`LayersError::OutOfRange`], also for what isn't a number.
    pub fn check(self, value: f32) -> Result<(), LayersError> {
        let (low, high) = self.range();
        if (low..=high).contains(&value) {
            Ok(())
        } else {
            Err(LayersError::OutOfRange { setting: self, value })
        }
    }
}

/// Why an edit is refused, or a saved instrument isn't opened. Nothing has
/// changed then.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum LayersError {
    #[error("there is no part {id:?}")]
    NoSuchPart { id: PartId },
    #[error("there is no layer {id:?}")]
    NoSuchLayer { id: LayerId },
    #[error("part {part:?} has no hit {name:?}")]
    NoSuchHit { part: PartId, name: String },
    #[error("there is no output {output}")]
    NoSuchOutput { output: u8 },
    #[error("{setting:?} goes from {} to {}, not to {value}", setting.range().0, setting.range().1)]
    OutOfRange { setting: Setting, value: f32 },
    #[error("the points of {span:?} are not in order")]
    SpanOrder { span: Span },
    #[error("the softest strike plays at {softest} and the hardest at {hardest}")]
    StrengthOrder { softest: u8, hardest: u8 },
    #[error("keys {low} to {high} are not keys in order")]
    KeyOrder { low: u8, high: u8 },
    #[error("part {part:?} has no hits, so nothing plays it")]
    NoHits { part: PartId },
    #[error("two hits are called {name:?}")]
    HitTwice { name: String },
    #[error("layer {layer:?} names no sound")]
    NoPack { layer: LayerId },
    #[error("an instrument has {most} parts at most")]
    TooManyParts { most: usize },
    #[error("an instrument has {most} layers at most")]
    TooManyLayers { most: usize },
    #[error("the id {id} is there twice")]
    IdTwice { id: u32 },
    #[error("the id {id} was never given out")]
    IdNotGiven { id: u32 },
    #[error("saved by a newer version (format {format}, this one reads {newest})")]
    Newer { format: u32, newest: u32 },
}
