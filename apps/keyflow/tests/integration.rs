//! Keyflow, whole: the desktop host over a real library on disk, its
//! screens drawn headless, and a Session played on an in-memory show link
//! timed by a manual clock, so every run is the same run.
//!
//! - [`a_setlist_opens_a_chart_transposes_and_follows_playback`]: open a
//!   set, read a song's chart, move it up a tone, join Session, follow.
//! - [`joining_a_playing_session_follows_its_songs_and_sections`]: the
//!   band member's path: Session plays, Keyflow joins from Home, the chart
//!   follows song and section changes.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use carrier::PeerId;
use carrier_fake::FakeNetwork;
use deterministic::ManualClock;
use dioxus::prelude::*;
use keyflow_desktop_assembly::{Desktop, Folders};
use keyflow_pages::model::{JoinCode, Library, Link};
use keyflow_pages::screen::{Screen, Tab};
use keyflow_pages::{HostRef, KeyflowApp, KeyflowAppProps, KeyflowHost as _};
use show_follow::Cue;
use show_link::{HOST, ShowHost};
use show_position::ShowPosition;

/// A phone held upright.
const PHONE: (u32, u32) = (390, 844);
/// One step of the manual clock: Session's publishing gap and then some.
const STEP: Duration = Duration::from_millis(30);

/// Session's side: the show link's host on the in-memory network.
struct Session {
    host: ShowHost,
    clock: ManualClock,
}

impl Session {
    fn now(&self) -> f64 {
        self.clock.now().as_secs_f64() * 1_000.0
    }

    /// Session playing `entry` `seconds` in, in `section`, one step on.
    fn plays(&mut self, entry: u64, seconds: f64, section: &str) {
        self.clock.advance(STEP);
        let now = self.now();
        let _ = self.host.poll(now);
        let position = ShowPosition {
            seconds,
            stamp: now,
            playing: true,
            ..ShowPosition::default()
        };
        self.host.publish(
            Cue {
                entry: Some(entry),
                position,
                section: Some(section.to_owned()),
            },
            now,
        );
    }
}

/// The made-up library in `root`, Keyflow's host over it joining on
/// `network`, and Session hosting the show there, both on `clock`.
fn keyflow_and_session(root: &Path) -> (Rc<Desktop>, Session) {
    let folders = library_bundle::Folders::in_root(root);
    let store = setlist_files::FolderStore::new(setlist_files::Folders {
        songs: folders.songs.clone(),
        setlists: folders.setlists.clone(),
    });
    library_bundle::give_made_up(&folders, 20_000, &store).expect("the made-up library");
    let network = FakeNetwork::new();
    let clock = ManualClock::new();
    let session = Session {
        host: ShowHost::new(Arc::new(network.join(HOST))),
        clock: clock.clone(),
    };
    let dial: keyflow_desktop_assembly::Dial =
        Box::new(move |_: &JoinCode| Ok(Arc::new(network.join(PeerId(2_001))) as carrier::CarrierRef));
    let ticks = clock.clone();
    let desktop = Desktop::with(
        Folders {
            songs: folders.songs,
            setlists: folders.setlists,
            show_pass: None,
            home: root.join("keyflow"),
        },
        dial,
        Rc::new(move || ticks.now().as_secs_f64() * 1_000.0),
    );
    (Rc::new(desktop), session)
}

/// The entry ids of the first set's songs, in order.
fn entries(library: &Library) -> Vec<u64> {
    library.sets[0].songs.iter().map(|song| song.entry).collect()
}

/// Keyflow's screens at `size`, opened on `start`, drawn with no screen.
fn drawn(host: &Rc<Desktop>, start: Screen, size: (u32, u32)) -> headless_window::Headless {
    let props = KeyflowAppProps::new(HostRef(host.clone()), f64::from(size.0), start);
    let mut window = headless_window::Headless::new(VirtualDom::new_with_props(KeyflowApp, props), size, 0.0);
    window.settle(0.0);
    window
}

/// The value of attribute `name` on the first element that has it.
fn shown(window: &headless_window::Headless, name: &str) -> String {
    let tree = window.tree();
    let found = headless_window::find_matching(&tree, &format!("[{name}]"), None).unwrap_or_else(|| panic!("nothing has {name}"));
    tree.elements[found].attr(name).unwrap_or_default().to_owned()
}

/// `selector` pressed in `window`.
fn press(window: &mut headless_window::Headless, selector: &str, now: &RefCell<f64>) {
    let at = window.middle(selector).unwrap_or_else(|| panic!("nothing matches {selector}"));
    *now.borrow_mut() += 50.0;
    let at_ms = *now.borrow();
    window.move_to(at, false, at_ms);
    window.down(at, at_ms);
    window.up(at, at_ms);
    window.settle(at_ms);
}

