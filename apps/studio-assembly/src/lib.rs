//! Names what the app is made of: a person's copy of the project (the Loro
//! document, `project-document`) and the carrier the copies talk over
//! (in-process: `carrier-fake`'s network, which delivers at once and loses
//! nothing unless told to). Each is wrapped in `Traced` once, here.

use std::sync::Arc;

use architect::Traced;
use carrier::{CarrierRef, PeerId};
use carrier_fake::FakeNetwork;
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

/// The copies in this process, on one network.
pub type Network = FakeNetwork;

/// A network for the copies in this process. `lose_one_in` (0: none)
/// loses that share of the messages, for tests of repair.
pub fn network(lose_one_in: u64) -> Network {
    if lose_one_in == 0 { FakeNetwork::new() } else { FakeNetwork::losing(lose_one_in, 0x5EED) }
}

/// `peer`'s carrier on `network`. Dropping it is leaving.
pub fn join(network: &Network, peer: u64) -> CarrierRef {
    Arc::new(Traced(network.join(PeerId(peer))))
}
