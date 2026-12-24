//! Where Studio keeps songs and setlists, and who it is when no one has
//! signed in: a small value, [`Config`], worked out **once**, in the app,
//! and handed down. Nothing else reads the environment or this file.
//!
//! In order, each overriding the one before:
//!
//! 1. The defaults: `<data dir>/studio/Songs`, `<data dir>/studio/Setlists`,
//!    `<data dir>/studio/Presets` (the user's presets),
//!    `<data dir>/studio/Rooms` (the rooms, one file each),
//!    `<data dir>/studio/Themes` (theme packs a person adds, a folder each),
//!    `<data dir>/studio/Keymaps` (a person's keys over the factory's) and
//!    `<data dir>/studio/Factory Presets` (the presets shipped, read only);
//!    the device's settings in `<config dir>/studio/device.styx`
//!    (the platform's data directory: `~/.local/share` on Linux,
//!    `~/Library/Application Support` on macOS, `%APPDATA%` on Windows).
//! 2. The config file, `<config dir>/studio/studio.styx` (or the file
//!    `STUDIO_CONFIG` names):
//!
//!    ```text
//!    version 1
//!    songs "~/Drive/Studio/Songs"
//!    setlists "~/Drive/Studio/Setlists"
//!    presets "~/Drive/Studio/Presets"
//!    rooms "~/Drive/Studio/Rooms"
//!    themes "~/Drive/Studio/Themes"
//!    factory_presets "/Applications/Studio.app/Contents/Resources/Presets"
//!    device_settings "device.styx"
//!    person "Cody Wright"
//!    reference true
//!    ```
//!
//!    A relative path is from the file's own folder, `~/` is the home
//!    folder. Point them anywhere: a synced folder, a USB stick, a bare
//!    directory. Studio only reads and writes files there.
//! 3. The environment: `STUDIO_SONGS`, `STUDIO_SETLISTS`, `STUDIO_PRESETS`,
//!    `STUDIO_ROOMS`, `STUDIO_THEMES`,
//!    `STUDIO_PERSON`, `STUDIO_REFERENCE`.
//!
//! `reference true` starts Studio in reference mode (as `--reference`
//! does): a machine that only plays back at rehearsal.
//!
//! Where CLAP plug-ins are looked for ([`Config::plugin_folders`]) is
//! every one of these, in order: the file's `plugin_folders` (a path list,
//! `:`-separated, `;` on Windows), `STUDIO_PLUGIN_FOLDERS`, `CLAP_PATH` (the
//! variable the CLAP spec says hosts read), then the platform's own
//! folders (`plugin_host::search_folders`).
//!
//! [`load`] does all of it with what it's given (the environment, the
//! platform's folders, a way to read a file), so it's tested with plain
//! values; the app passes the real ones.

use std::path::{Path, PathBuf};

use styx_tree::{Payload, Value};

/// The file that names a config file elsewhere.
pub const ENV_CONFIG: &str = "STUDIO_CONFIG";
pub const ENV_SONGS: &str = "STUDIO_SONGS";
pub const ENV_SETLISTS: &str = "STUDIO_SETLISTS";
pub const ENV_PERSON: &str = "STUDIO_PERSON";
/// Start in reference mode: `1` (or `true`), or `0` to override the file.
pub const ENV_REFERENCE: &str = "STUDIO_REFERENCE";
pub const ENV_PRESETS: &str = "STUDIO_PRESETS";
pub const ENV_ROOMS: &str = "STUDIO_ROOMS";
pub const ENV_THEMES: &str = "STUDIO_THEMES";
pub const ENV_KEYMAPS: &str = "STUDIO_KEYMAPS";
pub const ENV_PLUGIN_FOLDERS: &str = "STUDIO_PLUGIN_FOLDERS";

/// Where the songs and setlists are, and the local person's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub songs: PathBuf,
    pub setlists: PathBuf,
    /// The user's presets (signal chains, layers, modules, blocks).
    pub presets: PathBuf,
    /// The presets shipped with the app: read, never written.
    pub factory_presets: Option<PathBuf>,
    /// The person's own keymap files (`.styx` sections), read over the
    /// factory's (`factory-settings`): a key bound here is theirs.
    pub keymaps: PathBuf,
    /// The rooms: one plain file a room (`room-files`).
    pub rooms: PathBuf,
    /// The user's lighting effects and MAtricks presets, Luau files laid
    /// over the shipped library (`effect-library-folder`).
    pub lighting_effects: PathBuf,
    /// Theme packs a person adds: a folder each (a `studio-<name>-theme`
    /// checkout, or any folder with `themes/` and a `pack.styx`), chosen
    /// by its name with the workspace's `set_theme`.
    pub themes: PathBuf,
    /// This machine's own settings (key bindings, stop behaviour,
    /// render-ahead, the output): one file.
    pub device_settings: Option<PathBuf>,
    /// Who Studio is with no account signed in; None: "Me".
    pub person: Option<String>,
    /// Every folder CLAP plug-ins are looked for in, in order, each once.
    pub plugin_folders: Vec<PathBuf>,
    /// The config file read, if one was.
    pub file: Option<PathBuf>,
    /// Start in reference mode (`reference true`, or `STUDIO_REFERENCE=1`):
    /// a playback session, each song's reference alone with no effect
    /// loaded. A machine that only plays at rehearsal sets it once.
    pub reference: bool,
}

