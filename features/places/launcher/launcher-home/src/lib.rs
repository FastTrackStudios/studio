//! What Home lists, read from the files when it's shown, never by opening
//! a session in an engine: the recent projects' file, the setlists the
//! store reads, the session folders in the songs' folder, a session's own
//! file ([`session_facts`]), each song's chart, lyrics and light shows from
//! its `.session` ([`read_song`]), a setlist's running order with what its
//! charts say ([`running_order`]), the art beside them ([`art_in`]).
//!
//! The same on every platform that has the files on its disk (a desktop, a
//! phone's Documents). Moved as it was from desktop Studio's `launcher`
//! (docs/one-app.md); the web reads Drive, and joins once these reads go
//! through a contract of their own.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use launcher_model::{Launcher, Recents, RowKind, RunningOrder, SessionCard, SessionFacts, SignalList, SongSheet};
use project::ProjectState;
use setlist::{SetlistId, SetlistStore};

pub mod collections;
pub mod files;
pub mod keeper;
pub mod loader;
#[cfg(test)]
mod tests_keeper;
#[cfg(test)]
mod tests_recent;

/// A folder on a drive that isn't connected.
pub use connected_drives as drive;
use files::SongFiles;

/// The recent projects' file's name, in Studio's data folder.
pub const RECENT_FILE: &str = "recent.json";

/// Where Home finds and puts things on this machine.
#[derive(Debug, Clone)]
pub struct Places {
    /// Where new projects are made (the config's songs' folder).
    pub songs: PathBuf,
    /// Where the setlists are looked for (said on Home when there are none).
    pub setlists: PathBuf,
    /// The recent projects' file, if there's a data folder to keep it in.
    pub recent_file: Option<PathBuf>,
    /// Where the presets are kept (said on Signal).
    pub presets: PathBuf,
    /// Who I am (the config's `person`): what's mine is what I'm scheduled in.
    pub person: Option<String>,
}

impl Places {
    /// The config's folders, and the recent projects' file beside the songs'
    /// default folder (`<data>/studio/recent.json`), or where
    /// `STUDIO_RECENT` says.
    pub fn of(config: &studio_config::Config, data_dir: Option<&Path>, env: &dyn Fn(&str) -> Option<String>) -> Places {
        let recent_file = env("STUDIO_RECENT")
            .map(PathBuf::from)
            .or_else(|| data_dir.map(|data| data.join("studio").join(RECENT_FILE)));
        Places {
            songs: config.songs.clone(),
            setlists: config.setlists.clone(),
            recent_file,
            presets: config.presets.clone(),
            person: config.person.clone(),
        }
    }

    /// The recent projects, those on the disk now.
    pub fn recents(&self) -> Recents {
        self.noted()
            .still_here(|path| drive::is_here(Path::new(path)))
            .titled(|path| session_title(&files::Disk, Path::new(path)))
    }

    /// The project opened last, and when (ms since 1970).
    pub fn latest(&self) -> Option<(PathBuf, i64)> {
        self.noted().list().first().map(|recent| (PathBuf::from(&recent.path), recent.at))
    }

    /// Whether the project opened last is on a drive that isn't connected.
    pub fn last_is_away(&self) -> bool {
        self.noted()
            .list()
            .first()
            .is_some_and(|recent| drive::is_away(Path::new(&recent.path)))
    }

    /// Every recent project, those on a disk that isn't there now too.
    fn noted(&self) -> Recents {
        let text = self
            .recent_file
            .as_deref()
            .and_then(|file| std::fs::read_to_string(file).ok())
            .unwrap_or_default();
        Recents::parse(&text).moved(|path| self.moved(Path::new(path)).unwrap_or_else(|| path.to_owned()))
    }

    /// Where the project once at `path` is, when it isn't there and the
    /// songs' folder has it: an iPhone moves an app's folders with an update.
    fn moved(&self, path: &Path) -> Option<String> {
        let songs = self.songs.file_name()?;
        // Elsewhere a folder that isn't there is a drive that isn't, and another's name is no proof.
        let is_a_phones = path.iter().any(|part| part == "Containers");
        if !is_a_phones || path.is_dir() {
            return None;
        }
        let before = path.ancestors().skip(1).find(|folder| folder.file_name() == Some(songs))?;
        let now = self.songs.join(path.strip_prefix(before).ok()?);
        now.is_dir().then(|| now.display().to_string())
    }

