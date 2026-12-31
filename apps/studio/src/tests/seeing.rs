//! What people see of each other, in the window: another person's
//! selection, their pointer at its time with the track it's over, and what
//! they're in the middle of, handed to the arrangement as theirs; and the
//! Collaborate screenset's thin track panel. The arrangement's canvas
//! paints them by their pages (`timeline-view`'s `presence` tests how
//! each is drawn as theirs).

use super::common;

use common::{Room, Window, engine, run};
use dioxus::prelude::ReadableExt as _;
use item::{Item, ItemId};
use project::{Project, ProjectState};
use timeline::{Pick, TimelineAction};
use timeline_view_model::gesture::PointerAt;
use timeline_view_model::people::Someone;
use track::{Track, TrackId};

/// Cody, as the arrangement in `window` is handed him.
fn cody_in(window: &mut Window) -> Option<Someone> {
    window.does(|screen| screen.people.peek().iter().find(|someone| someone.name == "Cody").cloned())
}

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
fn another_persons_selection_reaches_the_arrangement_in_their_colour() {
    let mut room = room();
    let (cody, carter) = (room.join(1, "Cody"), room.join(2, "Carter"));
    room.pump();
    // Cody's colour as Carter's session gives it (`Session::hue_of`: by
    // place among the people here, so no two share one).
    let hue = carter.borrow().session().hue_of(common::author(1).person);
    let mut carters = Window::open(carter, None);
    assert!(
        cody_in(&mut carters).is_none_or(|cody| cody.presence.items.is_empty()),
        "nothing of Cody's yet"
    );

    run(
        &cody,
        TimelineAction::SelectItems {
            items: vec![ItemId(10)],
            how: Pick::Only,
        },
    )
    .expect("a selection");
    room.now_ms += 200.0;
    cody.borrow_mut().send_presence(room.now_ms);
    room.pump();
    carters.tick();
    // His selection, in his colour: the page outlines it in `person.color`.
    let seen = cody_in(&mut carters).expect("Cody, in Carter's arrangement");
    assert_eq!(seen.presence.items, vec![ItemId(10)], "Cody's item");
    assert_eq!(seen.hue, hue, "in Cody's colour");
    assert!(!seen.is_me);
}

#[test]
fn another_persons_pointer_has_its_time_and_track() {
    let mut room = room();
    let (cody, carter) = (room.join(1, "Cody"), room.join(2, "Carter"));
    room.pump();
    let mut codys = Window::open(cody.clone(), Some(room.hub.clone()));
    let mut carters = Window::open(carter.clone(), None);

    // What Cody's arrangement reports as his pointer crosses the bass lane.
    codys.does(|screen| {
        screen.pointer_at(Some(PointerAt {
            seconds: 2.5,
            track: Some(TrackId(2)),
            across: 0.5,
        }))
    });
    room.now_ms += 200.0;
    cody.borrow_mut().send_presence(room.now_ms);
    room.pump();
    carters.tick();

    let others = carter.borrow().others();
    let pointer = others[0].presence.pointer.expect("Cody's pointer");
    assert_eq!((pointer.seconds, pointer.track), (2.5, Some(TrackId(2))));
    let seen = cody_in(&mut carters).expect("Cody, in Carter's arrangement");
    let (spot, _) = seen.pointer.expect("his pointer, handed to the arrangement");
    assert_eq!((spot.seconds, spot.track), (2.5, Some(TrackId(2))), "at its time, over Bass");
}

