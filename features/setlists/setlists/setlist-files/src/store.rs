//! The songs and setlists as files in two folders: [`FolderStore`], the
//! [`SetlistStore`] Studio runs.
//!
//! Every answer reads the folders again, so a file another machine synced
//! in (or a person edited) is what's answered: nothing is kept between
//! calls. A file that doesn't read is a [`FileProblem`] beside what did;
//! it never stops the rest loading.

use std::{
    collections::BTreeMap,
    fs,
    path::{Component, Path, PathBuf},
    sync::{Mutex, PoisonError},
};

use setlist::{
    Availability, FileProblem, NotHere, Piece, Resolved, SeriesId, Setlist, SetlistAction, SetlistError, SetlistId, SetlistStore, Setlists,
};
use song::{Library, LibraryAction, Placed, RelativePath, Song, SongId, folder_for, slug};

use crate::{
    old,
    text::{self, TextError},
};

/// A song's file: `<folder>/<name>.song`.
pub const SONG: &str = "song";
/// A setlist's file: `<name>.setlist`.
pub const SETLIST: &str = "setlist";
/// A series' file: `<id>.series`.
pub const SERIES: &str = "series";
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

/// The songs and setlists in two folders.
pub struct FolderStore {
    folders: Folders,
    /// One change at a time: each reads, decides and writes.
    writing: Mutex<()>,
}

/// What the folders hold, read.
#[derive(Debug, Default)]
pub struct Loaded {
    pub library: Library,
    /// Each song's file; none for a session folder with no song file.
    pub song_files: BTreeMap<SongId, PathBuf>,
    pub setlists: Setlists,
    pub setlist_files: BTreeMap<SetlistId, SetlistFile>,
    pub series_files: BTreeMap<SeriesId, PathBuf>,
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
fn listing(folder: &Path, problems: &mut Vec<FileProblem>) -> Vec<PathBuf> {
    match fs::read_dir(folder) {
        Ok(entries) => {
            let mut out: Vec<PathBuf> = entries
                .filter_map(Result::ok)
                .map(|entry| entry.path())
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

/// Write `text` to `path` whole or not at all: a file beside it, then
/// renamed over it.
fn write_file(path: &Path, text: &str) -> Result<(), SetlistError> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).map_err(files_error(folder))?;
    }
    let mut writing = path.as_os_str().to_owned();
    writing.push(".writing");
    let writing = PathBuf::from(writing);
    fs::write(&writing, text).map_err(files_error(&writing))?;
    fs::rename(&writing, path).map_err(files_error(path))
}

fn remove_file(path: &Path) -> Result<(), SetlistError> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(why) => Err(files_error(path)(why)),
    }
}

impl FolderStore {
    pub fn new(folders: Folders) -> FolderStore {
        FolderStore {
            folders,
            writing: Mutex::new(()),
        }
    }

    pub fn folders(&self) -> &Folders {
        &self.folders
    }

    /// Read both folders.
    pub fn load(&self) -> Loaded {
        let mut loaded = Loaded::default();
        let mut placed = Vec::new();
        self.songs_in(&self.folders.songs.clone(), 0, &mut placed, &mut loaded);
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
        let (mut setlists, mut series) = (Vec::new(), Vec::new());
        self.setlists_in(&self.folders.setlists.clone(), 0, &mut setlists, &mut series, &mut loaded);
        loaded.setlists = Setlists::from_parts(setlists, series);
        loaded
    }

    /// Every song under `folder`: a folder with a song file is that song;
    /// one with session text and no song file is a song named for the
    /// folder (old Studio's songs were session folders); a song's folder
    /// isn't looked into further (its arrangements are its own).
    fn songs_in(&self, folder: &Path, depth: usize, out: &mut Vec<(Placed, Option<PathBuf>)>, loaded: &mut Loaded) {
        if depth > DEPTH {
            return;
        }
        let entries = listing(folder, &mut loaded.problems);
        let song_files: Vec<&PathBuf> = entries.iter().filter(|p| p.is_file() && has_extension(p, SONG)).collect();
        let place = relative(&self.folders.songs, folder);
        if let (Some(file), Some(place)) = (song_files.first(), place.clone()) {
            for extra in &song_files[1..] {
                loaded
                    .problems
                    .push(problem(extra, "a folder holds one song: this file isn't read"));
            }
            match fs::read_to_string(file) {
                Ok(text) => match text::song_from_text(&text) {
                    Ok(song) => out.push((Placed { folder: place, song }, Some((*file).clone()))),
                    Err(why) => loaded.problems.push(text_problem(file, &why)),
                },
                Err(why) => loaded.problems.push(problem(file, why)),
            }
            return;
        }
        let is_session = entries.iter().any(|p| p.is_file() && has_extension(p, SESSION)) || folder.join(HISTORY).is_file();
        if is_session && let Some(place) = place.filter(|place| !place.is_here()) {
            let name = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let title = old::title_of(&name);
            if let Some(id) = slug(&name) {
                let song = Song {
                    id: SongId(id),
                    ..Song::titled(&title)
                };
                out.push((Placed { folder: place, song }, None));
            }
            return;
        }
        for entry in entries.iter().filter(|p| p.is_dir()) {
            self.songs_in(entry, depth + 1, out, loaded);
        }
    }

