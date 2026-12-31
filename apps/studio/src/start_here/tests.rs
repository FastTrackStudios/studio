//! The first run's card: when it's shown, each of its presses, and what
//! they do to a song and to this device's settings, on made-up folders.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use super::*;
use crate::hub::Hub;
use crate::launcher::{FolderLocks, Places};

#[test]
fn it_is_shown_on_a_first_run_over_an_empty_song_until_it_is_answered() {
    let first = Card::opening(true, false, 1, false);
    assert!(first.is_shown(true), "the empty song the first launch made");
    assert!(!first.is_shown(false), "a song being worked on");
    assert!(!Card::opening(true, true, 1, true).is_shown(true), "answered before");
    assert!(
        !Card::opening(true, false, 2, false).is_shown(true),
        "songs were opened here before it was made"
    );
    assert!(!Card::opening(false, false, 0, false).is_shown(true), "Session's alone");
    let again = Card {
        asked: true,
        ..Card::opening(true, true, 9, false)
    };
    assert!(again.is_shown(false), "asked for: over any song");
}

#[derive(Clone, Default)]
struct Pressed(Rc<RefCell<Vec<Press>>>);

#[component]
fn Page() -> Element {
    let pressed: Pressed = use_context();
    let brought: Option<Brought> = use_context();
    rsx! {
        div { style: "position:absolute;inset:0;background:#111214;",
            StartHereCard { old: true, brought, on_press: move |press| pressed.0.borrow_mut().push(press) }
        }
    }
}

#[test]
fn every_row_is_pressed_on_a_phone_and_on_a_desk() {
    let out = Path::new(crate::tests::target_tmpdir()).join("start-here");
    std::fs::create_dir_all(&out).unwrap();
    for (width, height) in [(402, 874), (1280, 800)] {
        let pressed = Pressed::default();
        let brought = Some(Brought {
            changes: 3,
            left: vec!["the theme example › night: choose a look in Settings › Appearance".into()],
        });
        let vdom = VirtualDom::new(Page).with_root_context(pressed.clone()).with_root_context(brought);
        let mut window = headless_window::Headless::new(vdom, (width, height), 0.);
        window.settle(16.);
        headless_window::write_png(&out.join(format!("{width}.png")), &window.pixels()).unwrap();
        let (left, _, wide, _) = window.find("[data-start-here]").expect("the card");
        assert!(
            left >= 0. && left + wide <= width as f32,
            "{width}: it fits, {left} and {wide} wide"
        );
        assert!(window.find("[data-start-here-brought=3]").is_some());
        for (n, mark) in ["sound", "open", "example", "old", "explore"].into_iter().enumerate() {
            // Where it's drawn: `find` cuts at the window before the card's
            // centring moves it, which loses its right half on a phone.
            let tree = window.tree();
            let row = tree.elements.iter().find(|e| e.attr("data-start-here-press") == Some(mark));
            let (x, y, w, h) = row.unwrap_or_else(|| panic!("{width}, {mark}: {}", tree.snapshot())).rect;
            let at = (x + w / 2., y + h / 2.);
            let now = 100. + 100. * n as f64;
            window.down(at, now);
            window.up(at, now + 30.);
            window.settle(now + 60.);
        }
        assert_eq!(
            *pressed.0.borrow(),
            [Press::Sound, Press::Open, Press::Example, Press::Old, Press::Explore],
            "{width}"
        );
    }
}

fn hub() -> Hub {
    let engine = crate::start_engine(studio_engine::Config {
        output: studio_engine::Output::Offline,
        ..studio_engine::Config::default()
    })
    .expect("the offline output always opens");
    Hub::alone(Arc::new(engine))
}

#[test]
fn the_example_song_is_a_song_of_its_own_in_the_songs_folder() {
    use project::Project as _;
    let root = tempfile::tempdir().unwrap();
    let places = Places {
        home: launcher_home::Places {
            songs: root.path().join("Songs"),
            setlists: root.path().join("Setlists"),
            recent_file: Some(root.path().join("recent.json")),
            presets: root.path().join("Presets"),
            person: None,
        },
        locks: FolderLocks::default(),
        asks: RefCell::default(),
        start: crate::launcher::Start::default(),
    };
    let mut hub = hub();
    for name in ["Example song", "Example song 2"] {
        crate::launcher::example(&mut hub, &places, 0.0).expect("made");
        let folder = places.songs.join(name);
        assert_eq!(hub.session_folder().as_deref(), Some(folder.as_path()));
        let song = hub.engine().project.state();
        assert_eq!((song.tracks.len(), song.items.all().len()), (4, 10));
        assert!(folder.join("Media/drums.wav").is_file());
    }
}

#[test]
fn old_settings_are_taken_up_and_what_is_chosen_here_stays() {
    let old = tempfile::tempdir().unwrap();
    let places = old_settings::Places::under(old.path());
    std::fs::create_dir_all(&places.settings).unwrap();
    std::fs::create_dir_all(places.keymap.parent().unwrap()).unwrap();
    let device = r#"{"output_device":"Example Interface","sample_rate":44100,"buffer_size":128}"#;
    std::fs::write(places.settings.join("audio-device.json"), device).unwrap();
    std::fs::write(&places.keymap, r#"{"keymap":{"normal":{"p p":"FTS_SESSION_TOGGLE_PLAYBACK"}}}"#).unwrap();
    let hub = hub();
    let engine = hub.engine();
    let bring = || {
        let changes = old_settings::read(&places).changes(&engine.device_settings());
        let made = changes.actions.len();
        for action in changes.actions {
            taken_up(engine, session::Author::LOCAL, action).expect("taken up");
        }
        (made, changes.not_carried.len())
    };
    assert_eq!(bring(), (2, 0));
    let after = engine.device_settings();
    assert_eq!(
        (
            after.output.output_device.as_str(),
            after.output.sample_rate,
            after.output.buffer_size
        ),
        ("Example Interface", 44_100, 128)
    );
    assert_eq!(after.key_bindings.yours().expect("your keys").bindings.len(), 1);
    assert_eq!(bring(), (0, 2), "again: what's here already stays");
    assert_eq!(engine.device_settings(), after);
    assert_eq!(
        std::fs::read_to_string(places.settings.join("audio-device.json")).unwrap(),
        device,
        "only read"
    );
}