    /// `folder` opened at `at` (ms since 1970): first in the recent
    /// projects. Not kept, only said, when the file can't be written: a
    /// recent list is never a reason an open fails.
    pub fn note(&self, folder: &Path, at: i64) {
        let Some(file) = &self.recent_file else { return };
        // Named on a command line, it's a path from there: the same project
        // twice in the list, and found from no other folder.
        let folder = &std::path::absolute(folder).unwrap_or_else(|_| folder.to_owned());
        let title = session_title(&files::Disk, folder);
        let mut noted = self.noted();
        // No room: one that isn't there goes before one that is.
        let is_gone = |recent: &&launcher_model::Recent| !drive::is_here(Path::new(&recent.path));
        if noted.list().len() >= launcher_model::MAX_RECENT
            && let Some(gone) = noted.list().iter().rfind(is_gone).map(|recent| recent.path.clone())
        {
            noted = noted.still_here(|path| path != gone);
        }
        let text = noted.note(&folder.display().to_string(), &title, at).text();
        // Whole or not at all: with no room left the list that's there stays.
        let partial = file.with_extension("partial");
        let written = file
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&partial, text))
            .and_then(|()| std::fs::rename(&partial, file));
        if let Err(why) = written {
            tracing::warn!(file = %file.display(), error = %why, "the recent projects weren't kept");
        }
    }
}

/// Now, in milliseconds since 1970: when a project was opened.
pub fn unix_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| i64::try_from(since.as_millis()).unwrap_or(i64::MAX))
}

/// Today's date in this computer's time zone, as Home says it.
pub fn today() -> setlist::Date {
    let now = jiff::Zoned::now();
    launcher_model::date_of((now.timestamp().as_second() + i64::from(now.offset().seconds())).div_euclid(86_400))
}

/// What Home lists now: `project` the project open in the window, by name.
#[must_use]
pub fn home<S: SetlistStore + ?Sized>(
    files: &dyn SongFiles,
    places: &Places,
    store: Option<&S>,
    presets: &signal::Presets,
    project: Option<String>,
) -> Launcher {
    let all = store.as_ref().map(|store| store.setlists()).unwrap_or_default();
    let library = store.as_ref().map(|store| store.library()).unwrap_or_default();
    let mut setlists = launcher_model::setlist_cards(&all);
    // A setlist's own art: `<its name>.png` (or .jpg…) in the setlists' folder.
    for card in &mut setlists {
        card.art = art_in(files, &places.setlists, Some(&card.name));
    }
    // Sessions: the library's songs, each with its art (`Media/cover.*`, else
    // its folder's) and the tags its sets give it; else the songs' folder.
    let root = places.songs.display().to_string();
    let saved = |path: &str| {
        session_file(files, Path::new(path))
            .and_then(|file| files.version(&file))
            .map_or(0, |(at, _)| at)
    };
    let song_art = |folder: &str| art_in(files, &Path::new(folder).join("Media"), None).or_else(|| art_in(files, Path::new(folder), None));
    let cards = launcher_model::library_sessions(&library, &all, &root, saved, song_art);
    let sessions = with_unlisted(files, &places.songs, cards);
    let records = launcher_model::record_cards(&setlists, &all, &library, |name| art_in(files, &places.setlists, Some(name)));
    let shows = launcher_model::show_cards(&all, &setlists, |name| art_in(files, &places.setlists, Some(name)));
    Launcher {
        recent: places.recents().list().to_vec(),
        setlists: setlists.clone(),
        shows,
        sessions,
        records,
        signal: signal_list(presets, &places.presets),
        songs_folder: places.songs.display().to_string(),
        setlists_folder: places.setlists.display().to_string(),
        project,
        today: Some(today()),
        ..Launcher::default()
    }
    .as_person(&all, places.person.as_deref())
}

/// A session's history's folder in its session folder
/// (`session_history::HISTORY`, as `setlist-files` names it too).
const HISTORY: &str = ".session-history";

/// `folder`'s `.session` files, without their ending.
fn texts_in(files: &dyn SongFiles, folder: &Path) -> Vec<String> {
    files
        .entries(folder)
        .iter()
        .filter(|path| path.extension().is_some_and(|ext| ext == "session") && files.is_file(path))
        .filter_map(|path| Some(path.file_stem()?.to_string_lossy().into_owned()))
        .collect()
}

fn named(path: &Path) -> Option<String> {
    Some(path.file_name()?.to_string_lossy().into_owned())
}

/// A session folder's own file ([`song::session_name`]); where it will be
/// when there's none yet.
pub fn session_file(files: &dyn SongFiles, folder: &Path) -> Option<PathBuf> {
    let (name, above) = (named(folder)?, folder.parent().and_then(named));
    let texts = texts_in(files, folder);
    Some(folder.join(format!("{}.session", song::session_name(above.as_deref(), &name, &texts))))
}

/// What the song in `folder` is called: its file's name
/// ([`song::session_title`]).
pub fn session_title(files: &dyn SongFiles, folder: &Path) -> String {
    let Some(name) = named(folder) else {
        return folder.display().to_string();
    };
    let above = folder.parent().and_then(named);
    song::session_title(above.as_deref(), &name, &texts_in(files, folder)).to_owned()
}

