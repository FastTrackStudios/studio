//! What a browser's page tells Keyflow's worklet to play, as JSON.
//!
//! The page (`keyflow-web-assembly`) holds the window's [`Heard`] (the
//! chart's MIDI item voiced for the piano, its song's tempo map, the
//! recordings to play along); the worklet (`keyflow-web-engine-assembly`)
//! runs the same processors as the desktop and needs the same values, so a
//! message between them is one [`Follow`]: sent again at every edit, which
//! the worklet follows without a restart. Both sides name it here, so what
//! one writes is what the other reads.
//!
//! (`Heard` is `keyflow-pages`' `playback::Heard`.)

use item::Item;
use serde::{Deserialize, Serialize};
use tempo_map::TempoMap;

/// A recording played along with the chart: an audio item on the song's
/// timeline, and the id of the media it plays (the page fetches and decodes
/// it, then hands the worklet its samples under this id).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recording {
    pub item: Item,
    pub media: String,
}

/// What to play from now on: the notes under the playhead carry on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Follow {
    /// The chart's MIDI item, voiced for the piano.
    pub item: Item,
    /// The tempo map its seconds are on.
    pub tempo: TempoMap,
    /// The song's reference recordings, each on the timeline.
    pub references: Vec<Recording>,
    /// The count-in, clicked on its beats: from and to, seconds. `None`:
    /// the song starts with none.
    #[serde(default)]
    pub count_in: Option<(f64, f64)>,
    /// A click on every beat, not only the count-in's.
    #[serde(default)]
    pub click: bool,
    /// What is played round and round: from and to, seconds.
    #[serde(default)]
    pub looped: Option<(f64, f64)>,
    /// The bass and drums that play along, as a MIDI item of their own
    /// (`chart_midi::band`). `None`: neither does.
    #[serde(default)]
    pub band: Option<Item>,
}

impl Follow {
    /// The media every recording plays, each once, in the order met.
    #[must_use]
    pub fn media(&self) -> Vec<&str> {
        let mut seen: Vec<&str> = Vec::new();
        for recording in &self.references {
            if !seen.contains(&recording.media.as_str()) {
                seen.push(&recording.media);
            }
        }
        seen
    }
}

#[cfg(test)]
mod tests;
