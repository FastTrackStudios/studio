//! A song that can't open where it is (its file in another song's folder, or
//! its folder locked), opened in a window drawn by Blitz: it's asked about
//! before anything is left, and opens as a song of its own in a folder of
//! its own, playing the same files. The pictures are in
//! `target/tmp/own-song`. And a song an agent opens is read beside the
//! window, as one a person opens is.

use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use dioxus::prelude::ReadableExt as _;
use headless_window::Headless;
use project::Project as _;
use studio_engine::Engine;
use track::{Track, TrackAction, TrackId};

use super::common::{Room, author, engine};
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
    /// A window with Home on the song `engine` has open, its folders in `root`.
    fn on(engine: &Arc<Engine>, home: &Rc<crate::launcher::Places>) -> Opened {
        let mut room = Room::new(engine.clone(), 0);
        let cody = room.join(1, "Cody");
        cody.borrow_mut().set_recorder(engine.clone());
        room.follows(&cody);
        room.pump();
        let (window, screen) = draw_with_home(cody.clone(), "Session", Some(room.hub.clone()), Some(home.clone()));
        Opened {
            room,
            cody,
            window,
            screen,
            at_ms: 1_000.0,
        }
    }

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

    let home = Rc::new(super::launcher::places(root.path()));
    let mut opened = Opened::on(&engine, &home);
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

/// A song on a disk that can't be written (a backup, another person's):
/// opening it says so and offers a copy, which has what wasn't saved too.
#[cfg(unix)]
#[test]
fn a_song_in_a_locked_folder_opens_as_a_copy() {
    use std::os::unix::fs::PermissionsExt as _;
    let mode = |path: &Path, mode| std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    let root = tempfile::tempdir().unwrap();
    let maker = engine();
    let song = song_at(&maker, &root.path().join("Backup/Harbour"), "Drums");
    let track = Track::new(TrackId(2), "Choir, not saved");
    maker.project.execute(TrackAction::AddTrack { track }.into()).unwrap();
    maker.finish();
    drop(maker);
    let folder = song.parent().unwrap();
    let kept = std::fs::read(&song).unwrap();
    mode(folder, 0o555);

    let engine = engine();
    song_at(&engine, &root.path().join("Songs/Now"), "Bass");
    let home = Rc::new(super::launcher::places(root.path()));
    let relay = root.path().join("relay.sock");
    let _relay = std::os::unix::net::UnixListener::bind(&relay).unwrap();
    home.locks.share_on(relay);
    let mut opened = Opened::on(&engine, &home);
    opened.until("the song", |opened| opened.tracks() == ["Bass"]);

    opened.open(folder);
    assert!(opened.asks() && opened.tracks() == ["Bass"]);
    opened.picture("locked.png");
    opened.window.key("Enter", opened.at_ms);
    opened.until("the copy", |opened| opened.tracks() == ["Drums", "Choir, not saved"]);
    let copy = root.path().join("Songs/Harbour");
    assert!(!opened.asks());
    assert_eq!(engine.session_folder(), Some(copy.clone()));
    assert_eq!(engine.save().unwrap(), copy.join("Harbour.session"));
    assert_eq!(opened.screen.refused.peek().clone(), None);
    assert!(std::fs::read(&song).unwrap() == kept);

    // Started on it, the first window asks the same.
    home.asks.set(Some(folder.to_path_buf()));
    opened.frame();
    assert!(opened.asks());
    mode(folder, 0o755);
}

