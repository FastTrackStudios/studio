//! The songs and setlists as a browser reads them: an org's `Studio/`
//! folder of the Drive tree listed from Drive, its setlists' and songs' files fetched
//! into memory, and the same setlist store desktop Studio runs over them
//! (`setlist-files`). A song's session is fetched when its set opens. The
//! rest is studio-ios's `library`, read from memory instead of a disk.
//!
//! **Written back** ([`save`]): each file whose text changed since it was
//! read is written to Drive over the version read (its hash as listed);
//! one changed elsewhere first is refused by Drive ([`DriveError::Conflict`])
//! and read again ([`watch`] does the same for every change another
//! device makes), so an edit is never written over one not seen.

#![cfg_attr(not(feature = "session-pages"), allow(dead_code, reason = "saving to Drive is the Session views' (the only pages that edit): without them nothing is saved"))]

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use drive_access::{DocPath, DriveAccess, DriveError, OrgId, Subscription};
use launcher_model::navigation::Opened;
use launcher_model::{Launcher, RowKind, RunningOrder, SessionCard};
use project::ProjectState;
use setlist::{SetlistId, SetlistStore as _};
use studio_web_assembly::{AnyDrive, Files as _, Store};

/// Where the org's folder sits in the store's paths.
const ROOT: &str = "/drive";

/// Studio's folder in an org's Drive tree.
pub const STUDIO: &str = "Studio";

/// The store's folders: `Songs/` and `Setlists/` of the org's Studio folder.
pub fn folders() -> studio_web_assembly::Folders {
    studio_web_assembly::Folders { songs: PathBuf::from(ROOT).join("Songs"), setlists: PathBuf::from(ROOT).join("Setlists") }
}

/// A store path's place in the Drive tree.
pub fn doc_path(path: &Path) -> Option<DocPath> {
    DocPath::new(&format!("{STUDIO}/{}", path.strip_prefix(ROOT).ok()?.to_string_lossy()))
}

/// A Drive tree path's place in the store (none: outside Studio's folder).
fn store_path(path: &DocPath) -> Option<PathBuf> {
    Some(PathBuf::from(ROOT).join(path.as_str().strip_prefix(STUDIO)?.strip_prefix('/')?))
}

/// Whether a file's text comes with the listing (else when it's opened):
/// the setlists' folder (setlists, events, people, teams) and song files.
fn read_first(path: &DocPath) -> bool {
    path.as_str().starts_with("Studio/Setlists/") || path.as_str().ends_with(".song")
}

/// How many folder listings or file reads are asked of Drive at once. A real
/// library is tens of thousands of folders (sample libraries, a song's Media,
/// Backups and Peaks): asked all at once they are tens of thousands of requests in
/// flight, which the page, the proxy and the tailnet each queue without a word
/// (the page stuck on "Opening…").
const AT_ONCE: usize = 8;

/// More folders than a library of songs and setlists has. Past it the walk stops
/// and says where, rather than listing a drive.
const MAX_FOLDERS: usize = 1_500;

/// How far below its root the store looks (setlist-files' `DEPTH`).
const DEPTH: usize = 8;

/// What opening is doing, as words, for the page to show as it goes.
pub type Progress = Rc<dyn Fn(String)>;

/// Whether `entries` (a folder's) make it a song, by the store's own rule
/// (setlist-files' `songs_in`): a `.song` file, session text, or a session's
/// history. A song's folder is not looked into further: its Media, Backups and
/// Peaks are its own, fetched when its set opens.
fn is_song_folder(entries: &[drive_access::Entry]) -> bool {
    entries.iter().filter(|entry| !entry.dir).any(|entry| {
        let name = entry.path.as_str().rsplit('/').next().unwrap_or_default().to_ascii_lowercase();
        name.ends_with(".song") || name.ends_with(".session") || name.starts_with(".session-history")
    })
}

