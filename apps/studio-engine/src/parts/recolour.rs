//! Colouring tracks by their names.
//!
//! Part of [`Engine`]: moved out of `lib.rs` as it was (see the crate's
//! README for what goes where).

#[allow(unused_imports)]
use crate::*;
#[allow(unused_imports)]
use account::Accounts as _;
#[allow(unused_imports)]
use room::RoomStore as _;
#[allow(unused_imports)]
use session::SessionHost as _;
#[allow(unused_imports)]
use set_playback::SetPlayback as _;

impl Engine {
    /// Tracks renamed since `before` (their names then: [`colours::names`])
    /// take their new name's colour from the golden template, unless their
    /// colour was chosen by hand: one step, announced like any edit. How many
    /// tracks were recoloured.
    pub fn recolour_renamed(&self, before: &[(track::TrackId, String)]) -> Result<usize, project::ProjectError> {
        self.recolour(before, false)
    }

    /// Every track with no colour coloured by its name (the template's
    /// rules): what a project built from names alone (a fixture) is given.
    pub fn colour_by_names(&self) -> Result<usize, project::ProjectError> {
        self.recolour(&[], true)
    }

    pub(crate) fn recolour(&self, before: &[(track::TrackId, String)], new_too: bool) -> Result<usize, project::ProjectError> {
        let span = tracing::info_span!(
            "engine.recolour",
            recolour.renamed = before.len(),
            recolour.new_too = new_too,
            recolour.tracks = tracing::field::Empty
        );
        let _entered = span.enter();
        let Ok(template) = self.golden.template() else { return Ok(0) };
        let actions = colours::recolour(before, &self.project.state(), &template, new_too);
        let count = actions.len();
        span.record("recolour.tracks", count);
        if count > 0 {
            self.project.execute_all(actions)?;
            tracing::info!({ telemetry::metric::TRACKS_RECOLOURED } = count as u64, "tracks recoloured");
        }
        Ok(count)
    }
}
