//! An org's songs and setlists on Drive, as a page has them: its `Studio/`
//! folder listed, the setlists' and songs' files fetched into memory
//! ([`MemoryFiles`]), and the setlist store the app runs over them. A
//! song's session is fetched when it's needed ([`fetch_files`]).
//!
//! **Written back** ([`save()`]): each file whose text changed since it was
//! read is written to Drive over the version read (its hash as listed);
//! one changed elsewhere first is refused by Drive ([`DriveError::Conflict`])
//! and read again ([`watch`] does the same for every change another
//! device makes), so an edit is never written over one not seen.
//!
//! Generic over the Drive and the store: every app's page has the same
//! rules, and the fake runs them.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::rc::Rc;

use drive_access::{DocPath, DriveAccess, DriveError, OrgId, Subscription};
use drive_walk::{AT_ONCE, walk};
use text_files::{Files as _, InMemory, MemoryFiles};

/// Where the org's folder sits in the store's paths.
const ROOT: &str = "/drive";

/// Studio's folder in an org's Drive tree.
pub const STUDIO: &str = "Studio";

/// The songs' and the setlists' folder, as the store has them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folders {
    pub songs: PathBuf,
    pub setlists: PathBuf,
}

/// The store's folders: `Songs/` and `Setlists/` of the org's Studio folder.
pub fn folders() -> Folders {
    Folders {
        songs: PathBuf::from(ROOT).join("Songs"),
        setlists: PathBuf::from(ROOT).join("Setlists"),
    }
}

/// A store path's place in the Drive tree.
pub fn doc_path(path: &Path) -> Option<DocPath> {
    DocPath::new(&format!("{STUDIO}/{}", path.strip_prefix(ROOT).ok()?.to_string_lossy()))
}

/// A Drive tree path's place in the store (none: outside Studio's folder).
pub fn store_path(path: &DocPath) -> Option<PathBuf> {
    Some(PathBuf::from(ROOT).join(path.as_str().strip_prefix(STUDIO)?.strip_prefix('/')?))
}

/// Whether a file's text comes with the listing (else when it's opened):
/// the setlists' folder (setlists, events, people, teams) and song files.
pub fn read_first(path: &DocPath) -> bool {
    path.as_str().starts_with("Studio/Setlists/") || path.as_str().ends_with(".song")
}

/// Runs a save or a read on its own: a page's own executor. Drive's
/// callbacks come from outside Dioxus, so in a browser it is the page's.
pub type Spawn = fn(Pin<Box<dyn Future<Output = ()>>>);

/// What opening is doing, as words, for the page to show as it goes.
pub type Progress = Rc<dyn Fn(String)>;

/// A library open: where it came from, and its store.
pub struct Library<D, S> {
    pub drive: D,
    pub org: OrgId,
    pub store: Rc<S>,
    /// Each file's hash on Drive, as last listed, read or written here.
    pub hashes: Rc<RefCell<BTreeMap<DocPath, String>>>,
    /// Each file's text as Drive has it (what's changed since is saved).
    saved: Rc<RefCell<BTreeMap<PathBuf, String>>>,
    /// Being written now: a change told for one of these is this page's own.
    writing: Rc<RefCell<BTreeSet<DocPath>>>,
    /// A save running, and another asked for meanwhile.
    saving: Rc<Cell<bool>>,
    again: Rc<Cell<bool>>,
    spawn: Spawn,
}

impl<D: Clone, S> Clone for Library<D, S> {
    fn clone(&self) -> Library<D, S> {
        Library {
            drive: self.drive.clone(),
            org: self.org.clone(),
            store: self.store.clone(),
            hashes: self.hashes.clone(),
            saved: self.saved.clone(),
            writing: self.writing.clone(),
            saving: self.saving.clone(),
            again: self.again.clone(),
            spawn: self.spawn,
        }
    }
}

impl<D, S> PartialEq for Library<D, S> {
    fn eq(&self, other: &Library<D, S>) -> bool {
        self.org == other.org && Rc::ptr_eq(&self.store, &other.store)
    }
}

