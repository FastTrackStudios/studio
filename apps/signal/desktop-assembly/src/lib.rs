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
#[cfg(unix)]
pub mod device;
mod host;
mod keyboards;
mod own_song;
mod pedal;
mod relay;
#[cfg(unix)]
mod served;
pub mod song;

pub use agents::{ANSWER_WITHIN, Agents};
pub use card::{Held, HoldCard, Made, MakeRig, SharedCard, choose_interface};
pub use host::{CUE_SHEET, Desktop, LAST_RIG, Plan, RIG_PORT, SHOW_PORT, VIEW_PREFS, web_port};
pub use own_song::{Asked, InKey, Now, SongPlayer};
pub use relay::ShowRelay;
#[cfg(unix)]
pub use served::{WindowHost, serve_agents};

/// The song's end of the ring its sound goes to the card by.
pub use signal_engine::beside::{Beside, Filler, Played, beside};

use std::path::Path;
use std::sync::Arc;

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
    rigs_on(Arc::default(), home)
}

/// [`sound_card_rig`], and the same card for a song beside the rigs: each
/// time it opens, `feed` is given the ring its song is put in.
pub fn sound_card_rig_and_song(home: &Path, feed: impl Fn(Filler) + Send + Sync + 'static) -> (MakeRig, HoldCard) {
    let card = Arc::new(SharedCard::feeding(feed));
    let hold = {
        let (card, home) = (card.clone(), home.to_owned());
        Arc::new(move || {
            card.feet_on(feet_in(&home));
            card.hold(&interface_in(&home))
        })
    };
    (rigs_on(card, home), hold)
}

fn rigs_on(card: Arc<SharedCard>, home: &Path) -> MakeRig {
    let home = home.to_owned();
    Arc::new(move |profile: &signal_performance::Profile| {
        card.feet_on(feet_in(&home));
        card.rig(profile, &interface_in(&home))
    })
}

/// The ports foot controllers are on, by the cue sheet and the setup in
/// Signal's home `home`.
fn feet_in(home: &Path) -> Vec<String> {
    let setup = signal_performance_store::open_setup(&signal_performance_store::setup_path_in(home));
    let foot = setup.controller.map(|controller| controller.port);
    foot.into_iter().chain([host::read_sheet(home).pedal]).collect()
}

/// The interface the setup in Signal's home `home` chooses.
fn interface_in(home: &Path) -> signal_performance::setup::RigSetup {
    choose_interface(&signal_performance_store::open_setup(&signal_performance_store::setup_path_in(
        home,
    )))
}

/// Signal's home: where the profiles, the setup, the captures and the
/// presets are.
#[must_use]
pub fn signal_home() -> std::path::PathBuf {
    signal_performance_store::home()
}

#[cfg(test)]
mod tests;
