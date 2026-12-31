//! Each gesture as plain values, and the strip pressed with no screen.

use std::{cell::RefCell, rc::Rc};

use headless_window::Headless;
use item::{Item, ItemId};
use marker::{MarkId, Marks, Region};
use track::TrackId;

use super::*;
use crate::model::{LEAST, busy, wheel};

/// A hundred seconds across five hundred pixels: five a second.
const STRIP: Strip = Strip {
    wide: 500.0,
    length: 100.0,
};
const SHOWN: Stretch = Stretch { from: 20.0, to: 40.0 };

/// Pressed at `from`, dragged to each of `to` and let go: what was asked
/// for last, if anything.
fn dragged(from: (f64, f64), to: &[(f64, f64)]) -> Option<Ask> {
    let mut grip = Grip::default();
    let mut asked = grip.press(STRIP, SHOWN, from, MOUSE, 0.0);
    for at in to {
        asked = grip.drag(STRIP, *at).or(asked);
    }
    let end = to.last().unwrap_or(&from).0;
    grip.release(STRIP, end, 100.0).or(asked)
}

fn look(asked: Option<Ask>) -> (f64, f64) {
    match asked {
        Some(Ask::Look(Stretch { from, to })) => ((from * 100.0).round() / 100.0, (to * 100.0).round() / 100.0),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_click_on_the_strip_centres_the_view() {
    assert_eq!(look(dragged((350.0, 9.0), &[])), (60.0, 80.0), "outside what's on show");
    assert_eq!(look(dragged((175.0, 9.0), &[])), (25.0, 45.0), "inside it");
    assert_eq!(look(dragged((5.0, 9.0), &[])), (0.0, 20.0), "never before the song");
}

#[test]
fn a_double_click_on_the_strip_seeks() {
    let mut grip = Grip::default();
    grip.press(STRIP, SHOWN, (350.0, 9.0), MOUSE, 0.0);
    grip.release(STRIP, 350.0, 60.0);
    let asked = grip.press(STRIP, SHOWN, (351.0, 9.0), MOUSE, 200.0);
    assert!(matches!(asked, Some(Ask::Seek(to)) if (to - 70.2).abs() < 1e-9), "{asked:?}");
    assert_eq!(grip.release(STRIP, 351.0, 260.0), None, "and looks nowhere else");
    let late = grip.press(STRIP, SHOWN, (351.0, 9.0), MOUSE, 2000.0);
    assert!(matches!(late, Some(Ask::Look(_))), "two clicks apart: {late:?}");
}

#[test]
fn the_view_dragged_goes_along_the_song() {
    assert_eq!(look(dragged((150.0, 9.0), &[(200.0, 9.0), (250.0, 14.0)])), (40.0, 60.0));
    assert_eq!(look(dragged((150.0, 9.0), &[(-400.0, 9.0)])), (0.0, 20.0));
}

#[test]
fn dragging_the_view_up_zooms_in_about_its_middle() {
    assert_eq!(look(dragged((150.0, 9.0), &[(150.0, -51.0)])), (25.0, 35.0));
    assert_eq!(look(dragged((150.0, 9.0), &[(150.0, 69.0)])), (10.0, 50.0), "down, out");
}

#[test]
fn dragging_an_edge_never_makes_an_empty_view() {
    assert_eq!(look(dragged((100.0, 9.0), &[(50.0, 9.0)])), (10.0, 40.0));
    assert_eq!(look(dragged((200.0, 9.0), &[(300.0, 9.0)])), (20.0, 60.0));
    let Some(Ask::Look(least)) = dragged((100.0, 9.0), &[(480.0, 9.0)]) else {
        panic!("a stretch")
    };
    assert!((least.length() - LEAST).abs() < 1e-9 && least.to == 40.0, "{least:?}");
    let Some(Ask::Look(least)) = dragged((200.0, 9.0), &[(0.0, 9.0)]) else {
        panic!("a stretch")
    };
    assert!((least.length() - LEAST).abs() < 1e-9 && least.from == 20.0, "{least:?}");
}

#[test]
fn a_wheel_scrolls_and_with_ctrl_zooms_about_the_pointer() {
    assert_eq!(wheel(STRIP, SHOWN, 0.0, 4.0, false), Stretch { from: 30.0, to: 50.0 });
    let near = wheel(STRIP, SHOWN, 125.0, -4.0, true);
    assert_eq!(near, Stretch { from: 22.5, to: 32.5 }, "25 s stays a quarter of the way along");
}

/// Two sections, eight items of one track over the first and one over both.
fn song() -> ProjectState {
    let region = |id, start, end, name, colour| Region {
        color: Some(colour),
        ..Region::new(MarkId(id), start, end, name)
    };
    let item = |id, at, length| Item::new(ItemId(id), TrackId(1), "audio", at, length);
    let mut song = ProjectState::from_parts(
        [track::Track::new(TrackId(1), "Bass")],
        (0..8).map(|n| item(n + 1, 0.0, 50.0)).chain([item(9, 0.0, 100.0)]),
    );
    song.marks = Marks::from_parts(
        [],
        [region(1, 0.0, 50.0, "Verse", 0x3b82f6), region(2, 50.0, 100.0, "Chorus", 0xef4444)],
        [],
    );
    song
}

#[test]
fn it_is_tallest_where_most_plays() {
    let busy = busy(&song(), 100.0);
    assert_eq!(busy.len(), COLUMNS);
    assert_eq!((busy[0], busy[COLUMNS / 2 - 1]), (1.0, 1.0));
    assert!((busy[COLUMNS / 2] - 1.0 / 9.0).abs() < 1e-9 && busy[COLUMNS - 1] > 0.0);
    assert!(model::busy(&ProjectState::default(), 1.0).iter().all(|tall| *tall == 0.0));
}

#[derive(Clone, Default)]
struct Asked(Rc<RefCell<Vec<Ask>>>);

impl PartialEq for Asked {
    fn eq(&self, other: &Asked) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[component]
fn Host(asked: Asked) -> Element {
    let mut shown = use_signal(|| SHOWN);
    let playhead = use_signal(|| 65.0_f32);
    let drawn = use_signal(|| Drawn::of(&song()));
    let others = use_signal(Vec::new);
    rsx! {
        div { style: "position:absolute; inset:0; display:flex; flex-direction:column;",
            Overview {
                drawn,
                shown,
                others,
                playhead,
                onask: move |ask| {
                    asked.0.borrow_mut().push(ask);
                    if let Ask::Look(stretch) = ask {
                        shown.set(stretch);
                    }
                },
            }
        }
    }
}

#[test]
fn the_view_is_dragged_along_the_strip() {
    let asked = Asked::default();
    let mut window = Headless::new(VirtualDom::new_with_props(Host, HostProps { asked: asked.clone() }), (500, 60), 0.0);
    for now in 1..5 {
        window.settle(f64::from(now));
    }
    let left = |window: &Headless| window.find("[data-overview-shown]").expect("on show").0;
    assert!((left(&window) - 100.0).abs() < 1.5, "{}", left(&window));
    window.down((150.0, 12.0), 10.0);
    window.move_to((250.0, 12.0), true, 20.0);
    window.up((250.0, 12.0), 30.0);
    window.settle(40.0);
    assert!((left(&window) - 200.0).abs() < 1.5, "{}", left(&window));
    assert!(asked.0.borrow().iter().all(|ask| matches!(ask, Ask::Look(_))));
}
