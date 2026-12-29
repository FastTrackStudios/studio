//! The live rig's files (`signal-performance`'s [`RigFiles`]): the profile
//! as JSON, the machine's setup, the block presets and the captures, all
//! under Signal's home (`~/Library/Application Support/Signal/Studio`, the
//! same place on every system, as `signal-live` kept it). Only an assembly
//! depends on it.
//!
//! A profile is opened with [`open_profile`]: a file that doesn't read is
//! kept beside it (`.bad-<seconds>`) and the starter saved in its place; a
//! profile from an earlier build has what it lacks filled in (the file as
//! it was kept beside it first); nothing he tuned is ever overwritten
//! without a copy. Its captures and IRs are kept relative to Signal's home
//! and found here when it is read ([`places`]), so a profile synced from
//! another machine plays.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::Serialize;
use signal_performance::{
    PresetError, Profile, RigFiles,
    presets::{BlockPreset, ModulePreset},
    setup::Setup,
};

mod own;
pub mod places;
pub mod presets;

pub use places::Places;

/// Why a file couldn't be read or written.
#[derive(Debug, thiserror::Error)]
pub enum FileError {
    #[error("{0}")]
    Io(#[from] io::Error),
    #[error("not a profile: {0}")]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    Invalid(#[from] signal_performance::PerformError),
}

/// Signal's home: `~/Library/Application Support/Signal/Studio`.
#[must_use]
pub fn home() -> PathBuf {
    user_home().join(places::HOME_UNDER_USER)
}

/// The user's home, from `HOME`.
pub(crate) fn user_home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(PathBuf::new, PathBuf::from)
}

/// The places of the profile at `path`: its home is the folder above its
/// `profiles/`.
fn places_of(path: &Path) -> Option<Places> {
    path.parent().and_then(Path::parent).map(|home| Places::with_home(home.to_owned()))
}

/// Where profile `name` is saved: `home()/profiles/<name>.json`.
#[must_use]
pub fn profile_path(name: &str) -> PathBuf {
    profile_path_in(&home(), name)
}

/// Where profile `name` is saved under Signal's home `home`.
#[must_use]
pub fn profile_path_in(home: &Path, name: &str) -> PathBuf {
    home.join("profiles").join(format!("{name}.json"))
}

/// Where the setup is saved: `home()/setup.json`.
#[must_use]
pub fn setup_path() -> PathBuf {
    setup_path_in(&home())
}

/// Where the setup is saved under Signal's home `home`.
#[must_use]
pub fn setup_path_in(home: &Path) -> PathBuf {
    home.join("setup.json")
}

/// Where the captures are: `home()/captures`, one folder per pedal or amp.
#[must_use]
pub fn captures_folder() -> PathBuf {
    home().join("captures")
}

/// The starter profile (the worship guitar), its captures in
/// [`captures_folder`].
#[must_use]
pub fn starter() -> Profile {
    starter_in(&home())
}

/// The starter profile (the worship guitar), its captures under Signal's
/// home `home`.
#[must_use]
pub fn starter_in(home: &Path) -> Profile {
    signal_performance::worship_guitar(&captures_in(home))
}

/// The starter profile called `name`, its captures under Signal's home
/// `home`: the worship bass for "Worship Bass", else the worship guitar.
#[must_use]
pub fn starter_named(home: &Path, name: &str) -> Profile {
    let bass = signal_performance::worship_bass(&captures_in(home));
    if bass.name == name { bass } else { starter_in(home) }
}

fn captures_in(home: &Path) -> String {
    home.join("captures").display().to_string()
}

/// Reads and validates the profile at `path`, its files found on this
/// machine ([`Places::resolve`]).
///
/// # Errors
///
/// It couldn't be read, isn't a profile, or isn't a valid one.
pub fn load_profile(path: impl AsRef<Path>) -> Result<Profile, FileError> {
    let path = path.as_ref();
    let mut profile: Profile = serde_json::from_slice(&fs::read(path)?)?;
    // A profile's home is the folder above its `profiles/`: its patches'
    // linked module presets are laid on them from there, then every file
    // they name is found here.
    if let Some(places) = places_of(path) {
        compose_links(&mut profile, &places.home.join("presets").join("modules"));
        places.map_profile(&mut profile, Places::resolve);
    }
    profile.validate()?;
    Ok(profile)
}

