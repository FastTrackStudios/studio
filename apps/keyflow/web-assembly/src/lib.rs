//! Keyflow in a browser, wired (`keyflow.fasttrackstudio.app`): the charts
//! its Home lists, and each open chart's document ([`live`]).

pub mod here;
pub mod leaving;
pub mod library;
pub mod live;
pub mod marks;
pub mod memory;
pub mod offline;
pub mod paper;
pub mod place;
pub mod playback;
pub mod rooms;
pub mod sets;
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
