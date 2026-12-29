//! A song closed with changes not saved, opened again in a window drawn by
//! Blitz: the status line says so, the saved file is one press away and
//! undone by one, and a file changed outside meanwhile is asked about.
//! The pictures are in `target/tmp/came-back`.

use std::{cell::RefCell, path::Path, rc::Rc, sync::Arc, time::Duration};

use dioxus::prelude::ReadableExt as _;
use headless_window::Headless;
use project::Project as _;
use studio_engine::Engine;
use track::{Track, TrackAction, TrackId};

use super::common::{Room, engine};
use super::toolbars::drawn::click;
use super::window_point::draw_with_hub;
use crate::{screen::Screen, studio::Studio};

fn add(engine: &Engine, id: u64, name: &str) {
    let track = Track::new(TrackId(id), name);
    engine.project.execute(TrackAction::AddTrack { track }.into()).unwrap();
}

/// `folder`'s song, saved with a kick, then a snare added and never saved.
fn left_unsaved(folder: &Path) {
    let engine = engine();
    engine.new_session(folder).unwrap();
    add(&engine, 1, "Kick");
    engine.save().unwrap();
    add(&engine, 2, "Snare");
    engine.finish();
}

fn names(state: project::ProjectState) -> Vec<String> {
    state.tracks.all().iter().map(|track| track.name.clone()).collect()
}

struct Opened {
    room: Room,
    engine: Arc<Engine>,
    cody: Rc<RefCell<Studio>>,
    window: Headless,
    screen: Screen,
    at_ms: f64,
}

/// The song in `folder` opened in a window, what it came back with looked at.
fn opened(folder: &Path) -> Opened {
    let engine = engine();
    engine.open(folder).unwrap();
    for _ in 0..500 {
        if engine.came_back().is_some() || engine.song_saved() == Some(true) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut room = Room::new(engine.clone(), 0);
    let cody = room.join(1, "Cody");
    cody.borrow_mut().set_recorder(engine.clone());
    room.pump();
    let (window, screen) = draw_with_hub(cody.clone(), "Session", Some(room.hub.clone()));
    let mut opened = Opened {
        room,
        engine,
        cody,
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

    /// Two seconds of the window's frames, for what it looks at now and then.
    fn goes_on(&mut self) {
        for _ in 0..120 {
            self.frame();
        }
        let _ = self.window.pixels();
    }

    /// Frames until `there`: what was asked for is worked out on a thread.
    fn until(&mut self, what: &str, there: impl Fn(&mut Opened) -> bool) {
        let begun = std::time::Instant::now();
        while !there(self) {
            if begun.elapsed() > Duration::from_secs(20) {
                self.picture("never.png");
                let refused = self.screen.refused.peek().clone();
                let (stands, names) = (self.engine.song_stands(), self.names());
                panic!("{what}: refused {refused:?}, {names:?}, the engine says {stands:?}");
            }
            self.frame();
            std::thread::sleep(Duration::from_millis(2));
        }
        self.goes_on();
    }

    fn press(&mut self, name: &str) {
        click(&mut self.window, &format!("[data-testid={name}]"), self.at_ms);
    }

    fn names(&mut self) -> Vec<String> {
        names(self.cody.borrow().state())
    }

    fn shows(&self, name: &str) -> bool {
        self.window.find(&format!("[data-testid={name}]")).is_some()
    }

    /// The tracks as the window has them, which the engine must too.
    fn tracks(&mut self) -> Vec<String> {
        self.room.pump();
        let here = names(self.cody.borrow().state());
        assert_eq!(here, names(self.engine.project.state()), "window and engine");
        here
    }

    fn picture(&mut self, name: &str) {
        let out = Path::new(crate::tests::target_tmpdir()).join("came-back");
        std::fs::create_dir_all(&out).unwrap();
        headless_window::write_png(&out.join(name), &self.window.pixels()).unwrap();
    }
}

#[test]
fn unsaved_changes_are_said_and_the_saved_file_is_one_press_and_one_undo() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    left_unsaved(&folder);
    let mut opened = opened(&folder);
    assert_eq!(opened.tracks(), ["Kick", "Snare"], "the changes were kept");
    assert!(opened.shows("came-back") && !opened.shows("came-back-ask"));
    opened.picture("unsaved.png");

    opened.press("came-back-go");
    opened.until("the saved file", |opened| opened.shows("went-back"));
    assert_eq!(opened.tracks(), ["Kick"]);
    assert!(opened.shows("went-back") && !opened.shows("came-back"));
    opened.picture("went-back.png");
    opened.press("went-back-undo");
    opened.until("undone", |opened| opened.names().len() == 2);
    assert_eq!(opened.tracks(), ["Kick", "Snare"]);
    assert!(!opened.shows("went-back"));
}

/// Undo pressed while the saved file is still being brought back is for
/// that: it isn't refused, and one press is enough.
#[test]
fn an_undo_pressed_before_the_saved_file_is_back_takes_it_back() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    left_unsaved(&folder);
    let mut opened = opened(&folder);
    opened.press("came-back-go");
    assert!(opened.screen.still_working().0 > 0, "still being worked out");
    let screen = opened.screen.clone();
    let run = |opened: &mut Opened, history: project::HistoryAction| opened.window.in_runtime(|| screen.run_action(history.into()));
    run(&mut opened, project::HistoryAction::Undo);
    opened.until("worked out", |opened| opened.screen.still_working().0 == 0);
    assert_eq!(opened.tracks(), ["Kick", "Snare"]);
    assert_eq!(opened.screen.refused.peek().clone(), None);
    // It was brought back, and undone: redo has it.
    run(&mut opened, project::HistoryAction::Redo);
    opened.until("redone", |opened| opened.names() == ["Kick"]);
}

#[test]
fn a_file_changed_outside_under_unsaved_changes_is_asked_about() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    left_unsaved(&folder);
    let file = folder.join("Song.session");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, text.replace("name Kick", "name Bass")).unwrap();

    let mut opened = opened(&folder);
    assert_eq!(opened.tracks(), ["Bass", "Snare"], "both together until it's answered");
    assert!(opened.shows("came-back-ask"), "asked in front of the song");
    opened.picture("asked.png");
    opened.press("choose-mine");
    opened.until("mine", |opened| opened.names() == ["Kick", "Snare"]);
    opened.until("answered", |opened| opened.shows("went-back"));
    assert_eq!(opened.tracks(), ["Kick", "Snare"]);
    assert!(!opened.shows("came-back-ask") && !opened.shows("came-back"));
    // Undone, it's both again.
    let undo = actions::Action::History(project::HistoryAction::Undo);
    let screen = opened.screen.clone();
    opened.window.in_runtime(|| screen.run_action(undo));
    opened.until("undone", |opened| opened.names() == ["Bass", "Snare"]);
    assert_eq!(opened.tracks(), ["Bass", "Snare"]);
}

#[test]
fn a_saved_song_says_nothing_and_a_kept_one_no_more() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    left_unsaved(&folder);
    let mut opened = opened(&folder);
    opened.press("came-back-keep");
    opened.goes_on();
    assert!(!opened.shows("came-back"));
    assert_eq!(opened.tracks(), ["Kick", "Snare"]);
    opened.engine.save().unwrap();
    opened.engine.finish();
    let saved = self::opened(&folder);
    assert!(!saved.shows("came-back"));
}