/// Only a saved song file gives a song its identity. A title or folder
/// can be shared by unrelated sessions.
pub fn identity(files: &dyn SongFiles, folder: &Path, parse: impl Fn(&str) -> Option<song::Song>) -> Option<(song::Song, Option<u64>)> {
    // A song can keep its session beside its .song or in a named subfolder.
    // Do not borrow another arrangement's id just because it is nearby.
    let read = |base: &Path| {
        let mut matches = files
            .entries(base)
            .into_iter()
            .filter(|path| path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("song")))
            .filter_map(|path| parse(&files.read(&path).ok()?))
            .filter(|song| song.id.is_valid() && song.session.as_ref().is_some_and(|path| base.join(path.as_str()) == folder));
        let saved = matches.next()?;
        matches.next().is_none().then_some(saved)
    };
    let saved = read(folder).or_else(|| read(folder.parent()?))?;
    Some((saved, revision(files, folder)))
}

/// A library refresh does not read a large session again until its file changes.
fn revision(files: &dyn SongFiles, folder: &Path) -> Option<u64> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    use std::sync::{LazyLock, Mutex};
    type Version = (i64, u64);
    // layout:allow(static) one revision per session file, invalidated by its size and last save
    static READ: LazyLock<Mutex<HashMap<PathBuf, (Version, u64)>>> = LazyLock::new(Default::default);
    let file = session_file(files, folder)?;
    let version = files.version(&file);
    if let Some(version) = version
        && let Some((at, revision)) = READ.lock().ok()?.get(&file)
        && *at == version
    {
        return Some(*revision);
    }
    let mut hash = DefaultHasher::new();
    files.read(&file).ok()?.hash(&mut hash);
    let revision = hash.finish();
    if let Some(version) = version {
        READ.lock().ok()?.insert(file, (version, revision));
    }
    Some(revision)
}

/// The session folders in `songs` (each a folder holding its own
/// `.session`, or the history of one not saved yet), the latest saved
/// first.
pub fn sessions(files: &dyn SongFiles, songs: &Path) -> Vec<SessionCard> {
    let mut cards = Vec::new();
    scan(files, songs, &mut cards);
    cards.sort_by_key(|card| (std::cmp::Reverse(card.saved), card.title.to_lowercase()));
    cards
}

/// Include loose projects even when the song catalogue is populated.
pub fn with_unlisted(files: &dyn SongFiles, songs: &Path, mut cards: Vec<SessionCard>) -> Vec<SessionCard> {
    let listed = cards.len();
    scan(files, songs, &mut cards);
    for card in &mut cards[listed..] {
        let folder = Path::new(&card.path);
        card.art = art_in(files, &folder.join("Media"), None).or_else(|| art_in(files, folder, None));
    }
    let mut covered = std::collections::HashSet::new();
    for card in &mut cards {
        if card.art.is_none() && !card.folders.is_empty() && covered.insert(card.folders.clone()) {
            let folder = card.folders.iter().fold(songs.to_owned(), |path, name| path.join(name));
            card.art = art_in(files, &folder, None);
        }
    }
    cards.sort_by_key(|card| (std::cmp::Reverse(card.saved), card.title.to_lowercase()));
    cards
}

// The list offered to other devices needs no cover images.
fn scan(files: &dyn SongFiles, songs: &Path, cards: &mut Vec<SessionCard>) {
    let known: std::collections::HashSet<_> = cards.iter().map(|card| PathBuf::from(&card.path)).collect();
    let mut pending = vec![songs.to_owned()];
    while let Some(parent) = pending.pop() {
        for folder in files.entries(&parent) {
            if !files.is_dir(&folder) || !files.descend(&folder) || known.contains(&folder) {
                continue;
            }
            let Some(name) = named(&folder) else { continue };
            if name.starts_with('.')
                || matches!(
                    name.to_ascii_lowercase().as_str(),
                    "media" | "peaks" | "renders" | "backup" | "backups" | "session backups" | "session file backups"
                )
            {
                continue;
            }
            let Some(file) = session_file(files, &folder) else { continue };
            let history = folder.join(HISTORY);
            let here = if files.is_file(&file) {
                file
            } else if files.exists(&history) {
                history
            } else {
                pending.push(folder);
                continue;
            };
            cards.push(SessionCard {
                folders: relative_folders(songs, &folder),
                title: session_title(files, &folder),
                path: folder.display().to_string(),
                saved: files.version(&here).map_or(0, |(at, _)| at),
                ..Default::default()
            });
        }
    }
}

/// Only display names within the library can be shared with another device.
pub fn relative_folders(root: &Path, folder: &Path) -> Vec<String> {
    let Ok(relative) = folder.strip_prefix(root) else { return vec![] };
    let mut names: Vec<_> = relative.iter().map(|part| part.to_string_lossy().into_owned()).collect();
    names.pop();
    names
}

