//! Two computers on one show over a network in memory, time told to both:
//! the second plays along, and plays on when the first is gone.

use std::path::Path;

use actions::{Action, Request};
use carrier::PeerId;
use carrier_fake::FakeNetwork;
use session::Author;
use setlist::{EntryId, PerformAction, SetPerformer as _, When};
use standby::{Files, StandbyAction, Why};
use studio_engine::{Config, Output};

use super::*;
use crate::show_follow::Publisher;

const RATE: u64 = 48_000;

fn run(engine: &Engine, json: serde_json::Value) {
    let action = Action::from_value(serde_json::from_value(json).unwrap()).unwrap();
    engine.run(Request { by: Author::LOCAL, action }).unwrap();
}

/// Everything in `from` copied to `to`.
fn copied(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let to = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copied(&path, &to);
        } else {
            std::fs::copy(&path, &to).unwrap();
        }
    }
}

/// An engine with a set of two songs in its own folder: Verse and Chorus,
/// four seconds each, at 120. They're `of` another computer's, or made here.
fn computer(of: Option<&Path>) -> (Arc<Engine>, tempfile::TempDir) {
    let engine = studio_engine::start(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .expect("an offline engine");
    let root = tempfile::tempdir().unwrap();
    let folders = setlist_files::Folders {
        songs: root.path().join("Songs"),
        setlists: root.path().join("Setlists"),
    };
    if let Some(of) = of {
        copied(of, root.path());
        engine.open_setlists(folders);
        run(&engine, serde_json::json!({"action": "open_setlist", "setlist": "gig"}));
        return (Arc::new(engine), root);
    }
    for name in ["One", "Two"] {
        engine.new_session(&folders.songs.join(name)).unwrap();
        for (id, name, start, end) in [(1, "Verse", 0.0, 4.0), (2, "Chorus", 4.0, 8.0)] {
            let region = marker::Region::new(marker::MarkId(id), start, end, name);
            let action = marker::MarkerAction::AddRegion { region };
            project::Project::execute(&*engine.project, action.into()).unwrap();
        }
        engine.save().unwrap();
    }
    engine.open_setlists(folders);
    run(&engine, serde_json::json!({"action": "create_setlist", "id": "gig", "name": "Gig"}));
    for song in ["one", "two"] {
        run(
            &engine,
            serde_json::json!({"action": "add_entry", "setlist": "gig", "piece": {"kind": "song", "song": song}}),
        );
    }
    run(&engine, serde_json::json!({"action": "open_setlist", "setlist": "gig"}));
    (Arc::new(engine), root)
}

struct Show {
    main: Option<(Arc<Engine>, Publisher)>,
    backup: Arc<Engine>,
    standing: Option<Standing>,
    now: f64,
    folders: [tempfile::TempDir; 2],
}

impl Show {
    fn start() -> Show {
        let (main, one) = computer(None);
        let (backup, two) = computer(Some(one.path()));
        let network = FakeNetwork::new();
        let publisher = Publisher::on(Arc::new(network.join(show_link::HOST)));
        let link = Follower::studio("main", Arc::new(network.join(PeerId(9))));
        let main_is = Some("main".to_owned());
        backup.do_standby(&StandbyAction::StandBy { main: main_is }).unwrap();
        let by_itself = StandbyAction::SetPolicy {
            automatic: true,
            quiet_ms: 1_000,
            tone: None,
        };
        backup.do_standby(&by_itself).unwrap();
        let standing = Some(Standing::by(&backup, link));
        let mut show = Show {
            main: Some((main, publisher)),
            backup,
            standing,
            now: 0.0,
            folders: [one, two],
        };
        show.pass(200);
        show
    }

    fn main(&self) -> &Engine {
        &self.main.as_ref().expect("it runs").0
    }

    /// `ms` pass, in the threads' own ticks.
    fn pass(&mut self, ms: u64) {
        for _ in 0..ms / 10 {
            self.now += 10.0;
            let main = self.main.as_ref().map(|(main, _)| main);
            for engine in main.into_iter().chain([&self.backup]) {
                engine.render_into(RATE / 100, &mut Vec::new()).expect("rendered");
            }
            if let Some((main, publisher)) = &mut self.main {
                publisher.step(main, self.now);
                publisher.answer_files(main);
            }
            let standing = self.standing.take().expect("one at a time");
            self.standing = Some(standing.step(&self.backup, None, self.now));
        }
    }

    /// Where each is: its song, how far in it, and whether it plays.
    fn place(engine: &Engine) -> (u64, f64, bool) {
        let here = engine.heard_now();
        (here.performance.unwrap().current.0, here.seconds, here.playing)
    }

    /// The two at one place, playing.
    fn together(&self) -> f64 {
        let (main, backup) = (Show::place(self.main()), Show::place(&self.backup));
        assert!(main.2 && backup.2 && main.0 == backup.0, "{main:?} {backup:?}");
        assert!((main.1 - backup.1).abs() < 0.02, "{main:?} {backup:?}");
        main.1
    }

    fn role(&self) -> Role {
        self.backup.standby_role().0
    }
}

fn perform(engine: &Engine, action: PerformAction) {
    let action = Action::Perform(action);
    engine.run(Request { by: Author::LOCAL, action }).unwrap();
}

#[test]
fn main_killed_mid_song_leaves_the_backup_playing_and_it_is_given_back_stopped() {
    let mut show = Show::start();
    perform(show.main(), PerformAction::PlaySetlist);
    show.pass(1_500);
    show.together();
    let Link::Heard { behind_ms: Some(behind) } = show.backup.standby().link else {
        panic!("{:?}", show.backup.standby())
    };
    assert!(behind.abs() < 20.0, "{behind}");
    let (_, before, _) = Show::place(&show.backup);
    let main = show.main.take();
    show.pass(600);
    assert_eq!(show.role(), Role::Standby, "a moment's quiet is the network's");
    show.pass(900);
    assert!(
        matches!(show.role(), Role::TookOver { why: Why::Quiet { .. } }),
        "{:?}",
        show.role()
    );
    let (_, after, playing) = Show::place(&show.backup);
    assert!(
        playing && (after - before - 1.5).abs() < 0.02,
        "it never stopped or moved: {before} to {after}"
    );
    // Back, Main is listened to and not followed.
    show.main = main;
    show.pass(500);
    assert!(matches!(show.role(), Role::TookOver { .. }));
    assert_eq!(
        show.backup.do_standby(&StandbyAction::GiveBack),
        Err(standby::StandbyError::Playing)
    );
    // A press here is done here.
    perform(&show.backup, PerformAction::StopSetlist);
    show.pass(100);
    assert!(!Show::place(&show.backup).2 && Show::place(show.main()).2);
    show.backup.do_standby(&StandbyAction::GiveBack).unwrap();
    show.pass(1_000);
    show.together();
}

#[test]
fn a_queued_jump_lands_on_the_same_bar_on_both_and_one_called_off_on_neither() {
    let mut show = Show::start();
    perform(show.main(), PerformAction::PlaySetlist);
    show.pass(1_000);
    let next = PerformAction::NextSection { when: When::EndOfBar };
    perform(show.main(), next.clone());
    show.pass(100);
    let coming = |engine: &Engine| engine.performer().unwrap().performance().unwrap().queued;
    assert_eq!(coming(&show.backup), coming(show.main()), "it's made there by itself");
    assert!(coming(&show.backup).is_some());
    perform(show.main(), PerformAction::CancelQueued);
    show.pass(100);
    assert_eq!(coming(&show.backup), None);
    perform(show.main(), next);
    // The bar's end is at 2 s: no part of the verse is heard twice there, nor
    // the chorus gone into and out of again.
    let mut places = Vec::new();
    for _ in 0..200 {
        show.pass(10);
        places.push(Show::place(&show.backup).1);
    }
    let back = places.windows(2).filter(|at| at[1] < at[0]).count();
    let jumps = places.windows(2).filter(|at| at[1] > at[0] + 1.0).count();
    assert_eq!((back, jumps), (0, 1), "{places:?}");
    assert!(show.together() > 4.0);
}

#[test]
fn it_goes_to_mains_song_and_says_which_songs_are_not_the_same() {
    let mut show = Show::start();
    perform(show.main(), PerformAction::GoToSong { entry: EntryId(2) });
    show.pass(500);
    assert_eq!(Show::place(&show.backup).0, 2);
    // Read on threads of their own.
    fn known(show: &mut Show) -> Files {
        for _ in 0..1_000 {
            show.pass(10);
            let files = show.backup.standby().files;
            if files != Files::Unknown {
                return files;
            }
        }
        panic!("never said")
    }
    assert_eq!(known(&mut show), Files::Same);
    // One of them edited here, and stood by for again.
    let session = show.folders[1].path().join("Songs/One/One.session");
    let text = std::fs::read_to_string(&session).unwrap();
    std::fs::write(&session, text + "\n// tonight's\n").unwrap();
    show.backup.do_standby(&StandbyAction::StandAlone).unwrap();
    show.backup.do_standby(&StandbyAction::StandBy { main: None }).unwrap();
    if let Some(standing) = &mut show.standing {
        standing.asked = None;
    }
    let Files::Differ { songs } = known(&mut show) else {
        panic!("one isn't what it was")
    };
    assert_eq!(songs.len(), 1, "{songs:?}");
}
