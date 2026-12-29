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
    room.follows(&cody);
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
    assert!(!opened.shows("last-step"), "it's the last step, said once");
    opened.picture("went-back.png");
    opened.press("went-back-undo");
    opened.until("undone", |opened| opened.names().len() == 2);
    assert_eq!(opened.tracks(), ["Kick", "Snare"]);
    assert!(!opened.shows("went-back"));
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

/// Open with an unsaved change of its own, and written over by something
/// else: a fader moved, a track gone, one more.
fn written_over(folder: &Path) -> Opened {
    left_unsaved(folder);
    let mut opened = opened(folder);
    opened.press("came-back-keep");
    let file = folder.join("Song.session");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, text.replace("name Kick", "name \"Kick In\", gain -4.0dB")).unwrap();
    opened.until("noticed", |opened| opened.shows("came-back"));
    opened
}

#[test]
fn a_file_written_over_while_its_song_is_open_is_said_compared_and_asked_about_before_saving() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let mut opened = written_over(&folder);
    assert!(!opened.shows("changed-outside"), "never in front of somebody's work by itself");
    assert_eq!(opened.tracks(), ["Kick", "Snare"], "nothing came in by itself");
    opened.picture("outside-said.png");

    // Saving asks, and writes nothing yet.
    let file = folder.join("Song.session");
    let theirs = std::fs::read_to_string(&file).unwrap();
    let save: actions::Action = project_file::ProjectFileAction::SaveSession { to: None }.into();
    let screen = opened.screen.clone();
    opened.window.in_runtime(|| screen.run_action(save.clone()));
    opened.until("asked", |opened| opened.shows("changed-outside"));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), theirs);
    assert!(opened.shows("outside-differences"));
    opened.picture("outside-asked.png");

    // Mine: then the save writes it over, with nothing of the other.
    opened.press("outside-mine");
    opened.until("mine", |opened| !opened.shows("came-back"));
    opened.window.in_runtime(|| screen.run_action(save));
    opened.until("saved", |opened| opened.engine.song_saved() == Some(true));
    assert_eq!(opened.tracks(), ["Kick", "Snare"]);
    assert!(!std::fs::read_to_string(&file).unwrap().contains("Kick In"));
}

#[test]
fn the_other_version_opens_as_a_song_of_its_own_beside_mine() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let mut opened = written_over(&folder);
    opened.press("came-back-go");
    opened.until("asked", |opened| opened.shows("changed-outside"));
    opened.press("outside-copy");
    let beside = || {
        let folders = std::fs::read_dir(dir.path()).unwrap().filter_map(Result::ok);
        folders
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .find(|name| name.starts_with("Song from outside"))
    };
    opened.until("the copy", |_| beside().is_some());
    opened.until("opened", |opened| {
        opened.engine.session_folder().is_some_and(|open| open.ends_with(beside().unwrap()))
    });
    assert_eq!(opened.tracks(), ["Kick In"]);
    // Mine is as I left it.
    opened.engine.open(&folder).unwrap();
    assert_eq!(names(opened.engine.project.state()), ["Kick", "Snare"]);
}

#[test]
fn an_unreadable_song_offers_its_history_only_as_a_separate_copy() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("First");
    let song = dir.path().join("Song");
    left_unsaved(&first);
    left_unsaved(&song);
    let file = song.join("Song.session");
    let original = std::fs::read_to_string(&file).unwrap();
    let newer = original.replace("name Kick", "sparkle 3, name Kick");
    assert_ne!(original, newer);
    std::fs::write(&file, &newer).unwrap();
    let mut window = opened(&first);
    window
        .room
        .hub
        .borrow_mut()
        .open_song("Song", loading::Opening::Session, song.clone(), None, Box::new(|_, _| Ok(())))
        .unwrap();
    window.until("offer a copy", |w| w.shows("unreadable-copy"));
    window.picture("unreadable.png");
    assert_eq!(window.engine.session_folder().as_deref(), Some(first.as_path()));
    window.press("unreadable-copy");
    let copy = dir.path().join("Song recovered");
    window.until("a separate copy", |w| w.engine.session_folder().as_deref() == Some(copy.as_path()));
    assert_eq!(window.tracks(), ["Kick", "Snare"]);
    window.engine.save().unwrap();
    assert_eq!(std::fs::read_to_string(file).unwrap(), newer);
}
