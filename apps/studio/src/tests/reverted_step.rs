//! One step of the song's shared history reverted from the list of steps,
//! whoever made it: what came after stays, what was changed again is asked
//! about, a guest can't. The pictures are in `target/tmp/reverted-step`.

use std::path::Path;

use dioxus::prelude::{ReadableExt as _, WritableExt as _};
use mixer::MixerAction;
use project::{HistoryAction, ProjectAction, RevertAction, SharedSteps};
use track::{Track, TrackAction, TrackId};

use super::common::{Room, engine, run};
use super::toolbars::drawn::click;
use super::window_point::draw_at;

const KICK: TrackId = TrackId(1);

fn level(gain: f64) -> ProjectAction {
    MixerAction::SetVolume { id: KICK.into(), gain }.into()
}

fn rename(name: &str) -> ProjectAction {
    TrackAction::RenameTrack {
        id: KICK,
        name: name.into(),
    }
    .into()
}

fn does(studio: &std::rc::Rc<std::cell::RefCell<crate::studio::Studio>>, action: ProjectAction) {
    run(studio, crate::studio::named(action).expect("a named action")).expect("taken");
}

fn room() -> Room {
    let engine = engine();
    let kick = Track::new(KICK, "Kick");
    project::Project::execute(&*engine.project, TrackAction::AddTrack { track: kick }.into()).unwrap();
    Room::new(engine, 0)
}

#[test]
fn anothers_step_is_reverted_from_the_list_and_whats_changed_since_is_asked_about() {
    for (size, name) in [((1600, 900), "desktop.png"), ((402, 874), "phone.png")] {
        let mut room = room();
        let (ana, ben) = (room.join(1, "Ana"), room.join(2, "Ben"));
        room.pump();
        does(&ben, rename("Bass drum"));
        does(&ben, level(0.5));
        room.pump();
        does(&ana, level(0.25));
        room.pump();
        let (mut window, screen) = draw_at(ana.clone(), "Session", Some(room.hub.clone()), None, size);
        let mut at = 1_000.0;
        let mut goes_on = |window: &mut headless_window::Headless, room: &mut Room| {
            for _ in 0..90 {
                at += 16.7;
                super::common::advance(16.7);
                window.in_runtime(|| screen.tick());
                room.pump();
                window.settle(at);
            }
            let _ = window.pixels();
            at
        };
        goes_on(&mut window, &mut room);
        window.in_runtime(|| {
            screen.run_command(key_bindings::Command::OpenSteps);
            let mut everyones = screen.status.everyones;
            everyones.write().looked_at = true;
        });
        let now = goes_on(&mut window, &mut room);
        let labels: Vec<String> = screen.status.everyones.peek().steps.iter().map(|step| step.label.clone()).collect();
        assert_eq!(labels[..3], ["Track volume", "Track volume", "Rename track"], "{name}");

        // The rename under two levels: the levels stay.
        click(&mut window, "[data-testid=revert-2]", now);
        goes_on(&mut window, &mut room);
        let kick = || {
            let state = ana.borrow().state();
            (state.tracks.get(KICK).unwrap().name.clone(), state.mixer.strip(KICK).gain)
        };
        assert_eq!(kick(), ("Kick".into(), 0.25), "{name}");
        assert_eq!(ben.borrow().state(), ana.borrow().state());
        let out = Path::new(crate::tests::target_tmpdir()).join("reverted-step");
        std::fs::create_dir_all(&out).unwrap();
        headless_window::write_png(&out.join(name), &window.pixels()).unwrap();

        // It's a step here as any other.
        does(&ana, ProjectAction::History(HistoryAction::Undo));
        room.pump();
        assert_eq!(kick(), ("Bass drum".into(), 0.25), "{name}");
        assert_eq!(ben.borrow().state(), ana.borrow().state());
    }
}

#[test]
fn a_member_reverts_even_with_a_leader_and_a_guest_never() {
    use session::{Role, SessionAction};
    let mut room = room();
    let (ana, ben) = (room.join_as(1, "Ana", Role::Leader), room.join(2, "Ben"));
    room.pump();
    does(&ana, rename("Bass drum"));
    room.pump();
    let steps = run(&ben, actions::read::ReadAction::ListSteps { offset: 0, limit: Some(1) })
        .unwrap()
        .unwrap();
    let steps: SharedSteps = serde_json::from_value(steps).unwrap();
    assert_eq!((steps.steps.len(), steps.steps[0].yours), (1, false));
    let revert = RevertAction::RevertStep {
        step: steps.steps[0].step,
        keep_later: false,
    };
    let make_ben = |role| {
        run(
            &ana,
            SessionAction::SetRole {
                person: session::PersonId(2),
                role,
            },
        )
        .expect("the leader says who does what");
    };
    make_ben(Role::Guest);
    room.pump();
    let before = ben.borrow().state();
    assert!(matches!(run(&ben, revert), Err(actions::Refusal::Session(_))));
    assert_eq!(ben.borrow().state(), before);
    make_ben(Role::Member);
    room.pump();
    run(&ben, revert).expect("a member edits");
    room.pump();
    assert_eq!(ana.borrow().state().tracks.get(KICK).unwrap().name, "Kick");
}
