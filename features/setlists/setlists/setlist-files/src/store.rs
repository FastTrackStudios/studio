//! The songs and setlists as files in two folders: [`FolderStore`], the
//! [`SetlistStore`] Studio runs.
//!
//! Every answer reads the folders again, so a file another machine synced
//! in (or a person edited) is what's answered. Only which songs a folder
//! holds is kept between calls, until something in it comes or goes. A file that doesn't read is a [`FileProblem`] beside what did;
//! it never stops the rest loading.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Component, Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::SystemTime,
};

use people::{Org, Person, PersonKey, Team, TeamId, sharing_an_account};
use setlist::{
    Availability, Event, EventId, FileProblem, NotHere, Piece, Resolved, Setlist, SetlistAction, SetlistError, SetlistId, SetlistStore,
    Setlists,
};
use song::{Library, LibraryAction, Placed, RelativePath, Song, SongId, folder_for, slug};
use text_files::{Files, InMemory, MemoryFiles};

use crate::{
    files::Disk,
    old,
    text::{self, TextError},
};

/// A song's file: `<folder>/<name>.song`.
pub const SONG: &str = "song";
/// A setlist's file: `<name>.setlist`.
pub const SETLIST: &str = "setlist";
/// An old series' file: `<id>.series`, read as a recurring event and
/// written back as `<id>.event` (its text kept as `<id>.series.v0`).
pub const SERIES: &str = "series";
/// What an old series' file is kept as once it's written as an event.
pub const SERIES_KEPT: &str = "series.v0";
/// An event's file: `<name>.event`.
pub const EVENT: &str = "event";
/// A person's file: `People/<key>.person`.
pub const PERSON: &str = "person";
/// A team's file: `Teams/<id>.team`.
pub const TEAM: &str = "team";
/// An organization's file: `<name>.org`, anywhere in the setlists' folder.
pub const ORG: &str = "org";
/// Where new people's and teams' files go, in the setlists' folder.
pub const PEOPLE_FOLDER: &str = "People";
pub const TEAMS_FOLDER: &str = "Teams";
/// What a published revision that doesn't read is kept as, when its number is published again.
const UNREAD: &str = "setlist.unread";
/// Each setlist's published revisions, as sent:
/// `Published/<setlist id>/<revision>.setlist`. Not setlists of their own.
pub const PUBLISHED_FOLDER: &str = "Published";
/// The session text a song's folder holds (`session-history`'s `EXTENSION`).
const SESSION: &str = "session";
/// The history a session folder holds (`session-history`'s `HISTORY`).
const HISTORY: &str = ".session-history";
/// What an old setlist file is kept as, beside it, when it's first
/// written in this format.
pub const OLD_KEPT: &str = "setlist.v0";

/// How deep the folders are looked through.
const DEPTH: usize = 8;

/// Where the songs and the setlists are. Values: whoever reads the
/// configuration (the app, once) hands them down.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folders {
    pub songs: PathBuf,
    pub setlists: PathBuf,
}

/// The songs and setlists in two folders, on the disk unless another
/// [`Files`] is given ([`FolderStore::over`]).
pub struct FolderStore<F: Files = Disk> {
    folders: Folders,
    files: F,
    /// One change at a time: each reads, decides and writes.
    writing: Mutex<()>,
    /// What each folder of the songs held when it was last looked in, and
    /// when that was so: a songs folder holds a hundred thousand files, and
    /// one press in a setlist reads it three times.
    seen: Mutex<BTreeMap<PathBuf, (SystemTime, Arc<InFolder>)>>,
}

/// What a look for songs wants of a folder, sorted.
#[derive(Debug, Default)]
struct InFolder {
    songs: Vec<PathBuf>,
    sessions: Vec<PathBuf>,
    history: bool,
    /// Its folders, and what may be one (a link, asked each time).
    folders: Vec<(PathBuf, Option<bool>)>,
}

/// What the folders hold, read.
#[derive(Debug, Default)]
pub struct Loaded {
    pub library: Library,
    /// Each song's file; none for a session folder with no song file.
    pub song_files: BTreeMap<SongId, PathBuf>,
    pub setlists: Setlists,
    pub setlist_files: BTreeMap<SetlistId, SetlistFile>,
    pub event_files: BTreeMap<EventId, PathBuf>,
    pub person_files: BTreeMap<PersonKey, PathBuf>,
    pub team_files: BTreeMap<TeamId, PathBuf>,
    /// Each published revision's file, by setlist and revision.
    pub revision_files: BTreeMap<(SetlistId, u32), PathBuf>,
    pub problems: Vec<FileProblem>,
}

