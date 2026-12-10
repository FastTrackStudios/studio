//! Home in the window (#985): where Studio opens with no project asked
//! for, the Home screenset ([`LAUNCHER`]) and its panel ([`LauncherPanel`],
//! `home-view`'s page: the places Home, Sessions, Setlists and Signal, and
//! the detail pages over them); the places rail down a project's window's
//! left ([`PlaceRailHere`]); and what a press does here: a new empty
//! project in the songs' folder ([`new_project`]: one press or Ctrl+N, no
//! questions), a project opened ([`open_project`]), a setlist played
//! ([`play_setlist`]).
//!
//! What Home shows is read from the files when it's shown, never by
//! opening a session in the engine: the recent projects' file
//! ([`Places::recent_file`], this person's on this device), the setlists
//! the engine's store read, the session folders in the songs' folder
//! ([`sessions`]), a session's own file ([`session_facts`]), each song's
//! chart and lyrics from its `.session` ([`read_song`]), and the presets.

use std::path::{Path, PathBuf};

use dioxus::prelude::*;
use launcher_model::loaded::{Browse, Loaded, Play};
use launcher_model::navigation::{More, Opened, Tab, Where};
use launcher_model::phone_page::{PhonePage, RigPage, SessionPage};
use launcher_model::{Does, Launcher, Recents, RowKind, RunningOrder, SessionCard, SessionFacts, SignalList, SongSheet};
use project::ProjectState;
use setlist::{EntryId, Hearing, PerformAction, SetlistId};
use studio_engine::Engine;

use crate::hub::Hub;
use crate::screen::Screen;

/// The Home screenset's name: Home's panel alone, the whole window.
pub const LAUNCHER: &str = "Launcher";

/// The screenset a project opens on from Home.
pub const PROJECT: &str = "Session";

/// The recent projects' file's name, in Studio's data folder.
pub const RECENT_FILE: &str = "recent.json";

/// The lock on the session folder Home opened last (`.lock`, as a
/// start-up open takes it): naming this Studio's relay, so another Studio
/// started on the folder joins this one instead of opening it twice.
#[derive(Default)]
pub struct FolderLocks {
    /// The relay this Studio shares its session on: what a lock names.
    /// None: nothing shared, nothing locked (a test's hub).
    socket: std::cell::RefCell<Option<PathBuf>>,
    held: std::cell::RefCell<Option<(PathBuf, studio_assembly::FolderLock)>>,
}

impl std::fmt::Debug for FolderLocks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let held = self.held.borrow().as_ref().map(|(folder, _)| folder.clone());
        f.debug_struct("FolderLocks")
            .field("socket", &self.socket.borrow())
            .field("held", &held)
            .finish()
    }
}

impl FolderLocks {
    /// Locks from now on name `socket`, the relay the session is shared on.
    pub fn share_on(&self, socket: PathBuf) {
        *self.socket.borrow_mut() = Some(socket);
    }

    /// The folder Home holds the lock on, if one.
    pub fn held(&self) -> Option<PathBuf> {
        self.held.borrow().as_ref().map(|(folder, _)| folder.clone())
    }

