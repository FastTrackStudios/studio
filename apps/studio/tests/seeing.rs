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
