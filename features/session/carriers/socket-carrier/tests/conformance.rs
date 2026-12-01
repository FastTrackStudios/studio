//! The socket carrier keeps the contract's promises, over a real Unix
//! socket in a private folder. Settling waits on the traffic counts, never
//! a fixed time.

use std::time::Duration;

use carrier::PeerId;
use socket_carrier::{Admit, Relay, SocketCarrier, Traffic, door::Pass, join_with};

struct Socket {
    _folder: tempfile::TempDir,
    relay: Relay,
    pass: Pass,
    traffic: Traffic,
}

impl Default for Socket {
    fn default() -> Socket {
        let folder = tempfile::tempdir().expect("a folder");
        std::fs::set_permissions(folder.path(), std::os::unix::fs::PermissionsExt::from_mode(0o700)).expect("made private");
        socket_carrier::door::private_folder(folder.path()).expect("private");
        let traffic = Traffic::default();
        let pass = Pass::mint().expect("a pass");
        let relay = Relay::start_with(&folder.path().join("s.sock"), pass.clone(), Admit::default(), traffic.clone()).expect("a relay");
        Socket {
            _folder: folder,
            relay,
            pass,
            traffic,
        }
    }
}

impl carrier_conformance::Rig for Socket {
    type Carrier = SocketCarrier;

    fn join(&mut self, peer: PeerId) -> SocketCarrier {
        join_with(
            self.relay.path(),
            peer,
            Some(&self.pass),
            self.traffic.clone(),
            socket_carrier::HostGone::default(),
        )
        .expect("the relay lets the pass in")
    }

    fn settle(&mut self) {
        assert!(self.traffic.settle(Duration::from_secs(10)), "everything in flight arrived");
    }
}

carrier_conformance::suite!(Socket::default);