/// The project a session folder's file describes, read from the file
/// alone (nothing loaded, nothing played). A session with a history and
/// no file yet (a new project, not saved) is empty.
///
/// # Errors
///
/// The file isn't there or doesn't read (the words).
pub fn read_session(files: &dyn SongFiles, folder: &Path) -> Result<ProjectState, String> {
    let file = session_file(files, folder).ok_or_else(|| format!("{} isn't a session folder", folder.display()))?;
    if !files.exists(&file) && files.exists(&folder.join(HISTORY)) {
        return Ok(ProjectState::default());
    }
    let text = read_whole(files, &file)?;
    session_text::from_text(&text).map_err(|why| why.to_string())
}

/// A song's text read whole (`session_text::light_show::read_whole`, over
/// `files`): the show its `light-show` line names joined in from its file
/// beside it; a show named but not there yet is none.
///
/// # Errors
///
/// The file or its show's file doesn't read, or the show isn't session text.
pub fn read_whole(files: &dyn SongFiles, file: &Path) -> Result<String, String> {
    use session_text::light_show;
    let raw = files.read(file)?;
    let (show, text) = light_show::chosen(&raw);
    let Some(name) = show else { return Ok(text) };
    let path = light_show::file(file.parent().unwrap_or(Path::new(".")), &name);
    if !files.is_file(&path) {
        return Ok(text);
    }
    let show = files.read(&path)?;
    light_show::join(&text, &show).map_err(|error| format!("{}, {error}", path.display()))
}

/// What a session's files say about it.
pub fn session_facts(files: &dyn SongFiles, folder: &Path) -> SessionFacts {
    let title = session_title(files, folder);
    let path = folder.display().to_string();
    match read_session(files, folder) {
        Ok(project) => {
            let page = chart_editing::page(&project, &title);
            SessionFacts {
                tracks: project.tracks.all().iter().map(|track| track.name.clone()).collect(),
                key: page.key.clone().or_else(|| {
                    project
                        .key
                        .key()
                        .map(|key| format!("{}{}", key.root_name(), if key.minor { "m" } else { "" }))
                }),
                tempo: page.tempo.map(|bpm| format!("{} bpm", bpm.round())),
                sections: page.sections.iter().map(|section| section.name.clone()).collect(),
                lyrics: page
                    .sections
                    .iter()
                    .flat_map(|section| &section.bars)
                    .any(|bar| bar.lyric.is_some()),
                title,
                path,
                unread: None,
            }
        }
        Err(why) => SessionFacts {
            title,
            path,
            unread: Some(why),
            ..SessionFacts::default()
        },
    }
}

/// The rigs (chain presets) and the other presets, by name.
pub fn signal_list(presets: &signal::Presets, folder: &Path) -> SignalList {
    let named = |name: &str, level| (name.to_owned(), level);
    SignalList {
        rigs: presets.chains.iter().map(|preset| preset.name.clone()).collect(),
        presets: presets
            .layers
            .iter()
            .map(|preset| named(&preset.name, "Layer"))
            .chain(presets.modules.iter().map(|preset| named(&preset.name, "Module")))
            .chain(presets.blocks.iter().map(|preset| named(&preset.name, "Block")))
            .collect(),
        folder: folder.display().to_string(),
    }
}

/// A song of a set as Chart and Lyrics show it: its head, and its chart's
/// page and text, read from its `.session`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SongRead {
    pub sheet: SongSheet,
    pub page: chart::ChartPage,
    pub text: String,
    /// The venue its session is paired with (its folder, and the universes
    /// its patch uses): what Lights' 3D stage shows.
    pub venue: Option<(PathBuf, Vec<u16>)>,
    /// Why there's no chart: the song isn't on this machine, or its
    /// session didn't read, or it has none.
    pub none: Option<String>,
    /// The song as its file has it (its sections and tempo for the bar).
    pub project: project::ProjectState,
    /// How long it plays, seconds: the set's word for it, else its chart's.
    pub length: Option<f64>,
    /// Its light shows (its `.ignition` files, and its own lighting when
    /// that's still in its text), the one loaded, its cues (its sections).
    pub shows: launcher_model::ignition::Shows,
    /// Its setlist entry.
    pub entry: Option<setlist::EntryId>,
    /// Still being read ([`loader`]): the head from the set's own
    /// information, the page to come.
    pub loading: bool,
}

