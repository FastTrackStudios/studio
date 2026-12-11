//! A show link's relay on this machine, as Session runs one for its
//! devices: what a Signal device's tests stand Session's side on, without
//! naming the network carrier themselves.

use std::net::SocketAddr;
use std::sync::Arc;

use carrier::{CarrierRef, PeerId};

/// A relay on this machine's loopback, on a port of its own, behind a
/// freshly minted pass. Dropped, it closes.
pub struct ShowRelay {
    relay: lan_carrier::Relay,
    pass: lan_carrier::Pass,
}

impl ShowRelay {
    /// Starts one.
    ///
    /// # Errors
    /// When no pass can be minted or the port can't be opened.
    pub fn start_here() -> Result<ShowRelay, String> {
        let pass = lan_carrier::Pass::mint().map_err(|why| format!("a pass: {why}"))?;
        let relay =
            lan_carrier::Relay::start(SocketAddr::from(([127, 0, 0, 1], 0)), pass.clone()).map_err(|why| format!("the relay: {why}"))?;
        Ok(ShowRelay { relay, pass })
    }

    /// Where it listens, as `--follow-session` takes it.
    #[must_use]
    pub fn address(&self) -> String {
        self.relay.addr().to_string()
    }

    /// Its pass, as `--session-pass` takes it.
    #[must_use]
    pub fn pass(&self) -> String {
        self.pass.reveal()
    }

    /// A carrier into it as `peer`.
    ///
    /// # Errors
    /// When the relay turns it away.
    pub fn join(&self, peer: PeerId) -> Result<CarrierRef, String> {
        let link = lan_carrier::join(self.relay.addr(), peer, &self.pass).map_err(|why| format!("joining the relay: {why}"))?;
        Ok(Arc::new(link))
    }
}