    /// Lock `folder` before it's opened: the folder held before is let go.
    ///
    /// # Errors
    ///
    /// Another Studio on this machine has it open (the words, its process),
    /// or the lock can't be written.
    pub fn take(&self, folder: &Path) -> Result<(), String> {
        let Some(socket) = self.socket.borrow().clone() else {
            return Ok(());
        };
        if self.held().as_deref() == Some(folder) {
            return Ok(());
        }
        std::fs::create_dir_all(folder).map_err(|why| format!("{}: {why}", folder.display()))?;
        match studio_assembly::claim_folder(folder, &socket).map_err(|why| format!("{}: {why}", folder.display()))? {
            studio_assembly::FolderClaim::Host(lock) => {
                if let Some(dead) = &lock.took_over {
                    tracing::info!(folder = %folder.display(), pid = dead.pid, "took the folder over from a Studio that had stopped");
                }
                // The folder held before goes with its lock, here.
                *self.held.borrow_mut() = Some((folder.to_path_buf(), lock));
                Ok(())
            }
            studio_assembly::FolderClaim::Join(holder) => Err(format!(
                "{} is open in another Studio (process {}): open it there, or start Studio on it to join",
                folder.display(),
                holder.pid
            )),
        }
    }
}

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
    /// The folder Home opened, locked.
    pub locks: FolderLocks,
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
            locks: FolderLocks::default(),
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
pub fn home(places: &Places, engine: &Engine, project: Option<String>) -> Launcher {
    use setlist::SetlistStore as _;
    let store = engine.setlist_store();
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
        signal: signal_list(&engine.presets(), &places.presets),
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
    let text = chart_editing::chart_source(&project, &row.title).map(|text| crate::screen::titled(&text, &row.title));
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
        venue: crate::stage_pane::wanted(&project),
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

/// Ignition's tabs for a song of a set: the page, with where the playback
/// is and what its presses ask done (a show loaded into the open song, the
/// playback taken to a cue). Under [`crate::lights_busk::use_ignition`]'s
/// contexts, as the launcher gives them.
#[component]
pub fn IgnitionHere(tab: Tab, shows: launcher_model::ignition::Shows, feed: Element, status: String, #[props(default)] venue: Option<String>) -> Element {
    use launcher_model::ignition::{Ask, IN_THE_SONG};
    let screen: Screen = use_context();
    let start = try_use_context::<IgnitionStart>().and_then(|IgnitionStart(start)| start());
    let visualizer = try_use_context::<Visualizer>().map(|Visualizer(shown)| shown);
    // The show's desk, live: made once per change of the show or of what's
    // live on it (`lights_busk::use_desk`), never here; a press reads
    // what's live again at once.
    let crate::lights_busk::ShownDesk(shown_desk) = use_context();
    let crate::lights_busk::DeskLive(live) = use_context();
    let desk = shown_desk().unwrap_or_default();
    let pressing = screen.clone();
    let on_desk = move |press: launcher_model::desk::DeskPress| {
        desk_press(&pressing, press);
        crate::lights_busk::refresh_live(&pressing, live);
    };
    // The rig's addresses (the paired venue's, else the session's own).
    let patch = (tab == Tab::Rig).then(|| phone_patch(&screen));
    let addressing = screen.clone();
    let on_address = move |press: launcher_model::address::AddressPress| address_press(&addressing, press);
    // The fixture the Rig tab tests (the Address editor's Test): read from
    // the rig, its presses the engine's (`playback.test_fixture`).
    let testing = try_use_context::<launcher_view::RigTest>().and_then(|launcher_view::RigTest(chan)| chan());
    let tested = (tab == Tab::Rig).then_some(testing).flatten().and_then(|chan| tested_fixture(&screen, chan));
    let testing_screen = screen.clone();
    let on_test = move |press: playback::PlaybackAction| testing_screen.run_action(actions::Action::Playback(press));
    let at = f64::from((screen.playhead)());
    // Ignition's live pages: the busk's drives and the pages' asks.
    let busk = use_context::<launcher_view::BuskShared>().0;
    let open = try_use_context::<crate::lights_busk::OpenTab>().map(|crate::lights_busk::OpenTab(open)| open);
    let lighting = screen.clone();
    let on_light = move |asked: launcher_model::live_fx::LightAsk| {
        crate::lights_busk::ask(&lighting, busk, open, asked);
        crate::lights_busk::refresh_live(&lighting, live);
    };
    // Walk-in by default: on opening Ignition with nothing else playing
    // (no show loaded, nothing taken on the desk, the transport stopped),
    // the walk-in goes up; else it isn't held.
    let walked = try_use_context::<crate::lights_busk::WalkedIn>().map(|crate::lights_busk::WalkedIn(done)| done);
    {
        let screen = screen.clone();
        let loaded = shows.loaded.is_some();
        use_effect(move || {
            let Some(mut walked) = walked else { return };
            if *walked.peek() {
                return;
            }
            walked.set(true);
            let mut busk = busk;
            let quiet = !loaded && phone_desk(&screen).taken() == 0 && !screen.transport.peek().playing;
            if quiet && busk.peek().hold == Some(launcher_model::busk::Hold::WalkIn) {
                let now = busk.peek().clone();
                crate::lights_busk::drive(&screen, &now, vec![launcher_model::busk::Drive::Hold { hold: launcher_model::busk::Hold::WalkIn, fade: 0.0 }]);
            } else {
                busk.write().hold = None;
            }
        });
    }
    let asking = screen.clone();
    let on_ask = move |ask: Ask| match ask {
        // The song's own lighting is loaded already.
        Ask::Load(name) if name == IN_THE_SONG => {}
        Ask::Load(name) => asking.run_action(actions::Action::ProjectFile(project_file::ProjectFileAction::ChooseLightShow { name: Some(name) })),
        Ask::Cue(seconds) => asking.run_action(actions::Action::Transport(transport::TransportAction::Seek { seconds: seconds.max(0.0) })),
    };
    rsx! {
        launcher_view::LightsView { tab, shows, at, on_ask, on_light, start, visualizer, desk: Some(desk), on_desk, patch, on_address, tested, on_test, feed, status, venue }
    }
}

/// Setlist `id`'s running order, if it reads, each song here given the
/// key, tempo and length its chart says where the set doesn't.
pub fn running_order(engine: &Engine, id: &SetlistId, setlists: Option<&Path>) -> Option<RunningOrder> {
    use setlist::SetlistStore as _;
    let span = tracing::info_span!("home.read_order", setlist = %id.0, songs = tracing::field::Empty, ms = tracing::field::Empty).entered();
    let started = std::time::Instant::now();
    let store = engine.setlist_store()?;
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

/// A new, empty project (no tracks, no template) in the songs' folder
/// under the next free name, opened: the engine makes its session, every
/// window follows it at once, and it's first in the recent projects.
/// Gives its folder.
///
/// # Errors
///
/// The folder can't be made, or the engine refused it (the words).
pub fn new_project(hub: &mut Hub, places: &Places, now_ms: f64) -> Result<PathBuf, String> {
    let span = tracing::info_span!("home.new_project", folder = tracing::field::Empty, ms = tracing::field::Empty).entered();
    let started = std::time::Instant::now();
    std::fs::create_dir_all(&places.songs).map_err(|why| format!("{}: {why}", places.songs.display()))?;
    let folder = new_project_folder(&places.songs, None);
    tracing::info_span!("home.lock").in_scope(|| places.locks.take(&folder))?;
    leave_setlist(hub, now_ms);
    tracing::info_span!("home.new_session").in_scope(|| hub.engine().new_session(&folder).map_err(|why| why.to_string()))?;
    tracing::info_span!("home.follow").in_scope(|| hub.follow(now_ms));
    tracing::info_span!("home.note_recent").in_scope(|| places.note(&folder, unix_ms()));
    span.record("folder", tracing::field::display(folder.display()));
    span.record("ms", started.elapsed().as_secs_f64() * 1e3);
    Ok(folder)
}

/// Open the session folder `path` (a recent project), every window
/// following it, and note it first in the recent projects.
///
/// The one way Home opens a project: the engine opens it apart from the
/// window's frames, the load laid over the window as it goes
/// (`opening::OpeningOver`); the windows follow and it's noted once open.
///
/// # Errors
///
/// Something else is opening (the words). The engine couldn't open it:
/// said in the window when it's known.
pub fn open_project(hub: &mut Hub, places: &std::rc::Rc<Places>, path: &Path, now_ms: f64) -> Result<(), String> {
    let _span = tracing::info_span!("home.open_project", folder = %path.display()).entered();
    places.locks.take(path)?;
    leave_setlist(hub, now_ms);
    let name = path.file_stem().map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned());
    let (folder, noted) = (path.to_path_buf(), (places.clone(), path.to_path_buf()));
    hub.open_apart(
        &name,
        loading::Opening::Session,
        move |engine| engine.open(&folder).map(drop).map_err(|why| why.to_string()),
        Box::new(move |hub, now_ms| {
            hub.follow(now_ms);
            noted.0.note(&noted.1, unix_ms());
            Ok(())
        }),
    )
}

/// Play setlist `setlist` from Home, as `--setlist` does: shown in the
/// setlist bar, the song `from` (else its first that's here) loaded.
///
/// # Errors
///
/// The performer's refusal (the words).
pub fn play_setlist(hub: &mut Hub, setlist: SetlistId, from: Option<EntryId>, now_ms: f64) -> Result<(), String> {
    let _span = tracing::info_span!("home.play_setlist", setlist = %setlist.0).entered();
    hub.perform(PerformAction::OpenSetlist { setlist, from }, now_ms)
}

/// A project opened from Home (an explicit open, never a look: with a set
/// loaded a recent project is only shown, `launcher_model::press`) is a
/// project on its own: the setlist shown (if one is) is closed first, so
/// its bar doesn't stay over a song that isn't in it.
fn leave_setlist(hub: &mut Hub, now_ms: f64) {
    if hub.sets().shown.is_some()
        && let Err(why) = hub.perform(PerformAction::CloseSetlist, now_ms)
    {
        tracing::warn!(error = %why, "the setlist shown stayed open");
    }
}

/// Ctrl+N, from anywhere in a window with Home: a new project, shown.
pub fn press_new(screen: &Screen) {
    act(screen, Does::NewProject);
}

/// The screenset a More item shows the set on.
pub fn screenset_of(more: Option<More>) -> &'static str {
    match more {
        None | Some(More::Session | More::Notes) => PROJECT,
        Some(More::Mixer) => crate::studio::MIXER_ALONE,
        Some(More::LightingVisualizer) => crate::studio::STAGE,
        Some(More::LightingCues | More::Rig | More::ColourPresets) => crate::studio::IGNITION,
    }
}

fn recall(screen: &Screen, name: &str) {
    screen.run_action(
        workspace::WorkspaceAction::RecallScreenset {
            screenset: workspace::ScreensetRef::Name(name.into()),
        }
        .into(),
    );
}

