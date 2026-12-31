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
        home: Some(Rc::new(crate::launcher::Places::of(&config, Some(root), &|name| {
            (name == "STUDIO_LAUNCHER_AT").then(|| "realtime".to_owned())
        }))),
        ..Options::default()
    }
}

/// A song with a track and its item, and what `more` adds to it, saved in
/// `folder`.
fn song(folder: &Path, more: impl FnOnce(&project::ProjectState) -> Vec<project::ProjectAction>) {
    std::fs::create_dir_all(folder.parent().expect("the songs' folder")).expect("made");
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
    let more = more(&engine.project.state());
    if !more.is_empty() {
        engine.project.execute_all(more).expect("the rest of it");
    }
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

/// Whether the song's file says all it does. The engine never waits to say
/// so: while the song is held for a moment it says nothing, and is asked again.
fn saved(harness: &Harness) -> Option<bool> {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let said = harness.engine.song_saved();
        if said.is_some() || std::time::Instant::now() >= until {
            return said;
        }
        std::thread::yield_now();
    }
}

#[test]
fn a_song_opened_in_ignition_is_shown_neither_played_nor_changed() {
    let root = tempfile::tempdir().expect("a folder");
    let folder = root.path().join("Songs").join("Steady Ground");
    song(&folder, |_| Vec::new());
    let _ignition = crate::launch::act_as(Product::Ignition);
    let mut harness = Harness::open(&folder, options(root.path())).expect("the song opens");
    let (before, files) = (harness.engine.project.state(), on_disk(&folder));
    assert_eq!(saved(&harness), Some(true), "as its file says");
    harness.join("Desk").expect("the window");
    until(&mut harness, "Ignition's page", |harness| has(harness, "[data-lights-arrangement]"));
    a_while(&mut harness, 10);

    assert!(!harness.engine.transport.state().playing, "it waits for Play");
    assert_eq!(harness.engine.project.state(), before, "no venue, desk or Lights track");
    assert_eq!(saved(&harness), Some(true), "nothing to save");
    assert!(!has(&harness, "[data-home-noset]"), "its arrangement, not the place of one");

    // Played from the bar: heard, and still as it was.
    press(&mut harness, "[data-home-press=play-song]");
    until(&mut harness, "playing", |harness| harness.engine.transport.state().playing);
    a_while(&mut harness, 5);
    press(&mut harness, "[data-home-press=play-song]");
    until(&mut harness, "stopped", |harness| !harness.engine.transport.state().playing);
    assert_eq!(harness.engine.project.state(), before);
    assert_eq!(saved(&harness), Some(true));
    harness.engine.finish();
    assert_eq!(on_disk(&folder), files, "the same on disk, byte for byte");
}

