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

/// What [`refresh_bundled`] did to the app's copy of the bundled library.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Refreshed {
    /// Files the folders hadn't: copied in (a first launch: all of them).
    pub copied: usize,
    /// Files the folders had as an older bundle gave them: the newer one.
    pub updated: usize,
    /// Files copied by an app that kept no record (before this one) and
    /// unlike the bundle's: the phone's copy set aside beside it
    /// (`<file>.before-update`), the bundle's in its place.
    pub set_aside: usize,
    /// Files changed on the phone since the bundle gave them: kept.
    pub kept: usize,
}

impl Refreshed {
    /// Whether anything was written.
    pub fn wrote(&self) -> bool {
        self.copied + self.updated + self.set_aside > 0
    }
}

/// The record of what the bundle gave: in the folders' root, hidden from
/// the Files app (a dot file).
fn bundled_record(folders: &Folders) -> PathBuf {
    folders.songs.with_file_name(".bundled")
}

/// What the bundled library gives, made current in `folders`: the library
/// the app was built with (`just bundle-ios`'s `LIBRARY`: a show's `Songs`
/// and `Setlists`, each song's reference proxies beside its session, copied
/// into the .app's `library`). Nothing happens while the bundle is the one
/// last given (the record says which).
///
/// A newer bundle (another build) is given file by file, and the record
/// keeps each file's fingerprint as given:
/// - a file the folders haven't (a proxy a later build added, a new song):
///   copied;
/// - a file as the bundle last gave it, untouched since: the new one;
/// - a file changed on the phone since it was given: kept (its proxies
///   still arrive beside it);
/// - a file copied before there was a record (builds before this one gave
///   the library once, never again) that differs: the phone's copy set
///   aside as `<file>.before-update`, the bundle's in its place.
///
/// The person's own songs and setlists (not in the bundle) are never
/// touched.
///
/// # Errors
///
/// A folder or file couldn't be read or written (the words).
pub fn refresh_bundled(folders: &Folders, bundled: &Path) -> Result<Refreshed, String> {
    if !bundled.join("Setlists").is_dir() {
        return Ok(Refreshed::default());
    }
    let files = bundled_files(bundled).map_err(|why| format!("{}: {why}", bundled.display()))?;
    let print = files.iter().fold(Fnv::new(), |mut all, (relative, _, print)| {
        all.write(relative.as_bytes());
        all.write(&print.to_le_bytes());
        all
    });
    let record_file = bundled_record(folders);
    let record = Record::read(&record_file);
    if record.bundle == Some(print.0) {
        return Ok(Refreshed::default());
    }
    let mut done = Refreshed::default();
    let mut given = Record { bundle: Some(print.0), files: Vec::new() };
    for (relative, from, print) in files {
        let to = destination(folders, &relative);
        let had = record.print_of(&relative);
        let now = fingerprint(&to).ok();
        match (now, had) {
            (None, _) => done.copied += 1,
            (Some(now), _) if now == print => {}
            (Some(now), Some(had)) if now == had => done.updated += 1,
            (Some(_), Some(had)) => {
                done.kept += 1;
                given.files.push((relative, had));
                continue;
            }
            (Some(_), None) => {
                let name = to.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
                let aside = to.with_file_name(format!("{name}.before-update"));
                std::fs::rename(&to, &aside).map_err(|why| format!("{} → {}: {why}", to.display(), aside.display()))?;
                done.set_aside += 1;
            }
        }
        if now != Some(print) {
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent).map_err(|why| format!("{}: {why}", parent.display()))?;
            }
            std::fs::copy(&from, &to).map_err(|why| format!("{} → {}: {why}", from.display(), to.display()))?;
        }
        given.files.push((relative, print));
    }
    given.write(&record_file).map_err(|why| format!("{}: {why}", record_file.display()))?;
    Ok(done)
}

/// Where a bundled file (`Songs/…` or `Setlists/…`) goes in `folders`.
fn destination(folders: &Folders, relative: &str) -> PathBuf {
    match relative.split_once('/') {
        Some(("Setlists", rest)) => folders.setlists.join(rest),
        Some((_, rest)) => folders.songs.join(rest),
        None => folders.songs.join(relative),
    }
}