/// The platform's folders, as the app finds them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Platform {
    pub config_dir: Option<PathBuf>,
    pub data_dir: Option<PathBuf>,
    pub home_dir: Option<PathBuf>,
}

/// Why the configuration couldn't be worked out.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    #[error("there's no data folder on this platform: set {ENV_SONGS} and {ENV_SETLISTS}, or a config file")]
    NoDataFolder,
    #[error("{file}, line {line}, column {column}: {why}")]
    File { file: String, line: u32, column: u32, why: String },
    #[error("reading {file}: {why}")]
    Read { file: String, why: String },
}

/// The config file: the one `STUDIO_CONFIG` names, else
/// `<config dir>/studio/studio.styx`.
pub fn config_file(env: &dyn Fn(&str) -> Option<String>, platform: &Platform) -> Option<PathBuf> {
    env(ENV_CONFIG)
        .map(PathBuf::from)
        .or_else(|| platform.config_dir.as_ref().map(|dir| dir.join("studio").join("studio.styx")))
}

/// Work the configuration out. `read` reads a file, `Ok(None)` when it
/// isn't there. A config file named by `STUDIO_CONFIG` that isn't there is
/// refused; the default one may be absent.
pub fn load(
    env: &dyn Fn(&str) -> Option<String>,
    platform: &Platform,
    read: &dyn Fn(&Path) -> std::io::Result<Option<String>>,
) -> Result<Config, ConfigError> {
    let data = platform.data_dir.as_ref().map(|dir| dir.join("studio"));
    let mut config = Config {
        songs: data.as_ref().map(|dir| dir.join("Songs")).unwrap_or_default(),
        setlists: data.as_ref().map(|dir| dir.join("Setlists")).unwrap_or_default(),
        presets: data.as_ref().map(|dir| dir.join("Presets")).unwrap_or_default(),
        rooms: data.as_ref().map(|dir| dir.join("Rooms")).unwrap_or_default(),
        lighting_effects: data.as_ref().map(|dir| dir.join("lighting").join("effects")).unwrap_or_default(),
        themes: data.as_ref().map(|dir| dir.join("Themes")).unwrap_or_default(),
        keymaps: data.as_ref().map(|dir| dir.join("Keymaps")).unwrap_or_default(),
        factory_presets: data.as_ref().map(|dir| dir.join("Factory Presets")),
        device_settings: platform.config_dir.as_ref().map(|dir| dir.join("studio").join("device.styx")),
        person: None,
        plugin_folders: Vec::new(),
        file: None,
        reference: false,
    };
    let mut configured = Vec::new();
    if let Some(file) = config_file(env, platform) {
        let named = env(ENV_CONFIG).is_some();
        match read(&file) {
            Ok(Some(text)) => {
                configured = from_file(&text, &file, platform, &mut config)?;
                config.file = Some(file);
            }
            Ok(None) if !named => {}
            Ok(None) => {
                return Err(ConfigError::Read {
                    file: file.display().to_string(),
                    why: format!("it isn't there ({ENV_CONFIG} names it)"),
                });
            }
            Err(why) => {
                return Err(ConfigError::Read {
                    file: file.display().to_string(),
                    why: why.to_string(),
                });
            }
        }
    }
    // Paths from the environment are taken as given: relative to wherever
    // the app runs.
    let base = PathBuf::new();
    if let Some(songs) = env(ENV_SONGS) {
        config.songs = expand(&songs, &base, platform);
    }
    if let Some(setlists) = env(ENV_SETLISTS) {
        config.setlists = expand(&setlists, &base, platform);
    }
    if let Some(presets) = env(ENV_PRESETS) {
        config.presets = expand(&presets, &base, platform);
    }
    if let Some(rooms) = env(ENV_ROOMS) {
        config.rooms = expand(&rooms, &base, platform);
    }
    if let Some(keymaps) = env(ENV_KEYMAPS) {
        config.keymaps = PathBuf::from(keymaps);
    }
    if let Some(themes) = env(ENV_THEMES) {
        config.themes = expand(&themes, &base, platform);
    }
    if let Some(on) = env(ENV_REFERENCE) {
        config.reference = matches!(on.trim(), "1" | "true" | "yes" | "on");
    }
    if let Some(person) = env(ENV_PERSON).filter(|name| !name.trim().is_empty()) {
        config.person = Some(person);
    }
    if config.songs.as_os_str().is_empty() || config.setlists.as_os_str().is_empty() {
        return Err(ConfigError::NoDataFolder);
    }
    config.plugin_folders = plugin_folders(env, platform, configured);
    Ok(config)
}

/// The OS this was built for, as the plug-in formats name it.
const fn this_os() -> plugin_host::Os {
    if cfg!(target_os = "macos") {
        plugin_host::Os::MacOs
    } else if cfg!(windows) {
        plugin_host::Os::Windows
    } else {
        plugin_host::Os::Linux
    }
}

