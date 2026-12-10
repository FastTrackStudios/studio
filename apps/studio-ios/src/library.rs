//! The phone's songs and setlists: files in the app's own folder (Drive
//! isn't mounted on iOS, and the rewrite's session sharing doesn't reach
//! past one machine yet), read as Home reads them on a desktop, with no
//! engine: the setlist store over two folders, each song's chart and
//! lyrics from its `.session`.
//!
//! A phone with nothing in its folder is given a made-up library to show:
//! keyflow's own fixture charts (never anyone's real music) laid out as
//! songs, and one setlist of them. What the person puts in the folder
//! (the Files app shows it) is read the same way.

use std::path::{Path, PathBuf};

use launcher_model::navigation::Opened;
use launcher_model::{Launcher, RowKind, RunningOrder, SessionCard, SessionFacts, SongSheet};
use project::ProjectState;
use setlist::{SetlistId, SetlistStore};

/// The songs of the made-up library, each with its chart (lyrics in two).
pub const MADE_UP: [(&str, &str); 3] = [
    ("Steady Ground", include_str!("../../../features/music/keyflow/keyflow-lang/fixtures/charts/steady-ground.kf")),
    ("Paper Boats", include_str!("../../../features/music/keyflow/keyflow-lang/fixtures/charts/paper-boats.kf")),
    ("Harbor Lights", include_str!("../../../features/music/keyflow/keyflow-lang/fixtures/charts/harbor-lights.kf")),
];

/// The made-up setlist's name.
pub const MADE_UP_SET: &str = "Sunday Morning";

/// Where the phone keeps its songs and setlists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folders {
    pub songs: PathBuf,
    pub setlists: PathBuf,
}

impl Folders {
    /// `Songs/` and `Setlists/` in `root` (the app's Documents on a phone).
    pub fn in_root(root: &Path) -> Folders {
        Folders { songs: root.join("Songs"), setlists: root.join("Setlists") }
    }
}

/// A session folder's own file: `<folder>/<folder's name>.session`.
pub fn session_file(folder: &Path) -> Option<PathBuf> {
    let name = folder.file_name()?.to_string_lossy();
    Some(folder.join(format!("{name}.session")))
}

/// The library the app was built with (`just bundle-ios`'s `LIBRARY`: a
/// show's `Songs` and `Setlists`, copied into the .app's `library`),
/// copied into `folders` when there are no setlists there yet: the phone
/// opens on the show's set, its charts and lyrics. Whether it copied it.
///
/// # Errors
///
/// A folder or file couldn't be copied (the words).
pub fn give_bundled(folders: &Folders, bundled: &Path) -> Result<bool, String> {
    let has_any = std::fs::read_dir(&folders.setlists).is_ok_and(|mut entries| entries.next().is_some());
    if has_any || !bundled.join("Setlists").is_dir() {
        return Ok(false);
    }
    for (from, to) in [(bundled.join("Songs"), &folders.songs), (bundled.join("Setlists"), &folders.setlists)] {
        copy_tree(&from, to).map_err(|why| format!("{} → {}: {why}", from.display(), to.display()))?;
    }
    Ok(true)
}

/// `from`'s files and folders, copied into `to` (made where missing).
fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    if !from.is_dir() {
        return Ok(());
    }
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let (path, into) = (entry.path(), to.join(entry.file_name()));
        if path.is_dir() {
            copy_tree(&path, &into)?;
        } else {
            std::fs::copy(&path, &into)?;
        }
    }
    Ok(())
}