/// Every file of the bundle's `Songs` and `Setlists`: its path from the
/// bundle (`/`-separated), where it is, its fingerprint; in path order.
fn bundled_files(bundled: &Path) -> std::io::Result<Vec<(String, PathBuf, u64)>> {
    fn walk(folder: &Path, relative: &str, into: &mut Vec<(String, PathBuf, u64)>) -> std::io::Result<()> {
        if !folder.is_dir() {
            return Ok(());
        }
        for entry in std::fs::read_dir(folder)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let (path, relative) = (entry.path(), format!("{relative}/{name}"));
            if path.is_dir() {
                walk(&path, &relative, into)?;
            } else {
                into.push((relative, path.clone(), fingerprint(&path)?));
            }
        }
        Ok(())
    }
    let mut files = Vec::new();
    for part in ["Songs", "Setlists"] {
        walk(&bundled.join(part), part, &mut files)?;
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(files)
}

/// A file's fingerprint, the same from build to build (FNV-1a): its length
/// and its bytes; of a large file (a proxy), its first 256 KiB and last
/// 64 KiB, so a launch doesn't read every proxy whole.
fn fingerprint(file: &Path) -> std::io::Result<u64> {
    use std::io::{Read as _, Seek as _, SeekFrom};
    const HEAD: u64 = 256 * 1024;
    const TAIL: u64 = 64 * 1024;
    let mut opened = std::fs::File::open(file)?;
    let length = opened.metadata()?.len();
    let mut print = Fnv::new();
    print.write(&length.to_le_bytes());
    let mut bytes = Vec::new();
    if length <= HEAD + TAIL {
        opened.read_to_end(&mut bytes)?;
        print.write(&bytes);
    } else {
        (&mut opened).take(HEAD).read_to_end(&mut bytes)?;
        opened.seek(SeekFrom::End(-i64::try_from(TAIL).unwrap_or(0)))?;
        opened.read_to_end(&mut bytes)?;
        print.write(&bytes);
    }
    Ok(print.0)
}

/// FNV-1a, 64 bits: a hash that stays the same across Rust versions.
struct Fnv(u64);

impl Fnv {
    fn new() -> Fnv {
        Fnv(0xcbf2_9ce4_8422_2325)
    }

    fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 ^= u64::from(*byte);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }
}

/// What the bundle last gave: its fingerprint, and each file's as given.
/// A text file: `bundle <hex>`, then `<hex>\t<path>` a line.
#[derive(Debug, Default)]
struct Record {
    bundle: Option<u64>,
    files: Vec<(String, u64)>,
}

impl Record {
    /// The record in `file`; an empty one when there's none (an app before
    /// this one copied the library, or none did).
    fn read(file: &Path) -> Record {
        let Ok(text) = std::fs::read_to_string(file) else { return Record::default() };
        let mut record = Record::default();
        for line in text.lines() {
            if let Some(hex) = line.strip_prefix("bundle ") {
                record.bundle = u64::from_str_radix(hex.trim(), 16).ok();
            } else if let Some((hex, path)) = line.split_once('\t')
                && let Ok(print) = u64::from_str_radix(hex, 16)
            {
                record.files.push((path.to_owned(), print));
            }
        }
        record
    }

    fn print_of(&self, relative: &str) -> Option<u64> {
        self.files.iter().find(|(path, _)| path == relative).map(|(_, print)| *print)
    }

