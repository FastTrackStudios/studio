//! A song file in another song's folder, opened in a window drawn by Blitz:
//! it's asked about before anything is left, and opens as a song of its own
//! in a folder of its own, playing the same files. The pictures are in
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
    fn on(engine: &Arc<Engine>, home: Rc<crate::launcher::Places>) -> Opened {
        let mut room = Room::new(engine.clone(), 0);
        let cody = room.join(1, "Cody");
        cody.borrow_mut().set_recorder(engine.clone());
        room.follows(&cody);
        room.pump();
        let (window, screen) = draw_with_home(cody.clone(), "Session", Some(room.hub.clone()), Some(home));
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
    let mut opened = Opened::on(&engine, home.clone());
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
    let mut opened = Opened::on(&engine, home.clone());
    opened.until("the song", |opened| opened.tracks() == ["Drums"]);

    let inbox = Inbox::default();
    let host = Host {
        inbox: inbox.clone(),
        windows: 1,
        engine,
        shots: None,
        who: None,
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
            id: TrackId(1).into(),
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

    // Saving a named song elsewhere writes a copy. The original stays open.
    let elsewhere = songs.join("Shore, later");
    let save_as = ProjectFileAction::SaveSession {
        to: Some(elsewhere.display().to_string()),
    };
    ask(&mut opened, save_as).0.unwrap();
    assert!(elsewhere.with_extension("session").is_file());
    assert_eq!(home.locks.held().as_deref(), shore.parent());

    // A new one has no folder yet: the last one's is anybody's.
    let (answer, _) = ask(&mut opened, ProjectFileAction::NewSession(project_file::NewSong::default()));
    answer.unwrap();
    assert_eq!(home.locks.held(), None);

    // The first save of an untitled song gives it a folder and a lock.
    let first = songs.join("First save");
    let save = ProjectFileAction::SaveSession {
        to: Some(first.display().to_string()),
    };
    ask(&mut opened, save).0.unwrap();
    opened.until("the first save is held", |_| home.locks.held().as_deref() == Some(first.as_path()));
}

/// A previous version could leave a second mix beside the folder's own file.
/// Killing Session during a tool open must neither overwrite it nor leave a
/// folder permanently locked. The child stops pumping before the open reply.
#[test]
fn killed_during_a_tool_open_with_an_older_versions_mix_beside_the_song() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Command, Stdio};
    const CHILD: &str = "STUDIO_TEST_TOOL_SWITCH";
    if let Some(path) = std::env::var_os(CHILD) {
        use crate::control::{Host, Inbox, Slot};
        let root = Path::new(&path);
        let engine = engine();
        let first = root.join("First");
        engine.open(&first).unwrap();
        let home = Rc::new(super::launcher::places(root));
        home.locks.share_on(root.join("relay.sock"));
        home.locks.take(&first).unwrap();
        let mut opened = Opened::on(&engine, home);
        opened.until("the first song", |opened| opened.tracks() == ["Drums"]);
        let inbox = Inbox::default();
        let slot = Slot {
            inbox: inbox.clone(),
            window: 0,
        };
        let host = Host {
            inbox,
            windows: 1,
            engine,
            shots: None,
            who: None,
        };
        let action = project_file::ProjectFileAction::OpenSession {
            name: None,
            path: Some(root.join("Next").display().to_string()),
        };
        let request = actions::Request {
            by: author(1),
            action: action.into(),
        };
        let answer = std::thread::spawn(move || agent_socket::Host::run(&host, None, request));
        let screen = opened.screen.clone();
        while !opened.room.hub.borrow().opening_in_window() {
            assert!(!answer.is_finished(), "the open ended before the window could respond");
            opened.window.in_runtime(|| slot.serve(&screen, &screen.platform));
        }
        println!("switch pending");
        std::io::stdout().flush().unwrap();
        std::io::stdin().read_line(&mut String::new()).unwrap();
        panic!("the parent should kill this child");
    }

    let root = tempfile::tempdir().unwrap();
    let (first, next) = {
        let app = engine();
        (
            song_at(&app, &root.path().join("First"), "Drums"),
            song_at(&app, &root.path().join("Next"), "Bass"),
        )
    };
    let mix = next.with_file_name("Earlier mix.session");
    std::fs::copy(&first, &mix).unwrap();
    let files = [&first, &next, &mix];
    let before = files.map(|file| std::fs::read(file).unwrap());
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "tests::own_song::killed_during_a_tool_open_with_an_older_versions_mix_beside_the_song",
            "--nocapture",
        ])
        .env(CHILD, root.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let ready = BufReader::new(child.stdout.take().unwrap())
        .lines()
        .any(|line| line.unwrap().contains("switch pending"));
    if ready {
        child.kill().unwrap();
    }
    let status = child.wait().unwrap();
    assert!(ready && !status.success(), "{status}");
    assert_eq!(files.map(|file| std::fs::read(file).unwrap()), before);
    let home = super::launcher::places(root.path());
    home.locks.share_on(root.path().join("new.sock"));
    let app = engine();
    for (file, name) in [(first, "Drums"), (next, "Bass")] {
        home.locks.take(file.parent().unwrap()).unwrap();
        app.open(&file).unwrap();
        assert_eq!(app.project.state().tracks.all()[0].name, name);
    }
}