/// Do what a press on Home said, in `screen`'s window. Where Home goes
/// (`Does::Go`) is the panel's, not this.
fn act(screen: &Screen, does: Does) {
    let (Some(places), Some(hub)) = (screen.platform.home.clone(), screen.platform.hub.clone()) else {
        return;
    };
    // The press, from Home's button or Ctrl+N to the project open and
    // shown on its screenset (what the next frame draws): its `ms`.
    let span = tracing::info_span!("home.press", does = ?does, ms = tracing::field::Empty).entered();
    let started = std::time::Instant::now();
    let now = (screen.platform.now_ms)();
    let (done, on) = match &does {
        Does::NewProject => (new_project(&mut hub.borrow_mut(), &places, now).map(|_| ()), PROJECT),
        Does::Open(path) => (open_project(&mut hub.borrow_mut(), &places, Path::new(path), now), PROJECT),
        Does::PlaySetlist { setlist, from, on, full } => {
            let mut hub = hub.borrow_mut();
            let opened = play_setlist(&mut hub, setlist.clone(), *from, now);
            // Open: every track heard, as made (listening heard its references).
            let heard = match (opened, full) {
                (Ok(()), true) => hub.perform(PerformAction::Hear { by: Hearing::Stems }, now),
                (opened, _) => opened,
            };
            (heard, screenset_of(*on))
        }
        Does::Project => (Ok(()), PROJECT),
        // No pages for these yet: said, not done.
        Does::LightingSettings => (Err("Not yet: Lighting settings (venue and rig, outputs, safety, the library)".to_owned()), PROJECT),
        Does::AddPeople => (Err("Not yet: adding people to a set's team".to_owned()), PROJECT),
        Does::Go(_) | Does::Listen { .. } | Does::Guide | Does::Section(_) | Does::Nothing => return,
    };
    match done {
        Ok(()) => recall(screen, on),
        Err(why) => {
            let mut refused = screen.refused;
            refused.set(Some(why));
        }
    }
    span.record("ms", started.elapsed().as_secs_f64() * 1e3);
}

/// What this device has loaded: the set shown (on its song, playing or
/// not), else a project of its own, else nothing.
fn loaded_now(screen: &Screen, hub: &Hub) -> Loaded {
    match hub.sets().shown.clone() {
        Some(setlist) => Loaded::Set {
            setlist,
            current: screen.set.peek().current,
            playing: screen.transport.peek().playing,
        },
        None if hub.session_folder().is_some() => Loaded::Project,
        None => Loaded::Nothing,
    }
}

/// Song `entry` of setlist `setlist` looked at on Home's chart and lyrics:
/// browsing, so the loaded set is never replaced
/// ([`launcher_model::loaded::browse`]). Nothing loaded: the set opened on
/// it (heard by its references, unless it's heard so already); the loaded
/// set, stopped: gone to it; else read from its file.
fn load_for_home(screen: &Screen, setlist: &SetlistId, entry: EntryId) {
    let Some(hub) = screen.platform.hub.clone() else { return };
    let now = (screen.platform.now_ms)();
    let mut hub = hub.borrow_mut();
    let loaded = loaded_now(screen, &hub);
    if let Err(why) = browse_song(&mut hub, &loaded, setlist, entry, now) {
        let mut refused = screen.refused;
        refused.set(Some(why));
    }
}

/// [`load_for_home`]'s engine side, `loaded` what's loaded now.
///
/// # Errors
///
/// The performer's refusal (the words).
pub fn browse_song(hub: &mut Hub, loaded: &Loaded, setlist: &SetlistId, entry: EntryId, now_ms: f64) -> Result<(), String> {
    match launcher_model::loaded::browse(loaded, setlist, entry) {
        Browse::Read | Browse::Live => Ok(()),
        Browse::GoTo(entry) => hub.perform(PerformAction::GoToSong { entry }, now_ms),
        Browse::Open(entry) => open_heard_by_references(hub, setlist, Some(entry), now_ms),
    }
}

/// What a play press on `setlist` from `from` does first, `loaded` what's
/// loaded now ([`launcher_model::loaded::play`]): `true` when it moved
/// (opened the set, replacing the loaded one, or went to the song).
///
/// # Errors
///
/// The performer's refusal (the words).
pub fn play_from(hub: &mut Hub, loaded: &Loaded, setlist: &SetlistId, from: Option<EntryId>, now_ms: f64) -> Result<bool, String> {
    match from.map(|entry| launcher_model::loaded::play(loaded, setlist, entry)) {
        Some(Play::Here) => Ok(false),
        None if loaded.setlist() == Some(setlist) => Ok(false),
        Some(Play::GoTo(entry)) => hub.perform(PerformAction::GoToSong { entry }, now_ms).map(|()| true),
        Some(Play::Open(_)) | None => open_heard_by_references(hub, setlist, from, now_ms).map(|()| true),
    }
}

/// Setlist `setlist` opened from `from`, heard by its references (unless
/// it's heard so already): what replaces the loaded set.
fn open_heard_by_references(hub: &mut Hub, setlist: &SetlistId, from: Option<EntryId>, now: f64) -> Result<(), String> {
    let _span = tracing::info_span!("home.load_set", setlist = %setlist.0).entered();
    let hearing = hub.engine().hearing();
    let heard = if hearing.is_reference() { Ok(()) } else { hub.engine().hear(Hearing::Reference).map_err(|why| why.to_string()) };
    heard.and_then(|()| hub.perform(PerformAction::OpenSetlist { setlist: setlist.clone(), from }, now))
}

/// Listen to `setlist` from `from`: heard by its references; the song
/// playing paused, paused on again, else the set played from it. A play
/// press, so a set other than the loaded one replaces it
/// ([`launcher_model::loaded::play`]).
fn listen(screen: &Screen, setlist: &SetlistId, from: Option<EntryId>) {
    let Some(hub) = screen.platform.hub.clone() else { return };
    let now = (screen.platform.now_ms)();
    let playing = screen.transport.peek().playing;
    let first = {
        let mut hub = hub.borrow_mut();
        let loaded = loaded_now(screen, &hub);
        play_from(&mut hub, &loaded, setlist, from, now)
    };
    let moved = match first {
        Ok(moved) => moved,
        Err(why) => {
            let mut refused = screen.refused;
            refused.set(Some(why));
            return;
        }
    };
    let same = !moved && (from.is_none() || screen.set.peek().current == from);
    let resume = same && (screen.playhead)() > 0.05;
    let done = {
        let mut hub = hub.borrow_mut();
        let hearing = hub.engine().hearing();
        let heard = if hearing.is_reference() { Ok(()) } else { hub.perform(PerformAction::Hear { by: Hearing::Reference }, now) };
        match heard {
            Err(why) => Err(why),
            Ok(()) if same && (playing || resume) => Ok(false),
            Ok(()) => hub.perform(PerformAction::PlaySetlist, now).map(|()| true),
        }
    };
    match done {
        Ok(true) => {}
        // Pause, or on again from where it was.
        Ok(false) => screen.run_action(if playing { transport::TransportAction::Stop } else { transport::TransportAction::Play }.into()),
        Err(why) => {
            let mut refused = screen.refused;
            refused.set(Some(why));
        }
    }
}

/// Listening's guide on or off: the references heard with each song's
/// guide tracks and the click, or alone.
fn toggle_guide(screen: &Screen) {
    let Some(hub) = screen.platform.hub.clone() else { return };
    let hub = hub.borrow();
    let by = if hub.engine().hearing().guide() { Hearing::Reference } else { Hearing::ReferenceWithGuide };
    if let Err(why) = hub.engine().hear(by) {
        let mut refused = screen.refused;
        refused.set(Some(why.to_string()));
    }
}

/// The project open in the window, by its folder's name.
fn project_name(screen: &Screen) -> Option<String> {
    let hub = screen.platform.hub.as_ref()?;
    let folder = hub.borrow().session_folder()?;
    folder.file_name().map(|name| name.to_string_lossy().into_owned())
}