/// Each patch of `profile` with its linked module presets (read from
/// `modules`, a module's presets in a folder of its name) laid on it; a
/// link whose preset isn't there leaves the patch as saved.
pub fn compose_links(profile: &mut Profile, modules: &Path) {
    let find = |module: &str, preset: &str| presets::read::<signal_performance::presets::ModulePreset>(modules, module, preset).ok();
    for stack in &mut profile.stacks {
        for patch in &mut stack.patches {
            if patch.modules.is_empty() {
                continue;
            }
            let missing = signal_performance::presets::compose(&mut patch.chain, &patch.modules, &find);
            for link in missing {
                tracing::warn!(patch = %patch.name, module = %link.module, preset = %link.preset, "signal: a linked module preset isn't in the library: the patch plays as saved");
            }
        }
    }
}

/// Each patch of `profile` let go of the linked module presets it no longer
/// plays as (a knob turned, a block gone): laid on it when it's next read,
/// they would undo that. `profile`'s files are named as the presets' are.
fn let_go_of_links(profile: &mut Profile, modules: &Path) {
    let find = |module: &str, preset: &str| presets::read::<signal_performance::presets::ModulePreset>(modules, module, preset).ok();
    for patch in profile.stacks.iter_mut().flat_map(|stack| &mut stack.patches) {
        // As it's read back: a block takes on what its file left out.
        let read = serde_json::to_value(&patch.chain).and_then(serde_json::from_value::<signal::Chain>);
        let Ok(chain) = &read else { continue };
        let plays_as = |links: &[signal_performance::presets::ModuleLink]| {
            let mut laid = chain.clone();
            signal_performance::presets::compose(&mut laid, links, &find);
            laid == *chain
        };
        // Together first: one may lie over a part of another.
        if !patch.modules.is_empty() && !plays_as(&patch.modules) {
            patch.modules.retain(|link| plays_as(std::slice::from_ref(link)));
        }
    }
}

/// Writes `profile` as pretty JSON to `path` atomically, its files named
/// relative to its home ([`Places::portable`]), without the module links it
/// no longer plays as.
///
/// # Errors
///
/// It couldn't be written.
pub fn save_profile(path: impl AsRef<Path>, profile: &Profile) -> Result<(), FileError> {
    let path = path.as_ref();
    let Some(places) = places_of(path) else {
        return write_json(path, profile);
    };
    let mut portable = profile.clone();
    places.map_profile(&mut portable, Places::portable);
    let_go_of_links(&mut portable, &places.home.join("presets").join("modules"));
    write_json(path, &portable)
}

/// Reads the setup at `path`.
///
/// # Errors
///
/// It couldn't be read, or isn't a setup.
pub fn load_setup(path: impl AsRef<Path>) -> Result<Setup, FileError> {
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}

/// Writes `setup` as pretty JSON to `path` atomically.
///
/// # Errors
///
/// It couldn't be written.
pub fn save_setup(path: impl AsRef<Path>, setup: &Setup) -> Result<(), FileError> {
    write_json(path.as_ref(), setup)
}

/// `bytes` at `path`, on the disk itself when it returns: renamed over the
/// file before and the power gone, it's never an empty one.
///
/// # Errors
///
/// It couldn't be written.
pub fn write_through(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = fs::File::create(path)?;
    std::io::Write::write_all(&mut file, bytes)?;
    file.sync_all()
}

/// `value` as pretty JSON at `path`, atomically: `<path>.tmp`, then renamed.
pub(crate) fn write_json(path: &Path, value: &impl Serialize) -> Result<(), FileError> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    write_through(Path::new(&tmp), &serde_json::to_vec_pretty(value)?)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

