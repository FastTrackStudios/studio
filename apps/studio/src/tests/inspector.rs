//! The Inspector's groups organised with the pointer, in a window drawn by
//! Blitz. The pictures are in `target/tmp/inspector`.

use dioxus::prelude::ReadableExt as _;
use effect_chains::Owner;
use headless_window::Headless;
use project::ProjectState;
use track::{Track, TrackId};

use super::strip_lists::{settle, shown_over};
use super::toolbars::drawn::click;

const BASS: TrackId = TrackId(2);

fn picture(window: &mut Headless, name: &str) {
    let out = std::path::Path::new(crate::tests::target_tmpdir()).join("inspector");
    std::fs::create_dir_all(&out).expect("a folder for the pictures");
    headless_window::write_png(&out.join(name), &window.pixels()).expect("pictured");
}

/// An effect put in a new group and the group named in its row, both of the
/// song; the track's output under them all the while.
#[test]
fn an_effect_is_put_in_a_new_group_and_the_group_named_in_its_row() {
    let song = ProjectState::from_parts([Track::new(BASS, "Bass")], []);
    let song = ["fts:comp", "fts:eq"].iter().fold(song, |song, effect| {
        match mixer_view_model::inserts::add(&song, Owner::Track(BASS), effect) {
            Some((_, mixer_view_model::Edit::Project(add))) => song.apply(&add).expect("added"),
            _ => panic!("{effect} is offered"),
        }
    });
    let (_room, cody, mut window, screen) = shown_over(song, (1440, 900), "Edit");
    window.in_runtime(|| {
        let (tracks, how) = (vec![BASS], timeline::Pick::Only);
        screen.run_action(timeline::TimelineAction::SelectTracks { tracks, how }.into());
        screen.toggle_panel("inspector").expect("a panel");
    });
    settle(&mut window, 200.0);
    let groups = || {
        let project = cody.borrow().project();
        let chain = project.effects.chain(Owner::Track(BASS)).expect("its chain");
        let of = |module: &signal::Module| (module.name.clone(), chain.lanes[0].module_blocks(&module.id).count());
        chain.lanes[0].modules.iter().map(of).collect::<Vec<_>>()
    };
    click(&mut window, "[data-inspector-more=EQ]", 300.0);
    settle(&mut window, 400.0);
    picture(&mut window, "menu.png");
    click(&mut window, "[data-menu-item=New\u{a0}group:\u{a0}Tone]", 500.0);
    settle(&mut window, 600.0);
    assert_eq!(groups(), [("Tone".to_owned(), 1)]);

    click(&mut window, "[data-inspector-more=Compressor]", 700.0);
    settle(&mut window, 800.0);
    click(&mut window, "[data-menu-item=New\u{a0}group…]", 900.0);
    settle(&mut window, 1_000.0);
    assert!(window.find("[data-inspector-name]").is_some(), "its name to type");
    click(&mut window, "[data-inspector-name]", 1_100.0);
    window.key("End", 1_200.0);
    window.key("2", 1_260.0);
    settle(&mut window, 1_300.0);
    window.key("Enter", 1_400.0);
    settle(&mut window, 1_500.0);
    assert!(window.find("[data-inspector-name]").is_none());
    assert_eq!(window.in_runtime(|| screen.refused.peek().clone()), None);
    assert_eq!(groups(), [("Tone".to_owned(), 1), ("Group2".to_owned(), 1)]);
    let below = |window: &Headless, row: &str| {
        window
            .find(&format!("[data-inspector-row={row}]"))
            .unwrap_or_else(|| panic!("{row}"))
            .1
    };
    assert!(below(&window, "Output") > below(&window, "Tone"));
    picture(&mut window, "grouped.png");
}
