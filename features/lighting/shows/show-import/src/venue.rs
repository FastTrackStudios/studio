//! A venue brought into a session (#927's import, the engine's
//! `patch_import.import_venue`): its rig, and what it carries of the
//! profile as the show's palettes and library, as the actions that do it.

use project::{ProjectAction, ProjectState};
use show_cook::stage::VenueProject;

/// What bringing a venue in takes, and what it said about it.
#[derive(Debug, Clone, Default)]
pub struct VenueActions {
    /// Run as one step: one undo.
    pub actions: Vec<ProjectAction>,
    /// In words: what was changed to fit and what was kept.
    pub notes: Vec<String>,
    /// The typed palettes added (by name).
    pub palettes: Vec<String>,
    /// Whether the show's library was set from the venue's profile.
    pub library: bool,
}

/// `venue` into `project`: the rig in place of its own
/// ([`ProjectState::rig_actions`], the patch as its actions can make it);
/// the venue's colours, splits, focus points and beam presets as typed
/// palettes, each one the show doesn't have by name (one it has is kept);
/// and the rest of the profile's library (effects, looks, tricks) as the
/// show's when it has none (a song's own library is never replaced).
///
/// # Errors
/// The venue's library doesn't read as palettes.
pub fn venue_actions(project: &ProjectState, venue: &VenueProject) -> Result<VenueActions, light_show::contract::FromContractError> {
    let (patch, mut notes) = venue.patch.buildable();
    let mut actions = project.rig_actions(&venue.fixtures, &patch);
    let (rest, typed) = light_show::contract::split_library(&venue.library)?;
    let mut palettes = Vec::new();
    for palette in typed.palettes {
        match project.show.palettes.get(palette.kind(), &palette.name) {
            Some(kept) if *kept != palette => notes.push(format!(
                "the show's own {} palette {} kept",
                format!("{:?}", palette.kind()).to_lowercase(),
                palette.name
            )),
            Some(_) => {}
            None => {
                palettes.push(palette.name.clone());
                actions.push(ProjectAction::Palette(palette::PaletteAction::AddPalette { palette }));
            }
        }
    }
    let library = project.show.library.is_empty() && !rest.is_empty();
    if library {
        actions.push(ProjectAction::Show(show::ShowAction::SetLibrary { library: rest }));
    } else if !rest.is_empty() {
        notes.push("the show's own library kept (the profile's effects and looks not brought in)".into());
    }
    Ok(VenueActions {
        actions,
        notes,
        palettes,
        library,
    })
}