/// It was read on the window's own thread, which stood still for as long as
/// a big song takes, and its folder was left for anybody to open.
#[test]
fn a_song_an_agent_opens_is_read_beside_the_window_and_its_folder_is_held() {
    use crate::control::{Host, Inbox, Slot};
    use project_file::{ProjectFileAction, ProjectFileError};
    let root = tempfile::tempdir().unwrap();
    let songs = root.path().join("Songs");
    let engine = engine();
    let shore = song_at(&engine, &songs.join("Shore"), "Loud drums");
    let river = song_at(&engine, &songs.join("River"), "Drums");
    let beside = shore.with_file_name("Shore, quieter.session");
    std::fs::copy(&river, &beside).unwrap();
    let home = Rc::new(super::launcher::places(root.path()));
    home.locks.share_on(root.path().join("relay.sock"));
    home.locks.take(river.parent().unwrap()).unwrap();
    let mut opened = Opened::on(&engine, &home);
    opened.until("the song", |opened| opened.tracks() == ["Drums"]);

    let inbox = Inbox::default();
    let host = Host {
        inbox: inbox.clone(),
        windows: 1,
        engine,
        shots: None,
    };
    let slot = Slot { inbox, window: 0 };
    let run = |action: actions::Action| agent_socket::Host::run(&host, None, actions::Request { by: author(1), action });
    let serve = |opened: &mut Opened| {
        let screen = opened.screen.clone();
        opened.window.in_runtime(|| slot.serve(&screen, &screen.platform))
    };
    // What it answers, and the frames the window drew meanwhile; and what's
    // answered to those asked before the first of them.
    let during = |opened: &mut Opened, action: ProjectFileAction, others: Vec<actions::Action>| {
        std::thread::scope(|scope| {
            let answered = scope.spawn(|| run(action.into()));
            let (mut frames, mut others, mut said) = (0, others, Vec::new());
            while !answered.is_finished() {
                let served = serve(opened);
                let hub = opened.room.hub.clone();
                let opening = hub.borrow().opening_in_window();
                let before_a_frame = if opening { std::mem::take(&mut others) } else { Vec::new() };
                for other in before_a_frame {
                    let run = &run;
                    let other = scope.spawn(move || run(other));
                    while !other.is_finished() {
                        serve(opened);
                    }
                    said.push(other.join().unwrap());
                }
                frames += usize::from(served == 0 && opening);
                opened.frame();
            }
            (answered.join().unwrap(), frames, said)
        })
    };
    let ask = |opened: &mut Opened, action: ProjectFileAction| {
        let (answer, frames, _) = during(opened, action, Vec::new());
        (answer, frames)
    };
    let open = |path: &Path| ProjectFileAction::OpenSession {
        name: None,
        path: Some(path.display().to_string()),
    };
    let (refused, _) = ask(&mut opened, open(&beside));
    let in_another = matches!(
        refused,
        Err(actions::Refusal::ProjectFile(ProjectFileError::InAnotherSongsFolder { .. }))
    );
    assert!(in_another, "{refused:?}");
    assert_eq!(home.locks.held().as_deref(), river.parent());

    // An edit then would go with the song on its way out, a new song take
    // the place of the one coming.
    let others = vec![
        mixer::MixerAction::SetVolume {
            id: mixer::StripId::Master,
            gain: 0.5,
        }
        .into(),
        ProjectFileAction::NewSession(project_file::NewSong::default()).into(),
    ];
    let (answer, frames, said) = during(&mut opened, open(shore.parent().unwrap()), others);
    assert_eq!(answer.unwrap(), Some(serde_json::json!({ "done": "done" })));
    assert!(frames > 0, "the window drew while it was read");
    assert_eq!(said.len(), 2);
    for said in said {
        let not_yet = matches!(said, Err(actions::Refusal::ProjectFile(ProjectFileError::NotYet { .. })));
        assert!(not_yet, "{said:?}");
    }
    assert_eq!(opened.tracks(), ["Loud drums"], "and has it once it's answered");
    assert_eq!(home.locks.held().as_deref(), shore.parent());

    // By another path to it, it's no other Studio's.
    #[cfg(unix)]
    {
        let link = root.path().join("Shore link");
        std::os::unix::fs::symlink(shore.parent().unwrap(), &link).unwrap();
        home.locks.take(&link).unwrap();
        assert_eq!(home.locks.held().as_deref(), shore.parent());
    }

    // Saved elsewhere, that folder is the one held.
    let elsewhere = songs.join("Shore, later");
    let save_as = ProjectFileAction::SaveSession {
        to: Some(elsewhere.display().to_string()),
    };
    ask(&mut opened, save_as).0.unwrap();
    opened.until("it's held there", |_| home.locks.held().as_deref() == Some(&*elsewhere));

    // A new one has no folder yet: the last one's is anybody's.
    let (answer, _) = ask(&mut opened, ProjectFileAction::NewSession(project_file::NewSong::default()));
    answer.unwrap();
    assert_eq!(home.locks.held(), None);
}