/// The Home screenset's panel: [`launcher_view::LauncherPage`], read from the
/// files as each page is opened, each press done here.
#[component]
pub fn LauncherPanel() -> Element {
    let screen: Screen = use_context();
    // The rail beside Home in a session's window takes its width.
    let rail = if screen.platform.home.is_some() { 0.0 } else { launcher_view::RAIL_WIDTH };
    // Followed as the window is resized (the desktop may size it after it
    // opens): the viewport's own signal, read in the memo; a drawn window's
    // fixed size otherwise.
    let viewport: Option<crate::screen::Viewport> = try_use_context();
    let given: Option<crate::screen::WindowSize> = try_use_context();
    let read = {
        let screen = screen.clone();
        move || match (&screen.platform.home, &screen.platform.hub) {
            (Some(places), Some(hub)) => Launcher {
                set_loaded: hub.borrow().sets().shown.clone(),
                ..home(places, hub.borrow().engine(), project_name(&screen))
            },
            _ => Launcher::default(),
        }
    };
    let mut listed = use_signal(read.clone());
    let mut at = use_signal(Where::default);
    let mut order = use_signal(|| None::<RunningOrder>);
    let mut session = use_signal(|| None::<SessionFacts>);
    let mut song = use_signal(|| None::<SongSheet>);
    let mut chart = use_signal(|| None::<SongRead>);
    // The mode Ignition's first tab is put in when asked (a gallery's page).
    let mut ignition_start = use_signal(|| None::<launcher_model::ignition::Mode>);
    use_context_provider(|| IgnitionStart(ignition_start));
    // Whether Ignition's tabs show the visualizer: one choice for the
    // Ignition tabs together (no other tab has it).
    let visualizer = use_signal(|| true);
    use_context_provider(|| Visualizer(visualizer));
    // The groups picked on the phone's desk, kept from Looks to FX.
    let picked = use_signal(|| vec![0usize]);
    use_context_provider(|| launcher_view::Picked(picked));
    // Whether the Rig tab shows the addresses or the desk.
    let mut rig_addresses = use_signal(|| false);
    use_context_provider(|| launcher_view::RigAddresses(rig_addresses));
    // The fixture the Rig tab tests, if one is: the feed closes on it.
    let mut rig_test = use_signal(|| None::<u32>);
    use_context_provider(|| launcher_view::RigTest(rig_test));
    // The busk, one for every Ignition tab (its GO MODE and stage view
    // global across them), on walk-in until someone plays; its clock.
    let on_lights = use_memo(move || at.read().tab().is_some_and(Tab::is_lights));
    let busk = crate::lights_busk::use_shown(screen.clone(), on_lights);
    // BLIND, the one part of the busk the page itself shows: the page
    // re-renders when it changes, not on every change of the busk.
    let blind = use_memo(move || busk.read().view == launcher_model::busk::View::Blind);
    let walked_in = use_signal(|| false);
    use_context_provider(|| crate::lights_busk::WalkedIn(walked_in));
    let width = use_memo(move || {
        let body = match (viewport, given) {
            (Some(crate::screen::Viewport(size)), _) => size().0,
            (None, given) => f64::from(given.unwrap_or_default().0),
        };
        body - rail
    });
    let go = {
        let screen = screen.clone();
        move |next: Where| {
                let was = at.peek().clone();
                let setlist = match next.stack.iter().rev().find_map(|opened| match opened {
                    Opened::Setlist(id) | Opened::Notes(id) => Some(id.clone()),
                    Opened::Session(_) | Opened::Show(_) | Opened::Realtime => None,
                }) {
                    Some(id) => id,
                    None => {
                        order.set(None);
                        SetlistId(String::new())
                    }
                };
                if !setlist.0.is_empty() && order.peek().as_ref().map(|order| &order.id) != Some(&setlist) {
                    order.set(screen.platform.hub.as_ref().and_then(|hub| {
                        running_order(
                            hub.borrow().engine(),
                            &setlist,
                            screen.platform.home.as_ref().map(|places| places.setlists.as_path()),
                        )
                    }));
                }
                if let Some(Opened::Session(path)) = next.top()
                    && was.top() != next.top()
                {
                    session.set(Some(session_facts(Path::new(path))));
                }
                // Chart, Lyrics and Ignition's tabs: the song read from its file when it changes.
                if next.tab().is_some_and(|tab| matches!(tab, Tab::Chart | Tab::Lyrics) || tab.is_lights())
                    && (song.peek().is_none() || was.song != next.song || was.top() != next.top())
                {
                    let read = order.peek().as_ref().and_then(|order| read_song(order, next.song));
                    song.set(read.as_ref().map(|read| read.sheet.clone()));
                    chart.set(read);
                }
                if next.top().is_none() {
                    listed.set(read());
                }
                // A song's chart or lyrics: its set loaded there, as the session shows it.
                // Every Ignition tab plays the open song's show (its desk, rig
                // and addresses), so each loads it, not only the first.
                if next.tab().is_some_and(|tab| matches!(tab, Tab::Chart | Tab::Lyrics | Tab::Session | Tab::Mixer) || tab.is_lights())
                    && let Some(order) = order.peek().as_ref()
                    && let Some(row) = order.songs().get(next.song)
                    && row.what.is_here()
                {
                    load_for_home(&screen, &order.id, row.entry);
                }
                at.set(next);
            }
    };
    // The look chip and the colour chip open their pages.
    {
        let go = go.clone();
        let open = use_callback(move |tab: Tab| {
            let mut go = go.clone();
            let next = at.peek().show_tab(tab);
            go(next);
        });
        use_context_provider(|| crate::lights_busk::OpenTab(open));
    }
    // `STUDIO_LAUNCHER_AT`: where Home opens, for a look at a page with no
    // one at the window (`setlist=<id>[,tab=chart|lyrics|setlist][,song=N]`).
    {
        let mut go = go.clone();
        use_hook(move || {
            // The file followed, as it says now, else STUDIO_LAUNCHER_AT: a
            // window drawn anew (a headless look) opens where it was asked.
            let followed = std::env::var_os("STUDIO_LAUNCHER_FOLLOW").and_then(|file| std::fs::read_to_string(file).ok()).filter(|asked| !asked.trim().is_empty());
            // A phone's launch (`--setlist <name> --tab …`, `phone::opening`).
            #[cfg(feature = "phone")]
            if let Some(next) = crate::phone::starting_at() {
                go(next);
                return;
            }
            if let Some(asked) = followed.or_else(|| std::env::var("STUDIO_LAUNCHER_AT").ok()) {
                let asked = asked.trim().to_owned();
                ignition_start.set(ignition_asked(&asked));
                rig_addresses.set(asked.contains("rig=addresses") || test_asked(&asked).is_some());
                rig_test.set(test_asked(&asked));
                if let Some(next) = starting_at(&asked) {
                    go(next);
                }
            }
        });
    }
    // `STUDIO_LAUNCHER_FOLLOW`: a file Home goes where it says, each time
    // it changes (`studio gallery` walks the pages this way): the same
    // words as `STUDIO_LAUNCHER_AT`.
    {
        let go = go.clone();
        use_future(move || {
            let mut go = go.clone();
            async move {
                let Some(file) = std::env::var_os("STUDIO_LAUNCHER_FOLLOW").map(PathBuf::from) else { return };
                let mut seen = String::new();
                loop {
                    futures_timer::Delay::new(std::time::Duration::from_millis(200)).await;
                    let Ok(asked) = std::fs::read_to_string(&file) else { continue };
                    if asked == seen {
                        continue;
                    }
                    seen.clone_from(&asked);
                    ignition_start.set(ignition_asked(&asked));
                    rig_addresses.set(asked.contains("rig=addresses") || test_asked(&asked).is_some());
                    rig_test.set(test_asked(&asked));
                    if let Some(next) = starting_at(asked.trim()) {
                        go(next);
                    }
                }
            }
        });
    }
    let on_does = {
        let screen = screen.clone();
        let mut go = go.clone();
        move |does: Does| match does {
            Does::Go(next) => go(next),
            Does::Listen { setlist, from, then } => {
                go(then);
                listen(&screen, &setlist, from);
            }
            Does::Guide => toggle_guide(&screen),
            Does::Section(by) => step_section(&screen, by),
            does => act(&screen, does),
        }
    };
    // The set playing on to its next song: Home's chart and lyrics follow.
    {
        let screen = screen.clone();
        let mut go = go.clone();
        use_effect(move || {
            let Some(current) = screen.set.read().current else { return };
            let here = at.peek().clone();
            let shown = screen.platform.hub.as_ref().and_then(|hub| hub.borrow().sets().shown.clone());
            let Some(n) = order.peek().as_ref().filter(|order| Some(&order.id) == shown.as_ref()).and_then(|order| order.songs().iter().position(|row| row.entry == current)) else {
                return;
            };
            if matches!(here.tab(), Some(Tab::Chart | Tab::Lyrics)) && here.song != n {
                go(Where { song: n, ..here });
            }
        });
    }
    // Live: the set showing is the one open, on the song showing.
    let current = screen.set.read().current;
    let shown = screen.platform.hub.as_ref().and_then(|hub| hub.borrow().sets().shown.clone());
    let showing = order.read().as_ref().filter(|order| Some(&order.id) == shown.as_ref()).and_then(|order| order.songs().get(at.read().song).map(|row| row.entry));
    let live = showing.is_some() && showing == current;
    let playing = shown.is_some() && order.read().as_ref().map(|order| &order.id) == shown.as_ref() && screen.transport.read().playing;
    let guide = screen.platform.hub.as_ref().is_some_and(|hub| hub.borrow().engine().hearing().guide());
    let page = if matches!(at.read().top(), Some(Opened::Realtime)) {
        // Realtime here: no set, so no song's venue to show yet.
        let tab = at.read().tab().unwrap_or(Tab::Ignition);
        match crate::stage_pane::venue_named(crate::stage_pane::REALTIME_VENUE) {
            Some((venue, universes)) => rsx! {
                launcher_view::LightsView {
                    tab,
                    start: ignition_start(),
                    visualizer: Some(visualizer),
                    feed: rsx! {
                        div { "data-home-stage": "realtime", style: "position:absolute; inset:0;",
                            crate::stage_pane::StageLive { instance: "launcher".to_owned(), venue, universes }
                        }
                    },
                    status: format!("Realtime · {} · no set planned", crate::stage_pane::REALTIME_VENUE),
                    venue: Some(crate::stage_pane::REALTIME_VENUE.to_owned()),
                }
            },
            None => rsx! {
                launcher_view::LightsView {
                    tab,
                    feed: rsx! {},
                    status: format!("Realtime: venue {} isn't here", crate::stage_pane::REALTIME_VENUE),
                }
            },
        }
    } else {
        sheet_page(at.read().tab(), chart.read().as_ref(), launcher_view::page_width(width()), live, blind())
    };
    // The song's bar, the arrangement's own: the session's when it's the
    // one playing, else as its file has it, at its start.
    let file_song = use_memo(move || chart.read().as_ref().map(|read| read.project.clone()).unwrap_or_default());
    let start = use_signal(|| 0.0_f32);
    let progress = Some(if live {
        rsx! { crate::screen::SongProgress {} }
    } else {
        rsx! { progress_view::ProgressBar { project: file_song, playhead: start, on_seek: move |_| {}, height: "2.25rem".to_owned(), compact: true } }
    });
    rsx! {
        launcher_view::LauncherPage { home: listed, at, order, session, song, width, page, on_does, playing, guide, progress }
    }
}

