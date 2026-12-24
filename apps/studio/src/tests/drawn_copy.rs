//! A look draws a copy of the window: its frames don't pass the offline
//! engine's time, only the window's do. Each of a drawn copy's frames once
//! rendered the live mix again, so a look at a mix slower than real time
//! never settled (Voyager, 2026-12-20).

use super::common::{Room, Window, advance, engine};
use crate::control::{Drawing, draw};

#[test]
fn a_drawn_copy_renders_nothing_and_the_window_keeps_the_engines_time() {
    let engine = engine();
    let mut room = Room::new(engine.clone(), 0);
    let studio = room.join(1, "Ana");
    room.pump();
    let mut window = Window::open(studio, Some(room.hub.clone()));
    window.tick();
    window.tick();
    let before = engine.device_status().frames;
    assert!(before > 0, "the window's frames render what the clock says is due");

    advance(500.0);
    let screen = window.screen.clone();
    let drawn = window.dom.in_runtime(|| {
        draw(
            &screen.platform,
            &screen,
            Drawing {
                size: (1280, 800),
                density: 1.0,
            },
            false,
            None,
            &[],
        )
    });
    drawn.expect("the copy is drawn");
    assert_eq!(engine.device_status().frames, before, "the drawn copy's frames rendered nothing");

    window.tick();
    assert!(
        engine.device_status().frames > before,
        "the window's next frame renders the time that passed"
    );
}
