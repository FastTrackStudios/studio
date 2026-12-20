//! The faces and Pro skins the effect panels draw from: the factory's
//! (carried in the app, `face-library`), then this person's own folder
//! (`STUDIO_FACES`, else `Faces` in Studio's data folder), whose packages
//! replace the factory's of the same id. Both are read again when a file
//! in them is saved.

use std::path::PathBuf;

use face_library::{Library, Origin};

/// The environment variable naming the person's faces folder.
pub const ENV_FACES: &str = "STUDIO_FACES";

/// The library, as this machine has it.
#[must_use]
pub fn library() -> Library {
    let mut folders = Vec::new();
    let cache = dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("studio");
    match face_library::factory::folder(&cache) {
        Ok(factory) => folders.push((factory, Origin::Factory)),
        Err(why) => tracing::warn!(target: "faces", %why, "the factory faces couldn't be unpacked"),
    }
    if let Some(local) = face_library::local_folder(std::env::var_os(ENV_FACES).map(PathBuf::from), dirs::data_dir()) {
        folders.push((local, Origin::Local));
    }
    let library = Library::open(folders, effect_schemas::all());
    for refusal in library.refused() {
        tracing::warn!(target: "faces", package = %refusal.package, reasons = ?refusal.reasons, "face package refused");
    }
    library
}
