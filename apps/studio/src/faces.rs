//! The faces and Pro skins the effect panels draw from: the factory's,
//! then this person's own folder (`face_library::standard_unread`).

use face_library::Library;

/// The library, as this machine has it, nothing read yet. Ignition shows no
/// effect's panel: an empty one there (the factory's, read, is 150 MB).
#[must_use]
pub fn library() -> Library {
    if crate::launch::product() == crate::launch::Product::Ignition {
        return Library::unread(Vec::new(), effect_schemas::all());
    }
    face_library::standard_unread(effect_schemas::all())
}

/// [`library`], read.
#[must_use]
pub fn library_read() -> Library {
    let mut library = library();
    library.read();
    library
}
