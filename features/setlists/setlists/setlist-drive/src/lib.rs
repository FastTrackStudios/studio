//! An org's songs and setlists on Drive, as a page has them: its `Studio/`
//! folder listed, the setlists' and songs' files fetched into memory
//! ([`MemoryFiles`]), and the setlist store the app runs over them. A
//! song's session is fetched when it's needed ([`fetch_files`]).
//!
//! **Written back** ([`save()`]): each file whose text changed since it was
//! read is written to Drive over the version read (its hash as listed);
//! one changed elsewhere first is refused by Drive ([`DriveError::Conflict`])
//! and read again ([`watch`] does the same for every change another
//! device makes), so an edit is never written over one not seen. The hash
//! is always that of the text held here ([`DriveAccess::hash_of`]), never one
//! a listing said of a text that didn't come. A file taken away elsewhere and
//! changed here is written anew. What was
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
use std::task::{Context, Poll, Waker};

pub mod on_device;
mod waiting;

use drive_access::{Change, DocPath, DriveAccess, DriveError, Entry, OrgId, Subscription};
use drive_walk::{AT_ONCE, walk};
use setlist::{SetlistAction, SetlistError, SetlistStore};
use song::SongId;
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

/// Puts what waits to be written away on the device (JSON; empty: nothing
/// waits). Whether it's kept there.
pub type PutAway = Rc<dyn Fn(Vec<u8>) -> Pin<Box<dyn Future<Output = bool>>>>;

/// Where what waits is put away: one at a time, the newest last.
#[derive(Default)]
struct Away {
    put: RefCell<Option<PutAway>>,
    putting: Cell<bool>,
    again: Cell<bool>,
    kept: Cell<bool>,
    /// Who wants to know what came of it.
    asking: RefCell<Vec<Waker>>,
}

impl Away {
    /// Nothing is being put away any more: `kept` is of the newest.
    async fn done(&self) {
        std::future::poll_fn(|asked| {
            if !self.putting.get() {
                return Poll::Ready(());
            }
            self.asking.borrow_mut().push(asked.waker().clone());
            Poll::Pending
        })
        .await;
    }

    async fn keep(self: Rc<Self>, waiting: Rc<RefCell<Waiting>>) {
        self.again.set(true);
        if self.putting.replace(true) {
            return;
        }
        while self.again.replace(false) {
            let Some(put) = self.put.borrow().clone() else { break };
            let json = match &*waiting.borrow() {
                waiting if waiting.is_empty() => Vec::new(),
                waiting => waiting.to_json(),
            };
            self.kept.set(put(json).await);
        }
        self.putting.set(false);
        self.asking.take().into_iter().for_each(Waker::wake);
    }
}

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
    /// Copies made of what another device's change couldn't be put together with.
    copies: Rc<RefCell<Vec<DocPath>>>,
    away: Rc<Away>,
    /// Nobody's: what's done stays on the device, and nothing is written.
    stays: Rc<Cell<bool>>,
    /// Drive couldn't be reached, and that was told; another try is due.
    unreached: Rc<Cell<Option<std::mem::Discriminant<DriveError>>>>,
    due: Rc<Cell<bool>>,
    /// Files Drive has newer than what is here, and the version it has: told
    /// of or listed, and an older copy came when they were read, or none.
    behind: Rc<RefCell<BTreeMap<DocPath, Option<String>>>>,
    /// Those of them being read.
    asking: Rc<RefCell<BTreeSet<DocPath>>>,
    /// Some of the last listing was one the device had kept.
    old_listing: Rc<Cell<bool>>,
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
            copies: self.copies.clone(),
            away: self.away.clone(),
            stays: self.stays.clone(),
            unreached: self.unreached.clone(),
            due: self.due.clone(),
            behind: self.behind.clone(),
            asking: self.asking.clone(),
            old_listing: self.old_listing.clone(),
        }
    }
}

impl<D, S> PartialEq for Library<D, S> {
    fn eq(&self, other: &Library<D, S>) -> bool {
        self.org == other.org && Rc::ptr_eq(&self.store, &other.store)
    }
}