/// `configured`, then `STUDIO_PLUGIN_FOLDERS`, then `CLAP_PATH`, then the
/// platform's CLAP folders (`~` the home folder, `%NAME%` a variable; one
/// naming what isn't set is left out). Each once.
fn plugin_folders(env: &dyn Fn(&str) -> Option<String>, platform: &Platform, configured: Vec<PathBuf>) -> Vec<PathBuf> {
    let listed = |name: &str| {
        env(name)
            .map(|list| std::env::split_paths(&list).collect::<Vec<_>>())
            .unwrap_or_default()
    };
    let standard = plugin_host::search_folders(plugin_host::Format::Clap, this_os())
        .iter()
        .filter_map(|folder| {
            if let Some(rest) = folder.strip_prefix("~/") {
                return platform.home_dir.as_ref().map(|home| home.join(rest));
            }
            if let Some(rest) = folder.strip_prefix('%') {
                let (name, rest) = rest.split_once('%')?;
                return env(name).map(|value| PathBuf::from(value).join(rest.trim_start_matches('\\')));
            }
            Some(PathBuf::from(folder))
        });
    let mut folders: Vec<PathBuf> = Vec::new();
    for folder in configured
        .into_iter()
        .chain(listed(ENV_PLUGIN_FOLDERS))
        .chain(listed(plugin_host::path_variable(plugin_host::Format::Clap).unwrap_or("CLAP_PATH")))
        .chain(standard)
    {
        if !folder.as_os_str().is_empty() && !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    folders
}

/// `~/x` from the home folder; a relative path from `base`.
fn expand(text: &str, base: &Path, platform: &Platform) -> PathBuf {
    if let (Some(rest), Some(home)) = (text.strip_prefix("~/"), &platform.home_dir) {
        return home.join(rest);
    }
    if text == "~"
        && let Some(home) = &platform.home_dir
    {
        return home.clone();
    }
    let path = PathBuf::from(text);
    if path.is_absolute() { path } else { base.join(path) }
}

/// Read the file into `config`; the plug-in folders it names.
fn from_file(text: &str, file: &Path, platform: &Platform, config: &mut Config) -> Result<Vec<PathBuf>, ConfigError> {
    let shown = file.display().to_string();
    let refused = |span: Option<styx_tree::Span>, why: String| {
        let at = span.map_or(0, |span| span.start as usize).min(text.len());
        let before = &text[..at];
        ConfigError::File {
            file: shown.clone(),
            line: before.matches('\n').count() as u32 + 1,
            column: before.rsplit('\n').next().map_or(0, |last| last.chars().count()) as u32 + 1,
            why,
        }
    };
    let root = styx_tree::parse(text).map_err(|why| {
        let span = match &why {
            styx_tree::BuildError::Parse(_, span) => Some(*span),
            _ => None,
        };
        refused(span, format!("it isn't Styx: {why}"))
    })?;
    let Some(Payload::Object(object)) = &root.payload else {
        return Err(refused(root.span, "expected fields".into()));
    };
    let base = file.parent().unwrap_or(Path::new("")).to_path_buf();
    let scalar = |value: &Value| match (&value.tag, &value.payload) {
        (None, Some(Payload::Scalar(scalar))) => Ok(scalar.text.clone()),
        _ => Err(refused(value.span, "expected text".into())),
    };
    let mut version = false;
    let mut plugin_folders = Vec::new();
    for entry in &object.entries {
        let name = scalar(&entry.key)?;
        let value = scalar(&entry.value)?;
        match name.as_str() {
            "version" if value == "1" => version = true,
            "version" => {
                return Err(refused(
                    entry.value.span,
                    format!("it's version {value}; this build reads version 1"),
                ));
            }
            "songs" => config.songs = expand(&value, &base, platform),
            "setlists" => config.setlists = expand(&value, &base, platform),
            "presets" => config.presets = expand(&value, &base, platform),
            "rooms" => config.rooms = expand(&value, &base, platform),
            "themes" => config.themes = expand(&value, &base, platform),
            "keymaps" => config.keymaps = expand(&value, &base, platform),
            "factory_presets" => config.factory_presets = Some(expand(&value, &base, platform)),
            "device_settings" => config.device_settings = Some(expand(&value, &base, platform)),
            "person" => config.person = Some(value).filter(|name| !name.trim().is_empty()),
            "reference" => {
                config.reference = match value.as_str() {
                    "true" => true,
                    "false" => false,
                    _ => return Err(refused(entry.value.span, format!("`reference` is true or false, not `{value}`"))),
                };
            }
            "plugin_folders" => {
                plugin_folders.extend(std::env::split_paths(&value).map(|folder| expand(&folder.to_string_lossy(), &base, platform)))
            }
            other => {
                return Err(refused(
                    entry.key.span,
                    format!(
                        "there's no setting called `{other}` (songs, setlists, presets, rooms, themes, keymaps, factory_presets, device_settings, person, plugin_folders, reference)"
                    ),
                ));
            }
        }
    }
    if !version {
        return Err(refused(None, "`version` is missing".into()));
    }
    Ok(plugin_folders)
}

#[cfg(test)]
mod tests;
