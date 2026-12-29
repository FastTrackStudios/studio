//! The songs' folder on a drive that isn't connected, in a window drawn by
//! Blitz: Home says so, a new song's place is asked for, and once the drive
//! is there its songs are, with nothing pressed. The pictures are in
//! `target/tmp/songs-drive`.

use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use dioxus::prelude::{ReadableExt as _, WritableExt as _};
use headless_window::Headless;

use super::common::{Room, engine};
use super::toolbars::drawn::click;
use super::window_point::draw_with_home;
use crate::screen::Screen;

struct Home {
    room: Room,
    window: Headless,
    screen: Screen,
    at_ms: f64,
}

impl Home {
    fn frame(&mut self) {
        self.at_ms += 16.7;
        super::common::advance(16.7);
        let screen = self.screen.clone();
        self.window.in_runtime(|| screen.tick());
        self.room.pump();
        self.window.settle(self.at_ms);
    }

    fn until(&mut self, what: &str, there: impl Fn(&Home) -> bool) {
        let begun = Instant::now();
        while !there(self) {
            assert!(
                begun.elapsed() < Duration::from_secs(20),
                "{what}: refused {:?}",
                self.screen.refused.peek().clone()
            );
            self.frame();
            std::thread::sleep(Duration::from_millis(5));
        }
        for _ in 0..20 {
            self.frame();
        }
    }

    /// What's written where `selector` says, if it's on screen.
    fn reads(&self, selector: &str) -> Option<String> {
        let tree = self.window.tree();
        let at = headless_window::find_matching(&tree, selector, None)?;
        // Its own words, else those of what's in it. A plain box beside it isn't
        // in the tree, and what's in that one looks as if it were in this.
        let line = &tree.elements[at];
        if !line.text.is_empty() {
            return Some(line.text.clone());
        }
        let inside = tree.elements[at + 1..].iter().take_while(|element| element.depth > line.depth);
        let words: Vec<&str> = inside
            .map(|element| element.text.as_str())
            .filter(|text| !text.is_empty())
            .collect();
        Some(words.join(" "))
    }

    fn says(&self) -> Option<String> {
        self.reads("[data-testid=songs-away]")
    }

    fn picture(&mut self, name: &str) {
        let out = Path::new(crate::tests::target_tmpdir()).join("songs-drive");
        std::fs::create_dir_all(&out).unwrap();
        headless_window::write_png(&out.join(name), &self.window.pixels()).unwrap();
    }
}

#[cfg(unix)]
#[test]
fn songs_on_a_drive_that_isnt_connected_are_said_to_be_and_found_again() {
    let root = tempfile::tempdir().unwrap();
    let drive = root.path().join("The drive/Songs");
    let engine = engine();
    engine.new_session(&drive.join("River")).unwrap();
    engine.save().unwrap();
    engine.new_session(&root.path().join("Here/Now")).unwrap();
    // Where the songs are kept, as this computer reaches it: away.
    let songs = root.path().join("Songs");
    std::os::unix::fs::symlink("/Volumes/A drive that never was/Songs", &songs).unwrap();
    let places = super::launcher::places(root.path());
    places.note(&songs.join("River"), 1);
    assert!(places.last_is_away());

    let mut room = Room::new(engine.clone(), 0);
    let cody = room.join(1, "Cody");
    cody.borrow_mut().set_recorder(engine.clone());
    room.pump();
    let (window, screen) = draw_with_home(cody, crate::launcher::LAUNCHER, Some(room.hub.clone()), Some(Rc::new(places)));
    let mut home = Home {
        room,
        window,
        screen,
        at_ms: 1_000.0,
    };
    let missing = format!("The drive “A drive that never was” isn’t connected: {}", songs.display());
    home.until("said", |home| home.says().is_some());
    assert_eq!(home.says(), Some(missing.clone()));
    home.picture("away.png");

    // A new song isn't made there, nor nowhere: where is asked.
    let screen = home.screen.clone();
    home.window.in_runtime(|| crate::launcher::press_new(&screen));
    home.frame();
    assert_eq!(home.reads("[data-testid=folder-why]"), Some(missing));
    home.picture("where.png");
    let meanwhile = root.path().join("Meanwhile");
    std::fs::create_dir(&meanwhile).unwrap();
    let mut picking = home.screen.picking;
    home.window
        .in_runtime(|| picking.write().as_mut().expect("the chooser").at = meanwhile.clone());
    home.frame();
    click(&mut home.window, "[data-testid=folder-take]", home.at_ms);
    home.until("made there", |home| home.screen.picking.peek().is_none());
    assert_eq!(engine.session_folder(), Some(meanwhile.join("Untitled")));
    assert_eq!(home.screen.refused.peek().clone(), None);

    // The drive is back: its songs too, and new ones go there again.
    let screen = home.screen.clone();
    home.window
        .in_runtime(|| crate::launcher::recall(&screen, crate::launcher::LAUNCHER));
    home.until("Home", |home| home.says().is_some());
    std::fs::remove_file(&songs).unwrap();
    std::os::unix::fs::symlink(&drive, &songs).unwrap();
    home.until("found again", |home| home.says().is_none());
    home.picture("back.png");
    let screen = home.screen.clone();
    home.window.in_runtime(|| crate::launcher::press_new(&screen));
    home.frame();
    assert!(home.screen.picking.peek().is_none());
    assert_eq!(engine.session_folder(), Some(songs.join("Untitled")));
}
