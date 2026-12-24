//! What a feature adds to the engine, and how an app's assembly gives it
//! one: the engine core runs the project, the transport, the setlists and
//! songs, timeline playback, media and following; each other feature
//! (chart, lighting, video, plug-in hosting, recording, the guide, …) is a
//! [`Part`] of its own crate, registered by the assemblies of the apps that
//! have it. An action of a part an app hasn't registered is refused by name
//! ([`not_in_this_app`]), never run half.
//!
//! A part sees the engine through [`Core`]: what the song is and where the
//! playhead is. It holds nothing of the engine's.

use actions::{Action, ActionError, Refusal};
use project::{ProjectAction, ProjectState};

/// A part's name, as its refusal says it.
pub type PartName = &'static str;

/// The chart part's name: the song's chord chart, read and edited.
pub const CHART: PartName = "chart";

/// What a part sees of the engine.
pub trait Core: Send + Sync {
    /// The song open now.
    fn state(&self) -> ProjectState;
    /// Its title, as the setlist or its folder names it.
    fn song_title(&self) -> String;
    /// Where the playhead is, seconds.
    fn playhead(&self) -> f64;
}

/// A feature of the engine's, in a crate of its own.
pub trait Part: Send + Sync {
    /// Its name: which of the engine's routes are its.
    fn name(&self) -> PartName;

    /// Run one of its actions (a read or a request the core routed to it).
    fn run(&self, core: &dyn Core, action: &Action) -> Result<Option<serde_json::Value>, Refusal>;

    /// The document actions one of its edits is, against `state`: what the
    /// core applies as one step, with its history.
    fn document_actions(&self, state: &ProjectState, action: &Action) -> Result<Vec<ProjectAction>, Refusal>;
}

/// Why `action` didn't run: it's `part`'s, and this app doesn't have it.
#[must_use]
pub fn not_in_this_app(action: &Action, part: PartName) -> Refusal {
    Refusal::Action(ActionError::NotInThisApp {
        name: action.name().to_string(),
        part: part.to_owned(),
    })
}

#[cfg(test)]
mod tests;
