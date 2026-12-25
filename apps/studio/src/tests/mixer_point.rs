//! `session point` reaches the mixer: an input aimed at it (a mixer
//! target, a window point over its strips, or what follows a press there)
//! is the mixer's; anything else stays the arrangement's.

use mixer_view::remote::{Aim, PointerInput as Mixer};
use timeline_view::PointerInput;
use timeline_view_model::pointing::Target;
use tool::{Button, Held};

use crate::control::to_mixer;

/// The mixer's strips: the window's bottom, below y 400.
fn over((_, y): (f64, f64)) -> bool {
    y >= 400.0
}

fn target(words: &str) -> Target {
    Target::parse(words).expect("a target")
}

#[test]
fn a_mixer_target_or_a_point_over_its_strips_is_the_mixers() {
    let press = |at: &str| PointerInput::Press {
        at: target(at),
        held: Held::NONE,
        button: Button::Left,
        clicks: 1,
    };
    let fader = Aim::Find {
        kind: "mixer.fader".into(),
        field: "track".into(),
        value: "Bass".into(),
    };
    assert_eq!(
        to_mixer(&press("mixer.fader[track=Bass]"), over, false),
        Some(Mixer::Press {
            at: fader,
            held: Held::NONE,
            button: Button::Left,
            clicks: 1
        })
    );
    assert!(matches!(
        to_mixer(&press("120,450"), over, false),
        Some(Mixer::Press {
            at: Aim::Window { .. },
            ..
        })
    ));
    assert_eq!(to_mixer(&press("120,100"), over, false), None, "over the arrangement");
    assert_eq!(to_mixer(&press("t=2,track=1"), over, true), None, "a time is the arrangement's");
    assert_eq!(to_mixer(&press("item:3"), over, false), None);
}

#[test]
fn a_drag_begun_on_the_mixer_stays_the_mixers_until_its_let_go() {
    let moved = PointerInput::Move {
        to: target("120,100"),
        held: Held::NONE,
    };
    assert!(
        matches!(to_mixer(&moved, over, true), Some(Mixer::Move { .. })),
        "dragged up out of the strips"
    );
    assert_eq!(to_mixer(&moved, over, false), None, "the arrangement's own drag");
    let released = PointerInput::Release {
        at: None,
        held: Held::NONE,
    };
    assert_eq!(
        to_mixer(&released, over, true),
        Some(Mixer::Release {
            at: None,
            held: Held::NONE
        })
    );
    assert_eq!(to_mixer(&released, over, false), None);
    let wheel = PointerInput::Wheel {
        at: Some(target("10,450")),
        lines: 2.0,
        across: 1.0,
        held: Held::NONE,
    };
    assert!(matches!(to_mixer(&wheel, over, false), Some(Mixer::Wheel { lines, .. }) if lines == 3.0));
}

/// A window on the Edit screenset (the mixer under the arrangement), its
/// drums' fader at half.
fn edit_window() -> (super::common::Room, super::common::Window) {
    use super::common::{Room, Window, engine};
    use project::Project as _;
    let engine = engine();
    let song = project::ProjectState::from_parts([track::Track::new(track::TrackId(1), "Drums")], []);
    engine.project.execute_all(song.building_actions()).expect("the song builds");
    let mut room = Room::new(engine, 0);
    let cody = room.join(1, "Cody");
    room.pump();
    let mut window = Window::open_on(cody, Some(room.hub.clone()), "Edit");
    window.does(|screen| {
        screen.run_action(
            mixer::MixerAction::SetVolume {
                id: mixer::StripId::Track(track::TrackId(1)),
                gain: 0.5,
            }
            .into(),
        )
    });
    window.settle();
    (room, window)
}

#[test]
fn session_point_double_clicks_a_fader_on_the_mixer_shown_back_to_unity() {
    let (_room, mut window) = edit_window();
    let fader = PointerInput::Press {
        at: target("mixer.fader[track=Drums]"),
        held: Held::NONE,
        button: Button::Left,
        clicks: 2,
    };
    let pointed = window
        .does(|screen| crate::control::point_in(screen, fader))
        .expect("the mixer took it");
    assert_eq!(pointed["on"], "mixer", "{pointed}");
    assert!(
        !pointed["committed"].as_array().expect("a list").is_empty(),
        "the reset was committed: {pointed}"
    );
    assert_eq!(
        window.screen.studio().borrow().project().mixer.strip(track::TrackId(1)).gain,
        1.0,
        "back to unity"
    );
}

