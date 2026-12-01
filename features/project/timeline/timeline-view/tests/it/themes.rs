//! The arrangement and its track panel, drawn in the window's look: switching the
//! look (the workspace's `set_theme`) redraws it in the new one, each part
//! that draws with the look rendering once, and switching back draws it
//! as it was.

use theme::Look;
use view_shell::View;
use view_test::{Mounted, light_look};

#[test]
fn switching_the_look_redraws_it_in_the_new_one_each_part_once() {
    let mut view = Mounted::sized(View::Arrangement, view_fixtures::song(), (960, 540));
    let (_, _, before) = view.pixels();
    let reads = view.set_look(light_look());
    let (_, _, after) = view.pixels();
    let changed = before.chunks(4).zip(after.chunks(4)).filter(|(a, b)| a != b).count();
    let pixels = before.len() / 4;
    assert!(changed * 5 > pixels, "a fifth of the pixels or more change: {changed} of {pixels}");
    assert!(!reads.is_empty(), "the view draws with the look");
    assert!(reads.values().all(|n| *n == 1), "each part that reads the look renders once: {reads:?}");
    view.set_look(Look::fts());
    assert_eq!(view.pixels().2, before, "back in the default, drawn as it was");
}
