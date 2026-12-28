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

#[test]
fn album_returns_to_setup_without_starting_a_render() {
    let setup = RenderSheet::default().opened();
    let album = setup.after(&Ask::Album, None);
    assert_eq!(album.page, Page::Album);
    assert_eq!(album.after(&Ask::Back, None), setup);
    assert!(!album.after(&Ask::Close, None).open);
}

#[test]
fn album_window_reads_the_saved_order_and_entry_controls() {
    use super::common::{Room, Window, engine};
    use dioxus::prelude::*;
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("Setlists");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("record.setlist"),
        "version 1\nid record\nname \"Record\"\nentries (\n    {id 1, song second, title \"Second cut\"}\n    {id 2, song first, title \"First cut\"}\n)\n").unwrap();
    let config = root.path().join("studio.styx");
    std::fs::write(&config, "version 1\nsongs \"Songs\"\nsetlists \"Setlists\"\n").unwrap();
    let env = |name: &str| (name == studio_config::ENV_CONFIG).then(|| config.display().to_string());
    let engine = engine();
    crate::library::open(&engine, &env, &studio_config::Platform::default(), &crate::library::read_file).unwrap();
    let mut room = Room::new(engine, 0);
    let studio = room.join(1, "Someone");
    room.pump();
    let mut window = Window::open_on(studio, Some(room.hub.clone()), "Session");
    window.does(|screen| {
        let mut sheet = screen.render_sheet;
        sheet.set(RenderSheet::default().opened());
    });
    window.settle();
    let setup = window.html();
    let (_, inside) = setup.split_once("data-render-window").expect("song render");
    assert!(inside.contains("Export masters"));
    assert_eq!(setup.matches("Export masters").count(), 1);
    window.does(|screen| {
        let mut sheet = screen.render_sheet;
        sheet.set(RenderSheet::default().opened().after(&Ask::Album, None));
    });
    window.settle();
    let html = window.html();
    let page = html.split_once("data-album").expect("album page").1;
    assert!(page.find("Second cut").unwrap() < page.find("First cut").unwrap());
    for control in [
        "Prepare album",
        "Gap (ms)",
        "Start · m:ss",
        "Fade out (ms)",
        "Drive (dB)",
        "Reference WAV",
        "Last 5 s",
        "Previous",
        "Export masters",
    ] {
        assert!(page.contains(control), "{control}");
    }
}

#[test]
fn browsing_for_masters_starts_at_home_or_the_folder_already_chosen() {
    use crate::delivery::browse_from;
    let root = tempfile::tempdir().unwrap();
    let home = Some(root.path().to_owned());
    assert_eq!(browse_from(std::path::Path::new(""), home.clone()), root.path());
    let out = root.path().join("Album");
    std::fs::create_dir(&out).unwrap();
    assert_eq!(browse_from(&out, home.clone()), out);
    assert_eq!(browse_from(&out.join("Masters"), home), out);
}
