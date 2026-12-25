//! An org's songs and setlists on Drive, as a page has them: its `Studio/`
//! folder listed, the setlists' and songs' files fetched into memory
//! ([`MemoryFiles`]), and the setlist store the app runs over them. A
//! song's session is fetched when it's needed ([`fetch_files`]).
//!
//! **Written back** ([`save()`]): each file whose text changed since it was
//! read is written to Drive over the version read (its hash as listed);
//! one changed elsewhere first is refused by Drive ([`DriveError::Conflict`])
//! and read again ([`watch`] does the same for every change another
//! device makes), so an edit is never written over one not seen. What was
//! done here by [`change`] is done again on top of it, and waits on the
//! device while Drive can't be reached ([`Waiting`]).
//!
//! Generic over the Drive and the store: every app's page has the same
//! rules, and the fake runs them.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::rc::Rc;

mod waiting;

use drive_access::{DocPath, DriveAccess, DriveError, OrgId, Subscription};
use drive_walk::{AT_ONCE, walk};
use setlist::{SetlistAction, SetlistError, SetlistStore};
use text_files::{Files as _, InMemory, MemoryFiles};
pub use waiting::Waiting;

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

/// Puts what waits to be written away on the device (JSON; empty: nothing waits).
pub type PutAway = Rc<dyn Fn(Vec<u8>)>;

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
    /// What was done here and isn't on Drive.
    waiting: Rc<RefCell<Waiting>>,
    /// How much of it couldn't be done again on another device's change.
    lost: Rc<Cell<usize>>,
    put_away: Rc<RefCell<Option<PutAway>>>,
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
            waiting: self.waiting.clone(),
            lost: self.lost.clone(),
            put_away: self.put_away.clone(),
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
        waiting: Rc::default(),
        lost: Rc::default(),
        put_away: Rc::default(),
    })
}

impl<D: DriveAccess, S: InMemory + SetlistStore> Library<D, S> {
    /// `action` done here; it waits until it's on Drive.
    ///
    /// # Errors
    ///
    /// The store refused it: nothing changed.
    pub fn change(&self, action: SetlistAction) -> Result<(), SetlistError> {
        self.waiting.borrow_mut().act(&*self.store, action)?;
        self.keep();
        Ok(())
    }

    /// Something done here isn't on Drive yet.
    #[must_use]
    pub fn waits(&self) -> bool {
        !self.waiting.borrow().is_empty()
    }

    /// What `kept` holds from a page closed before it was written, done here
    /// again; from now on what waits is `put_away`. The next [`save`] writes it.
    pub fn resume(&self, kept: Option<&[u8]>, put_away: PutAway) {
        let mut waiting = kept.and_then(Waiting::from_json).unwrap_or_default();
        // Written after all, the page closed before it heard so.
        for path in waiting.files() {
            if let Some(text) = self.saved.borrow().get(&path) {
                waiting.written(&path, text);
            }
        }
        let lost = waiting.again(&*self.store, None);
        self.lost.set(self.lost.get() + lost);
        *self.waiting.borrow_mut() = waiting;
        *self.put_away.borrow_mut() = Some(put_away);
        self.keep();
    }

    fn keep(&self) {
        if let Some(put_away) = &*self.put_away.borrow() {
            let waiting = self.waiting.borrow();
            put_away(if waiting.is_empty() { Vec::new() } else { waiting.to_json() });
        }
    }
}

/// What a save did: files written, and each refused because it changed
/// elsewhere first (read again since).
#[derive(Debug, Default, PartialEq)]
pub struct Saved {
    pub written: usize,
    /// Changed elsewhere first, and what was changed here let go of.
    pub conflicts: Vec<DocPath>,
    /// Things done here that couldn't be done again on top of another device's change.
    pub lost: usize,
}

/// Times a save is made over another device's newest change before it's left for the next.
const ROUNDS: usize = 5;