/// The made-up library written into `folders` when there are no setlists
/// there yet; `today` (days since 1970) dates its setlist five days on.
/// Whether it wrote it.
///
/// # Errors
///
/// A folder or file couldn't be written, or a chart didn't lay out (the
/// words).
pub fn give_made_up(folders: &Folders, today: i64) -> Result<bool, String> {
    let has_any = std::fs::read_dir(&folders.setlists).is_ok_and(|mut entries| entries.next().is_some());
    if has_any {
        return Ok(false);
    }
    std::fs::create_dir_all(&folders.setlists).map_err(|why| format!("{}: {why}", folders.setlists.display()))?;
    for (song, chart) in MADE_UP {
        let folder = folders.songs.join(song);
        std::fs::create_dir_all(&folder).map_err(|why| format!("{}: {why}", folder.display()))?;
        let file = session_file(&folder).ok_or("a song folder has a name")?;
        std::fs::write(&file, session_text::to_text(&charted(chart, song)?)).map_err(|why| format!("{}: {why}", file.display()))?;
    }
    let set: String = std::iter::once(format!("# {MADE_UP_SET}\n\n# Opener\n"))
        .chain(MADE_UP[..2].iter().map(|(song, _)| format!("../Songs/{song}\n")))
        .chain(std::iter::once(format!("\n# Response\n../Songs/{}\n", MADE_UP[2].0)))
        .collect();
    let file = folders.setlists.join(format!("{MADE_UP_SET}.setlist"));
    std::fs::write(&file, set).map_err(|why| format!("{}: {why}", file.display()))?;
    let store = studio_ios_assembly::setlist_store(folders.songs.clone(), folders.setlists.clone());
    let id = store.setlists().setlists().find(|set| set.name == MADE_UP_SET).map(|set| set.id.clone()).ok_or("the made-up setlist didn't read")?;
    let details = setlist::Details {
        kind: setlist::Kind::Service,
        date: Some(launcher_model::date_of(today + 5)),
        starts: Some(setlist::TimeOfDay { hour: 9, minute: 30 }),
        call: Some(setlist::TimeOfDay { hour: 8, minute: 15 }),
        venue: "Chapel".into(),
        notes: "Bring the capo for Paper Boats.".into(),
        ..setlist::Details::default()
    };
    store.execute(setlist::SetlistAction::SetDetails { setlist: id, details }).map_err(|why| why.to_string())?;
    Ok(true)
}

/// A song whose chart is `text`, laid out as a project: its tempo, key,
/// sections and the chart's item.
///
/// # Errors
///
/// The chart doesn't lay out (the words).
pub fn charted(text: &str, title: &str) -> Result<ProjectState, String> {
    let mut next = 0_u64;
    let mut fresh = || {
        next += 1;
        next
    };
    let applied = chart_apply::apply(text, title, &ProjectState::default(), &mut fresh).map_err(|why| format!("{title}: {why:?}"))?;
    ProjectState::default().apply_all(&applied.actions).map_err(|why| format!("{title}: {why:?}"))
}

/// What Home lists, read from `folders`; `today` as Home says it.
pub fn home(folders: &Folders, today: setlist::Date) -> Launcher {
    let store = studio_ios_assembly::setlist_store(folders.songs.clone(), folders.setlists.clone());
    let all = store.setlists();
    let library = store.library();
    let setlists = launcher_model::setlist_cards(&all);
    let root = folders.songs.display().to_string();
    let saved = |path: &str| saved_ms(Path::new(path));
    let sessions = if library.is_empty() { sessions(&folders.songs) } else { launcher_model::library_sessions(&library, &all, &root, saved, |_| None) };
    let records = launcher_model::record_cards(&setlists, &all, &library, |_| None);
    let shows = launcher_model::show_cards(&all, &setlists, |_| None);
    Launcher {
        setlists,
        shows,
        sessions,
        records,
        songs_folder: root,
        setlists_folder: folders.setlists.display().to_string(),
        today: Some(today),
        ..Launcher::default()
    }
}

/// When a session folder's file was saved, ms since 1970 (0 unknown).
fn saved_ms(folder: &Path) -> i64 {
    session_file(folder)
        .and_then(|file| std::fs::metadata(file).ok())
        .and_then(|meta| meta.modified().ok())
        .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |since| i64::try_from(since.as_millis()).unwrap_or(i64::MAX))
}

/// The session folders in `songs`, the latest saved first.
pub fn sessions(songs: &Path) -> Vec<SessionCard> {
    let Ok(entries) = std::fs::read_dir(songs) else { return Vec::new() };
    let found = entries.filter_map(Result::ok).filter_map(|entry| {
        let folder = entry.path();
        session_file(&folder).filter(|file| file.is_file())?;
        let title = folder.file_name()?.to_string_lossy().into_owned();
        Some((folder.display().to_string(), title, saved_ms(&folder)))
    });
    launcher_model::session_cards(found)
}

/// The project a session folder's file describes, read from the file alone.
///
/// # Errors
///
/// The file isn't there or doesn't read (the words).
pub fn read_session(folder: &Path) -> Result<ProjectState, String> {
    let file = session_file(folder).ok_or_else(|| format!("{} isn't a session folder", folder.display()))?;
    let text = std::fs::read_to_string(&file).map_err(|why| format!("{}: {why}", file.display()))?;
    session_text::from_text(&text).map_err(|why| why.to_string())
}

