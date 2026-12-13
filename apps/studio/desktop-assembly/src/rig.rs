//! Signal's home and its files as Studio keeps them
//! (`signal-performance-store`): profiles, the machine's rig setup, the
//! starters. Moved out of `studio-engine`'s `rig.rs` as it was; the engine
//! plays a rig, the app keeps its files. `studio-engine`'s tests include
//! this file (`tests/studio_parts`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use signal_performance::RigFiles;

/// The rig's files under Signal's home `home`, the profile saved to
/// `profile` (`signal-performance-store`).
#[must_use]
pub fn files(home: &Path, profile: PathBuf) -> Arc<dyn RigFiles> {
    Arc::new(signal_performance_store::Files::under(home.to_owned(), profile))
}

/// Profile `name` from Signal's home `home`, as `signal-live` opened it:
/// its path, and the profile (the starter saved there when there's none;
/// one that doesn't read kept aside, never overwritten).
#[must_use]
pub fn open_profile(home: &Path, name: &str) -> (PathBuf, signal_performance::Profile) {
    let path = signal_performance_store::profile_path_in(home, name);
    let profile = signal_performance_store::open_profile(&path, signal_performance_store::starter_named(home, name));
    (path, profile)
}

/// The machine's rig setup from Signal's home `home` (saved once when there
/// was none).
#[must_use]
pub fn open_setup(home: &Path) -> signal_performance::setup::Setup {
    signal_performance_store::open_setup(&signal_performance_store::setup_path_in(home))
}

/// The starter profile, its captures under Signal's home.
#[must_use]
pub fn starter() -> signal_performance::Profile {
    signal_performance_store::starter()
}

/// The starter profile, its captures under Signal's home `home`.
#[must_use]
pub fn starter_in(home: &Path) -> signal_performance::Profile {
    signal_performance_store::starter_in(home)
}

/// The starter profile called `name` (the bass's or the guitar's), its
/// captures under Signal's home `home`.
#[must_use]
pub fn starter_named(home: &Path, name: &str) -> signal_performance::Profile {
    signal_performance_store::starter_named(home, name)
}

/// Where profile `name` is kept in Signal's home `home` (the library).
#[must_use]
pub fn profile_path(home: &Path, name: &str) -> PathBuf {
    signal_performance_store::profile_path_in(home, name)
}

/// Signal's home: where the profiles, the setup, the captures and the
/// presets are (`~/Library/Application Support/Signal/Studio`).
#[must_use]
pub fn home() -> PathBuf {
    signal_performance_store::home()
}
