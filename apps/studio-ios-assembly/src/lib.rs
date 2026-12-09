//! What the phone's Studio reads its setlists through: the songs and
//! setlists in two folders of the app's own (`setlist-files`), named here so
//! the app depends on the contract alone. It names implementations and wires
//! them: no logic.

use std::path::PathBuf;

use setlist::SetlistStore;

/// The setlist store over `songs` and `setlists`.
#[must_use]
pub fn setlist_store(songs: PathBuf, setlists: PathBuf) -> impl SetlistStore {
    setlist_files::FolderStore::new(setlist_files::Folders { songs, setlists })
}
