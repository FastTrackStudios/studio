//! A panel in a window of its own, on a pretend desktop: its key goes round
//! three ways, a screenset brings its windows back where they were, also
//! once a display has gone, and what's selected in one is in the others.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use dock_model::own_window::{Display, Opens, WindowPlace};

use super::common::{Room, Window, engine, run};
use crate::own_windows::{Own, OwnPanels, PERFORMANCE, WindowHost};
use crate::screen::{EDITOR, Screen};
use crate::studio::Studio;

/// The windows open on the pretend desktop, and the displays it has.
#[derive(Default)]
struct Desk {
    open: BTreeMap<String, Opens>,
    displays: Vec<Display>,
}

struct Pretend(Rc<RefCell<Desk>>);

impl WindowHost for Pretend {
    fn open(&self, kind: &str, _title: &str, opens: &Opens) {
        self.0.borrow_mut().open.insert(kind.to_owned(), opens.clone());
    }

    fn close(&self, kind: &str) {
        self.0.borrow_mut().open.remove(kind);
    }

    fn is_open(&self, kind: &str) -> bool {
        self.0.borrow().open.contains_key(kind)
    }

    fn displays(&self) -> Vec<Display> {
        self.0.borrow().displays.clone()
    }
}

fn display(name: &str, width: f32) -> Display {
    Display {
        name: name.into(),
        size: (width, 1_440.0),
        corner: (0.0, 0.0),
    }
}

fn at(display: &str, x: f32) -> WindowPlace {
    WindowPlace {
        display: display.into(),
        desktop: None,
        tiled: false,
        at: Some((x, 30.0)),
        size: (800.0, 500.0),
    }
}

/// The main window on `desk`, its windows kept in `folder`.
struct Main {
    room: Room,
    studio: Rc<RefCell<Studio>>,
    window: Window,
    panels: Rc<OwnPanels>,
}

fn main_on(desk: &Rc<RefCell<Desk>>, folder: &std::path::Path, screenset: &str) -> Main {
    let engine = engine();
    let mut room = Room::new(engine, 0);
    let studio = room.join(1, "Cody");
    room.follows(&studio);
    run(
        &studio,
        track::TrackAction::AddTrack {
            track: track::Track::new(track::TrackId(1), "Drums"),
        },
    )
    .expect("a track");
    room.pump();
    let mut window = Window::open_on(studio.clone(), Some(room.hub.clone()), screenset);
    let panels = OwnPanels::new(Box::new(Pretend(desk.clone())), Some(folder.join("windows.json")));
    *window.screen.own_windows.borrow_mut() = Some(Own::main(panels.clone()));
    window.tick();
    Main {
        room,
        studio,
        window,
        panels,
    }
}

impl Main {
    fn press(&mut self, kind: &str) {
        self.window
            .does(|screen| screen.toggle_panel(kind))
            .expect("the panel is this window's");
        self.window.tick();
    }

    /// Whether `kind` is in the main window, and in one of its own.
    fn shows(&mut self, desk: &Rc<RefCell<Desk>>, kind: &str) -> (bool, bool) {
        let docked = self.window.does(|screen| {
            let space = screen.dockspace().expect("a dock");
            space.of_kind(kind).any(|panel| space.on_screen(panel.id))
        });
        (docked, desk.borrow().open.contains_key(kind))
    }

    /// `kind`'s own window, as the desktop's host makes it.
    fn panel(&self, kind: &str, place: Option<WindowPlace>) -> Window {
        let main = super::common::platform(self.studio.clone(), Some(self.room.hub.clone()), "Session");
        let platform = self.panels.platform(&main, kind).expect("it joins");
        let own = Own::panel(self.panels.clone(), kind, Box::new(move || place.clone()));
        Window::hosted(platform, |screen: &Screen| *screen.own_windows.borrow_mut() = Some(own))
    }
}

#[test]
fn a_panels_key_goes_from_the_main_window_to_one_of_its_own_to_closed() {
    let folder = tempfile::tempdir().expect("a folder");
    for kind in ["mixer", EDITOR, "fx-row", PERFORMANCE] {
        let desk = Rc::new(RefCell::new(Desk::default()));
        let mut main = main_on(&desk, &folder.path().join(kind), "Session");
        while main.shows(&desk, kind) != (false, false) {
            main.press(kind);
        }
        let mut went = Vec::new();
        for _ in 0..4 {
            main.press(kind);
            went.push(main.shows(&desk, kind));
        }
        assert_eq!(went, [(true, false), (false, true), (false, false), (true, false)], "{kind}");
    }
}

