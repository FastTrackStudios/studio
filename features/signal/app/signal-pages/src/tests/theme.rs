//! The rig page wears the family's look: `app_frame`'s neutral greys, and
//! Signal's green for what is on.

use app_frame::look::{Accent, Grounds, INK as FAMILY_INK, RAISED};
use signal_live_view::tokens::*;

#[test]
fn the_rig_page_is_on_the_familys_greys_with_signals_green() {
    let grounds = Grounds::SESSION;
    assert_eq!(
        (DESK, SHEET, SHEET_2, RULE),
        (grounds.seam, grounds.panel, grounds.bar, grounds.rule)
    );
    assert_eq!((INK, UP), (FAMILY_INK, RAISED));
    assert_eq!(
        (LIVE, LIVE_BG, ON_LIVE),
        (Accent::SIGNAL.fill, Accent::SIGNAL.soft, Accent::SIGNAL.on_fill)
    );
}

#[test]
fn signal_has_no_launcher_tint() {
    assert!(launcher_view::theme::palette(launcher_model::navigation::App::Signal).is_none());
}

/// A tape's colour is data matched by value: the old frame's grey stays, and reads as the third ink.
#[test]
fn the_idle_grey_still_reads_as_the_third_ink() {
    assert_eq!(tape_ink("#3f3f46"), INK_3);
}