/// Where a setlist's file is, and whether it's in old Studio's form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetlistFile {
    pub path: PathBuf,
    pub old: bool,
}

fn shown(path: &Path) -> String {
    path.display().to_string()
}

fn problem(path: &Path, why: impl ToString) -> FileProblem {
    FileProblem {
        path: shown(path),
        line: 0,
        column: 0,
        why: why.to_string(),
    }
}

fn text_problem(path: &Path, why: &TextError) -> FileProblem {
    FileProblem {
        path: shown(path),
        line: why.line,
        column: why.column,
        why: why.problem.to_string(),
    }
}

fn people_problem(path: &Path, why: &people_text::TextError) -> FileProblem {
    FileProblem {
        path: shown(path),
        line: why.line,
        column: why.column,
        why: why.problem.to_string(),
    }
}

fn files_error(path: &Path) -> impl Fn(std::io::Error) -> SetlistError + '_ {
    move |why| SetlistError::Files {
        path: shown(path),
        why: why.to_string(),
    }
}

fn has_extension(path: &Path, extension: &str) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(extension))
}

/// A folder's entries, sorted, hidden ones left out; nothing for a folder
/// that can't be read (a problem noted).
fn listing(files: &impl Files, folder: &Path, problems: &mut Vec<FileProblem>) -> Vec<PathBuf> {
    match files.entries(folder) {
        Ok(entries) => {
            let mut out: Vec<PathBuf> = entries
                .into_iter()
                .filter(|path| !path.file_name().is_some_and(|name| name.to_string_lossy().starts_with('.')))
                .collect();
            out.sort();
            out
        }
        Err(why) => {
            problems.push(problem(folder, why));
            Vec::new()
        }
    }
}

/// `path` relative to `root`, as a path inside it.
fn relative(root: &Path, path: &Path) -> Option<RelativePath> {
    let inside = path.strip_prefix(root).ok()?;
    if inside.as_os_str().is_empty() {
        return Some(RelativePath::here());
    }
    let parts: Option<Vec<String>> = inside
        .components()
        .map(|part| match part {
            Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
            Component::Prefix(_) | Component::RootDir | Component::CurDir | Component::ParentDir => None,
        })
        .collect();
    RelativePath::new(&parts?.join("/")).ok()
}

