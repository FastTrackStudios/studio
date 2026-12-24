//! The song's chart played on a piano, beside its own tracks: what
//! Keyflow turns on, and any app may. Off until then, with nothing made.

#[allow(unused_imports)]
use crate::*;

pub use chart_playback::{ChartPiano, Plays};

impl Engine {
    /// The piano the song's chart is played on, if it is.
    pub fn chart_piano(&self) -> Option<ChartPiano> {
        self.mix.lock().unwrap_or_else(PoisonError::into_inner).chart_piano.clone()
    }

    /// Play the song's chart on `piano` from now, or not at all: a track of
    /// its own in what is heard, never in the project, so nothing is saved.
    pub fn play_chart(&self, piano: Option<ChartPiano>) {
        let project = self.project.state();
        self.mix.lock().unwrap_or_else(PoisonError::into_inner).play_chart(piano, &project);
    }
}
