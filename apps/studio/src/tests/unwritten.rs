//! The lines that say the song's edits aren't being written, and what
//! happened to it by itself.

use dioxus::prelude::*;

use super::common::{Room, Window, engine};
use crate::unwritten::says;

#[test]
fn the_line_says_why_and_not_to_quit() {
    let says = says("the disk is full");
    assert!(says.contains("(the disk is full)") && says.contains("Don't quit"), "{says}");
}

/// What happened by itself stays until it's closed; a line that edits aren't
/// written goes by itself once the engine says they are.
#[test]
fn a_window_draws_both_lines_and_the_unwritten_one_goes_by_itself() {
    let mut room = Room::new(engine(), 0);
    let studio = room.join(1, "Someone");
    room.pump();
    let mut window = Window::open_on(studio, Some(room.hub.clone()), "Session");
    let drawn = |window: &Window| {
        let html = window.html();
        (html.contains("data-testid=\"unwritten\""), html.contains("data-testid=\"told\""))
    };
    assert_eq!(drawn(&window), (false, false));
    window.does(|screen| {
        let (mut unwritten, mut told) = (screen.unwritten, screen.told);
        unwritten.set(Some("the disk is full".into()));
        told.set(Some("Recording stopped: another song is open.".into()));
    });
    window.settle();
    assert_eq!(drawn(&window), (true, true));
    assert!(window.html().contains("the disk is full"));
    // Over a second of refreshes: the engine is asked, and says all is well.
    for _ in 0..200 {
        window.tick();
        if drawn(&window) == (false, true) {
            return;
        }
    }
    panic!("the unwritten line never went: {:?}", drawn(&window));
}

/// The red button asks twice: as the window closes, and once more for its
/// own quit, the page gone by then. That one is a yes, not a panic.
#[test]
fn a_window_asked_to_close_after_it_is_gone_says_yes() {
    let mut room = Room::new(engine(), 0);
    let studio = room.join(1, "Someone");
    room.pump();
    let Window { dom, screen } = Window::open_on(studio, Some(room.hub.clone()), "Session");
    drop(dom);
    assert!(crate::closing::request(&screen));
}
