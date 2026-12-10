//! The whole window (`Phone`), driven as a finger would on a setlist: Play,
//! Chart and Lyrics, a seek on the chart and on the song bar, the song
//! before and after (pressed faster than songs load), the now-playing bar,
//! the Session tabs, Play the set. A release build aborts on a panic on
//! any thread, so any panic here, on any thread, is the crash.
//!
//! On the made-up library always; on a real show too when
//! `STUDIO_IOS_RECITAL` names a library folder (its `Songs/` and
//! `Setlists/`, copied first: never written), opening the set named by
//! `STUDIO_IOS_RECITAL_SET` (else "JT's Senior Recital").

use std::cell::RefCell;
use std::path::Path;
use std::sync::{Mutex, Once, PoisonError};
use std::time::{Duration, Instant};

use launcher_model::navigation::{Tab, Where};

use super::*;
use crate::engine::PhoneEngine;

type Go = Box<dyn FnMut(Where)>;

thread_local! {
    // layout:allow(static) what the window hands the test once mounted
    static HANDED: RefCell<Option<(Signal<Where>, Go, PhoneEngine)>> = RefCell::new(None);
}

/// Where the window is, how it goes elsewhere (as the pill does), and its
/// engine: handed to the test once mounted.
pub(super) fn hand_over(at: Signal<Where>, go: impl FnMut(Where) + 'static, phone: PhoneEngine) {
    use_hook(move || HANDED.with(|handed| *handed.borrow_mut() = Some((at, Box::new(go), phone))));
}

/// Every panic on any thread since the tests began: the thread and the words.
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

/// Every panic but the stage's own on a machine with no GPU (a test box's:
/// a phone always has one) and those `crash`'s tests raise on purpose
/// (they run beside these).
fn panics() -> Vec<String> {
    PANICS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .filter(|panic| !panic.contains("Unable to find a GPU") && !panic.starts_with("[crash::tests::"))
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

/// A library in a folder of its own: the made-up one, or `recital`'s copied.
fn library(recital: Option<&Path>) -> (tempfile::TempDir, library::Folders, String) {
    let root = tempfile::tempdir().expect("a folder");
    let folders = library::Folders::in_root(root.path());
    let name = match recital {
        Some(from) => {
            copy_tree(&from.join("Songs"), &folders.songs);
            copy_tree(&from.join("Setlists"), &folders.setlists);
            std::env::var("STUDIO_IOS_RECITAL_SET").unwrap_or_else(|_| "JT's Senior Recital".to_owned())
        }
        None => {
            library::give_made_up(&folders, today_days()).expect("the made-up library");
            library::MADE_UP_SET.to_owned()
        }
    };
    (root, folders, name)
}

/// The window, on the phone's size, its own clock (real time: the engine
/// plays in it).
struct Run {
    window: headless_window::Headless,
    began: Instant,
    step: &'static str,
}

impl Run {
    fn open(folders: library::Folders, setlist: &str, tab: Tab) -> Run {
        record_panics();
        PANICS.lock().unwrap_or_else(PoisonError::into_inner).clear();
        let opening = Opening { setlist: Some(setlist.to_owned()), tab: Some(tab), ..Opening::default() };
        GIVEN.with(|slot| *slot.borrow_mut() = Some(Given { folders, stage: StageFiles::find(None), opening }));
        let window = headless_window::Headless::new(VirtualDom::new(root), (402, 874), 0.0);
        Run { window, began: Instant::now(), step: "opening" }
    }

    fn ms(&self) -> f64 {
        self.began.elapsed().as_secs_f64() * 1000.0
    }

    /// A frame: what's due run, laid out, and its scene built (the custom
    /// widgets drawn, as the window's paint does); a panic said.
    fn frame(&mut self) {
        let ms = self.ms();
        self.window.settle(ms);
        let _ = self.window.frame_cost(ms);
        let panics = panics();
        assert!(panics.is_empty(), "{}: the app panicked (a crash on the phone):\n{}", self.step, panics.join("\n"));
    }

    /// Frames for `long`, at 60 a second.
    fn run_for(&mut self, long: Duration) {
        let until = Instant::now() + long;
        while Instant::now() < until {
            self.frame();
            std::thread::sleep(Duration::from_millis(16));
        }
        self.frame();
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
            std::thread::sleep(Duration::from_millis(16));
        }
    }

    /// A tap on what `selector` finds.
    fn tap(&mut self, selector: &str) {
        let at = self.window.middle(selector).unwrap_or_else(|| panic!("{}: nothing at {selector}", self.step));
        let ms = self.ms();
        self.window.down(at, ms);
        self.window.up(at, ms + 1.0);
        self.frame();
    }

    fn at(&mut self) -> Where {
        self.window.in_runtime(|| HANDED.with(|handed| handed.borrow().as_ref().map(|(at, ..)| at.peek().clone()).expect("mounted")))
    }

    /// Elsewhere, as the pill goes.
    fn go(&mut self, to: impl FnOnce(&Where) -> Where) {
        let next = to(&self.at());
        self.window.in_runtime(|| HANDED.with(|handed| (handed.borrow_mut().as_mut().expect("mounted").1)(next)));
        self.frame();
    }

    fn tab(&mut self, tab: Tab) {
        self.go(|at| at.show_tab(tab));
    }

    fn phone(&mut self) -> PhoneEngine {
        HANDED.with(|handed| handed.borrow().as_ref().map(|(.., phone)| phone.clone()).expect("mounted"))
    }
}

