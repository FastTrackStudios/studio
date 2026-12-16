//! The rig frame wears old Signal's own colours: neutral greys, old Signal's
//! live green for what is on, and no app tint (the per-app palette of #1171
//! is not Signal's: the owner wants old Signal's look).

use signal_live_view::tokens::*;

#[test]
fn the_rig_frame_is_old_signals_neutral_greys() {
    assert_eq!(DESK, "#0c0c0f");
    assert_eq!(SHEET, "#0e0e11");
    assert_eq!(INK, "#e4e4e7");
    assert_eq!(LIVE, "#22c55e", "old Signal's live green, for what is on");
    assert_eq!(LIVE_BG, "rgba(34,197,94,0.12)");
}

#[test]
fn signal_has_no_launcher_tint() {
    assert!(launcher_view::theme::palette(launcher_model::navigation::App::Signal).is_none());
}

/// A tape's colour is data matched by value: the old frame's grey stays, and reads as the third ink.
#[test]
fn the_idle_grey_still_reads_as_the_third_ink() {
    assert_eq!(DIM, "#3f3f46");
    assert_eq!(tape_ink(DIM), INK_3);
}
