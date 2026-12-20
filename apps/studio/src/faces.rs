//! The faces and Pro skins the effect panels draw from: the factory's,
//! then this person's own folder (`face_library::standard`).

use face_library::Library;

/// The library, as this machine has it.
#[must_use]
pub fn library() -> Library {
    face_library::standard(effect_schemas::all())
}
