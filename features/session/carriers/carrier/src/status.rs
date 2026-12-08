//! What the collaboration control shows of this device's connection (old
//! `SESSION_TOGETHER`, `crate::collab` at `6985ad98f`): the connection,
//! how many others are on it, and why the last share or connect failed.
//!
//! The rest of old `SESSION_TOGETHER`'s answer has other homes: who is
//! here, their names, colours and roles, and whether the transport is
//! shared are `session`'s (`read.get_session`); this device's lock is
//! `sync`'s `Hold`; the notices about songs kept out of a set are the
//! setlist's. A device's status is its own: never saved, never synced.

use serde::{Deserialize, Serialize};

use crate::{CarrierError, Connection, ConnectionAction, Event};

/// This device's connection, as its collaboration control shows it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionStatus {
    pub connection: Connection,
    /// How many other devices are on the carrier now.
    #[serde(default)]
    pub peers: u32,
    /// Why the last share or connect failed, until one succeeds.
    #[serde(default)]
    pub last_error: Option<CarrierError>,
    /// While sharing: how others reach this session (old
    /// `SESSION_TOGETHER_SHARE`'s answer).
    #[serde(default)]
    pub invite: Option<crate::Invite>,
}

impl ConnectionStatus {
    /// The status after `action` was tried: its connection on success (the
    /// error forgotten, and no peers yet when it changed), or the same
    /// connection with the refusal kept as the last error.
    pub fn after(&self, action: &ConnectionAction) -> ConnectionStatus {
        match self.connection.apply(action) {
            Ok(connection) => ConnectionStatus {
                peers: if connection == self.connection { self.peers } else { 0 },
                invite: if connection == Connection::Sharing {
                    self.invite.clone()
                } else {
                    None
                },
                connection,
                last_error: None,
            },
            Err(why) => ConnectionStatus {
                last_error: Some(why),
                ..self.clone()
            },
        }
    }

    /// The status after the carrier said `event`: a peer came or went.
    pub fn on(&self, event: &Event) -> ConnectionStatus {
        let peers = match event {
            Event::Joined { .. } => self.peers.saturating_add(1),
            Event::Left { .. } => self.peers.saturating_sub(1),
            Event::Received { .. } => self.peers,
        };
        ConnectionStatus { peers, ..self.clone() }
    }
}

#[cfg(test)]
mod tests {
    use alloc::{string::ToString, vec::Vec};

    use super::*;
    use crate::{Invite, PeerId};

    #[test]
    fn a_failed_connect_is_kept_until_one_succeeds() {
        let failed = ConnectionStatus::default().after(&ConnectionAction::Connect {
            invite: Invite(" ".to_string()),
        });
        assert_eq!(
            (failed.connection.clone(), failed.last_error.clone()),
            (Connection::Alone, Some(CarrierError::NoInvite))
        );
        let shared = failed.after(&ConnectionAction::Share);
        assert_eq!((shared.connection, shared.last_error), (Connection::Sharing, None));
    }

    #[test]
    fn peers_count_up_and_down_and_reset_on_a_new_connection() {
        let shared = ConnectionStatus::default().after(&ConnectionAction::Share);
        let two = shared.on(&Event::Joined { peer: PeerId(1) }).on(&Event::Joined { peer: PeerId(2) });
        let one = two.on(&Event::Left { peer: PeerId(1) }).on(&Event::Received {
            from: PeerId(2),
            bytes: Vec::new(),
        });
        assert_eq!((two.peers, one.peers), (2, 1));
        assert_eq!(one.after(&ConnectionAction::Disconnect).peers, 0);
        assert_eq!(ConnectionStatus::default().on(&Event::Left { peer: PeerId(1) }).peers, 0);
    }
}
