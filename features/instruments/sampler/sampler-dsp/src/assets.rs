//! The sampler's `assets` module: only `on_disk`, which a patch load needs (the
//! rest of today's module embeds guitar-rig captures and stays with the rig).

/// The file on this computer a rig file's `path` names: a path in the
/// Signal home (`NAM_models/x.nam`, or an old disk's
/// `/run/media/AudioHaven/Signal/…`) is found in this machine's Signal home
/// (`studio_utils::home::locate`); anything else is itself.
///
/// # Errors
///
/// `NotFound`, saying to pin it, for a file of the Signal home that Drive
/// has not brought to this computer yet.
pub fn on_disk(path: &std::path::Path) -> std::io::Result<std::path::PathBuf> {
    studio_utils::home::locate(&path.to_string_lossy())
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::NotFound, e.to_string()))
}
