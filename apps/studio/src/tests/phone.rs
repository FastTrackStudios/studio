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
//! walks it: the pill's way, the same `Where`. A panic on any thread is
//! looked for, and where the window keeps its bars is the process's: one
//! test a process (`common::by_itself`).

mod arrange;
mod effects;
mod elsewhere;
mod listening;
mod mastering;

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Mutex, Once, PoisonError};
use std::time::{Duration, Instant};

use crate::harness::{Harness, Mode, Options};
use transport::Transport as _;

/// The phone's screen, points (an iPhone 16 Pro).
const SCREEN: (u32, u32) = (402, 874);

/// Every panic on any thread since the test began: the thread and the words.
// layout:allow(static) test-only: the panics this test program saw, read by its own test
static PANICS: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn record_panics() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let thread = std::thread::current().name().unwrap_or("?").to_owned();
            PANICS
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(format!("[{thread}] {info}"));
            before(info);
        }));
    });
}

/// Every panic but the stage's own on a machine with no GPU (a test box's:
/// a phone always has one).
fn panics() -> Vec<String> {
    PANICS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .filter(|panic| !panic.contains("Unable to find a GPU"))
        .cloned()
        .collect()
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
    places: Rc<crate::launcher::Places>,
    follow: PathBuf,
    step: &'static str,
}

impl Run {
    fn open(root: &Path, folders: &library_bundle::Folders, setlist: &str) -> Run {
        Self::sized(root, folders, setlist, SCREEN)
    }

    fn sized(root: &Path, folders: &library_bundle::Folders, setlist: &str, size: (u32, u32)) -> Run {
        record_panics();
        PANICS.lock().unwrap_or_else(PoisonError::into_inner).clear();
        let follow = root.join("home-at");
        std::fs::write(&follow, format!("setlist={setlist},tab=chart,song=0")).expect("the place to start");
        // What the window remembers for the next time (the frame's mode) is
        // this test's, never the person's whose machine it runs on.
        // SAFETY of the call: one test in this process, set before any
        // thread that reads it is started.
        unsafe { std::env::set_var("XDG_CONFIG_HOME", root.join("config")) };
        let env = |name: &str| match name {
            studio_config::ENV_SONGS => Some(folders.songs.display().to_string()),
            studio_config::ENV_SETLISTS => Some(folders.setlists.display().to_string()),
            _ => None,
        };
        let platform = studio_config::Platform {
            config_dir: None,
            data_dir: Some(root.to_path_buf()),
            home_dir: None,
        };
        let config = studio_config::load(&env, &platform, &|_| Ok(None)).expect("the configuration");
        let places = Rc::new(crate::launcher::Places::of(&config, Some(root), &|name| {
            (name == "STUDIO_LAUNCHER_FOLLOW").then(|| follow.display().to_string())
        }));
        let first = std::fs::read_dir(&folders.songs)
            .expect("the songs")
            .flatten()
            .map(|entry| entry.path())
            .find(|path| library_bundle::session_file(path).is_some_and(|file| file.exists()))
            .expect("a song with a session");
        let options = Options {
            size,
            hz: 60.0,
            mode: Mode::Live,
            screenset: crate::launcher::LAUNCHER.to_owned(),
            #[cfg(feature = "window")]
            shell: true,
            home: Some(places.clone()),
            ..Options::default()
        };
        let mut harness = Harness::open(&first, options).expect("the engine opens a song");
        harness.engine.open_library(&config);
        harness.join("Phone").expect("the phone's window");
        let mut run = Run {
            harness,
            places,
            follow,
            step: "opening",
        };
        run.run_for(Duration::from_millis(400));
        // This engine has no sound device: said in the bar, never over the page.
        assert!(!run.has("[data-testid=status-list]"));
        run
    }

    fn window(&self) -> &headless_window::Headless {
        &self.harness.people[0].window
    }

    /// A frame (the harness's own, at the display's pace); a panic said.
    fn frame(&mut self) {
        self.harness.frames(1);
        let panics = panics();
        assert!(
            panics.is_empty(),
            "{}: the app panicked (a crash on the phone):\n{}",
            self.step,
            panics.join("\n")
        );
    }

