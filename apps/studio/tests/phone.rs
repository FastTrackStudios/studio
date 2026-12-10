//! The phone's recital, on the window the phone runs: desktop Studio's
//! Home (`LauncherPanel`) at the phone's width, its own engine, driven as
//! a finger would on a setlist. Play, Chart and Lyrics, the song before and
//! after (pressed faster than songs load), the now-playing bar, the Session
//! tabs, Play the set, Ignition, and a session of its own (New project).
//! A release build on the phone aborts on a panic on any thread, so any
//! panic here, on any thread, is the crash.
//!
//! Ported from the iPhone app's own whole-window test (apps/studio-ios,
//! gone: the phone is this app with the `phone` feature, docs/one-app.md).
//! On the made-up library always; on a real show too when
//! `STUDIO_IOS_RECITAL` names a library folder (its `Songs/` and
//! `Setlists/`, copied first: never written), opening the set named by
//! `STUDIO_IOS_RECITAL_SET` (else "JT's Senior Recital").
//!
//! Home goes where `STUDIO_LAUNCHER_FOLLOW`'s file says, as the gallery
//! walks it: the pill's way, the same `Where`. One test a process: the
//! variable is the process's.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Mutex, Once, PoisonError};
use std::time::{Duration, Instant};

use studio::harness::{Harness, Mode, Options};
use transport::Transport as _;

/// The phone's screen, points (an iPhone 16 Pro).
const SCREEN: (u32, u32) = (402, 874);

/// Every panic on any thread since the test began: the thread and the words.
static PANICS: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn record_panics() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let thread = std::thread::current().name().unwrap_or("?").to_owned();
            PANICS.lock().unwrap_or_else(PoisonError::into_inner).push(format!("[{thread}] {info}"));
            before(info);
        }));
    });
}

fn panics() -> Vec<String> {
    PANICS.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// `from`'s files copied into `to`, but dot files (a session's history).
fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("a folder");
    for entry in std::fs::read_dir(from).expect("the library reads").flatten() {
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') || name == "Peaks" || name == "Backups" || name == "Media" {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            copy_tree(&path, &to.join(&name));
        } else {
            std::fs::copy(&path, to.join(&name)).expect("a file copied");
        }
    }
}

/// A library in `root`: the made-up one, or `recital`'s copied. Its
/// folders, and the id of the set to open.
fn library(root: &Path, recital: Option<&Path>) -> (library_bundle::Folders, String) {
    let folders = library_bundle::Folders::in_root(root);
    let store = studio_assembly::setlist_store(folders.songs.clone(), folders.setlists.clone());
    let name = match recital {
        Some(from) => {
            copy_tree(&from.join("Songs"), &folders.songs);
            copy_tree(&from.join("Setlists"), &folders.setlists);
            std::env::var("STUDIO_IOS_RECITAL_SET").unwrap_or_else(|_| "JT's Senior Recital".to_owned())
        }
        None => {
            let today = launcher_model::days_of(launcher_home::today());
            library_bundle::give_made_up(&folders, today, &store).expect("the made-up library");
            library_bundle::MADE_UP_SET.to_owned()
        }
    };
    let id = library_bundle::setlist_named(&store, &name).unwrap_or_else(|| panic!("no setlist named {name}"));
    (folders, id.0)
}

/// The phone's window on a harness, and where Home is told to go.
struct Run {
    harness: Harness,
    places: Rc<studio::launcher::Places>,
    follow: PathBuf,
    step: &'static str,
}