    fn setlists_in(
        &self,
        folder: &Path,
        depth: usize,
        setlists: &mut Vec<Setlist>,
        series: &mut Vec<setlist::Series>,
        loaded: &mut Loaded,
    ) {
        if depth > DEPTH {
            return;
        }
        for path in listing(folder, &mut loaded.problems) {
            if path.is_dir() {
                self.setlists_in(&path, depth + 1, setlists, series, loaded);
                continue;
            }
            let is_setlist = has_extension(&path, SETLIST);
            if !is_setlist && !has_extension(&path, SERIES) {
                continue;
            }
            let text = match fs::read_to_string(&path) {
                Ok(text) => text,
                Err(why) => {
                    loaded.problems.push(problem(&path, why));
                    continue;
                }
            };
            if !is_setlist {
                match text::series_from_text(&text) {
                    Ok(one) if loaded.series_files.contains_key(&one.id) => {
                        loaded
                            .problems
                            .push(problem(&path, format!("another series already has the id `{}`", one.id)));
                    }
                    Ok(one) => {
                        loaded.series_files.insert(one.id.clone(), path);
                        series.push(one);
                    }
                    Err(why) => loaded.problems.push(text_problem(&path, &why)),
                }
                continue;
            }
            let old = old::is_old(&text);
            let read = if old {
                Ok(self.from_old(&text, &path, &loaded.library))
            } else {
                text::setlist_from_text(&text)
            };
            match read {
                Ok(one) if loaded.setlist_files.contains_key(&one.id) => {
                    loaded
                        .problems
                        .push(problem(&path, format!("another setlist already has the id `{}`", one.id)));
                }
                Ok(one) => {
                    loaded.setlist_files.insert(one.id.clone(), SetlistFile { path, old });
                    setlists.push(one);
                }
                Err(why) => loaded.problems.push(text_problem(&path, &why)),
            }
        }
    }

    /// An old setlist file's setlist: path lines found by folder under the
    /// songs' root, `= Title` lines by title, id lines by id.
    fn from_old(&self, text: &str, path: &Path, library: &Library) -> Setlist {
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
        let Piece::Song { song, arrangement, .. } = piece else {
            return Availability::NotASong;
        };
        let Some(placed) = library.get(song) else {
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
        let readable = fs::read_dir(&folder).is_ok_and(|mut entries| {
            entries.any(|entry| entry.is_ok_and(|entry| has_extension(&entry.path(), SESSION) || entry.file_name() == HISTORY))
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

    /// Where a new setlist named `name` is written: `<name>.setlist` in
    /// the setlists' folder, numbered when that's taken.
    fn new_setlist_file(&self, name: &str, taken: &[&Path]) -> PathBuf {
        let base = folder_for(name).map_or_else(|| "Setlist".to_string(), |path| path.as_str().replace('/', " "));
        (1..)
            .map(|n| match n {
                1 => self.folders.setlists.join(format!("{base}.{SETLIST}")),
                n => self.folders.setlists.join(format!("{base} ({n}).{SETLIST}")),
            })
            .find(|path| !path.exists() && !taken.contains(&path.as_path()))
            .expect("some number is free")
    }

    /// Write what differs between `before` and `after`.
    fn write_setlists(&self, loaded: &Loaded, after: &Setlists) -> Result<(), SetlistError> {
        let before = &loaded.setlists;
        for gone in before.setlists().filter(|s| after.get(&s.id).is_none()) {
            if let Some(file) = loaded.setlist_files.get(&gone.id) {
                remove_file(&file.path)?;
            }
        }
        let mut made: Vec<PathBuf> = Vec::new();
        for setlist in after.setlists().filter(|s| before.get(&s.id) != Some(*s)) {
            let path = match loaded.setlist_files.get(&setlist.id) {
                Some(SetlistFile { path, old: true }) => {
                    // Old Studio's text is kept once, beside it, before
                    // this format replaces it.
                    let kept = path.with_extension(OLD_KEPT);
                    if !kept.exists() {
                        fs::copy(path, &kept).map_err(files_error(&kept))?;
                    }
                    path.clone()
                }
                Some(SetlistFile { path, old: false }) => path.clone(),
                None => {
                    let taken: Vec<&Path> = made.iter().map(PathBuf::as_path).collect();
                    self.new_setlist_file(&setlist.name, &taken)
                }
            };
            write_file(&path, &text::setlist_to_text(setlist))?;
            made.push(path);
        }
        for gone in before.series().filter(|s| after.series_of(&s.id).is_none()) {
            if let Some(path) = loaded.series_files.get(&gone.id) {
                remove_file(path)?;
            }
        }
        for series in after.series().filter(|s| before.series_of(&s.id) != Some(*s)) {
            let path = loaded
                .series_files
                .get(&series.id)
                .cloned()
                .unwrap_or_else(|| self.folders.setlists.join(format!("{}.{SERIES}", series.id)));
            write_file(&path, &text::series_to_text(series))?;
        }
        Ok(())
    }

    fn write_library(&self, loaded: &Loaded, after: &Library) -> Result<(), SetlistError> {
        let before = &loaded.library;
        for gone in before.songs().filter(|p| after.get(&p.song.id).is_none()) {
            match loaded.song_files.get(&gone.song.id) {
                Some(file) => remove_file(file)?,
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
        for placed in after.songs().filter(|p| before.get(&p.song.id) != Some(*p)) {
            let folder = on_disk(&self.folders.songs, &placed.folder);
            let name = folder
                .file_name()
                .map_or_else(|| "song".into(), |n| n.to_string_lossy().into_owned());
            let file = match loaded.song_files.get(&placed.song.id) {
                Some(file) if file.parent() == Some(folder.as_path()) => file.clone(),
                Some(moved_from) => {
                    remove_file(moved_from)?;
                    folder.join(format!("{name}.{SONG}"))
                }
                None => folder.join(format!("{name}.{SONG}")),
            };
            write_file(&file, &text::song_to_text(&placed.song))?;
        }
        Ok(())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ()> {
        // Nothing is held across a panic but the turn to write.
        self.writing.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl SetlistStore for FolderStore {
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