#[test]
#[ignore = "integration: Keyflow's screens headless over a library on disk and a Session on an in-memory show link"]
fn a_setlist_opens_a_chart_transposes_and_follows_playback() {
    let root = tempfile::tempdir().expect("a folder");
    let (keyflow, mut session) = keyflow_and_session(root.path());
    let now = RefCell::new(0.0);
    let mut window = drawn(&keyflow, Screen::default(), PHONE);
    // Open the set, then its second song.
    press(&mut window, "[data-keyflow-tab=Setlists]", &now);
    press(&mut window, "[data-keyflow-set-at=0]", &now);
    press(&mut window, "[data-keyflow-song-at=1]", &now);
    assert_eq!(shown(&window, "data-keyflow-song-open"), "Paper Boats", "its chart is open");
    let written = shown(&window, "data-keyflow-key");
    // Up a tone.
    press(&mut window, "[data-keyflow-transpose=up]", &now);
    press(&mut window, "[data-keyflow-transpose=up]", &now);
    let moved = shown(&window, "data-keyflow-key");
    assert!(
        moved.ends_with("(+2)") && moved != written,
        "{written} moved up a tone reads {moved}"
    );
    // Join Session, which plays the first song: the chart goes there.
    keyflow.join(&JoinCode {
        address: "stage.local".into(),
        pass: "unused".into(),
    });
    let first = entries(&keyflow.library())[0];
    for _ in 0..4 {
        session.plays(first, 12.0, "Verse 1");
        let _ = keyflow.following();
    }
    let heard = keyflow.following();
    assert!(matches!(heard.link, Link::Up { .. }), "the link is up: {:?}", heard.link);
    let screen = Screen::default().joined().heard(&keyflow.library(), heard.show.as_ref());
    let window = drawn(&keyflow, screen, PHONE);
    assert_eq!(
        shown(&window, "data-keyflow-song-open"),
        "Steady Ground",
        "following, the chart is Session's song"
    );
    assert_eq!(shown(&window, "data-keyflow-section"), "Verse 1", "and its section is lit");
}

#[test]
#[ignore = "integration: Keyflow's screens headless over a library on disk and a Session on an in-memory show link"]
fn joining_a_playing_session_follows_its_songs_and_sections() {
    let root = tempfile::tempdir().expect("a folder");
    let (keyflow, mut session) = keyflow_and_session(root.path());
    let library = keyflow.library();
    let [first, second, ..] = entries(&library)[..] else {
        panic!("the made-up set has songs")
    };
    // Session is already playing when the band member opens Keyflow.
    session.plays(first, 3.0, "Intro");
    // Home offers the join; the code is typed and Join pressed.
    let now = RefCell::new(0.0);
    let mut window = drawn(&keyflow, Screen::default(), PHONE);
    assert_eq!(shown(&window, "data-keyflow-join"), "off", "Home shows the join first");
    keyflow.join(&JoinCode {
        address: "stage.local:47711".into(),
        pass: "unused".into(),
    });
    let mut screen = Screen::default().joined();
    let mut follow = |session: &mut Session, entry, seconds, section: &str| {
        for _ in 0..3 {
            session.plays(entry, seconds, section);
        }
        let heard = keyflow.following();
        screen = screen.heard(&library, heard.show.as_ref());
        (heard, screen)
    };
    // The song Session plays, then its next section, then the next song.
    let (heard, at) = follow(&mut session, first, 20.0, "Verse 1");
    assert!(matches!(heard.link, Link::Up { .. }), "{:?}", heard.link);
    assert_eq!(at.tab, Tab::Chart);
    let window_now = drawn(&keyflow, at, PHONE);
    assert_eq!(shown(&window_now, "data-keyflow-song-open"), "Steady Ground");
    assert_eq!(shown(&window_now, "data-keyflow-section"), "Verse 1");
    let (_, at) = follow(&mut session, first, 41.0, "Chorus");
    assert_eq!(
        shown(&drawn(&keyflow, at, PHONE), "data-keyflow-section"),
        "Chorus",
        "a section change lights the new section"
    );
    let (_, at) = follow(&mut session, second, 2.0, "Intro");
    let changed = drawn(&keyflow, at, PHONE);
    assert_eq!(
        shown(&changed, "data-keyflow-song-open"),
        "Paper Boats",
        "a song change in Session opens the next chart"
    );
    // Leave: Home again offers the join.
    keyflow.leave();
    assert_eq!(keyflow.following().link, Link::Off);
    press(&mut window, "[data-keyflow-tab=Home]", &now);
}
