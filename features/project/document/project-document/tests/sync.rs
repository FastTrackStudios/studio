//! The sync contract's promises (`sync-conformance`), kept by the shared
//! document: an edit is a marker added, and two copies agree when their
//! projects do.

use marker::{MarkId, Marker, MarkerAction};
use project::ProjectState;
use project_document::ProjectDocument;
use sync::Update;

#[derive(Default)]
struct Rig;

impl sync_conformance::Rig for Rig {
    type Copy = ProjectDocument;
    type State = ProjectState;

    fn copy(&mut self, peer: u64) -> ProjectDocument {
        ProjectDocument::new(peer)
    }

    fn edit(&mut self, copy: &ProjectDocument, n: u64) -> Update {
        let marker = Marker::new(MarkId(n), n as f64, "edit");
        Update(
            copy.execute_all(&[MarkerAction::AddMarker { marker }.into()])
                .expect("a new marker"),
        )
    }

    fn state(&self, copy: &ProjectDocument) -> ProjectState {
        copy.state()
    }
}

sync_conformance::suite!(Rig::default);