#[test]
fn a_screenset_brings_its_windows_back_where_they_were_and_a_lost_display_loses_none() {
    let folder = tempfile::tempdir().expect("a folder");
    let desk = Rc::new(RefCell::new(Desk {
        displays: vec![display("LEFT", 1_440.0), display("RIGHT", 2_560.0)],
        ..Desk::default()
    }));
    let mut main = main_on(&desk, folder.path(), "Session");
    while !main.shows(&desk, "mixer").1 {
        main.press("mixer");
    }
    main.panels.moved("mixer", at("LEFT", 10.0));
    main.panels.moved("mixer", at("RIGHT", 900.0));

    let show = |main: &mut Main, set: &str| {
        main.window.does(|screen| crate::launcher::recall(screen, set));
        main.window.tick();
    };
    show(&mut main, "Edit");
    assert!(desk.borrow().open.is_empty(), "that window was beside the other screenset");
    show(&mut main, "Session");
    assert_eq!(desk.borrow().open["mixer"], Opens::At(at("RIGHT", 900.0)));
    drop(main);

    // Started again with the right one unplugged, then plugged in.
    for (displays, x, on) in [(1, 10.0, "LEFT"), (2, 900.0, "RIGHT")] {
        let desk = Rc::new(RefCell::new(Desk {
            displays: desk.borrow().displays[..displays].to_vec(),
            ..Desk::default()
        }));
        let main = main_on(&desk, folder.path(), "Session");
        assert_eq!(desk.borrow().open["mixer"], Opens::At(at(on, x)));
        drop(main);
    }
}

#[test]
fn a_window_shut_by_hand_stays_shut() {
    let folder = tempfile::tempdir().expect("a folder");
    let desk = Rc::new(RefCell::new(Desk::default()));
    let mut main = main_on(&desk, folder.path(), "Session");
    while !main.shows(&desk, "mixer").1 {
        main.press("mixer");
    }
    desk.borrow_mut().open.clear();
    main.window.tick();
    main.window.tick();
    assert!(desk.borrow().open.is_empty(), "it isn't opened again");
    main.press("mixer");
    assert_eq!(main.shows(&desk, "mixer"), (true, false), "its key starts round again");
}

#[test]
fn a_panels_window_holds_it_alone_says_where_it_is_and_selects_with_the_main_one() {
    let folder = tempfile::tempdir().expect("a folder");
    let desk = Rc::new(RefCell::new(Desk {
        displays: vec![display("RIGHT", 2_560.0)],
        ..Desk::default()
    }));
    let mut main = main_on(&desk, folder.path(), "Session");
    while !main.shows(&desk, "mixer").1 {
        main.press("mixer");
    }
    let mut mixer = main.panel("mixer", Some(at("RIGHT", 55.0)));
    main.room.pump();
    mixer.tick();
    let kinds = mixer.does(|screen| {
        let space = screen.dockspace().expect("a dock");
        space.panels.iter().map(|panel| panel.kind.as_str().to_owned()).collect::<Vec<_>>()
    });
    assert_eq!(kinds, ["mixer"]);

    let select = |window: &mut Window, tracks: Vec<track::TrackId>| {
        window.does(|screen| {
            screen.run_action(
                timeline::TimelineAction::SelectTracks {
                    tracks,
                    how: timeline::Pick::Only,
                }
                .into(),
            )
        });
        window.tick();
    };
    let selected = |window: &Window| window.screen.platform.studio.borrow().timeline().presence.tracks.clone();
    select(&mut main.window, vec![track::TrackId(1)]);
    mixer.tick();
    assert_eq!(
        selected(&mixer),
        [track::TrackId(1)],
        "selected in the arrangement, so in the mixer"
    );
    select(&mut mixer, vec![]);
    main.window.tick();
    assert!(selected(&main.window).is_empty(), "and back");

    // Its key, pressed in it, is the main window's: it closes.
    mixer.does(|screen| screen.toggle_panel("mixer")).expect("handed on");
    main.window.tick();
    main.window.tick();
    assert_eq!(main.shows(&desk, "mixer"), (false, false));
    let kept = std::fs::read_to_string(folder.path().join("windows.json")).expect("kept");
    assert!(kept.contains("RIGHT") && kept.contains("55"), "where it was is kept: {kept}");
}

#[test]
fn a_window_opened_on_something_selected_has_it_once_the_song_is_there() {
    let folder = tempfile::tempdir().expect("a folder");
    let desk = Rc::new(RefCell::new(Desk {
        displays: vec![display("RIGHT", 2_560.0)],
        ..Desk::default()
    }));
    let mut main = main_on(&desk, folder.path(), "Session");
    main.window.does(|screen| {
        screen.run_action(
            timeline::TimelineAction::SelectTracks {
                tracks: vec![track::TrackId(1)],
                how: timeline::Pick::Only,
            }
            .into(),
        )
    });
    main.window.tick();
    while !main.shows(&desk, "mixer").1 {
        main.press("mixer");
    }
    let mut mixer = main.panel("mixer", Some(at("RIGHT", 55.0)));
    // Its first frame comes before the engine has sent it the song. The app
    // reads what's sent on another thread, so one that took the selection now
    // would look for it in an empty song, and drop it.
    let has = |window: &Window| {
        let studio = window.screen.platform.studio.borrow();
        (studio.project().tracks.all().len(), studio.timeline().presence.tracks.clone())
    };
    assert_eq!(has(&mixer), (0, vec![]), "a window just made");
    mixer.does(|screen| crate::own_windows::follow(screen, 0.0));
    assert_eq!(has(&mixer), (0, vec![]), "nothing taken before the song is there");
    main.room.pump();
    mixer.tick();
    mixer.tick();
    assert_eq!(has(&mixer), (1, vec![track::TrackId(1)]), "selected before its window was there");
}