fn now_seconds() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

/// The machine's setup at `path`, saved once when there was none. A setup
/// that can't be read is left alone and the owner's default used.
#[tracing::instrument]
pub fn open_setup(path: &Path) -> Setup {
    match load_setup(path) {
        Ok(setup) => setup,
        Err(why) => {
            let setup = signal_performance::setup::owners_default();
            if path.exists() {
                tracing::warn!(%why, path = %path.display(), "the setup didn't read; using the owner's default");
            } else if let Err(why) = save_setup(path, &setup) {
                tracing::warn!(%why, "the default setup wasn't saved");
            }
            setup
        }
    }
}

/// MIDI input `port` switched by hand in the setup at `path`: the rig is
/// played from it, or not.
///
/// # Errors
///
/// The setup there doesn't read (it's left alone), or couldn't be written.
pub fn play_from(path: &Path, port: &str, on: bool) -> Result<(), FileError> {
    change_setup(path, |setup| {
        setup.ports.insert(port.to_owned(), on);
    })
}

/// `interface` chosen in the setup at `path` ([`Setup::play_through`]).
///
/// # Errors
///
/// The setup there doesn't read (it's left alone), or couldn't be written.
pub fn play_through(path: &Path, interface: &str, is: impl Fn(&str, &str) -> bool) -> Result<(), FileError> {
    change_setup(path, |setup| setup.play_through(interface, is))
}

fn change_setup(path: &Path, change: impl FnOnce(&mut Setup)) -> Result<(), FileError> {
    let mut setup = if path.exists() { load_setup(path)? } else { open_setup(path) };
    change(&mut setup);
    save_setup(path, &setup)
}

/// Profile `path`, or `starter` saved there. A file that doesn't read is
/// kept beside it (`.bad-<seconds>`), never overwritten; one that reads is
/// the player's, whatever stacks it has now, and never replaced; a
/// profile from an earlier build is filled in, the file as it was kept
/// beside it first.
#[tracing::instrument(skip(starter))]
pub fn open_profile(path: &Path, starter: Profile) -> Profile {
    match load_profile(path) {
        Ok(mut profile) => {
            if profile.fill_in() {
                let kept = backup(path);
                match fs::copy(path, &kept)
                    .map_err(FileError::from)
                    .and_then(|_| save_profile(path, &profile))
                {
                    Ok(()) => tracing::info!(kept = %kept.display(), "the profile filled in: the gate's threshold, the macros"),
                    Err(why) => tracing::warn!(%why, "the filled-in profile wasn't saved; playing it"),
                }
            }
            return profile;
        }
        Err(why) if path.exists() => {
            let kept = path.with_extension(format!("json.bad-{}", now_seconds()));
            tracing::error!(%why, kept = %kept.display(), "the profile didn't read; starting from the starter profile");
            if let Err(why) = fs::rename(path, &kept) {
                tracing::error!(%why, "the unreadable profile wasn't moved aside");
            }
        }
        Err(_) => {}
    }
    if let Err(why) = save_profile(path, &starter) {
        tracing::warn!(%why, "the starter profile wasn't saved");
    }
    starter
}

/// Where the file at `path` that doesn't read is kept: beside it, as
/// `<path>.bad-<seconds>`, a name not taken.
#[must_use]
pub fn aside(path: &Path) -> std::path::PathBuf {
    beside(path, "bad")
}

/// Where the file at `path` is copied to before it's written over: beside
/// it, as `<path>.bak-<seconds>`, a name not taken (two edits in one second
/// keep two).
#[must_use]
pub fn backup(path: &Path) -> std::path::PathBuf {
    beside(path, "bak")
}

