//! The sync contract's promises (`sync-conformance`), kept by the shared
//! document: an edit is a marker added, and two copies agree when their
//! projects do.

use crate::ProjectDocument;
use marker::{MarkId, Marker, MarkerAction};
use project::ProjectState;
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

#[test]
fn publication_reuses_the_worker_bytes_only_for_that_step() {
    use sync::{SharedDocument, Version};
    let doc = ProjectDocument::new(1);
    let other = ProjectDocument::new(2);
    let edit = |id| {
        MarkerAction::AddMarker {
            marker: Marker::new(MarkId(id), id as f64, "edit"),
        }
        .into()
    };
    let before = Version(doc.version());
    project::Project::execute(&doc, edit(1)).unwrap();
    let first = doc.publication.lock().unwrap().as_ref().unwrap().update.0.as_ptr();
    let bytes = doc.updates_since(before.clone()).unwrap().unwrap();
    assert_eq!(bytes.0.as_ptr(), first);
    other.receive(vec![bytes]).unwrap();
    assert_eq!(doc.state(), other.state());
    project::Project::execute_all(&doc, vec![edit(2), edit(3)]).unwrap();
    let all = doc.updates_since(before).unwrap().unwrap();
    let third = ProjectDocument::new(3);
    third.receive(vec![all]).unwrap();
    assert_eq!(doc.state(), third.state());
    let after_first = Version(other.version());
    let concurrent = third.execute_all(&[edit(4)]).unwrap();
    doc.receive(vec![Update(concurrent)]).unwrap();
    other.receive(vec![doc.updates_since(after_first).unwrap().unwrap()]).unwrap();
    assert_eq!(other.state(), doc.state());
}
