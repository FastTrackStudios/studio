//! A person's changes to a plug-in's bindings, kept per plug-in: a file in
//! the plug-in's own settings folder (`<config>/FastTrackStudio/Plugins/
//! <plugin>/input.json`). A build with no filesystem (a browser) has no
//! folder: its changes live in memory for the run.

use std::path::{Path, PathBuf};

use key_bindings::KeyBindings;

/// Why the changes couldn't be read or written.
#[derive(Debug, thiserror::Error)]
pub enum SavedError {
    #[error("couldn't reach {path}: {source}")]
    Io { path: PathBuf, source: std::io::Error },
    #[error("{path} isn't a plug-in's bindings: {source}")]
    Format { path: PathBuf, source: serde_json::Error },
}

/// The file a plug-in's changes are kept in, where it has a settings
/// folder.
#[must_use]
pub fn settings_file(plugin: &str) -> Option<PathBuf> {
    config_dir().map(|config| config.join("FastTrackStudio").join("Plugins").join(plugin).join("input.json"))
}

/// The config directory: `$XDG_CONFIG_HOME` or `~/.config` on Linux,
/// `~/Library/Application Support` on macOS, `%APPDATA%` on Windows; none
/// in a browser. `studio_utils::home::config_dir`'s rule, kept here so
/// every plug-in editor doesn't rebuild with that crate.
fn config_dir() -> Option<PathBuf> {
    let var = |name| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    if cfg!(target_arch = "wasm32") {
        None
    } else if cfg!(target_os = "windows") {
        var("APPDATA")
    } else if cfg!(target_os = "macos") || cfg!(target_os = "ios") {
        var("HOME").map(|home| home.join("Library").join("Application Support"))
    } else {
        var("XDG_CONFIG_HOME").or_else(|| var("HOME").map(|home| home.join(".config")))
    }
}

/// The changes kept in `path`; none when there's no file yet.
///
/// # Errors
/// [`SavedError`]: the file is there but can't be read, or isn't changes.
pub fn read(path: &Path) -> Result<KeyBindings, SavedError> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(KeyBindings::default()),
        Err(source) => return Err(SavedError::Io { path: path.into(), source }),
    };
    serde_json::from_str(&text).map_err(|source| SavedError::Format { path: path.into(), source })
}

/// Keeps `changes` in `path`, making its folder.
///
/// # Errors
/// [`SavedError::Io`]: the folder or the file can't be written.
pub fn write(path: &Path, changes: &KeyBindings) -> Result<(), SavedError> {
    let io = |source| SavedError::Io { path: path.into(), source };
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(io)?;
    }
    // Ones that don't read (a newer version's, a slip by hand) are kept beside.
    if matches!(read(path), Err(SavedError::Format { .. })) {
        let aside = (1..)
            .map(|n| path.with_extension(format!("unread-{n}")))
            .find(|aside| !aside.exists())
            .expect("some number is free");
        std::fs::rename(path, &aside).map_err(io)?;
        tracing::warn!(file = %aside.display(), "key bindings that don't read: kept beside the new ones");
    }
    let text = serde_json::to_string_pretty(changes).expect("bindings are plain data");
    // Beside it first: a full disk must not leave the bindings empty.
    let part = path.with_extension("part");
    std::fs::write(&part, text)
        .and_then(|()| std::fs::rename(&part, path))
        .inspect_err(|_| _ = std::fs::remove_file(&part))
        .map_err(io)
}

/// The changes kept for `plugin`: none where it has no settings folder or
/// no file yet, and none (with why) when its file can't be read.
#[must_use]
pub fn load(plugin: &str) -> (KeyBindings, Option<SavedError>) {
    let Some(file) = settings_file(plugin) else {
        return (KeyBindings::default(), None);
    };
    match read(&file) {
        Ok(changes) => (changes, None),
        Err(error) => (KeyBindings::default(), Some(error)),
    }
}
