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
//! chart and lyrics from its `.session` ([`launcher_home::read_song`], off this thread: [`launcher_home::loader`]), and the presets.

use std::path::{Path, PathBuf};

use dioxus::prelude::*;
use launcher_model::loaded::{Browse, Loaded, Play};
use launcher_model::navigation::{App, More, Opened, Tab, TabSet, Where};
use launcher_model::phone_page::{PhonePage, RigPage, SessionPage};
use launcher_model::{Does, Launcher, RunningOrder, SessionFacts, SongSheet};
use setlist::{EntryId, Hearing, PerformAction, SetlistId};

use crate::hub::Hub;
use crate::screen::Screen;

/// The Home screenset's name: Home's panel alone, the whole window.
pub const LAUNCHER: &str = "Launcher";

/// The screenset a project opens on from Home.
pub const PROJECT: &str = "Session";

use launcher_home::loader::{Arrived, SongLoader};
use launcher_home::new_project_folder;
use launcher_home::{SongRead, home, running_order, session_facts, unix_ms};
use project_import::ImportSource;

/// Where Home finds and puts things on this machine
/// ([`launcher_home::Places`]), and the lock on the folder it opened.
#[derive(Debug)]
pub struct Places {
    /// The folders and the recent projects' file.
    pub home: launcher_home::Places,
    /// The folder Home opened, locked.
    pub locks: FolderLocks,
    /// The song file Studio was started on that's in another song's folder,
    /// for the first window to ask about (`own_song`).
    pub asks: std::cell::RefCell<Option<PathBuf>>,
    /// Where Home opens.
    pub start: Start,
}

/// Where Home opens, as whoever starts it asks.
#[derive(Debug, Clone, Default)]
pub struct Start {
    /// `STUDIO_LAUNCHER_AT`: a page, for a look at it with no one at the
    /// window (`setlist=<id>[,tab=chart|lyrics|setlist][,song=N]`).
    pub at: Option<String>,
    /// `STUDIO_LAUNCHER_FOLLOW`: a file Home goes where it says, each time
    /// it changes (`studio gallery` walks the pages this way): the same
    /// words.
    pub follow: Option<PathBuf>,
}

impl Start {
    pub fn of(env: &dyn Fn(&str) -> Option<String>) -> Start {
        Start {
            at: env("STUDIO_LAUNCHER_AT"),
            follow: env("STUDIO_LAUNCHER_FOLLOW").map(PathBuf::from),
        }
    }

    /// `screen`'s: its Home's, or the program's in a window that has none.
    pub(crate) fn on(screen: &Screen) -> Start {
        screen
            .platform
            .home
            .as_ref()
            .map_or_else(|| Start::of(&|name| std::env::var(name).ok()), |home| home.start.clone())
    }
}

impl Places {
    /// [`launcher_home::Places::of`], nothing locked yet.
    pub fn of(config: &studio_config::Config, data_dir: Option<&Path>, env: &dyn Fn(&str) -> Option<String>) -> Places {
        Places {
            home: launcher_home::Places::of(config, data_dir, env),
            locks: FolderLocks::default(),
            asks: std::cell::RefCell::default(),
            start: Start::of(env),
        }
    }
}

impl std::ops::Deref for Places {
    type Target = launcher_home::Places;
    fn deref(&self) -> &launcher_home::Places {
        &self.home
    }
}

impl Places {
    /// The folder of the song `hub` has open now is the one held: another
    /// was opened or made, not by Home.
    pub(crate) fn holds_the_open_song(&self, hub: &Hub) {
        match hub.engine().session_folder() {
            Some(folder) => {
                if let Err(why) = self.locks.take(&folder) {
                    tracing::warn!(%why, "the song open isn't held");
                }
            }
            None => self.locks.has_no_folder(),
        }
    }

    /// The song in `folder` is open: its folder is the one held, and it's
    /// noted in the recent projects, which nothing waits for.
    fn is_open(&self, folder: PathBuf) {
        self.locks.is_open(&folder);
        let (home, at) = (self.home.clone(), unix_ms());
        self.locks.locks().noting.run(move || home.note(&folder, at));
    }
}

/// The lock on the session folder that's open (`.lock`): the one Studio
/// started on, then the one Home opened last, naming this Studio's relay, so another Studio
/// started on the folder joins this one instead of opening it twice.
///
/// A handle: the engine holds one too, for the folder it gives a song that
/// had none as it's recorded into.
#[derive(Clone, Default)]
pub struct FolderLocks(std::sync::Arc<std::sync::Mutex<Locks>>);

#[derive(Default)]
struct Locks {
    /// The relay this Studio shares its session on: what a lock names.
    /// None: nothing shared, nothing locked (a test's hub).
    socket: Option<PathBuf>,
    held: Option<Held>,
    /// The folder of a song that's opening, while the one held is still the
    /// open song's.
    coming: Option<Held>,
    /// The folder a Session without a window is letting go of for this one.
    let_go_for_us: Option<PathBuf>,
    letting_go: Behind,
    noting: Behind,
}

type Held = (PathBuf, studio_assembly::FolderLock);

/// What's left to do on the disk that no opening waits for (on a busy drive
/// any of it takes seconds): one after another, on threads of their own.
#[derive(Default)]
struct Behind(Option<std::thread::JoinHandle<()>>);

impl Behind {
    fn run(&mut self, work: impl FnOnce() + Send + 'static) {
        let before = std::mem::take(self);
        let work = move || {
            before.wait();
            work();
        };
        match std::thread::Builder::new().name("behind".into()).spawn(work) {
            Ok(thread) => self.0 = Some(thread),
            Err(why) => tracing::warn!(%why, "no thread for what's left to do on the disk"),
        }
    }

    fn wait(self) {
        if let Some(thread) = self.0 {
            let _ = thread.join();
        }
    }
}

impl std::fmt::Debug for FolderLocks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let locks = self.locks();
        f.debug_struct("FolderLocks")
            .field("socket", &locks.socket)
            .field("held", &locks.held.as_ref().map(|(folder, _)| folder))
            .finish()
    }
}

impl FolderLocks {
    fn locks(&self) -> std::sync::MutexGuard<'_, Locks> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Locks from now on name `socket`, the relay the session is shared on.
    pub fn share_on(&self, socket: PathBuf) {
        self.locks().socket = Some(socket);
    }

    /// The song Studio started on, with the `lock` its launch took.
    pub(crate) fn start_with(&self, folder: &Path, lock: studio_assembly::FolderLock) {
        self.locks().held = Some((folder.to_path_buf(), lock));
    }

    /// Studio begins to close: nobody joins it any more, and one started on
    /// the song meanwhile waits for it to be let go of.
    pub(crate) fn closing(&self) {
        if let Some((_, lock)) = &self.locks().held {
            lock.closing();
        }
    }

    /// The local relay has stopped. No folder can be claimed until the next share.
    pub(crate) fn let_go(&self) {
        let mut locks = self.locks();
        (locks.held, locks.coming, locks.socket) = (None, None, None);
        drop(locks);
        self.settle();
    }

    /// Wait for what's still to be done on the disk.
    pub fn settle(&self) {
        let mut locks = self.locks();
        let left = [std::mem::take(&mut locks.letting_go), std::mem::take(&mut locks.noting)];
        drop(locks);
        left.into_iter().for_each(Behind::wait);
    }

    /// The folder Home holds the lock on, if one.
    pub fn held(&self) -> Option<PathBuf> {
        self.locks().held.as_ref().map(|(folder, _)| folder.clone())
    }

    /// Lock `folder` before it's opened: the folder held before is let go.
    ///
    /// # Errors
    ///
    /// Another Studio on this machine has it open (the words, its process),
    /// or the lock can't be written.
    pub fn take(&self, folder: &Path) -> Result<(), String> {
        self.claim(folder)?;
        self.is_open(folder);
        Ok(())
    }

    /// `open` the song in `folder`, locked first. Until
    /// [`is_open`](Self::is_open) the song open before has its folder's lock
    /// too, and keeps it if this one doesn't open.
    ///
    /// # Errors
    ///
    /// As [`take`](Self::take)'s, and `open`'s.
    pub(crate) fn opening<T>(&self, folder: &Path, open: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        self.claim(folder)?;
        let opened = open();
        if opened.is_err() {
            let coming = self.locks().coming.take();
            drop(coming);
        }
        opened
    }

    /// The song in `folder` is the one open: the one before lets go of its.
    pub(crate) fn is_open(&self, folder: &Path) {
        let mut locks = self.locks();
        if let Some(coming) = locks.coming.take_if(|(coming, _)| coming == folder)
            && let Some(before) = locks.held.replace(coming)
        {
            locks.letting_go.run(move || drop(before));
        }
    }

    /// The song open has no folder: the one before lets go of its.
    fn has_no_folder(&self) {
        let mut locks = self.locks();
        if let Some(before) = locks.held.take() {
            locks.letting_go.run(move || drop(before));
        }
    }

