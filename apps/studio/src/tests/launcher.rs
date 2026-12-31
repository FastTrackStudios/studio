//! Home (#985): New project is one press, instant, and empty; the recent
//! projects remember it; a recent project opens again. Sessions lists it,
//! and a song's chart and lyrics are read from its `.session` alone.

use std::sync::Arc;
use std::time::Instant;

use crate::hub::Hub;
use crate::launcher::{self as home, Places};
use project::Project as _;
use studio_engine::{Config, Output};

/// The bound New project is held to, press to opened: the owner's target
/// is under 300 ms on battleship (a release build measures far under it;
/// see the report on #985). A benchmark's, run alone: inside the suite,
/// beside every other engine the test program starts, it measured the
/// machine (423 ms at load 40, 40 ms alone).
const NEW_PROJECT_MS: f64 = 300.0;

pub(super) fn places(root: &std::path::Path) -> Places {
    Places {
        home: launcher_home::Places {
            songs: root.join("Songs"),
            setlists: root.join("Setlists"),
            recent_file: Some(root.join("recent.json")),
            presets: root.join("Presets"),
            person: None,
        },
        locks: home::FolderLocks::default(),
        asks: std::cell::RefCell::default(),
        start: crate::launcher::Start::default(),
    }
}

fn hub() -> Hub {
    let engine = crate::start_engine(Config {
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
    let first = home::new_project(&mut hub, &places, 0.0).expect("a new project");
    assert_eq!(first, places.songs.join("Untitled"));
    assert_eq!(hub.session_folder().as_deref(), Some(first.as_path()), "opened");
    let state = hub.engine().project.state();
    assert_eq!((state.tracks.len(), state.items.all().len()), (0, 0), "zero tracks, zero items");
    // The next is "Untitled 2", and both are recent, the latest first.
    let second = home::new_project(&mut hub, &places, 0.0).expect("another");
    assert_eq!(second, places.songs.join("Untitled 2"));
    places.locks.settle();
    let titles: Vec<String> = places.recents().list().iter().map(|recent| recent.title.clone()).collect();
    assert_eq!(titles, ["Untitled 2", "Untitled"]);
}

/// New project, press to opened, under [`NEW_PROJECT_MS`]: a claim for a
/// quiet machine (PERF.md, "New project").
#[test]
#[ignore = "benchmark — run explicitly with --ignored --nocapture"]
fn new_project_opens_within_its_bound() {
    let root = tempfile::tempdir().expect("a folder");
    let places = places(root.path());
    let mut hub = hub();
    let started = Instant::now();
    home::new_project(&mut hub, &places, 0.0).expect("a new project");
    let took = started.elapsed().as_secs_f64() * 1e3;
    println!("New project: {took:.1} ms");
    assert!(took < NEW_PROJECT_MS, "New project took {took:.0} ms");
}

/// What's opening apart from the window's frames stepped to its end, as
/// each frame does; `Ok` at once with nothing opening.
fn opened(hub: &mut Hub) -> Result<(), String> {
    while hub.opening_in_window() {
        if let Some(over) = hub.step_opening(0.0) {
            return over;
        }
        std::thread::yield_now();
    }
    Ok(())
}

#[test]
fn a_recent_project_opens_again_and_comes_first() {
    let root = tempfile::tempdir().expect("a folder");
    let places = std::rc::Rc::new(places(root.path()));
    let mut hub = hub();
    let first = home::new_project(&mut hub, &places, 0.0).expect("a new project");
    home::new_project(&mut hub, &places, 0.0).expect("another");
    home::open_project(&mut hub, &places, &first, 0.0).expect("opening");
    // Opened apart from the window's frames: each frame steps it on.
    opened(&mut hub).expect("opens");
    assert_eq!(hub.session_folder().as_deref(), Some(first.as_path()));
    places.locks.settle();
    assert_eq!(places.recents().list()[0].title, "Untitled");
    assert!(
        hub.engine()
            .loading
            .progress()
            .is_some_and(|load| load.finished() && load.name == "Untitled"),
        "a load, over"
    );
}

/// The card lay over the window till the engine had made all of a song, its
/// last file too, and then till the whole of it had been sent to the window
/// (one of 228 files: 98 s, and 10 more). The window has it, the real one,
/// as soon as it's read: that's the end of the card, not of the load.
#[test]
fn a_song_is_in_the_window_before_the_engine_is_done_with_it() {
    let root = tempfile::tempdir().expect("a folder");
    let places = std::rc::Rc::new(places(root.path()));
    let network = Arc::new(carrier_fake::FakeNetwork::new());
    let mut running = super::two_studios::Running::on(network, super::common::engine(), 1, carrier::ConnectionAction::Share);
    let song = home::new_project(&mut running.hub, &places, 0.0).expect("a new project");
    let track = track::TrackId(1);
    let add = track::TrackAction::AddTrack {
        track: track::Track::new(track, "Drums"),
    };
    running.engine.project.execute_all(vec![add.into()]).expect("a song");
    home::new_project(&mut running.hub, &places, 0.0).expect("another, shown now");
    super::two_studios::settle(&mut [&mut running]);
    assert_eq!(running.person.borrow().project().tracks.len(), 0);

    home::open_project(&mut running.hub, &places, &song, 0.0).expect("opening");
    assert!(running.hub.windows_wait(), "the load is laid over the last song");
    let before = running.hub.sent();
    while running.hub.windows_wait() {
        assert!(running.hub.step_opening(0.0).is_none(), "not over before the window has it");
        std::thread::yield_now();
    }
    assert!(running.hub.opening_in_window(), "the engine's part is still to be looked at");
    assert!(running.engine.loading.loading(), "nor is the load over");
    assert_eq!(running.person.borrow().project().tracks.len(), 1, "with nothing received");
    places.locks.settle();
    assert_eq!(places.recents().list()[0].title, "Untitled", "and it's noted");
    opened(&mut running.hub).expect("opens");
    running.hub.receive(0.0);
    let said = running.hub.sent() - before;

    // What's done in it is done in the song itself, both ways.
    let rename = |name: &str| track::TrackAction::RenameTrack {
        id: track,
        name: name.into(),
    };
    super::common::run(&running.person, rename("Kit")).expect("an edit");
    super::two_studios::settle(&mut [&mut running]);
    let named = |state: project::ProjectState| state.tracks.get(track).map(|track| track.name.clone());
    assert_eq!(named(running.engine.project.state()).as_deref(), Some("Kit"));
    running
        .engine
        .project
        .execute_all(vec![rename("Drum kit").into()])
        .expect("an edit");
    super::two_studios::settle(&mut [&mut running]);
    assert_eq!(named(running.person.borrow().project()).as_deref(), Some("Drum kit"));

    // The same song opened with no copies made: the window is sent it.
    home::new_project(&mut running.hub, &places, 0.0).expect("another, shown now");
    super::two_studios::settle(&mut [&mut running]);
    let before = running.hub.sent();
    let work = move |engine: &studio_engine::Engine| engine.open_song_file(&song).map(drop).map_err(|why| why.to_string());
    let then = Box::new(|hub: &mut Hub, now_ms: f64| {
        hub.follow(now_ms);
        Ok(())
    });
    running
        .hub
        .open_apart("Song", loading::Opening::Session, work, then)
        .expect("opening");
    while running.hub.step_opening(0.0).is_none() {
        running.hub.receive(0.0);
        running.person.borrow_mut().receive(0.0);
        std::thread::yield_now();
    }
    assert_eq!(running.person.borrow().project().tracks.len(), 1);
    let sent = running.hub.sent() - before;
    assert!(said < sent, "which song it is ({said}), and not the song too ({sent})");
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
    let shown = launcher_home::home(
        &launcher_home::files::Disk,
        &places,
        hub.engine().setlist_store().as_deref(),
        &hub.engine().presets(),
        None,
    );
    assert!(shown.is_empty());
    assert_eq!(shown.songs_folder, places.songs.display().to_string());
}

#[test]
fn studio_with_nothing_asked_for_starts_on_home() {
    assert!(home::starts_on_launcher(None, &[], false));
    assert!(
        !home::starts_on_launcher(Some(std::path::Path::new("Song")), &[], false),
        "a path opens straight into it"
    );
    assert!(
        !home::starts_on_launcher(None, &["sunday".into()], false),
        "a setlist opens into it"
    );
    assert!(!home::starts_on_launcher(None, &[], true), "the stage desk is its own");
}

#[test]
fn a_new_project_is_in_sessions_and_its_facts_read_from_its_file() {
    let root = tempfile::tempdir().expect("a folder");
    let places = places(root.path());
    let mut hub = hub();
    let made = home::new_project(&mut hub, &places, 0.0).expect("a new project");
    let listed = launcher_home::sessions(&launcher_home::files::Disk, &places.songs);
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(listed[0].title, "Untitled");
    let facts = launcher_home::session_facts(&launcher_home::files::Disk, &made);
    assert_eq!(facts.unread, None, "an empty session reads");
    assert!(facts.sections.is_empty());
    let gone = launcher_home::session_facts(&launcher_home::files::Disk, &root.path().join("Gone"));
    assert!(gone.unread.is_some(), "a folder not there says so");
}

/// A song with a chart and a lyric lane, written as its `.session`.
const SONG: &str = "Lantern\n120bpm 4/4 #G\n\nCount 1\n\nIN 4\nG | D/F# | Em7 | Cmaj7\n\nVS 4\nG | Em7 | C | G\n[lyrics lrc]\n@1 Light the lan- @2 tern @3 in the morn- @4 ing\n\nCH 4\nC | G | D | G\n";

fn song_folder(root: &std::path::Path) -> std::path::PathBuf {
    let folder = root.join("Lantern");
    std::fs::create_dir_all(&folder).expect("the song's folder");
    let mut next = 1000;
    let laid = chart_apply::apply(SONG, "Lantern", &project::ProjectState::default(), &mut || {
        next += 1;
        next
    })
    .expect("the song lays out");
    let project = project::ProjectState::default()
        .apply_all(&laid.actions)
        .expect("the project takes it");
    std::fs::write(folder.join("Lantern.session"), session_text::to_text(&project)).expect("its session");
    folder
}

fn order(folder: Option<String>) -> launcher_model::RunningOrder {
    let row = |entry, title: &str, folder| launcher_model::Row {
        entry: setlist::EntryId(entry),
        what: launcher_model::RowKind::Song {
            number: entry as usize,
            artist: None,
            key: None,
            tempo: None,
            length: None,
            folder,
        },
        title: title.into(),
        notes: String::new(),
        segue: false,
        art: None,
    };
    launcher_model::RunningOrder {
        id: setlist::SetlistId("sunday".into()),
        name: "Sunday".into(),
        detail: String::new(),
        venue: String::new(),
        notes: String::new(),
        rows: vec![row(1, "Lantern", folder), row(2, "Gone", None)],
        cued: false,
        facts: launcher_model::SetFacts::default(),
        teams: Vec::new(),
        lights: Vec::new(),
        rigs: Vec::new(),
    }
}

#[test]
fn a_songs_chart_and_lyrics_are_read_from_its_session_file_alone() {
    let root = tempfile::tempdir().expect("a folder");
    let folder = song_folder(root.path());
    let read =
        launcher_home::read_song(&launcher_home::files::Disk, &order(Some(folder.display().to_string())), 0).expect("the first song");
    assert_eq!(read.none, None);
    assert_eq!((read.sheet.number, read.sheet.of), (1, 2));
    assert_eq!(read.sheet.key.as_deref(), Some("G"));
    assert_eq!(read.sheet.tempo, Some(120.0));
    let sections: Vec<&str> = read.sheet.sections.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(sections.len(), 3, "{sections:?}");
    assert!(read.text.contains("G"), "the chart's text: {}", read.text);
    let sung: String = read
        .page
        .sections
        .iter()
        .flat_map(|section| &section.bars)
        .filter_map(|bar| bar.lyric.clone())
        .collect();
    assert!(sung.contains("Light the"), "the lyrics: {sung}");
    let facts = launcher_home::session_facts(&launcher_home::files::Disk, &folder);
    assert!(facts.lyrics);
    assert_eq!(facts.key.as_deref(), Some("G"));
}

#[test]
fn a_song_not_on_this_machine_or_without_a_chart_says_why() {
    let root = tempfile::tempdir().expect("a folder");
    let read = launcher_home::read_song(&launcher_home::files::Disk, &order(None), 1).expect("the second song");
    assert_eq!(read.none.as_deref(), Some("Gone isn't in this library"));
    let broken = root.path().join("Broken");
    std::fs::create_dir_all(&broken).expect("a folder");
    std::fs::write(broken.join("Broken.session"), "not a session").expect("written");
    let read =
        launcher_home::read_song(&launcher_home::files::Disk, &order(Some(broken.display().to_string())), 0).expect("the first song");
    assert!(read.none.is_some(), "a session that doesn't read says so");
    assert!(
        launcher_home::read_song(&launcher_home::files::Disk, &order(None), 5).is_none(),
        "no such song"
    );
}

/// A Studio's network, in a private folder `name` of its own.
fn network_in(root: &std::path::Path, name: &str) -> studio_assembly::LocalNetwork {
    use std::os::unix::fs::PermissionsExt as _;
    let folder = root.join(name);
    std::fs::create_dir_all(&folder).expect("a folder");
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).expect("private");
    studio_assembly::local_network_in(&folder)
}

#[test]
fn a_folder_opened_from_home_is_locked_and_another_studio_is_refused_it() {
    let root = tempfile::tempdir().expect("a folder");
    let (song, other) = (root.path().join("Songs/One"), root.path().join("Songs/Two"));
    // Two Studios' relays, each answering at its door.
    let (first, second) = (network_in(root.path(), "ours"), network_in(root.path(), "theirs"));
    let (ours, theirs) = (
        first.ready_to_share().expect("our relay"),
        second.ready_to_share().expect("their relay"),
    );
    let (mine, another) = (home::FolderLocks::default(), home::FolderLocks::default());
    mine.share_on(ours);
    another.share_on(theirs);
    mine.take(&song).expect("ours to take");
    assert!(song.join(".session-host").exists(), "the lock a start-up open takes");
    mine.take(&song).expect("taking it again is nothing");
    let refused = another.take(&song).expect_err("open here already");
    assert!(refused.contains("open in another Studio"), "{refused}");
    // Opening another project lets the first go.
    mine.take(&other).expect("the next");
    mine.settle();
    assert_eq!(mine.held(), Some(other));
    another.take(&song).expect("free again");
}

#[test]
fn the_song_studio_started_on_is_opened_again_after_another() {
    let root = tempfile::tempdir().expect("a folder");
    let (song, other) = (root.path().join("One"), root.path().join("Two"));
    std::fs::create_dir_all(&song).expect("the song");
    let network = network_in(root.path(), "ours");
    let ours = network.ready_to_share().expect("our relay");
    let studio_assembly::FolderClaim::Host(launch) = studio_assembly::claim_folder(&song, &ours).expect("claimed") else {
        panic!("nobody else has it")
    };
    let locks = home::FolderLocks::default();
    locks.share_on(ours);
    locks.start_with(&song, launch);
    assert_eq!(locks.held(), Some(song.clone()));
    for next in [&other, &song] {
        locks.take(next).expect("open here, or nowhere");
        assert_eq!(locks.held().as_ref(), Some(next));
    }
    locks.let_go();
    assert_eq!(locks.held(), None);
    assert!(!song.join(".session-host").exists(), "closed, nobody is named");
}

/// Home's places, its folders locked for a relay of ours.
fn locking(root: &std::path::Path) -> std::rc::Rc<home::Places> {
    let places = std::rc::Rc::new(places(root));
    places.locks.share_on(root.join("relay.sock"));
    places
}

fn is_locked(folder: &std::path::Path) -> bool {
    folder.join(".session-host").exists()
}

#[test]
fn a_song_that_does_not_open_leaves_the_open_one_locked() {
    let root = tempfile::tempdir().expect("a folder");
    let places = locking(root.path());
    let mut hub = hub();
    let open = home::new_project(&mut hub, &places, 0.0).expect("a new project");
    let broken = root.path().join("Broken");
    std::fs::create_dir_all(&broken).expect("a folder");
    std::fs::write(broken.join("Broken.session"), "no song").expect("a file");
    home::open_project(&mut hub, &places, &broken, 0.0).expect("opening");
    opened(&mut hub).expect_err("it's no song");
    assert_eq!(hub.session_folder().as_deref(), Some(open.as_path()));
    assert_eq!(places.locks.held().as_deref(), Some(open.as_path()));
    assert!(is_locked(&open) && !is_locked(&broken));
}

#[test]
fn a_song_asked_for_while_another_opens_changes_no_lock() {
    let root = tempfile::tempdir().expect("a folder");
    let places = locking(root.path());
    let mut hub = hub();
    let [one, two, three] = [(); 3].map(|()| home::new_project(&mut hub, &places, 0.0).expect("a new project"));
    home::open_project(&mut hub, &places, &one, 0.0).expect("opening");
    home::open_project(&mut hub, &places, &two, 0.0).expect_err("one at a time");
    opened(&mut hub).expect("opens");
    assert_eq!(places.locks.held().as_deref(), Some(one.as_path()));
    places.locks.settle();
    assert!(is_locked(&one) && !is_locked(&two) && !is_locked(&three));
    // And straight back to one that's just been let go of.
    for song in [&two, &one] {
        home::open_project(&mut hub, &places, song, 0.0).expect("opening");
        opened(&mut hub).expect("opens");
    }
    places.locks.settle();
    assert!(is_locked(&one) && !is_locked(&two));
}

#[test]
fn with_nothing_shared_nothing_is_locked() {
    let root = tempfile::tempdir().expect("a folder");
    let locks = home::FolderLocks::default();
    locks.take(&root.path().join("One")).expect("nothing to name, nothing taken");
    assert_eq!(locks.held(), None);
}

#[test]
fn art_is_read_from_a_songs_folder_and_from_beside_a_setlist() {
    let root = tempfile::tempdir().expect("a folder");
    let (song, setlists) = (root.path().join("Songs/One"), root.path().join("Setlists"));
    std::fs::create_dir_all(&song).expect("a song");
    std::fs::create_dir_all(&setlists).expect("setlists");
    assert_eq!(
        launcher_home::art_in(&launcher_home::files::Disk, &song, None),
        None,
        "no image, no art: a cover is generated"
    );
    // A song's only image is its art; with several, the one named cover.
    std::fs::write(song.join("front.png"), b"one").expect("an image");
    assert_eq!(
        launcher_home::art_in(&launcher_home::files::Disk, &song, None).as_deref(),
        Some("data:image/png;base64,b25l")
    );
    std::fs::write(song.join("Cover.jpg"), b"two").expect("its cover");
    assert_eq!(
        launcher_home::art_in(&launcher_home::files::Disk, &song, None).as_deref(),
        Some("data:image/jpeg;base64,dHdv")
    );
    // A setlist's is beside its file, named as it is.
    assert_eq!(launcher_home::art_in(&launcher_home::files::Disk, &setlists, Some("Sunday")), None);
    std::fs::write(setlists.join("Sunday.png"), b"one").expect("its art");
    assert_eq!(
        launcher_home::art_in(&launcher_home::files::Disk, &setlists, Some("Sunday")).as_deref(),
        Some("data:image/png;base64,b25l")
    );
}

/// An engine with two setlists, "sunday" and "friday", of songs 1–2 and
/// 3–4 (empty sessions in `root`'s songs folder).
fn two_sets(root: &std::path::Path) -> Hub {
    let hub = hub();
    two_sets_on(hub.engine(), root);
    hub
}

/// The same, played by `engine`; each song has a track of its own name.
fn two_sets_on(engine: &studio_engine::Engine, root: &std::path::Path) {
    use setlist::{Details, Piece, SetlistAction, SetlistId, SetlistStore as _};
    let (songs, setlists) = (root.join("Songs"), root.join("Setlists"));
    for n in 1..=4 {
        let name = format!("Song {n}");
        engine.new_session(&songs.join(&name)).expect("a session");
        let track = track::Track::new(track::TrackId(1), &name);
        engine
            .project
            .execute_all(vec![track::TrackAction::AddTrack { track }.into()])
            .expect("a track");
        engine.save().expect("saved");
    }
    engine.open_library(&studio_config::Config {
        songs,
        setlists,
        presets: root.join("Presets"),
        factory_presets: None,
        rooms: root.join("Rooms"),
        lighting_effects: root.join("Effects"),
        themes: root.join("Themes"),
        keymaps: root.join("Keymaps"),
        device_settings: None,
        person: None,
        plugin_folders: Vec::new(),
        file: None,
        reference: false,
    });
    let store = engine.setlist_store().expect("the setlists, opened");
    for (id, name, first) in [("sunday", "Sunday", 1), ("friday", "Friday", 3)] {
        let id = SetlistId(id.into());
        store
            .execute(SetlistAction::CreateSetlist {
                id: id.clone(),
                name: name.into(),
                details: Details::default(),
            })
            .expect("made");
        for n in first..first + 2 {
            store
                .execute(SetlistAction::AddEntry {
                    setlist: id.clone(),
                    piece: Piece::song(song::SongId(format!("song-{n}")), ""),
                    at: None,
                })
                .expect("added");
        }
    }
    assert!(store.problems().is_empty(), "{:?}", store.problems());
}

fn loaded(hub: &Hub, playing: bool) -> launcher_model::loaded::Loaded {
    use setlist::SetPerformer as _;
    match hub.sets().shown.clone() {
        Some(setlist) => launcher_model::loaded::Loaded::Set {
            setlist,
            current: hub
                .engine()
                .performer()
                .and_then(|performer| performer.performance())
                .map(|performance| performance.current),
            playing,
        },
        None => launcher_model::loaded::Loaded::Nothing,
    }
}

fn browse(hub: &mut Hub, playing: bool, setlist: &setlist::SetlistId, entry: setlist::EntryId, now_ms: f64) -> Result<(), String> {
    let loaded = loaded(hub, playing);
    home::come_to_song(hub, launcher_model::loaded::browse(&loaded, setlist, entry), setlist, now_ms)?;
    opened(hub)
}

fn play(hub: &mut Hub, playing: bool, setlist: &setlist::SetlistId, from: Option<setlist::EntryId>, now_ms: f64) -> Result<bool, String> {
    let loaded = loaded(hub, playing);
    let moved = home::play_from(hub, &loaded, setlist, from, now_ms, Box::new(|_, _| Ok(())))?;
    opened(hub).map(|()| moved)
}

/// Realtime runs the transport for its effects; a set opened after it waits
/// for Play.
#[test]
fn a_set_opened_while_busking_does_not_play() {
    use setlist::{EntryId, SetlistId};
    use transport::Transport as _;
    let root = tempfile::tempdir().expect("a folder");
    let mut hub = two_sets(root.path());
    let engine = hub.engine().clone();
    let mut rendered = Vec::new();
    engine
        .transport
        .execute(transport::TransportAction::Play)
        .expect("the busk's clock");
    engine.render_into(4_800, &mut rendered).expect("rendered");
    assert!(engine.transport.state().playing, "busking, the clock runs");
    browse(&mut hub, true, &SetlistId("sunday".into()), EntryId(1), 0.0).expect("opened");
    engine.render_into(4_800, &mut rendered).expect("rendered");
    assert!(!engine.transport.state().playing, "the set waits for Play");
}

/// A set listened to by its references, then one opened to perform: heard by
/// its stems, and neither set keeps the listening.
#[test]
fn a_set_opened_to_perform_is_heard_as_it_says() {
    use setlist::{EntryId, Hearing, SetlistId, SetlistStore as _};
    let root = tempfile::tempdir().expect("a folder");
    let mut hub = two_sets(root.path());
    let (sunday, friday) = (SetlistId("sunday".into()), SetlistId("friday".into()));
    home::open_as_it_says(&mut hub, &sunday, EntryId(1), 0.0).expect("opening");
    opened(&mut hub).expect("opened");
    assert_eq!(hub.engine().hearing(), Hearing::Stems);
    // Another listened to: the first isn't kept that way.
    browse(&mut hub, false, &friday, EntryId(1), 0.0).expect("looked at");
    play(&mut hub, false, &friday, Some(EntryId(1)), 0.0).expect("listened to");
    assert!(hub.engine().hearing().is_reference());
    let kept = hub.engine().setlist_store().expect("the setlists").setlists();
    assert!(
        kept.setlists().all(|set| set.details.hear == Hearing::Stems),
        "listening changes no set"
    );
    home::open_as_it_says(&mut hub, &sunday, EntryId(2), 0.0).expect("opening");
    opened(&mut hub).expect("opened");
    assert_eq!(hub.engine().hearing(), Hearing::Stems);
}

/// Loading a set gives the window back at once: the engine opens it on a
/// thread of its own, and what comes after (Play) waits for it.
#[test]
fn a_set_opens_apart_from_the_window_and_what_follows_waits_for_it() {
    use setlist::{EntryId, SetPerformer as _, SetlistId};
    let root = tempfile::tempdir().expect("a folder");
    let mut hub = two_sets(root.path());
    let friday = SetlistId("friday".into());
    let nothing = loaded(&hub, false);
    let seen = std::rc::Rc::new(std::cell::RefCell::new(None));
    let after = {
        let seen = seen.clone();
        Box::new(move |hub: &mut Hub, _: f64| {
            *seen.borrow_mut() = hub
                .engine()
                .performer()
                .and_then(|performer| performer.performance())
                .map(|performance| performance.current);
            Ok(())
        })
    };
    assert!(home::play_from(&mut hub, &nothing, &friday, Some(EntryId(2)), 0.0, after).expect("opening"));
    assert!(hub.opening_in_window(), "the window has its frame back while the set opens");
    assert_eq!(hub.sets().shown, None, "not shown before it's open");
    assert_eq!(*seen.borrow(), None, "nothing follows yet");
    opened(&mut hub).expect("opened");
    assert_eq!(hub.sets().shown.as_ref(), Some(&friday));
    assert_eq!(*seen.borrow(), Some(EntryId(2)), "then what follows, on the song asked for");
}

/// The windows have a set's song as soon as it's read too; the set is shown,
/// and what follows done, once the engine is.
#[test]
fn a_sets_song_is_in_the_window_before_the_engine_is_done_with_it() {
    use setlist::{EntryId, SetlistId};
    let root = tempfile::tempdir().expect("a folder");
    let network = Arc::new(carrier_fake::FakeNetwork::new());
    let mut running = super::two_studios::Running::on(network, super::common::engine(), 1, carrier::ConnectionAction::Share);
    two_sets_on(&running.engine, root.path());
    super::two_studios::settle(&mut [&mut running]);
    let friday = SetlistId("friday".into());
    home::open_as_it_says(&mut running.hub, &friday, EntryId(1), 0.0).expect("opening");
    while running.hub.windows_wait() {
        assert!(running.hub.step_opening(0.0).is_none(), "not over before the window has it");
        std::thread::yield_now();
    }
    assert!(running.hub.follow(0.0), "the window follows in the same frame");
    let tracks = |person: &crate::studio::Studio| -> Vec<String> {
        let project = person.project();
        project.tracks.all().iter().map(|track| track.name.clone()).collect()
    };
    assert_eq!(tracks(&running.person.borrow()), ["Song 3"], "with nothing received");
    assert_eq!(running.hub.sets().shown, None, "the set isn't shown before it's open");
    opened(&mut running.hub).expect("opens");
    assert_eq!(running.hub.sets().shown.as_ref(), Some(&friday));
    assert_eq!(tracks(&running.person.borrow()), ["Song 3"]);
}

/// A project opened from a file that isn't a session, edited: saved in a
/// song of its own, apart from the caller, and that song is the recent one.
#[test]
fn an_edited_import_is_saved_in_a_song_of_its_own() {
    let root = tempfile::tempdir().expect("a folder");
    let (recents, places) = (places(root.path()).home, places(root.path()));
    let songs = places.songs.clone();
    let hub = hub();
    let engine = hub.engine().clone();
    engine.keep_untitled_in(studio_engine::UntitledHome {
        folder: Box::new(move |name| launcher_home::new_project_folder(&songs, name)),
        claim: Box::new(|_| Ok(())),
        saved: Box::new(move |folder| recents.note(folder, 1)),
    });
    let file = root.path().join("Demo.json");
    std::fs::write(&file, r#"{"tracks": [{"id": 1, "name": "Kick"}], "items": []}"#).expect("written");
    engine.open(&file).expect("it opens");
    assert_eq!(engine.untitled_home(), None, "nothing done in it");
    engine
        .project
        .execute(
            track::TrackAction::AddTrack {
                track: track::Track::new(track::TrackId(2), "Snare"),
            }
            .into(),
        )
        .expect("a track");
    let folder = engine.untitled_home().expect("somewhere to keep it");
    let going = home::keep_untitled(&engine, &places, engine.document(), folder.clone()).expect("begun");
    let over = loop {
        match going.over() {
            Some(over) => break over,
            None => std::thread::yield_now(),
        }
    };
    assert_eq!(over, Ok(Some(folder.clone())));
    assert_eq!(hub.session_folder().as_deref(), Some(folder.as_path()));
    assert_eq!(engine.untitled_home(), None);
    let recents = std::fs::read_to_string(root.path().join("recent.json")).expect("the recent projects");
    assert!(recents.contains("Demo"), "{recents}");
}

/// Browsing never unloads the loaded set (docs/devices-and-modes.md,
/// Loaded): another setlist's song looked at is only read, the song
/// playing isn't moved, and only a play press replaces the set.
#[test]
fn browsing_another_set_leaves_the_loaded_set_and_only_play_replaces_it() {
    use setlist::{EntryId, SetlistId};
    let root = tempfile::tempdir().expect("a folder");
    let mut hub = two_sets(root.path());
    let (sunday, friday) = (SetlistId("sunday".into()), SetlistId("friday".into()));
    // Nothing loaded: the first set looked at opens.
    browse(&mut hub, false, &sunday, EntryId(1), 0.0).expect("opened");
    assert_eq!(hub.sets().shown.as_ref(), Some(&sunday));
    let folder = hub.engine().session_folder();
    // Another set's song, looked at: read from its file, Sunday stays.
    browse(&mut hub, false, &friday, EntryId(1), 0.0).expect("only read");
    assert_eq!(hub.sets().shown.as_ref(), Some(&sunday), "the loaded set stays");
    assert_eq!(hub.engine().session_folder(), folder, "the engine untouched");
    // Sunday's other song while it plays: not moved.
    browse(&mut hub, true, &sunday, EntryId(2), 0.0).expect("only read");
    assert_eq!(hub.engine().session_folder(), folder, "the song playing stays");
    // Stopped: gone to.
    browse(&mut hub, false, &sunday, EntryId(2), 0.0).expect("gone to");
    assert!(hub.engine().session_folder().is_some_and(|folder| folder.ends_with("Song 2")));
    // A play press on Friday replaces it.
    assert!(play(&mut hub, false, &friday, Some(EntryId(1)), 0.0).expect("opened"));
    assert_eq!(hub.sets().shown.as_ref(), Some(&friday));
    assert!(hub.engine().session_folder().is_some_and(|folder| folder.ends_with("Song 3")));
}

#[test]
fn opening_a_reaper_file_from_the_window_imports_without_claiming_its_folder() {
    let root = tempfile::tempdir().unwrap();
    let places = std::rc::Rc::new(places(root.path()));
    places.locks.share_on(root.path().join("relay.sock"));
    let mut hub = hub();
    home::new_project(&mut hub, &places, 0.0).unwrap();
    let file = hub.engine().save().unwrap();
    let original = std::fs::read(&file).unwrap();
    let document = hub.engine().document();
    let rpp = root.path().join("Band.RPP");
    std::fs::write(&rpp, "<REAPER_PROJECT 0.1 \"7.0\" 0\n<TRACK\nNAME Vox\n>\n>\n").unwrap();
    home::open_project(&mut hub, &places, &rpp, 0.0).unwrap();
    opened(&mut hub).unwrap();
    assert_eq!(hub.engine().imported_from().as_deref(), Some(rpp.as_path()));
    assert!(places.locks.held().is_none());
    places.locks.settle();
    assert_eq!(places.recents().list().len(), 1);
    assert!(hub.engine().session_folder().is_none());
    assert_ne!(hub.engine().document(), document);
    assert_eq!(std::fs::read(file).unwrap(), original);
    assert!(!root.path().join(".session-host").exists());
}

#[test]
fn session_starts_at_home_on_phone_and_setlists_on_desktop() {
    use launcher_model::navigation::{App, Place};
    let first = if cfg!(feature = "phone") { Place::Home } else { Place::Setlists };
    assert_eq!(home::first_page(App::Session).place, first);
    assert_eq!(home::first_page(App::Studio).place, Place::Home);
}