/// What `org`'s store reads, listed: the setlists' folder, and the songs'
/// folders down to the song (never into a song's Media, Backups, Peaks), not
/// all of Studio/ (a real one holds sample libraries of millions of files).
async fn list_all<D: DriveAccess>(drive: &D, org: &OrgId, progress: &Progress) -> Result<Vec<Entry>, DriveError> {
    let list = |folder: DocPath| async move { drive.list(org, Some(&folder)).await };
    let folder = |name: &str| DocPath::new(&format!("{STUDIO}/{name}")).expect("a folder of Studio is a path");
    progress("Listing setlists…".into());
    let mut listed = walk(&list, folder("Setlists"), false, |n| {
        progress(format!("Listing setlists… {n} folders"))
    })
    .await?;
    progress("Listing songs…".into());
    listed.extend(walk(&list, folder("Songs"), true, |n| progress(format!("Listing songs… {n} folders"))).await?);
    Ok(listed)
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
    let before = drive.stood_in();
    let listed = list_all(&drive, &org, &progress).await?;
    let old_listing = drive.stood_in() != before;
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
    // Each at the version its text is of, whatever the listing said of it.
    let mut hashes: BTreeMap<DocPath, String> = listed
        .iter()
        .filter_map(|entry| Some((entry.path.clone(), entry.hash.clone()?)))
        .collect();
    let mut behind = BTreeMap::new();
    while let Some((path, bytes)) = reads.next().await {
        let bytes = bytes?;
        let hash = drive.hash_of(&bytes);
        if let Some(listed) = hashes.insert(path.clone(), hash.clone()).filter(|listed| *listed != hash) {
            behind.insert(path.clone(), Some(listed));
        }
        read.insert(path, String::from_utf8_lossy(&bytes).into_owned());
        progress(format!("Reading setlists… {}/{total}", read.len()));
    }
    drop(reads);
    let saved: BTreeMap<PathBuf, String> = read
        .iter()
        .filter_map(|(path, text)| Some((store_path(path)?, text.clone())))
        .collect();
    let files = listed
        .iter()
        .filter_map(|entry| Some((store_path(&entry.path)?, read.remove(&entry.path))));
    let store = store(folders(), MemoryFiles::new(files));
    let library = empty(drive, org, spawn, store);
    *library.hashes.borrow_mut() = hashes;
    *library.saved.borrow_mut() = saved;
    *library.behind.borrow_mut() = behind;
    library.old_listing.set(old_listing);
    Ok(library)
}

/// A library over `store` alone, nothing read from `drive`: nobody's, to be
/// kept on the device ([`on_device::stay`]).
pub fn empty<D, S>(drive: D, org: OrgId, spawn: Spawn, store: S) -> Library<D, S> {
    Library {
        drive,
        org,
        store: Rc::new(store),
        hashes: Rc::default(),
        saved: Rc::default(),
        writing: Rc::default(),
        saving: Rc::default(),
        again: Rc::default(),
        spawn,
        waiting: Rc::default(),
        lost: Rc::default(),
        copies: Rc::default(),
        away: Rc::default(),
        stays: Rc::default(),
        unreached: Rc::default(),
        due: Rc::default(),
        behind: Rc::default(),
        asking: Rc::default(),
        old_listing: Rc::default(),
    }
}

impl<D: DriveAccess, S: InMemory + SetlistStore> Library<D, S> {
    /// Whether Drive has, or may have, a file newer than what is here, to be
    /// asked for again ([`catch_up`]).
    #[must_use]
    pub fn is_behind(&self) -> bool {
        self.old_listing.get() || !self.behind.borrow().is_empty()
    }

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

    /// The chart `key` of this device's, called `title`, as a song sets made
    /// here can play (with nobody signed in: [`on_device::stay`]).
    ///
    /// # Errors
    ///
    /// Its folder isn't read as a song.
    pub fn add_chart(&self, key: &str, title: &str) -> Result<SongId, String> {
        if let Some(there) = self.waiting.borrow().charts.iter().find(|chart| chart.key == key) {
            return Ok(there.song.clone());
        }
        let title = waiting::free_title(&*self.store, title);
        let song = waiting::place_of(&*self.store, &title).ok_or_else(|| format!("{title} can't be a song"))?;
        self.waiting.borrow_mut().charts.push(waiting::OwnChart {
            key: key.to_owned(),
            title,
            song: song.clone(),
        });
        self.keep();
        Ok(song)
    }