    fn claim(&self, folder: &Path) -> Result<(), String> {
        let mut locks = self.locks();
        let Some(socket) = locks.socket.clone() else {
            return Ok(());
        };
        if locks.held.as_ref().is_some_and(|(held, _)| held == folder) {
            return Ok(());
        }
        // The relay may still be starting. A second spelling of our own
        // folder must not depend on a live socket to identify its owner.
        let held = locks.held.as_ref().map(|(path, _)| path.clone());
        if let Some(held) = held {
            drop(locks);
            let same = held
                .canonicalize()
                .is_ok_and(|path| folder.canonicalize().is_ok_and(|other| path == other));
            locks = self.locks();
            if same && locks.held.as_ref().is_some_and(|(current, _)| *current == held) {
                return Ok(());
            }
        }
        // It may be this folder that's being let go of.
        let left = (
            locks.coming.take(),
            std::mem::take(&mut locks.letting_go),
            locks.let_go_for_us.take(),
        );
        // The window asks which folder is held meanwhile.
        drop(locks);
        drop(left.0);
        left.1.wait();
        if left.2.as_deref() == Some(folder) {
            crate::machines::until_let_go(folder);
        }
        launcher_home::drive::make(folder)?;
        match studio_assembly::claim_folder(folder, &socket).map_err(|why| format!("{}: {why}", folder.display()))? {
            studio_assembly::FolderClaim::Host(lock) => {
                if let Some(dead) = &lock.took_over {
                    tracing::info!(folder = %folder.display(), pid = dead.pid, "took the folder over from a Studio that had stopped");
                }
                self.locks().coming = Some((folder.to_path_buf(), lock));
                Ok(())
            }
            // The song open, by another path to its folder.
            studio_assembly::FolderClaim::Join(host) if host.socket == socket => Ok(()),
            studio_assembly::FolderClaim::Join(host) => Err(is_elsewhere(folder, &host)),
        }
    }

    /// Refused when another Studio on this machine has `folder` open: known
    /// before anything here is left for it.
    fn not_elsewhere(&self, folder: &Path) -> Result<(), String> {
        let Some(ours) = self.locks().socket.clone() else { return Ok(()) };
        match studio_assembly::folder_host(folder) {
            // One without a window lets go of it for this one.
            Some(host) if host.socket != ours => match crate::machines::lets_go(folder) {
                Some(true) => {
                    self.locks().let_go_for_us = Some(folder.to_path_buf());
                    Ok(())
                }
                Some(false) => Err(format!(
                    "{} is playing or recording for one of your other devices: stop it there first",
                    studio_engine::song_name(folder)
                )),
                None => Err(is_elsewhere(folder, &host)),
            },
            _ => Ok(()),
        }
    }
}

fn is_elsewhere(folder: &Path, host: &studio_assembly::FolderHost) -> String {
    format!(
        "{} is open in another Studio (process {}): open it there, or start Studio on it to join",
        folder.display(),
        host.pid
    )
}

/// Ignition's tabs for a song of a set: the page, with where the playback
/// is and what its presses ask done (a show loaded into the open song, the
/// playback taken to a cue). Under [`crate::lights_busk::use_ignition`]'s
/// contexts, as the launcher gives them.
#[component]
pub fn IgnitionHere(
    tab: Tab,
    shows: launcher_model::ignition::Shows,
    feed: Element,
    #[props(default)] venue: Option<String>,
    /// A laptop's window: the stage and the song's arrangement on the right.
    #[props(default)]
    wide: bool,
    /// What a laptop shows where the arrangement is when no set is loaded
    /// (Realtime: [`launcher_view::NoSetPanel`]); none: the arrangement.
    #[props(default)]
    no_set: Option<Element>,
    /// A song open with no set: its name.
    #[props(default)]
    own_song: Option<String>,
) -> Element {
    use ignition_pages::pages::Pages;
    use launcher_model::ignition::{Ask, IN_THE_SONG};
    let screen: Screen = use_context();
    let start = try_use_context::<IgnitionStart>().and_then(|IgnitionStart(start)| start());
    let visualizer = try_use_context::<Visualizer>().map(|Visualizer(shown)| shown);
    // The show's desk, live: made once per change of the show or of what's
    // live on it (`lights_busk::use_desk`), never here; a press reads
    // what's live again at once.
    let crate::lights_busk::ShownDesk(shown_desk) = use_context();
    let crate::lights_busk::DeskLive(live) = use_context();
    #[cfg(feature = "phone")]
    let link = try_use_context::<crate::phone::link::LightsLink>();
    // The linked machine's desk while a phone drives one, else this app's.
    #[cfg(feature = "phone")]
    let theirs = link.as_ref().map(|link| (link.linked, link.desk));
    #[cfg(not(feature = "phone"))]
    let theirs: Option<(Signal<bool>, Signal<Option<launcher_model::desk::PhoneDesk>>)> = None;
    let desk = use_memo(move || match theirs {
        Some((linked, desk)) if linked() => desk().unwrap_or_default(),
        _ => shown_desk().unwrap_or_default(),
    });
    let desk: ReadSignal<launcher_model::desk::PhoneDesk> = desk.into();
    let (output, wire) = crate::ignition_window::use_output(&screen);
    crate::ignition_window::use_strobe_note(&screen);
    let turning = screen.clone();
    let on_output = move |()| crate::ignition_window::turn_output(&turning, output);
    let (transport, playhead) = (screen.transport, screen.playhead);
    let playing = use_memo(move || transport.read().playing);
    let at = use_memo(move || f64::from(playhead()));
    let progress = rsx! { crate::screen::SongProgress {} };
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
    let tested = (tab == Tab::Rig)
        .then_some(testing)
        .flatten()
        .and_then(|chan| tested_fixture(&screen, chan));
    let testing_screen = screen.clone();
    let on_test = move |press: playback::PlaybackAction| testing_screen.run_action(actions::Action::Playback(press));
    // Ignition's live pages: the busk's drives and the pages' asks.
    let busk = use_context::<launcher_view::BuskShared>().0;
    let open = try_use_context::<crate::lights_busk::OpenTab>().map(|crate::lights_busk::OpenTab(open)| open);
    let lighting = screen.clone();
    let on_light = move |asked: launcher_model::live_fx::LightAsk| {
        crate::lights_busk::ask(&lighting, busk, open, asked);
        crate::lights_busk::refresh_live(&lighting, live);
    };
    // No hold at launch, whatever the busk says: the show is seen.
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
            // Never a hold at launch: the show is what the lights show
            // (over_show off) until someone presses one. A hold laid here
            // with an empty desk left the room dark (26.12.14).
            let _ = (&screen, loaded);
            let mut busk = busk;
            if busk.peek().hold.is_some() {
                busk.write().hold = None;
            }
        });
    }
    let asking = screen.clone();
    let on_ask = move |ask: Ask| match ask {
        // The song's own lighting is loaded already.
        Ask::Load(name) if name == IN_THE_SONG => {}
        Ask::Load(name) => asking.run_action(actions::Action::ProjectFile(project_file::ProjectFileAction::ChooseLightShow {
            name: Some(name),
        })),
        Ask::Cue(seconds) => asking.run_action(actions::Action::Transport(transport::TransportAction::Seek {
            seconds: seconds.max(0.0),
        })),
        Ask::Manual(on) => {
            let _ = asking.run_playback(playback::PlaybackAction::SetManual { on });
        }
    };
    // A phone linked to a lights machine drives that machine's Ignition:
    // its busk and desk shown, every press and ask sent there
    // (`phone::link`); else the phone's own, the Console's chip opening
    // the connect sheet.
    #[cfg(feature = "phone")]
    if let Some(link) = link {
        let sheet = (link.sheet)().then(|| rsx! { crate::phone::link::ConnectSheet {} });
        if (link.linked)() {
            let asking = link.clone();
            let on_light = move |asked: launcher_model::live_fx::LightAsk| asking.ask(asked);
            return rsx! {
                crate::phone::link::Remote {
                    Pages { tab, shows, at, on_ask, on_light, start, visualizer, desk: Some(desk), on_desk, patch, on_address, tested, on_test, feed, venue, wire: Some(wire.into()), output: output(), on_output, playing: playing(), progress }
                }
                {sheet}
            };
        }
        return rsx! {
            crate::phone::link::Local {
                Pages { tab, shows, at, on_ask, on_light, start, visualizer, desk: Some(desk), on_desk, patch, on_address, tested, on_test, feed, venue, wire: Some(wire.into()), output: output(), on_output, playing: playing(), progress }
            }
            {sheet}
        };
    }
    let settings = crate::screen::use_open_settings_on(&screen);
    let on_settings = move |()| settings.call(None);
    let played = screen.clone();
    let on_play = move |()| {
        use song_arrangement::Ask;
        let ask = if *playing.peek() { Ask::Pause } else { Ask::Play };
        for action in crate::ignition_arrangement::transport_of(ask) {
            played.run_action(action.into());
        }
    };
    let arrangement = wide.then(|| no_set.unwrap_or_else(|| rsx! { crate::ignition_arrangement::IgnitionArrangement {} }));
    rsx! {
        Pages { tab, shows, at, on_ask, on_light, start, visualizer, desk: Some(desk), on_desk, patch, on_address, tested, on_test, feed, venue, wire: Some(wire.into()), arrangement, output: output(), on_output, on_settings, playing: playing(), progress, own_song, on_play }
    }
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
    launcher_home::drive::make(&places.songs)?;
    new_project_in(hub, places, new_project_folder(&places.songs, None), now_ms)
}

/// [`new_project`] in the new `folder`, wherever that is.
///
/// # Errors
///
/// As [`new_project`]'s.
pub(crate) fn new_project_in(hub: &mut Hub, places: &Places, folder: PathBuf, now_ms: f64) -> Result<PathBuf, String> {
    let span = tracing::info_span!("home.new_project", folder = tracing::field::Empty, ms = tracing::field::Empty).entered();
    let started = std::time::Instant::now();
    crate::machines::back_first(hub, places, now_ms)?;
    leave_setlist(hub, now_ms);
    tracing::info_span!("home.new_session").in_scope(|| {
        places
            .locks
            .opening(&folder, || hub.engine().new_session(&folder).map_err(|why| why.to_string()))
    })?;
    tracing::info_span!("home.follow").in_scope(|| hub.follow(now_ms));
    places.is_open(folder.clone());
    span.record("folder", tracing::field::display(folder.display()));
    span.record("ms", started.elapsed().as_secs_f64() * 1e3);
    Ok(folder)
}

