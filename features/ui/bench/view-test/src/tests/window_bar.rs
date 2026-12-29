//! The arrangement with the window's bar (`Host::with_window_bar`), as a
//! page in a browser shows it: the zoom's sliders in place of its own
//! buttons, and New track under the last one.

use crate::Mounted;
use view_shell::{Host, View};

const SIZE: (u32, u32) = (1280, 1400);

#[test]
fn the_zoom_is_sliders_and_new_track_adds_one() {
    let plain = Mounted::sized(View::Arrangement, view_fixtures::song(), SIZE);
    assert!(plain.find("data-template-browser", "").is_some() && plain.find("data-zoom-sliders", "").is_none());

    let mut barred = Mounted::hosted_by(View::Arrangement, view_fixtures::song(), SIZE, Host::with_window_bar);
    assert!(barred.find("data-template-browser", "").is_none() && barred.find("data-zoom-sliders", "").is_some());

    let before = barred.project().tracks.len();
    let plus = barred.middle("data-toolbar-widget", "NewTrackBelow").expect("under the last track");
    barred.click(plus);
    assert_eq!(barred.project().tracks.len(), before + 1);
}
