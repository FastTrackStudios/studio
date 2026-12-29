//! Ignition with no setlist, its own window drawn by Blitz: a song file
//! opened in it is shown with its transport, and neither played nor
//! written to (Session may have the same song open); with no song at all,
//! Realtime makes its own show and runs it. On a made-up song in a folder
//! of the test's own.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};

use project::Project as _;
use transport::Transport as _;

use crate::harness::{Harness, Mode, Options};
use crate::launch::Product;

/// Ignition's window, on Home's folders in `root`.
fn options(root: &Path) -> Options {
    // SAFETY of the call: nextest gives each test a process of its own, and
    // this is before any thread that reads it is started.
    unsafe { std::env::set_var("STUDIO_LAUNCHER_AT", "realtime") };
    crate::launch::act_as(Product::Ignition);
    let folders = library_bundle::Folders::in_root(root);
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
    Options {
        size: (1280, 860),
        hz: 60.0,
        mode: Mode::Live,
        screenset: crate::launcher::LAUNCHER.to_owned(),
        #[cfg(feature = "window")]
        shell: true,
        home: Some(Rc::new(crate::launcher::Places::of(&config, Some(root), &|_| None))),
        ..Options::default()
    }
}

/// A song with a track and its item, saved in `folder`.
fn song(folder: &Path) {
    let engine = super::common::engine();
    engine.new_session(folder).expect("a song");
    let track = track::TrackId(1);
    let steps = [
        project::ProjectAction::Track(track::TrackAction::AddTrack {
            track: track::Track::new(track, "Reference"),
        }),
        project::ProjectAction::Item(item::ItemAction::AddItem {
            item: audio_item::AudioItem::new("not-here.wav").item(item::ItemId(1), track, 0.0, 60.0),
        }),
    ];
    engine.project.execute_all(steps.to_vec()).expect("its parts");
    engine.save().expect("saved");
    engine.finish();
}

/// Every file in `folder` that says what the song is, and what it says.
fn on_disk(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let files = std::fs::read_dir(folder).expect("the song's folder");
    files
        .map(|file| file.expect("a file").path())
        .filter(|path| path.is_file())
        .map(|path| (path.clone(), std::fs::read(&path).expect("read")))
        .collect()
}

/// The window for `seconds` of its own clock.
fn a_while(harness: &mut Harness, seconds: u32) {
    harness.frames(seconds * 60);
}

/// Frames until `done`, bounded on the wall clock (the waits of what the
/// window starts are real timers).
fn until(harness: &mut Harness, what: &str, done: impl Fn(&Harness) -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !done(harness) {
        assert!(Instant::now() < end, "never: {what}");
        harness.frames(1);
    }
}

fn has(harness: &Harness, selector: &str) -> bool {
    harness.people[0].window.find(selector).is_some()
}

fn press(harness: &mut Harness, selector: &str) {
    let spot = harness.people[0].window.middle(selector).expect("it's drawn");
    harness.point_at("Desk", spot).expect("the window");
    harness.press("Desk").expect("pressed");
    harness.release("Desk").expect("let go");
}

#[test]
fn a_song_opened_in_ignition_is_shown_neither_played_nor_changed() {
    let root = tempfile::tempdir().expect("a folder");
    let folder = root.path().join("Songs").join("Steady Ground");
    std::fs::create_dir_all(folder.parent().expect("the songs' folder")).expect("made");
    song(&folder);
    let mut harness = Harness::open(&folder, options(root.path())).expect("the song opens");
    let (before, files) = (harness.engine.project.state(), on_disk(&folder));
    assert_eq!(harness.engine.song_saved(), Some(true), "as its file says");
    harness.join("Desk").expect("the window");
    until(&mut harness, "Ignition's page", |harness| has(harness, "[data-lights-arrangement]"));
    a_while(&mut harness, 10);

    assert!(!harness.engine.transport.state().playing, "it waits for Play");
    assert_eq!(harness.engine.project.state(), before, "no venue, desk or Lights track");
    assert_eq!(harness.engine.song_saved(), Some(true), "nothing to save");
    assert!(!has(&harness, "[data-home-noset]"), "its arrangement, not the place of one");

    // Played from the bar: heard, and still as it was.
    press(&mut harness, "[data-home-press=play-song]");
    until(&mut harness, "playing", |harness| harness.engine.transport.state().playing);
    a_while(&mut harness, 5);
    press(&mut harness, "[data-home-press=play-song]");
    until(&mut harness, "stopped", |harness| !harness.engine.transport.state().playing);
    assert_eq!(harness.engine.project.state(), before);
    assert_eq!(harness.engine.song_saved(), Some(true));
    harness.engine.finish();
    assert_eq!(on_disk(&folder), files, "the same on disk, byte for byte");
}

#[test]
fn with_no_song_realtime_makes_its_own_show_and_runs_it() {
    let root = tempfile::tempdir().expect("a folder");
    std::fs::create_dir_all(root.path().join("Songs")).expect("made");
    let mut harness = Harness::with_none(options(root.path())).expect("the engine starts");
    harness.join("Desk").expect("the window");
    until(&mut harness, "its clock running", |harness| {
        harness.engine.transport.state().playing
    });
    let show = harness.engine.project.state();
    assert!(show_import::pairing::venue_of(&show).is_some(), "a venue");
    assert!(!show.show.desk.columns.is_empty(), "a desk");
    assert!(
        show.items.all().iter().any(|item| item.kind == lighting_item::KIND),
        "something that plays its lights"
    );
    assert!(has(&harness, "[data-home-noset]"), "and the way to a setlist");
}