/// An edited song with no folder of its own being saved in one.
#[derive(Debug)]
pub struct Keeping {
    /// The document it is.
    pub document: u64,
    /// Where; the same again if it fails.
    pub folder: PathBuf,
    done: std::sync::mpsc::Receiver<Result<Option<PathBuf>, String>>,
}

impl Keeping {
    /// Where it's kept from now on, or why it isn't, once it's over; no
    /// folder when another song was opened before it began.
    pub fn over(&self) -> Option<Result<Option<PathBuf>, String>> {
        use std::sync::mpsc::TryRecvError;
        match self.done.try_recv() {
            Ok(over) => Some(over),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("saving it stopped halfway".into())),
        }
    }
}

/// Save `document`, the song open, in `folder`, a song of its own from then on: one that
/// was only in memory (a REAPER project imported) and has been edited.
/// Locked first, then saved apart from the window's frames.
///
/// # Errors
///
/// The folder can't be made or locked, or there's no thread to save on.
pub fn keep_untitled(
    engine: &std::sync::Arc<studio_engine::Engine>,
    places: &Places,
    document: u64,
    folder: PathBuf,
) -> Result<Keeping, String> {
    launcher_home::drive::make(&places.songs)?;
    places.locks.take(&folder)?;
    let (told, done) = std::sync::mpsc::channel();
    let (engine, to) = (engine.clone(), folder.clone());
    std::thread::Builder::new()
        .name("keeping a song".into())
        .spawn(move || {
            // The window may be gone by now: nobody to tell is fine.
            let _ = told.send(engine.keep_untitled_of(document, &to).map_err(|why| why.to_string()));
        })
        .map_err(|why| why.to_string())?;
    Ok(Keeping { document, folder, done })
}

/// Open a session folder or import another program's project, every window following.
/// Only session folders belong in the recent list.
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
    let is_file = |ending: &str| !path.is_dir() && path.extension().is_some_and(|e| e.eq_ignore_ascii_case(ending));
    let import = ImportSource::of(path).is_some_and(|source| source.is_folder() || !path.is_dir());
    // A text that isn't its folder's song is refused before the open one is left.
    studio_engine::refuse_in_another_songs_folder(path).map_err(|why| why.to_string())?;
    // Held and kept in the recent list by its folder, opened by the file picked.
    let folder = path.parent().filter(|_| is_file("session")).unwrap_or(path).to_path_buf();
    crate::machines::back_first(hub, places, now_ms)?;
    if !import {
        places.locks.not_elsewhere(&folder)?;
    }
    leave_setlist(hub, now_ms);
    let name = studio_engine::song_name(path);
    let locked = (!import).then(|| (places.locks.clone(), folder.clone()));
    let places = places.clone();
    hub.open_song(
        &name,
        if import {
            loading::Opening::Import
        } else {
            loading::Opening::Session
        },
        path.to_path_buf(),
        locked,
        Box::new(move |hub, now_ms| {
            hub.follow(now_ms);
            if import {
                // An import has no session folder until its first save.
                places.locks.has_no_folder();
            } else {
                // Where it was in the Session that has just let go of it.
                if let Some(seconds) = crate::machines::left_at(&folder, false)
                    && let Err(why) =
                        transport::Transport::execute(&*hub.engine().transport, transport::TransportAction::SeekNow { seconds })
                {
                    tracing::debug!(%why, "the song isn't where it was left");
                }
                places.is_open(folder);
            }
            Ok(())
        }),
    )
}

