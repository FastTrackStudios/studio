//! Home (#985): New project is one press, instant, and empty; the recent
//! projects remember it; a recent project opens again.

use std::sync::Arc;
use std::time::Instant;

use project::Project as _;
use studio::home::{self, Places};
use studio::hub::Hub;
use studio_engine::{Config, Output};

/// The bound New project is held to here, press to opened: the owner's
/// target is under 300 ms on battleship (a release build measures far
/// under it; see the report on #985).
const NEW_PROJECT_MS: f64 = 300.0;

fn places(root: &std::path::Path) -> Places {
    Places {
        songs: root.join("Songs"),
        setlists: root.join("Setlists"),
        recent_file: Some(root.join("recent.json")),
    }
}

fn hub() -> Hub {
    let engine = studio_engine::start(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .expect("the offline output always opens");
    Hub::alone(Arc::new(engine))
}

#[test]
fn new_project_makes_an_empty_untitled_session_in_the_songs_folder_at_once() {
    let root = tempfile::tempdir().expect("a folder");
    let places = places(root.path());
    let mut hub = hub();
    let started = Instant::now();
    let first = home::new_project(&mut hub, &places, 0.0).expect("a new project");
    let took = started.elapsed().as_secs_f64() * 1e3;
    assert_eq!(first, places.songs.join("Untitled"));
    assert_eq!(hub.session_folder().as_deref(), Some(first.as_path()), "opened");
    let state = hub.engine().project.state();
    assert_eq!((state.tracks.len(), state.items.all().len()), (0, 0), "zero tracks, zero items");
    assert!(took < NEW_PROJECT_MS, "New project took {took:.0} ms");
    // The next is "Untitled 2", and both are recent, the latest first.
    let second = home::new_project(&mut hub, &places, 0.0).expect("another");
    assert_eq!(second, places.songs.join("Untitled 2"));
    let titles: Vec<String> = places.recents().list().iter().map(|recent| recent.title.clone()).collect();
    assert_eq!(titles, ["Untitled 2", "Untitled"]);
}

#[test]
fn a_recent_project_opens_again_and_comes_first() {
    let root = tempfile::tempdir().expect("a folder");
    let places = places(root.path());
    let mut hub = hub();
    let first = home::new_project(&mut hub, &places, 0.0).expect("a new project");
    home::new_project(&mut hub, &places, 0.0).expect("another");
    home::open_project(&mut hub, &places, &first, 0.0).expect("opens");
    assert_eq!(hub.session_folder().as_deref(), Some(first.as_path()));
    assert_eq!(places.recents().list()[0].title, "Untitled");
}

#[test]
fn a_recent_project_deleted_from_the_disk_is_not_listed() {
    let root = tempfile::tempdir().expect("a folder");
    let places = places(root.path());
    let mut hub = hub();
    let made = home::new_project(&mut hub, &places, 0.0).expect("a new project");
    std::fs::remove_dir_all(&made).expect("deleted");
    assert!(places.recents().list().is_empty());
}

#[test]
fn with_nothing_home_offers_to_start_and_says_where() {
    let root = tempfile::tempdir().expect("a folder");
    let places = places(root.path());
    let hub = hub();
    let shown = home::home(&places, hub.engine());
    assert!(shown.is_empty());
    assert_eq!(shown.songs_folder, places.songs.display().to_string());
}

#[test]
fn studio_with_nothing_asked_for_starts_on_home() {
    assert!(home::starts_on_home(None, &[], false));
    assert!(
        !home::starts_on_home(Some(std::path::Path::new("Song")), &[], false),
        "a path opens straight into it"
    );
    assert!(!home::starts_on_home(None, &["sunday".into()], false), "a setlist opens into it");
    assert!(!home::starts_on_home(None, &[], true), "the stage desk is its own");
}
