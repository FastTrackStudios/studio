//! The orchestra as a session of its own: the golden session's Orchestra
//! folder (its 17 instrument tracks in score order, their placeholder
//! instruments and colours) with the Ode to Joy excerpt (public domain,
//! orchestrated here, every instrument playing) laid on it from the start
//! of the timeline, in its region with its tempo and keys: the project the
//! owner opens to read the arrangement as a full score, its folder tracks
//! thin. The Fanfare (the meter changes) and Going Home stay in the golden
//! session.
//!
//! Made by the same code that lays it in the golden session ([`orchestra::tracks`], [`orchestra::lay`],
//! [`tidy::actions`]), from the committed scores only, so it needs no
//! source and cannot drift: the test that it is what this makes today runs
//! on every machine.

use project::{ProjectAction, ProjectState};

use super::score::Score;
use super::{Ids, orchestra, tidy};

/// Where the Ode starts: at the timeline's start, so the ruler's bar
/// numbers are the score's.
pub const START: f64 = 0.0;

/// How tall a folder track is (Orchestra, Woodwinds, Brass, Percussion,
/// Strings), pixels: thin, holding no music of its own, so every staff
/// fits on a 1440-pixel screen. Saved with the song.
pub const FOLDER_HEIGHT: u32 = 18;

/// The orchestra session from the Ode, its items 8 bars long as in the
/// golden session.
///
/// # Errors
/// An action the project refuses: a fault in the laying code.
pub fn build(ode: &Score) -> Result<ProjectState, String> {
    let empty = ProjectState::default();
    let mut ids = Ids::after(&empty);
    let (mut actions, tracks): (Vec<ProjectAction>, _) = orchestra::tracks(&mut ids);
    let mut marks = 0;
    let place = orchestra::Placement {
        score: ode,
        region: "Ode to Joy (Beethoven, orchestrated here)",
        bars_per_item: 8,
        at: START,
    };
    let (laid_actions, _) = orchestra::lay(&place, &tracks, &mut ids, &mut marks);
    actions.extend(laid_actions);
    let laid = empty.apply_all(&actions).map_err(|why| format!("laying the orchestra: {why}"))?;
    let tidied = tidy::actions(&laid, &golden_template::golden());
    let coloured = laid.apply_all(&tidied).map_err(|why| format!("colouring the orchestra: {why}"))?;
    let thin: Vec<ProjectAction> = coloured
        .tracks
        .all()
        .iter()
        .filter(|track| coloured.tracks.all().iter().any(|other| other.parent == Some(track.id)))
        .map(|folder| {
            track::TrackAction::SetHeight {
                id: folder.id,
                height: Some(FOLDER_HEIGHT),
            }
            .into()
        })
        .collect();
    coloured.apply_all(&thin).map_err(|why| format!("thinning the folders: {why}"))
}

/// [`build`] from the Ode committed in `fixture` (its `scores/` folder).
///
/// # Errors
/// A score isn't there or doesn't read, or [`build`]'s.
pub fn from_fixture(fixture: &std::path::Path) -> Result<ProjectState, String> {
    build(&super::score::read(&fixture.join(super::ODE_TO_JOY))?)
}