/// Open the song file `text`, in another song's folder, as a song of its
/// own: a copy in a new folder beside that one, its media where it is.
///
/// # Errors
///
/// As [`open_project`]'s.
fn open_as_its_own_song(hub: &mut Hub, places: &std::rc::Rc<Places>, text: &Path, now_ms: f64) -> Result<(), String> {
    let _span = tracing::info_span!("home.open_as_its_own_song", file = %text.display()).entered();
    crate::machines::back_first(hub, places, now_ms)?;
    let folder = studio_engine::folder_for(text);
    leave_setlist(hub, now_ms);
    let (picked, to, locks, places) = (text.to_path_buf(), folder.clone(), places.locks.clone(), places.clone());
    hub.open_apart(
        &studio_engine::song_name(text),
        loading::Opening::Session,
        move |engine| {
            locks.opening(&to, || {
                engine.open_as_its_own_song(&picked, &to).map(drop).map_err(|why| why.to_string())
            })
        },
        Box::new(move |hub, now_ms| {
            hub.follow(now_ms);
            places.is_open(folder);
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
pub(crate) fn leave_setlist(hub: &mut Hub, now_ms: f64) {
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

/// A new project in the new `folder`, where the songs' folder had no room.
pub(crate) fn press_new_in(screen: &Screen, folder: &Path) {
    let (Some(places), Some(hub)) = (screen.platform.home.clone(), screen.platform.hub.clone()) else {
        return;
    };
    let now = (screen.platform.now_ms)();
    let made = new_project_in(&mut hub.borrow_mut(), &places, folder.to_path_buf(), now);
    match made {
        Ok(_) => recall(screen, PROJECT),
        Err(why) => {
            let mut refused = screen.refused;
            refused.set(Some(why));
        }
    }
}

/// The example song made in the songs' folder and opened.
pub(crate) fn press_example(screen: &Screen) {
    let (Some(places), Some(hub)) = (screen.platform.home.clone(), screen.platform.hub.clone()) else {
        return;
    };
    let now = (screen.platform.now_ms)();
    let made = example(&mut hub.borrow_mut(), &places, now);
    shown_or_refused(screen, made, PROJECT);
}

/// [`press_example`]'s song, in `hub`.
pub(crate) fn example(hub: &mut Hub, places: &Places, now_ms: f64) -> Result<(), String> {
    launcher_home::drive::make(&places.songs)?;
    let folder = new_project_in(hub, places, new_project_folder(&places.songs, Some(example_song::NAME)), now_ms)?;
    crate::start_here::fill_example(hub.engine(), &folder)?;
    hub.follow(now_ms);
    Ok(())
}

/// The session folder `path` opened, from a window's Open list.
pub fn press_open(screen: &Screen, path: &str) {
    act(screen, Does::Open(path.to_owned()));
}

/// The song file at `path`, in another song's folder, opened as its own.
pub(crate) fn press_open_as_its_own_song(screen: &Screen, path: &Path) {
    let (Some(places), Some(hub)) = (screen.platform.home.clone(), screen.platform.hub.clone()) else {
        return;
    };
    let opened = open_as_its_own_song(&mut hub.borrow_mut(), &places, path, (screen.platform.now_ms)());
    shown_or_refused(screen, opened, PROJECT);
}

/// What a press did shown on its screenset, or why it couldn't.
fn shown_or_refused(screen: &Screen, done: Result<(), String>, on: &'static str) {
    match done {
        Ok(()) => recall(screen, on),
        Err(why) => {
            let mut refused = screen.refused;
            refused.set(Some(why));
        }
    }
}

/// The sessions a window's Open list offers: the recent ones still here,
/// the latest first, each its title and folder. None without Home.
pub fn recent_sessions(screen: &Screen) -> Vec<(String, String)> {
    screen
        .platform
        .home
        .as_ref()
        .map(|places| {
            places
                .recents()
                .list()
                .iter()
                .map(|recent| (recent.title.clone(), recent.path.clone()))
                .collect()
        })
        .unwrap_or_default()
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

pub(crate) fn recall(screen: &Screen, name: &str) {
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
    if let Does::Open(path) = &does
        && hub.borrow().session_folder().as_deref() == Some(Path::new(path))
    {
        shown_or_refused(screen, Ok(()), PROJECT);
        return;
    }
    // Another song's folder around it: which is wanted, before anything is left.
    if let Does::Open(path) = &does
        && let Some(asked) = crate::own_song::asked(Path::new(path))
    {
        let mut asking = screen.status.own_song;
        asking.set(Some(asked));
        return;
    }
    // No room for it in the songs' folder (its drive away): asked where.
    if matches!(does, Does::NewProject) && crate::songs_drive::asks(screen, &places) {
        return;
    }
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
            let opened =
                crate::machines::back_first(&mut hub, &places, now).and_then(|()| play_setlist(&mut hub, setlist.clone(), *from, now));
            // Open: every track heard, as made (listening heard its references).
            let heard = match (opened, full) {
                (Ok(()), true) => hub.perform(PerformAction::Hear { by: Hearing::Stems }, now),
                (opened, _) => opened,
            };
            (heard, screenset_of(*on))
        }
        Does::Project => (Ok(()), PROJECT),
        // No pages for these yet: said, not done.
        Does::LightingSettings => (
            Err("Not yet: Lighting settings (venue and rig, outputs, safety, the library)".to_owned()),
            PROJECT,
        ),
        Does::AddPeople => (Err("Not yet: adding people to a set's team".to_owned()), PROJECT),
        Does::Go(_) | Does::OpenSong { .. } | Does::Listen { .. } | Does::Guide | Does::Section(_) | Does::StepSong(_) | Does::Nothing => {
            return;
        }
    };
    shown_or_refused(screen, done, on);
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

/// Return the transport to this device before loading a song from a local set.
pub(crate) fn local_song(screen: &Screen, hub: &mut Hub, setlist: &SetlistId, now: f64) -> bool {
    if setlist.0 == elsewhere_view::SET {
        return false;
    }
    if let Some(places) = screen.platform.home.as_ref()
        && let Err(why) = crate::machines::back_first(hub, places, now)
    {
        let mut refused = screen.refused;
        refused.set(Some(why));
        return false;
    }
    true
}

/// Song `entry` of setlist `setlist` come to on Home. `opens`: in the app's
/// own view, so it's opened, unless something plays
/// ([`launcher_model::loaded::open`]). Else looked at on the chart and
/// lyrics: browsing, so the loaded set is never replaced
/// ([`launcher_model::loaded::browse`]). Nothing loaded: the set opened on
/// it (heard by its references, unless it's heard so already); the loaded
/// set, stopped: gone to it; else read from its file.
fn load_for_home(screen: &Screen, setlist: &SetlistId, entry: EntryId, opens: bool) {
    let Some(hub) = screen.platform.hub.clone() else { return };
    let now = (screen.platform.now_ms)();
    let mut hub = hub.borrow_mut();
    if !local_song(screen, &mut hub, setlist, now) {
        return;
    }
    let loaded = loaded_now(screen, &hub);
    let to = if opens {
        launcher_model::loaded::open(&loaded, screen.transport.peek().playing, setlist, entry)
    } else {
        launcher_model::loaded::browse(&loaded, setlist, entry)
    };
    if let Err(why) = come_to_song(&mut hub, to, setlist, now) {
        let mut refused = screen.refused;
        refused.set(Some(why));
    }
}

/// [`load_for_home`]'s engine side: `to` what the rule says to do.
///
/// # Errors
///
/// The performer's refusal (the words).
pub fn come_to_song(hub: &mut Hub, to: Browse, setlist: &SetlistId, now_ms: f64) -> Result<(), String> {
    match to {
        Browse::Read | Browse::Live => Ok(()),
        Browse::GoTo(entry) => hub
            .perform_apart(PerformAction::GoToSong { entry }, now_ms)
            .map_err(|why| why.to_string()),
        Browse::Open(entry) => {
            // The clock Realtime's effects ran on: the set waits for Play.
            let clock = &hub.engine().transport;
            if transport::Transport::state(&**clock).playing {
                transport::Transport::execute(&**clock, transport::TransportAction::Stop).map_err(|why| why.to_string())?;
            }
            if crate::launch::product() == crate::launch::Product::Session {
                return open_as_it_says(hub, setlist, entry, now_ms);
            }
            open_heard_by_references(hub, setlist, Some(entry), now_ms, Box::new(|_, _| Ok(())))
        }
    }
}

/// What a play press on `setlist` from `from` does first, `loaded` what's
/// loaded now ([`launcher_model::loaded::play`]): `true` when it moves
/// (opens the set, replacing the loaded one, or goes to the song), apart
/// from the window's frames, `after` once it's there.
///
/// # Errors
///
/// The performer's refusal (the words).
pub fn play_from(
    hub: &mut Hub,
    loaded: &Loaded,
    setlist: &SetlistId,
    from: Option<EntryId>,
    now_ms: f64,
    after: crate::opening::Then,
) -> Result<bool, String> {
    match from.map(|entry| launcher_model::loaded::play(loaded, setlist, entry)) {
        Some(Play::Here) => Ok(false),
        None if loaded.setlist() == Some(setlist) => Ok(false),
        Some(Play::GoTo(entry)) => hub
            .perform_apart_then(PerformAction::GoToSong { entry }, now_ms, after)
            .map(|()| true)
            .map_err(|why| why.to_string()),
        Some(Play::Open(_)) | None => open_heard_by_references(hub, setlist, from, now_ms, after).map(|()| true),
    }
}

/// Setlist `setlist` opened on `entry` to be performed: heard as it says,
/// whatever was listened to before.
///
/// # Errors
///
/// The performer's refusal (the words).
pub fn open_as_it_says(hub: &mut Hub, setlist: &SetlistId, entry: EntryId, now_ms: f64) -> Result<(), String> {
    // Not when it's how every set is heard here (`--reference`).
    if std::mem::take(&mut hub.listening) {
        hub.engine().hear_next(Hearing::Stems);
    }
    let opened = setlist.clone();
    hub.perform_apart_then(
        PerformAction::OpenSetlist {
            setlist: setlist.clone(),
            from: Some(entry),
        },
        now_ms,
        Box::new(move |_, _| {
            crate::launch::last_set::remember(&opened.0);
            Ok(())
        }),
    )
    .map_err(|why| why.to_string())
}

/// Setlist `setlist` opened from `from`, heard by its references (unless
/// it's heard so already): what replaces the loaded set. The engine opens
/// it apart from the window's frames (a set of 18 songs held them 3.5 s),
/// `after` once it's open.
fn open_heard_by_references(
    hub: &mut Hub,
    setlist: &SetlistId,
    from: Option<EntryId>,
    now: f64,
    after: crate::opening::Then,
) -> Result<(), String> {
    let _span = tracing::info_span!("home.load_set", setlist = %setlist.0).entered();
    // Not kept by the set open now: it's played as it was next time.
    if !hub.engine().hearing().is_reference() {
        hub.engine().hear_next(Hearing::Reference);
        hub.listening = true;
    }
    let opened = setlist.clone();
    let then: crate::opening::Then = Box::new(move |hub, now_ms| {
        // Ignition's next plain start opens this one (`launch::last_set`).
        crate::launch::last_set::remember(&opened.0);
        after(hub, now_ms)
    });
    hub.perform_apart_then(
        PerformAction::OpenSetlist {
            setlist: setlist.clone(),
            from,
        },
        now,
        then,
    )
    .map_err(|why| why.to_string())
}

/// The set loaded played from where it is, heard by its references.
fn play_heard(hub: &mut Hub, now_ms: f64) -> Result<(), String> {
    hear_references(hub, now_ms)?;
    hub.perform(PerformAction::PlaySetlist, now_ms)
}

/// The set loaded heard by its references, unless it's heard so already.
fn hear_references(hub: &mut Hub, now_ms: f64) -> Result<(), String> {
    if hub.engine().hearing().is_reference() {
        Ok(())
    } else {
        hub.listening = true;
        hub.perform(PerformAction::Hear { by: Hearing::Reference }, now_ms)
    }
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
        if !local_song(screen, &mut hub, setlist, now) {
            return;
        }
        let loaded = loaded_now(screen, &hub);
        play_from(&mut hub, &loaded, setlist, from, now, Box::new(play_heard))
    };
    let done = match first {
        // On its way there: played once it's open.
        Ok(true) => Ok(true),
        Ok(false) => {
            let same = from.is_none() || screen.set.peek().current == from;
            let resume = same && (screen.playhead)() > 0.05;
            let mut hub = hub.borrow_mut();
            if same && (playing || resume) {
                hear_references(&mut hub, now).map(|()| false)
            } else {
                play_heard(&mut hub, now).map(|()| true)
            }
        }
        Err(why) => Err(why),
    };
    match done {
        Ok(true) => {}
        // Pause, or on again from where it was.
        Ok(false) => screen.run_action(
            if playing {
                transport::TransportAction::Stop
            } else {
                transport::TransportAction::Play
            }
            .into(),
        ),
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
    let by = if hub.engine().hearing().guide() {
        Hearing::Reference
    } else {
        Hearing::ReferenceWithGuide
    };
    if let Err(why) = hub.engine().hear(by) {
        let mut refused = screen.refused;
        refused.set(Some(why.to_string()));
    }
}

/// The project open in the window, as its tab names it.
fn project_name(screen: &Screen) -> Option<String> {
    let hub = screen.platform.hub.as_ref()?;
    hub.borrow().session_folder()?;
    screen.song_name.read().clone()
}

/// The phone starts at Home. Desktop Session uses the setlist editor from its + menu.
pub(crate) fn first_page(app: App) -> Where {
    use launcher_model::navigation::Place;
    if app == App::Session && !cfg!(feature = "phone") {
        Where::at(Place::Setlists).within(app)
    } else {
        Where::default().within(app)
    }
}

/// The Home screenset's panel: [`launcher_view::LauncherPage`], read from the
/// files as each page is opened, each press done here.
#[component]
pub fn LauncherPanel() -> Element {
    let screen: Screen = use_context();
    // The rail beside Home in a session's window takes its width.
    let rail = if screen.platform.home.is_some() {
        0.0
    } else {
        launcher_view::RAIL_WIDTH
    };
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
                ..{
                    let hub = hub.borrow();
                    let store = hub.engine().setlist_store();
                    home(
                        &launcher_home::files::Disk,
                        places,
                        store.as_deref(),
                        &hub.engine().presets(),
                        project_name(&screen),
                    )
                }
            },
            _ => Launcher::default(),
        }
    };
    use launcher_view::folders::{Change, Editor, FolderList};
    let folders = use_signal(FolderList::default);
    let local = screen.platform.clone();
    let read = move || {
        let mut home = read();
        if let (Some(places), Some(hub)) = (&local.home, &local.hub) {
            let active = hub.borrow().session_folder();
            let report = places.group_sessions(&mut home.sessions, &home.recent, active.as_deref());
            let mut list = folders;
            list.set(FolderList {
                members: report.members,
                problems: report.problems,
                unavailable: report.unavailable,
            });
        }
        for card in &mut home.sessions {
            if let Some((song, revision)) = crate::machines::songs::identity(std::path::Path::new(&card.path)) {
                card.song_id = Some(song.id.0);
                card.revision = revision;
            }
        }
        home
    };
    let mut listed = use_signal(read.clone());
    let edit = {
        let places = screen.platform.home.clone();
        let refresh = read.clone();
        use_callback(move |change| {
            let places = places.as_ref().ok_or_else(|| "No local library".to_owned())?;
            match change {
                Change::Add(name, paths) => places.add_sessions(&name, &paths)?,
                Change::Remove(name, path) => places.remove_session(&name, &path)?,
                Change::Refresh => {}
            }
            listed.set(refresh());
            Ok(())
        })
    };
    use_context_provider(|| Editor { list: folders, edit });
    let listing = read.clone();
    // The songs come and go with the drive they're on.
    let songs_away = crate::songs_drive::use_away(screen.platform.home.as_ref().map(|places| places.songs.clone()));
    let mut was_away = use_signal(|| songs_away.peek().clone());
    {
        let listing = listing.clone();
        use_effect(move || {
            let now = songs_away();
            if *was_away.peek() != now {
                was_away.set(now);
                listed.set(listing());
            }
        });
    }
    // In this process's app (Ignition: the Overview and the lights' sets
    // alone), kept on every move (`go`).
    // As the app has it from the first frame: Ignition on its lighting view.
    let mut at = use_signal(|| first_page(crate::launch::app()));
    let mut order = use_signal(|| None::<RunningOrder>);
    let mut session = use_signal(|| None::<SessionFacts>);
    let mut song = use_signal(|| None::<SongSheet>);
    let mut chart = use_signal(|| None::<SongRead>);
    // The mode Ignition's first tab is put in when asked (a gallery's page).
    let mut ignition_start = use_signal(|| None::<launcher_model::ignition::Mode>);
    use_context_provider(|| IgnitionStart(ignition_start));
    use_context_provider(session_touch::Stay::new);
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
    // The setlist's songs, read off this thread: the one shown first
    // (`launcher_home::loader`); what's read so far, by song, for the
    // setlist open.
    // The phone's link to a lights machine's Ignition, closed until asked
    // for: kept with the window, so once up it stays up from tab to tab.
    #[cfg(feature = "phone")]
    crate::phone::link::use_lights_link(crate::phone::library_root());
    let loader = use_hook(|| std::rc::Rc::new(SongLoader::start(std::sync::Arc::new(launcher_home::files::Disk))));
    let mut reads = use_signal(std::collections::HashMap::<usize, SongRead>::new);
    let editing = crate::set_editing::use_keeping(
        &screen,
        crate::set_editing::Shown {
            order,
            at,
            reads,
            chart,
            song,
        },
    );
    if crate::launch::product() == crate::launch::Product::Session {
        crate::machines::use_library();
    }
    // A phone's other computers: listed on its Home, and a song on one is a
    // set of its own (a window has its chip, and shows the song itself).
    let elsewhere = cfg!(feature = "phone").then(|| {
        let known = crate::machines::use_known();
        use_memo(move || crate::machines::as_a_set(&known.read()))
    });
    let go = {
        let (screen, loader, editing) = (screen.clone(), loader.clone(), editing.clone());
        move |next: Where| {
            let was = at.peek().clone();
            // As this app has it: a place, tab or Realtime of another's opens Home or the first tab.
            let next = next.within(was.app);
            let setlist = next.stack.iter().rev().find_map(|opened| match opened {
                Opened::Setlist(id) | Opened::Notes(id) => Some(id.clone()),
                Opened::Session(_) | Opened::Show(_) | Opened::Realtime => None,
            });
            match setlist {
                // Nothing of it is on this device to read.
                Some(setlist) if setlist.0 == elsewhere_view::SET => {
                    loader.close();
                    reads.set(std::collections::HashMap::new());
                    order.set(elsewhere.and_then(|elsewhere| elsewhere.peek().clone()));
                }
                Some(setlist) if order.peek().as_ref().map(|order| &order.id) != Some(&setlist) => {
                    // The Overview from the setlist's own information,
                    // now; the songs' sessions after, the one shown first.
                    let opened = screen.platform.hub.as_ref().and_then(|hub| {
                        let store = hub.borrow().engine().setlist_store()?;
                        running_order(
                            &launcher_home::files::Disk,
                            &*store,
                            &setlist,
                            screen.platform.home.as_ref().map(|places| places.setlists.as_path()),
                            // The keys, tempos and lengths the `.song`s don't
                            // say come as each song is read ([`take_song`]):
                            // 18 sessions read here held the window 2.6 s.
                            false,
                        )
                        .map(|mut opened| {
                            // Ignition's Overview is each song's lighting.
                            if next.app == App::Ignition {
                                opened.lights = launcher_home::song_lights(&launcher_home::files::Disk, &opened);
                            }
                            opened
                        })
                    });
                    match &opened {
                        Some(opened) => loader.open(opened, next.song),
                        None => loader.close(),
                    }
                    reads.set(std::collections::HashMap::new());
                    order.set(opened);
                }
                Some(_) if was.song != next.song && !reads.peek().contains_key(&next.song) => loader.show(next.song),
                Some(_) => {}
                None => {
                    loader.close();
                    reads.set(std::collections::HashMap::new());
                    order.set(None);
                }
            }
            if let Some(Opened::Session(path)) = next.top()
                && was.top() != next.top()
            {
                session.set(Some(session_facts(&launcher_home::files::Disk, Path::new(path))));
            }
            // Chart, Lyrics and Ignition's tabs: the song read from its file when it changes.
            if next
                .tab()
                .is_some_and(|tab| matches!(tab, Tab::Chart | Tab::Lyrics) || tab.is_lights())
                && (song.peek().is_none() || was.song != next.song || was.top() != next.top())
            {
                let kept = reads.peek().get(&next.song).cloned();
                if kept.is_none() {
                    loader.show(next.song);
                }
                let read = order
                    .peek()
                    .as_ref()
                    .and_then(|order| kept.or_else(|| launcher_home::coming(order, next.song)));
                song.set(read.as_ref().map(|read| read.sheet.clone()));
                chart.set(read);
            }
            if next.top().is_none() {
                listed.set(read());
            }
            // The songs and setlists there are now, to change.
            if was.top() != next.top() || editing.unread() {
                editing.read();
            }
            // A song's chart or lyrics: its set loaded there, as the session shows it.
            // Every Ignition tab plays the open song's show (its desk, rig
            // and addresses), so each loads it, not only the first.
            if next
                .tab()
                .is_some_and(|tab| matches!(tab, Tab::Chart | Tab::Lyrics | Tab::Session | Tab::Mixer) || tab.is_lights())
                && let Some(order) = order.peek().as_ref()
                && let Some(row) = order.songs().get(next.song)
                && row.what.is_here()
            {
                load_for_home(&screen, &order.id, row.entry, next.opens_from(&was));
            }
            at.set(next);
        }
    };
    // The songs as they're read: kept, their rows filled in, and the one
    // Chart, Lyrics or Ignition waits on shown.
    // A change to the setlists, once it's kept: what shows is as it is now.
    use_future({
        let (loader, editing, go) = (loader.clone(), editing.clone(), go.clone());
        let listing = listing.clone();
        move || {
            let (loader, editing, mut go, listing) = (loader.clone(), editing.clone(), go.clone(), listing.clone());
            async move {
                loop {
                    for arrived in loader.arrived() {
                        take_song(arrived, order, reads, chart, song, &at.peek());
                    }
                    if let Some(next) = editing.arrived(&loader) {
                        go(next);
                    } else if editing.wrote() {
                        // On a set's page the sidebar and Ignition's sheet
                        // still list the sets: those alone, no file read.
                        let on_a_set = matches!(at.peek().top(), Some(Opened::Setlist(_)));
                        let now = if on_a_set {
                            editing.relisted(listed.peek().clone())
                        } else {
                            listing()
                        };
                        listed.set(now);
                    }
                    let every = if loader.busy() || editing.busy() {
                        READ_EVERY
                    } else {
                        IDLE_READ_EVERY
                    };
                    futures_timer::Delay::new(every).await;
                }
            }
        }
    });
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
    let start = use_hook(|| Start::on(&screen));
    // Where Home opens.
    {
        let mut go = go.clone();
        let start = start.clone();
        #[cfg(feature = "phone")]
        let listening = screen.clone();
        use_hook(move || {
            // The file followed, as it says now, else the page asked for: a
            // window drawn anew (a headless look) opens where it was asked.
            let followed = start
                .follow
                .and_then(|file| std::fs::read_to_string(file).ok())
                .filter(|asked| !asked.trim().is_empty());
            // A phone's launch (`--setlist <name> --tab …`, `phone::opening`).
            #[cfg(feature = "phone")]
            if let Some(next) = crate::phone::starting_at() {
                go(next.clone());
                // `--listen`: the set heard from the song shown, once opened.
                if crate::phone::listening()
                    && let Some(order) = order.peek().as_ref()
                {
                    let from = order.songs().get(next.song).map(|row| row.entry);
                    listen(&listening, &order.id, from);
                }
                return;
            }
            if let Some(asked) = followed
                .or(start.at)
                .or_else(crate::launch::opens_at)
            {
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
    // Then where the file it follows says.
    {
        let go = go.clone();
        use_future(move || {
            let mut go = go.clone();
            let follow = start.follow.clone();
            async move {
                let Some(file) = follow else {
                    return;
                };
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
        let read = listing.clone();
        let screen = screen.clone();
        let mut go = go.clone();
        move |does: Does| match does {
            Does::Open(_) | Does::NewProject if at.peek().app == App::Session && crate::touch_session::is_touched(width()) => {
                let (Some(places), Some(hub)) = (screen.platform.home.clone(), screen.platform.hub.clone()) else {
                    return;
                };
                let now = (screen.platform.now_ms)();
                let result = {
                    let mut hub = hub.borrow_mut();
                    match does {
                        Does::Open(path) => {
                            let path = PathBuf::from(path);
                            if hub.session_folder().as_deref() == Some(path.as_path()) {
                                Ok(path)
                            } else {
                                open_project(&mut hub, &places, &path, now).map(|()| path)
                            }
                        }
                        _ => new_project(&mut hub, &places, now),
                    }
                };
                match result {
                    Ok(path) => {
                        let title = launcher_home::session_title(&launcher_home::files::Disk, &path);
                        let id = launcher_model::SessionCard {
                            path: path.display().to_string(),
                            ..Default::default()
                        }
                        .single_id();
                        loader.close();
                        reads.set(std::collections::HashMap::new());
                        chart.set(None);
                        song.set(None);
                        order.set(Some(RunningOrder::of_one(id.clone(), title.clone(), title)));
                        let next = Where::at(launcher_model::navigation::Place::Sessions)
                            .within(App::Session)
                            .push(Opened::Setlist(id))
                            .show_tab(Tab::Session);
                        at.set(next);
                        listed.set(read());
                    }
                    Err(why) => {
                        let mut refused = screen.refused;
                        refused.set(Some(why));
                    }
                }
            }
            Does::Go(next) => go(next),
            Does::Listen { setlist, from, then } => {
                go(then);
                listen(&screen, &setlist, from);
            }
            Does::Guide => toggle_guide(&screen),
            Does::Section(by) => step_section(&screen, by),
            Does::StepSong(by) => {
                // The set loaded: the engine's song (followed: the leader's).
                // Not yet: the song Home shows, which Play then opens.
                if !step_song(&screen, order.peek().as_ref(), by) {
                    let here = at.peek().clone();
                    let songs = order.peek().as_ref().map_or(0, |order| order.songs().len());
                    go(here.step_song(by, songs));
                }
            }
            // A window's own layout has no way back on a phone: its pages stay.
            Does::PlaySetlist { on: Some(_), .. } if cfg!(feature = "phone") => {
                let here = at.peek().clone();
                go(Where { sheet: false, ..here });
            }
            does => act(&screen, does),
        }
    };
    // An app that is its view alone (Ignition): the set the window's title
    // bar shows, switched, opened or closed there, is the one its view has.
    {
        let mut go = go.clone();
        let setlists = screen.setlists;
        let mut was_shown = use_signal(|| None::<SetlistId>);
        use_effect(move || {
            let shown = setlists.read().iter().find(|listed| listed.shown).map(|listed| listed.id.clone());
            let before = was_shown.peek().clone();
            if shown == before {
                return;
            }
            was_shown.set(shown.clone());
            // Read and let go before `go` writes it.
            let here = at.peek().clone();
            if let Some(next) = follows_shown(&here, before.as_ref(), shown) {
                go(next);
            }
        });
    }
    // The set playing on to its next song, or gone to another on Session's
    // own pages: Home follows, or its next page would bring the old one back.
    {
        let screen = screen.clone();
        let mut go = go.clone();
        use_effect(move || {
            let Some(current) = screen.set.read().current else { return };
            let here = at.peek().clone();
            let shown = screen.platform.hub.as_ref().and_then(|hub| hub.borrow().sets().shown.clone());
            let Some(n) = order
                .peek()
                .as_ref()
                .filter(|order| Some(&order.id) == shown.as_ref())
                .and_then(|order| order.songs().iter().position(|row| row.entry == current))
            else {
                return;
            };
            let follows =
                matches!(here.tab(), Some(Tab::Chart | Tab::Lyrics)) || here.set() == Some(TabSet::Session) || here.drives_the_engine();
            if follows && here.song != n {
                go(Where { song: n, ..here });
            }
        });
    }
    // A song elsewhere came, or another there: shown, on the Session set's
    // first page. Left: Home, where the computers are.
    if let Some(elsewhere) = elsewhere {
        let mut go = go.clone();
        use_effect(move || {
            let set = Opened::Setlist(SetlistId(elsewhere_view::SET.into()));
            let here = at.peek().clone();
            let home = Where::at(here.place).within(here.app);
            let there = here.stack.contains(&set);
            match elsewhere.read().is_some() {
                true if there => go(here),
                true => go(home.push(set).show_tab(Tab::Session)),
                false if there => go(home),
                false => {}
            }
        });
    }
    // Live: the set showing is the one open, on the song showing.
    let current = screen.set.read().current;
    let shown = screen.platform.hub.as_ref().and_then(|hub| hub.borrow().sets().shown.clone());
    let showing = order
        .read()
        .as_ref()
        .filter(|order| Some(&order.id) == shown.as_ref())
        .and_then(|order| order.songs().get(at.read().song).map(|row| row.entry));
    let away = order.read().as_ref().is_some_and(|order| order.id.0 == elsewhere_view::SET);
    let live = away || showing.is_some() && showing == current;
    let playing =
        (away || shown.is_some() && order.read().as_ref().map(|order| &order.id) == shown.as_ref()) && screen.transport.read().playing;
    let guide = screen
        .platform
        .hub
        .as_ref()
        .is_some_and(|hub| hub.borrow().engine().hearing().guide());
    // Ignition's pages have their own foot, in the window's.
    let alone = at.read().app.is_its_view_alone();
    let page = if matches!(at.read().top(), Some(Opened::Realtime)) {
        let tab = at.read().tab().unwrap_or(Tab::Ignition);
        // Ignition with a song opened on its own, or joined: shown as it is.
        // Its name arrives as it's opened, and this is asked again then.
        let name = screen.song_name.read().clone();
        let song =
            (alone && shown.is_none() && crate::lights_busk::has_a_song(&screen)).then(|| name.unwrap_or_else(|| "Shared song".to_owned()));
        let project = screen.project.read();
        let id = if song.is_some() {
            show_import::pairing::venue_of(&project)
        } else {
            // Realtime: no set, so no song's venue to show yet.
            Some(realtime_venue(&project))
        };
        let stage = id.as_deref().and_then(crate::stage_pane::venue_named);
        let here = stage.is_some();
        // What the stage is, in words: the paired venue's name.
        let venue = id.is_some().then(|| realtime_venue_name(&project));
        let no_set = song.is_none().then(|| rsx! { launcher_view::NoSetPanel {} });
        let lacks = song.as_ref().and_then(|_| crate::lights_busk::Lacks::of(&project));
        rsx! {
            if here && makes_its_own_show(at.read().app, shown.as_ref(), song.is_some()) {
                RealtimeDefaults {}
            }
            IgnitionHere {
                tab,
                shows: launcher_model::ignition::Shows::default(),
                feed: rsx! {
                    if let Some((venue, universes)) = stage {
                        div { "data-home-stage": "realtime", style: "position:absolute; inset:0;",
                            crate::stage_pane::StageLive { instance: "launcher".to_owned(), venue, universes }
                        }
                    } else if let Some(id) = id.filter(|_| lacks.is_none()) {
                        StageMissing { id, name: realtime_venue_name(&project) }
                    } else if lacks.is_none() {
                        div { class: "gn-no-stage", "data-home-stage": "none", "{NO_VENUE_OF_ITS_RIG}" }
                    }
                    if let Some(lacks) = lacks {
                        crate::lights_busk::AddLights { lacks }
                    }
                },
                venue,
                wide: width() > launcher_view::PHONE_WIDTH,
                no_set,
                own_song: song,
            }
        }
    } else {
        sheet_page(at.read().tab(), chart.read().as_ref(), width(), live, blind())
    };
    // The song's bar, the arrangement's own: the session's when it's the
    // one playing, else as its file has it, at its start.
    let file_song = use_memo(move || chart.read().as_ref().map(|read| read.project.clone()).unwrap_or_default());
    let start = use_signal(|| 0.0_f32);
    // Ignition's tabs: always the engine's song and playhead (the one the
    // lights follow, and when following, the leader's).
    let progress = Some(if live || at.read().drives_the_engine() {
        rsx! { crate::screen::SongProgress {} }
    } else {
        rsx! { progress_view::ProgressBar { project: file_song, playhead: start, on_seek: move |_| {}, height: "2.25rem".to_owned(), compact: true } }
    });
    rsx! {
        // The desktop's title bar has the set's switcher (setlist-bar); a phone's has none.
        launcher_view::LauncherPage { start:rsx!{session_touch::Start{}}, home: listed, at, order, session, song, width, page, on_does, playing, guide, progress, set_in_title: !cfg!(feature = "phone"), foot: !alone, touch: crate::touch_session::is_touched(width()) }
        crate::songs_drive::Away { away: songs_away }
    }
}

/// Realtime made ready to play once, when it opens
/// ([`crate::lights_busk::realtime_defaults`]: the default venue, a scheme,
/// the desk, the default look).
#[component]
fn RealtimeDefaults() -> Element {
    let screen: Screen = use_context();
    let busk = use_context::<launcher_view::BuskShared>().0;
    use_hook(move || crate::lights_busk::realtime_defaults(&screen, busk));
    rsx! {}
}

/// What the stage says of a song that brings a rig of its own and no venue
/// it hangs in: its lights play, and there's nowhere to draw them.
const NO_VENUE_OF_ITS_RIG: &str = "This song's lights run on a rig of its own, with no venue to show it in.";

/// The stage of a set's song whose file names no venue. Open here (`live`),
/// it's as it is now: the venue it was given since, or the way to give it
/// one; only looked at, how to come to that.
#[component]
fn SongStage(loading: bool, live: bool) -> Element {
    let screen = try_use_context::<Screen>().filter(|_| live && !loading);
    let Some(screen) = screen else {
        let says = if loading {
            "Loading…"
        } else {
            "This song has no venue. Stop what plays and open it here to give it one."
        };
        return rsx! {
            div { class: "gn-no-stage", "data-home-stage": "none", "{says}" }
        };
    };
    let project = screen.project.read();
    let id = show_import::pairing::venue_of(&project);
    if let Some((venue, universes)) = id.as_deref().and_then(crate::stage_pane::venue_named) {
        return rsx! {
            div { "data-home-stage": "", style: "position:absolute; inset:0;",
                crate::stage_pane::StageLive { instance: "launcher".to_owned(), venue, universes }
            }
        };
    }
    match (crate::lights_busk::Lacks::of(&project), id) {
        (Some(lacks), _) => rsx! {
            crate::lights_busk::AddLights { lacks }
        },
        (None, Some(id)) => rsx! {
            StageMissing { id, name: realtime_venue_name(&project) }
        },
        (None, None) => rsx! {
            div { class: "gn-no-stage", "data-home-stage": "none", "{NO_VENUE_OF_ITS_RIG}" }
        },
    }
}

/// Realtime's stage when its venue can't be read: why, where the stage
/// would be, and once in the log.
#[component]
fn StageMissing(id: String, name: String) -> Element {
    let said = stage_missing(&id, &name);
    use_hook(|| tracing::warn!(venue = %id, "the stage has no venue to show: {said}"));
    rsx! {
        div { class: "gn-no-stage", "data-home-stage": "missing", "{said}" }
    }
}

/// What [`StageMissing`] says of the venue `id`, called `name`: one of
/// Studio's own came with the app, so installing it again brings it back.
fn stage_missing(id: &str, name: &str) -> String {
    match launcher_model::live_fx::venue_name(id) {
        Some(_) => format!("{name} isn't in this install, so there is no stage to show. Install the app again."),
        None => format!("The venue {name} can't be found, so there is no stage to show."),
    }
}

/// Realtime's venue in words: the paired venue's name, else the default's
/// while it's being paired.
fn realtime_venue_name(project: &project::ProjectState) -> String {
    let id = show_import::pairing::venue_of(project).unwrap_or_else(|| crate::stage_pane::REALTIME_VENUE.to_owned());
    launcher_model::live_fx::venue_name(&id).map_or_else(
        || show_import::pairing::venue(project).map_or(id, |venue| venue.name.clone()),
        str::to_owned,
    )
}

/// The venue Realtime's stage shows: the one paired, else the default.
fn realtime_venue(project: &project::ProjectState) -> String {
    show_import::pairing::venue_of(project).unwrap_or_else(|| crate::stage_pane::REALTIME_VENUE.to_owned())
}

/// The venue Ignition shows for a song paired with none: on a phone, the
/// rehearsal room ([`crate::stage_pane::REALTIME_VENUE`], the one the
/// stage's recording was made in), as the iPhone app showed; elsewhere none (the page says to pair one).
/// None while the song is still being read: the stage keeps the first venue
/// it starts on, so it waits for the song's own.
fn unpaired_venue(loading: bool) -> Option<(PathBuf, Vec<u16>)> {
    if loading || !cfg!(feature = "phone") {
        return None;
    }
    crate::stage_pane::venue_named(crate::stage_pane::REALTIME_VENUE)
}

/// How often the songs read are taken in while some are left to read, and
/// once all are.
const READ_EVERY: std::time::Duration = std::time::Duration::from_millis(50);
const IDLE_READ_EVERY: std::time::Duration = std::time::Duration::from_millis(250);

/// How many songs' reads are kept (each its whole session): the shown
/// song's neighbours stay, the farthest go (read again when shown).
const KEEP_READ: usize = 8;

/// The place among `order`'s songs of the one read as `entry`; `read_at`
/// when it wasn't said which that was.
fn place_now(order: Option<&RunningOrder>, read_at: usize, entry: Option<setlist::EntryId>) -> Option<usize> {
    match entry {
        Some(entry) => order?.songs().iter().position(|row| row.entry == entry),
        None => Some(read_at),
    }
}

/// A song read (`launcher_home::loader`) taken in: its row given the key,
/// tempo and length its `.song` didn't say, kept (the farthest from the
/// song shown let go past [`KEEP_READ`], never it), and shown when Chart,
/// Lyrics or Ignition waits on it.
fn take_song(
    arrived: Arrived,
    mut order: Signal<Option<RunningOrder>>,
    mut reads: Signal<std::collections::HashMap<usize, SongRead>>,
    mut chart: Signal<Option<SongRead>>,
    mut song: Signal<Option<SongSheet>>,
    at: &Where,
) {
    if order.peek().as_ref().is_none_or(|order| order.id != arrived.setlist) {
        return;
    }
    let Arrived { song: read_at, read, .. } = arrived;
    // Where that song is now: the set may have been put in another order
    // while it was read. Taken out: nothing to show.
    let Some(n) = place_now(order.peek().as_ref(), read_at, read.entry) else {
        return;
    };
    let wanting = order.peek().as_ref().and_then(|order| {
        let row = order.rows.iter().position(|row| Some(row.entry) == read.entry)?;
        launcher_home::wants_chart(&order.rows[row]).then(|| (order.clone(), row))
    });
    if let Some((mut filled, row)) = wanting
        && launcher_home::fill_from(&mut filled.rows[row], &read)
    {
        order.set(Some(filled));
    }
    let waiting = chart
        .peek()
        .as_ref()
        .is_some_and(|shown| shown.loading && shown.entry == read.entry);
    if waiting && at.song == n {
        song.set(Some(read.sheet.clone()));
        chart.set(Some(read.clone()));
    }
    let mut kept = reads.write();
    kept.insert(n, read);
    while kept.len() > KEEP_READ {
        let spare = kept.keys().copied().filter(|kept| *kept != at.song);
        let Some(farthest) = spare.max_by_key(|kept| kept.abs_diff(at.song)) else {
            break;
        };
        kept.remove(&farthest);
    }
}

/// The page under a song's head: its chart, or its lyrics. `live` (its set
/// open on it): the session's own, following the playhead, edited in
/// place; else as its `.session` file has them (a project of its own open
/// in the window), or why there's none. On Lights, the 3D stage on the
/// venue the song's session is paired with (the visualizer-3d pane), its view kept still in BLIND (`blind`).
fn sheet_page(tab: Option<Tab>, read: Option<&SongRead>, window: f64, live: bool, blind: bool) -> Element {
    let wide = window > launcher_view::PHONE_WIDTH;
    let width = launcher_view::page_width(window) as f32;
    // The page each tab shows: the table the phone app routes by too.
    match (live, PhonePage::of(tab)) {
        (true, PhonePage::Chart) => {
            return rsx! { div { "data-home-chart": "live", crate::screen::ChartSheet { width, height: None, stand: false, bare: true } } };
        }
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
        (_, PhonePage::Session(page)) if crate::touch_session::is_touched(window) => {
            return rsx! { crate::touch_session::TouchedSession { page, width: window } };
        }
        (_, PhonePage::Session(view)) => {
            return rsx! {
                div { "data-home-session": session_name(view), style: "flex:1; min-width:0; display:flex; padding-bottom:96px;",
                    match view {
                        SessionPage::Arrangement => rsx! { crate::screen::ArrangementHere { tcp: Some(PHONE_TRACK_PANEL) } },
                        SessionPage::Mixer => rsx! { crate::screen::MixerPanelHere {} },
                        SessionPage::Fx => rsx! { crate::screen::SignalPanelHere {} },
                        SessionPage::Editor => rsx! { crate::screen::EditorPanel {} },
                    }
                }
            };
        }
        (_, PhonePage::Launcher | PhonePage::Chart | PhonePage::Lyrics | PhonePage::Lights(_) | PhonePage::None) => {}
    }
    let Some(read) = read else {
        return match tab {
            // A set with no songs yet: Ignition's page all the same, its
            // Home the way to change the set.
            Some(tab) if tab.is_lights() => rsx! {
                IgnitionHere {
                    tab,
                    shows: launcher_model::ignition::Shows::default(),
                    feed: rsx! {
                        div { class: "gn-no-stage", "data-home-stage": "none", "No songs" }
                    },
                    wide,
                }
            },
            _ => rsx! {},
        };
    };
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
        // Ignition's tabs: the visualizer-3d pane in the 16:9 feed (it renders
        // at the pane's size), the tab's controls under it.
        Some(tab) if tab.is_lights() => match &read.venue.clone().or_else(|| unpaired_venue(read.loading)) {
            Some((venue, universes)) => {
                let name = venue
                    .file_name()
                    .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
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
                        venue: Some(venue.file_stem().map_or_else(|| name.clone(), |stem| stem.to_string_lossy().into_owned())),
                        wide,
                    }
                }
            }
            None => rsx! {
                IgnitionHere {
                    tab,
                    shows: read.shows.clone(),
                    feed: rsx! {
                        SongStage { loading: read.loading, live }
                    },
                    wide,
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
    rsx! { for revision in [pressed()] { HomeRigNow { key: "{revision}", page, pressed } } }
}

/// [`HomeRig`] as the rig is now: when it's playing here (Home never
/// starts it on its own: that puts its track on the engine), else the
/// profile unplugged, a controller, with Load in the sidebar (the Signal
/// tab's page).
#[component]
fn HomeRigNow(page: RigPage, pressed: Signal<u32>) -> Element {
    let screen: Screen = use_context();
    let shown = use_hook(|| std::rc::Rc::new(crate::screen::signal_shown(&screen, None)));
    crate::screen::use_signal_page_up(&screen);
    if let Some(state) = shown.state() {
        let screen = screen.clone();
        use_context_provider(|| signal_live_view::RigHere {
            state,
            on_load: EventHandler::new(move |load| crate::screen::signal_load(&screen, load, pressed)),
        });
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
    let (_, profile) = studio_assembly::rig::open_profile(&studio_assembly::rig::home(), crate::signal_live::PROFILE);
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

/// Whether Realtime in `app` pairs its default venue and makes its desk, in
/// the project open: Ignition with no set and no song, where the project is
/// its own. A song of the set `shown` keeps its venue and desk as they are;
/// so does a song opened on its own or joined (`has_a_song`), which Session
/// may have open too, and what another app has open.
fn makes_its_own_show(app: launcher_model::navigation::App, shown: Option<&SetlistId>, has_a_song: bool) -> bool {
    app.is_its_view_alone() && shown.is_none() && !has_a_song
}

/// Where an app that is its view alone goes when the set its engine shows
/// changes from `before` to `shown`: onto `shown`; when the set it had open
/// is closed, Realtime (an empty show). Nothing in another app, or when it
/// has `shown` open already.
fn follows_shown(here: &Where, before: Option<&SetlistId>, shown: Option<SetlistId>) -> Option<Where> {
    if !here.app.is_its_view_alone() {
        return None;
    }
    let open = match here.top() {
        Some(Opened::Setlist(id)) => Some(id),
        _ => None,
    };
    match shown {
        Some(id) if open != Some(&id) => Some(here.push(Opened::Setlist(id))),
        None if before.is_some() && open == before => Some(here.push(Opened::Realtime)),
        _ => None,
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
    use launcher_model::navigation::Place;
    let field = |name: &str| asked.split(',').find_map(|part| part.trim().strip_prefix(name)?.strip_prefix('='));
    // Any tab of the pill's sets, by its name ("chart", "ignition"); `set=`
    // says whose when two share one ("fx" is Session's, `set=ignition`
    // Ignition's).
    let sets: Vec<TabSet> = match field("set") {
        Some(set) => [TabSet::Overview, TabSet::Session, TabSet::Signal, TabSet::Ignition]
            .into_iter()
            .filter(|each| each.name().eq_ignore_ascii_case(set))
            .collect(),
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
        return Some(Where {
            tab,
            ..Where::at(Place::Setlists).push(Opened::Realtime)
        });
    }
    if let Some(place) = field("place") {
        return launcher_model::navigation::Place::named(place).map(Where::at);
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
    fn realtime_never_makes_a_desk_in_a_song() {
        use launcher_model::navigation::App;
        let sunday = SetlistId("sunday".into());
        assert!(super::makes_its_own_show(App::Ignition, None, false));
        assert!(!super::makes_its_own_show(App::Ignition, Some(&sunday), true));
        assert!(!super::makes_its_own_show(App::Ignition, None, true), "a song opened on its own");
        assert!(!super::makes_its_own_show(App::default(), None, false), "Studio's open project");
    }

    #[test]
    fn a_stage_without_its_venue_says_which_and_what_to_do() {
        let ours = super::stage_missing(crate::stage_pane::REALTIME_VENUE, "The Lab");
        assert!(
            ours.starts_with("The Lab isn't in this install") && ours.ends_with("Install the app again."),
            "{ours}"
        );
        let theirs = super::stage_missing("/venues/hall.ig-venue", "Town Hall");
        assert_eq!(theirs, "The venue Town Hall can't be found, so there is no stage to show.");
    }

    #[test]
    fn ignition_follows_the_set_its_title_bar_shows() {
        use launcher_model::navigation::{App, Where};
        let (sunday, monday) = (SetlistId("sunday".into()), SetlistId("monday".into()));
        let ignition = Where {
            app: App::Ignition,
            ..Where::default()
        }
        .within(App::Ignition);
        let on = |at: &Where, id: &SetlistId| {
            super::follows_shown(at, None, Some(id.clone()))
                .expect("moved")
                .within(App::Ignition)
        };
        let on_sunday = on(&ignition, &sunday);
        assert_eq!(
            (on_sunday.top(), on_sunday.tab()),
            (Some(&Opened::Setlist(sunday.clone())), Some(Tab::Ignition))
        );
        assert_eq!(
            super::follows_shown(&on_sunday, Some(&sunday), Some(sunday.clone())),
            None,
            "the set open already"
        );
        assert_eq!(
            on(&on_sunday, &monday).stack,
            [Opened::Setlist(monday.clone())],
            "switched in the title bar"
        );
        let closed = super::follows_shown(&on_sunday, Some(&sunday), None)
            .expect("closed")
            .within(App::Ignition);
        assert_eq!(closed.top(), Some(&Opened::Realtime), "the set closed: an empty show");
        assert_eq!(super::follows_shown(&ignition, None, None), None);
        let studio = Where::default();
        assert_eq!(
            super::follows_shown(&studio, None, Some(sunday)),
            None,
            "Studio's Home stays where it is"
        );
    }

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
    asked
        .split(',')
        .find_map(|part| part.trim().strip_prefix("test="))
        .and_then(|chan| chan.trim().parse().ok())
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
    asked
        .split(',')
        .find_map(|part| part.trim().strip_prefix("ignition="))
        .and_then(launcher_model::ignition::Mode::named)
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
        let addresses: Vec<(u16, u16)> = fixture
            .addresses
            .iter()
            .map(|address| (address.universe, address.start_channel))
            .collect();
        // A lamp of a fixture patched lamp by lamp: one row with the
        // fixture's other lamps at its address.
        if fixture.cell.is_some()
            && !addresses.is_empty()
            && let Some(whole) = fixtures.iter_mut().find(|each| {
                each.addresses == addresses
                    && (each.kind == fixture.fixture_type || each.kind.starts_with(&format!("{} ", fixture.fixture_type)))
            })
        {
            whole.lamps.push(fixture.chan);
            whole.name = shared_words(&whole.name, &fixture.name);
            continue;
        }
        fixtures.push(PatchedFixture {
            chan: fixture.chan,
            name: fixture.name,
            kind: if fixture.mode.is_empty() {
                fixture.fixture_type
            } else {
                format!("{} {}", fixture.fixture_type, fixture.mode)
            },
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
    let shared: Vec<&str> = one
        .split_whitespace()
        .zip(other.split_whitespace())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a)
        .collect();
    let words = if shared.last().is_some_and(|word| ["Light", "Lamp", "Cell"].contains(word)) {
        &shared[..shared.len() - 1]
    } else {
        &shared[..]
    };
    if words.is_empty() { one.to_owned() } else { words.join(" ") }
}

/// A press on the Address page, as the engine's patch action (a paired
/// session's goes to its venue's files).
fn address_press(screen: &Screen, press: launcher_model::address::AddressPress) {
    use launcher_model::address::AddressPress;
    use patch::{DmxAddress, PatchAction};
    let (chan, addresses) = match press {
        AddressPress::Set { chan, universe, start } => (
            chan,
            vec![DmxAddress {
                universe,
                start_channel: start,
            }],
        ),
        AddressPress::Unpatch { chan } => (chan, Vec::new()),
    };
    // A fixture patched lamp by lamp moves every lamp's record together.
    let lamps = phone_patch(screen)
        .fixture(chan)
        .map(|fixture| fixture.lamps.clone())
        .unwrap_or_default();
    for chan in std::iter::once(chan).chain(lamps) {
        screen.run_action(actions::Action::Patch(PatchAction::SetAddresses {
            chan,
            addresses: addresses.clone(),
            force: true,
        }));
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
    ignition_desk::desk_of(&project.show.desk, &project.show.palettes, live)
}

/// A press on the phone's desk, as the engine's action.
pub(crate) fn desk_press(screen: &Screen, press: launcher_model::desk::DeskPress) {
    use launcher_model::desk::{DeskParam, DeskPress};
    use playback::{ColumnId, DeskConvert, EntryId, Param, PlaybackAction};
    let action = match press {
        DeskPress::Select { column, entry } => PlaybackAction::SelectEntry {
            column: ColumnId(column),
            entry: EntryId(entry),
        },
        DeskPress::Flash { column, entry, down } => PlaybackAction::FlashEntry {
            column: ColumnId(column),
            entry: EntryId(entry),
            down,
        },
        DeskPress::Release { column } => PlaybackAction::ReleaseColumn { column: ColumnId(column) },
        DeskPress::Lock { column, on } => PlaybackAction::LockColumn {
            column: ColumnId(column),
            on,
        },
        DeskPress::Param { column, param, value } => {
            let param = match param {
                DeskParam::Level => Param::Level,
                DeskParam::Rate => Param::Rate,
                DeskParam::Size => Param::Size,
                DeskParam::Phase => Param::Phase,
                DeskParam::Fade => Param::Fade,
            };
            PlaybackAction::SetColumnParam {
                column: ColumnId(column),
                param,
                value,
            }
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
/// The engine's song to the one before (-1) or after (1) in the set
/// showing, when that set is the one loaded: whether it was (else nothing
/// done). A refusal (the first or last song) is said.
fn step_song(screen: &Screen, order: Option<&RunningOrder>, by: isize) -> bool {
    let Some(hub) = screen.platform.hub.clone() else { return false };
    let mut hub = hub.borrow_mut();
    let loaded = hub.sets().shown.clone();
    if loaded.is_none() || loaded.as_ref() != order.map(|order| &order.id) || screen.set.peek().current.is_none() {
        return false;
    }
    let action = if by < 0 {
        PerformAction::PreviousSong
    } else {
        PerformAction::NextSong
    };
    if let Err(why) = hub.perform_apart(action, (screen.platform.now_ms)()) {
        let mut refused = screen.refused;
        refused.set(Some(why.to_string()));
    }
    true
}

fn step_section(screen: &Screen, by: isize) {
    use crate::presses::{self, Press};
    if screen.rolls_over() {
        return;
    }
    let project = screen.project.peek();
    let song = presses::Song {
        playing: screen.transport.peek().playing,
        looping: false,
        at: f64::from(*screen.playhead.peek()),
        started: screen.played_from.get(),
        sections: project.marks.regions(),
        end: project.end(),
    };
    let pressed = if by < 0 { Press::Back } else { Press::Forward };
    let does = presses::press(pressed, &song);
    // Let go of before the seek runs, which may write it (an edit that has
    // just come in from someone else).
    drop(project);
    if let presses::Does::Transport(action) = does {
        screen.run_action(action.into());
    }
}

/// The arrangement's track panel on a phone: the name and the arm,
/// the lanes keep the rest.
const PHONE_TRACK_PANEL: f32 = 150.0;
