//! Each view drawn in the window's look: switching the look (the
//! workspace's `set_theme`) redraws it in the new one, each part that draws
//! with the look rendering once, and switching back draws it as it was.
//! (The arrangement's own is in `timeline-view/src/tests/themes.rs`.)

use crate::{Mounted, light_look};
use theme::Look;
use view_shell::View;

/// `one_in`: at least one pixel in this many is another colour in the light look.
fn switching_the_look_redraws(view: View, size: (u32, u32), one_in: usize) {
    let mut mounted = Mounted::sized(view, view_fixtures::song(), size);
    let (_, _, before) = mounted.pixels();
    let reads = mounted.set_look(light_look());
    let (_, _, after) = mounted.pixels();
    let changed = before.chunks(4).zip(after.chunks(4)).filter(|(a, b)| a != b).count();
    let pixels = before.len() / 4;
    assert!(
        changed * one_in > pixels,
        "{view:?}: one pixel in {one_in} or more changes: {changed} of {pixels}"
    );
    assert!(!reads.is_empty(), "{view:?} draws with the look");
    assert!(
        reads.values().all(|n| *n == 1),
        "{view:?}: each part that reads the look renders once: {reads:?}"
    );
    mounted.set_look(Look::fts());
    assert_eq!(mounted.pixels().2, before, "{view:?}: back in the default, drawn as it was");
}

/// The Console strips stand on a ground of their own in every look (#2705):
/// what follows a light look is the ground round them, the lamps and the
/// selection, about one pixel in twelve.
#[test]
fn switching_the_look_redraws_the_mixer_each_part_once() {
    switching_the_look_redraws(View::Mixer, (960, 540), 20);
}

#[test]
fn switching_the_look_redraws_the_transport_bar_each_part_once() {
    switching_the_look_redraws(View::Transport, (960, 540), 5);
}

#[test]
fn switching_the_look_redraws_the_progress_bar_each_part_once() {
    switching_the_look_redraws(View::Progress, (960, 220), 5);
}