#[test]
fn with_no_song_realtime_makes_its_own_show_and_runs_it() {
    let root = tempfile::tempdir().expect("a folder");
    std::fs::create_dir_all(root.path().join("Songs")).expect("made");
    let _ignition = crate::launch::act_as(Product::Ignition);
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

/// The first lights of `song`, with a clip that holds every level of its
/// desk up in its first colour, from the start to its end.
fn lit(song: &project::ProjectState) -> Vec<project::ProjectAction> {
    use lighting_item::{Clip, ClipContent, ClipId, Edit, LaneId, LightingItem};
    use playback::Family;
    let steps = crate::lights_busk::first_lights(song).expect("a song's first lights");
    let mut steps: Vec<_> = steps.iter().filter_map(actions::Action::project).collect();
    let with = song.apply_all(&steps).expect("they're allowed");
    let lights = with
        .items
        .all()
        .iter()
        .find(|item| item.kind == lighting_item::KIND)
        .expect("their item");
    let mut item = LightingItem::default();
    let columns = with
        .show
        .desk
        .columns
        .iter()
        .filter(|c| matches!(c.family, Family::Intensity | Family::Colour));
    for (n, column) in (1_u32..).zip(columns) {
        let entry = match column.family {
            Family::Intensity => "Full".to_owned(),
            _ => column.entries.first().expect("a colour").name.clone(),
        };
        let lane = LaneId(n);
        let edits = [
            Edit::AddLane {
                lane,
                name: column.name.clone(),
                index: 99,
            },
            Edit::SetLaneColumn {
                lane,
                column: Some(column.id),
            },
            Edit::AddClip {
                clip: Clip::new(ClipId(n), lane, 0.0, 64.0, ClipContent::Press { entry }),
            },
        ];
        item = edits.iter().fold(item, |item, edit| item.apply(edit).expect("the clip fits"));
    }
    let (id, track, length) = (lights.id, lights.track, lights.length);
    steps.push(item::ItemAction::RemoveItem { id }.into());
    steps.push(
        item::ItemAction::AddItem {
            item: item.item(id, track, 0.0, length),
        }
        .into(),
    );
    steps
}

/// How bright the brightest fixture is, as what goes out to the rig has it.
fn brightest(harness: &Harness) -> f32 {
    let Some(lights) = harness.engine.lights() else { return 0.0 };
    let project = harness.engine.project.state();
    let rig = show_import::pairing::rig(&project);
    let picture = stage_picture::picture(&rig.patch, &rig.fixtures, |n| lights.universe(n));
    picture.fixtures.iter().map(|fixture| fixture.intensity).fold(0.0, f32::max)
}

#[test]
fn a_songs_own_lights_play_to_its_rig() {
    let root = tempfile::tempdir().expect("a folder");
    let folder = root.path().join("Songs").join("Lit Ground");
    song(&folder, lit);
    let _ignition = crate::launch::act_as(Product::Ignition);
    let mut harness = Harness::open(&folder, options(root.path())).expect("the song opens");
    let before = harness.engine.project.state();
    harness.join("Desk").expect("the window");
    until(&mut harness, "its stage", |harness| has(harness, "[data-home-stage=realtime]"));
    assert!(!has(&harness, "[data-song-lights]"), "it has lights: none are offered");
    press(&mut harness, "[data-home-press=play-song]");
    until(&mut harness, "its lights", |harness| brightest(harness) > 0.9);
    assert_eq!(harness.engine.project.state(), before, "played as they are");
}

/// Lights somebody laid in the song by hand, on no venue: the stage says
/// what's missing and gives it, and the song's own lights stay.
#[test]
fn a_song_with_lights_and_no_venue_is_given_one_when_asked() {
    let root = tempfile::tempdir().expect("a folder");
    let folder = root.path().join("Songs").join("Homeless Ground");
    song(&folder, |_| {
        let track = track::TrackId(2);
        vec![
            project::ProjectAction::Track(track::TrackAction::AddTrack {
                track: track::Track::new(track, "Lights"),
            }),
            project::ProjectAction::Item(item::ItemAction::AddItem {
                item: item::Item::new(item::ItemId(2), track, lighting_item::KIND, 0.0, 60.0),
            }),
        ]
    });
    let _ignition = crate::launch::act_as(Product::Ignition);
    let mut harness = Harness::open(&folder, options(root.path())).expect("the song opens");
    let before = harness.engine.project.state();
    harness.join("Desk").expect("the window");
    until(&mut harness, "what it lacks", |harness| has(harness, "[data-song-lights=no-venue]"));
    press(&mut harness, "[data-song-lights-add]");
    until(&mut harness, "its stage", |harness| has(harness, "[data-home-stage=realtime]"));
    assert!(!has(&harness, "[data-song-lights]"));
    until(&mut harness, "a venue and its desk in the song", |harness| {
        let song = harness.engine.project.state();
        show_import::pairing::venue_of(&song).is_some() && !song.show.desk.columns.is_empty()
    });
    assert_eq!(harness.engine.project.state().items, before.items, "its own lights, and no others");
}

#[test]
fn a_songs_first_lights_are_one_edit_that_undo_takes_back() {
    let root = tempfile::tempdir().expect("a folder");
    let folder = root.path().join("Songs").join("Dark Ground");
    song(&folder, |_| Vec::new());
    let _ignition = crate::launch::act_as(Product::Ignition);
    let mut harness = Harness::open(&folder, options(root.path())).expect("the song opens");
    let before = harness.engine.project.state();
    harness.join("Desk").expect("the window");
    until(&mut harness, "the way to them", |harness| has(harness, "[data-song-lights-add]"));
    press(&mut harness, "[data-song-lights-add]");
    let lit = |harness: &Harness| crate::lights_busk::has_lights(&harness.engine.project.state());
    until(&mut harness, "the song's lights", lit);

    let song = harness.engine.project.state();
    assert!(show_import::pairing::venue_of(&song).is_some() && !song.show.desk.columns.is_empty());
    assert_eq!(song.tracks.len(), before.tracks.len() + 1, "one track more");
    assert!((song.end() - before.end()).abs() < f64::EPSILON, "and no longer than it was");
    assert!(!harness.engine.transport.state().playing, "still not played");
    until(&mut harness, "its stage", |harness| has(harness, "[data-home-stage=realtime]"));

    harness
        .run("Desk", serde_json::json!({ "action": "history.undo" }))
        .expect("undone");
    until(&mut harness, "the song without them", |harness| !lit(harness));
    assert_eq!(harness.engine.project.state(), before, "all of it, at once");
}