/// Everything the owner did on the phone, on `folders`' set `setlist`.
fn drive(folders: library::Folders, setlist: &str) {
    let mut run = Run::open(folders, setlist, Tab::Chart);
    run.until("the first song's chart", Duration::from_secs(20), |run| run.window.find("[data-home-chart]").is_some() || run.window.find("[data-home-sheet-none]").is_some_and(|_| !run.window.tree().snapshot().contains("Loading")));
    run.run_for(Duration::from_millis(300));
    let shown = run.window.tree().snapshot();
    assert!(!shown.contains("no field or section"), "the song's session didn't read for Chart:\n{shown}");

    run.step = "Play on Chart";
    run.tap("[data-home-press=play-song]");
    run.until("playing", Duration::from_secs(20), |run| run.phone().now().playing);
    run.run_for(Duration::from_millis(800));

    run.step = "Lyrics, playing";
    run.tab(Tab::Lyrics);
    run.run_for(Duration::from_millis(600));
    run.step = "Chart again, playing";
    run.tab(Tab::Chart);
    run.run_for(Duration::from_millis(600));

    run.step = "a seek on the chart";
    if run.window.find("[data-engraved-press]").is_some() {
        run.tap("[data-engraved-press]");
        run.run_for(Duration::from_millis(600));
    }
    run.step = "a seek on the song bar";
    if run.window.find("[data-home-progress]").is_some() {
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
        run.frame();
    }
    run.go(|at| at.step_song(1, usize::MAX));
    run.tab(Tab::Lyrics);
    run.tap("[data-home-press=previous]");
    run.tab(Tab::Chart);
    run.run_for(Duration::from_secs(3));
    let phone = run.phone();
    run.until("the presses done", Duration::from_secs(30), |_| !phone.busy());
    run.run_for(Duration::from_millis(500));

    run.step = "the now-playing bar";
    run.tab(Tab::Overview);
    run.run_for(Duration::from_millis(300));
    if run.window.find("[data-home-now-playing]").is_some() {
        run.tap("[data-home-press=now-toggle]");
        run.run_for(Duration::from_millis(300));
        run.tap("[data-home-press=now-toggle]");
        run.run_for(Duration::from_millis(300));
        run.tap("[data-home-press=now-next]");
        run.run_for(Duration::from_millis(300));
        run.tap("[data-home-press=now-previous]");
        run.run_for(Duration::from_millis(300));
        run.tap("[data-home-press=now-playing]");
        run.run_for(Duration::from_millis(800));
    }
    run.until("the presses done", Duration::from_secs(30), |_| !phone.busy());

    for tab in [Tab::Session, Tab::Mixer, Tab::SessionFx, Tab::Editor, Tab::Session] {
        run.step = "the Session tabs";
        run.tab(tab);
        run.run_for(Duration::from_millis(800));
    }
    run.step = "the next song on the Session tab";
    run.go(|at| at.step_song(1, usize::MAX));
    run.run_for(Duration::from_millis(1500));

    run.step = "Play the set from the Overview";
    run.tab(Tab::Overview);
    run.run_for(Duration::from_millis(300));
    if run.window.find("[data-home-press=play-the-set]").is_some() {
        run.tap("[data-home-press=play-the-set]");
        run.run_for(Duration::from_millis(1500));
    }
    run.step = "Chart and Lyrics while the set plays";
    run.tab(Tab::Chart);
    run.run_for(Duration::from_millis(800));
    run.tab(Tab::Lyrics);
    run.run_for(Duration::from_millis(800));
    run.until("the presses done", Duration::from_secs(30), |_| !phone.busy());
    let refused = phone.refusals();
    eprintln!("refused along the way: {refused:?}");
}