    fn run_for(&mut self, long: Duration) {
        let until = Instant::now() + long;
        while Instant::now() < until {
            self.frame();
        }
    }

    /// Frames until `done` holds, `most` at most.
    fn until(&mut self, what: &str, most: Duration, done: impl Fn(&mut Run) -> bool) {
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
        // On a page with tools of its own these are under "•••".
        let tucked = matches!(selector, "[data-touch=mode]" | "[data-touch=songs]" | "[data-touch=leave]");
        if tucked && !self.has(selector) && self.has("[data-touch=more]") {
            self.tap("[data-touch=more]");
            let what = selector.to_owned();
            self.until("the page's menu", Duration::from_secs(5), |run| run.has(&what));
        }
        let at = self
            .window()
            .middle(selector)
            .unwrap_or_else(|| panic!("{}: nothing at {selector}", self.step));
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
        self.harness.engine.transport.state().playing
    }

    /// The set's song the engine is on.
    fn song(&self) -> Option<setlist::EntryId> {
        dioxus::prelude::ReadableExt::peek(&self.harness.people[0].screen.set).current
    }

    fn has(&self, selector: &str) -> bool {
        self.window().find(selector).is_some()
    }

    /// A picture `name`, where `STUDIO_SHOTS` names a folder for them.
    fn shot(&mut self, name: &str) {
        if let Some(folder) = std::env::var_os("STUDIO_SHOTS") {
            let to = PathBuf::from(folder).join(format!("{name}.png"));
            self.harness.shot("Phone", &to).expect("a picture");
        }
    }
}

/// Each of a mode's pages by its button in the foot, and the bars over it
/// put away and brought back.
fn over_the_foot(run: &mut Run) {
    for (mode, pages) in [
        ("Live", ["Songs", "Chart", "Lyrics", "Mix", "FX", "Listen"]),
        ("Mix", ["TCP", "Arrange", "Mix", "FX", "Mix", "Listen"]),
    ] {
        run.tap("[data-touch=mode]");
        run.until("the modes", Duration::from_secs(5), |run| run.has("[data-touch-mode]"));
        run.shot("modes");
        run.tap(&format!("[data-touch-mode={mode}]"));
        run.run_for(Duration::from_millis(200));
        for page in pages {
            run.tap(&format!("[data-touch-tab={page}]"));
            run.run_for(Duration::from_millis(500));
            let shown = match page {
                "TCP" => "Tracks",
                "FX" => "Fx",
                "Listen" => "Play",
                page => page,
            };
            assert!(run.has(&format!("[data-session-touch={shown}]")), "{mode}: {page}");
            if page == "Mix" && mode == "Live" {
                run.tap("[data-mixer-master]");
                run.until("hidden master", Duration::from_secs(3), |run| !run.has("[data-touch-master]"));
                run.tap("[data-mixer-master]");
                run.until("pinned master", Duration::from_secs(3), |run| run.has("[data-touch-master]"));
                if let Some((x, y, w, h)) = run.window().find("[data-mixer-overview]") {
                    run.harness.point_at("Phone", (x + 2., y + h / 2.)).unwrap();
                    run.harness.press("Phone").unwrap();
                    run.frame();
                    run.harness.point_at("Phone", (x + w - 2., y + h / 2.)).unwrap();
                    run.until("the strip in the middle", Duration::from_secs(3), |run| run.has("[data-bank-name]"));
                    run.harness.release("Phone").unwrap();
                    run.frame();
                }
            }
            run.shot(&format!("{mode}-{page}"));
            if page == "Listen" && mode == "Live" {
                shows_page(run);
            }
        }
    }
    for shown in [false, true] {
        run.tap("[data-touch=position]");
        run.run_for(Duration::from_millis(200));
        assert_eq!(run.has("[data-touch=play]"), shown, "the transport");
    }
}