    /// The device's chart that is `song`, by its key.
    #[must_use]
    pub fn chart_of(&self, song: &SongId) -> Option<String> {
        let waiting = self.waiting.borrow();
        waiting
            .charts
            .iter()
            .find(|chart| chart.song == *song)
            .map(|chart| chart.key.clone())
    }

    /// Something done here isn't on Drive yet.
    #[must_use]
    pub fn waits(&self) -> bool {
        !self.waiting.borrow().is_empty()
    }

    /// Whether what waits is kept on the device: a page closed now loses nothing.
    #[must_use]
    pub fn is_kept(&self) -> bool {
        !self.waits() || self.away.kept.get()
    }

    /// What pages closed before it was written left (`kept`), done here
    /// again; from now on what waits is `put_away`. The next [`save`] writes it.
    pub fn resume(&self, kept: impl IntoIterator<Item = Waiting>, put_away: PutAway) {
        for mut left in kept {
            // Written after all, the page closed before it heard so.
            for path in left.files() {
                if let Some(text) = self.saved.borrow().get(&path) {
                    left.written(&path, text);
                }
            }
            let lost = left.again(&*self.store, None);
            self.lost.set(self.lost.get() + lost);
            self.waiting.borrow_mut().join(left);
        }
        *self.away.put.borrow_mut() = Some(put_away);
        self.keep();
    }

    /// What was done with nobody signed in (`left`), done here too: its sets
    /// beside the ones there are, none changed or taken away.
    /// Its charts are projects of `project`'s making: where, by their keys.
    fn take_in(&self, mut left: Waiting, project: &dyn Fn(&str) -> String) -> Vec<(String, PathBuf)> {
        let went = left.beside(&*self.store, project);
        let lost = left.again(&*self.store, None);
        self.lost.set(self.lost.get() + lost);
        self.waiting.borrow_mut().join(left);
        went
    }

    /// What isn't on Drive.
    #[must_use]
    pub fn waiting(&self) -> Waiting {
        self.waiting.borrow().clone()
    }

    /// What waits put away now. Whether it's kept on the device.
    pub async fn kept(&self) -> bool {
        self.away.clone().keep(self.waiting.clone()).await;
        self.away.done().await;
        self.away.kept.get()
    }

    /// What waits put away: now where the device takes it at once, else on its own.
    fn keep(&self) {
        let mut putting: Pin<Box<dyn Future<Output = ()>>> = Box::pin(self.away.clone().keep(self.waiting.clone()));
        if putting.as_mut().poll(&mut Context::from_waker(Waker::noop())).is_pending() {
            (self.spawn)(putting);
        }
    }

    /// `text`, another's version of the song's file `path`, kept in a file beside
    /// it, written with the next save.
    pub fn keep_beside(&self, path: &Path, text: &str) {
        // Not a song's file by its ending: a folder's song is looked for by
        // it. Named by what's in it: another device's copy is never this one.
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let hash = self.drive.hash_of(text.as_bytes());
        let copy = path.with_file_name(format!("{name}.changed-elsewhere-{}", hash.get(..12).unwrap_or(&hash)));
        self.store.in_memory().fill(&copy, text.to_owned());
        self.copies.borrow_mut().extend(doc_path(&copy));
    }

    /// Whether something changed here isn't on Drive: leaving loses it, unless it [`is_kept`](Self::is_kept).
    pub fn unwritten(&self) -> bool {
        let known = self.store.in_memory().listed().into_iter().filter(|(_, known)| *known);
        self.waits() || known.map(|(path, _)| path).any(|path| self.edited(&path))
    }