/// The page under a song's head: its chart, or its lyrics. `live` (its set
/// open on it): the session's own, following the playhead, edited in
/// place; else as its `.session` file has them (a project of its own open
/// in the window), or why there's none. On Lights, the 3D stage on the
/// venue the song's session is paired with (the stage-viz pane), its view kept still in BLIND (`blind`).
fn sheet_page(tab: Option<Tab>, read: Option<&SongRead>, width: f64, live: bool, blind: bool) -> Element {
    let width = width as f32;
    // The page each tab shows: the table the phone app routes by too.
    match (live, PhonePage::of(tab)) {
        (true, PhonePage::Chart) => return rsx! { div { "data-home-chart": "live", crate::screen::ChartSheet { width, height: None, stand: false, bare: true } } },
        (true, PhonePage::Lyrics) => {
            return rsx! {
                div { "data-home-lyrics": "live", style: "position:relative; width:{width}px; height:520px; border-radius:8px; overflow:hidden;",
                    crate::screen::LyricsSheet { width, height: 520.0 }
                }
            };
        }
        // The rig's switches need no song read.
        (_, PhonePage::Rig(page)) => return rsx! { HomeRig { page } },
        // The song's session as the engine has it loaded: its arrangement,
        // its mixer, clear of the pill; the selected track's effect chain
        // (the first track's when none is), as the Signal pane has it; the
        // MIDI item selected, edited.
        (_, PhonePage::Session(view)) => {
            return rsx! {
                div { "data-home-session": session_name(view), style: "flex:1; min-width:0; display:flex; padding-bottom:96px;",
                    match view {
                        SessionPage::Arrangement => rsx! { crate::screen::ArrangementHere { tcp: Some(PHONE_TRACK_PANEL) } },
                        SessionPage::Mixer => rsx! { crate::screen::MixerPanelHere {} },
                        SessionPage::Fx => rsx! { crate::screen::SignalPanelHere {} },
                        SessionPage::Editor => rsx! { crate::screen::MidiEditorPanel {} },
                    }
                }
            };
        }
        (_, PhonePage::Launcher | PhonePage::Chart | PhonePage::Lyrics | PhonePage::Lights(_) | PhonePage::None) => {}
    }
    let Some(read) = read else { return rsx! {} };
    let words = |why: &str| {
        rsx! {
            div { "data-home-sheet-none": "", style: "width:{width}px; height:420px; display:flex; align-items:center; justify-content:center; text-align:center; background:#0d0e11; border-radius:8px; color:#9aa0aa; font:14px system-ui, sans-serif; padding:24px; box-sizing:border-box;", "{why}" }
        }
    };
    match tab {
        Some(Tab::Chart) => match &read.none {
            Some(why) => words(why),
            None => rsx! {
                div { "data-home-chart": "", style: "width:{width}px; display:flex;",
                    notation_view::EngravedPage {
                        song: read.sheet.title.clone(),
                        text: read.text.clone(),
                        page: read.page.clone(),
                        execute: Callback::new(|_: chart::ChartAction| Err("Home shows the chart; open the song to change it".to_owned())),
                        width: Some(width),
                        reading: true,
                        bleed: true,
                    }
                }
            },
        },
        Some(Tab::Lyrics) => {
            let lyrics = crate::screen::lyrics_of(&read.page);
            match &read.none {
                Some(why) if read.page.sections.is_empty() => words(why),
                _ => rsx! {
                    div { "data-home-lyrics": "", style: "position:relative; width:{width}px; height:520px; border-radius:8px; overflow:hidden;",
                        lyrics_view::view::LyricsView {
                            words: lyrics,
                            at: -1.0,
                            start_size: Some((f64::from(width), 520.0)),
                            empty: format!("No lyrics in {}'s chart.", read.sheet.title),
                        }
                    }
                },
            }
        }
        // Ignition's tabs: the stage-viz pane in the 16:9 feed (it renders
        // at the pane's size), the tab's controls under it.
        Some(tab) if tab.is_lights() => match &read.venue {
            Some((venue, universes)) => {
                let name = venue.file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned());
                // Testing a fixture on the Rig tab: the stage close on it.
                // BLIND (`blind`): the stage view stops following the room.
                let close_up = (tab == Tab::Rig)
                    // Not hooks: this runs inside LauncherPanel's render, on some tabs only.
                    .then(|| try_consume_context::<launcher_view::RigTest>().and_then(|launcher_view::RigTest(chan)| chan()))
                    .flatten()
                    .and_then(|chan| try_consume_context::<Screen>().and_then(|screen| tested_fixture(&screen, chan)))
                    .and_then(|fixture| fixture.close_up());
                rsx! {
                    IgnitionHere {
                        tab,
                        shows: read.shows.clone(),
                        feed: rsx! {
                            div { "data-home-stage": "", style: "position:absolute; inset:0;",
                                crate::stage_pane::StageLive { key: "{close_up:?}", instance: "launcher".to_owned(), venue: venue.clone(), universes: universes.clone(), close_up, blind }
                            }
                        },
                        status: format!("{name} · this Studio's lights"),
                        venue: Some(venue.file_stem().map_or_else(|| name.clone(), |stem| stem.to_string_lossy().into_owned())),
                    }
                }
            }
            None => rsx! {
                IgnitionHere {
                    tab,
                    shows: read.shows.clone(),
                    feed: rsx! {},
                    status: format!("No venue is paired with {}: Lights shows the venue a song's session is paired with.", read.sheet.title),
                }
            },
        },
        Some(
            Tab::Overview
            | Tab::Notes
            | Tab::Teams
            | Tab::Session
            | Tab::Mixer
            | Tab::SessionFx
            | Tab::Editor
            | Tab::Signal
            | Tab::Switches
            | Tab::Macros
            | Tab::Browser
            | Tab::Ignition
            | Tab::LightMacros
            | Tab::LightColours
            | Tab::Looks
            | Tab::LightFx
            | Tab::Rig
            | Tab::Cues
            | Tab::More
            | Tab::Album
            | Tab::Review,
        )
        | None => rsx! {},
    }
}

