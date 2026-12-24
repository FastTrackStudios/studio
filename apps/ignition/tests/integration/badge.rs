//! One Live · Queued · Blind badge (docs/ignition/concepts.md, "Live,
//! Queued, Blind; GO and BACK": one badge, top right only), on the recital
//! at a phone's size: the set opened, Open into Ignition's view, and on
//! each of its tabs (Ignition, Looks, FX, Rig) exactly one control that
//! shows or changes the view, before and after it's changed to Blind.
//!
//! The recital is the owner's library, named by `IGNITION_RECITAL` (a
//! folder with Songs/ and Setlists/) and copied; without it the test says
//! so and passes.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use setlist::SetlistStore as _;
use studio::harness::{Harness, Mode, Options};

/// The phone's screen, points (an iPhone 16 Pro).
const SCREEN: (u32, u32) = (402, 874);

/// What marks a control showing the view: the badge, the old pages' own,
/// and the view chips the feed once had.
const VIEW_MARKS: [&str; 3] = ["data-console-press=badge", "data-live-press=badge", "data-live-view"];

const BADGE: &str = "[data-console-press=badge]";

/// The view's words, as any of those controls draws them.
const VIEW_WORDS: [&str; 3] = ["live", "queued", "blind"];

struct Run {
    harness: Harness,
    step: String,
}

impl Run {
    fn frame(&mut self) {
        self.harness.frames(1);
    }

    fn until(&mut self, what: &str, most: Duration, done: impl Fn(&Run) -> bool) {
        let until = Instant::now() + most;
        loop {
            self.frame();
            if done(self) {
                return;
            }
            assert!(
                Instant::now() < until,
                "{}: {what} never came; showing the view:\n{}",
                self.step,
                self.view_controls().join("\n")
            );
        }
    }

    fn has(&self, selector: &str) -> bool {
        self.harness.people[0].window.find(selector).is_some()
    }

    fn tap(&mut self, selector: &str) {
        let at = self.harness.people[0]
            .window
            .middle(selector)
            .unwrap_or_else(|| panic!("{}: nothing at {selector}", self.step));
        self.harness.point_at("Phone", at).expect("the phone's window");
        self.harness.press("Phone").expect("pressed");
        self.harness.release("Phone").expect("let go");
        self.frame();
    }

    /// The bottom bar's button `word`, pressed, and its page there.
    fn go_to(&mut self, word: &str) {
        let tree = self.harness.people[0].window.tree();
        let said = tree
            .elements
            .iter()
            .filter(|element| element.shown.3 > 0.0 && element.text == word && element.shown.1 > 780.0);
        let (x, y, w, h) = said
            .map(|element| element.shown)
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap_or_else(|| panic!("{}: no {word} at the bottom", self.step));
        self.harness
            .point_at("Phone", (x + w / 2.0, y + h / 2.0))
            .expect("the phone's window");
        self.harness.press("Phone").expect("pressed");
        self.harness.release("Phone").expect("let go");
        let page = word.to_lowercase();
        self.until(word, Duration::from_secs(10), |run| run.has(&format!("[data-page-shown={page}]")));
    }

    /// A press held `held` long, as the badge wants.
    fn hold(&mut self, selector: &str, held: Duration) {
        let Some(at) = self.harness.people[0].window.middle(selector) else {
            if let Some(folder) = std::env::var_os("IGNITION_SHOTS").map(PathBuf::from) {
                let picture = self.harness.people[0].window.pixels();
                headless_window::write_png(&folder.join("missing.png"), &picture).expect("the picture saved");
            }
            panic!(
                "{}: nothing at {selector}; showing the view:\n{}",
                self.step,
                self.view_controls().join("\n")
            );
        };
        self.harness.point_at("Phone", at).expect("the phone's window");
        self.harness.press("Phone").expect("pressed");
        let until = Instant::now() + held;
        while Instant::now() < until {
            self.frame();
        }
        self.harness.release("Phone").expect("let go");
        self.frame();
    }

    /// Every control on screen that shows the view, by its mark, and every
    /// other element whose own words are the view's: one line each.
    fn view_controls(&self) -> Vec<String> {
        let tree = self.harness.people[0].window.tree();
        tree.elements
            .iter()
            .filter(|element| element.shown.2 > 0.0 && element.shown.3 > 0.0)
            .filter(|element| {
                VIEW_MARKS.iter().any(|mark| match mark.split_once('=') {
                    Some((name, value)) => element.attr(name) == Some(value),
                    None => element.attr(mark).is_some(),
                })
            })
            .map(|element| format!("{:?} {:?}", element.attrs, element.text))
            .collect()
    }