/// The performer's page and the Show page it opens, this engine having no
/// sound card: every button in sight takes its own press.
fn shows_page(run: &mut Run) {
    super::uncovered::all_pressable(run.window(), "data-perform", &["vamp", "repeat", "skip", "call"]);
    run.tap("[data-perform=show]");
    run.until("the Show page", Duration::from_secs(5), |run| run.has("[data-show=enter]"));
    run.shot("Live-Show");
    super::uncovered::all_pressable(run.window(), "data-show", &["back", "enter", "check", "record", "marker"]);
    run.tap("[data-show=back]");
    run.until("the performer's page", Duration::from_secs(5), |run| run.has("[data-perform=vamp]"));
    // Both are in More too, whatever page it's opened over.
    run.tap("[data-touch-tab=Mix]");
    run.tap("[data-touch=more]");
    run.until("More", Duration::from_secs(5), |run| {
        run.has("[data-touch-option=Show\u{a0}Buttons]")
    });
    run.run_for(Duration::from_millis(300));
    run.shot("Live-More");
    run.tap("[data-touch-option=Show\u{a0}Buttons]");
    run.until("Show Buttons", Duration::from_secs(5), |run| run.has("[data-show-buttons-back]"));
    run.run_for(Duration::from_millis(300));
    run.shot("Live-Show-Buttons");
    super::uncovered::all_pressable(run.window(), "data-show-learn", &["perform.play_setlist"]);
    super::uncovered::names_are_whole(run.window());
    run.tap("[data-show-buttons-back]");
    run.until("the performer's page", Duration::from_secs(5), |run| run.has("[data-perform=vamp]"));
    // From another mode they're where Live has them.
    run.tap("[data-touch=mode]");
    run.until("the modes", Duration::from_secs(5), |run| run.has("[data-touch-mode=Mix]"));
    run.tap("[data-touch-mode=Mix]");
    run.run_for(Duration::from_millis(300));
    run.tap("[data-touch=more]");
    run.until("More", Duration::from_secs(5), |run| run.has("[data-touch-option=Show]"));
    run.run_for(Duration::from_millis(300));
    run.tap("[data-touch-option=Show]");
    run.until("the Show page", Duration::from_secs(5), |run| run.has("[data-show=back]"));
    run.tap("[data-show=back]");
}

/// Settings, from under the mode button: over the whole phone, and shut again.
fn settings_and_back(run: &mut Run) {
    // Live's menu fits this phone in the combined app; Mix's is scrolled.
    run.tap("[data-touch=mode]");
    run.run_for(Duration::from_millis(200));
    run.tap("[data-touch-mode=Live]");
    run.run_for(Duration::from_millis(200));
    run.tap("[data-touch=mode]");
    run.until("the menu", Duration::from_secs(5), |run| run.has("[data-touch-menu=Settings]"));
    run.tap("[data-touch-menu=Settings]");
    run.until("Settings", Duration::from_secs(5), |run| run.has("[data-settings-drawer]"));
    run.run_for(Duration::from_millis(300));
    run.shot("settings");
    run.tap("[data-settings-shut]");
    run.run_for(Duration::from_millis(200));
    assert!(!run.has("[data-settings-drawer]"), "Settings is shut");
    assert!(run.has("[data-session-touch]"), "and the song is there again");
}

/// A computer the song is on, which is asked and never heard.
#[derive(Default)]
struct Unheard(Mutex<Vec<transport::TransportAction>>);

impl studio_engine::Away for Unheard {
    fn say(&self, say: home_machine::desk::Say) -> bool {
        if let home_machine::desk::Say::Move { action, .. } = say {
            self.0.lock().unwrap_or_else(PoisonError::into_inner).push(action);
        }
        true
    }
    fn look_at(&self, _: &media::MediaId) {}
    fn look_into(&self, _: home_machine::effects::Question) {}
}

/// The song plays on another computer and no sound of it comes: a press
/// starts it there, and the next one stops it.
fn paused_unheard(run: &mut Run) {
    use transport::TransportAction::{Play, Stop};
    let there = std::sync::Arc::new(Unheard::default());
    run.harness.engine.go_elsewhere(there.clone());
    run.run_for(Duration::from_millis(300));
    there.0.lock().unwrap_or_else(PoisonError::into_inner).clear();
    for _ in 0..2 {
        run.tap("[data-touch=play]");
        run.run_for(Duration::from_millis(300));
    }
    let asked = there.0.lock().unwrap_or_else(PoisonError::into_inner).clone();
    assert_eq!(asked, [Play, Stop]);
    run.harness.engine.come_home();
}

