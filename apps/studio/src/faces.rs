//! The faces and Pro skins the effect panels draw from: the factory's,
//! then this person's own folder (`face_library::standard`).

use face_library::Library;

/// The library, as this machine has it. Ignition shows no effect's panel:
/// an empty one there (the factory's, read, is 150 MB).
#[must_use]
pub fn library() -> Library {
    if crate::launch::product() == crate::launch::Product::Ignition {
        return Library::open(Vec::new(), effect_schemas::all());
    }
    face_library::standard(effect_schemas::all())
}
