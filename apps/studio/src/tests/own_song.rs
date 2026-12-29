//! A song file in another song's folder, opened in a window drawn by Blitz:
//! it's asked about before anything is left, and opens as a song of its own
//! in a folder of its own, playing the same files. The pictures are in
//! `target/tmp/own-song`.

use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

use dioxus::prelude::ReadableExt as _;
use headless_window::Headless;
use project::Project as _;
use studio_engine::Engine;
use track::{Track, TrackAction, TrackId};

use super::common::{Room, engine};
use super::toolbars::drawn::click;
use super::window_point::draw_with_home;
use crate::{screen::Screen, studio::Studio};

/// A song of one track at `file`, as a mix kept beside another would be.
fn song_at(engine: &Engine, folder: &Path, track: &str) -> PathBuf {
    engine.new_session(folder).unwrap();
    let track = Track::new(TrackId(1), track);
    engine.project.execute(TrackAction::AddTrack { track }.into()).unwrap();
    engine.save().unwrap()
}

struct Opened {
    room: Room,
    cody: Rc<RefCell<Studio>>,
    window: Headless,
    screen: Screen,
    at_ms: f64,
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

    fn until(&mut self, what: &str, there: impl Fn(&Opened) -> bool) {
        let begun = std::time::Instant::now();
        while !there(self) {
            assert!(
                begun.elapsed() < Duration::from_secs(20),
                "{what}: refused {:?}, tracks {:?}, asked {}",
                self.screen.refused.peek().clone(),
                self.tracks(),
                self.asks()
            );
            self.frame();
            std::thread::sleep(Duration::from_millis(2));
        }
        for _ in 0..30 {
            self.frame();
        }
    }

    fn tracks(&self) -> Vec<String> {
        let state = self.cody.borrow().state();
        state.tracks.all().iter().map(|track| track.name.clone()).collect()
    }

    fn asks(&self) -> bool {
        self.window.find("[data-testid=own-song-ask]").is_some()
    }

    fn open(&mut self, file: &Path) {
        let screen = self.screen.clone();
        let file = file.display().to_string();
        self.window.in_runtime(|| crate::launcher::press_open(&screen, &file));
        self.frame();
    }

    fn press(&mut self, name: &str) {
        click(&mut self.window, &format!("[data-testid={name}]"), self.at_ms);
        self.frame();
    }

    fn picture(&mut self, name: &str) {
        let out = Path::new(crate::tests::target_tmpdir()).join("own-song");
        std::fs::create_dir_all(&out).unwrap();
        headless_window::write_png(&out.join(name), &self.window.pixels()).unwrap();
    }
}

#[test]
fn a_song_file_in_another_songs_folder_opens_as_its_own() {
    let root = tempfile::tempdir().unwrap();
    let songs = root.path().join("Songs");
    let maker = engine();
    let loud = song_at(&maker, &songs.join("Made elsewhere"), "Loud drums");
    let river = song_at(&maker, &songs.join("River/Mix"), "Drums");
    maker.finish();
    drop(maker);
    let folder = river.parent().unwrap();
    std::fs::rename(&river, folder.join("River.session")).unwrap();
    std::fs::remove_file(folder.join(".session-history")).unwrap();
    let engine = engine();
    engine.open(&folder.join("River.session")).unwrap();
    let beside = folder.join("Loud mix.session");
    std::fs::copy(&loud, &beside).unwrap();
    let kept = std::fs::read(&beside).unwrap();

    let mut room = Room::new(engine.clone(), 0);
    let cody = room.join(1, "Cody");
    cody.borrow_mut().set_recorder(engine.clone());
    room.follows(&cody);
    room.pump();
    let home = Rc::new(super::launcher::places(root.path()));
    let (window, screen) = draw_with_home(cody.clone(), "Session", Some(room.hub.clone()), Some(home.clone()));
    let mut opened = Opened {
        room,
        cody,
        window,
        screen,
        at_ms: 1_000.0,
    };
    opened.until("the song", |opened| opened.tracks() == ["Drums"]);

    // Asked first: the song open stays as it is, and closing it opens nothing.
    opened.open(&beside);
    assert!(opened.asks());
    opened.picture("asked.png");
    opened.press("own-song-close");
    assert!(!opened.asks() && opened.tracks() == ["Drums"]);

    // Its own: a copy in a folder beside, the file left alone.
    opened.open(&beside);
    opened.press("open-as-its-own-song");
    opened.until("its own song", |opened| opened.tracks() == ["Loud drums"]);
    let own = songs.join("River/Loud mix");
    assert_eq!(
        engine.session_folder().map(|folder| folder.display().to_string()),
        Some(own.display().to_string())
    );
    assert_eq!(std::fs::read(&beside).unwrap(), kept);
    assert_eq!(engine.save().unwrap(), own.join("Loud mix.session"));
    assert_eq!(opened.screen.refused.peek().clone(), None);
    home.locks.settle();
    assert!(home.recents().list().iter().any(|recent| Path::new(&recent.path) == own));
    opened.picture("its-own.png");

    // And the song whose folder it is, a press from the same question.
    opened.open(&beside);
    opened.press("open-the-folders-song");
    opened.until("the folder's song", |opened| opened.tracks() == ["Drums"]);

    // Started on such a file, the first window asks.
    home.asks.replace(Some(beside));
    opened.frame();
    assert!(opened.asks());
}
