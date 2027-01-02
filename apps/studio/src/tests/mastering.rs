//! The mastering section beside the master on the desktop: opened from the
//! master's loudness, and the song heard with it or without.

use super::strip_lists::{picture, settle, shown_over};
use super::toolbars::drawn::click;
use effect_chains::Owner;
use project::{Project as _, ProjectState};
use track::{Track, TrackId};

#[test]
fn the_master_says_mix_or_mastering_once_the_section_has_something() {
    let song = ProjectState::from_parts([Track::new(TrackId(1), "Drums")], []);
    let (mut room, person, mut window, screen) = shown_over(song, (1600, 1100), "Mix");
    person.borrow_mut().set_recorder(room.engine.clone());
    assert!(window.find("[data-hear-mastering]").is_none(), "nothing in it: nothing to choose");
    click(&mut window, "[data-mastering=open]", 100.0);
    settle(&mut window, 200.0);
    assert!(window.find("[data-mastering-section]").is_some(), "its rack");
    picture(&mut window, "mastering-empty.png");
    window.in_runtime(|| {
        let edit = mixer_view_model::inserts::add(
            &dioxus::prelude::ReadableExt::peek(&screen.project),
            Owner::Mastering,
            "fts:master-limiter",
        );
        screen.run(edit.expect("a limiter is offered").1.into());
    });
    window.in_runtime(|| screen.tick());
    settle(&mut window, 400.0);
    room.pump();
    assert!(
        mastering_section::is_used(&room.engine.project.state().effects),
        "the engine has it"
    );
    picture(&mut window, "mastering-section.png");
    window.in_runtime(|| screen.run_action(mastering_section::MasteringAction::HearMastering { mastering: true }.into()));
    window.in_runtime(|| screen.tick());
    settle(&mut window, 600.0);
    let refused = window.in_runtime(|| dioxus::prelude::ReadableExt::peek(&screen.refused).clone());
    assert!(
        room.engine.mastering_heard().is_some_and(|heard| heard.on),
        "{refused:?}, {:?}",
        room.engine.mastering_heard()
    );
    assert!(
        window.find("[data-hear-mastering=mastering][data-on=true]").is_some(),
        "the master says so"
    );
    picture(&mut window, "mastering-heard.png");
}
