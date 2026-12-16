//! What the window reads while a change holds the session.

use crate::*;

#[test]
fn the_folder_is_read_while_a_change_holds_the_session() {
    let dir = tempfile::tempdir().expect("a folder");
    let folder = dir.path().join("Song");
    let session = SessionHistory::new(1);
    session.create(&folder).expect("a new session");
    // A change under way (a save, an open, a restore holds the session
    // across disk work): a window asking every frame isn't held up.
    let held = session.inner();
    assert_eq!(session.folder(), Some(folder.clone()), "read from what was published, not waiting");
    drop(held);
    // What a change leaves is what's published once it lets go.
    let other = dir.path().join("Other");
    session.create(&other).expect("another session");
    assert_eq!(session.folder(), Some(other));
}