/// Every file whose text changed since Drive had it, written over the
/// version read. One changed elsewhere first is read again, and what was
/// done here done again on it and written.
///
/// # Errors
///
/// Drive refused a write for another reason, or couldn't be reached: what
/// was done here still waits.
pub async fn save<D: DriveAccess, S: InMemory + SetlistStore>(library: &Library<D, S>) -> Result<Saved, DriveError> {
    let mut saved = Saved::default();
    let mut done = Ok(());
    for _ in 0..ROUNDS {
        match write_changed(library, &mut saved).await {
            Ok(true) => {}
            Ok(false) => break,
            Err(why) => {
                done = Err(why);
                break;
            }
        }
    }
    library.keep();
    done?;
    saved.lost = library.lost.take();
    Ok(saved)
}

/// The changed files written once; whether another device's change was put
/// under one, which is still to be written.
async fn write_changed<D: DriveAccess, S: InMemory + SetlistStore>(library: &Library<D, S>, saved: &mut Saved) -> Result<bool, DriveError> {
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
    let mut again = false;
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
                library.waiting.borrow_mut().written(&path, &text);
                library.hashes.borrow_mut().insert(doc, hash);
                library.saved.borrow_mut().insert(path, text);
                saved.written += 1;
            }
            Err(DriveError::Conflict { .. }) => {
                let waited = library.waiting.borrow().files().contains(&path);
                reread(library, &doc).await?;
                if waited {
                    again = true;
                } else {
                    saved.conflicts.push(doc);
                }
            }
            Err(other) => return Err(other),
        }
    }
    Ok(again)
}

/// [`save`] soon: one at a time, a save asked for while one runs done after it.
pub fn save_soon<D, S>(library: &Library<D, S>, told: impl Fn(Result<Saved, DriveError>) + 'static)
where
    D: DriveAccess + Clone + 'static,
    S: InMemory + SetlistStore + 'static,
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

/// `doc` read again from Drive into the store (Drive's version now), and
/// what waits to be written to it done again on top.
async fn reread<D: DriveAccess, S: InMemory + SetlistStore>(library: &Library<D, S>, doc: &DocPath) -> Result<(), DriveError> {
    let Some(path) = store_path(doc) else { return Ok(()) };
    // The hash first, then the text: a change landing between the two leaves
    // the older hash, so the next write is refused and read again. The other
    // way round it would be written over.
    let hash = match doc.as_str().rsplit_once('/') {
        Some((folder, _)) => library
            .drive
            .list(&library.org, DocPath::new(folder).as_ref())
            .await
            .ok()
            .and_then(|listing| listing.entries.into_iter().find(|entry| &entry.path == doc)?.hash),
        None => None,
    };
    let bytes = library.drive.read(&library.org, doc).await?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    library.store.in_memory().fill(&path, text.clone());
    library.saved.borrow_mut().insert(path.clone(), text);
    // Together with the text: until here, what's written is over the version before.
    if let Some(hash) = hash {
        library.hashes.borrow_mut().insert(doc.clone(), hash);
    }
    let lost = library.waiting.borrow_mut().again(&*library.store, Some(&path));
    library.lost.set(library.lost.get() + lost);
    Ok(())
}

/// Told, until dropped, each file another device changes in the
/// setlists' folder and the songs' folders: read again into the store,
/// then `changed` called ([`save_soon`] is due if the library [`waits`]:
/// what's done here is on top of it). This page's own writes aren't told.
///
/// [`waits`]: Library::waits
/// While `deaf`, nothing is heard.
pub fn watch<D, S>(library: &Library<D, S>, deaf: fn() -> bool, changed: impl Fn() + 'static) -> Vec<Subscription>
where
    D: DriveAccess + Clone + 'static,
    S: InMemory + SetlistStore + 'static,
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
                    let read = read_first(&change.path)
                        || store_path(&change.path).is_some_and(|path| library.store.in_memory().read(&path).is_ok());
                    if !read {
                        if let Some(hash) = change.hash.clone() {
                            library.hashes.borrow_mut().insert(change.path.clone(), hash);
                        }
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