/// Every file under `root`, a level of folders at a time, `AT_ONCE` listings in
/// flight, `say` told how many folders are listed. With `songs`, a song's folder
/// is listed but not descended into. A folder that isn't there is empty. Refused
/// past `MAX_FOLDERS`.
///
/// # Errors
///
/// Drive refused or couldn't be reached for a folder, or the tree is no folder of songs.
async fn walk<L, F>(list: &L, root: DocPath, songs: bool, say: impl Fn(usize)) -> Result<Vec<drive_access::Entry>, DriveError>
where
    L: Fn(DocPath) -> F,
    F: std::future::Future<Output = Result<drive_access::Listing, DriveError>>,
{
    use futures_util::StreamExt as _;
    let mut files = Vec::new();
    let mut level = vec![root.clone()];
    let (mut asked, mut done) = (0, 0);
    for _ in 0..=DEPTH {
        if level.is_empty() {
            break;
        }
        asked += level.len();
        if asked > MAX_FOLDERS {
            return Err(DriveError::Unexpected { why: format!("{} has more than {MAX_FOLDERS} folders: it is no folder of songs or setlists", root.as_str()) });
        }
        let mut listings = futures_util::stream::iter(std::mem::take(&mut level).into_iter().map(|folder| {
            let listing = list(folder.clone());
            async move { (folder, listing.await) }
        }))
        .buffer_unordered(AT_ONCE);
        while let Some((_, listing)) = listings.next().await {
            let entries = match listing {
                Ok(listing) => listing.entries,
                Err(DriveError::NotFound { .. }) => Vec::new(),
                Err(other) => return Err(other),
            };
            let song = songs && is_song_folder(&entries);
            for entry in entries {
                match (entry.dir, song) {
                    (true, false) => level.push(entry.path),
                    // A song's Ignition folder holds its light shows: listed, so Ignition's Overview
                    // can say a song's show is there; its files are read when the stage plays one.
                    (true, true) if entry.path.as_str().ends_with("/Ignition") => level.push(entry.path),
                    (true, true) => {}
                    (false, _) => files.push(entry),
                }
            }
            done += 1;
            say(done);
        }
    }
    Ok(files)
}

/// A library open: where it came from, and its store.
#[derive(Clone)]
pub struct Library {
    pub drive: AnyDrive,
    pub org: OrgId,
    pub store: Rc<Store>,
    /// Each file's hash on Drive, as last listed, read or written here.
    pub hashes: Rc<RefCell<BTreeMap<DocPath, String>>>,
    /// Each file's text as Drive has it (what's changed since is saved).
    saved: Rc<RefCell<BTreeMap<PathBuf, String>>>,
    /// Being written now: a change told for one of these is this page's own.
    writing: Rc<RefCell<BTreeSet<DocPath>>>,
    /// A save running, and another asked for meanwhile.
    saving: Rc<Cell<bool>>,
    again: Rc<Cell<bool>>,
}

impl PartialEq for Library {
    fn eq(&self, other: &Library) -> bool {
        self.org == other.org && Rc::ptr_eq(&self.store, &other.store)
    }
}

