//! The window's layout comes from its screensets: every panel fills its
//! place in the dock with no tab strip over it.

mod common;

use common::{Room, Window, engine};

/// The dock's tab strip, as the kit's `dock` draws it (`host.rs`, `TabStrip`:
/// a row `TABS_H` = 30 px tall).
const TAB_STRIP: &str = "flex:0 0 30px; height:30px;";

#[test]
fn no_screenset_shows_a_tab_strip() {
    let mut room = Room::new(engine(), 0);
    let cody = room.join(1, "Cody");
    room.pump();
    for screenset in 1..=3 {
        let window = Window::open_on(cody.clone(), None, screenset);
        let html = window.html();
        assert!(!html.contains(TAB_STRIP), "screenset {screenset} has no tab strip");
    }
}