impl Run {
    fn open(root: &Path, folders: &library_bundle::Folders, setlist: &str) -> Run {
        record_panics();
        PANICS.lock().unwrap_or_else(PoisonError::into_inner).clear();
        let follow = root.join("home-at");
        std::fs::write(&follow, format!("setlist={setlist},tab=chart,song=0")).expect("the place to start");
        // SAFETY of the call: one test in this process, set before any
        // thread that reads it is started.
        unsafe { std::env::set_var("STUDIO_LAUNCHER_FOLLOW", &follow) };
        let env = |name: &str| match name {
            studio_config::ENV_SONGS => Some(folders.songs.display().to_string()),
            studio_config::ENV_SETLISTS => Some(folders.setlists.display().to_string()),
            _ => None,
        };
        let platform = studio_config::Platform { config_dir: None, data_dir: Some(root.to_path_buf()), home_dir: None };
        let config = studio_config::load(&env, &platform, &|_| Ok(None)).expect("the configuration");
        let places = Rc::new(studio::launcher::Places::of(&config, Some(root), &|_| None));
        let first = std::fs::read_dir(&folders.songs)
            .expect("the songs")
            .flatten()
            .map(|entry| entry.path())
            .find(|path| library_bundle::session_file(path).is_some_and(|file| file.exists()))
            .expect("a song with a session");
        let options = Options {
            size: SCREEN,
            hz: 60.0,
            mode: Mode::Live,
            screenset: studio::launcher::LAUNCHER.to_owned(),
            #[cfg(feature = "window")]
            shell: true,
            home: Some(places.clone()),
            ..Options::default()
        };
        let mut harness = Harness::open(&first, options).expect("the engine opens a song");
        harness.engine.open_library(&config);
        harness.join("Phone").expect("the phone's window");
        let mut run = Run { harness, places, follow, step: "opening" };
        run.run_for(Duration::from_millis(400));
        run
    }

    fn window(&self) -> &headless_window::Headless {
        &self.harness.people[0].window
    }

    /// A frame (the harness's own, at the display's pace); a panic said.
    fn frame(&mut self) {
        self.harness.frames(1);
        let panics = panics();
        assert!(panics.is_empty(), "{}: the app panicked (a crash on the phone):\n{}", self.step, panics.join("\n"));
    }

    fn run_for(&mut self, long: Duration) {
        let until = Instant::now() + long;
        while Instant::now() < until {
            self.frame();
        }
    }

    /// Frames until `done` holds, `most` at most.
    fn until(&mut self, what: &str, most: Duration, done: impl Fn(&Run) -> bool) {
        let until = Instant::now() + most;
        loop {
            self.frame();
            if done(self) {
                return;
            }
            assert!(Instant::now() < until, "{}: {what} never came", self.step);
        }
    }

    /// A tap on what `selector` finds.
    fn tap(&mut self, selector: &str) {
        let at = self.window().middle(selector).unwrap_or_else(|| panic!("{}: nothing at {selector}", self.step));
        self.harness.point_at("Phone", at).expect("the phone's window");
        self.harness.press("Phone").expect("pressed");
        self.harness.release("Phone").expect("let go");
        self.frame();
    }

    /// Home told to go to `at` (`STUDIO_LAUNCHER_AT`'s words), as the pill
    /// goes; frames until it's read (it's looked at every 200 ms).
    fn go(&mut self, at: &str) {
        std::fs::write(&self.follow, at).expect("where to go");
        self.run_for(Duration::from_millis(450));
    }

    fn playing(&mut self) -> bool {
        self.harness.engine.played.state().playing
    }

    fn has(&self, selector: &str) -> bool {
        self.window().find(selector).is_some()
    }
}

