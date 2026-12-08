//! Home in the window (#985, the first slice): where Studio opens with no
//! project asked for, the Home screenset ([`HOME`]) and its panel
//! ([`HomePanel`], `home-view`'s page); the places rail down the window's
//! left ([`PlaceRailHere`]); and what a press on them does here: a new
//! empty project in the songs' folder ([`new_project`]: one press or
//! Ctrl+N, no questions), a recent project opened ([`open_project`]), a
//! setlist played from Home ([`play_setlist`]).
//!
//! What Home lists is read when it's shown ([`home`]): the recent
//! projects' file ([`Places::recent_file`], this person's on this device)
//! and the engine's setlists.

use std::path::{Path, PathBuf};

use dioxus::prelude::*;
use home_model::{Does, Home, Recents, RunningOrder, Showing};
use setlist::{EntryId, PerformAction, SetlistId};
use studio_engine::Engine;

use crate::hub::Hub;
use crate::screen::Screen;

/// The Home screenset's name: Home's panel alone, the whole window.
pub const HOME: &str = "Home";

/// The screenset a project opens on from Home.
pub const PROJECT: &str = "Session";

/// The recent projects' file's name, in Studio's data folder.
pub const RECENT_FILE: &str = "recent.json";

/// Where Home finds and puts things on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Places {
    /// Where new projects are made (the config's songs' folder).
    pub songs: PathBuf,
    /// Where the setlists are looked for (said on Home when there are none).
    pub setlists: PathBuf,
    /// The recent projects' file, if there's a data folder to keep it in.
    pub recent_file: Option<PathBuf>,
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

/// What Home lists now.
pub fn home(places: &Places, engine: &Engine) -> Home {
    use setlist::SetlistStore as _;
    Home {
        recent: places.recents().list().to_vec(),
        setlists: engine
            .setlist_store()
            .map(|store| home_model::setlist_cards(&store.setlists()))
            .unwrap_or_default(),
        songs_folder: places.songs.display().to_string(),
        setlists_folder: places.setlists.display().to_string(),
    }
}

/// Setlist `id`'s running order, if it reads.
pub fn running_order(engine: &Engine, id: &SetlistId) -> Option<RunningOrder> {
    use setlist::SetlistStore as _;
    let resolved = engine.setlist_store()?.resolve(id.clone()).ok()?;
    Some(home_model::running_order(&resolved))
}

/// The folder a new project called `wanted` (else "Untitled") takes in
/// `songs`: the first of its name, "<name> 2"… not there yet.
pub fn new_project_folder(songs: &Path, wanted: Option<&str>) -> PathBuf {
    songs.join(home_model::next_free_name(wanted, |name| songs.join(name).exists()))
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
/// The one way Home opens a project: where a loading screen comes in
/// (`rw/loading`), it comes in here.
///
/// # Errors
///
/// The engine couldn't open it (the words).
pub fn open_project(hub: &mut Hub, places: &Places, path: &Path, now_ms: f64) -> Result<(), String> {
    let _span = tracing::info_span!("home.open_project", folder = %path.display()).entered();
    leave_setlist(hub, now_ms);
    hub.engine().open(path).map_err(|why| why.to_string())?;
    hub.follow(now_ms);
    places.note(path, unix_ms());
    Ok(())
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

/// A project opened from Home is a project on its own: the setlist shown
/// (if one is) is closed first, so its bar doesn't stay over a song that
/// isn't in it.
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

/// Do what a press on Home said, in `screen`'s window.
fn act(screen: &Screen, does: Does) {
    let (Some(places), Some(hub)) = (screen.platform.home.clone(), screen.platform.hub.clone()) else {
        return;
    };
    // The press, from Home's button or Ctrl+N to the project open and
    // shown on its screenset (what the next frame draws): its `ms`.
    let span = tracing::info_span!("home.press", does = ?does, ms = tracing::field::Empty).entered();
    let started = std::time::Instant::now();
    let now = (screen.platform.now_ms)();
    let done = match &does {
        Does::NewProject => new_project(&mut hub.borrow_mut(), &places, now).map(|_| ()),
        Does::Open(path) => open_project(&mut hub.borrow_mut(), &places, Path::new(path), now),
        Does::PlaySetlist { setlist, from } => play_setlist(&mut hub.borrow_mut(), setlist.clone(), *from, now),
        Does::Show(_) | Does::Nothing => return,
    };
    match done {
        Ok(()) => screen.run_action(
            workspace::WorkspaceAction::RecallScreenset {
                screenset: workspace::ScreensetRef::Name(PROJECT.into()),
            }
            .into(),
        ),
        Err(why) => {
            let mut refused = screen.refused;
            refused.set(Some(why));
        }
    }
    span.record("ms", started.elapsed().as_secs_f64() * 1e3);
}

/// The Home screenset's panel: [`home_view::HomePage`], read from the disk
/// and the engine as it's shown, each press done here.
#[component]
pub fn HomePanel() -> Element {
    let screen: Screen = use_context();
    let read = {
        let screen = screen.clone();
        move || match (&screen.platform.home, &screen.platform.hub) {
            (Some(places), Some(hub)) => home(places, hub.borrow().engine()),
            _ => Home::default(),
        }
    };
    let mut listed = use_signal(read.clone());
    let mut showing = use_signal(Showing::default);
    let mut order = use_signal(|| None::<RunningOrder>);
    let on_does = move |does: Does| match does {
        Does::Show(page) => {
            let read_order = match (&page, &screen.platform.hub) {
                (Showing::Setlist(id), Some(hub)) => running_order(hub.borrow().engine(), id),
                _ => None,
            };
            order.set(read_order);
            listed.set(read());
            showing.set(page);
        }
        does => act(&screen, does),
    };
    rsx! {
        home_view::HomePage { home: listed, showing, order, on_does }
    }
}

/// The places rail down the window's left, in a window with Home: Home,
/// and the project open (back into it on the screenset it opens on).
#[component]
pub fn PlaceRailHere() -> Element {
    let screen: Screen = use_context();
    let at_home = use_memo({
        let screen = screen.clone();
        move || screen.screenset_read().as_deref() == Some(HOME)
    });
    let project = use_memo({
        let screen = screen.clone();
        move || {
            // Read again whenever the window follows another session: its
            // project changes, or (two empty projects being equal) it's
            // shown on its screenset.
            let _ = screen.project.read();
            let _ = screen.screenset_read();
            let hub = screen.platform.hub.as_ref()?;
            let folder = hub.borrow().session_folder()?;
            folder.file_name().map(|name| name.to_string_lossy().into_owned())
        }
    });
    let home_screen = screen.clone();
    let project_screen = screen.clone();
    rsx! {
        home_view::PlaceRail {
            at_home,
            project,
            on_home: move |()| home_screen.run_action(workspace::WorkspaceAction::RecallScreenset { screenset: workspace::ScreensetRef::Name(HOME.into()) }.into()),
            on_project: move |()| project_screen.run_action(workspace::WorkspaceAction::RecallScreenset { screenset: workspace::ScreensetRef::Name(PROJECT.into()) }.into()),
        }
    }
}

/// Whether a window opens on Home: Studio started with no project, no
/// setlist and no stage desk asked for (Signal Live, several people and a
/// joined window open on their own screensets before this is asked).
pub fn starts_on_home(path: Option<&Path>, setlists: &[String], stage_desk: bool) -> bool {
    path.is_none() && setlists.is_empty() && !stage_desk
}