/// Song `n` of `order` while its session is still being read: its head as
/// the set says it, and the words Chart and Lyrics show meanwhile.
pub fn coming(order: &RunningOrder, n: usize) -> Option<SongRead> {
    let songs = order.songs();
    let row = songs.get(n)?;
    let RowKind::Song { key, tempo, length, .. } = &row.what else {
        return None;
    };
    let sheet = SongSheet {
        number: n + 1,
        of: songs.len(),
        title: row.title.clone(),
        key: key.clone(),
        tempo: *tempo,
        ..SongSheet::default()
    };
    Some(SongRead {
        none: Some(format!("Loading {}…", row.title)),
        entry: Some(row.entry),
        loading: true,
        length: *length,
        sheet,
        ..SongRead::default()
    })
}

/// Whether a song row still wants its chart for its key, tempo or length.
pub fn wants_chart(row: &launcher_model::Row) -> bool {
    matches!(&row.what, RowKind::Song { key, tempo, length, folder: Some(_), .. } if key.is_none() || tempo.is_none() || length.is_none())
}

/// `row`'s key, tempo and length, where it has none, from its song as
/// read. Whether anything changed.
pub fn fill_from(row: &mut launcher_model::Row, read: &SongRead) -> bool {
    let RowKind::Song { key, tempo, length, .. } = &mut row.what else {
        return false;
    };
    let was = (key.clone(), *tempo, *length);
    *key = key.take().or_else(|| read.page.key.clone());
    *tempo = tempo.or(read.page.tempo);
    *length = length.or_else(|| song_length(&read.page));
    was != (key.clone(), *tempo, *length)
}

/// Song `n` of `order`'s songs, read from its session's file.
pub fn read_song(files: &dyn SongFiles, order: &RunningOrder, n: usize) -> Option<SongRead> {
    let songs = order.songs();
    let row = songs.get(n)?;
    let RowKind::Song { key, folder, length, .. } = &row.what else {
        return None;
    };
    let sheet = SongSheet {
        number: n + 1,
        of: songs.len(),
        title: row.title.clone(),
        key: key.clone(),
        ..SongSheet::default()
    };
    let entry = Some(row.entry);
    let Some(folder) = folder else {
        return Some(SongRead {
            sheet,
            none: Some(format!("{} isn't in this library", row.title)),
            entry,
            ..SongRead::default()
        });
    };
    let project = match read_session(files, Path::new(folder)) {
        Ok(project) => project,
        Err(why) => {
            return Some(SongRead {
                sheet,
                none: Some(why),
                entry,
                ..SongRead::default()
            });
        }
    };
    let read = read_project(sheet, project);
    Some(SongRead {
        length: length.or(read.length),
        venue: venue_of(&read.project),
        shows: song_shows(files, Path::new(folder), &read.project),
        entry,
        ..read
    })
}

/// A song as it's open somewhere, its `project` in hand: its chart read, and
/// the rest of `sheet` from that.
#[must_use]
pub fn read_project(sheet: SongSheet, project: ProjectState) -> SongRead {
    let mut sheet = sheet;
    let page = chart_editing::page(&project, &sheet.title);
    let text = chart_editing::chart_source(&project, &sheet.title).map(|text| titled(&text, &sheet.title));
    sheet.key = sheet.key.or_else(|| page.key.clone());
    sheet.tempo = page.tempo;
    sheet.sections = page
        .sections
        .iter()
        .map(|section| (section.name.clone(), section.bars.len()))
        .collect();
    SongRead {
        none: text.is_none().then(|| format!("{} has no chart yet", sheet.title)),
        length: song_length(&page),
        sheet,
        page,
        text: text.unwrap_or_default(),
        project,
        ..SongRead::default()
    }
}

/// A song's cues for its light show: its sections.
#[must_use]
pub fn cues(project: &ProjectState) -> Vec<launcher_model::ignition::Cue> {
    song_base::sections(&project.marks)
        .into_iter()
        .map(|region| launcher_model::ignition::Cue {
            name: region.name.clone(),
            at: region.start,
        })
        .collect()
}

/// The light shows of the song in `folder` (read as `project`): each
/// `.ignition` file, the one its text names loaded; a song whose lighting
/// is still in its own text has that as a show too, loaded. Its cues are
/// its sections; a show follows playback when it has audio to follow.
fn song_shows(files: &dyn SongFiles, folder: &Path, project: &ProjectState) -> launcher_model::ignition::Shows {
    use launcher_model::ignition::{IN_THE_SONG, Shows};
    // Each show's file, as `session_text::light_show::shows` finds them.
    let one = session_text::light_show::file(folder, "show");
    let mut names: Vec<String> = one
        .parent()
        .map(|shows| files.entries(shows))
        .unwrap_or_default()
        .into_iter()
        .filter(|path| path.extension() == one.extension())
        .filter_map(|path| path.file_stem().map(|stem| stem.to_string_lossy().into_owned()))
        .collect();
    names.sort();
    // The `light-show` line sits by the `version` line, at the top.
    let head: String = session_file(files, folder)
        .and_then(|file| files.read(&file).ok())
        .map(|text| text.lines().take(16).collect::<Vec<_>>().join("\n"))
        .unwrap_or_default();
    let (chosen, _) = session_text::light_show::chosen(&head);
    let items = project.items.all();
    let lit = items.iter().any(|item| item.kind == lighting_item::KIND);
    let loaded = match chosen {
        Some(name) => Some(name),
        None if lit => {
            names.insert(0, IN_THE_SONG.to_owned());
            Some(IN_THE_SONG.to_owned())
        }
        None => None,
    };
    let cues = cues(project);
    let playback = items.iter().any(|item| item.kind != lighting_item::KIND);
    Shows {
        names,
        loaded,
        cues,
        playback,
    }
}

