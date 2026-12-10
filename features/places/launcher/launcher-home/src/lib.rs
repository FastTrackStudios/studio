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

use std::path::{Path, PathBuf};

use launcher_model::{Launcher, Recents, RowKind, RunningOrder, SessionCard, SessionFacts, SignalList, SongSheet};
use project::ProjectState;
use setlist::{SetlistId, SetlistStore};

/// The recent projects' file's name, in Studio's data folder.
pub const RECENT_FILE: &str = "recent.json";

/// Where Home finds and puts things on this machine.
#[derive(Debug)]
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

    /// The recent projects, those still on the disk.
    pub fn recents(&self) -> Recents {
        let text = self
            .recent_file
            .as_deref()
            .and_then(|file| std::fs::read_to_string(file).ok())
            .unwrap_or_default();
        Recents::parse(&text).still_here(|path| Path::new(path).is_dir())
    }

    /// `folder` opened at `at` (ms since 1970): first in the recent
    /// projects. Not kept, only said, when the file can't be written: a
    /// recent list is never a reason an open fails.
    pub fn note(&self, folder: &Path, at: i64) {
        let Some(file) = &self.recent_file else { return };
        let title = folder
            .file_name()
            .map_or_else(|| folder.display().to_string(), |name| name.to_string_lossy().into_owned());
        let text = self.recents().note(&folder.display().to_string(), &title, at).text();
        let written = file
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(file, text));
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
pub fn home<S: SetlistStore + ?Sized>(places: &Places, store: Option<&S>, presets: &signal::Presets, project: Option<String>) -> Launcher {
    let all = store.as_ref().map(|store| store.setlists()).unwrap_or_default();
    let library = store.as_ref().map(|store| store.library()).unwrap_or_default();
    let mut setlists = launcher_model::setlist_cards(&all);
    // A setlist's own art: `<its name>.png` (or .jpg…) in the setlists' folder.
    for card in &mut setlists {
        card.art = art_in(&places.setlists, Some(&card.name));
    }
    // Sessions: the library's songs, each with its art (`Media/cover.*`, else
    // its folder's) and the tags its sets give it; else the songs' folder.
    let root = places.songs.display().to_string();
    let saved = |path: &str| {
        session_file(Path::new(path))
            .and_then(|file| std::fs::metadata(file).ok())
            .and_then(|meta| meta.modified().ok())
            .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |since| i64::try_from(since.as_millis()).unwrap_or(i64::MAX))
    };
    let song_art = |folder: &str| art_in(&Path::new(folder).join("Media"), None).or_else(|| art_in(Path::new(folder), None));
    let sessions = if library.is_empty() { sessions(&places.songs) } else { launcher_model::library_sessions(&library, &all, &root, saved, song_art) };
    let records = launcher_model::record_cards(&setlists, &all, &library, |name| art_in(&places.setlists, Some(name)));
    let shows = launcher_model::show_cards(&all, &setlists, |name| art_in(&places.setlists, Some(name)));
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

/// A session folder's own file: `<folder>/<folder's name>.session`, else
/// the folder's one `.session` (a `Title - Artist` folder holds
/// `Title.session`); the first when there's no file yet.
pub fn session_file(folder: &Path) -> Option<PathBuf> {
    let name = folder.file_name()?.to_string_lossy();
    let named = folder.join(format!("{name}.session"));
    if named.is_file() {
        return Some(named);
    }
    let found = std::fs::read_dir(folder)
        .ok()
        .and_then(|entries| entries.flatten().map(|entry| entry.path()).find(|path| path.is_file() && path.extension().is_some_and(|ext| ext == "session")));
    Some(found.unwrap_or(named))
}

/// The session folders in `songs` (each a folder holding its own
/// `.session`, or the history of one not saved yet), the latest saved
/// first.
pub fn sessions(songs: &Path) -> Vec<SessionCard> {
    let Ok(entries) = std::fs::read_dir(songs) else {
        return Vec::new();
    };
    let found = entries.filter_map(Result::ok).filter_map(|entry| {
        let folder = entry.path();
        let saved = [session_file(&folder)?, folder.join(HISTORY)]
            .iter()
            .find_map(|file| std::fs::metadata(file).ok())?
            .modified()
            .ok()?;
        let at = saved
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| i64::try_from(since.as_millis()).unwrap_or(i64::MAX));
        let title = folder.file_name()?.to_string_lossy().into_owned();
        Some((folder.display().to_string(), title, at))
    });
    launcher_model::session_cards(found)
}

