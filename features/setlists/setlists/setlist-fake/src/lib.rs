//! A setlist store in memory, for tests, kept by the contracts' rules
//! (`Setlists::apply`, `Library::apply`), so it keeps the same promises as
//! the files (`setlist-conformance`). A song with a session is "here" at
//! its session folder's relative path, as if the root were `/`.

use std::sync::{Mutex, MutexGuard, PoisonError};

use setlist::{Availability, FileProblem, NotHere, Piece, Resolved, SetlistAction, SetlistError, SetlistId, SetlistStore, Setlists};
use song::{Library, LibraryAction};

#[derive(Default)]
pub struct MemoryStore {
    inner: Mutex<(Library, Setlists)>,
}

impl MemoryStore {
    pub fn new() -> MemoryStore {
        MemoryStore::default()
    }

    /// Nothing that holds it can panic halfway through a change.
    fn lock(&self) -> MutexGuard<'_, (Library, Setlists)> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl SetlistStore for MemoryStore {
    fn execute(&self, action: SetlistAction) -> Result<(), SetlistError> {
        let mut inner = self.lock();
        inner.1 = inner.1.apply(&action, &inner.0)?;
        Ok(())
    }

    fn change_library(&self, action: LibraryAction) -> Result<(), SetlistError> {
        let mut inner = self.lock();
        inner.0 = inner.0.apply(&action)?;
        Ok(())
    }

    fn setlists(&self) -> Setlists {
        self.lock().1.clone()
    }

    fn library(&self) -> Library {
        self.lock().0.clone()
    }

    fn resolve(&self, id: SetlistId) -> Result<Resolved, SetlistError> {
        let inner = self.lock();
        let setlist = inner.1.get(&id).ok_or(SetlistError::NoSuchSetlist { setlist: id })?.clone();
        let availability = setlist
            .entries
            .iter()
            .map(|entry| match &entry.piece {
                Piece::Section { .. } | Piece::Item { .. } => Availability::NotASong,
                Piece::Song {
                    song, title, arrangement, ..
                } => match inner.0.get_or_titled(song, title) {
                    None => Availability::NotHere(NotHere::NotInLibrary),
                    Some(placed) => match placed.session_folder(arrangement.as_deref()) {
                        Ok(Some(folder)) => Availability::Here {
                            folder: format!("/{folder}"),
                            chart: None,
                            length: placed.song.length,
                            key: placed.song.key,
                        },
                        Ok(None) => Availability::NotHere(NotHere::NoSession),
                        Err(_) => Availability::NotHere(NotHere::NoSuchArrangement {
                            name: arrangement.clone().unwrap_or_default(),
                        }),
                    },
                },
            })
            .collect();
        Ok(Resolved { setlist, availability })
    }

    fn problems(&self) -> Vec<FileProblem> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests;
