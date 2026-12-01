//! What people see of each other, in the window: another person's
//! selection outlined in their colour, their pointer at its time with the
//! track it's over; and the Collaborate screenset's thin track panel.

mod common;

use common::{Room, Window, engine, run};
use item::{Item, ItemId};
use project::{Project, ProjectState};
use timeline::{Pick, TimelineAction};
use timeline_view_model::gesture::PointerAt;
use track::{Track, TrackId};

fn room() -> Room {
    let engine = engine();
    let song = ProjectState::from_parts(
        [Track::new(TrackId(1), "Drums"), Track::new(TrackId(2), "Bass")],
        [Item::new(ItemId(10), TrackId(1), "audio", 1.0, 2.0)],
    );
    engine.project.execute_all(song.building_actions()).expect("the song builds");
    Room::new(engine, 0)
}

#[test]
fn another_persons_selection_is_outlined_in_their_colour() {
    let mut room = room();
    let (cody, carter) = (room.join(1, "Cody"), room.join(2, "Carter"));
    room.pump();
    // Cody's colour as Carter's session gives it (`Session::hue_of`: by
    // place among the people here, so no two share one).
    let hue = carter.borrow().session().hue_of(common::author(1).person);
    let mut carters = Window::open(carter, None);
    // Their colour as the arrangement's pages are handed it (an item's edge).
    let colour = timeline_view::person_colour(hue);
    let outlined = format!("stroke=\"rgb({},{},{})\"", colour.r, colour.g, colour.b);
    assert!(!carters.html().contains(&outlined), "nothing of Cody's yet");

    run(&cody, TimelineAction::SelectItems { items: vec![ItemId(10)], how: Pick::Only }).expect("a selection");
    cody.borrow_mut().send_presence(room.now_ms);
    room.pump();
    carters.tick();
    assert!(carters.html().contains(&outlined), "Cody's item, outlined in Cody's colour");
}

#[test]
fn another_persons_pointer_has_its_time_and_track() {
    let mut room = room();
    let (cody, carter) = (room.join(1, "Cody"), room.join(2, "Carter"));
    room.pump();
    let mut codys = Window::open(cody.clone(), Some(room.hub.clone()));
    let mut carters = Window::open(carter.clone(), None);

    // What Cody's arrangement reports as his pointer crosses the bass lane.
    codys.does(|screen| screen.pointer_at(Some(PointerAt { seconds: 2.5, track: Some(TrackId(2)), across: 0.5 })));
    cody.borrow_mut().send_presence(room.now_ms);
    room.pump();
    carters.tick();

    let others = carter.borrow().others();
    let pointer = others[0].presence.pointer.expect("Cody's pointer");
    assert_eq!((pointer.seconds, pointer.track), (2.5, Some(TrackId(2))));
    assert!(carters.html().contains("Cody · Bass"), "drawn with his name and the track he's over");
}

/// Every kind of someone else's presence reaches the other window, drawn
/// by its page under their name (#1137): their time selection, razor area
/// and edit cursor, the tool their pointer holds, and a marquee they're in
/// the middle of.
#[test]
fn another_persons_selections_and_what_theyre_in_the_middle_of_are_drawn_as_theirs() {
    let mut room = room();
    let (cody, carter) = (room.join(1, "Cody"), room.join(2, "Carter"));
    room.pump();
    let mut codys = Window::open(cody.clone(), Some(room.hub.clone()));
    let mut carters = Window::open(carter.clone(), None);

    run(&cody, TimelineAction::SetTimeSelection { range: Some(timeline::Range { start: 1.0, end: 2.0 }) }).expect("time");
    run(&cody, TimelineAction::SetRazor { areas: vec![timeline::RazorArea { track: TrackId(2), range: timeline::Range { start: 3.0, end: 4.0 } }], how: Pick::Only }).expect("a razor area");
    codys.does(|screen| screen.pointer_at(Some(PointerAt { seconds: 2.5, track: Some(TrackId(2)), across: 0.5 })));
    let marquee = timeline::Gesture::Marquee {
        from: timeline::Spot { seconds: 0.5, track: Some(TrackId(1)), down: 0.2 },
        to: timeline::Spot { seconds: 2.5, track: Some(TrackId(2)), down: 0.5 },
    };
    codys.does(|screen| screen.hold(timeline::Tool::Marquee, Some(marquee)));
    cody.borrow_mut().send_presence(room.now_ms);
    room.pump();
    carters.tick();

    let html = carters.html();
    for kind in ["time", "razor", "cursor", "marquee", "pointer"] {
        assert!(html.contains(&format!("data-presence=\"{kind}\" data-person=\"Cody\"")), "Cody's {kind}");
    }
    assert!(html.contains("Cody · marquee · Bass"), "his pointer says the tool he holds");
    // Let go: the marquee is gone from Carter's window.
    codys.does(|screen| screen.hold(timeline::Tool::Pointer, None));
    cody.borrow_mut().send_presence(room.now_ms);
    room.pump();
    carters.tick();
    assert!(!carters.html().contains("data-presence=\"marquee\""), "let go, no marquee");
}

#[test]
fn the_collaborate_screenset_has_a_thin_track_panel() {
    let mut room = room();
    let cody = room.join(1, "Cody");
    room.pump();
    let thin = Window::open_on(cody.clone(), None, "Collaborate");
    let full = Window::open_on(cody, None, "Edit");
    assert!(thin.html().contains("width:150px; overflow:hidden"), "the track panel, 150 px");
    assert!(!full.html().contains("width:150px; overflow:hidden"), "Edit's is full width");
}

/// Nothing about other people is drawn outside a page (#1137): no source
/// file of this crate paints a person's colour itself (`hsl(` from a hue);
/// every presence page is handed `person.color` and draws it.
#[test]
fn no_presence_is_drawn_in_code() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut stack = vec![src];
    let mut drawn_here = Vec::new();
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("the sources").flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                let text = std::fs::read_to_string(&path).expect("a source");
                if text.lines().any(|line| line.contains("hsl(") && !line.trim_start().starts_with("//")) {
                    drawn_here.push(path.display().to_string());
                }
            }
        }
    }
    assert_eq!(drawn_here, Vec::<String>::new(), "a person's colour painted in code");
}
