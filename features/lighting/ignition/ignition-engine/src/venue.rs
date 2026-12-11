//! A venue read through a reader (its files in memory: a browser's, from
//! Drive), as Ignition plays it: the stage, and the patch, fixture types
//! and palettes a desk is made from. What `show_import::pairing::read`
//! does from a folder, without the folder.

use std::path::Path;

use light_show::show_file::ReadFile;
use show_cook::Stage;

/// The venue as Ignition plays it.
pub struct Rig {
    pub stage: Stage,
    pub patch: patch::Patch,
    pub fixtures: fixture::FixtureLibrary,
    /// The venue's palettes and the profile's colours, as a desk names them.
    pub palettes: palette::Palettes,
    /// The profile's scenes, by name (a desk's hits).
    pub scenes: Vec<String>,
}

/// Why a venue didn't read.
#[derive(Debug, thiserror::Error)]
pub enum VenueError {
    #[error(transparent)]
    Stage(#[from] show_cook::StageError),
    #[error("the venue's library: {0}")]
    Library(String),
}

impl Rig {
    /// Venue `dir` (a name `read` knows its files by) with the profile
    /// `profile_text` (`lighting_data::IGNITION_PROFILE` when there's no
    /// other), its fixtures resolved through Studio's own fixture types.
    ///
    /// # Errors
    /// A venue file that's there and doesn't read; no `fixtures.json`.
    pub fn read(dir: &Path, profile_text: &str, read: &ReadFile<'_>) -> Result<Rig, VenueError> {
        let documents = light_fixture::Library::from_texts(lighting_data::FIXTURES, lighting_data::ALIASES);
        let stage = Stage::from_venue_read(dir, profile_text, &documents, read)?;
        let made = show_cook::stage::venue_project_read(dir, profile_text, &documents, read)?;
        let (patch, _notes) = made.patch.buildable();
        let (library, palettes) = light_show::contract::split_library(&made.library).map_err(|why| VenueError::Library(why.to_string()))?;
        Ok(Rig {
            stage,
            patch,
            fixtures: made.fixtures,
            palettes,
            scenes: library.scenes.keys().cloned().collect(),
        })
    }
}