/// The project a session folder's file describes, read from the file
/// alone (nothing loaded, nothing played). A session with a history and
/// no file yet (a new project, not saved) is empty.
///
/// # Errors
///
/// The file isn't there or doesn't read (the words).
pub fn read_session(folder: &Path) -> Result<ProjectState, String> {
    let file = session_file(folder).ok_or_else(|| format!("{} isn't a session folder", folder.display()))?;
    if !file.exists() && folder.join(HISTORY).exists() {
        return Ok(ProjectState::default());
    }
    let text = session_text::light_show::read_whole(&file).map_err(|why| why.to_string())?;
    session_text::from_text(&text).map_err(|why| why.to_string())
}

/// What a session's files say about it.
pub fn session_facts(folder: &Path) -> SessionFacts {
    let title = folder
        .file_name()
        .map_or_else(|| folder.display().to_string(), |name| name.to_string_lossy().into_owned());
    let path = folder.display().to_string();
    match read_session(folder) {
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
    /// Its light shows (its `.ignition` files, and its own lighting when
    /// that's still in its text), the one loaded, its cues (its sections).
    pub shows: launcher_model::ignition::Shows,
}

/// Song `n` of `order`'s songs, read from its session's file.
pub fn read_song(order: &RunningOrder, n: usize) -> Option<SongRead> {
    let songs = order.songs();
    let row = songs.get(n)?;
    let RowKind::Song { key, folder, .. } = &row.what else {
        return None;
    };
    let mut sheet = SongSheet {
        number: n + 1,
        of: songs.len(),
        title: row.title.clone(),
        key: key.clone(),
        ..SongSheet::default()
    };
    let Some(folder) = folder else {
        return Some(SongRead {
            sheet,
            none: Some(format!("{} isn't on this machine", row.title)),
            ..SongRead::default()
        });
    };
    let project = match read_session(Path::new(folder)) {
        Ok(project) => project,
        Err(why) => {
            return Some(SongRead {
                sheet,
                none: Some(why),
                ..SongRead::default()
            });
        }
    };
    let page = chart_editing::page(&project, &row.title);
    let text = chart_editing::chart_source(&project, &row.title).map(|text| titled(&text, &row.title));
    sheet.key = sheet.key.or_else(|| page.key.clone());
    sheet.tempo = page.tempo;
    sheet.sections = page
        .sections
        .iter()
        .map(|section| (section.name.clone(), section.bars.len()))
        .collect();
    let none = text.is_none().then(|| format!("{} has no chart yet", row.title));
    Some(SongRead {
        sheet,
        page,
        text: text.unwrap_or_default(),
        venue: venue_of(&project),
        none,
        shows: song_shows(Path::new(folder), &project),
        project,
    })
}

/// The light shows of the song in `folder` (read as `project`): each
/// `.ignition` file, the one its text names loaded; a song whose lighting
/// is still in its own text has that as a show too, loaded. Its cues are
/// its sections; a show follows playback when it has audio to follow.
fn song_shows(folder: &Path, project: &ProjectState) -> launcher_model::ignition::Shows {
    use launcher_model::ignition::{Cue, IN_THE_SONG, Shows};
    let mut names = session_text::light_show::shows(folder);
    // The `light-show` line sits by the `version` line, at the top.
    let head: String = session_file(folder)
        .and_then(|file| std::fs::read_to_string(file).ok())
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
    let cues = progress_view_model::sections(&project.marks).into_iter().map(|region| Cue { name: region.name.clone(), at: region.start }).collect();
    let playback = items.iter().any(|item| item.kind != lighting_item::KIND);
    Shows { names, loaded, cues, playback }
}

/// Setlist `id`'s running order, if it reads, each song here given the
/// key, tempo and length its chart says where the set doesn't.
pub fn running_order<S: SetlistStore + ?Sized>(store: &S, id: &SetlistId, setlists: Option<&Path>) -> Option<RunningOrder> {
    let span = tracing::info_span!("home.read_order", setlist = %id.0, songs = tracing::field::Empty, ms = tracing::field::Empty).entered();
    let started = std::time::Instant::now();
    let resolved = store.resolve(id.clone()).ok()?;
    let mut order = launcher_model::running_order(&resolved, &store.library());
    order.teams = launcher_model::teams(&resolved.setlist, &store.setlists());
    for row in &mut order.rows {
        if let RowKind::Song {
            key,
            tempo,
            length,
            folder: Some(folder),
            ..
        } = &mut row.what
            && (key.is_none() || tempo.is_none() || length.is_none())
            && let Some(chart) = chart_facts(Path::new(folder), &row.title)
        {
            *key = key.take().or(chart.key);
            *tempo = tempo.or(chart.tempo);
            *length = length.or(chart.length);
        }
        if let RowKind::Song { folder: Some(folder), .. } = &row.what {
            let folder = Path::new(folder);
            row.art = art_in(&folder.join("Media"), None).or_else(|| art_in(folder, None));
        }
    }
    order.facts.art = setlists.and_then(|folder| art_in(folder, Some(&order.name)));
    span.record("songs", order.songs().len());
    span.record("ms", started.elapsed().as_secs_f64() * 1e3);
    Some(order)
}

/// The key, tempo and length a song's chart says.
#[derive(Clone)]
struct ChartFacts {
    key: Option<String>,
    tempo: Option<f64>,
    length: Option<f64>,
}

/// The chart facts of the session in `folder`, read once per version of
/// its file: a whole session reads in seconds, and Home asks on every open.
fn chart_facts(folder: &Path, title: &str) -> Option<ChartFacts> {
    use std::collections::HashMap;
    use std::sync::{LazyLock, Mutex};
    type Version = (Option<std::time::SystemTime>, u64);
    // layout:allow(static) each session's chart facts, read once per version of its file (Home asks on every open)
    static READ: LazyLock<Mutex<HashMap<PathBuf, (Version, ChartFacts)>>> = LazyLock::new(Default::default);
    let file = session_file(folder)?;
    let version = std::fs::metadata(&file).map_or((None, 0), |meta| (meta.modified().ok(), meta.len()));
    if let Some((at, facts)) = READ.lock().ok()?.get(&file)
        && *at == version
    {
        return Some(facts.clone());
    }
    let project = read_session(folder).ok()?;
    let page = chart_editing::page(&project, title);
    let facts = ChartFacts { key: page.key.clone(), tempo: page.tempo, length: song_length(&page) };
    READ.lock().ok()?.insert(file, (version, facts.clone()));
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
pub fn art_in(folder: &Path, named: Option<&str>) -> Option<String> {
    let typed = |path: &Path| {
        let ext = path.extension()?.to_str()?.to_lowercase();
        ART.iter().find(|(each, _)| *each == ext).map(|(_, kind)| *kind)
    };
    let found = match named {
        Some(name) => ART
            .iter()
            .map(|(ext, _)| folder.join(format!("{name}.{ext}")))
            .find(|path| path.is_file()),
        None => {
            let images: Vec<PathBuf> = std::fs::read_dir(folder)
                .ok()?
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.is_file() && typed(path).is_some())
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
    if std::fs::metadata(&found).ok()?.len() > ART_MOST {
        return None;
    }
    let bytes = std::fs::read(&found).ok()?;
    use base64::Engine as _;
    Some(format!(
        "data:{kind};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
}

/// How long a chart plays: where its last bar ends, seconds.
fn song_length(page: &chart::ChartPage) -> Option<f64> {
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
    let mut universes: Vec<u16> = venue.patch.fixtures().flat_map(|fixture| fixture.addresses.iter().map(|address| address.universe)).collect();
    universes.sort_unstable();
    universes.dedup();
    Some((venue.dir.clone(), universes))
}

/// Studio's venue `name` (its folder and universes), read with Studio's
/// own profile: what Realtime's stage shows, with no song to pair one.
#[must_use]
pub fn venue_named(name: &str) -> Option<(PathBuf, Vec<u16>)> {
    let venue = show_import::pairing::read(name, "").ok()?;
    let mut universes: Vec<u16> = venue.patch.fixtures().flat_map(|fixture| fixture.addresses.iter().map(|address| address.universe)).collect();
    universes.sort_unstable();
    universes.dedup();
    Some((venue.dir.clone(), universes))
}

#[cfg(test)]
mod title_tests {
    use super::titled;

    #[test]
    fn a_chart_without_a_title_of_its_own_is_titled_by_its_song() {
        assert_eq!(titled("Chart\n120bpm 4/4\nVS 4\n", "Out Of The Black"), "\\title \"Out Of The Black\"\n120bpm 4/4\nVS 4\n");
        assert_eq!(titled("\\title \"Song\"\n120bpm 4/4\n", "Fire"), "\\title \"Fire\"\n120bpm 4/4\n");
        // Its author's title stays; no song, nothing changes.
        assert_eq!(titled("Fire - JT\n120bpm 4/4\n", "Fire (Live)"), "Fire - JT\n120bpm 4/4\n");
        assert_eq!(titled("Chart\n", ""), "Chart\n");
    }
}
