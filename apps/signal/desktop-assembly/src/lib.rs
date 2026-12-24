//! Signal on a desktop (`docs/apps.md`): what its pages (`signal-pages`)
//! run on, named and wired.
//!
//! - the set and its songs from their folders (`setlist-files`), each
//!   song's rig read from its session;
//! - the rig on this machine's sound card ([`sound_card_rig`]): a
//!   profile's patches made by the registry signal-web makes them with
//!   (its `effects.rs` and `rig.rs`, compiled here from the same files: an
//!   assembly can't depend on another; when the engine's effect making is
//!   a crate of its own, both take it from there), run by `signal-engine`;
//! - the links of its mode: Session's show link followed (`show-link`),
//!   the rig served to controllers or a device's rig driven
//!   (`signal-rig-link`), over the network (`lan-carrier`).
//!
//! Loading is the user's: [`Desktop`] opens with no rig unless its plan
//! says to load. The foot controller (`pedal`) steps through the set's
//! sections, each playing the patch Signal's cue sheet gives it.
//!
//! Agents drive the window through [`Agents`] (`signal_live.*`): asked from
//! any thread, answered on the window's tick.

#[path = "../../web-assembly/src/effects.rs"]
#[allow(dead_code, reason = "signal-web's whole module, of which a desktop rig uses part")]
mod effects;
#[path = "../../web-assembly/src/rig.rs"]
#[allow(dead_code, reason = "signal-web's whole module, of which a desktop rig uses part")]
mod rig;

mod agents;
mod card;
mod host;
mod pedal;
mod relay;
pub mod song;
#[cfg(unix)]
mod served;
#[cfg(unix)]
pub mod device;

pub use agents::{ANSWER_WITHIN, Agents};
pub use card::{Made, MakeRig, SharedCard, choose_interface};
pub use host::{CUE_SHEET, Desktop, LAST_RIG, Plan, RIG_PORT, SHOW_PORT, VIEW_PREFS, web_port};
pub use relay::ShowRelay;
#[cfg(unix)]
pub use served::{WindowHost, serve_agents};

use std::path::Path;

/// The sets and songs kept in the folders `songs` and `setlists`, as
/// [`Desktop`] reads them.
#[must_use]
pub fn setlist_store(songs: &Path, setlists: &Path) -> Box<dyn setlist::SetlistStore> {
    Box::new(setlist_files::FolderStore::new(setlist_files::Folders {
        songs: songs.to_owned(),
        setlists: setlists.to_owned(),
    }))
}

/// Rigs made on this machine's sound card, one card for all of them,
/// through the interface the setup in Signal's home `home` chooses.
pub fn sound_card_rig(home: &Path) -> MakeRig {
    let home = home.to_owned();
    let card = SharedCard::default();
    std::sync::Arc::new(move |profile: &signal_performance::Profile| {
        let setup = signal_performance_store::open_setup(&signal_performance_store::setup_path_in(&home));
        card.rig(profile, &choose_interface(&setup))
    })
}

/// Signal's home: where the profiles, the setup, the captures and the
/// presets are.
#[must_use]
pub fn signal_home() -> std::path::PathBuf {
    signal_performance_store::home()
}

#[cfg(test)]
mod tests;
