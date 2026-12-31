//! A copy of the song worked on elsewhere for days, brought back in a window
//! drawn by Blitz: what it would change is read first, then one press brings
//! it in and one takes it out again. The pictures are in
//! `target/tmp/copy-merge`.

use std::{cell::RefCell, path::Path, rc::Rc, sync::Arc, time::Duration};

use dioxus::prelude::ReadableExt as _;
use headless_window::Headless;
use project::Project as _;
use studio_engine::Engine;
use track::{Track, TrackAction, TrackId};

use super::common::{Room, engine};
use super::toolbars::drawn::click;
use super::window_point::draw_with_hub;
use crate::{folder_pick::For, screen::Screen, studio::Studio};

fn add(engine: &Engine, id: u64, name: &str) {
    let track = Track::new(TrackId(id), name);
    engine.project.execute(TrackAction::AddTrack { track }.into()).unwrap();
}

/// A folder copied as a person copies one, its files and folders.
fn copied(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for file in std::fs::read_dir(from).unwrap().map(Result::unwrap) {
        let there = to.join(file.file_name());
        if file.path().is_dir() {
            copied(&file.path(), &there);
        } else {
            std::fs::copy(file.path(), there).unwrap();
        }
    }
}

/// The song in `folder` with a kick, and a copy of it in `copy`; then a
/// snare here and a bass there.
fn apart_for_days(folder: &Path, copy: &Path) {
    let here = engine();
    here.new_session(folder).unwrap();
    add(&here, 1, "Kick");
    here.save().unwrap();
    here.finish();
    copied(folder, copy);
    for (song, id, name) in [(folder, 2, "Snare"), (copy, 3, "Bass")] {
        let engine = engine();
        engine.open(song).unwrap();
        add(&engine, id, name);
        engine.save().unwrap();
        engine.finish();
    }
}

struct Opened {
    room: Room,
    engine: Arc<Engine>,
    person: Rc<RefCell<Studio>>,
    window: Headless,
    screen: Screen,
    at_ms: f64,
}

fn opened(folder: &Path) -> Opened {
    let engine = engine();
    engine.open(folder).unwrap();
    let mut room = Room::new(engine.clone(), 0);
    let person = room.join(1, "Cody");
    person.borrow_mut().set_recorder(engine.clone());
    room.follows(&person);
    room.pump();
    let (window, screen) = draw_with_hub(person.clone(), "Session", Some(room.hub.clone()));
    let mut opened = Opened {
        room,
        engine,
        person,
        window,
        screen,
        at_ms: 1_000.0,
    };
    opened.goes_on();
    opened
}

impl Opened {
    fn frame(&mut self) {
        self.at_ms += 16.7;
        super::common::advance(16.7);
        let screen = self.screen.clone();
        self.window.in_runtime(|| screen.tick());
        self.room.pump();
        self.window.settle(self.at_ms);
    }

    fn goes_on(&mut self) {
        for _ in 0..30 {
            self.frame();
        }
        let _ = self.window.pixels();
    }

    /// Frames until `there`: what was asked for is worked out on a thread.
    fn until(&mut self, what: &str, there: impl Fn(&mut Opened) -> bool) {
        let begun = std::time::Instant::now();
        while !there(self) {
            let refused = self.screen.refused.peek().clone();
            assert!(
                begun.elapsed() < Duration::from_secs(20),
                "{what}: refused {refused:?}, {:?}",
                self.names()
            );
            self.frame();
            std::thread::sleep(Duration::from_millis(2));
        }
        self.goes_on();
    }

    fn picks(&mut self, copy: &Path) {
        let screen = self.screen.clone();
        self.window.in_runtime(|| screen.folder_picked(&For::Copy, copy));
        self.until("the copy looked at", |window| window.shows("copy-merge"));
    }

    fn press(&mut self, name: &str) {
        click(&mut self.window, &format!("[data-testid={name}]"), self.at_ms);
    }

    fn shows(&self, name: &str) -> bool {
        self.window.find(&format!("[data-testid={name}]")).is_some()
    }

    /// The tracks by name, as the window has them.
    fn names(&self) -> Vec<String> {
        let state = self.person.borrow().state();
        let mut names: Vec<_> = state.tracks.all().iter().map(|track| track.name.clone()).collect();
        names.sort();
        names
    }

    fn picture(&mut self, name: &str) {
        let out = Path::new(crate::tests::target_tmpdir()).join("copy-merge");
        std::fs::create_dir_all(&out).unwrap();
        headless_window::write_png(&out.join(name), &self.window.pixels()).unwrap();
    }
}

#[test]
fn a_copy_is_read_first_then_one_press_brings_it_in_and_one_takes_it_out() {
    let dir = tempfile::tempdir().unwrap();
    let (folder, copy) = (dir.path().join("Song"), dir.path().join("Song on the laptop"));
    apart_for_days(&folder, &copy);
    let mut window = opened(&folder);
    assert_eq!(window.names(), ["Kick", "Snare"]);

    window.picks(&copy);
    window.picture("asked.png");
    assert_eq!(window.names(), ["Kick", "Snare"], "looking changes nothing");
    assert!(window.shows("copy-changes") && window.shows("copy-steps"));
    assert!(!window.shows("copy-both"), "nothing was changed in both");

    window.press("copy-bring-in");
    window.until("brought in", |window| window.names() == ["Bass", "Kick", "Snare"]);
    assert!(!window.shows("copy-merge") && window.shows("copy-merged"));
    window.picture("brought-in.png");

    window.press("copy-undo");
    window.until("taken out", |window| window.names() == ["Kick", "Snare"]);
    assert!(!window.shows("copy-merged"));
    window.engine.finish();
}

#[test]
fn the_way_back_in_the_status_line_goes_with_the_next_change() {
    let dir = tempfile::tempdir().unwrap();
    let (folder, copy) = (dir.path().join("Song"), dir.path().join("Song on the laptop"));
    apart_for_days(&folder, &copy);
    let mut window = opened(&folder);
    window.picks(&copy);
    window.press("copy-bring-in");
    window.until("brought in", |window| window.shows("copy-merged") && window.names().len() == 3);
    add(&window.engine, 9, "Hat");
    window.until("the next change", |window| window.names().len() == 4);
    assert!(!window.shows("copy-merged"));

    // The same copy again: nothing in it is new.
    window.picks(&copy);
    assert!(!window.shows("copy-bring-in") && window.shows("copy-open"));
    window.press("copy-close");
    window.goes_on();
    assert!(!window.shows("copy-merge"));
    assert_eq!(window.names().len(), 4);
    window.engine.finish();
}