/// `<path>.<what>-<seconds>`, a name not taken.
fn beside(path: &Path, what: &str) -> std::path::PathBuf {
    let named = |more: String| {
        let mut name = path.as_os_str().to_owned();
        name.push(format!(".{what}-{}{more}", now_seconds()));
        std::path::PathBuf::from(name)
    };
    std::iter::once(String::new())
        .chain((2..).map(|n| format!("-{n}")))
        .map(named)
        .find(|path| !path.exists())
        .unwrap_or_else(|| named(String::new()))
}

/// The profile at `path` set [`aside`] when there's one and it doesn't read
/// (damaged, or a newer build's), before another is saved there: where it
/// went.
///
/// # Errors
///
/// It couldn't be moved.
pub fn set_unread_aside(path: &Path) -> std::io::Result<Option<std::path::PathBuf>> {
    if !path.exists() {
        return Ok(None);
    }
    let Err(why) = load_profile(path) else { return Ok(None) };
    let to = aside(path);
    fs::rename(path, &to)?;
    tracing::error!(%why, path = %path.display(), aside = %to.display(), "the profile there didn't read; set aside");
    Ok(Some(to))
}

/// The rig's files under a home folder: the profile saved (debounced, on
/// a thread of its own), the captures, the other profiles, the presets.
pub struct Files {
    home: PathBuf,
    saves: mpsc::Sender<Profile>,
}

impl Files {
    /// The files under [`home`], the profile saved to `profile`.
    #[must_use]
    pub fn new(profile: PathBuf) -> Files {
        Files::under(home(), profile)
    }

    /// The files under `home`, the profile saved to `profile`.
    #[must_use]
    pub fn under(home: PathBuf, profile: PathBuf) -> Files {
        Files {
            home,
            saves: saver(profile),
        }
    }

    fn presets_root(&self) -> PathBuf {
        self.home.join("presets").join("blocks")
    }

    fn modules_root(&self) -> PathBuf {
        self.home.join("presets").join("modules")
    }
}

impl RigFiles for Files {
    fn save_profile(&self, profile: &Profile) {
        if self.saves.send(profile.clone()).is_err() {
            tracing::error!("the profile saver stopped");
        }
    }