#[test]
fn play_chart_lyrics_seek_songs_and_session_tabs_never_panic_on_the_made_up_set() {
    let (_root, folders, setlist) = library(None);
    drive(folders, &setlist);
}

#[test]
fn play_chart_lyrics_seek_songs_and_session_tabs_never_panic_on_a_real_show() {
    let Some(recital) = std::env::var_os("STUDIO_IOS_RECITAL") else {
        eprintln!("STUDIO_IOS_RECITAL unset: no real show to drive");
        return;
    };
    let (_root, folders, setlist) = library(Some(Path::new(&recital)));
    drive(folders, &setlist);
}

/// The launch of a build over a phone an earlier build filled: `old` (an
/// earlier build's bundled `library/`) given first, as that build did, a
/// session edited on the phone and a crash file left behind when `edited`,
/// then `new` (this build's) given as `main` gives it, then the window
/// opened on the recital: Chart, Play, the Ignition pages. Any panic is the
/// crash.
fn upgrade(old: &Path, new: &Path, edited: bool) {
    record_panics();
    let root = tempfile::tempdir().expect("a folder");
    let folders = library::Folders::in_root(root.path());
    library::refresh_bundled(&folders, old, "20261209-000000").expect("the earlier build's library given");
    if edited {
        let song = std::fs::read_dir(&folders.songs).expect("songs").flatten().next().expect("a song").path();
        let file = library::session_file(&song).expect("a session");
        let text = std::fs::read_to_string(&file).expect("reads");
        std::fs::write(&file, format!("{text}\n")).expect("an edit on the phone");
        std::fs::write(root.path().join("crash-20261210T120000Z.txt"), "build: earlier\nthread: main\npanicked at somewhere\n").expect("a crash file");
    }
    let done = library::refresh_bundled(&folders, new, "20261210-000000").expect("this build's library given");
    eprintln!("refreshed: {done:?}");
    eprintln!("crash files sent: {}", crate::crash::report(root.path(), false));
    assert!(library::give_made_up(&folders, today_days()).is_ok());
    let setlist = std::env::var("STUDIO_IOS_RECITAL_SET").unwrap_or_else(|_| "JT's Senior Recital".to_owned());
    let mut run = Run::open(folders, &setlist, Tab::Chart);
    run.step = "the first song's chart, after the update";
    run.until("the first song's chart", Duration::from_secs(30), |run| run.window.find("[data-home-chart]").is_some() || run.window.find("[data-home-sheet-none]").is_some_and(|_| !run.window.tree().snapshot().contains("Loading")));
    run.run_for(Duration::from_millis(500));
    run.step = "Play on Chart, after the update";
    run.tap("[data-home-press=play-song]");
    run.until("playing", Duration::from_secs(30), |run| run.phone().now().playing);
    run.run_for(Duration::from_millis(800));
    for tab in [Tab::Ignition, Tab::LightMacros, Tab::Looks, Tab::LightFx, Tab::LightColours, Tab::Rig, Tab::Cues, Tab::Ignition] {
        run.step = "the Ignition pages, after the update";
        run.tab(tab);
        run.run_for(Duration::from_millis(800));
    }
    run.step = "the next song on Ignition";
    run.go(|at| at.step_song(1, usize::MAX));
    run.run_for(Duration::from_secs(2));
    let phone = run.phone();
    run.until("the presses done", Duration::from_secs(30), |_| !phone.busy());
    eprintln!("refused along the way: {:?}", phone.refusals());
}

/// `STUDIO_IOS_UPGRADE_FROM` and `STUDIO_IOS_UPGRADE_TO`: two builds'
/// `library/` folders (the .app's), read only.
fn upgrade_libraries() -> Option<(std::path::PathBuf, std::path::PathBuf)> {
    let from = std::env::var_os("STUDIO_IOS_UPGRADE_FROM")?;
    let to = std::env::var_os("STUDIO_IOS_UPGRADE_TO")?;
    Some((from.into(), to.into()))
}

#[test]
fn a_phone_an_earlier_build_filled_launches_this_one_without_a_panic() {
    let Some((old, new)) = upgrade_libraries() else {
        eprintln!("STUDIO_IOS_UPGRADE_FROM/TO unset: no upgrade to launch");
        return;
    };
    upgrade(&old, &new, false);
}

#[test]
fn a_phone_with_its_own_edits_and_a_crash_file_launches_this_build_without_a_panic() {
    let Some((old, new)) = upgrade_libraries() else {
        eprintln!("STUDIO_IOS_UPGRADE_FROM/TO unset: no upgrade to launch");
        return;
    };
    upgrade(&old, &new, true);
}