#[test]
fn the_mixers_scroll_is_a_named_action_refused_with_no_mixer_shown() {
    let (_room, mut window) = edit_window();
    let scrolled = window.does(|screen| screen.run_request(mixer::MixerViewAction::ScrollMixer { by: 48.0 }.into()));
    assert!(scrolled.is_ok(), "{scrolled:?}");
    window.does(|screen| screen.run_command(key_bindings::Command::ToggleMixer));
    window.settle();
    let refused = window.does(|screen| screen.run_request(mixer::MixerViewAction::ScrollMixerTo { x: 0.0 }.into()));
    assert!(refused.is_err(), "the mixer hidden: {refused:?}");
}

/// A fader dragged on the mixer shown moves its group in the document and
/// in the engine, as one step to undo; with Alt it moves alone.
#[test]
fn a_fader_dragged_moves_its_group_in_one_step_and_alone_with_alt() {
    use super::common::{Room, Window, engine};
    use group::{GroupAction, GroupId, Role};
    use mixer::StripId;
    use project::Project as _;
    use track::{Track, TrackId};
    let (kick, snare) = (TrackId(1), TrackId(2));
    let engine = engine();
    let song = project::ProjectState::from_parts([Track::new(kick, "Kick"), Track::new(snare, "Snare")], []);
    let id = GroupId(1);
    let mut build = song.building_actions();
    build.push(
        GroupAction::CreateGroup {
            id,
            name: "Drums".into(),
            linked: None,
        }
        .into(),
    );
    build.extend([kick, snare].map(|track| {
        project::ProjectAction::from(GroupAction::AddMember {
            id,
            track,
            role: Role::Both,
        })
    }));
    build.extend([(kick, 1.0), (snare, 0.5)].map(|(track, gain)| {
        project::ProjectAction::from(mixer::MixerAction::SetVolume {
            id: StripId::Track(track),
            gain,
        })
    }));
    engine.project.execute_all(build).expect("the song builds");
    let mut room = Room::new(engine, 0);
    let cody = room.join(1, "Cody");
    room.pump();
    let mut window = Window::open_on(cody.clone(), Some(room.hub.clone()), "Edit");
    window.settle();
    let drag = |window: &mut Window, held: Held| {
        let pressed = window
            .does(|screen| {
                crate::control::point_in(
                    screen,
                    PointerInput::Press {
                        at: target("mixer.fader[track=Kick]"),
                        held,
                        button: Button::Left,
                        clicks: 1,
                    },
                )
            })
            .expect("the mixer took it");
        let at = |by: f64| {
            let (x, y) = (pressed["at"][0].as_f64().expect("x"), pressed["at"][1].as_f64().expect("y"));
            target(&format!("{x},{}", y + by))
        };
        window
            .does(|screen| crate::control::point_in(screen, PointerInput::Move { to: at(20.0), held }))
            .expect("dragged");
        window
            .does(|screen| crate::control::point_in(screen, PointerInput::Release { at: Some(at(20.0)), held }))
            .expect("let go");
    };
    let gains = |project: &project::ProjectState| [kick, snare].map(|track| project.mixer.strip(track).gain);

    drag(&mut window, Held::NONE);
    room.pump();
    let [k, s] = gains(&cody.borrow().project());
    assert!(k < 1.0, "pulled down: {k}");
    assert!((s / k - 0.5).abs() < 1e-9, "the snare along, 6 dB under it still: {k} {s}");
    assert_eq!(gains(&room.engine.project.state()), [k, s], "and the engine plays both");
    super::common::run(&cody, project::HistoryAction::Undo).expect("one step back");
    assert_eq!(gains(&cody.borrow().project()), [1.0, 0.5], "one undo takes both back");

    window.settle();
    drag(&mut window, Held { alt: true, ..Held::NONE });
    let [k, s] = gains(&cody.borrow().project());
    assert!(k < 1.0 && s == 0.5, "the kick alone: {k} {s}");
}