    fn profiles(&self) -> Vec<String> {
        let mut profiles: Vec<String> = fs::read_dir(self.home.join("profiles"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|f| f.path())
            .filter(|p| p.extension().is_some_and(|e| e == "json"))
            .filter_map(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
            .collect();
        profiles.sort();
        profiles
    }

    fn captures(&self) -> Vec<(String, String)> {
        let mut captures = Vec::new();
        if let Ok(folders) = fs::read_dir(self.home.join("captures")) {
            for folder in folders.flatten() {
                let name = folder.file_name().to_string_lossy().into_owned();
                if let Ok(files) = fs::read_dir(folder.path()) {
                    for file in files.flatten() {
                        let path = file.path();
                        if is_capture(&path) {
                            captures.push((name.clone(), path.display().to_string()));
                        }
                    }
                }
            }
        }
        captures.sort();
        captures
    }

    fn has(&self, path: &str) -> bool {
        match studio_utils::home::locate(path) {
            // A name of a host's own, not a place on this machine: not told.
            Ok(found) => !found.is_absolute() || found.exists(),
            // Known to be gone, not only a Drive that didn't answer.
            Err(why) => why.silent,
        }
    }

    fn keep_capture(&self, from: &str) -> Result<String, PresetError> {
        own::keep(&self.home.join("captures"), Path::new(from))
            .map(|path| path.display().to_string())
            .map_err(|why| PresetError::Files {
                why: format!("{from}: {why}"),
            })
    }

    fn captures_beside(&self, capture: &str) -> Vec<String> {
        let mut all: Vec<String> = Path::new(capture)
            .parent()
            .and_then(|dir| fs::read_dir(dir).ok())
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| is_capture(p))
            .map(|p| p.display().to_string())
            .collect();
        all.sort();
        all
    }

    fn presets(&self, kind: &str) -> Vec<String> {
        presets::list(&self.presets_root(), kind)
    }

    fn load_preset(&self, kind: &str, name: &str) -> Result<BlockPreset, PresetError> {
        presets::load(&self.presets_root(), kind, name)
    }

    fn save_preset(&self, kind: &str, name: &str, preset: &BlockPreset) -> Result<(), PresetError> {
        presets::save(&self.presets_root(), kind, name, preset)
    }

    fn rename_preset(&self, kind: &str, from: &str, to: &str) -> Result<(), PresetError> {
        presets::rename(&self.presets_root(), kind, from, to)
    }

    fn delete_preset(&self, kind: &str, name: &str) -> Result<(), PresetError> {
        presets::delete(&self.presets_root(), kind, name).map(|_| ())
    }

    fn preset_kinds(&self) -> Vec<String> {
        presets::kinds(&self.presets_root())
    }

    fn modules(&self) -> Vec<String> {
        presets::kinds(&self.modules_root())
    }

    fn module_presets(&self, module: &str) -> Vec<String> {
        presets::list(&self.modules_root(), module)
    }

    fn load_module_preset(&self, module: &str, name: &str) -> Result<ModulePreset, PresetError> {
        let mut preset: ModulePreset = presets::read(&self.modules_root(), module, name)?;
        Places::with_home(self.home.clone()).map_blocks(&mut preset.blocks, Places::resolve);
        Ok(preset)
    }

    fn load_profile(&self, name: &str) -> Result<Profile, PresetError> {
        load_profile(profile_path_in(&self.home, name)).map_err(|why| PresetError::Files {
            why: format!("profile {name}: {why}"),
        })
    }

    fn create_profile(&self, profile: &Profile) -> Result<(), PresetError> {
        presets::check_name(&profile.name)?;
        let path = profile_path_in(&self.home, &profile.name);
        if path.exists() || self.profiles().iter().any(|name| name.eq_ignore_ascii_case(profile.name.trim())) {
            return Err(PresetError::Taken {
                name: profile.name.clone(),
            });
        }
        save_profile(&path, profile).map_err(|why| PresetError::Files { why: why.to_string() })
    }

    fn save_module_preset(&self, module: &str, name: &str, preset: &ModulePreset) -> Result<(), PresetError> {
        // Kept portable, as a profile is: a capture under Signal's home by
        // its place there.
        let mut kept = preset.clone();
        Places::with_home(self.home.clone()).map_blocks(&mut kept.blocks, Places::portable);
        presets::save(&self.modules_root(), module, name, &kept)
    }

    fn rename_module_preset(&self, module: &str, from: &str, to: &str) -> Result<(), PresetError> {
        presets::rename(&self.modules_root(), module, from, to)
    }

    fn delete_module_preset(&self, module: &str, name: &str) -> Result<(), PresetError> {
        presets::delete(&self.modules_root(), module, name).map(|_| ())
    }
}

fn is_capture(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("nam"))
}

/// Saves each profile sent to `path`, once a second has passed with no
/// newer one (and the last one when the sender goes).
fn saver(path: PathBuf) -> mpsc::Sender<Profile> {
    let (send, receive) = mpsc::channel::<Profile>();
    std::thread::Builder::new()
        .name("profile-saver".into())
        .spawn(move || {
            while let Ok(mut latest) = receive.recv() {
                loop {
                    match receive.recv_timeout(Duration::from_secs(1)) {
                        Ok(newer) => latest = newer,
                        Err(mpsc::RecvTimeoutError::Timeout) => break,
                        Err(mpsc::RecvTimeoutError::Disconnected) => {
                            save(&path, &latest);
                            return;
                        }
                    }
                }
                save(&path, &latest);
            }
        })
        .expect("a thread to save the profile on");
    send
}

fn save(path: &Path, profile: &Profile) {
    match save_profile(path, profile) {
        Ok(()) => tracing::debug!(path = %path.display(), "profile saved"),
        Err(why) => tracing::error!(%why, path = %path.display(), "the profile wasn't saved"),
    }
}

#[cfg(test)]
mod tests;