/// Setlist `id`'s running order, if it reads, each song here given the
/// key, tempo and length its `.song` says where the set doesn't, and, with
/// `charts`, what its chart says where neither does. Without (a phone:
/// the Overview the moment a setlist opens), no session is read: what's
/// missing comes as each song is read ([`fill_from`], [`loader`]).
pub fn running_order<S: SetlistStore + ?Sized>(
    files: &dyn SongFiles,
    store: &S,
    id: &SetlistId,
    setlists: Option<&Path>,
    charts: bool,
) -> Option<RunningOrder> {
    let span = tracing::info_span!("home.read_order", setlist = %id.0, songs = tracing::field::Empty, ms = tracing::field::Empty).entered();
    let started = web_time::Instant::now();
    let resolved = store.resolve(id.clone()).ok()?;
    let library = store.library();
    let mut order = launcher_model::running_order(&resolved, &library);
    order.teams = launcher_model::teams(&resolved.setlist, &store.setlists());
    for (row, entry) in order.rows.iter_mut().zip(&resolved.setlist.entries) {
        if let (RowKind::Song { key, tempo, length, .. }, setlist::Piece::Song { song, title, .. }) = (&mut row.what, &entry.piece)
            && let Some(placed) = library.get_or_titled(song, title)
        {
            *tempo = tempo.or(placed.song.tempo);
            *length = length.or(placed.song.length);
            *key = key.take().or_else(|| {
                placed
                    .song
                    .key
                    .map(|key| format!("{}{}", key.root_name(), if key.minor { "m" } else { "" }))
            });
        }
    }
    for row in &mut order.rows {
        if charts
            && let RowKind::Song {
                key,
                tempo,
                length,
                folder: Some(folder),
                ..
            } = &mut row.what
            && (key.is_none() || tempo.is_none() || length.is_none())
            && let Some(chart) = chart_facts(files, Path::new(folder), &row.title)
        {
            *key = key.take().or(chart.key);
            *tempo = tempo.or(chart.tempo);
            *length = length.or(chart.length);
        }
        if let RowKind::Song { folder: Some(folder), .. } = &row.what {
            let folder = Path::new(folder);
            row.art = art_in(files, &folder.join("Media"), None).or_else(|| art_in(files, folder, None));
        }
    }
    order.facts.art = setlists.and_then(|folder| art_in(files, folder, Some(&order.name)));
    span.record("songs", order.songs().len());
    span.record("ms", started.elapsed().as_secs_f64() * 1e3);
    Some(order)
}

/// What was read of `was`'s songs, by their places in `now`, the same set
/// after a change: a song the change touched is left out, to be read again.
/// And where song `song` is now (the first, when it's gone).
pub fn carried<R>(was: &RunningOrder, now: &RunningOrder, reads: HashMap<usize, R>, song: usize) -> (HashMap<usize, R>, usize) {
    let (before, after) = (was.songs(), now.songs());
    let place = |n: usize| {
        let entry = before.get(n)?.entry;
        after.iter().position(|row| row.entry == entry)
    };
    // What a read is made from: its folder, and the key it's played in (one
    // `now` doesn't say came from the read itself).
    let same = |was: &launcher_model::Row, now: &launcher_model::Row| match (&was.what, &now.what) {
        (
            RowKind::Song { key, folder, .. },
            RowKind::Song {
                key: now_key,
                folder: now_folder,
                ..
            },
        ) => was.title == now.title && folder == now_folder && (now_key.is_none() || key == now_key),
        _ => false,
    };
    let reads = reads
        .into_iter()
        .filter_map(|(n, read)| {
            let to = place(n)?;
            same(before[n], after[to]).then_some((to, read))
        })
        .collect();
    (reads, place(song).unwrap_or(0))
}