/// The `data-home-session` name of a Session page.
fn session_name(view: SessionPage) -> &'static str {
    match view {
        SessionPage::Arrangement => "arrangement",
        SessionPage::Mixer => "mixer",
        SessionPage::Fx => "fx",
        SessionPage::Editor => "editor",
    }
}

/// Signal on Home, upright as a phone holds it: the profile, its switches,
/// its macros or the browser, filling the page above the pill.
#[component]
fn HomeRig(page: RigPage) -> Element {
    // Made again after each Load or Unload: the rig as it is then.
    let pressed = use_signal(|| 0_u32);
    rsx! { HomeRigNow { key: "{pressed}", page, pressed } }
}

/// [`HomeRig`] as the rig is now: when it's playing here (Home never
/// starts it on its own: that puts its track on the engine), else the
/// profile unplugged, a controller, with Load in the sidebar (the Signal
/// tab's page).
#[component]
fn HomeRigNow(page: RigPage, pressed: Signal<u32>) -> Element {
    let screen: Screen = use_context();
    let shown = use_hook(|| std::rc::Rc::new(crate::screen::signal_shown(&screen, None)));
    if let Some(state) = shown.state() {
        let screen = screen.clone();
        use_context_provider(|| signal_live_view::RigHere { state, on_load: EventHandler::new(move |load| crate::screen::signal_load(&screen, load, pressed)) });
    }
    // No engine in this window: the profile Signal Live keeps, unplugged.
    let live = shown.live().unwrap_or_else(unplugged);
    rsx! {
        div { "data-home-switches": "", style: "position:absolute; inset:0; display:flex; padding:12px 12px 96px; box-sizing:border-box;",
            match page {
                RigPage::Profile => rsx! { signal_live_view::SignalProfile { live: signal_live_view::LiveRef(live) } },
                RigPage::Switches => rsx! { signal_live_view::SignalSwitches { live: signal_live_view::LiveRef(live) } },
                RigPage::Macros => rsx! { signal_live_view::SignalMacros { live: signal_live_view::LiveRef(live) } },
                RigPage::Browser => rsx! { signal_live_view::SignalBrowser { live: signal_live_view::LiveRef(live) } },
            }
        }
    }
}

/// The profile Signal Live keeps, with no engine under it.
fn unplugged() -> std::rc::Rc<signal_live_view::Live> {
    let (_, profile) = studio_engine::rig::open_profile(&studio_engine::rig::home(), crate::signal_live::PROFILE);
    std::rc::Rc::new(signal_live_view::Live::unplugged(profile))
}

/// The places rail down a project's window's left, in a window with Home:
/// Home, and the project open (back into it on the screenset it opens on).
/// At Home it gives way to Home's own sidebar.
#[component]
pub fn PlaceRailHere() -> Element {
    let screen: Screen = use_context();
    let at_home = use_memo({
        let screen = screen.clone();
        move || screen.screenset_read().as_deref() == Some(LAUNCHER)
    });
    let project = use_memo({
        let screen = screen.clone();
        move || {
            // Read again whenever the window follows another session: its
            // project changes, or (two empty projects being equal) it's
            // shown on its screenset.
            let _ = screen.project.read();
            let _ = screen.screenset_read();
            project_name(&screen)
        }
    });
    if at_home() {
        return rsx! {};
    }
    let home_screen = screen.clone();
    let project_screen = screen.clone();
    rsx! {
        launcher_view::PlaceRail {
            at_home,
            project,
            on_home: move |()| recall(&home_screen, LAUNCHER),
            on_project: move |()| recall(&project_screen, PROJECT),
        }
    }
}

/// Whether a window opens on Home: Studio started with no project, no
/// setlist and no stage desk asked for (Signal Live, several people and a
/// joined window open on their own screensets before this is asked).
pub fn starts_on_launcher(path: Option<&Path>, setlists: &[String], stage_desk: bool) -> bool {
    path.is_none() && setlists.is_empty() && !stage_desk
}

