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
    let desktop = render::RenderRequest {
        naming: render::Naming {
            folder: "~/Desktop".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    let there = open.after(&Ask::Render(desktop.clone()), Some(5));
    assert_eq!(
        there.after(&Ask::Close, None).opened().folder.as_deref(),
        Some("~/Desktop"),
        "the next one's folder"
    );
    assert_eq!(open.after(&Ask::Render(desktop), None).folder, None, "not where none was made");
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

/// A window on the album page, over a library of two songs in `root`.
fn on_the_album_page(root: &std::path::Path) -> (super::common::Room, headless_window::Headless, crate::screen::Screen) {
    on_the_album_page_with(root, &crate::dialogs::Dialogs::default())
}

/// The same, with what Escape shuts in `dialogs`.
fn on_the_album_page_with(
    root: &std::path::Path,
    dialogs: &crate::dialogs::Dialogs,
) -> (super::common::Room, headless_window::Headless, crate::screen::Screen) {
    use super::common::{Room, engine};
    use dioxus::prelude::*;
    for song in ["First cut", "Second cut"] {
        let folder = root.join("Songs").join(song);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(format!("{song}.session")), "").unwrap();
    }
    let config = root.join("studio.styx");
    std::fs::write(&config, "version 1\nsongs \"Songs\"\nsetlists \"Setlists\"\n").unwrap();
    let env = |name: &str| (name == studio_config::ENV_CONFIG).then(|| config.display().to_string());
    let engine = engine();
    crate::library::open(&engine, &env, &studio_config::Platform::default(), &crate::library::read_file).unwrap();
    let mut room = Room::new(engine, 0);
    let studio = room.join(1, "Someone");
    room.pump();
    let platform = super::common::platform(studio, Some(room.hub.clone()), "Session");
    let slot = platform.screen.clone();
    let size = (1600, 1000);
    let dom = VirtualDom::new(crate::screen::App)
        .with_root_context(platform)
        .with_root_context(dialogs.clone())
        .with_root_context(crate::screen::WindowSize(size.0, size.1));
    let mut window = headless_window::Headless::new(dom, size, 0.0);
    window.settle(16.0);
    let screen = slot.borrow().clone().expect("the window made its screen");
    window.in_runtime(|| {
        let mut sheet = screen.render_sheet;
        sheet.set(RenderSheet::default().opened().after(&Ask::Album, None));
    });
    window.settle(50.0);
    let _ = window.pixels();
    (room, window, screen)
}

/// The page isn't a dead end with no setlist: an album is made there, of
/// the library's songs, in the order they're pressed.
#[test]
fn an_album_is_made_on_the_page_of_the_librarys_songs() {
    use super::toolbars::drawn::click;
    let root = tempfile::tempdir().unwrap();
    let (_room, mut window, screen) = on_the_album_page(root.path());
    click(&mut window, "[data-album-start]", 100.0);
    assert!(window.find("[data-album-songs]").is_some(), "its songs are chosen next");
    click(&mut window, "[data-album-name]", 200.0);
    window.key("Q", 250.0);
    window.settle(260.0);
    for (at_ms, song) in [
        (300.0, "second-cut"),
        (500.0, "first-cut"),
        (700.0, "second-cut"),
        (900.0, "second-cut"),
    ] {
        click(&mut window, &format!("[data-song={song}]"), at_ms);
    }
    click(&mut window, "[data-songs-done]", 1100.0);
    assert!(window.find("[data-album-songs]").is_none());
    let made = window.in_runtime(|| screen.run_request(actions::Action::Read(actions::read::ReadAction::GetSetlists)));
    let sets: setlist::Setlists = serde_json::from_value(made.expect("read").expect("an answer")).expect("the setlists");
    let album = sets.setlists().next().expect("the album");
    let songs: Vec<&str> = album.songs().filter_map(|entry| entry.song()).map(|id| id.0.as_str()).collect();
    // Typed where the press put the caret, and never confirmed with Return.
    assert!(album.name.contains('Q'), "named {:?}, as typed", album.name);
    assert_eq!(album.name.replace('Q', ""), "New album");
    assert_eq!(songs, ["first-cut", "second-cut"], "as pressed: one song taken out, and put last");
    assert_eq!(album.details.kind, setlist::Kind::Studio);

    // Typed in a field and not entered: Escape takes it back, and the page
    // stays. What can't be taken goes back too, where it was.
    let untouched = "[data-album-field=4][data-shows=0]";
    assert!(window.find(untouched).is_some(), "no gap yet");
    click(&mut window, "[data-album-field=4]", 1200.0);
    window.key("7", 1300.0);
    window.settle(1310.0);
    assert!(window.find(untouched).is_none(), "typed");
    window.key("Escape", 1400.0);
    window.settle(1410.0);
    assert!(window.find(untouched).is_some(), "put back");
    assert!(window.find("[data-album]").is_some(), "on the page it was typed on");
    window.key("x", 1500.0);
    window.key("Enter", 1520.0);
    window.settle(1530.0);
    assert!(window.find(untouched).is_some(), "refused, so it isn't shown as the gap");

    // Another album, and one more: told apart by their names.
    for at_ms in [2000.0, 2400.0] {
        click(&mut window, "[data-albums]", at_ms);
        click(&mut window, "[data-new-album]", at_ms + 100.0);
        click(&mut window, "[data-songs-done]", at_ms + 200.0);
    }
    let made = window.in_runtime(|| screen.run_request(actions::Action::Read(actions::read::ReadAction::GetSetlists)));
    let sets: setlist::Setlists = serde_json::from_value(made.expect("read").expect("an answer")).expect("the setlists");
    let mut names: Vec<&str> = sets
        .setlists()
        .map(|set| set.name.as_str())
        .filter(|name| !name.contains('Q'))
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["New album", "New album 2"]);
}