/// What a session's files say about it.
pub fn session_facts(folder: &Path) -> SessionFacts {
    let title = folder.file_name().map_or_else(|| folder.display().to_string(), |name| name.to_string_lossy().into_owned());
    let path = folder.display().to_string();
    match read_session(folder) {
        Ok(project) => {
            let page = chart_editing::page(&project, &title);
            SessionFacts {
                tracks: project.tracks.all().iter().map(|track| track.name.clone()).collect(),
                key: page.key.clone(),
                tempo: page.tempo.map(|bpm| format!("{} bpm", bpm.round())),
                sections: page.sections.iter().map(|section| section.name.clone()).collect(),
                lyrics: page.sections.iter().flat_map(|section| &section.bars).any(|bar| bar.lyric.is_some()),
                title,
                path,
                unread: None,
            }
        }
        Err(why) => SessionFacts { title, path, unread: Some(why), ..SessionFacts::default() },
    }
}

/// Setlist `id`'s running order, each song given the key, tempo and length
/// its chart says where the set doesn't.
pub fn running_order(folders: &Folders, id: &SetlistId) -> Option<RunningOrder> {
    let store = studio_ios_assembly::setlist_store(folders.songs.clone(), folders.setlists.clone());
    let resolved = store.resolve(id.clone()).ok()?;
    let mut order = launcher_model::running_order(&resolved, &store.library());
    for row in &mut order.rows {
        if let RowKind::Song { key, tempo, length, folder: Some(folder), .. } = &mut row.what
            && (key.is_none() || tempo.is_none() || length.is_none())
            && let Ok(project) = read_session(Path::new(folder))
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
fn song_length(page: &chart::ChartPage) -> Option<f64> {
    page.sections
        .iter()
        .flat_map(|section| &section.bars)
        .flat_map(|bar| bar.plays.iter().map(|(_, end)| *end))
        .reduce(f64::max)
        .filter(|end| *end > 0.0)
}

/// The setlist called `name`, if the folders have one.
pub fn setlist_named(folders: &Folders, name: &str) -> Option<SetlistId> {
    let store = studio_ios_assembly::setlist_store(folders.songs.clone(), folders.setlists.clone());
    store.setlists().setlists().find(|set| set.name == name).map(|set| set.id.clone())
}

/// A song of a set as Chart and Lyrics show it: its head, and its chart's
/// page and text, read from its `.session`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SongRead {
    pub sheet: SongSheet,
    pub page: chart::ChartPage,
    pub text: String,
    /// Why there's no chart: the song isn't on this phone, or its session
    /// didn't read, or it has none.
    pub none: Option<String>,
    /// Its setlist entry, and its session as the file has it (the progress
    /// bar's sections and length while the engine has another song).
    pub entry: Option<setlist::EntryId>,
    pub project: project::ProjectState,
}

/// Song `n` of `order`'s songs, read from its session's file.
pub fn read_song(order: &RunningOrder, n: usize) -> Option<SongRead> {
    let songs = order.songs();
    let row = songs.get(n)?;
    let RowKind::Song { key, folder, .. } = &row.what else { return None };
    let mut sheet = SongSheet { number: n + 1, of: songs.len(), title: row.title.clone(), key: key.clone(), ..SongSheet::default() };
    let entry = Some(row.entry);
    let Some(folder) = folder else {
        return Some(SongRead { sheet, none: Some(format!("{} isn't on this phone", row.title)), entry, ..SongRead::default() });
    };
    let project = match read_session(Path::new(folder)) {
        Ok(project) => project,
        Err(why) => return Some(SongRead { sheet, none: Some(why), entry, ..SongRead::default() }),
    };
    let page = chart_editing::page(&project, &row.title);
    let text = chart_editing::chart_source(&project, &row.title).map(|text| titled(&text, &row.title));
    sheet.key = sheet.key.or_else(|| page.key.clone());
    sheet.tempo = page.tempo;
    sheet.sections = page.sections.iter().map(|section| (section.name.clone(), section.bars.len())).collect();
    let none = text.is_none().then(|| format!("{} has no chart yet", row.title));
    Some(SongRead { sheet, page, text: text.unwrap_or_default(), none, entry, project })
}

/// `text` with its placeholder title ("Chart", "Song") made `song`'s
/// (Studio's `screen::titled`).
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

    fn made_up() -> (tempfile::TempDir, Folders) {
        let root = tempfile::tempdir().unwrap();
        let folders = Folders::in_root(root.path());
        assert!(give_made_up(&folders, 20_000).unwrap(), "an empty folder is given it");
        (root, folders)
    }

    #[test]
    fn an_empty_folder_is_given_the_made_up_library_once() {
        let (_root, folders) = made_up();
        assert!(!give_made_up(&folders, 20_000).unwrap(), "a folder with setlists keeps its own");
        for (song, _) in MADE_UP {
            assert!(session_file(&folders.songs.join(song)).unwrap().is_file(), "{song}");
        }
    }

    #[test]
    fn home_lists_the_set_coming_up_and_its_songs() {
        let (_root, folders) = made_up();
        let home = home(&folders, launcher_model::date_of(20_000));
        let names: Vec<&str> = home.setlists.iter().map(|card| card.name.as_str()).collect();
        assert_eq!(names, [MADE_UP_SET]);
        assert_eq!(home.sessions.len(), 3, "{:?}", home.sessions);
        let id = setlist_named(&folders, MADE_UP_SET).unwrap();
        let order = running_order(&folders, &id).unwrap();
        let titles: Vec<&str> = order.songs().iter().map(|row| row.title.as_str()).collect();
        assert_eq!(titles, ["Steady Ground", "Paper Boats", "Harbor Lights"]);
        assert!(order.venue.starts_with("Chapel"), "{}", order.venue);
    }

    #[test]
    fn each_song_reads_its_chart_and_two_their_lyrics() {
        let (_root, folders) = made_up();
        let order = running_order(&folders, &setlist_named(&folders, MADE_UP_SET).unwrap()).unwrap();
        let mut with_words = 0;
        for n in 0..3 {
            let read = read_song(&order, n).unwrap();
            assert_eq!(read.none, None, "{}", read.sheet.title);
            assert!(!read.page.sections.is_empty(), "{}: sections", read.sheet.title);
            assert!(read.text.contains(&format!("\\title \"{}\"", read.sheet.title)) || read.text.contains(&read.sheet.title), "{}", read.text);
            assert_eq!((read.sheet.number, read.sheet.of), (n + 1, 3));
            with_words += usize::from(!lyrics_of(&read.page).is_empty());
        }
        assert_eq!(with_words, 2, "lyrics in two of the three");
        assert_eq!(read_song(&order, 3), None, "there's no fourth");
    }

    #[test]
    fn a_song_not_on_the_phone_says_so() {
        let (_root, folders) = made_up();
        std::fs::remove_dir_all(folders.songs.join("Paper Boats")).unwrap();
        let order = running_order(&folders, &setlist_named(&folders, MADE_UP_SET).unwrap()).unwrap();
        let read = read_song(&order, 1).unwrap();
        assert!(read.none.as_deref().is_some_and(|why| why.contains("Paper Boats")), "{read:?}");
    }
}