/// `path` with `.` and `..` worked out, without asking the disk.
fn tidy(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

fn on_disk(root: &Path, path: &RelativePath) -> PathBuf {
    path.parts().fold(root.to_path_buf(), |out, part| out.join(part))
}

/// Write `text` to `path` whole or not at all.
/// A folder of the songs' folder: the name of the one it's in, if it isn't
/// in the songs' folder itself, and its own.
fn folder_names(place: &RelativePath) -> (Option<&str>, &str) {
    let mut names = place.as_str().rsplit('/');
    let name = names.next().unwrap_or_default();
    (names.next(), name)
}

/// The sessions with no song file that share a title or an id (each song's
/// `Album`), told apart by the folder they're in: every one's title says it,
/// and every one's id but the first's, which a setlist may name already.
fn tell_apart(placed: &mut [(Placed, Option<PathBuf>)]) {
    let mut ids: BTreeMap<SongId, usize> = BTreeMap::new();
    let mut titles: BTreeMap<String, usize> = BTreeMap::new();
    for (Placed { song, .. }, _) in placed.iter() {
        *ids.entry(song.id.clone()).or_default() += 1;
        *titles.entry(song.title.clone()).or_default() += 1;
    }
    let mut met = BTreeSet::new();
    for (placed, file) in placed {
        let is_first = met.insert(placed.song.id.clone());
        let is_alone = ids[&placed.song.id] < 2 && titles[&placed.song.title] < 2;
        let (Some(above), name) = folder_names(&placed.folder) else {
            continue;
        };
        if is_alone || file.is_some() {
            continue;
        }
        placed.song.title = format!("{} · {}", above.trim(), old::title_of(name));
        if !is_first && let Some(id) = slug(&format!("{above} {name}")) {
            placed.song.id = SongId(id);
        }
    }
}

fn write_file(files: &impl Files, path: &Path, text: &str) -> Result<(), SetlistError> {
    files.write(path, text).map_err(files_error(path))
}

fn remove_file(files: &impl Files, path: &Path) -> Result<(), SetlistError> {
    match files.remove(path) {
        Ok(()) => Ok(()),
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(why) => Err(files_error(path)(why)),
    }
}

impl FolderStore {
    /// The folders on the disk.
    pub fn new(folders: Folders) -> FolderStore {
        FolderStore::over(folders, Disk)
    }
}

impl<F: Files> FolderStore<F> {
    /// The folders in `files` (a browser's [`crate::MemoryFiles`]).
    pub fn over(folders: Folders, files: F) -> FolderStore<F> {
        FolderStore {
            folders,
            files,
            writing: Mutex::new(()),
            seen: Mutex::default(),
        }
    }

    /// Where the files are.
    pub fn files(&self) -> &F {
        &self.files
    }

    pub fn folders(&self) -> &Folders {
        &self.folders
    }

    /// Read both folders.
    pub fn load(&self) -> Loaded {
        let mut loaded = Loaded::default();
        let mut placed = Vec::new();
        self.songs_in(&self.folders.songs.clone(), 0, &mut placed, &mut loaded);
        tell_apart(&mut placed);
        let mut library = Vec::new();
        for (song, file) in placed {
            match loaded.song_files.contains_key(&song.song.id) || library.iter().any(|p: &Placed| p.song.id == song.song.id) {
                true => loaded.problems.push(problem(
                    &file.clone().unwrap_or_else(|| on_disk(&self.folders.songs, &song.folder)),
                    format!("another song already has the id `{}`: this one isn't in the library", song.song.id),
                )),
                false => {
                    if let Some(file) = file {
                        loaded.song_files.insert(song.song.id.clone(), file);
                    }
                    library.push(song);
                }
            }
        }
        loaded.library = Library::from_songs(library);
        let mut found = Found::default();
        self.setlists_in(&self.folders.setlists.clone(), 0, &mut found, &mut loaded);
        for (person, first) in sharing_an_account(&found.people) {
            let path = &loaded.person_files[&person.key];
            let why = format!("`{}` has the same account: take it off one of them", first.key);
            loaded.problems.push(problem(path, why));
        }
        let revisions = self.revisions_in(&mut loaded);
        loaded.setlists = Setlists::from_parts(found.setlists, found.events)
            .with_people(found.people, found.teams)
            .with_orgs(found.orgs)
            .with_revisions(revisions);
        loaded
    }

    /// The published revisions: `Published/<setlist id>/<n>.setlist`, each
    /// a setlist with its publish, kept where its folder and file say.
    fn revisions_in(&self, loaded: &mut Loaded) -> Vec<Setlist> {
        let mut revisions = Vec::new();
        let root = self.folders.setlists.join(PUBLISHED_FOLDER);
        if !self.files.is_dir(&root) {
            return revisions;
        }
        for folder in listing(&self.files, &root, &mut loaded.problems)
            .into_iter()
            .filter(|path| self.files.is_dir(path))
        {
            for path in listing(&self.files, &folder, &mut loaded.problems)
                .into_iter()
                .filter(|path| self.files.is_file(path) && has_extension(path, SETLIST))
            {
                let read = self
                    .files
                    .read(&path)
                    .map_err(|why| problem(&path, why))
                    .and_then(|text| text::setlist_from_text(&text).map_err(|why| text_problem(&path, &why)));
                let one = match read {
                    Ok(one) => one,
                    Err(why) => {
                        loaded.problems.push(why);
                        continue;
                    }
                };
                let named = path
                    .file_stem()
                    .and_then(|stem| stem.to_str())
                    .and_then(|stem| stem.parse::<u32>().ok());
                let revision = one.details.published.as_ref().map(|published| published.revision);
                match (named, revision) {
                    (Some(named), Some(revision)) if named == revision && folder.file_name() == Some(one.id.0.as_ref()) => {
                        loaded.revision_files.insert((one.id.clone(), revision), path);
                        revisions.push(one);
                    }
                    _ => loaded.problems.push(problem(
                        &path,
                        "a published revision is `<setlist id>/<revision>.setlist`, holding that setlist with that revision",
                    )),
                }
            }
        }
        revisions
    }

    /// Every song under `folder`: a folder with a song file is that song;
    /// one with session text and no song file is a song named for the
    /// folder (old Studio's songs were session folders) or its session's file
    /// ([`song::session_title`]); a song's folder
    /// isn't looked into further (its arrangements are its own).
    fn songs_in(&self, folder: &Path, depth: usize, out: &mut Vec<(Placed, Option<PathBuf>)>, loaded: &mut Loaded) {
        if depth > DEPTH {
            return;
        }
        let here = self.look_in(folder, &mut loaded.problems);
        let song_files: Vec<&PathBuf> = here.songs.iter().filter(|p| self.files.is_file(p)).collect();
        let place = relative(&self.folders.songs, folder);
        if let (Some(file), Some(place)) = (song_files.first(), place.clone()) {
            for extra in &song_files[1..] {
                loaded
                    .problems
                    .push(problem(extra, "a folder holds one song: this file isn't read"));
            }
            match self.files.read(file) {
                Ok(text) => match text::song_from_text(&text) {
                    Ok(song) => out.push((Placed { folder: place, song }, Some((*file).clone()))),
                    Err(why) => loaded.problems.push(text_problem(file, &why)),
                },
                Err(why) => loaded.problems.push(problem(file, why)),
            }
            return;
        }
        let is_session = here.history || here.sessions.iter().any(|p| self.files.is_file(p));
        if is_session && let Some(place) = place.filter(|place| !place.is_here()) {
            let texts: Vec<String> = here
                .sessions
                .iter()
                .filter_map(|p| Some(p.file_stem()?.to_string_lossy().into_owned()))
                .collect();
            let (above, name) = folder_names(&place);
            let title = song::session_title(above, name, &texts);
            // A setlist knows it by its folder, unless the folder is one of
            // its song's (every song's `Mix`).
            let known = if Some(title) == above.map(str::trim) { title } else { name };
            let title = old::title_of(title);
            if let Some(id) = slug(known) {
                let song = Song {
                    id: SongId(id),
                    artist: old::artist_of(name),
                    ..Song::titled(&title)
                };
                out.push((Placed { folder: place, song }, None));
            }
            return;
        }
        for (entry, known) in &here.folders {
            if known.unwrap_or_else(|| self.files.is_dir(entry)) {
                self.songs_in(entry, depth + 1, out, loaded);
            }
        }
    }

    /// What `folder` holds of songs and folders: read again only once an
    /// entry of it came, went or was renamed.
    fn look_in(&self, folder: &Path, problems: &mut Vec<FileProblem>) -> Arc<InFolder> {
        let seen = || self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        // Asked before it's read: a change meanwhile shows the next time.
        let changed = self.files.changed(folder);
        if let Some(changed) = changed
            && let Some((at, here)) = seen().get(folder)
            && *at == changed
        {
            return Arc::clone(here);
        }
        let entries = match self.files.listed(folder) {
            Ok(entries) => entries,
            Err(why) => {
                problems.push(problem(folder, why));
                return Arc::default();
            }
        };
        let mut here = InFolder::default();
        for (path, is_folder) in entries {
            let name = path.file_name().map(|name| name.to_string_lossy()).unwrap_or_default();
            if name == HISTORY {
                here.history = is_folder.map_or_else(|| self.files.is_file(&path), |folder| !folder);
            } else if name.starts_with('.') {
                // Hidden.
            } else if is_folder == Some(true) {
                here.folders.push((path, is_folder));
            } else if has_extension(&path, SONG) {
                here.songs.push(path);
            } else if has_extension(&path, SESSION) {
                here.sessions.push(path);
            } else if is_folder.is_none() {
                here.folders.push((path, None));
            }
        }
        here.songs.sort();
        here.sessions.sort();
        here.folders.sort();
        let here = Arc::new(here);
        if let Some(changed) = changed {
            seen().insert(folder.to_path_buf(), (changed, Arc::clone(&here)));
        }
        here
    }

    fn setlists_in(&self, folder: &Path, depth: usize, found: &mut Found, loaded: &mut Loaded) {
        if depth > DEPTH {
            return;
        }
        for path in listing(&self.files, folder, &mut loaded.problems) {
            if depth == 0 && self.files.is_dir(&path) && path.file_name().is_some_and(|name| name == PUBLISHED_FOLDER) {
                continue;
            }
            if self.files.is_dir(&path) {
                self.setlists_in(&path, depth + 1, found, loaded);
                continue;
            }
            let Some(kind) = [SETLIST, SERIES, EVENT, PERSON, TEAM, ORG]
                .into_iter()
                .find(|kind| has_extension(&path, kind))
            else {
                continue;
            };
            let text = match self.files.read(&path) {
                Ok(text) => text,
                Err(why) => {
                    loaded.problems.push(problem(&path, why));
                    continue;
                }
            };
            let taken = |what: &str, id: &dyn std::fmt::Display| problem(&path, format!("another {what} already has the id `{id}`"));
            match kind {
                SERIES | EVENT => {
                    let read = if kind == SERIES {
                        text::series_from_text(&text)
                    } else {
                        text::event_from_text(&text)
                    };
                    match read {
                        Ok(one) if loaded.event_files.contains_key(&one.id) => loaded.problems.push(taken("event", &one.id)),
                        Ok(one) => {
                            loaded.event_files.insert(one.id.clone(), path);
                            found.events.push(one);
                        }
                        Err(why) => loaded.problems.push(text_problem(&path, &why)),
                    }
                }
                PERSON => match people_text::person_from_text(&text) {
                    Ok(one) if loaded.person_files.contains_key(&one.key) => loaded.problems.push(taken("person", &one.key)),
                    Ok(one) => {
                        loaded.person_files.insert(one.key.clone(), path);
                        found.people.push(one);
                    }
                    Err(why) => loaded.problems.push(people_problem(&path, &why)),
                },
                ORG => match text::org_from_text(&text) {
                    Ok(one) if found.orgs.iter().any(|org| org.id == one.id) => loaded.problems.push(taken("organization", &one.id)),
                    Ok(one) => found.orgs.push(one),
                    Err(why) => loaded.problems.push(text_problem(&path, &why)),
                },
                TEAM => match people_text::team_from_text(&text) {
                    Ok(one) if loaded.team_files.contains_key(&one.id) => loaded.problems.push(taken("team", &one.id)),
                    Ok(one) => {
                        loaded.team_files.insert(one.id.clone(), path);
                        found.teams.push(one);
                    }
                    Err(why) => loaded.problems.push(people_problem(&path, &why)),
                },
                _ => {
                    let old = old::is_old(&text);
                    let read = if old {
                        Ok(self.read_old(&text, &path, &loaded.library))
                    } else {
                        text::setlist_from_text(&text)
                    };
                    match read {
                        Ok(one) if loaded.setlist_files.contains_key(&one.id) => loaded.problems.push(taken("setlist", &one.id)),
                        Ok(one) => {
                            loaded.setlist_files.insert(one.id.clone(), SetlistFile { path, old });
                            found.setlists.push(one);
                        }
                        Err(why) => loaded.problems.push(text_problem(&path, &why)),
                    }
                }
            }
        }
    }

    /// An old setlist file's setlist: path lines found by folder under the
    /// songs' root, `= Title` lines by title, id lines by id.
    fn read_old(&self, text: &str, path: &Path, library: &Library) -> Setlist {
        let name = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let here = path.parent().unwrap_or(Path::new(""));
        let found = |placed: &Placed| old::Found {
            id: placed.song.id.clone(),
            title: placed.song.title.clone(),
        };
        old::to_setlist(&old::parse(text), &name, |line| match line {
            old::Line::Path(line) => {
                let folder = tidy(&here.join(line));
                let folder = relative(&self.folders.songs, &folder)?;
                let by_session = |placed: &&Placed| placed.session_folder(None).ok().flatten().as_ref() == Some(&folder);
                library.in_folder(&folder).or_else(|| library.songs().find(by_session)).map(found)
            }
            old::Line::Title(title) => library.titled(title).map(found),
            old::Line::Id { id, .. } => library.get(&SongId((*id).into())).map(found),
        })
    }

    /// Setlist `id` with each entry's song looked for on this disk.
    pub fn resolve_in(&self, loaded: &Loaded, id: &SetlistId) -> Result<Resolved, SetlistError> {
        let setlist = loaded
            .setlists
            .get(id)
            .ok_or_else(|| SetlistError::NoSuchSetlist { setlist: id.clone() })?
            .clone();
        let availability = setlist
            .entries
            .iter()
            .map(|entry| self.availability(&loaded.library, &entry.piece))
            .collect();
        Ok(Resolved { setlist, availability })
    }

    fn availability(&self, library: &Library, piece: &Piece) -> Availability {
        let Piece::Song {
            song, arrangement, title, ..
        } = piece
        else {
            return Availability::NotASong;
        };
        // By id, else by title: old Studio's setlists name songs by ids
        // its session folders (read here as songs named for the folder)
        // don't carry.
        let Some(placed) = library.get_or_titled(song, title) else {
            return Availability::NotHere(NotHere::NotInLibrary);
        };
        let session = match placed.session_folder(arrangement.as_deref()) {
            Ok(Some(session)) => session,
            Ok(None) => return Availability::NotHere(NotHere::NoSession),
            Err(_) => {
                return Availability::NotHere(NotHere::NoSuchArrangement {
                    name: arrangement.clone().unwrap_or_default(),
                });
            }
        };
        let folder = on_disk(&self.folders.songs, &session);
        // Present and readable, with a session in it: the file system's
        // answer, nothing more (whether a sync has finished is the sync's).
        let readable = self.files.entries(&folder).is_ok_and(|entries| {
            entries
                .iter()
                .any(|entry| has_extension(entry, SESSION) || entry.file_name().is_some_and(|name| name == HISTORY))
        });
        if !readable {
            return Availability::NotHere(NotHere::Missing { folder: shown(&folder) });
        }
        let song_folder = on_disk(&self.folders.songs, &placed.folder);
        Availability::Here {
            folder: shown(&folder),
            chart: placed.song.chart.as_ref().map(|chart| shown(&on_disk(&song_folder, chart))),
            length: placed.song.length,
            key: placed.song.key,
        }
    }

    /// Where a new setlist or event named `name` is written:
    /// `<name>.<extension>` in the setlists' folder, numbered when taken.
    fn new_file(&self, name: &str, extension: &str, taken: &[&Path]) -> PathBuf {
        let base = folder_for(name).map_or_else(|| "Setlist".to_string(), |path| path.as_str().replace('/', " "));
        self.free_file(&self.folders.setlists, &base, extension, taken)
    }

    /// `<name>.<extension>` in `folder`, numbered when something is there
    /// (a file that didn't read included) or it's one of `taken`.
    fn free_file(&self, folder: &Path, name: &str, extension: &str, taken: &[&Path]) -> PathBuf {
        (1..)
            .map(|n| match n {
                1 => folder.join(format!("{name}.{extension}")),
                n => folder.join(format!("{name} ({n}).{extension}")),
            })
            .find(|path| !self.files.exists(path) && !taken.contains(&path.as_path()))
            .expect("some number is free")
    }

    /// Write what differs between `before` and `after`.
    fn write_setlists(&self, loaded: &Loaded, after: &Setlists) -> Result<(), SetlistError> {
        let before = &loaded.setlists;
        for gone in before.setlists().filter(|s| after.get(&s.id).is_none()) {
            if let Some(file) = loaded.setlist_files.get(&gone.id) {
                remove_file(&self.files, &file.path)?;
            }
        }
        let mut made: Vec<PathBuf> = Vec::new();
        for setlist in after.setlists().filter(|s| before.get(&s.id) != Some(*s)) {
            let path = match loaded.setlist_files.get(&setlist.id) {
                Some(SetlistFile { path, old: true }) => {
                    // Old Studio's text is kept once, beside it, before
                    // this format replaces it.
                    let kept = path.with_extension(OLD_KEPT);
                    if !self.files.exists(&kept) {
                        self.files.copy(path, &kept).map_err(files_error(&kept))?;
                    }
                    path.clone()
                }
                Some(SetlistFile { path, old: false }) => path.clone(),
                None => {
                    let taken: Vec<&Path> = made.iter().map(PathBuf::as_path).collect();
                    self.new_file(&setlist.name, SETLIST, &taken)
                }
            };
            write_file(&self.files, &path, &text::setlist_to_text(setlist))?;
            made.push(path);
        }
        self.write_events(loaded, after)?;
        self.write_revisions(loaded, after)?;
        let people_folder = self.folders.setlists.join(PEOPLE_FOLDER);
        write_changed(
            &self.files,
            before.people().map(|p| (&p.key, p)).collect(),
            after.people().map(|p| (&p.key, p)).collect(),
            &loaded.person_files,
            |key| self.free_file(&people_folder, &key.0, PERSON, &[]),
            people_text::person_to_text,
        )?;
        let teams_folder = self.folders.setlists.join(TEAMS_FOLDER);
        write_changed(
            &self.files,
            before.teams().map(|t| (&t.id, t)).collect(),
            after.teams().map(|t| (&t.id, t)).collect(),
            &loaded.team_files,
            |id| self.free_file(&teams_folder, &id.0, TEAM, &[]),
            people_text::team_to_text,
        )
    }

    /// Revisions: a new one is written once; a deleted setlist's go with it.
    fn write_revisions(&self, loaded: &Loaded, after: &Setlists) -> Result<(), SetlistError> {
        let root = self.folders.setlists.join(PUBLISHED_FOLDER);
        for ((setlist, _), path) in loaded
            .revision_files
            .iter()
            .filter(|((setlist, _), _)| after.get(setlist).is_none())
        {
            remove_file(&self.files, path)?;
            // Empty now, unless something else was put there.
            self.files.remove_empty_folder(&root.join(&setlist.0));
        }
        for setlist in after.setlists() {
            for one in after.revisions(&setlist.id) {
                let Some(published) = &one.details.published else { continue };
                if loaded.revision_files.contains_key(&(setlist.id.clone(), published.revision)) {
                    continue;
                }
                let path = root.join(&setlist.id.0).join(format!("{}.{SETLIST}", published.revision));
                // One there that didn't read is what was sent once: kept beside.
                if self.files.exists(&path) {
                    let folder = path.parent().unwrap_or(&root);
                    let aside = self.free_file(folder, &published.revision.to_string(), UNREAD, &[]);
                    self.files.copy(&path, &aside).map_err(files_error(&aside))?;
                }
                write_file(&self.files, &path, &text::setlist_to_text(one))?;
            }
        }
        Ok(())
    }

    /// Events: an old `.series` file becomes `<id>.event` beside it the
    /// first time it's written, its text kept as `<id>.series.v0`.
    fn write_events(&self, loaded: &Loaded, after: &Setlists) -> Result<(), SetlistError> {
        let before = &loaded.setlists;
        for gone in before.events().filter(|e| after.event(&e.id).is_none()) {
            if let Some(path) = loaded.event_files.get(&gone.id) {
                remove_file(&self.files, path)?;
            }
        }
        for event in after.events().filter(|e| before.event(&e.id) != Some(*e)) {
            let mut old = None;
            let path = match loaded.event_files.get(&event.id) {
                Some(path) if has_extension(path, SERIES) => {
                    old = Some(path);
                    let folder = path.parent().unwrap_or(&self.folders.setlists);
                    let name = path.file_stem().unwrap_or_default().to_string_lossy();
                    self.free_file(folder, &name, EVENT, &[])
                }
                Some(path) => path.clone(),
                None => self.new_file(&event.name, EVENT, &[]),
            };
            write_file(&self.files, &path, &text::event_to_text(event))?;
            // The old file is put aside once the new one is written.
            if let Some(old) = old {
                let kept = old.with_extension(SERIES_KEPT);
                self.files.rename(old, &kept).map_err(files_error(&kept))?;
            }
        }
        Ok(())
    }

    fn write_library(&self, loaded: &Loaded, after: &Library) -> Result<(), SetlistError> {
        let before = &loaded.library;
        // Where each goes, before anything is touched: one with nowhere to
        // go refuses the whole change.
        let mut moved: Vec<&PathBuf> = Vec::new();
        let mut written: Vec<(PathBuf, &Song)> = Vec::new();
        for placed in after.songs().filter(|p| before.get(&p.song.id) != Some(*p)) {
            let folder = on_disk(&self.folders.songs, &placed.folder);
            let was = loaded.song_files.get(&placed.song.id);
            let file = match was.filter(|file| file.parent() == Some(folder.as_path())) {
                Some(file) => file.clone(),
                None => {
                    self.no_unread_song(&folder, loaded)?;
                    moved.extend(was);
                    let name = folder
                        .file_name()
                        .map_or_else(|| "song".into(), |n| n.to_string_lossy().into_owned());
                    folder.join(format!("{name}.{SONG}"))
                }
            };
            written.push((file, &placed.song));
        }
        for gone in before.songs().filter(|p| after.get(&p.song.id).is_none()) {
            match loaded.song_files.get(&gone.song.id) {
                Some(file) => remove_file(&self.files, file)?,
                None => {
                    return Err(SetlistError::Files {
                        path: shown(&on_disk(&self.folders.songs, &gone.folder)),
                        why:
                            "this song is its session folder (it has no song file): move the folder out of the songs' folder to take it out"
                                .into(),
                    });
                }
            }
        }
        for (file, song) in &written {
            write_file(&self.files, file, &text::song_to_text(song))?;
        }
        // Only once it is where it goes: a full disk leaves it where it was.
        for from in moved.into_iter().filter(|from| written.iter().all(|(file, _)| file != *from)) {
            remove_file(&self.files, from)?;
        }
        Ok(())
    }

    /// No song file in `folder` but the ones read: one that didn't read (a
    /// newer Studio's, one half synced) is somebody's song, never written over.
    fn no_unread_song(&self, folder: &Path, loaded: &Loaded) -> Result<(), SetlistError> {
        let there = self.files.entries(folder).unwrap_or_default();
        let unread = there
            .iter()
            .find(|path| has_extension(path, SONG) && !loaded.song_files.values().any(|file| file == *path));
        match unread {
            Some(path) => Err(SetlistError::Files {
                path: shown(path),
                why: "a song file that couldn't be read is here already: it is left as it is".into(),
            }),
            None => Ok(()),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ()> {
        // Nothing is held across a panic but the turn to write.
        self.writing.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What the setlists' folder holds, as read.
#[derive(Default)]
struct Found {
    setlists: Vec<Setlist>,
    events: Vec<Event>,
    people: Vec<Person>,
    teams: Vec<Team>,
    orgs: Vec<Org>,
}

/// Write the files of what changed between `before` and `after` (keyed the
/// same), and remove the files of what's gone; a new one goes at `new`.
fn write_changed<K: Ord, V: PartialEq>(
    files_at: &impl Files,
    before: BTreeMap<&K, &V>,
    after: BTreeMap<&K, &V>,
    files: &BTreeMap<K, PathBuf>,
    new: impl Fn(&K) -> PathBuf,
    to_text: impl Fn(&V) -> String,
) -> Result<(), SetlistError> {
    for gone in before.keys().filter(|key| !after.contains_key(*key)) {
        if let Some(path) = files.get(*gone) {
            remove_file(files_at, path)?;
        }
    }
    for (key, value) in after.iter().filter(|(key, value)| before.get(*key) != Some(*value)) {
        let path = files.get(*key).cloned().unwrap_or_else(|| new(key));
        write_file(files_at, &path, &to_text(value))?;
    }
    Ok(())
}

impl InMemory for FolderStore<MemoryFiles> {
    fn in_memory(&self) -> &MemoryFiles {
        &self.files
    }
}

impl<F: Files> SetlistStore for FolderStore<F> {
    fn execute(&self, action: SetlistAction) -> Result<(), SetlistError> {
        let _turn = self.lock();
        let loaded = self.load();
        let after = loaded.setlists.apply(&action, &loaded.library)?;
        self.write_setlists(&loaded, &after)
    }

    fn change_library(&self, action: LibraryAction) -> Result<(), SetlistError> {
        let _turn = self.lock();
        let loaded = self.load();
        let after = loaded.library.apply(&action)?;
        self.write_library(&loaded, &after)
    }

    fn setlists(&self) -> Setlists {
        self.load().setlists
    }

    fn library(&self) -> Library {
        self.load().library
    }

    fn resolve(&self, id: SetlistId) -> Result<Resolved, SetlistError> {
        self.resolve_in(&self.load(), &id)
    }

    fn problems(&self) -> Vec<FileProblem> {
        self.load().problems
    }
}