/// Each song of `order` on this machine with its lighting (Ignition's
/// Overview): the show its session names on its `light-show` line and
/// whether that show's file is here, else whether its session holds
/// lighting items of its own, else dark. The show is looked for in the
/// session's first lines; only a session naming none is searched through.
pub fn song_lights(files: &dyn SongFiles, order: &RunningOrder) -> Vec<(setlist::EntryId, launcher_model::SongLights)> {
    use launcher_model::SongLights;
    order
        .songs()
        .into_iter()
        .filter_map(|row| {
            let RowKind::Song { folder: Some(folder), .. } = &row.what else {
                return None;
            };
            let folder = Path::new(folder);
            let text = session_file(files, folder).and_then(|file| files.read(&file).ok())?;
            let (named, _) = session_text::light_show::chosen(text.lines().take(SHOW_LINE_WITHIN).collect::<Vec<_>>().join("\n").as_str());
            let lights = match named {
                Some(name) if files.is_file(&session_text::light_show::file(folder, &name)) => SongLights::Show { name },
                Some(name) => SongLights::Missing { name },
                None if text.contains(LIGHTING_ITEM) => SongLights::InTheSession,
                None => SongLights::Dark,
            };
            Some((row.entry, lights))
        })
        .collect()
}

/// A session's `light-show` line is among its first lines (after its
/// `version`): looked for no further than this.
const SHOW_LINE_WITHIN: usize = 16;
/// A lighting item in a session's text.
const LIGHTING_ITEM: &str = "kind lighting";

/// The key, tempo and length a song's chart says.
#[derive(Clone)]
struct ChartFacts {
    key: Option<String>,
    tempo: Option<f64>,
    length: Option<f64>,
}

/// The chart facts of the session in `folder`, read once per version of
/// its file: a whole session reads in seconds, and Home asks on every open.
fn chart_facts(files: &dyn SongFiles, folder: &Path, title: &str) -> Option<ChartFacts> {
    use std::sync::{LazyLock, Mutex};
    type Version = (i64, u64);
    // layout:allow(static) each session's chart facts, read once per version of its file (Home asks on every open)
    static READ: LazyLock<Mutex<HashMap<PathBuf, (Version, ChartFacts)>>> = LazyLock::new(Default::default);
    let file = session_file(files, folder)?;
    let version = files.version(&file);
    if let Some(version) = version
        && let Some((at, facts)) = READ.lock().ok()?.get(&file)
        && *at == version
    {
        return Some(facts.clone());
    }
    let project = read_session(files, folder).ok()?;
    let page = chart_editing::page(&project, title);
    let facts = ChartFacts {
        key: page.key.clone(),
        tempo: page.tempo,
        length: song_length(&page),
    };
    if let Some(version) = version {
        READ.lock().ok()?.insert(file, (version, facts.clone()));
    }
    Some(facts)
}

/// The image files art is read from, by extension, and their types.
const ART: [(&str, &str); 4] = [
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("webp", "image/webp"),
];

/// The largest image read as art: a cover, not a photo shoot.
const ART_MOST: u64 = 4 * 1024 * 1024;