/// `org`'s Studio folder, listed and its documents read.
///
/// # Errors
///
/// Drive refused, or couldn't be reached.
pub async fn open(drive: AnyDrive, org: OrgId, progress: Progress) -> Result<Library, DriveError> {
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
    let mut listed = walk(&list, folder("Setlists"), false, |n| progress(format!("Listing setlists… {n} folders"))).await?;
    progress("Listing songs…".into());
    listed.extend(walk(&list, folder("Songs"), true, |n| progress(format!("Listing songs… {n} folders"))).await?);
    let wanted: Vec<DocPath> = listed.iter().filter(|entry| read_first(&entry.path)).map(|entry| entry.path.clone()).collect();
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
    let hashes: BTreeMap<DocPath, String> = listed.iter().filter_map(|entry| Some((entry.path.clone(), entry.hash.clone()?))).collect();
    let saved: BTreeMap<PathBuf, String> = read.iter().filter_map(|(path, text)| Some((store_path(path)?, text.clone()))).collect();
    let files = listed.iter().filter_map(|entry| Some((store_path(&entry.path)?, read.remove(&entry.path))));
    let store = studio_web_assembly::store(folders(), studio_web_assembly::MemoryFiles::new(files));
    Ok(Library {
        drive,
        org,
        store: Rc::new(store),
        hashes: Rc::new(RefCell::new(hashes)),
        saved: Rc::new(RefCell::new(saved)),
        writing: Rc::default(),
        saving: Rc::default(),
        again: Rc::default(),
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
pub async fn save(library: &Library) -> Result<Saved, DriveError> {
    let changed: Vec<(PathBuf, DocPath, String)> = library
        .store
        .files()
        .listed()
        .into_iter()
        .filter(|(_, known)| *known)
        .filter_map(|(path, _)| {
            let text = library.store.files().read(&path).ok()?;
            let same = library.saved.borrow().get(&path) == Some(&text);
            (!same).then_some((path.clone(), doc_path(&path)?, text))
        })
        .collect();
    let mut saved = Saved::default();
    for (path, doc, text) in changed {
        let base = library.hashes.borrow().get(&doc).cloned();
        library.writing.borrow_mut().insert(doc.clone());
        let wrote = library.drive.write(&library.org, &doc, text.clone().into_bytes(), base.as_deref()).await;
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
pub fn save_soon(library: &Library, told: impl Fn(Result<Saved, DriveError>) + 'static) {
    library.again.set(true);
    if library.saving.replace(true) {
        return;
    }
    let library = library.clone();
    spawn(async move {
        while library.again.replace(false) {
            let saved = save(&library).await;
            told(saved);
        }
        library.saving.set(false);
    });
}

/// `doc` read again from Drive into the store (Drive's version now).
async fn reread(library: &Library, doc: &DocPath) -> Result<(), DriveError> {
    let Some(path) = store_path(doc) else { return Ok(()) };
    let bytes = library.drive.read(&library.org, doc).await?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    library.store.files().fill(&path, text.clone());
    library.saved.borrow_mut().insert(path, text);
    // Its hash as listed: the next write is made over this version.
    if let Some((folder, _)) = doc.as_str().rsplit_once('/')
        && let Ok(listing) = library.drive.list(&library.org, DocPath::new(folder).as_ref()).await
        && let Some(hash) = listing.entries.into_iter().find(|entry| &entry.path == doc).and_then(|entry| entry.hash)
    {
        library.hashes.borrow_mut().insert(doc.clone(), hash);
    }
    Ok(())
}

/// Told, until dropped, each file another device changes in the
/// setlists' folder and the songs' folders: read again into the store,
/// then `changed` called. This page's own writes aren't told.
pub fn watch(library: &Library, changed: impl Fn() + 'static) -> Vec<Subscription> {
    let changed: Rc<dyn Fn()> = Rc::new(changed);
    let mut folders: BTreeSet<DocPath> = library.store.files().listed().iter().filter_map(|(path, _)| doc_path(path.parent()?)).collect();
    folders.extend(DocPath::new("Studio/Setlists"));
    folders
        .into_iter()
        .map(|folder| {
            let (library, changed) = (library.clone(), changed.clone());
            library.drive.clone().subscribe(
                &library.org.clone(),
                &folder,
                Box::new(move |change| {
                    // The demo's reset is at hand: this page reloads, and the file is about to be gone.
                    if crate::demo::resetting() {
                        return;
                    }
                    let known = library.hashes.borrow().get(&change.path).cloned();
                    if change.gone || library.writing.borrow().contains(&change.path) || (change.hash.is_some() && change.hash == known) {
                        return;
                    }
                    // A setlist's or song's file is read now (a new one too); one
                    // not read yet (a session not opened) when it's opened.
                    let read = read_first(&change.path) || store_path(&change.path).is_some_and(|path| library.store.files().read(&path).is_ok());
                    if let Some(hash) = change.hash.clone() {
                        library.hashes.borrow_mut().insert(change.path.clone(), hash);
                    }
                    if !read {
                        return;
                    }
                    let (library, changed) = (library.clone(), changed.clone());
                    spawn(async move {
                        if reread(&library, &change.path).await.is_ok() {
                            changed();
                        }
                    });
                }),
            )
        })
        .collect()
}

/// `work` run on its own. Drive's callbacks come from outside Dioxus, so
/// in the browser it goes to the page's executor, not Dioxus's `spawn`.
fn spawn(work: impl std::future::Future<Output = ()> + 'static) {
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen_futures::spawn_local(work);
    #[cfg(not(target_arch = "wasm32"))]
    dioxus::prelude::spawn(work);
}

/// Each song of `order` whose session isn't read yet, fetched; then the
/// light show each session names (its `light-show` line), which reading the
/// song joins in: a song with a show doesn't read until its show is here.
pub async fn fetch_sessions(library: &Library, order: &RunningOrder) {
    let sessions: Vec<PathBuf> = order
        .songs()
        .iter()
        .filter_map(|row| match &row.what {
            RowKind::Song { folder: Some(folder), .. } => session_file(&library.store, Path::new(folder)),
            _ => None,
        })
        .collect();
    fetch_files(library, sessions.iter().filter(|file| unread(&library.store, file)).cloned().collect()).await;
    let shows = sessions.iter().filter_map(|session| named_show(&library.store, session)).filter(|file| unread(&library.store, file)).collect();
    fetch_files(library, shows).await;
}

/// Listed but not read yet.
fn unread(store: &Store, file: &Path) -> bool {
    store.files().read(file).is_err() && store.files().is_file(file)
}

/// The show file a session's `light-show` line names, beside it.
fn named_show(store: &Store, session: &Path) -> Option<PathBuf> {
    let text = store.files().read(session).ok()?;
    let name = session_text::light_show::chosen(&text).0?;
    Some(session_text::light_show::file(session.parent()?, &name))
}

/// `wanted` read from Drive, all at once, into the store.
async fn fetch_files(library: &Library, wanted: Vec<PathBuf>) {
    let reads = wanted.into_iter().filter_map(|file| {
        let path = doc_path(&file)?;
        let library = library.clone();
        Some(async move { (file, library.drive.read(&library.org, &path).await) })
    });
    for (file, read) in futures_util::future::join_all(reads).await {
        if let Ok(bytes) = read {
            let text = String::from_utf8_lossy(&bytes).into_owned();
            library.store.files().fill(&file, text.clone());
            library.saved.borrow_mut().insert(file, text);
        }
    }
}

/// A session folder's own file: `<folder>/<folder's name>.session`.
/// What Home lists; `today` as Home says it.
pub fn home(store: &Store, today: setlist::Date) -> Launcher {
    let all = store.setlists();
    let library = store.library();
    let setlists = launcher_model::setlist_cards(&all);
    let root = folders().songs.display().to_string();
    let sessions = if library.is_empty() { sessions(store) } else { launcher_model::library_sessions(&library, &all, &root, |_| 0, |_| None) };
    let records = launcher_model::record_cards(&setlists, &all, &library, |_| None);
    let shows = launcher_model::show_cards(&all, &setlists, |_| None);
    Launcher {
        setlists,
        shows,
        sessions,
        records,
        songs_folder: root,
        setlists_folder: folders().setlists.display().to_string(),
        today: Some(today),
        ..Launcher::default()
    }
}

/// The session folders in the songs' folder.
fn sessions(store: &Store) -> Vec<SessionCard> {
    launcher_home::sessions(&InMemory(store), &folders().songs)
}

/// The project a session folder's file describes.
///
/// # Errors
///
/// The file isn't there, isn't fetched, or doesn't read (the words).
pub fn read_session(store: &Store, folder: &Path) -> Result<ProjectState, String> {
    launcher_home::read_session(&InMemory(store), folder)
}

/// Setlist `id`'s running order, its teams, each song given the key, tempo
/// and length its chart says where the set doesn't (`launcher_home`'s).
pub fn running_order(store: &Store, id: &SetlistId) -> Option<RunningOrder> {
    let mut order = launcher_home::running_order(&InMemory(store), store, id, None, true)?;
    order.lights = lights_of(store, &order);
    Some(order)
}

/// Ignition's Overview: each song's show. A song's session is read when it is
/// opened, not with the listing, so most are not here to name their show on its
/// `light-show` line: those go by their `Ignition/` folder, as listed (the show
/// there, the first when there are several), else dark.
fn lights_of(store: &Store, order: &RunningOrder) -> Vec<(setlist::EntryId, launcher_model::SongLights)> {
    use launcher_model::SongLights;
    let named = launcher_home::song_lights(&InMemory(store), order);
    order
        .songs()
        .into_iter()
        .filter_map(|row| {
            let RowKind::Song { folder: Some(folder), .. } = &row.what else { return None };
            let lights = named.iter().find(|(entry, _)| *entry == row.entry).map(|(_, lights)| lights.clone());
            let lights = lights.unwrap_or_else(|| listed_show(store, Path::new(folder)).map_or(SongLights::Dark, |name| SongLights::Show { name }));
            Some((row.entry, lights))
        })
        .collect()
}

/// The name of the show in a song folder's `Ignition/` (the first, sorted), as listed.
fn listed_show(store: &Store, folder: &Path) -> Option<String> {
    let mut names: Vec<String> = store
        .files()
        .entries(&folder.join(session_text::light_show::FOLDER))
        .unwrap_or_default()
        .iter()
        .filter(|path| path.extension().is_some_and(|ext| ext == session_text::light_show::EXTENSION))
        .filter_map(|path| path.file_stem().map(|stem| stem.to_string_lossy().into_owned()))
        .collect();
    names.sort();
    names.into_iter().next()
}

/// What a song's session names to play on the stage: the show on its
/// `light-show` line, its session's place in Drive and its show file's, when
/// the show's file was listed.
pub fn song_show(library: &Library, folder: &Path) -> Option<SongShow> {
    let session = session_file(&library.store, folder)?;
    // The session's own word when it is here, else the show listed in the song's `Ignition/`.
    let named = library.store.files().read(&session).ok().and_then(|text| session_text::light_show::chosen(&text.lines().take(16).collect::<Vec<_>>().join("\n")).0);
    let name = named.or_else(|| listed_show(&library.store, folder))?;
    let file = session_text::light_show::file(folder, &name);
    library.store.files().is_file(&file).then_some(())?;
    Some(SongShow { name, session: doc_path(&session)?, file: doc_path(&file)? })
}

/// A song's show: its name, and where its session and its show file are in Drive.
#[derive(Debug, Clone, PartialEq)]
pub struct SongShow {
    pub name: String,
    pub session: DocPath,
    pub file: DocPath,
}

/// A song folder's session file, as the library holds it.
pub fn session_file(store: &Store, folder: &Path) -> Option<PathBuf> {
    launcher_home::session_file(&InMemory(store), folder)
}

/// The library's files as Home reads them: those fetched from Drive.
pub struct InMemory<'a>(pub &'a Store);

impl launcher_home::files::SongFiles for InMemory<'_> {
    fn entries(&self, folder: &Path) -> Vec<PathBuf> {
        self.0.files().entries(folder).unwrap_or_default()
    }

    fn is_file(&self, path: &Path) -> bool {
        self.0.files().is_file(path)
    }

    fn is_dir(&self, path: &Path) -> bool {
        self.0.files().is_dir(path)
    }

    fn read(&self, path: &Path) -> Result<String, String> {
        self.0.files().read(path).map_err(|why| why.to_string())
    }
}

/// The setlist called `name`, if there is one.
pub fn setlist_named(store: &Store, name: &str) -> Option<SetlistId> {
    let sets = store.setlists();
    // By name first (`?setlist=Sunday Morning`), then by id (`/setlists/<id>`).
    sets.setlists().find(|set| set.name == name).or_else(|| sets.setlists().find(|set| set.id.0 == name)).map(|set| set.id.clone())
}

/// The setlist whose file is `path` (what a share link opens).
pub fn setlist_at(store: &Store, path: &DocPath) -> Option<SetlistId> {
    let loaded = store.load();
    let wanted = store_path(path)?;
    loaded.setlist_files.iter().find(|(_, file)| file.path == wanted).map(|(id, _)| id.clone())
}

/// The setlist a share link opens: the first `.setlist` among its files.
pub fn shared_setlist(store: &Store, shared: &drive_access::Shared) -> Option<SetlistId> {
    shared.files.iter().filter(|file| file.path.as_str().ends_with(".setlist")).find_map(|file| setlist_at(store, &file.path))
}

/// A song of a set as Chart and Lyrics show it (`launcher_home`'s).
pub type SongRead = launcher_home::SongRead;

/// Song `n` of `order`'s songs, read from its session's file.
pub fn read_song(store: &Store, order: &RunningOrder, n: usize) -> Option<SongRead> {
    launcher_home::read_song(&InMemory(store), order, n)
}

/// A chart's words, lit as sung (Studio's `screen::lyrics_of`).
#[cfg(feature = "chart-pages")]
pub fn lyrics_of(page: &chart::ChartPage) -> lyrics_view::view::Words {
    let mut stamps: Vec<(f64, String)> = page
        .sections
        .iter()
        .flat_map(|section| section.bars.iter())
        .filter_map(|bar| bar.lyric.as_ref().map(|words| (bar, words)))
        .flat_map(|(bar, words)| bar.plays.iter().map(move |(start, _)| (*start, words.clone())))
        .collect();
    stamps.sort_by(|a, b| a.0.total_cmp(&b.0));
    let lines = stamps.into_iter().fold(Vec::<(f64, String)>::new(), |mut lines, (at, words)| {
        match lines.last_mut() {
            Some((_, broken)) if broken.ends_with('-') => broken.push_str(&words),
            _ => lines.push((at, words)),
        }
        lines
    });
    let sections = page
        .sections
        .iter()
        .filter_map(|section| {
            let plays = section.bars.iter().flat_map(|bar| bar.plays.iter());
            let (start, end) = plays.fold((f64::INFINITY, f64::NEG_INFINITY), |(start, end), (s, e)| (start.min(*s), end.max(*e)));
            (start < end).then(|| (section.name.clone(), start, end, None))
        })
        .collect();
    lyrics_view::view::Words::from_page(lines, sections, page.title.clone(), None)
}

/// Where each section of `page` starts, seconds, in order.
pub fn section_starts(page: &chart::ChartPage) -> Vec<f64> {
    let mut starts: Vec<f64> = page
        .sections
        .iter()
        .filter_map(|section| section.bars.iter().flat_map(|bar| bar.plays.iter().map(|(start, _)| *start)).reduce(f64::min))
        .collect();
    starts.sort_by(f64::total_cmp);
    starts
}

/// The section start `by` sections from `at` (-1 the one before: this
/// section's start, or the one before when `at` is within a second of it).
pub fn section_step(starts: &[f64], at: f64, by: isize) -> Option<f64> {
    let current = starts.iter().rposition(|start| *start <= at + 1e-6)?;
    let current = if by < 0 && at - starts[current] < 1.0 { current } else if by < 0 { current + 1 } else { current };
    let to = current.checked_add_signed(by)?;
    starts.get(to).copied()
}

/// The setlist a `where` shows, if it shows one.
pub fn setlist_of(stack: &[Opened]) -> Option<SetlistId> {
    stack.iter().rev().find_map(|opened| match opened {
        Opened::Setlist(id) | Opened::Notes(id) => Some(id.clone()),
        Opened::Session(_) | Opened::Show(_) | Opened::Realtime => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A library the shape of a real one: 35 songs each with Media, Backups and Peaks
    /// folders (and a group folder of two more), setlists with a People folder, and
    /// `libraries` sample-library folders of Studio/Libraries beside them.
    fn big_library(folder: &DocPath, libraries: usize, asked: &RefCell<Vec<String>>) -> Result<drive_access::Listing, DriveError> {
        let entry = |path: String, dir: bool| drive_access::Entry { path: DocPath::new(&path).unwrap(), dir, size: 0, hash: (!dir).then(|| "h".to_owned()) };
        asked.borrow_mut().push(folder.as_str().to_owned());
        let at = folder.as_str();
        let entries = match at {
            "Studio/Setlists" => vec![entry("Studio/Setlists/Sunday.setlist".into(), false), entry("Studio/Setlists/People".into(), true)],
            "Studio/Setlists/People" => vec![entry("Studio/Setlists/People/a.person".into(), false)],
            "Studio/Songs" => (1..=33).map(|n| entry(format!("Studio/Songs/Song {n:02}"), true)).chain([entry("Studio/Songs/Album".into(), true)]).collect(),
            "Studio/Songs/Album" => ["One", "Two"].iter().map(|song| entry(format!("Studio/Songs/Album/{song}"), true)).collect(),
            "Studio/Libraries" => (0..libraries).map(|n| entry(format!("Studio/Libraries/L{n}"), true)).collect(),
            // Song 01 has a light show: its Ignition folder is listed, nothing else of a song's is.
            "Studio/Songs/Song 01/Ignition" => vec![entry("Studio/Songs/Song 01/Ignition/Recital.ignition".into(), false)],
            song if song.starts_with("Studio/Songs/") && song.matches('/').count() <= 3 && !song.ends_with("Album") => {
                let shows = (song == "Studio/Songs/Song 01").then(|| entry(format!("{song}/Ignition"), true));
                ["Media", "Backups", "Peaks"].iter().map(|sub| entry(format!("{song}/{sub}"), true)).chain(shows).chain([entry(format!("{song}/{}.session", song.rsplit('/').next().unwrap()), false)]).collect()
            }
            _ => panic!("the walk asked for {at}: a song's Media, Backups, Peaks or a library are not its to list"),
        };
        Ok(drive_access::Listing { entries })
    }

    #[test]
    fn a_real_sized_library_is_listed_by_the_folders_it_has_songs_and_setlists_in() {
        // Studio/Libraries (here 30,000 folders) is never asked for, nor is a song's Media.
        let asked = RefCell::new(Vec::new());
        let list = |folder: DocPath| std::future::ready(big_library(&folder, 30_000, &asked));
        let setlists = pollster::block_on(walk(&list, DocPath::new("Studio/Setlists").unwrap(), false, |_| {})).unwrap();
        let songs = pollster::block_on(walk(&list, DocPath::new("Studio/Songs").unwrap(), true, |_| {})).unwrap();
        assert_eq!(setlists.len(), 2, "the setlist and the person");
        // Every song's own files, and no folder's: 33 songs + Album's two, a session each, and Song 01's show.
        assert_eq!(songs.len(), 36, "{songs:?}");
        assert!(songs.iter().any(|entry| entry.path.as_str() == "Studio/Songs/Song 01/Ignition/Recital.ignition"));
        // Studio/Setlists, its People, Studio/Songs, 33 songs, Album and its two songs, Song 01's Ignition.
        assert_eq!(asked.borrow().len(), 2 + 1 + 33 + 1 + 2 + 1, "{:?}", asked.borrow());
    }

    #[test]
    fn a_tree_that_is_no_folder_of_songs_is_refused_with_its_name_not_listed() {
        let asked = RefCell::new(Vec::new());
        let list = |folder: DocPath| std::future::ready(big_library(&folder, 30_000, &asked));
        let why = pollster::block_on(walk(&list, DocPath::new("Studio/Libraries").unwrap(), false, |_| {}));
        // The first level is 30,000 folders: the walk stops there, before asking for any.
        let Err(DriveError::Unexpected { why }) = why else { panic!("{why:?}") };
        assert!(why.contains("Studio/Libraries") && why.contains("1500"), "{why}");
        assert_eq!(asked.borrow().len(), 1, "only the root was listed");
    }

    #[test]
    fn a_folder_that_isnt_there_is_empty_and_another_refusal_is_the_walks() {
        let gone = |_: DocPath| std::future::ready(Err::<drive_access::Listing, _>(DriveError::NotFound { path: "x".into() }));
        assert!(pollster::block_on(walk(&gone, DocPath::new("Studio/Songs").unwrap(), true, |_| {})).unwrap().is_empty());
        let down = |_: DocPath| std::future::ready(Err::<drive_access::Listing, _>(DriveError::Unreachable { why: "down".into() }));
        assert!(matches!(pollster::block_on(walk(&down, DocPath::new("Studio/Songs").unwrap(), true, |_| {})), Err(DriveError::Unreachable { .. })));
    }

    #[test]
    fn a_section_step_goes_to_the_start_before_or_after() {
        let starts = [0.0, 10.0, 30.0];
        assert_eq!(section_step(&starts, 15.0, 1), Some(30.0));
        assert_eq!(section_step(&starts, 15.0, -1), Some(10.0), "back to this section's start");
        assert_eq!(section_step(&starts, 10.4, -1), Some(0.0), "just past it: the one before");
        assert_eq!(section_step(&starts, 31.0, 1), None, "none after the last");
        assert_eq!(section_step(&starts, 0.2, -1), None, "none before the first");
    }

    #[test]
    fn an_edit_is_saved_over_the_version_read_and_one_changed_elsewhere_is_read_again() {
        let drive = crate::fixture::drive(20_000).unwrap();
        let org = crate::fixture::org();
        let library = pollster::block_on(open(AnyDrive::Fake(drive.clone()), org.clone(), Rc::new(|_| {}))).unwrap();
        let id = setlist_named(&library.store, crate::fixture::MADE_UP_SET).unwrap();
        assert_eq!(pollster::block_on(save(&library)).unwrap(), Saved::default(), "nothing changed, nothing written");
        let mut details = library.store.resolve(id.clone()).unwrap().setlist.details.clone();
        details.venue = "Main hall".into();
        library.store.execute(setlist::SetlistAction::SetDetails { setlist: id.clone(), details: details.clone() }).unwrap();
        let saved = pollster::block_on(save(&library)).unwrap();
        assert!(saved.written >= 1 && saved.conflicts.is_empty(), "{saved:?}");
        // Drive has it: a fresh page reads the new venue.
        let fresh = pollster::block_on(open(AnyDrive::Fake(drive.clone()), org.clone(), Rc::new(|_| {}))).unwrap();
        assert_eq!(fresh.store.resolve(id.clone()).unwrap().setlist.details.venue, "Main hall");
        // Another device changes it; this page, not yet told, edits its old copy.
        details.venue = "Chapel".into();
        fresh.store.execute(setlist::SetlistAction::SetDetails { setlist: id.clone(), details: details.clone() }).unwrap();
        pollster::block_on(save(&fresh)).unwrap();
        details.venue = "Garden".into();
        library.store.execute(setlist::SetlistAction::SetDetails { setlist: id.clone(), details }).unwrap();
        let refused = pollster::block_on(save(&library)).unwrap();
        assert_eq!((refused.written, refused.conflicts.len()), (0, 1), "not written over a version it didn't see");
        assert_eq!(library.store.resolve(id).unwrap().setlist.details.venue, "Chapel", "read again: Drive's version");
    }

    #[test]
    fn paths_go_between_the_store_and_drive() {
        let file = folders().songs.join("Paper Boats/Paper Boats.session");
        let path = doc_path(&file).unwrap();
        assert_eq!(path.as_str(), "Studio/Songs/Paper Boats/Paper Boats.session");
        assert_eq!(store_path(&path), Some(file));
        assert_eq!(store_path(&DocPath::new("Elsewhere/a").unwrap()), None);
        assert!(read_first(&DocPath::new("Studio/Setlists/People/jt.person").unwrap()));
        assert!(!read_first(&path), "a session is read when its set opens");
    }
}