/// Everything the owner did on the phone, on `folders`' set `setlist`.
fn drive(root: &Path, folders: &library_bundle::Folders, setlist: &str) {
    let mut run = Run::open(root, folders, setlist);
    let at = |tab: &str, song: usize| format!("setlist={setlist},tab={tab},song={song}");

    run.step = "the first song's chart";
    run.until("the first song's chart", Duration::from_secs(30), |run| run.has("[data-home-chart]") || run.has("[data-home-sheet-none]"));
    run.run_for(Duration::from_millis(300));
    let shown = run.window().tree().snapshot();
    assert!(!shown.contains("no field or section"), "the song's session didn't read for Chart:\n{shown}");

    run.step = "Play on Chart";
    run.tap("[data-home-press=play-song]");
    run.until("playing", Duration::from_secs(20), |run| run.harness.engine.played.state().playing);
    run.run_for(Duration::from_millis(800));

    run.step = "Lyrics, playing";
    run.go(&at("lyrics", 0));
    run.step = "Chart again, playing";
    run.go(&at("chart", 0));

    run.step = "a seek on the chart";
    if run.has("[data-engraved-press]") {
        run.tap("[data-engraved-press]");
        run.run_for(Duration::from_millis(600));
    }
    run.step = "a seek on the song bar";
    if run.has("[data-home-progress]") {
        run.tap("[data-home-progress]");
        run.run_for(Duration::from_millis(600));
    }

    run.step = "the song after, and before";
    run.tap("[data-home-press=next]");
    run.run_for(Duration::from_millis(400));
    run.tap("[data-home-press=previous]");
    run.run_for(Duration::from_millis(400));

    run.step = "songs switched faster than they load";
    for _ in 0..3 {
        run.tap("[data-home-press=next]");
    }
    run.go(&at("lyrics", 1));
    run.tap("[data-home-press=previous]");
    run.go(&at("chart", 0));
    run.run_for(Duration::from_secs(3));

    run.step = "the now-playing bar";
    run.go(&at("overview", 0));
    if run.has("[data-home-now-playing]") {
        for press in ["now-toggle", "now-toggle", "now-next", "now-previous", "now-playing"] {
            run.tap(&format!("[data-home-press={press}]"));
            run.run_for(Duration::from_millis(300));
        }
    }

    for tab in ["session", "mixer", "fx", "editor", "session"] {
        run.step = "the Session tabs";
        run.go(&format!("setlist={setlist},set=session,tab={tab},song=0"));
        run.run_for(Duration::from_millis(400));
    }
    run.step = "the next song on the Session tab";
    run.go(&format!("setlist={setlist},set=session,tab=session,song=1"));
    run.run_for(Duration::from_millis(1500));

    run.step = "Play the set from the Overview";
    run.go(&at("overview", 0));
    if run.has("[data-home-press=play-the-set]") {
        run.tap("[data-home-press=play-the-set]");
        run.run_for(Duration::from_millis(1500));
    }
    run.step = "Chart and Lyrics while the set plays";
    run.go(&at("chart", 0));
    run.go(&at("lyrics", 0));

    run.step = "Ignition";
    for tab in ["ignition", "looks", "fx"] {
        run.go(&format!("setlist={setlist},set=ignition,tab={tab},song=0"));
        run.run_for(Duration::from_millis(600));
    }

    run.step = "a session of its own";
    if run.playing() {
        run.harness.transport(transport::TransportAction::Stop).expect("stopped");
    }
    run.go("place=home");
    run.until("the pill's New project", Duration::from_secs(10), |run| run.has("[data-home-press=new-project-round]"));
    run.tap("[data-home-press=new-project-round]");
    run.run_for(Duration::from_secs(2));
    let made = std::fs::read_dir(&folders.songs).expect("the songs").flatten().any(|entry| entry.file_name().to_string_lossy().starts_with("Untitled"));
    assert!(made, "New project made a session of its own in the songs' folder");
    let recents = run.places.recents();
    assert!(recents.list().iter().any(|recent| recent.title.starts_with("Untitled")), "and it's first in the recent projects: {recents:?}");
}

#[test]
fn the_phones_recital_never_panics_on_the_made_up_set() {
    let root = tempfile::tempdir().expect("a folder");
    let (folders, setlist) = library(root.path(), None);
    drive(root.path(), &folders, &setlist);
    if let Some(recital) = std::env::var_os("STUDIO_IOS_RECITAL") {
        let root = tempfile::tempdir().expect("a folder");
        let (folders, setlist) = library(root.path(), Some(Path::new(&recital)));
        drive(root.path(), &folders, &setlist);
    }
}
