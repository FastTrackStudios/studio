//! The Render window's sheet: opened on its setup, a render followed on
//! its status, a file picked, and when a render finishes what its two
//! checkboxes say; closed and opened again, the checkboxes as they were.

use render_view::{Ask, Page};

use crate::render_window::RenderSheet;

#[test]
fn a_render_is_followed_and_its_checkboxes_say_what_happens_after() {
    let shut = RenderSheet::default();
    assert!(!shut.open);
    let open = shut.opened();
    assert_eq!((open.open, open.page), (true, Page::Setup));
    let following = open.after(&Ask::Render(render::RenderRequest::default()), Some(4));
    assert_eq!((following.page, following.id, following.selected), (Page::Status, Some(4), 0));
    let refused = open.after(&Ask::Render(render::RenderRequest::default()), None);
    assert_eq!(refused.page, Page::Setup, "a render refused leaves the setup up");
    let picked = following.after(&Ask::Select(2), None);
    assert_eq!(picked.selected, 2);
    assert_eq!(picked.finished(), picked, "neither box: as it is");
    let back = picked.after(&Ask::BackWhenDone(true), None);
    assert_eq!(back.finished().page, Page::Setup, "back to the setup");
    let close = back.after(&Ask::CloseWhenDone(true), None);
    assert!(!close.finished().open, "closed, which comes first");
    let closed = close.after(&Ask::Close, None);
    assert!(!closed.open);
    let again = closed.opened();
    assert!(
        again.close_when_done && again.back_when_done,
        "opened again, its boxes as they were"
    );
}

/// A report kept in a song's folder may be somebody else's: what it names
/// is played, never started.
#[test]
fn a_reports_file_is_played_never_started() {
    use std::path::Path;

    use crate::render_window::{is_played, is_program};
    assert!(is_played(Path::new("/songs/Fire/Renders/Fire.WAV")));
    for path in [
        "/songs/Fire/run.command",
        "/songs/Fire/setup.exe",
        "/songs/Fire/Fire.app",
        "/songs/Fire/run",
    ] {
        assert!(!is_played(Path::new(path)), "{path}");
    }
    assert!(is_program(Path::new("/songs/Fire/Fire.app")) && !is_program(Path::new("/songs/Fire/Renders")));
}

#[test]
fn a_bounce_is_followed_on_its_own_page() {
    let open = RenderSheet::default().opened();
    let asked = Ask::Bounce(render::BounceRequest::default());
    assert_eq!(open.after(&asked, Some(1)).page, Page::Bounce);
    assert_eq!(open.after(&asked, None).page, Page::Setup, "one refused leaves the setup up");
}