    fn write(&self, file: &Path) -> std::io::Result<()> {
        let mut text = format!("bundle {:016x}\n", self.bundle.unwrap_or_default());
        for (path, print) in &self.files {
            text.push_str(&format!("{print:016x}\t{path}\n"));
        }
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(file, text)
    }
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
    // A song that plays a light show from its own file names it on a
    // `light-show` line, which the session reader doesn't know: read
    // without it (the show's lighting is the engine's, not Chart's).
    let (_, text) = session_text::light_show::chosen(&text);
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

/// Setlist `id`'s running order from its file and its songs' `.song` files
/// alone (no session is read: what the Overview shows the moment a setlist
/// opens), each song given the key, tempo and length its `.song` says where
/// the set doesn't. What neither says comes later from its chart
/// ([`fill_from`], as each song is read: `song_loader`).
pub fn running_order(folders: &Folders, id: &SetlistId) -> Option<RunningOrder> {
    let store = studio_ios_assembly::setlist_store(folders.songs.clone(), folders.setlists.clone());
    let resolved = store.resolve(id.clone()).ok()?;
    let library = store.library();
    let mut order = launcher_model::running_order(&resolved, &library);
    for (row, entry) in order.rows.iter_mut().zip(&resolved.setlist.entries) {
        let (RowKind::Song { key, tempo, length, .. }, setlist::Piece::Song { song, title, .. }) = (&mut row.what, &entry.piece) else { continue };
        let Some(placed) = library.get_or_titled(song, title) else { continue };
        *tempo = tempo.or(placed.song.tempo);
        *length = length.or(placed.song.length);
        *key = key.take().or_else(|| placed.song.key.map(|key| format!("{}{}", key.root_name(), if key.minor { "m" } else { "" })));
    }
    Some(order)
}

/// Whether a song row still wants its chart for its key, tempo or length.
pub fn wants_chart(row: &launcher_model::Row) -> bool {
    matches!(&row.what, RowKind::Song { key, tempo, length, folder: Some(_), .. } if key.is_none() || tempo.is_none() || length.is_none())
}

/// `row`'s key, tempo and length, where it has none, from its song as read.
/// Whether anything changed.
pub fn fill_from(row: &mut launcher_model::Row, read: &SongRead) -> bool {
    let RowKind::Song { key, tempo, length, .. } = &mut row.what else { return false };
    let was = (key.clone(), *tempo, *length);
    *key = key.take().or_else(|| read.page.key.clone());
    *tempo = tempo.or(read.page.tempo);
    *length = length.or_else(|| song_length(&read.page));
    was != (key.clone(), *tempo, *length)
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
    /// Still being read (`song_loader`): the head from the set's own
    /// information, the page to come.
    pub loading: bool,
}

/// Song `n` of `order` while its session is still being read: its head as
/// the set says it, and the words Chart and Lyrics show meanwhile.
pub fn coming(order: &RunningOrder, n: usize) -> Option<SongRead> {
    let songs = order.songs();
    let row = songs.get(n)?;
    let RowKind::Song { key, tempo, .. } = &row.what else { return None };
    let sheet = SongSheet { number: n + 1, of: songs.len(), title: row.title.clone(), key: key.clone(), tempo: *tempo, ..SongSheet::default() };
    Some(SongRead { none: Some(format!("Loading {}…", row.title)), entry: Some(row.entry), loading: true, sheet, ..SongRead::default() })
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
    Some(SongRead { sheet, page, text: text.unwrap_or_default(), none, entry, project, loading: false })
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

/// The song the engine has loaded, as the now-playing bar names it: its
/// title, its place among the set's songs, the set's name, its sections'
/// starts and its length, read from its session.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Loaded {
    pub title: String,
    pub song: usize,
    pub set: String,
    pub sections: Vec<(f64, String)>,
    pub length: Option<f64>,
}

impl Loaded {
    /// Song `entry` of `order`, from what's in memory: its row (title,
    /// length), and its chart's sections once it's read (`read`, none
    /// while it's still coming).
    pub fn of(order: &RunningOrder, entry: setlist::EntryId, read: Option<&SongRead>) -> Option<Loaded> {
        let songs = order.songs();
        let song = songs.iter().position(|row| row.entry == entry)?;
        let row = songs[song];
        let mut sections: Vec<(f64, String)> = read
            .map(|read| &read.page.sections[..])
            .unwrap_or_default()
            .iter()
            .filter_map(|section| section.bars.iter().flat_map(|bar| bar.plays.iter().map(|(start, _)| *start)).reduce(f64::min).map(|start| (start, section.name.clone())))
            .collect();
        sections.sort_by(|a, b| a.0.total_cmp(&b.0));
        let listed = match &row.what {
            RowKind::Song { length, .. } => *length,
            _ => None,
        };
        let length = read.and_then(|read| song_length(&read.page).or_else(|| Some(read.project.end()).filter(|end| *end > 0.0))).or(listed);
        Some(Loaded { title: row.title.clone(), song, set: order.name.clone(), sections, length })
    }

    /// The bar's line `seconds` in: the section playing and the set.
    pub fn line(&self, seconds: f64) -> String {
        match self.sections.iter().rev().find(|(start, _)| *start <= seconds + 1e-6) {
            Some((_, section)) => format!("{section} · {}", self.set),
            None => self.set.clone(),
        }
    }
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

