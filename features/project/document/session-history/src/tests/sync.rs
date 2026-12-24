//! The sync contract's promises (`sync-conformance`), kept by the session
//! document: an edit is a marker added, and two copies agree when their
//! projects do.

use crate::SessionHistory;
use marker::{MarkId, Marker, MarkerAction};
use project::ProjectState;
use sync::Update;

#[derive(Default)]
struct Rig;

impl sync_conformance::Rig for Rig {
    type Copy = SessionHistory;
    type State = ProjectState;

    fn copy(&mut self, peer: u64) -> SessionHistory {
        SessionHistory::new(peer)
    }

    fn edit(&mut self, copy: &SessionHistory, n: u64) -> Update {
        let marker = Marker::new(MarkId(n), n as f64, "edit");
        let before = sync::SharedDocument::version(copy);
        copy.execute_all(&[MarkerAction::AddMarker { marker }.into()])
            .expect("a new marker");
        sync::SharedDocument::updates_since(copy, before)
            .expect("our own version")
            .expect("the marker")
    }

    fn state(&self, copy: &SessionHistory) -> ProjectState {
        copy.state()
    }
}

sync_conformance::suite!(Rig::default);

/// What another copy sends is kept in the folder's history like any step:
/// the folder opened again has it.
#[test]
fn what_arrives_is_kept_in_the_history() {
    use sync::SharedDocument;
    let folder = tempfile::tempdir().expect("a folder");
    let session = SessionHistory::new(1);
    session.create(folder.path()).expect("a new session");
    let elsewhere = SessionHistory::new(2);
    let marker = Marker::new(MarkId(7), 2.0, "from elsewhere");
    elsewhere
        .execute_all(&[MarkerAction::AddMarker { marker: marker.clone() }.into()])
        .expect("a marker");
    let update = elsewhere.updates_since(session.version()).expect("a version").expect("the marker");
    session.receive(vec![update]).expect("an update");
    session.flush();

    let reopened = SessionHistory::new(3);
    reopened.open(folder.path()).expect("the folder opens");
    assert_eq!(reopened.state().marks.markers(), [marker]);
}