/// `org`'s Studio folder, listed and its documents read.
///
/// # Errors
///
/// Drive refused, or couldn't be reached.
pub async fn open<D: DriveAccess + Clone, S>(
    drive: D,
    org: OrgId,
    progress: Progress,
    spawn: Spawn,
    store: impl FnOnce(Folders, MemoryFiles) -> S,
) -> Result<Library<D, S>, DriveError> {
    use futures_util::StreamExt as _;
    let list = |folder: DocPath| {
        let (drive, org) = (drive.clone(), org.clone());
        async move { drive.list(&org, Some(&folder)).await }
    };
    // Only what the store reads: the setlists' folder, and the songs' folders down
    // to the song (never into a song's Media, Backups, Peaks), not all of Studio/
    // (a real one holds sample libraries of millions of files).
    let folder = |name: &str| DocPath::new(&format!("{STUDIO}/{name}")).expect("a folder of Studio is a path");
    progress("Listing setlists…".into());
    let mut listed = walk(&list, folder("Setlists"), false, |n| {
        progress(format!("Listing setlists… {n} folders"))
    })
    .await?;
    progress("Listing songs…".into());
    listed.extend(walk(&list, folder("Songs"), true, |n| progress(format!("Listing songs… {n} folders"))).await?);
    let wanted: Vec<DocPath> = listed
        .iter()
        .filter(|entry| read_first(&entry.path))
        .map(|entry| entry.path.clone())
        .collect();
    let total = wanted.len();
    progress(format!("Reading setlists… 0/{total}"));
    let mut reads = futures_util::stream::iter(wanted.into_iter().map(|path| {
        let (drive, org) = (drive.clone(), org.clone());
        async move { (path.clone(), drive.read(&org, &path).await) }
    }))
    .buffer_unordered(AT_ONCE);
    let mut read: std::collections::BTreeMap<DocPath, String> = std::collections::BTreeMap::new();
    while let Some((path, bytes)) = reads.next().await {
        read.insert(path, String::from_utf8_lossy(&bytes?).into_owned());
        progress(format!("Reading setlists… {}/{total}", read.len()));
    }
    drop(reads);
    let hashes: BTreeMap<DocPath, String> = listed
        .iter()
        .filter_map(|entry| Some((entry.path.clone(), entry.hash.clone()?)))
        .collect();
    let saved: BTreeMap<PathBuf, String> = read
        .iter()
        .filter_map(|(path, text)| Some((store_path(path)?, text.clone())))
        .collect();
    let files = listed
        .iter()
        .filter_map(|entry| Some((store_path(&entry.path)?, read.remove(&entry.path))));
    let store = store(folders(), MemoryFiles::new(files));
    Ok(Library {
        drive,
        org,
        store: Rc::new(store),
        hashes: Rc::new(RefCell::new(hashes)),
        saved: Rc::new(RefCell::new(saved)),
        writing: Rc::default(),
        saving: Rc::default(),
        again: Rc::default(),
        spawn,
    })
}

/// What a save did: files written, and each refused because it changed
/// elsewhere first (read again since).
#[derive(Debug, Default, PartialEq)]
pub struct Saved {
    pub written: usize,
    pub conflicts: Vec<DocPath>,
}

/// Every file whose text changed since Drive had it, written over the
/// version read; one changed elsewhere first read again instead.
///
/// # Errors
///
/// Drive refused a write for another reason, or couldn't be reached.
pub async fn save<D: DriveAccess, S: InMemory>(library: &Library<D, S>) -> Result<Saved, DriveError> {
    let changed: Vec<(PathBuf, DocPath, String)> = library
        .store
        .in_memory()
        .listed()
        .into_iter()
        .filter(|(_, known)| *known)
        .filter_map(|(path, _)| {
            let text = library.store.in_memory().read(&path).ok()?;
            let same = library.saved.borrow().get(&path) == Some(&text);
            (!same).then_some((path.clone(), doc_path(&path)?, text))
        })
        .collect();
    let mut saved = Saved::default();
    for (path, doc, text) in changed {
        let base = library.hashes.borrow().get(&doc).cloned();
        library.writing.borrow_mut().insert(doc.clone());
        let wrote = library
            .drive
            .write(&library.org, &doc, text.clone().into_bytes(), base.as_deref())
            .await;
        library.writing.borrow_mut().remove(&doc);
        match wrote {
            Ok(hash) => {
                library.hashes.borrow_mut().insert(doc, hash);
                library.saved.borrow_mut().insert(path, text);
                saved.written += 1;
            }
            Err(DriveError::Conflict { .. }) => {
                reread(library, &doc).await?;
                saved.conflicts.push(doc);
            }
            Err(other) => return Err(other),
        }
    }
    Ok(saved)
}