/// Escape shuts the list it's pressed in, not the page under it: its press
/// did, and then its release shut the page. A song moved with its arrow is
/// the one chosen, and Ctrl+Z takes the move back, wherever the focus was
/// left.
#[test]
fn escape_shuts_one_thing_and_undo_moves_a_song_back() {
    use super::toolbars::drawn::click;
    let root = tempfile::tempdir().unwrap();
    let dialogs = crate::dialogs::Dialogs::default();
    let (_room, mut window, screen) = on_the_album_page_with(root.path(), &dialogs);
    // As a native window hears a key: down, the page's own handlers, up.
    let escape = |window: &mut headless_window::Headless, at_ms: f64| {
        let pressed = dialogs.pressed();
        window.key("Escape", at_ms);
        window.settle(at_ms + 10.0);
        window.in_runtime(|| dialogs.released(pressed));
        window.settle(at_ms + 20.0);
        let _ = window.pixels();
    };
    click(&mut window, "[data-album-start]", 100.0);
    click(&mut window, "[data-song=first-cut]", 200.0);
    click(&mut window, "[data-song=second-cut]", 300.0);
    escape(&mut window, 400.0);
    assert!(window.find("[data-album-songs]").is_none(), "the songs are chosen");
    assert!(window.find("[data-album]").is_some(), "the page stays under them");
    for (n, (opens, list)) in [("[data-preflight]", "[data-checklist]"), ("[data-albums]", "[data-new-album]")]
        .into_iter()
        .enumerate()
    {
        let at = 500.0 + 200.0 * n as f64;
        click(&mut window, opens, at);
        assert!(window.find(list).is_some(), "{list} is open");
        escape(&mut window, at + 100.0);
        assert!(window.find(list).is_none(), "{list} is shut");
        assert!(window.find("[data-album]").is_some(), "the page stays under {list}");
    }

    let order = |window: &mut headless_window::Headless| -> Vec<String> {
        let read = actions::Action::Read(actions::read::ReadAction::GetSetlists);
        let made = window.in_runtime(|| screen.run_request(read)).expect("read").expect("an answer");
        let sets: setlist::Setlists = serde_json::from_value(made).expect("the setlists");
        let album = sets.setlists().next().expect("the album");
        album.songs().filter_map(|entry| entry.song()).map(|id| id.0.clone()).collect()
    };
    assert_eq!(order(&mut window), ["first-cut", "second-cut"]);
    let first = "[data-selected=true] [data-album-up]";
    let on_top = window.middle(first).expect("a song is chosen");
    click(&mut window, "[data-album-down]", 1000.0);
    assert_eq!(order(&mut window), ["second-cut", "first-cut"]);
    let moved = window.middle(first).expect("a song is chosen still");
    assert!(moved.1 > on_top.1, "the song moved down is: {moved:?} under {on_top:?}");
    window.press("ctrl+z", 1200.0);
    window.settle(1210.0);
    assert_eq!(order(&mut window), ["first-cut", "second-cut"], "moved back");
    window.press("ctrl+shift+z", 1300.0);
    window.settle(1310.0);
    assert_eq!(order(&mut window), ["second-cut", "first-cut"], "and down again");
    escape(&mut window, 1400.0);
    assert!(window.find("[data-album]").is_none(), "with nothing open on it, the page is shut");
}