/// Another of the set's songs picked from the frame's own list, which the
/// next presses in the foot stay on.
fn another_song(run: &mut Run) {
    run.tap("[data-touch=songs]");
    run.until("the songs", Duration::from_secs(5), |run| run.has("[data-session-touch=Songs]"));
    let was = run.song();
    run.tap("[data-touch-song-open=false]");
    run.until("the song picked", Duration::from_secs(20), |run| run.song() != was);
    run.run_for(Duration::from_millis(500));
    let picked = run.song();
    for page in ["Mix", "Listen"] {
        run.tap(&format!("[data-touch-tab={page}]"));
        run.run_for(Duration::from_millis(1_000));
        let shown = if page == "Listen" { "Play" } else { page };
        assert!(run.has(&format!("[data-session-touch={shown}]")), "{page}");
        assert_eq!(run.song(), picked, "{page} is the picked song's");
    }
}

/// Everything the owner did on the phone, on `folders`' set `setlist`.
fn drive(root: &Path, folders: &library_bundle::Folders, setlist: &str) {
    let mut run = Run::open(root, folders, setlist);
    let at = |tab: &str, song: usize| format!("setlist={setlist},tab={tab},song={song}");

    run.step = "the first song's chart";
    run.until("the first song's chart", Duration::from_secs(30), |run| {
        run.has("[data-home-chart]") || run.has("[data-home-sheet-none]")
    });
    run.run_for(Duration::from_millis(300));
    let shown = run.window().tree().snapshot();
    assert!(
        !shown.contains("no field or section"),
        "the song's session didn't read for Chart:\n{shown}"
    );

    run.step = "Play on Chart";
    run.tap("[data-home-press=play-song]");
    run.until("playing", Duration::from_secs(20), |run| {
        run.harness.engine.transport.state().playing
    });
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
    run.step = "every page of the frame's foot";
    over_the_foot(&mut run);
    // A window's Settings is a window of its own.
    if cfg!(feature = "phone") {
        run.step = "Settings, opened and shut";
        settings_and_back(&mut run);
    }
    run.step = "an effect at work";
    effects::is_seen_at_work(&mut run, setlist);
    run.shot("an-effect");
    run.step = "the arrangement by finger";
    arrange::is_used_by_finger(&mut run, setlist);
    run.step = "back from FX to the same track";
    arrange::tracks_back_from_fx(&mut run);
    run.step = "the next song on the Session tab";
    run.go(&format!("setlist={setlist},set=session,tab=session,song=1"));
    run.run_for(Duration::from_millis(1500));
    run.step = "a song picked from the frame's list";
    another_song(&mut run);
    run.step = "a song elsewhere, paused unheard";
    paused_unheard(&mut run);

    run.step = "Play the set from the Overview";
    run.go(&at("overview", 0));
    if run.has("[data-home-press=play-the-set]") {
        run.tap("[data-home-press=play-the-set]");
        run.run_for(Duration::from_millis(1500));
    }
    // The phone build makes no song of the set ready ahead: a set's worth,
    // each one's references decoded whole and its lights built, grew the
    // TestFlight build 1796931749 by gigabytes and iOS stopped it.
    if !crate::PREPARE_SET {
        let ready = run.harness.engine.setlist_ready().expect("a set open");
        assert_eq!(
            (ready.songs, ready.loaded),
            (0, 0),
            "no song made ready ahead on the phone: {ready:?}"
        );
    }
    run.step = "Chart and Lyrics while the set plays";
    run.go(&at("chart", 0));
    run.go(&at("lyrics", 0));

    run.step = "Ignition";
    for tab in ["ignition", "looks", "fx"] {
        run.go(&format!("setlist={setlist},set=ignition,tab={tab},song=0"));
        run.run_for(Duration::from_millis(600));
    }

    // On a phone, a song paired with no venue shows the rehearsal room's
    // stage, as the iPhone app did, never "No venue".
    if cfg!(feature = "phone") {
        assert!(run.has("[data-home-stage]"), "Ignition shows a stage on the phone, paired or not");
    }

    run.step = "a session of its own";
    if run.playing() {
        run.harness.transport(transport::TransportAction::Stop).expect("stopped");
    }
    run.go("place=home");
    run.until("the pill's New project", Duration::from_secs(10), |run| {
        run.has("[data-home-press=new-project-round]")
    });
    run.tap("[data-home-press=new-project-round]");
    run.run_for(Duration::from_secs(2));
    let made = std::fs::read_dir(&folders.songs)
        .expect("the songs")
        .flatten()
        .any(|entry| entry.file_name().to_string_lossy().starts_with("Untitled"));
    assert!(made, "New project made a session of its own in the songs' folder");
    let recents = run.places.recents();
    assert!(
        recents.list().iter().any(|recent| recent.title.starts_with("Untitled")),
        "and it's first in the recent projects: {recents:?}"
    );
}

