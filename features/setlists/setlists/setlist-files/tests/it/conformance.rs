//! The files keep the store's promises, each test in a fresh folder.

use setlist::{FileProblem, Resolved, SetlistAction, SetlistError, SetlistId, SetlistStore, Setlists};
use setlist_files::{FolderStore, Folders};
use song::{Library, LibraryAction};

/// A store in folders of its own, removed with it.
struct InTemp {
    _folder: tempfile::TempDir,
    store: FolderStore,
}

fn new() -> InTemp {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let store = FolderStore::new(Folders {
        songs: folder.path().join("Songs"),
        setlists: folder.path().join("Setlists"),
    });
    InTemp { _folder: folder, store }
}

impl SetlistStore for InTemp {
    fn execute(&self, action: SetlistAction) -> Result<(), SetlistError> {
        self.store.execute(action)
    }
    fn change_library(&self, action: LibraryAction) -> Result<(), SetlistError> {
        self.store.change_library(action)
    }
    fn setlists(&self) -> Setlists {
        self.store.setlists()
    }
    fn library(&self) -> Library {
        self.store.library()
    }
    fn resolve(&self, id: SetlistId) -> Result<Resolved, SetlistError> {
        self.store.resolve(id)
    }
    fn problems(&self) -> Vec<FileProblem> {
        self.store.problems()
    }
}

setlist_conformance::suite!(new);
