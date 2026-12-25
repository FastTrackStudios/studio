//! Keyflow in a browser, wired (`keyflow.fasttrackstudio.app`): the charts
//! its Home lists, and each open chart's document ([`live`]). The desktop's
//! and the phone's apps keep an account's charts by the same ([`account`]).

#[cfg(not(target_arch = "wasm32"))]
pub mod account;
pub mod guest;
pub mod here;
pub mod leaving;
pub mod library;
pub mod live;
pub mod made_here;
pub mod marks;
pub mod memory;
pub mod offline;
pub mod own;
pub mod paper;
pub mod place;
pub mod playback;
#[cfg(not(target_arch = "wasm32"))]
pub mod recordings;
pub mod rooms;
pub mod sets;
pub mod sharing;
#[cfg(not(target_arch = "wasm32"))]
pub mod signing;
pub mod site;
pub mod stopped;
pub mod unwritten;

use keyflow_pages::state::Entry;

/// The made-up library: keyflow's own fixture charts, never anyone's music.
#[must_use]
pub fn made_up() -> Vec<Entry> {
    library_bundle::MADE_UP
        .iter()
        .map(|(title, text)| Entry {
            title: (*title).to_owned(),
            from: format!("{title}.kf"),
            text: (*text).to_owned(),
            song: None,
            snippet: false,
            unread: false,
        })
        .collect()
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod walk;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod guest_tests;
