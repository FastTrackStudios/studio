//! A track takes its colour from its name, by the golden template's rules:
//! renamed "Drums", it's the template's drums colour; a track that lands
//! inside a coloured template folder takes the folder's. Only a track whose
//! colour wasn't chosen by hand is recoloured: one with no colour, or with
//! the colour its old name gave it. (The rules are `track-colours`'; this
//! module is the engine's way to them, as it was.)

use project::{ProjectAction, ProjectState};
use track::TrackId;
use track_template::TrackTemplate;

/// The colour a track called `name` takes from `template`, if any.
pub fn colour_of(template: &TrackTemplate, name: &str) -> Option<u32> {
    track_colours::colour_of(template, name)
}

/// Every track's name, to compare with after a change.
pub fn names(state: &ProjectState) -> Vec<(TrackId, String)> {
    track_colours::names(state)
}

/// The colours tracks renamed since `before` take from `template` (and,
/// with `new_too`, tracks new since then with no colour): one `set_color`
/// each that changes something.
pub fn recolour(before: &[(TrackId, String)], state: &ProjectState, template: &TrackTemplate, new_too: bool) -> Vec<ProjectAction> {
    track_colours::recolour(before, state, template, new_too)
}
