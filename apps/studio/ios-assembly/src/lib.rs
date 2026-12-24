//! What the phone's Studio reads its setlists through: the songs and
//! setlists in two folders of the app's own (`setlist-files`), named here so
//! the app depends on the contract alone; and the lights' link to the
//! machine with the lights (`lan-carrier`, [`lights_link`]). It names implementations and wires
//! them: no logic.

use std::path::PathBuf;

use setlist::SetlistStore;

/// The setlist store over `songs` and `setlists`.
#[must_use]
pub fn setlist_store(songs: PathBuf, setlists: PathBuf) -> impl SetlistStore {
    setlist_files::FolderStore::new(setlist_files::Folders { songs, setlists })
}

/// The phone's link to the lights machine: its carrier, and how it stands.
#[derive(Clone)]
pub struct LightsLink {
    link: lan_carrier::Link,
}

impl LightsLink {
    /// The carrier the Ignition link runs over.
    #[must_use]
    pub fn carrier(&self) -> carrier::CarrierRef {
        std::sync::Arc::new(architect::Traced(self.link.clone()))
    }

    /// Why it isn't joined, in a few words; none while it is.
    #[must_use]
    pub fn trouble(&self) -> Option<String> {
        match self.link.state() {
            lan_carrier::LinkState::Up => None,
            lan_carrier::LinkState::Connecting { failed: 0, .. } => Some("connecting".to_owned()),
            lan_carrier::LinkState::Connecting { why, .. } => Some(why.unwrap_or_else(|| "connecting".to_owned())),
            lan_carrier::LinkState::Refused(_) => Some("the pass isn't this machine's".to_owned()),
        }
    }

    /// Whether the lights machine turned the pass away (no more tries).
    #[must_use]
    pub fn refused(&self) -> bool {
        matches!(self.link.state(), lan_carrier::LinkState::Refused(_))
    }

    /// Dial again now.
    pub fn retry(&self) {
        self.link.retry();
    }
}

/// The lights machine at `address` (`voyager.local`, or with `:port`),
/// joined as `me` with `pass` as typed, rejoined whenever the network drops.
///
/// # Errors
/// The pass isn't one (the words), or no thread to dial from.
pub fn lights_link(address: &str, me: u64, pass: &str) -> Result<LightsLink, String> {
    let pass = lan_carrier::Pass::parse(pass).map_err(|why| why.to_string())?;
    let address = if address.contains(':') {
        address.trim().to_owned()
    } else {
        format!("{}:{}", address.trim(), lan_carrier::PORT)
    };
    let link = lan_carrier::Link::open(&address, carrier::PeerId(me), pass).map_err(|why| why.to_string())?;
    Ok(LightsLink { link })
}

/// Whether `typed` is a pass (the words why not).
///
/// # Errors
/// It isn't.
pub fn check_pass(typed: &str) -> Result<(), String> {
    lan_carrier::Pass::parse(typed).map(drop).map_err(|why| why.to_string())
}

#[cfg(test)]
mod tests;
