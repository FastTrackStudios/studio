//! Moving the pointer re-renders nothing but the pointer (the plan's step
//! 3, the guide's `observability/screens.md`): every part of two windows
//! counts its renders while one person's pointer sweeps across the
//! arrangement, frames ticking as they would at 60 Hz.

use crate::common;

use common::{Room, Window, engine};
use item::{Item, ItemId};
use project::{Project, ProjectState};
use track::{Track, TrackId};

/// How many pointer moves: about two seconds of a pointer moving, an
/// event a frame.
const MOVES: u32 = 120;

fn counts(window: &Window) -> Vec<(&'static str, u32)> {
    window.screen.renders.all().to_vec()
}

/// What rendered between `before` and `after`, by part.
fn rendered(before: &[(&'static str, u32)], after: &[(&'static str, u32)]) -> Vec<(&'static str, u32)> {
    before.iter().zip(after).map(|((name, then), (_, now))| (*name, now - then)).collect()
}

#[test]
fn moving_the_pointer_re_renders_nothing_but_the_pointer() {
    let engine = engine();
    let song = ProjectState::from_parts(
        (1..=8).map(|n| Track::new(TrackId(n), format!("Track {n}"))),
        (1..=8).map(|n| Item::new(ItemId(10 + n), TrackId(n), "audio", n as f64, 4.0)),
    );
    engine.project.execute_all(song.building_actions()).expect("the song builds");
    let mut room = Room::new(engine, 0);
    let (cody, carter) = (room.join(1, "Cody"), room.join(2, "Carter"));
    room.pump();
    let mut mine = Window::open(cody, Some(room.hub.clone()));
    let mut theirs = Window::open(carter, None);
    // Settle: a few frames for both, so first-frame work is behind us.
    for _ in 0..4 {
        mine.tick();
        theirs.tick();
    }
    let (mine_before, theirs_before) = (counts(&mine), counts(&theirs));

    for n in 0..MOVES {
        // What the arrangement reports as the pointer moves: time and track.
        let at = timeline_view_model::gesture::PointerAt { seconds: 3.0 + f64::from(n) * 0.1, track: Some(TrackId(1 + u64::from(n) % 8)), across: 0.5 };
        mine.does(|screen| screen.pointer_at(Some(at)));
        mine.tick();
        theirs.tick();
    }

    let mine_rendered = rendered(&mine_before, &counts(&mine));
    let theirs_rendered = rendered(&theirs_before, &counts(&theirs));
    eprintln!("over {MOVES} pointer moves and frames: the mover's window {mine_rendered:?}; the other window {theirs_rendered:?}");

    for (part, renders) in &mine_rendered {
        match *part {
            "pointer" => assert_eq!(*renders, MOVES, "our pointer's leaf draws once a move"),
            other => assert_eq!(*renders, 0, "{other} re-rendered {renders} times while only the pointer moved"),
        }
    }
    for (part, renders) in &theirs_rendered {
        match *part {
            // Presence goes out every other frame: at most one draw each.
            "others" => assert!((1..=MOVES / 2 + 1).contains(renders), "the other window draws Cody's pointer at the presence rate: {renders}"),
            other => assert_eq!(*renders, 0, "{other} re-rendered {renders} times in the other window"),
        }
    }
}

#[test]
fn an_edit_re_renders_the_panels_that_show_the_project_and_not_the_root() {
    let mut room = Room::new(engine(), 0);
    let cody = room.join(1, "Cody");
    room.pump();
    let mut window = Window::open(cody.clone(), Some(room.hub.clone()));
    window.tick();
    let before = counts(&window);
    window.does(|screen| {
        screen.run_action(
            track::TrackAction::AddTrack {
                track: Track::new(TrackId(5), "Keys"),
            }
            .into(),
        )
    });
    let after = rendered(&before, &counts(&window));
    eprintln!("one edit: {after:?}");
    let of = |part: &str| after.iter().find(|(name, _)| *name == part).map(|(_, n)| *n).expect("a part");
    assert_eq!(of("root"), 0, "the root reads no signal");
    assert!(of("arrangement") >= 1 && of("mixer") >= 1, "the panels showing the project draw it");
    assert_eq!((of("transport"), of("pointer")), (0, 0), "the transport and the pointer don't");
    assert!(window.html().contains("Keys"));
}
