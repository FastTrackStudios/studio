//! Names what the app is made of: a person's copy of the project (the Loro
//! document, `project-document`) and the carrier the copies talk over (the
//! loopback carrier: a relay on 127.0.0.1, so windows in one process and
//! studios in several share a session the same way). Each is wrapped in
//! `Traced` once, here.

use std::{io, net::SocketAddr, sync::Arc};

use architect::Traced;
use carrier::{CarrierRef, PeerId};
use project::ProjectRef;
use project_document::ProjectDocument;
use sync::SharedDocumentRef;

/// One copy of the project, as the project and as a shared document: one object.
pub struct ProjectCopy {
    pub project: ProjectRef,
    pub shared: SharedDocumentRef,
}

/// A new, empty copy of the project. `peer` is its author's
/// ([`session::Author::peer`]): undo takes back that author's steps only.
pub fn copy(peer: u64) -> ProjectCopy {
    let document = Arc::new(Traced(ProjectDocument::new(peer)));
    ProjectCopy {
        project: document.clone(),
        shared: document,
    }
}

/// Where a session's copies meet: a relay on 127.0.0.1, at a free port.
pub type Relay = loopback_carrier::Relay;

/// What's in flight between a relay and its peers in one process (tests).
pub type Traffic = loopback_carrier::Traffic;

/// Host a session: a relay on a free port of 127.0.0.1.
pub fn host() -> io::Result<Relay> {
    Relay::start()
}

/// The same, counting what's in flight in `traffic`.
pub fn host_counted(traffic: Traffic) -> io::Result<Relay> {
    Relay::start_counted(traffic)
}

/// `peer`'s carrier to the session at `addr` (127.0.0.1 only). Dropping it is leaving.
pub fn join(addr: SocketAddr, peer: u64) -> io::Result<CarrierRef> {
    Ok(Arc::new(Traced(loopback_carrier::join(addr, PeerId(peer))?)))
}

/// The same, counting what's in flight in `traffic`.
pub fn join_counted(addr: SocketAddr, peer: u64, traffic: Traffic) -> io::Result<CarrierRef> {
    Ok(Arc::new(Traced(loopback_carrier::join_counted(addr, PeerId(peer), traffic)?)))
}

/// Sessions on this machine: sharing starts a relay on 127.0.0.1, connecting
/// joins one at an invite's address (127.0.0.1 only). What a session host
/// (the engine's, a window's) shares and connects over.
pub fn network() -> Arc<dyn carrier::Network> {
    Arc::new(loopback_carrier::LoopbackNetwork::new(|carrier| -> CarrierRef { Arc::new(Traced(carrier)) }))
}