#[cfg(test)]
mod bundled_tests {
    use super::*;

    #[test]
    fn a_bundled_show_is_copied_into_an_empty_folder_once_and_never_over_what_is_there() {
        let (bundle, root) = (tempfile::tempdir().expect("a folder"), tempfile::tempdir().expect("a folder"));
        std::fs::create_dir_all(bundle.path().join("Songs/Fire")).expect("made");
        std::fs::create_dir_all(bundle.path().join("Setlists")).expect("made");
        std::fs::write(bundle.path().join("Songs/Fire/Fire.session"), "session").expect("written");
        std::fs::write(bundle.path().join("Setlists/Recital.setlist"), "../Songs/Fire\n").expect("written");
        let folders = Folders::in_root(root.path());
        assert_eq!(give_bundled(&folders, bundle.path()), Ok(true));
        assert!(folders.songs.join("Fire/Fire.session").is_file());
        assert!(folders.setlists.join("Recital.setlist").is_file());
        std::fs::write(folders.setlists.join("Recital.setlist"), "kept").expect("edited on the phone");
        assert_eq!(give_bundled(&folders, bundle.path()), Ok(false), "setlists there: left alone");
        assert_eq!(std::fs::read_to_string(folders.setlists.join("Recital.setlist")).expect("there"), "kept");
        assert_eq!(give_bundled(&Folders::in_root(&root.path().join("none")), &root.path().join("no bundle")), Ok(false));
    }
}