/// The art in `folder`, as a `data:` URL: for a setlist named `named`, the
/// image beside its file named as it is (`JT's Senior Recital.png`); for a
/// song, its folder's `cover`, `art`, `folder` or `album` image, else its
/// only image. None when there's none (a cover is generated).
pub fn art_in(files: &dyn SongFiles, folder: &Path, named: Option<&str>) -> Option<String> {
    let typed = |path: &Path| {
        let ext = path.extension()?.to_str()?.to_lowercase();
        ART.iter().find(|(each, _)| *each == ext).map(|(_, kind)| *kind)
    };
    let found = match named {
        Some(name) => ART
            .iter()
            .map(|(ext, _)| folder.join(format!("{name}.{ext}")))
            .find(|path| files.is_file(path)),
        None => {
            let images: Vec<PathBuf> = files
                .entries(folder)
                .into_iter()
                .filter(|path| typed(path).is_some() && files.is_file(path))
                .collect();
            let named = |path: &&PathBuf| {
                path.file_stem()
                    .and_then(|stem| stem.to_str())
                    .is_some_and(|stem| ["cover", "art", "folder", "album"].contains(&stem.to_lowercase().as_str()))
            };
            images
                .iter()
                .find(named)
                .cloned()
                .or_else(|| (images.len() == 1).then(|| images[0].clone()))
        }
    }?;
    let kind = typed(&found)?;
    let bytes = files.read_bytes(&found, ART_MOST)?;
    use base64::Engine as _;
    Some(format!(
        "data:{kind};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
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

/// The folder a new project called `wanted` (else "Untitled") takes in
/// `songs`: the first of its name, "<name> 2"… not there yet.
pub fn new_project_folder(songs: &Path, wanted: Option<&str>) -> PathBuf {
    songs.join(launcher_model::next_free_name(wanted, |name| songs.join(name).exists()))
}

/// A chart's text titled `song` where it names no song of its own: a chart
/// read back from its MIDI without a title says "Chart", a generated one
/// "Song". A chart its author titled keeps its title.
pub fn titled(text: &str, song: &str) -> String {
    if song.trim().is_empty() {
        return text.to_owned();
    }
    let placeholder = |line: &str| matches!(line.trim(), "Chart" | "Song" | "\\title \"Chart\"" | "\\title \"Song\"");
    let title = format!("\\title \"{}\"", song.trim().replace('"', "'").replace(';', ","));
    let mut out = String::with_capacity(text.len() + title.len());
    for (n, line) in text.lines().enumerate() {
        // The plain title is the first line; `\title` is a header directive.
        let named = (n == 0 || line.trim_start().starts_with("\\title")) && placeholder(line);
        out.push_str(if named { &title } else { line });
        out.push('\n');
    }
    out
}

/// What a session's stage shows: its paired venue's folder and the
/// universes its patch uses, resolved as the engine resolves it.
#[must_use]
pub fn venue_of(project: &project::ProjectState) -> Option<(PathBuf, Vec<u16>)> {
    let venue = show_import::pairing::venue(project)?;
    let mut universes: Vec<u16> = venue
        .patch
        .fixtures()
        .flat_map(|fixture| fixture.addresses.iter().map(|address| address.universe))
        .collect();
    universes.sort_unstable();
    universes.dedup();
    Some((venue.dir.clone(), universes))
}

/// Studio's venue `name` (its folder and universes), read with Studio's
/// own profile: what Realtime's stage shows, with no song to pair one.
#[must_use]
pub fn venue_named(name: &str) -> Option<(PathBuf, Vec<u16>)> {
    let venue = show_import::pairing::read(name, "").ok()?;
    let mut universes: Vec<u16> = venue
        .patch
        .fixtures()
        .flat_map(|fixture| fixture.addresses.iter().map(|address| address.universe))
        .collect();
    universes.sort_unstable();
    universes.dedup();
    Some((venue.dir.clone(), universes))
}

#[cfg(test)]
mod recent_tests {
    use super::*;

    #[test]
    fn nested_sessions_stop_at_the_song_and_skip_backups() {
        let root = std::env::temp_dir().join(format!("launcher-folders-{}", std::process::id()));
        for name in ["Record/Side/Sun", "Record/Side/Sun/Media/Copy", "Backups/Copy", "Loose"] {
            let dir = root.join(name);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("Track.session"), "").unwrap();
        }
        let cards = sessions(&files::Disk, &root);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(cards.len(), 2);
        assert!(cards.iter().any(|c| c.folders == ["Record", "Side"]));
        assert!(cards.iter().any(|c| c.folders.is_empty()));
    }

    #[test]
    fn recents_outlast_an_update_of_the_app_and_a_drive_that_is_not_there() {
        let root = std::env::temp_dir().join(format!("launcher-home-recents-{}", std::process::id()));
        let container = |id: &str| root.join("Containers/Data/Application").join(id).join("Documents/Songs");
        let places = Places {
            songs: container("NEW"),
            setlists: root.join("Setlists"),
            recent_file: Some(root.join("recent.json")),
            presets: root.join("Presets"),
            person: None,
        };
        for name in ["Tide", "Harbor"] {
            std::fs::create_dir_all(places.songs.join(name)).expect("a song's folder");
        }
        let unplugged = root.join("Drive/Songs/Tide");
        places.note(&container("OLD").join("Tide"), 1);
        places.note(&unplugged, 2);
        let listed = |places: &Places| -> Vec<String> { places.recents().list().iter().map(|recent| recent.path.clone()).collect() };
        let at = |name: &str| places.songs.join(name).display().to_string();
        assert_eq!(
            listed(&places),
            [at("Tide")],
            "where the update put it, and not another of that name"
        );
        places.note(&places.songs.join("Harbor"), 3);
        std::fs::create_dir_all(&unplugged).expect("plugged in again");
        assert_eq!(listed(&places), [at("Harbor"), unplugged.display().to_string(), at("Tide")]);
        std::fs::remove_dir_all(&root).expect("the test's own folder");
    }
}

#[cfg(test)]
mod title_tests {
    use super::titled;

    #[test]
    fn a_chart_without_a_title_of_its_own_is_titled_by_its_song() {
        assert_eq!(
            titled("Chart\n120bpm 4/4\nVS 4\n", "Out Of The Black"),
            "\\title \"Out Of The Black\"\n120bpm 4/4\nVS 4\n"
        );
        assert_eq!(titled("\\title \"Song\"\n120bpm 4/4\n", "Fire"), "\\title \"Fire\"\n120bpm 4/4\n");
        // Its author's title stays; no song, nothing changes.
        assert_eq!(titled("Fire - JT\n120bpm 4/4\n", "Fire (Live)"), "Fire - JT\n120bpm 4/4\n");
        assert_eq!(titled("Chart\n", ""), "Chart\n");
    }
}