/// Where `STUDIO_LAUNCHER_AT` asks Home to open: `setlist=<id>`, with
/// `tab=chart|lyrics|setlist` and `song=N` (its place among the set's
/// songs), comma-separated. Anything else: none.
fn starting_at(asked: &str) -> Option<Where> {
    use launcher_model::navigation::{Place, TabSet};
    let field = |name: &str| asked.split(',').find_map(|part| part.trim().strip_prefix(name)?.strip_prefix('='));
    // Any tab of the pill's sets, by its name ("chart", "ignition"); `set=`
    // says whose when two share one ("fx" is Session's, `set=ignition`
    // Ignition's).
    let sets: Vec<TabSet> = match field("set") {
        Some(set) => [TabSet::Overview, TabSet::Session, TabSet::Signal, TabSet::Ignition].into_iter().filter(|each| each.name().eq_ignore_ascii_case(set)).collect(),
        None => vec![TabSet::Overview, TabSet::Session, TabSet::Signal, TabSet::Ignition],
    };
    // Any tab a setlist has, the More sheet's too (Colour Presets, Cues,
    // Rig): of the set asked when one is.
    let tab = field("tab").and_then(|asked| {
        Opened::Setlist(SetlistId(String::new()))
            .tabs()
            .iter()
            .copied()
            .filter(|tab| tab.set().is_none_or(|set| sets.contains(&set)))
            .find(|tab| tab.name().eq_ignore_ascii_case(asked))
    });
    if asked.split(',').next().is_some_and(|first| first.trim() == "realtime") {
        return Some(Where { tab, ..Where::at(Place::Setlists).push(Opened::Realtime) });
    }
    if let Some(place) = field("place") {
        return launcher_model::navigation::PLACES.iter().copied().find(|each| each.name().eq_ignore_ascii_case(place)).map(Where::at);
    }
    let setlist = field("setlist")?;
    let song = field("song").and_then(|n| n.parse().ok()).unwrap_or(0);
    Some(Where {
        tab,
        song,
        ..Where::at(launcher_model::navigation::Place::Setlists).push(Opened::Setlist(SetlistId(setlist.to_owned())))
    })
}

#[cfg(test)]
mod starting {
    use launcher_model::navigation::{Opened, Tab};
    use setlist::SetlistId;

    #[test]
    fn home_opens_on_the_setlist_tab_and_song_asked() {
        let at = super::starting_at("setlist=abc,tab=chart,song=3").expect("a place");
        assert_eq!(at.top(), Some(&Opened::Setlist(SetlistId("abc".into()))));
        assert_eq!((at.tab(), at.song), (Some(Tab::Chart), 3));
        assert!(super::starting_at("tab=chart").is_none());
    }

    #[test]
    fn home_opens_on_a_tab_from_more_and_on_the_set_asked() {
        let tab = |asked: &str| super::starting_at(asked).and_then(|at| at.tab());
        assert_eq!(tab("setlist=a,tab=colour presets"), Some(Tab::LightColours));
        assert_eq!(tab("setlist=a,tab=cues"), Some(Tab::Cues));
        assert_eq!(tab("setlist=a,tab=rig"), Some(Tab::Rig));
        assert_eq!(tab("setlist=a,tab=fx"), Some(Tab::SessionFx), "FX unasked: Session's");
        assert_eq!(tab("setlist=a,set=ignition,tab=fx"), Some(Tab::LightFx));
        assert_eq!(tab("setlist=a,set=ignition,tab=macros"), Some(Tab::LightMacros));
        assert_eq!(tab("setlist=a,tab=editor"), Some(Tab::Editor));
    }
}

/// The fixture `asked` opens the Rig tab's tester on (`test=<chan>`), if any.
fn test_asked(asked: &str) -> Option<u32> {
    asked.split(',').find_map(|part| part.trim().strip_prefix("test=")).and_then(|chan| chan.trim().parse().ok())
}

/// Fixture `chan` of the rig (the paired venue's, else the session's), read
/// for the tester: none when it isn't there or its type isn't known.
pub fn tested_fixture(screen: &Screen, chan: u32) -> Option<fixture_test::TestedFixture> {
    let project = screen.project.read();
    let rig = show_import::pairing::rig(&project);
    fixture_test::TestedFixture::of(&rig.patch, &rig.fixtures, &rig.show.palettes.palettes, chan)
}

/// Every fixture of the rig that can be tested.
pub fn tested_rig(screen: &Screen) -> Vec<fixture_test::TestedFixture> {
    let project = screen.project.read();
    let rig = show_import::pairing::rig(&project);
    fixture_test::TestedFixture::rig(&rig.patch, &rig.fixtures, &rig.show.palettes.palettes)
}

/// The mode `asked` puts Ignition's first tab in (`ignition=auto`), if any.
fn ignition_asked(asked: &str) -> Option<launcher_model::ignition::Mode> {
    asked.split(',').find_map(|part| part.trim().strip_prefix("ignition=")).and_then(launcher_model::ignition::Mode::named)
}

/// The rig's patch as the Address page shows it: the paired venue's, else
/// the session's own.
fn phone_patch(screen: &Screen) -> launcher_model::address::PhonePatch {
    use launcher_model::address::{PatchedFixture, PhonePatch};
    let project = screen.project.read();
    let venue = show_import::pairing::venue(&project);
    let (patch, library, place) = match &venue {
        Some(venue) => (&venue.patch, &venue.fixtures, venue.name.clone()),
        None => (&project.patch, &project.fixtures, "this session".to_owned()),
    };
    let rig = patch.rig_read(library);
    let mut fixtures: Vec<PatchedFixture> = Vec::new();
    for fixture in rig.fixtures {
        let addresses: Vec<(u16, u16)> = fixture.addresses.iter().map(|address| (address.universe, address.start_channel)).collect();
        // A lamp of a fixture patched lamp by lamp: one row with the
        // fixture's other lamps at its address.
        if fixture.cell.is_some()
            && !addresses.is_empty()
            && let Some(whole) = fixtures.iter_mut().find(|each| each.addresses == addresses && (each.kind == fixture.fixture_type || each.kind.starts_with(&format!("{} ", fixture.fixture_type))))
        {
            whole.lamps.push(fixture.chan);
            whole.name = shared_words(&whole.name, &fixture.name);
            continue;
        }
        fixtures.push(PatchedFixture {
            chan: fixture.chan,
            name: fixture.name,
            kind: if fixture.mode.is_empty() { fixture.fixture_type } else { format!("{} {}", fixture.fixture_type, fixture.mode) },
            footprint: fixture.footprint.unwrap_or(fixture.channels.len() as u16).max(1),
            addresses,
            groups: fixture.groups,
            lamps: Vec::new(),
        });
    }
    PhonePatch { venue: place, fixtures }
}

/// The words two names start with ("Tower 1 Light 1", "Tower 1 Light 2":
/// "Tower 1"); the first when they share none.
fn shared_words(one: &str, other: &str) -> String {
    let shared: Vec<&str> = one.split_whitespace().zip(other.split_whitespace()).take_while(|(a, b)| a == b).map(|(a, _)| a).collect();
    let words = if shared.last().is_some_and(|word| ["Light", "Lamp", "Cell"].contains(word)) { &shared[..shared.len() - 1] } else { &shared[..] };
    if words.is_empty() { one.to_owned() } else { words.join(" ") }
}

/// A press on the Address page, as the engine's patch action (a paired
/// session's goes to its venue's files).
fn address_press(screen: &Screen, press: launcher_model::address::AddressPress) {
    use launcher_model::address::AddressPress;
    use patch::{DmxAddress, PatchAction};
    let (chan, addresses) = match press {
        AddressPress::Set { chan, universe, start } => (chan, vec![DmxAddress { universe, start_channel: start }]),
        AddressPress::Unpatch { chan } => (chan, Vec::new()),
    };
    // A fixture patched lamp by lamp moves every lamp's record together.
    let lamps = phone_patch(screen).fixture(chan).map(|fixture| fixture.lamps.clone()).unwrap_or_default();
    for chan in std::iter::once(chan).chain(lamps) {
        screen.run_action(actions::Action::Patch(PatchAction::SetAddresses { chan, addresses: addresses.clone(), force: true }));
    }
}

/// Whether Ignition's tabs show the visualizer, Home's to keep.
#[derive(Clone, Copy)]
struct Visualizer(Signal<bool>);

