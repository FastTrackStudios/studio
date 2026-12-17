//! Ignition on a phone-sized window, in process, as Ignition: a lighting
//! application, nothing in front of it (owner, 2026-12-15). A setlist
//! opens straight on Ignition's live page (no Home, no Overview, no Open,
//! no Back); Ignition · Looks · FX · Rig are its one set of tabs; the set is
//! loaded from inside the view, by its name in the foot (the sets sheet:
//! each setlist and Realtime). None of Session's pages (Chart, Lyrics,
//! Teams, Notes, Listen) are there. On the made-up library.

use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use studio::harness::{Harness, Mode, Options};

/// The phone's screen, points (an iPhone 16 Pro).
const SCREEN: (u32, u32) = (402, 874);

struct Run {
    harness: Harness,
    step: &'static str,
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
            assert!(Instant::now() < until, "{}: {what} never came; on screen:\n{}", self.step, self.home_marks());
        }
    }

    /// What Home shows, for a failure: each element's `data-home-*` and
    /// `aria-current`-free text, one per line.
    fn home_marks(&self) -> String {
        let tree = self.harness.people[0].window.tree();
        tree.elements
            .iter()
            .filter(|element| element.shown.2 > 0.0 && element.attrs.iter().any(|(name, value)| name.starts_with("data-home") && !value.is_empty()))
            .map(|element| format!("{:?} {}", element.attrs, element.text))
            .take(60)
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn has(&self, selector: &str) -> bool {
        self.harness.people[0].window.find(selector).is_some()
    }

    fn tap(&mut self, selector: &str) {
        let at = self.harness.people[0].window.middle(selector).unwrap_or_else(|| panic!("{}: nothing at {selector}", self.step));
        self.harness.point_at("Phone", at).expect("the phone's window");
        self.harness.press("Phone").expect("pressed");
        self.harness.release("Phone").expect("let go");
        self.frame();
    }

    /// The shown element whose `name` attribute is `value`: its text and
    /// attributes.
    fn element(&self, name: &str, value: &str) -> Option<(String, Vec<(String, String)>)> {
        let tree = self.harness.people[0].window.tree();
        tree.elements
            .iter()
            .find(|element| element.shown.2 > 0.0 && element.attrs.iter().any(|(n, v)| n == name && v == value))
            .map(|element| (element.text.clone(), element.attrs.clone()))
    }

    /// The shown element whose `name` attribute is `value`, pressed in its
    /// middle (a value a selector can't quote: a name with spaces).
    fn tap_where(&mut self, name: &str, value: &str) {
        let tree = self.harness.people[0].window.tree();
        let (x, y, w, h) = tree
            .elements
            .iter()
            .find(|element| element.shown.2 > 0.0 && element.attrs.iter().any(|(n, v)| n == name && v == value))
            .map(|element| element.shown)
            .unwrap_or_else(|| panic!("{}: nothing with {name}={value}", self.step));
        self.harness.point_at("Phone", (x + w / 2.0, y + h / 2.0)).expect("the phone's window");
        self.harness.press("Phone").expect("pressed");
        self.harness.release("Phone").expect("let go");
        self.frame();
    }

    /// Whether the foot's set button names `name`.
    fn set_button_says(&self, name: &str) -> bool {
        self.element("data-home-set-open", name).is_some()
    }

    /// The tab the pill says is showing.
    fn showing(&self, tab: &str) -> bool {
        self.has(&format!("[data-home-tab={tab}][data-home-on=page]"))
    }
}

fn open(root: &Path) -> Run {
    let folders = library_bundle::Folders::in_root(root);
    let store = studio_assembly::setlist_store(folders.songs.clone(), folders.setlists.clone());
    library_bundle::give_made_up(&folders, launcher_model_today(), &store).expect("the made-up library");
    let set = library_bundle::setlist_named(&store, library_bundle::MADE_UP_SET).expect("the made-up set");
    // Where Ignition's launch opens it (`launch::opens_at`): the set.
    let follow = root.join("home-at");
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
        shell: true,
        home: Some(places),
        ..Options::default()
    };
    let mut harness = Harness::open(&first, options).expect("the engine opens a song");
    harness.engine.open_library(&config);
    harness.join("Phone").expect("the phone's window");
    Run { harness, step: "opening" }
}

fn launcher_model_today() -> i64 {
    launcher_model::days_of(launcher_home::today())
}

#[test]
fn a_setlist_opens_on_ignitions_live_page_and_another_is_loaded_from_inside_it() {
    let _turn = super::one_launch_at_a_time();
    let root = tempfile::tempdir().expect("a folder");
    let mut run = open(root.path());

    run.step = "the set, opened";
    run.until("Ignition's live page", Duration::from_secs(30), |run| run.showing("Ignition"));
    for tab in ["Looks", "FX", "Rig"] {
        assert!(run.has(&format!("[data-home-tab={tab}]")), "Ignition's view has {tab}");
    }
    for gone in ["[data-home-tab=Overview]", "[data-home-sets]", "[data-home-press=open-view]", "[data-home-press=back]", "[data-home-sidebar]"] {
        assert!(!run.has(gone), "nothing in front of the lights: no {gone}");
    }
    for tab in ["Chart", "Lyrics", "Teams", "Notes", "Session", "Signal"] {
        assert!(!run.has(&format!("[data-home-tab={tab}]")), "no {tab}: not Ignition's");
    }
    assert!(run.has("[data-home-progress]"), "the song's progress bar under Ignition's tabs");
    run.until("the set's name in the foot", Duration::from_secs(10), |run| run.set_button_says(library_bundle::MADE_UP_SET));

    run.step = "Looks, then back";
    run.tap("[data-home-tab=Looks]");
    run.until("Looks", Duration::from_secs(10), |run| run.showing("Looks"));
    run.tap("[data-home-tab=Ignition]");
    run.until("the live page again", Duration::from_secs(10), |run| run.showing("Ignition"));

    run.step = "the sets sheet";
    run.tap("[data-home-press=sets]");
    run.until("the sets to load", Duration::from_secs(10), |run| run.has("[data-home-sets-sheet]"));
    let open = run.element("data-home-set", library_bundle::MADE_UP_SET).expect("the set open, listed");
    assert!(open.1.iter().any(|(name, value)| name == "data-home-set-on" && value == "on"), "the set open, marked: {:?}", open.1);
    assert!(run.has("[data-home-set=realtime]"), "Realtime offered: no set, busking");
    // The set open picked again: the sheet down, the same live page. (Realtime
    // itself starts the 3D stage, whose GPU queue can't be dropped at a test's
    // end; its rule is launcher-model's `tests_apps` and the launcher's.)
    run.tap_where("data-home-set", library_bundle::MADE_UP_SET);
    run.until("the sheet down, the same set", Duration::from_secs(10), |run| {
        !run.has("[data-home-sets-sheet]") && run.showing("Ignition") && run.set_button_says(library_bundle::MADE_UP_SET)
    });

    run.step = "More";
    run.tap("[data-home-tab=More]");
    run.until("the More sheet", Duration::from_secs(10), |run| run.has("[data-home-more-sheet] [data-home-more]"));
    for other in ["Session", "Mixer", "Notes"] {
        assert!(!run.has(&format!("[data-home-more={other}]")), "More has no {other}: Ignition's More is lighting");
    }
}