    /// `path`'s text here isn't what Drive had when it was last read or written.
    fn edited(&self, path: &Path) -> bool {
        self.store.in_memory().read(path).ok().as_ref() != self.saved.borrow().get(path)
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
    /// Another device's sessions, changed there and here in one place: ours
    /// stands, theirs is kept in these files.
    pub copies: Vec<DocPath>,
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
    if library.stays.get() {
        library.away.clone().keep(library.waiting.clone()).await;
        return Ok(saved);
    }
    // Left at its rounds' end: something else writes it as fast.
    let mut done = Err(DriveError::Unreachable {
        why: "it keeps changing".to_owned(),
    });
    for _ in 0..ROUNDS {
        match write_changed(library, &mut saved).await {
            Ok(true) => {}
            Ok(false) => {
                done = Ok(());
                break;
            }
            Err(why) => {
                done = Err(why);
                break;
            }
        }
    }
    library.away.clone().keep(library.waiting.clone()).await;
    if let Err(why) = done {
        // Said by the save that gets through.
        library.lost.set(library.lost.get() + saved.conflicts.len());
        return Err(why);
    }
    saved.lost = library.lost.take();
    saved.copies = library.copies.take();
    Ok(saved)
}

/// The changed files written once; whether another device's change was put
/// under one, which is still to be written. One refused doesn't keep the
/// others from being written.
async fn write_changed<D: DriveAccess, S: InMemory + SetlistStore>(library: &Library<D, S>, saved: &mut Saved) -> Result<bool, DriveError> {
    // Changed here and changed back: there's nothing to write, and nothing waits.
    let waited = library.waiting.borrow().files();
    for path in waited.iter().filter(|path| !library.edited(path)) {
        if let Some(text) = library.saved.borrow().get(path) {
            library.waiting.borrow_mut().written(path, text);
        }
    }
    let changed: Vec<(PathBuf, DocPath, String)> = library
        .store
        .in_memory()
        .listed()
        .into_iter()
        .filter(|(path, known)| *known && library.edited(path))
        .filter_map(|(path, _)| Some((path.clone(), doc_path(&path)?, library.store.in_memory().read(&path).ok()?)))
        .collect();
    let (mut again, mut refused) = (false, None);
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
                match reread(library, &doc).await {
                    Ok(()) if waited || library.edited(&path) => again = true,
                    Ok(()) => saved.conflicts.push(doc),
                    Err(why @ DriveError::Unreachable { .. }) => return Err(why),
                    Err(why) => refused = Some(why),
                }
            }
            Err(why @ DriveError::Unreachable { .. }) => return Err(why),
            Err(why) => refused = Some(why),
        }
    }
    refused.map_or(Ok(again), Err)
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
            if library.stays.get() {
                // Whether it's kept is all there is to tell, so known first.
                library.away.done().await;
            }
            told(saved);
        }
        library.saving.set(false);
    }));
}

/// What a save came to, told as it's known.
pub type Told = Rc<dyn Fn(Result<Saved, DriveError>)>;

/// Waits a while before Drive is tried again.
pub type Wait = fn() -> Pin<Box<dyn Future<Output = ()>>>;

/// [`save_soon`], and while Drive can't be reached again after each `wait`,
/// until it is. `told` that it can't be once, not at every try.
pub fn save_until_there<D, S>(library: &Library<D, S>, wait: Wait, told: Told)
where
    D: DriveAccess + Clone + 'static,
    S: InMemory + SetlistStore + 'static,
{
    library.unreached.set(None);
    try_until_there(library, wait, told);
}

fn try_until_there<D, S>(library: &Library<D, S>, wait: Wait, told: Told)
where
    D: DriveAccess + Clone + 'static,
    S: InMemory + SetlistStore + 'static,
{
    let trying = library.clone();
    save_soon(library, move |saved| {
        let unreached = saved
            .as_ref()
            .err()
            .filter(|why| matches!(why, DriveError::Unreachable { .. } | DriveError::SignedOut))
            .map(std::mem::discriminant);
        let was = trying.unreached.replace(unreached);
        if unreached.is_none() || unreached != was {
            told(saved);
        }
        // One wait, however many changes are made in it.
        if unreached.is_some() && !trying.due.replace(true) {
            let (library, told) = (trying.clone(), told.clone());
            (trying.spawn)(Box::pin(async move {
                wait().await;
                library.due.set(false);
                try_until_there(&library, wait, told);
            }));
        }
    });
}