/// The open song's desk as the phone shows it: each column with the group
/// it plays on, who has it and its parameters, each colour's swatch.
pub(crate) fn phone_desk(screen: &Screen) -> launcher_model::desk::PhoneDesk {
    desk_of(&screen.project.read(), &screen.desk_live())
}

/// [`phone_desk`] of `project` with `live` what the engine has live on it.
pub(crate) fn desk_of(project: &project::ProjectState, live: &playback::Live) -> launcher_model::desk::PhoneDesk {
    use launcher_model::desk::{DeskColumn, DeskEntry, Family, PhoneDesk, Whose};
    let (desk, palettes) = (&project.show.desk, &project.show.palettes);
    let css = |colour: palette::Colour| {
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        format!("#{:02x}{:02x}{:02x}", byte(colour.red), byte(colour.green), byte(colour.blue))
    };
    // A colour by its name, or by the first word of a hit's ("Blue Full").
    let swatch_of = |name: &str| -> Vec<String> {
        if let Some(palette) = palettes.get(palette::PaletteKind::Colour, name) {
            return match palette.swatch(palettes) {
                palette::Swatch::Colours(colours) => colours.into_iter().map(css).collect(),
                _ => Vec::new(),
            };
        }
        palettes.colour(name).or_else(|| name.split_whitespace().next().and_then(|word| palettes.colour(word))).map(css).into_iter().collect()
    };
    let columns = desk
        .columns
        .iter()
        .map(|column| {
            let state = live.columns.get(&column.id);
            let family = Family::of(&serde_json::to_value(column.family).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default());
            let entries = column
                .entries
                .iter()
                .map(|entry| {
                    let (off, swatch) = match &entry.content {
                        playback::Content::Off => (true, Vec::new()),
                        playback::Content::Palette { palette } if palette.kind == palette::PaletteKind::Colour => (false, swatch_of(&palette.name)),
                        _ if family == Family::Hit => (false, swatch_of(&entry.name)),
                        _ => (false, Vec::new()),
                    };
                    DeskEntry {
                        id: entry.id.0,
                        name: entry.name.clone(),
                        swatch,
                        flash: entry.mode == playback::Mode::Flash,
                        live: state.is_some_and(|s| s.live.contains(&entry.id)),
                        held: state.is_some_and(|s| s.held.contains(&entry.id)),
                        off,
                        effect: match &entry.content {
                            playback::Content::Palette { palette } if palette.kind == palette::PaletteKind::Fx => match palettes.get(palette::PaletteKind::Fx, &palette.name).map(|found| &found.body) {
                                Some(palette::Body::Fx(fx)) => Some(fx.effect.clone()),
                                _ => None,
                            },
                            _ => None,
                        },
                        tags: entry.tags.clone(),
                        level: match &entry.content {
                            playback::Content::Palette { palette } if palette.kind == palette::PaletteKind::Intensity => {
                                match palettes.get(palette::PaletteKind::Intensity, &palette.name).map(|found| found.swatch(palettes)) {
                                    Some(palette::Swatch::Level(level)) => Some(level),
                                    _ => None,
                                }
                            }
                            _ => None,
                        },
                    }
                })
                .collect();
            let params = state.map(|s| s.params).unwrap_or_default();
            let whose = match state.map(|s| &s.owner) {
                None | Some(playback::Owner::Timeline) => Whose::Show,
                Some(playback::Owner::Auto) => Whose::Auto,
                Some(playback::Owner::Hand { by }) => Whose::Hand(by.clone()),
            };
            let made = DeskColumn {
                id: column.id.0,
                name: column.name.clone(),
                family,
                whose,
                locked: state.is_some_and(|s| s.locked),
                active: state.is_some_and(|s| !s.live.is_empty() || !s.held.is_empty()),
                level: params.level,
                rate: params.rate,
                size: params.size,
                phase: params.phase,
                entries,
            };
            // The group by the column's own name ("Tower 1 colour"), which
            // reads better than its target ("Towers + 24 fixtures").
            let group = column.target.as_ref().map(|target| column.name.rsplit_once(' ').map_or_else(|| target_name(target), |(group, _)| group.to_owned()));
            (group, made)
        })
        .collect();
    PhoneDesk::of(columns)
}

/// Who a column plays on, in a word or two.
fn target_name(target: &palette::Target) -> String {
    use palette::Target;
    match target {
        Target::Group(name) | Target::Role(name) | Target::Tag(name) => name.clone(),
        Target::Fixtures(chans) => format!("{} fixtures", chans.len()),
        Target::Union(all) => all.iter().map(target_name).collect::<Vec<_>>().join(" + "),
        Target::Half { of, axis, cmp, .. } => {
            let side = match (axis, cmp) {
                (patch::Axis::X, patch::Cmp::Lt) => "left",
                (patch::Axis::X, _) => "right",
                (_, patch::Cmp::Lt) => "back",
                (_, _) => "front",
            };
            format!("{} {side}", target_name(of))
        }
    }
}

/// A press on the phone's desk, as the engine's action.
pub(crate) fn desk_press(screen: &Screen, press: launcher_model::desk::DeskPress) {
    use launcher_model::desk::{DeskParam, DeskPress};
    use playback::{ColumnId, DeskConvert, EntryId, Param, PlaybackAction};
    let action = match press {
        DeskPress::Select { column, entry } => PlaybackAction::SelectEntry { column: ColumnId(column), entry: EntryId(entry) },
        DeskPress::Flash { column, entry, down } => PlaybackAction::FlashEntry { column: ColumnId(column), entry: EntryId(entry), down },
        DeskPress::Release { column } => PlaybackAction::ReleaseColumn { column: ColumnId(column) },
        DeskPress::Lock { column, on } => PlaybackAction::LockColumn { column: ColumnId(column), on },
        DeskPress::Param { column, param, value } => {
            let param = match param {
                DeskParam::Level => Param::Level,
                DeskParam::Rate => Param::Rate,
                DeskParam::Size => Param::Size,
                DeskParam::Phase => Param::Phase,
                DeskParam::Fade => Param::Fade,
            };
            PlaybackAction::SetColumnParam { column: ColumnId(column), param, value }
        }
        DeskPress::ReleaseAll => PlaybackAction::ReleaseAll,
        DeskPress::MakeDesk => return screen.run_action(actions::Action::DeskConvert(DeskConvert::DeskFromRig)),
        DeskPress::RefreshDesk => return screen.run_action(actions::Action::DeskConvert(DeskConvert::RefreshDesk)),
    };
    let _ = screen.run_playback(action);
}

/// The mode Ignition's first tab is put in when asked, Home's to give.
#[derive(Clone, Copy)]
struct IgnitionStart(Signal<Option<launcher_model::ignition::Mode>>);

/// The song playing to the section before (`by` < 0) or after, as the
/// transport bar's back and forward go (`presses`).
fn step_section(screen: &Screen, by: isize) {
    use crate::presses::{self, Press};
    let project = screen.project.peek();
    let song = presses::Song {
        playing: screen.transport.peek().playing,
        looping: false,
        at: f64::from(*screen.playhead.peek()),
        sections: project.marks.regions(),
        end: project.end(),
    };
    let pressed = if by < 0 { Press::Back } else { Press::Forward };
    if let presses::Does::Transport(action) = presses::press(pressed, &song) {
        screen.run_action(action.into());
    }
}

/// The arrangement's track panel on a phone: the name and the arm,
/// the lanes keep the rest.
const PHONE_TRACK_PANEL: f32 = 150.0;
