//! What an envelope's point times count: seconds or beats. A beats
//! envelope's points stay on their beats through a tempo change; a seconds
//! envelope's stay at their times, unless its track follows the beats: the
//! project then moves them. The engine plays seconds, so a beats
//! envelope is turned into seconds through the tempo map where its lane is
//! built, on the control side, and built again when the map changes.

use alloc::vec::Vec;

use curve::Point;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tempo_map::TempoMap;
use time::{Beats, Seconds};
use timebase::Timebase;

/// What a point's `at` counts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EnvelopeTime {
    /// Seconds from the project's start (an item's envelope: from the
    /// item's start). What every save before point ids held.
    #[default]
    Seconds,
    /// Quarter notes from the project's start.
    Beats,
}

impl EnvelopeTime {
    /// A new envelope's time base on a track whose items have `timebase`:
    /// it follows the track (the epic's recommendation: time stays time,
    /// any beats timebase is beats).
    #[must_use]
    pub fn following(timebase: Timebase) -> EnvelopeTime {
        match timebase {
            Timebase::Time => EnvelopeTime::Seconds,
            Timebase::Beats | Timebase::BeatsPosition | Timebase::BeatsStretch => EnvelopeTime::Beats,
        }
    }
}

/// `points` (counted in `from`) as `to` counts them, through `tempo`. Only
/// the times move; values, shapes and tensions are kept.
#[must_use]
pub fn convert(points: &[Point], from: EnvelopeTime, to: EnvelopeTime, tempo: &TempoMap) -> Vec<Point> {
    points
        .iter()
        .map(|point| Point {
            at: match (from, to) {
                (EnvelopeTime::Seconds, EnvelopeTime::Seconds) | (EnvelopeTime::Beats, EnvelopeTime::Beats) => point.at,
                (EnvelopeTime::Seconds, EnvelopeTime::Beats) => tempo.beats_at(Seconds(point.at)).0,
                (EnvelopeTime::Beats, EnvelopeTime::Seconds) => tempo.seconds_at(Beats(point.at)).0,
            },
            ..*point
        })
        .collect()
}