/// `doc` read again from Drive into the store (Drive's version now), and
/// what waits to be written to it done again on top. One that's gone from
/// Drive is gone from here, unless it was changed here.
async fn reread<D: DriveAccess, S: InMemory + SetlistStore>(library: &Library<D, S>, doc: &DocPath) -> Result<(), DriveError> {
    let read = library.drive.read(&library.org, doc).await;
    take_in(library, doc, read)
}

/// `doc` as `read` from Drive just now, taken into the store.
fn take_in<D: DriveAccess, S: InMemory + SetlistStore>(
    library: &Library<D, S>,
    doc: &DocPath,
    read: Result<Vec<u8>, DriveError>,
) -> Result<(), DriveError> {
    let Some(path) = store_path(doc) else { return Ok(()) };
    let bytes = match read {
        Ok(bytes) => bytes,
        Err(DriveError::NotFound { .. }) => {
            gone(library, doc, &path);
            return Ok(());
        }
        Err(why) => return Err(why),
    };
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let mut now = text.clone();
    if is_song_text(&path)
        && let Ok(here) = library.store.in_memory().read(&path)
        && library.edited(&path)
    {
        // A session's edits are its text, not actions waiting to be done again.
        let base = library.saved.borrow().get(&path).cloned();
        let (both, certain) = session_text::together::texts(base.as_deref(), &here, &text);
        if !certain {
            library.keep_beside(&path, &text);
            // Its lighting went into a show of its own there: what was changed in it here is in no other file.
            let named = |text: &str| session_text::light_show::chosen(text).0.is_some();
            if named(&text) && !named(&here) {
                library.keep_beside(&path, &here);
            }
        }
        now = both;
    }
    library.store.in_memory().fill(&path, now);
    library.hashes.borrow_mut().insert(doc.clone(), library.drive.hash_of(&bytes));
    library.saved.borrow_mut().insert(path.clone(), text.clone());
    let mut waiting = library.waiting.borrow_mut();
    // Ours, there after all: a write that got through and wasn't heard to,
    // or another page's of the same device.
    waiting.written(&path, &text);
    let lost = waiting.again(&*library.store, Some(&path));
    library.lost.set(library.lost.get() + lost);
    Ok(())
}

/// `doc` was taken away elsewhere. Changed here since it was read, it stays,
/// and is written anew: a change is never thrown away for that.
fn gone<D, S: InMemory + SetlistStore>(library: &Library<D, S>, doc: &DocPath, path: &Path) {
    let edited = library.store.in_memory().read(path).ok().as_ref() != library.saved.borrow().get(path);
    library.hashes.borrow_mut().remove(doc);
    library.saved.borrow_mut().remove(path);
    if !edited {
        // Not here either: as wanted.
        let _ = library.store.in_memory().remove(path);
    }
}

/// A song's session or a light show of its: text edited in its page.
fn is_song_text(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext == "session" || ext == session_text::light_show::EXTENSION)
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
    // Nobody's: no other device has it.
    if library.stays.get() {
        return Vec::new();
    }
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
                    if !deaf() {
                        heard(&library, change, &changed);
                    }
                }),
            )
        })
        .collect()
}

