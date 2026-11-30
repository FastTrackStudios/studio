//! Stand-in for the sampler's `assets` module.

/// The file on this computer a spec or pack `path` names. Today's sampler
/// looks a path of the Signal home up through `utils::home::locate` (not
/// moved: it belongs to the app's storage); here every path is itself.
///
/// # Errors
///
/// None today; the signature keeps the old one's.
pub fn on_disk(path: &std::path::Path) -> std::io::Result<std::path::PathBuf> {
    Ok(path.to_path_buf())
}