#[test]
fn the_phones_recital_never_panics_on_the_made_up_set() {
    super::common::by_itself("phone::the_phones_recital_never_panics_on_the_made_up_set", || {
        let root = tempfile::tempdir().expect("a folder");
        let (folders, setlist) = library(root.path(), None);
        drive(root.path(), &folders, &setlist);
        if let Some(recital) = std::env::var_os("STUDIO_IOS_RECITAL") {
            let root = tempfile::tempdir().expect("a folder");
            let (folders, setlist) = library(root.path(), Some(Path::new(&recital)));
            drive(root.path(), &folders, &setlist);
        }
    });
}

/// This process's resident memory, MB (Linux; 0 elsewhere).
fn resident_mb() -> f64 {
    let pages = std::fs::read_to_string("/proc/self/statm")
        .ok()
        .and_then(|text| text.split_whitespace().nth(1)?.parse::<f64>().ok());
    pages.map_or(0.0, |pages| pages * 4096.0 / 1_048_576.0)
}

/// A phone is stopped for its memory (iOS's jetsam: no crash report, no
/// crash file) long before a song ends if playing grows it: the
/// TestFlight build 1796931749 grew ~60 MB a second playing the recital
/// and was killed. On the recital (`STUDIO_IOS_RECITAL`), the phone's
/// window and engine (`--features phone`) play and hold their memory, song
/// after song. The process's memory: run alone
/// (`-- --ignored --test-threads=1 holds_its_memory`).
#[test]
#[ignore = "measures the whole process's memory: run alone"]
fn playing_the_recital_holds_its_memory() {
    let Some(recital) = std::env::var_os("STUDIO_IOS_RECITAL") else {
        eprintln!("STUDIO_IOS_RECITAL unset: no recital to play");
        return;
    };
    let root = tempfile::tempdir().expect("a folder");
    let (folders, setlist) = library(root.path(), Some(Path::new(&recital)));
    let mut run = Run::open(root.path(), &folders, &setlist);
    run.step = "the recital playing";
    run.until("the first song's chart", Duration::from_secs(30), |run| {
        run.has("[data-home-chart]") || run.has("[data-home-sheet-none]")
    });
    run.tap("[data-home-press=play-song]");
    run.until("playing", Duration::from_secs(30), |run| {
        run.harness.engine.transport.state().playing
    });
    run.run_for(Duration::from_secs(2));
    let start = resident_mb();
    let mut most = start;
    for n in 0..15 {
        run.run_for(Duration::from_secs(1));
        most = most.max(resident_mb());
        eprintln!("playing {n}s: {:.0} MB ({:+.0})", resident_mb(), resident_mb() - start);
    }
    assert!(most - start < 150.0, "playing the recital grew {:.0} MB in 15 s", most - start);
    // Song after song: each one's memory let go for the next's, so the
    // second four songs add nothing to what the first four took.
    run.step = "song after song";
    let mut after = Vec::new();
    for _ in 0..8 {
        run.tap("[data-home-press=next]");
        let mut most = 0.0_f64;
        for _ in 0..4 {
            run.run_for(Duration::from_secs(1));
            most = most.max(resident_mb());
        }
        eprintln!("a song on: {most:.0} MB ({:+.0})", most - start);
        after.push(most);
    }
    let (four, eight) = (after[3], after[7]);
    assert!(
        eight - four < 100.0,
        "songs 5 to 8 grew the recital {:.0} MB more than songs 1 to 4 had ({:.0} MB)",
        eight - four,
        four - start
    );
}

