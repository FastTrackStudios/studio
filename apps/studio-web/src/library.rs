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

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use drive_access::{DocPath, DriveAccess, DriveError, OrgId, Subscription};
use launcher_model::navigation::Opened;
use launcher_model::{Launcher, RowKind, RunningOrder, SessionCard, SongSheet};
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

/// Every file under `folder`, a level of folders listed at a time.
async fn walk(drive: &AnyDrive, org: &OrgId, folder: DocPath) -> Result<Vec<drive_access::Entry>, DriveError> {
    let mut files = Vec::new();
    let mut level = vec![folder];
    while !level.is_empty() {
        let listings = futures_util::future::join_all(level.iter().map(|folder| drive.list(org, Some(folder)))).await;
        level = Vec::new();
        for listing in listings {
            for entry in listing?.entries {
                match entry.dir {
                    true => level.push(entry.path),
                    false => files.push(entry),
                }
            }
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
pub async fn open(drive: AnyDrive, org: OrgId) -> Result<Library, DriveError> {
    let studio = DocPath::new(STUDIO).expect("Studio's folder is a path");
    let listed = walk(&drive, &org, studio).await?;
    let reads = listed.iter().filter(|entry| read_first(&entry.path)).map(|entry| {
        let (drive, org, path) = (drive.clone(), org.clone(), entry.path.clone());
        async move { (path.clone(), drive.read(&org, &path).await) }
    });
    let mut read: std::collections::BTreeMap<DocPath, String> = std::collections::BTreeMap::new();
    for (path, bytes) in futures_util::future::join_all(reads).await {
        read.insert(path, String::from_utf8_lossy(&bytes?).into_owned());
    }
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

/// Each song of `order` whose session isn't read yet, fetched.
pub async fn fetch_sessions(library: &Library, order: &RunningOrder) {
    let wanted: Vec<PathBuf> = order
        .songs()
        .iter()
        .filter_map(|row| match &row.what {
            RowKind::Song { folder: Some(folder), .. } => session_file(Path::new(folder)),
            _ => None,
        })
        .filter(|file| library.store.files().read(file).is_err() && library.store.files().is_file(file))
        .collect();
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
pub fn session_file(folder: &Path) -> Option<PathBuf> {
    let name = folder.file_name()?.to_string_lossy();
    Some(folder.join(format!("{name}.session")))
}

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
    let songs = folders().songs;
    let found = store.files().entries(&songs).unwrap_or_default().into_iter().filter_map(|folder| {
        session_file(&folder).filter(|file| store.files().is_file(file))?;
        let title = folder.file_name()?.to_string_lossy().into_owned();
        Some((folder.display().to_string(), title, 0))
    });
    launcher_model::session_cards(found)
}

/// The project a session folder's file describes.
///
/// # Errors
///
/// The file isn't there, isn't fetched, or doesn't read (the words).
pub fn read_session(store: &Store, folder: &Path) -> Result<ProjectState, String> {
    let file = session_file(folder).ok_or_else(|| format!("{} isn't a session folder", folder.display()))?;
    let text = store.files().read(&file).map_err(|why| why.to_string())?;
    session_text::from_text(&text).map_err(|why| why.to_string())
}

/// Setlist `id`'s running order, its teams, each song given the key, tempo
/// and length its chart says where the set doesn't.
pub fn running_order(store: &Store, id: &SetlistId) -> Option<RunningOrder> {
    let resolved = store.resolve(id.clone()).ok()?;
    let mut order = launcher_model::running_order(&resolved, &store.library());
    order.teams = launcher_model::teams(&resolved.setlist, &store.setlists());
    for row in &mut order.rows {
        if let RowKind::Song { key, tempo, length, folder: Some(folder), .. } = &mut row.what
            && (key.is_none() || tempo.is_none() || length.is_none())
            && let Ok(project) = read_session(store, Path::new(folder))
        {
            let page = chart_editing::page(&project, &row.title);
            *key = key.take().or_else(|| page.key.clone());
            *tempo = tempo.or(page.tempo);
            *length = length.or_else(|| song_length(&page));
        }
    }
    Some(order)
}

/// How long a chart plays: where its last bar ends, seconds.
pub fn song_length(page: &chart::ChartPage) -> Option<f64> {
    page.sections
        .iter()
        .flat_map(|section| &section.bars)
        .flat_map(|bar| bar.plays.iter().map(|(_, end)| *end))
        .reduce(f64::max)
        .filter(|end| *end > 0.0)
}

/// The setlist called `name`, if there is one.
pub fn setlist_named(store: &Store, name: &str) -> Option<SetlistId> {
    store.setlists().setlists().find(|set| set.name == name).map(|set| set.id.clone())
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

/// A song of a set as Chart and Lyrics show it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SongRead {
    pub sheet: SongSheet,
    pub page: chart::ChartPage,
    pub text: String,
    /// The session, for the progress bar's sections.
    pub project: ProjectState,
    /// How long it plays, seconds.
    pub length: Option<f64>,
    /// Why there's no chart.
    pub none: Option<String>,
}

/// Song `n` of `order`'s songs, read from its session's file.
pub fn read_song(store: &Store, order: &RunningOrder, n: usize) -> Option<SongRead> {
    let songs = order.songs();
    let row = songs.get(n)?;
    let RowKind::Song { key, folder, length, .. } = &row.what else { return None };
    let mut sheet = SongSheet { number: n + 1, of: songs.len(), title: row.title.clone(), key: key.clone(), ..SongSheet::default() };
    let Some(folder) = folder else {
        return Some(SongRead { sheet, none: Some(format!("{} isn't in this library", row.title)), ..SongRead::default() });
    };
    let project = match read_session(store, Path::new(folder)) {
        Ok(project) => project,
        Err(why) => return Some(SongRead { sheet, none: Some(why), ..SongRead::default() }),
    };
    let page = chart_editing::page(&project, &row.title);
    let text = chart_editing::chart_source(&project, &row.title).map(|text| titled(&text, &row.title));
    sheet.key = sheet.key.or_else(|| page.key.clone());
    sheet.tempo = page.tempo;
    sheet.sections = page.sections.iter().map(|section| (section.name.clone(), section.bars.len())).collect();
    let none = text.is_none().then(|| format!("{} has no chart yet", row.title));
    let length = length.or_else(|| song_length(&page));
    Some(SongRead { sheet, page, text: text.unwrap_or_default(), project, length, none })
}

/// `text` with its placeholder title made `song`'s (Studio's `screen::titled`).
pub fn titled(text: &str, song: &str) -> String {
    if song.trim().is_empty() {
        return text.to_owned();
    }
    let placeholder = |line: &str| matches!(line.trim(), "Chart" | "Song" | "\\title \"Chart\"" | "\\title \"Song\"");
    let title = format!("\\title \"{}\"", song.trim().replace('"', "'").replace(';', ","));
    let mut out = String::with_capacity(text.len() + title.len());
    for (n, line) in text.lines().enumerate() {
        let named = (n == 0 || line.trim_start().starts_with("\\title")) && placeholder(line);
        out.push_str(if named { &title } else { line });
        out.push('\n');
    }
    out
}

/// A chart's words, lit as sung (Studio's `screen::lyrics_of`).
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
        let library = pollster::block_on(open(AnyDrive::Fake(drive.clone()), org.clone())).unwrap();
        let id = setlist_named(&library.store, crate::fixture::MADE_UP_SET).unwrap();
        assert_eq!(pollster::block_on(save(&library)).unwrap(), Saved::default(), "nothing changed, nothing written");
        let mut details = library.store.resolve(id.clone()).unwrap().setlist.details.clone();
        details.venue = "Main hall".into();
        library.store.execute(setlist::SetlistAction::SetDetails { setlist: id.clone(), details: details.clone() }).unwrap();
        let saved = pollster::block_on(save(&library)).unwrap();
        assert!(saved.written >= 1 && saved.conflicts.is_empty(), "{saved:?}");
        // Drive has it: a fresh page reads the new venue.
        let fresh = pollster::block_on(open(AnyDrive::Fake(drive.clone()), org.clone())).unwrap();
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