/// Another device's `change`, read again into the store, then `changed` called.
fn heard<D, S>(library: &Library<D, S>, change: Change, changed: &Rc<dyn Fn()>)
where
    D: DriveAccess + Clone + 'static,
    S: InMemory + SetlistStore + 'static,
{
    if library.writing.borrow().contains(&change.path) {
        return;
    }
    if change.gone {
        if let Some(path) = store_path(&change.path) {
            gone(library, &change.path, &path);
            changed();
        }
        return;
    }
    if change.hash.is_some() && change.hash.as_ref() == library.hashes.borrow().get(&change.path) {
        return;
    }
    // A setlist's or song's file is read now (a new one too); one
    // not read yet (a session not opened) when it's opened.
    let path = store_path(&change.path);
    if !read_first(&change.path) && !path.is_some_and(|path| library.store.in_memory().read(&path).is_ok()) {
        if let Some(hash) = change.hash {
            library.hashes.borrow_mut().insert(change.path, hash);
        }
        return;
    }
    // Asked for before, and an older copy came: read however long it takes, once at a time.
    let is_late = library.behind.borrow().contains_key(&change.path);
    if is_late {
        library.behind.borrow_mut().insert(change.path.clone(), change.hash.clone());
        if !library.asking.borrow_mut().insert(change.path.clone()) {
            return;
        }
    }
    let (library, changed, spawn) = (library.clone(), changed.clone(), library.spawn);
    spawn(Box::pin(async move {
        let read = if is_late {
            let read = library.drive.read_through(&library.org, &change.path).await;
            library.asking.borrow_mut().remove(&change.path);
            take_in(&library, &change.path, read)
        } else {
            reread(&library, &change.path).await
        };
        let held = library.hashes.borrow().get(&change.path).cloned();
        let mut behind = library.behind.borrow_mut();
        let there = behind.remove(&change.path).unwrap_or(change.hash);
        // On a slow network what the device had kept comes in its place.
        let is_behind = match &read {
            Ok(()) => held.is_some() && there.is_some() && held != there,
            Err(why) => matches!(why, DriveError::Unreachable { .. } | DriveError::SignedOut),
        };
        if is_behind {
            behind.insert(change.path, there);
        }
        drop(behind);
        // Behind for the first time, it is said too: who listens asks again.
        if read.is_ok() || (is_behind && !is_late) {
            changed();
        }
    }));
}

/// What changed on Drive while it couldn't be reached, heard now as
/// [`watch`] would have: for a library opened on what the device had kept,
/// or one that [`is_behind`](Library::is_behind).
///
/// # Errors
///
/// Drive refused, or still can't be reached.
pub async fn catch_up<D, S>(library: &Library<D, S>, changed: impl Fn() + 'static) -> Result<(), DriveError>
where
    D: DriveAccess + Clone + 'static,
    S: InMemory + SetlistStore + 'static,
{
    let changed: Rc<dyn Fn()> = Rc::new(changed);
    let progress: Progress = Rc::new(|_| {});
    let before = library.drive.stood_in();
    let listed = list_all(&library.drive, &library.org, &progress).await?;
    let is_fresh = library.drive.stood_in() == before;
    library.old_listing.set(!is_fresh);
    if is_fresh {
        let hashes = library.hashes.borrow();
        let is_here = |path: &DocPath| {
            let entry = listed.iter().find(|entry| entry.path == *path);
            entry.is_none_or(|entry| entry.hash.as_ref() == hashes.get(path))
        };
        library.behind.borrow_mut().retain(|path, _| !is_here(path));
    }
    let there: BTreeSet<&DocPath> = listed.iter().map(|entry| &entry.path).collect();
    // One not listed any more is asked for by name: gone only when Drive says so.
    let known: Vec<DocPath> = library.hashes.borrow().keys().cloned().collect();
    let missing = known
        .into_iter()
        .filter(|path| is_fresh && !there.contains(path))
        .map(|path| (path, None));
    let here = listed
        .iter()
        .filter(|entry| !entry.dir)
        .map(|entry| (entry.path.clone(), entry.hash.clone()));
    for (path, hash) in missing.chain(here) {
        let change = Change {
            org: library.org.clone(),
            path,
            hash,
            gone: false,
        };
        heard(library, change, &changed);
    }
    Ok(())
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
            if let Some(path) = doc_path(&file) {
                let hash = library.drive.hash_of(&bytes);
                let listed = library.hashes.borrow_mut().insert(path.clone(), hash.clone());
                if let Some(listed) = listed.filter(|listed| *listed != hash) {
                    library.behind.borrow_mut().insert(path, Some(listed));
                }
            }
            library.store.in_memory().fill(&file, text.clone());
            library.saved.borrow_mut().insert(file, text);
        }
    }
}

#[cfg(test)]
mod tests;
