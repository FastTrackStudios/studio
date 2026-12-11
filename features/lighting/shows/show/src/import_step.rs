//! The steps a song's show takes when its session opens, run on the open
//! song as actions too (`show_import.*`, #1149: "run these things off of the
//! live running instance"): the engine's, each one undo step.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A show-import step on the open song (`show_import.*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ShowImportStep {
    /// The session's copy of a venue (an older import's) dropped for the
    /// venue it was copied from, as the open does: answers what was
    /// dropped and how the copy differed; nothing when it holds no copy.
    PairVenue,
    /// The song's drum markers (`kick`, `snare 53%`, an older import's)
    /// moved to hit items on each drum's track in the Ignition folder, as
    /// the open does: answers how many moved, by drum, the tracks and the
    /// markers kept; nothing when it has none.
    DrumHitsFromMarkers,
}
