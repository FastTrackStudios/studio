//! What one channel at home measures, for the meter card beside it here.
//!
//! Home measures only while a card is open: the desk says which point it
//! looks at ([`Say::Strip`](crate::desk::Say::Strip)), home answers with
//! figures a few times a second and never with sound, and lets go of the
//! point when the card closes, the line drops or another song opens.

use serde::{Deserialize, Serialize};
use track::TrackId;

/// Where on the channel it's measured.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StripTap {
    Input,
    PreFader,
    PostFader,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct StripPoint {
    pub track: TrackId,
    pub tap: StripTap,
}

/// Over the last seconds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StripFigures {
    pub integrated_lufs: f64,
    pub true_peak_dbtp: f64,
    pub rms_dbfs: f64,
    pub crest_db: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StripReading {
    /// None before it has heard anything; or why it can't be measured, in
    /// words.
    pub figures: Result<Option<StripFigures>, String>,
    /// The most any of its compressors takes off now, dB. None when no
    /// effect of its says.
    pub reduction_db: Option<f32>,
}

impl StripReading {
    #[must_use]
    pub fn refused(why: impl Into<String>) -> StripReading {
        StripReading {
            figures: Err(why.into()),
            reduction_db: None,
        }
    }
}

/// A point that's being measured: dropping it lets go of it. Both take a
/// while, so neither belongs on a thread that mustn't wait.
pub trait StripLine: Send {
    fn read(&mut self) -> StripReading;
}

/// Nothing can be measured, and why.
pub struct NoStrip(pub &'static str);

impl StripLine for NoStrip {
    fn read(&mut self) -> StripReading {
        StripReading::refused(self.0)
    }
}