#[test]
#[ignore]
fn home_walk() {
    let root = tempfile::tempdir().unwrap();
    let (folders, setlist) = library(root.path(), None);
    for name in [
        "Glass Coast/First Light",
        "Glass Coast/Open Water",
        "Glass Coast/After Rain",
        "Glass Coast/Extras/Field Notes",
        "North Pier/Tide",
        "North Pier/Anchor",
    ] {
        let dir = folders.songs.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("{}.session", dir.file_name().unwrap().to_string_lossy())), "").unwrap();
    }
    let takes = "Takes from a very long evening on the pier with the full live band and extra microphones";
    for n in 1..=200 {
        let folder = folders.songs.join(format!("North Pier/{takes}/Take {n:03}"));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(format!("Take {n:03}.session")), "").unwrap();
    }
    let width = if std::env::var_os("STUDIO_HOME_NARROW").is_some() {
        360
    } else {
        SCREEN.0
    };
    let mut run = Run::sized(root.path(), &folders, &setlist, (width, SCREEN.1));
    let capture = |run: &mut Run, name: &str| {
        run.run_for(Duration::from_millis(400));
        run.shot(name);
        let Some(to) = std::env::var_os("STUDIO_SHOTS").map(PathBuf::from) else {
            return;
        };
        std::fs::write(to.join(format!("{name}.txt")), run.window().tree().snapshot()).unwrap();
    };
    run.go("place=setlists");
    capture(&mut run, "start");
    run.go("place=sessions");
    capture(&mut run, "list");
    assert!(run.has("[data-home-place=Sessions][data-home-on=page]"));
    assert!(!run.has("[data-library-resume]"));
    run.tap("[data-home-place=Home]");
    assert!(run.has("[data-home-place=Home][data-home-on=page]"));
    capture(&mut run, "home");
    run.tap("[data-home-place=Sessions]");
    run.tap("[data-library-recent]");
    assert!(run.has("[data-library-back]"));
    assert!(!run.has("[data-library-folder]"));
    assert!(run.has("[data-home-session]"));
    run.tap("[data-library-back]");
    run.tap("[data-library-folder=Glass\u{a0}Coast]");
    capture(&mut run, "album");
    assert!(run.has("[data-home-place=Sessions][data-home-on=page]"));
    run.tap("[data-library-find]");
    assert!(run.has("[data-library-search]"));
    run.tap("[data-library-back]");
    run.tap("[data-library-back]");
    run.tap("[data-home-place=Setlists]");
    capture(&mut run, "sets");
    assert!(run.has("[data-library-add]"));
    run.tap("[data-library-find]");
    assert!(run.has("[data-library-search]"));
    run.tap("[data-library-back]");
    run.tap("[data-home-setlist=Sunday\u{a0}Morning]");
    capture(&mut run, "song");
    assert!(!run.has("[data-home-foot]"));
    run.tap("[data-touch=leave]");
    capture(&mut run, "back");
    assert!(run.has("[data-home-place=Setlists][data-home-on=page]"));
    if !run.playing() {
        run.tap("[data-library-play]");
        run.until("playback", Duration::from_secs(3), Run::playing);
    }
    run.tap("[data-home-place=Home]");
    capture(&mut run, "home-playing");
    assert!(run.playing());
    run.tap("[data-home-place=Sessions]");
    capture(&mut run, "local");
    assert!(run.playing());
    run.tap("[data-library-play]");
    run.until("stop", Duration::from_secs(3), |run| !run.playing());
    assert!(run.has("[data-library-play]"));
    assert!(!run.has("[data-touch=play]"));
    run.tap("[data-library-resume]");
    run.harness.engine.go_elsewhere(std::sync::Arc::new(Unheard::default()));
    capture(&mut run, "remote-song");
    run.tap("[data-touch=leave]");
    capture(&mut run, "remote");
    run.harness.engine.come_home();
    run.tap("[data-library-folder=North\u{a0}Pier]");
    capture(&mut run, "long-name");
    run.tap("[data-library-folder]");
    capture(&mut run, "many");
    assert_eq!(
        run.window()
            .tree()
            .elements
            .iter()
            .filter(|element| element.attr("data-home-session").is_some_and(|name| name.starts_with("Take ")))
            .count(),
        200
    );
    for selector in ["[data-library-find]", "[data-library-add]", "[data-touch=position]"] {
        let (x, _, w, _) = run.window().find(selector).unwrap();
        assert!(x >= 0. && x + w <= width as f32, "{selector} fits");
    }
    let row = "[data-home-session=Take\u{a0}008]";
    let before = run.window().middle(row).unwrap();
    run.harness.point_at("Phone", (170., 380.)).unwrap();
    run.harness.wheel("Phone", 5., Default::default()).unwrap();
    run.run_for(Duration::from_millis(250));
    let scrolled = run.window().middle(row).unwrap();
    assert!(scrolled.1 < before.1, "the list scrolled");
    run.tap("[data-home-place=Setlists]");
    run.tap("[data-home-place=Sessions]");
    assert_eq!(run.window().middle(row), Some(scrolled));
    run.tap("[data-library-resume]");
    run.tap("[data-touch-tab=Arrange]");
    run.tap("[data-touch=more]");
    run.tap("[data-touch=sessions]");
    run.run_for(Duration::from_millis(250));
    assert_eq!(run.window().middle(row), Some(scrolled));
    run.harness.point_at("Phone", (170., 380.)).unwrap();
    run.harness.wheel("Phone", 1000., Default::default()).unwrap();
    capture(&mut run, "end");
    let (_, top, _, height) = run.window().find("[data-home-session=Take\u{a0}200]").unwrap();
    let (_, resume, _, line) = run.window().find("[data-library-resume]").unwrap();
    let (_, foot, _, _) = run.window().find("[data-home-pill]").unwrap();
    assert!(top + height <= resume && resume + line <= foot);
    run.tap("[data-library-resume]");
    assert!(run.has("[data-session-touch=Arrange]"));
    run.tap("[data-touch=more]");
    run.tap("[data-touch=sessions]");
    run.tap("[data-library-back]");
    run.tap("[data-library-back]");
    run.tap("[data-home-session=Harbor\u{a0}Lights]");
    run.until("a local session", Duration::from_secs(5), |run| run.has("[data-touch=leave]"));
    run.tap("[data-touch=leave]");
    assert!(run.has("[data-library-resume]"));
}