/// "Open mix" opens the album apart from the window, which stood still for
/// all of its songs, and the page gives way to it at once.
#[test]
fn an_albums_mix_opens_apart_from_the_window() {
    use super::toolbars::drawn::click;
    use dioxus::prelude::*;
    let root = tempfile::tempdir().unwrap();
    let (room, mut window, screen) = on_the_album_page(root.path());
    click(&mut window, "[data-album-start]", 100.0);
    click(&mut window, "[data-song=first-cut]", 300.0);
    click(&mut window, "[data-songs-done]", 500.0);
    let at = window.middle("[data-open-mix]").expect("its first song is chosen");
    window.down(at, 700.0);
    window.up(at, 730.0);
    assert!(
        room.hub.borrow().opening_in_window(),
        "opening on a thread of its own: {:?}",
        window.in_runtime(|| screen.refused.peek().clone())
    );
    assert!(!window.in_runtime(|| screen.render_sheet.peek().open), "the page is closed");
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

/// Render pressed where it can't be made: the reason stands in the button's
/// row, left of it, and goes when the window is shut.
#[test]
fn a_refused_render_says_why_beside_the_button_pressed() {
    use super::common::{Room, engine};
    use super::toolbars::drawn::{click, drawn};
    use dioxus::prelude::*;
    use project::{Project as _, ProjectState};

    let engine = engine();
    let song = ProjectState::from_parts([track::Track::new(track::TrackId(1), "Kick")], []);
    engine.project.execute_all(song.building_actions()).expect("the song builds");
    let mut room = Room::new(engine, 0);
    let cody = room.join(1, "Cody");
    room.pump();
    let (mut window, screen) = drawn((1600, 1000), cody, "Session");
    let mut sheet = screen.render_sheet;
    window.in_runtime(|| sheet.set(RenderSheet::default().opened()));
    window.settle(100.0);
    assert!(window.find("[data-render-refused]").is_none(), "nothing pressed yet");
    click(&mut window, "[data-render-button=render]", 300.0);
    for frame in 0..4 {
        window.settle(400.0 + f64::from(frame) * 16.0);
        let _ = window.pixels();
    }
    let line = window.in_runtime(|| screen.refused.peek().clone());
    assert!(line.is_some(), "refused: this window's engine makes no renders");
    let said = window.find("[data-render-refused]").expect("the reason");
    let button = window.find("[data-render-button=render]").expect("still the setup");
    assert!(said.0 + said.2 <= button.0, "left of the button: {said:?} {button:?}");
    assert!(
        said.1 < button.1 + button.3 && button.1 < said.1 + said.3,
        "in its row: {said:?} {button:?}"
    );
    window.in_runtime(|| {
        let shut = sheet.peek().after(&Ask::Close, None);
        sheet.set(shut);
    });
    window.settle(500.0);
    window.in_runtime(|| {
        let again = sheet.peek().opened();
        sheet.set(again);
    });
    window.settle(600.0);
    assert!(window.find("[data-render-refused]").is_none(), "opened again, it starts afresh");
}

/// The folder chosen in the app's own chooser is the form's.
#[test]
fn a_renders_folder_is_chosen_in_the_folder_chooser() {
    use super::common::{Room, engine};
    use super::toolbars::drawn::{click, drawn};
    use dioxus::prelude::*;

    let mut room = Room::new(engine(), 0);
    let cody = room.join(1, "Cody");
    room.pump();
    let (mut window, screen) = drawn((1600, 1000), cody, "Session");
    let mut sheet = screen.render_sheet;
    window.in_runtime(|| sheet.set(RenderSheet::default().opened()));
    window.settle(100.0);
    assert!(window.find("[data-render-folder=Renders]").is_some());
    click(&mut window, "[data-render-button=folder]", 200.0);
    assert!(window.find("[data-testid=folder-take]").is_some(), "the chooser");
    click(&mut window, "[data-testid=folder-take]", 300.0);
    window.settle(400.0);
    assert!(window.find("[data-testid=folder-take]").is_none(), "chosen");
    assert!(
        window.find("[data-render-folder]").is_some() && window.find("[data-render-folder=Renders]").is_none(),
        "another folder in the form"
    );
}

/// The seconds a render starts and ends at are seen as they're typed: a
/// field of the "number" kind has room for no line of text in this window.
#[test]
fn the_seconds_to_render_are_seen_as_they_are_typed() {
    use super::common::{Room, engine};
    use super::toolbars::drawn::{click, drawn};
    use dioxus::prelude::*;

    let mut room = Room::new(engine(), 0);
    let cody = room.join(1, "Cody");
    room.pump();
    let (mut window, screen) = drawn((1600, 1000), cody, "Session");
    let mut sheet = screen.render_sheet;
    window.in_runtime(|| sheet.set(RenderSheet::default().opened()));
    window.settle(100.0);
    click(&mut window, "[data-choice=Bounds-Start\u{a0}/\u{a0}end]", 200.0);
    for (field, at) in [("[data-render-start]", 300.0), ("[data-render-end]", 900.0)] {
        let (_, _, _, high) = window.find(field).expect("its field");
        assert!(high > 20.0, "{field} has room for a line of text: {high}");
        click(&mut window, field, at);
        let empty = window.pixels();
        window.key("4", at + 200.0);
        window.settle(at + 300.0);
        assert_ne!(window.pixels(), empty, "{field} shows what is typed");
    }
}

/// The same Render window on the phone and the desktop: two tracks picked are
/// two versions, a form is saved under a name, and it's there the next time.
#[test]
fn a_render_preset_and_a_mix_per_version_on_phone_and_desktop() {
    use super::{
        common::{Room, engine},
        strip_lists::settle,
        toolbars::drawn::click,
    };
    use dioxus::prelude::{ReadableExt as _, WritableExt as _};
    use headless_window::Headless;
    use project::{Project as _, ProjectState};
    use track::{Track, TrackId};
    const ENGLISH: TrackId = TrackId(1);
    const GERMAN: TrackId = TrackId(2);
    for (size, file) in [((402, 874), "a56-render-phone.png"), ((1440, 900), "a56-render.png")] {
        let song = ProjectState::from_parts([Track::new(ENGLISH, "English"), Track::new(GERMAN, "German")], []);
        let engine = engine();
        engine.project.execute_all(song.building_actions()).expect("the song builds");
        let mut room = Room::new(engine, 0);
        let studio = room.join(1, "Someone");
        room.pump();
        let (mut window, screen) = super::window_point::draw_at(studio, "Mix", Some(room.hub.clone()), None, size);
        let open = |window: &mut Headless| {
            window.in_runtime(|| {
                let tracks = vec![ENGLISH, GERMAN];
                let how = timeline::Pick::Only;
                screen.run_action(timeline::TimelineAction::SelectTracks { tracks, how }.into());
                let mut sheet = screen.render_sheet;
                let opened = sheet.peek().opened();
                sheet.set(opened);
            });
        };
        open(&mut window);
        settle(&mut window, 200.);
        let out = std::path::Path::new(crate::tests::target_tmpdir()).join("render-window");
        std::fs::create_dir_all(&out).expect("a folder for the pictures");
        headless_window::write_png(&out.join(format!("opened-{file}")), &window.pixels()).expect("pictured");
        let choice = |name: &str| format!("[data-choice={}]", name.replace(' ', "\u{a0}"));
        click(&mut window, &choice("Source-A mix per version"), 300.);
        settle(&mut window, 400.);
        assert!(window.find("[data-render-versions=\"2\"]").is_some(), "English and German");
        click(&mut window, "[data-render-preset]", 500.);
        for letter in "Languages".chars() {
            window.key(&letter.to_string(), 600.);
        }
        settle(&mut window, 700.);
        click(&mut window, "[data-render-button=save-preset]", 800.);
        settle(&mut window, 900.);
        headless_window::write_png(&out.join(file), &window.pixels()).expect("pictured");
        let tree = window.tree();
        let render = headless_window::find_in(&tree, "[data-render-button=render]", size).expect("Render is drawn");
        assert!(
            (render.shown.3 - render.rect.3).abs() < 0.5,
            "whole, however long the form: {render:?}"
        );
        assert!(
            window.find(&choice("Preset-Languages")).is_some(),
            "saved: {:?}",
            window.in_runtime(|| screen.refused.peek().clone())
        );
        {
            window.in_runtime(|| {
                let mut sheet = screen.render_sheet;
                let after = sheet.peek().after(&render_view::Ask::Close, None);
                sheet.set(after);
            });
        }
        settle(&mut window, 1_000.);
        open(&mut window);
        settle(&mut window, 1_100.);
        assert!(window.find("[data-render-versions]").is_none(), "the form starts afresh");
        click(&mut window, &choice("Preset-Languages"), 1_200.);
        settle(&mut window, 1_300.);
        assert!(window.find("[data-render-versions=\"2\"]").is_some(), "as the preset has it");
    }
}