    /// A song that plays a light show from its own file (the recital's:
    /// `light-show "Recital 2026"` by its `version` line, the show in
    /// `Ignition/`) reads for Chart and the Overview like any other, and
    /// the bundle carries its show folder to the phone's.
    #[test]
    fn a_song_naming_its_light_show_reads_and_its_show_comes_with_the_bundle() {
        let (_root, folders) = made_up();
        let folder = folders.songs.join(MADE_UP[0].0);
        let file = session_file(&folder).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, session_text::light_show::choosing(&text, "Recital 2026")).unwrap();
        let read = read_session(&folder).expect("a session naming its show reads");
        assert!(chart_editing::chart_source(&read, MADE_UP[0].0).is_some(), "its chart is there");
        assert_eq!(session_facts(&folder).unread, None);

        let phone = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(folder.join("Ignition")).unwrap();
        std::fs::write(session_text::light_show::file(&folder, "Recital 2026"), "version 1\n").unwrap();
        let mine = Folders::in_root(phone.path());
        refresh_bundled(&mine, folders.songs.parent().unwrap()).unwrap();
        assert!(session_text::light_show::file(&mine.songs.join(MADE_UP[0].0), "Recital 2026").is_file(), "the show's file, given to the phone's folder");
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
    fn the_song_loaded_is_named_with_its_set_and_the_section_playing() {
        let (_root, folders) = made_up();
        let id = setlist_named(&folders, MADE_UP_SET).unwrap();
        let order = running_order(&folders, &id).unwrap();
        let read = read_song(&order, 1);
        let loaded = Loaded::of(&order, order.songs()[1].entry, read.as_ref()).unwrap();
        assert_eq!((loaded.title.as_str(), loaded.song, loaded.set.as_str()), ("Paper Boats", 1, MADE_UP_SET));
        assert!(loaded.length.is_some_and(|length| length > 0.0), "{loaded:?}");
        let (start, name) = loaded.sections.last().cloned().expect("sections");
        assert_eq!(loaded.line(start + 0.5), format!("{name} · {MADE_UP_SET}"));
        assert_eq!(Loaded { set: "Set".into(), ..Loaded::default() }.line(3.0), "Set", "no sections: the set");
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

    /// A bundle: Fire's session (as `session`), its proxy when `proxy`, and
    /// the recital's setlist.
    fn bundle(at: &Path, session: &str, proxy: Option<&[u8]>) {
        std::fs::create_dir_all(at.join("Songs/Fire")).expect("made");
        std::fs::create_dir_all(at.join("Setlists")).expect("made");
        std::fs::write(at.join("Songs/Fire/Fire.session"), session).expect("written");
        std::fs::write(at.join("Setlists/Recital.setlist"), "../Songs/Fire\n").expect("written");
        if let Some(proxy) = proxy {
            std::fs::create_dir_all(at.join("Songs/Fire/Proxies")).expect("made");
            std::fs::write(at.join("Songs/Fire/Proxies/1.m4a"), proxy).expect("written");
        }
    }

    fn read(file: PathBuf) -> String {
        std::fs::read_to_string(&file).unwrap_or_else(|why| panic!("{}: {why}", file.display()))
    }

    #[test]
    fn a_first_launch_is_given_the_bundle_and_the_same_bundle_again_changes_nothing() {
        let (built, root) = (tempfile::tempdir().expect("a folder"), tempfile::tempdir().expect("a folder"));
        bundle(built.path(), "source \"Proxies/1.m4a\"", Some(b"aac"));
        let folders = Folders::in_root(root.path());
        let done = refresh_bundled(&folders, built.path()).expect("given");
        assert_eq!((done.copied, done.updated, done.set_aside, done.kept), (3, 0, 0, 0));
        assert_eq!(read(folders.songs.join("Fire/Proxies/1.m4a")), "aac");
        assert_eq!(read(folders.setlists.join("Recital.setlist")), "../Songs/Fire\n");
        std::fs::write(folders.setlists.join("Recital.setlist"), "edited on the phone").expect("written");
        assert_eq!(refresh_bundled(&folders, built.path()), Ok(Refreshed::default()), "the bundle given already: nothing");
        assert_eq!(read(folders.setlists.join("Recital.setlist")), "edited on the phone");
        let none = Folders::in_root(&root.path().join("none"));
        assert_eq!(refresh_bundled(&none, &root.path().join("no bundle")), Ok(Refreshed::default()));
    }

    #[test]
    fn a_library_an_older_app_copied_without_proxies_is_brought_up_to_the_bundle_its_copy_set_aside() {
        // What the owner's phone has: the library a build with no proxies
        // copied once, with no record of it.
        let (built, root) = (tempfile::tempdir().expect("a folder"), tempfile::tempdir().expect("a folder"));
        let folders = Folders::in_root(root.path());
        std::fs::create_dir_all(folders.songs.join("Fire")).expect("made");
        std::fs::create_dir_all(&folders.setlists).expect("made");
        std::fs::write(folders.songs.join("Fire/Fire.session"), "source \"/Volumes/dev-drive/Mix.wav\"").expect("written");
        std::fs::write(folders.setlists.join("Recital.setlist"), "../Songs/Fire\n").expect("written");
        std::fs::create_dir_all(folders.songs.join("Mine")).expect("made");
        std::fs::write(folders.songs.join("Mine/Mine.session"), "my own").expect("written");
        bundle(built.path(), "source \"Proxies/1.m4a\"", Some(b"aac"));
        let done = refresh_bundled(&folders, built.path()).expect("given");
        assert_eq!((done.copied, done.updated, done.set_aside, done.kept), (1, 0, 1, 0), "{done:?}");
        assert_eq!(read(folders.songs.join("Fire/Fire.session")), "source \"Proxies/1.m4a\"", "the session plays the proxy now");
        assert_eq!(read(folders.songs.join("Fire/Proxies/1.m4a")), "aac");
        assert_eq!(read(folders.songs.join("Fire/Fire.session.before-update")), "source \"/Volumes/dev-drive/Mix.wav\"", "the phone's copy kept");
        assert_eq!(read(folders.songs.join("Mine/Mine.session")), "my own", "a song not in the bundle: untouched");
        assert!(!folders.setlists.join("Recital.setlist.before-update").exists(), "the same setlist: nothing set aside");
    }

    #[test]
    fn a_newer_bundle_updates_what_it_gave_keeps_what_the_phone_changed_and_still_brings_its_proxies() {
        let (built, root) = (tempfile::tempdir().expect("a folder"), tempfile::tempdir().expect("a folder"));
        let folders = Folders::in_root(root.path());
        bundle(built.path(), "v1", None);
        refresh_bundled(&folders, built.path()).expect("given");
        // A newer build: the session and the setlist changed, a proxy added.
        bundle(built.path(), "v2 source \"Proxies/1.m4a\"", Some(b"aac"));
        std::fs::write(built.path().join("Setlists/Recital.setlist"), "../Songs/Fire\n../Songs/Fire\n").expect("written");
        // The phone changed the setlist meanwhile.
        std::fs::write(folders.setlists.join("Recital.setlist"), "mine").expect("written");
        let done = refresh_bundled(&folders, built.path()).expect("given");
        assert_eq!((done.copied, done.updated, done.set_aside, done.kept), (1, 1, 0, 1), "{done:?}");
        assert_eq!(read(folders.songs.join("Fire/Fire.session")), "v2 source \"Proxies/1.m4a\"");
        assert_eq!(read(folders.songs.join("Fire/Proxies/1.m4a")), "aac");
        assert_eq!(read(folders.setlists.join("Recital.setlist")), "mine", "the phone's edit kept");
        // And kept by the next build too, though the record moved on.
        std::fs::write(built.path().join("Setlists/Recital.setlist"), "v3").expect("written");
        let done = refresh_bundled(&folders, built.path()).expect("given");
        assert_eq!(done.kept, 1, "{done:?}");
        assert_eq!(read(folders.setlists.join("Recital.setlist")), "mine");
    }

    #[test]
    fn a_large_file_s_fingerprint_reads_its_ends_and_tells_a_change_there() {
        let root = tempfile::tempdir().expect("a folder");
        let file = root.path().join("big.m4a");
        let mut bytes = vec![7_u8; 1024 * 1024];
        std::fs::write(&file, &bytes).expect("written");
        let was = fingerprint(&file).expect("read");
        bytes[1024 * 1024 - 10] = 8;
        std::fs::write(&file, &bytes).expect("written");
        assert_ne!(fingerprint(&file).expect("read"), was);
        bytes.push(0);
        std::fs::write(&file, &bytes).expect("written");
        assert_ne!(fingerprint(&file).expect("read"), was, "its length too");
    }
}