#[test]
#[ignore = "uses the phone window's process environment, run alone"]
fn mixer_layout_on_phone() {
    let root = tempfile::tempdir().expect("a folder");
    let (folders, setlist) = library(root.path(), None);
    let mut run = Run::open(root.path(), &folders, &setlist);
    run.go(&format!("setlist={setlist},set=session,tab=mixer,song=0"));
    run.until("the master", Duration::from_secs(20), |run| run.has("[data-touch-master]"));
    run.run_for(Duration::from_millis(500));
    run.shot("a73-926-phone");
    run.harness.join_on("Desk", "Mix").expect("a second desk");
    run.run_for(Duration::from_millis(400));
    let peer = &run.harness.people[1].studio;
    peer.borrow_mut().hold_mixer(vec![automation_writing::UnderWay {
        address: parameters::Address::new(parameters::Holder::Master, parameters::strip::VOLUME),
        held: Some(0.5),
        pass: None,
        values: Vec::new(),
    }]);
    run.until("peer hand", Duration::from_secs(8), |r| {
        r.harness.people[0]
            .studio
            .borrow()
            .others()
            .iter()
            .any(|d| !d.presence.mixer.is_empty())
    });
    run.run_for(Duration::from_millis(250));
    run.shot("a73-930-phone");
}