/// Every kind of someone else's presence reaches the other window, drawn
/// by its page under their name (#1137): their time selection, razor area
/// and edit cursor, the tool their pointer holds, and a marquee they're in
/// the middle of.
#[test]
fn another_persons_selections_and_what_theyre_in_the_middle_of_reach_the_arrangement_as_theirs() {
    let mut room = room();
    let (cody, carter) = (room.join(1, "Cody"), room.join(2, "Carter"));
    room.pump();
    let mut codys = Window::open(cody.clone(), Some(room.hub.clone()));
    let mut carters = Window::open(carter.clone(), None);

    run(
        &cody,
        TimelineAction::SetTimeSelection {
            range: Some(timeline::Range { start: 1.0, end: 2.0 }),
        },
    )
    .expect("time");
    run(
        &cody,
        TimelineAction::SetRazor {
            areas: vec![timeline::RazorArea {
                track: TrackId(2),
                range: timeline::Range { start: 3.0, end: 4.0 },
            }],
            how: Pick::Only,
        },
    )
    .expect("a razor area");
    codys.does(|screen| {
        screen.pointer_at(Some(PointerAt {
            seconds: 2.5,
            track: Some(TrackId(2)),
            across: 0.5,
        }))
    });
    let marquee = timeline::Gesture::Marquee {
        from: timeline::Spot {
            seconds: 0.5,
            track: Some(TrackId(1)),
            down: 0.2,
        },
        to: timeline::Spot {
            seconds: 2.5,
            track: Some(TrackId(2)),
            down: 0.5,
        },
    };
    codys.does(|screen| screen.hold(timeline::Tool::Marquee, Some(marquee.clone())));
    room.now_ms += 200.0;
    cody.borrow_mut().send_presence(room.now_ms);
    room.pump();
    carters.tick();

    let seen = cody_in(&mut carters).expect("Cody, in Carter's arrangement");
    assert_eq!(
        seen.presence.time_selection,
        Some(timeline::Range { start: 1.0, end: 2.0 }),
        "Cody's time"
    );
    assert_eq!(seen.presence.razor.len(), 1, "Cody's razor area");
    assert_eq!(
        seen.pointer.map(|(_, tool)| tool),
        Some(timeline::Tool::Marquee),
        "his pointer holds the marquee"
    );
    assert_eq!(seen.gesture, Some(marquee), "the marquee he's drawing");
    // Let go: the marquee is gone from Carter's window.
    codys.does(|screen| screen.hold(timeline::Tool::Pointer, None));
    room.now_ms += 200.0;
    cody.borrow_mut().send_presence(room.now_ms);
    room.pump();
    carters.tick();
    assert_eq!(cody_in(&mut carters).and_then(|cody| cody.gesture), None, "let go, no marquee");
}

#[test]
fn the_collaborate_screenset_has_a_thin_track_panel() {
    let mut room = room();
    let cody = room.join(1, "Cody");
    room.pump();
    let thin = Window::open_on(cody.clone(), None, "Collaborate");
    let full = Window::open_on(cody, None, "Edit");
    let panel = |window: &Window| window.geometry().get("tcp").map(|panel| panel.rect.w);
    assert_eq!(panel(&thin), Some(150.0), "the track panel, 150 px");
    assert!(
        panel(&full).is_some_and(|width| width > 150.0),
        "Edit's is full width: {:?}",
        panel(&full)
    );
}

/// Nothing about other people is drawn outside a page (#1137): no source
/// file of this crate paints a person's colour itself (`hsl(` from a hue);
/// every presence page is handed `person.color` and draws it.
#[test]
fn no_presence_is_drawn_in_code() {
    let src_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let src_tests = src_root.join("tests");
    let mut stack = vec![src_root.clone()];
    let mut drawn_here = Vec::new();
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("the sources").flatten() {
            let path = entry.path();
            // The crate's own tests live in `src/tests*` now, and quote `hsl(` to look for it.
            if path == src_tests || (path.file_name().is_some_and(|name| name == "tests.rs") && path.parent() == Some(&src_root)) {
                continue;
            }
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                let text = std::fs::read_to_string(&path).expect("a source");
                if text
                    .lines()
                    .any(|line| line.contains("hsl(") && !line.trim_start().starts_with("//"))
                {
                    drawn_here.push(path.display().to_string());
                }
            }
        }
    }
    assert_eq!(drawn_here, Vec::<String>::new(), "a person's colour painted in code");
}