    /// Elements shown whose own text is a view's name, any case.
    fn view_words(&self) -> Vec<String> {
        let tree = self.harness.people[0].window.tree();
        tree.elements
            .iter()
            .filter(|element| element.shown.2 > 0.0 && element.shown.3 > 0.0)
            .filter(|element| {
                let words = element.text.to_lowercase();
                VIEW_WORDS
                    .iter()
                    .any(|view| words == *view || words.starts_with(&format!("{view} ·")))
            })
            .map(|element| format!("{:?} {:?}", element.attrs, element.text))
            .collect()
    }

    /// Exactly one control showing the view, on this tab; the tab saved
    /// as a picture when `IGNITION_SHOTS` names a folder.
    fn one_badge(&mut self, tab: &str) {
        if let Some(folder) = std::env::var_os("IGNITION_SHOTS").map(PathBuf::from) {
            let picture = self.harness.people[0].window.pixels();
            let file = folder.join(format!("{}-{tab}.png", self.step.to_lowercase()));
            headless_window::write_png(&file, &picture).expect("the picture saved");
        }
        let controls = self.view_controls();
        assert_eq!(
            controls.len(),
            1,
            "{}: on {tab}, one Live · Queued · Blind control, not:\n{}",
            self.step,
            controls.join("\n")
        );
        let words = self.view_words();
        assert!(
            words.len() <= 1,
            "{}: on {tab}, the view's name drawn once, not:\n{}",
            self.step,
            words.join("\n")
        );
    }
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("made");
    for entry in std::fs::read_dir(from).expect("read") {
        let entry = entry.expect("an entry");
        let target = to.join(entry.file_name());
        if entry.file_type().expect("a type").is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).expect("copied");
        }
    }
}

#[test]
fn every_ignition_tab_has_one_live_queued_blind_badge() {
    let _turn = super::one_launch_at_a_time();
    let Some(recital) = std::env::var_os("IGNITION_RECITAL").map(PathBuf::from) else {
        eprintln!("IGNITION_RECITAL isn't set: the recital isn't opened");
        return;
    };
    let root = tempfile::tempdir().expect("a folder");
    let library = root.path().join("library");
    copy_tree(&recital, &library);
    let folders = library_bundle::Folders::in_root(&library);
    let store = studio_assembly::setlist_store(folders.songs.clone(), folders.setlists.clone());
    let set = store
        .setlists()
        .setlists()
        .next()
        .map(|set| set.id.clone())
        .expect("the recital's set");
    let follow = root.path().join("home-at");
    std::fs::write(&follow, format!("setlist={}", set.0)).expect("the place to start");
    // SAFETY of the call: the in-process launches take turns
    // (`super::one_launch_at_a_time`), and it is set before the launch that reads it.
    unsafe { std::env::set_var("STUDIO_LAUNCHER_FOLLOW", &follow) };
    studio::launch::act_as(studio::launch::Product::Ignition);
    let env = |name: &str| match name {
        studio_config::ENV_SONGS => Some(folders.songs.display().to_string()),
        studio_config::ENV_SETLISTS => Some(folders.setlists.display().to_string()),
        _ => None,
    };
    let platform = studio_config::Platform {
        config_dir: None,
        data_dir: Some(library.clone()),
        home_dir: None,
    };
    let config = studio_config::load(&env, &platform, &|_| Ok(None)).expect("the configuration");
    let places = Rc::new(studio::launcher::Places::of(&config, Some(&library), &|_| None));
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
        shell: true,
        home: Some(places),
        ..Options::default()
    };
    let mut harness = Harness::open(&first, options).expect("the engine opens a song");
    harness.engine.open_library(&config);
    harness.join("Phone").expect("the phone's window");
    harness
        .setlist(
            &folders.songs.display().to_string(),
            &folders.setlists.display().to_string(),
            &set.0,
        )
        .expect("the recital opened");
    let mut run = Run {
        harness,
        step: "Open Ignition".to_owned(),
    };

    run.until("the live page", Duration::from_secs(30), |run| {
        run.has("[data-page-shown=busk] [data-console]")
    });

    run.step = "Busk".to_owned();
    run.one_badge("Busk");
    for page in ["Show", "Looks", "FX", "Rig"] {
        run.go_to(page);
        run.one_badge(page);
        assert!(run.has("[data-view=Live]"), "{page}: live");
    }

    // Blind, from the live page's badge: a tap only hints; held, it moves
    // on. Still one badge, on every page, the page ringed.
    run.step = "Blind".to_owned();
    run.go_to("Busk");
    run.tap(BADGE);
    for _ in 0..30 {
        run.frame();
    }
    assert!(run.has("[data-view=Live]"), "a tap doesn't change the view");
    for _ in 0..2 {
        run.hold(BADGE, Duration::from_millis(900));
    }
    run.until("Blind", Duration::from_secs(5), |run| run.has("[data-view=Blind]"));
    run.one_badge("Busk");
    for page in ["Show", "Looks", "FX", "Rig"] {
        run.go_to(page);
        run.one_badge(page);
        assert!(run.has("[data-view=Blind]"), "{page}: Blind rings the page");
    }
}