/// [`save`] soon: one at a time, a save asked for while one runs done after it.
pub fn save_soon<D, S>(library: &Library<D, S>, told: impl Fn(Result<Saved, DriveError>) + 'static)
where
    D: DriveAccess + Clone + 'static,
    S: InMemory + 'static,
{
    library.again.set(true);
    if library.saving.replace(true) {
        return;
    }
    let (library, spawn) = (library.clone(), library.spawn);
    spawn(Box::pin(async move {
        while library.again.replace(false) {
            let saved = save(&library).await;
            told(saved);
        }
        library.saving.set(false);
    }));
}

/// `doc` read again from Drive into the store (Drive's version now).
async fn reread<D: DriveAccess, S: InMemory>(library: &Library<D, S>, doc: &DocPath) -> Result<(), DriveError> {
    let Some(path) = store_path(doc) else { return Ok(()) };
    let bytes = library.drive.read(&library.org, doc).await?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    library.store.in_memory().fill(&path, text.clone());
    library.saved.borrow_mut().insert(path, text);
    // Its hash as listed: the next write is made over this version.
    if let Some((folder, _)) = doc.as_str().rsplit_once('/')
        && let Ok(listing) = library.drive.list(&library.org, DocPath::new(folder).as_ref()).await
        && let Some(hash) = listing
            .entries
            .into_iter()
            .find(|entry| &entry.path == doc)
            .and_then(|entry| entry.hash)
    {
        library.hashes.borrow_mut().insert(doc.clone(), hash);
    }
    Ok(())
}

/// Told, until dropped, each file another device changes in the
/// setlists' folder and the songs' folders: read again into the store,
/// then `changed` called. This page's own writes aren't told.
/// While `deaf`, nothing is heard.
pub fn watch<D, S>(library: &Library<D, S>, deaf: fn() -> bool, changed: impl Fn() + 'static) -> Vec<Subscription>
where
    D: DriveAccess + Clone + 'static,
    S: InMemory + 'static,
{
    let changed: Rc<dyn Fn()> = Rc::new(changed);
    let mut folders: BTreeSet<DocPath> = library
        .store
        .in_memory()
        .listed()
        .iter()
        .filter_map(|(path, _)| doc_path(path.parent()?))
        .collect();
    folders.extend(DocPath::new("Studio/Setlists"));
    folders
        .into_iter()
        .map(|folder| {
            let (library, changed) = (library.clone(), changed.clone());
            library.drive.clone().subscribe(
                &library.org.clone(),
                &folder,
                Box::new(move |change| {
                    if deaf() {
                        return;
                    }
                    let known = library.hashes.borrow().get(&change.path).cloned();
                    if change.gone || library.writing.borrow().contains(&change.path) || (change.hash.is_some() && change.hash == known) {
                        return;
                    }
                    // A setlist's or song's file is read now (a new one too); one
                    // not read yet (a session not opened) when it's opened.
                    let read =
                        read_first(&change.path) || store_path(&change.path).is_some_and(|path| library.store.in_memory().read(&path).is_ok());
                    if let Some(hash) = change.hash.clone() {
                        library.hashes.borrow_mut().insert(change.path.clone(), hash);
                    }
                    if !read {
                        return;
                    }
                    let (library, changed, spawn) = (library.clone(), changed.clone(), library.spawn);
                    spawn(Box::pin(async move {
                        if reread(&library, &change.path).await.is_ok() {
                            changed();
                        }
                    }));
                }),
            )
        })
        .collect()
}

/// `wanted` read from Drive, all at once, into the store.
pub async fn fetch_files<D: DriveAccess + Clone, S: InMemory>(library: &Library<D, S>, wanted: Vec<PathBuf>) {
    let reads = wanted.into_iter().filter_map(|file| {
        let path = doc_path(&file)?;
        let library = library.clone();
        Some(async move { (file, library.drive.read(&library.org, &path).await) })
    });
    for (file, read) in futures_util::future::join_all(reads).await {
        if let Ok(bytes) = read {
            let text = String::from_utf8_lossy(&bytes).into_owned();
            library.store.in_memory().fill(&file, text.clone());
            library.saved.borrow_mut().insert(file, text);
        }
    }
}


#[cfg(test)]
mod tests;
