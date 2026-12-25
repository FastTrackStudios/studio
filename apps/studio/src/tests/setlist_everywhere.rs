//! The setlist every app makes and opens (`setlist_conformance::everywhere`),
//! in Session's window and Ignition's: made with its own pages it's the
//! file every app writes, and one another app made opens, a song of it the
//! project open. On a made-up library in a folder of the test's own.

use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use setlist_conformance::everywhere::{self, Person as _};

use crate::harness::{Harness, Mode, Options};
use crate::launch::Product;

const MOST: Duration = Duration::from_secs(60);

struct Person {
    harness: Harness,
}

impl Person {
    /// `product`'s window on the library in `root`, starting `at`
    /// (`STUDIO_LAUNCHER_AT`'s words).
    fn using(product: Product, root: &Path, at: &str) -> Person {
        let folders = library_bundle::Folders::in_root(root);
        let follow = root.join("home-at");
        std::fs::write(&follow, at).expect("the place to start");
        // SAFETY of the call: one test in this process, set before any
        // thread that reads it is started.
        unsafe { std::env::set_var("STUDIO_LAUNCHER_FOLLOW", &follow) };
        crate::launch::act_as(product);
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
        let places = Rc::new(crate::launcher::Places::of(&config, Some(root), &|_| None));
        // Neither song of the set: one of them open is the set's doing.
        let first = folders.songs.join("Steady Ground");
        let options = Options {
            size: (1280, 860),
            hz: 60.0,
            mode: Mode::Live,
            screenset: crate::launcher::LAUNCHER.to_owned(),
            #[cfg(feature = "window")]
            shell: true,
            home: Some(places),
            ..Options::default()
        };
        let mut harness = Harness::open(&first, options).expect("the engine opens a song");
        harness.engine.open_library(&config);
        harness.join("Desk").expect("the window");
        Person { harness }
    }

    fn window(&self) -> &headless_window::Headless {
        &self.harness.people[0].window
    }

    fn until(&mut self, what: &str, done: impl Fn(&Person) -> bool) {
        let started = Instant::now();
        loop {
            self.harness.frames(1);
            if done(self) {
                return;
            }
            assert!(started.elapsed() < MOST, "{what} never came; on screen:\n{}", self.window().snapshot());
        }
    }

    fn press_at(&mut self, spot: (f32, f32)) {
        self.harness.point_at("Desk", spot).expect("the window");
        self.harness.press("Desk").expect("pressed");
        self.harness.release("Desk").expect("let go");
        self.harness.frames(1);
    }

    fn row(&self, title: &str) -> Option<(f32, f32)> {
        let tree = self.window().tree();
        let named = |(name, value): &(String, String)| name == "data-home-song" && value == title;
        let row = tree
            .elements
            .iter()
            .find(|element| element.shown.3 > 0.0 && element.attrs.iter().any(named));
        row.map(|element| (element.shown.0 + 110.0, element.shown.1 + element.shown.3 / 2.0))
    }
}

impl everywhere::Person for Person {
    fn press(&mut self, selector: &str) {
        self.until(selector, |person| person.window().middle(selector).is_some());
        // Where it rests, once a sheet is up.
        self.harness.frames(4);
        let spot = self.window().middle(selector).expect("still there");
        self.press_at(spot);
    }

    fn press_song(&mut self, title: &str) {
        self.until(title, |person| person.row(title).is_some());
        let spot = self.row(title).expect("still there");
        self.press_at(spot);
    }

    fn key(&mut self, name: &str) {
        self.harness
            .key("Desk", name, blitz_traits::events::Modifiers::empty())
            .expect("the window");
        self.harness.frames(1);
    }

    fn has(&self, selector: &str) -> bool {
        self.window().find(selector).is_some()
    }
}

fn library(root: &Path) -> library_bundle::Folders {
    let folders = library_bundle::Folders::in_root(root);
    let store = studio_assembly::setlist_store(folders.songs.clone(), folders.setlists.clone());
    library_bundle::give_made_up(&folders, 20_000, &store).expect("the made-up library");
    folders
}

/// Made in `product`: `to_new` brings its New set sheet up, `to_page` the
/// page of the set just made.
fn made_in(product: Product, at: &str, to_new: impl FnOnce(&mut Person), to_page: impl FnOnce(&mut Person)) {
    let root = tempfile::tempdir().expect("a folder");
    let folders = library(root.path());
    let mut person = Person::using(product, root.path(), at);
    to_new(&mut person);
    everywhere::name_it(&mut person);
    to_page(&mut person);
    everywhere::fill_it(&mut person);
    let text = || std::fs::read_to_string(folders.setlists.join(everywhere::FILE)).unwrap_or_default();
    person.until("the key, kept", |_| text().contains("key D"));
    everywhere::is_it(&text());
}

/// Made in another app, opened in `product`: `to_page` brings its page up.
/// A song of it pressed is the project the engine has.
fn opened_in(product: Product, at: &str, to_page: impl FnOnce(&mut Person)) {
    let root = tempfile::tempdir().expect("a folder");
    let folders = library(root.path());
    std::fs::write(folders.setlists.join(everywhere::FILE), everywhere::TEXT).expect("written");
    let mut person = Person::using(product, root.path(), at);
    to_page(&mut person);
    let (_, second) = everywhere::SONGS[1];
    person.press_song(second);
    let (set, entry) = (setlist::SetlistId(everywhere::ID.into()), setlist::EntryId(2));
    person.until("its song, open", |person| {
        let performance = person.harness.engine.performer().and_then(|performer| performer.performance());
        performance.is_some_and(|performance| performance.setlist == set && performance.current == entry)
    });
}

const SETLISTS: &str = "place=setlists";

fn page_of_it(person: &mut Person) {
    person.press(&format!("[data-home-setlist={}]", everywhere::NAME));
}

/// Ignition is its view alone: its sheet of sets, and the page over it.
fn look_at_it(person: &mut Person) {
    person.press("[data-home-press=sets]");
    person.press(&format!("[data-home-set-look={}]", everywhere::ID));
}

#[test]
fn a_setlist_made_in_session_is_the_file_every_app_writes() {
    made_in(Product::Session, SETLISTS, |person| person.press("[data-home-press=new-set]"), |_| {});
}

#[test]
fn a_setlist_another_app_made_opens_in_session_on_its_song() {
    opened_in(Product::Session, SETLISTS, page_of_it);
}

#[test]
fn a_setlist_made_in_ignition_is_the_file_every_app_writes() {
    let new = |person: &mut Person| {
        person.press("[data-home-press=sets]");
        person.press("[data-home-set=new]");
    };
    made_in(Product::Ignition, "setlist=sunday-morning", new, look_at_it);
}

#[test]
fn a_setlist_another_app_made_opens_in_ignition_on_its_song() {
    opened_in(Product::Ignition, "setlist=sunday-morning", look_at_it);
}
