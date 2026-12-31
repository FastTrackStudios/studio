//! A show run from buttons: guarded presses by a clock of the test's own,
//! and the lights that say what the show does.

use action_call::{Call, Value};
use control_surface::{Guard, SurfaceAction, Target, Wire};
use mackie_control::mcu::{self, Button};
use project::ProjectState;
use setlist::MoveTo;
use track::{Track, TrackId};

use crate::lights::Show;
use crate::{SurfaceHost, mackie_control_profile, profile};

const DESK: &str = "desk";
const MS: u64 = 1_000;

fn song() -> ProjectState {
    ProjectState::from_parts([Track::new(TrackId(1), "Track 1")], [])
}

/// A Mackie desk whose `buttons` run a call each.
fn desk(buttons: &[(&str, Call, Guard)]) -> SurfaceHost {
    let mut surface = mackie_control_profile(DESK, None, None);
    for (control, call, guard) in buttons {
        let mapping = surface.mappings.iter_mut().find(|mapping| mapping.control == *control);
        let mapping = mapping.expect("a button of it");
        mapping.target = Target::Run { call: call.clone() };
        mapping.guard = *guard;
    }
    let mut host = SurfaceHost::new(|name| name.contains('.'));
    host.apply(&SurfaceAction::AddSurface { surface }).expect("a good surface");
    host
}

/// The button pressed or let go: what it does.
fn press(host: &mut SurfaceHost, button: Button, down: bool) -> Vec<String> {
    let bytes = [0x90, mcu::note_for_button(button), if down { 0x7f } else { 0 }];
    names(host.input(DESK, &bytes, &song()))
}

fn names(calls: Vec<Call>) -> Vec<String> {
    calls.into_iter().map(|call| call.name).collect()
}

fn held(host: &mut SurfaceHost) -> Vec<String> {
    names(host.held_long().into_iter().map(|(_, call)| call).collect())
}

/// Whether `button` was told to light, in the last thing said to it.
fn lit(host: &mut SurfaceHost, button: Button) -> Option<bool> {
    let sent = host.feedback(DESK, &song());
    [true, false]
        .into_iter()
        .find(|on| sent.contains(&mcu::encode_button_led(button, *on).to_vec()))
}

#[test]
fn a_held_stop_fires_after_the_hold_and_not_before() {
    let stop = Call::new("perform.stop_setlist");
    let mut host = desk(&[("stop", stop, Guard::Hold { ms: 600 })]);
    assert!(press(&mut host, Button::Stop, true).is_empty(), "only pressed");
    host.clock(599 * MS);
    assert!(held(&mut host).is_empty());
    host.clock(600 * MS);
    assert_eq!(held(&mut host), ["perform.stop_setlist"]);
    host.clock(5_000 * MS);
    assert!(held(&mut host).is_empty(), "once");
    assert!(press(&mut host, Button::Stop, false).is_empty());

    // Let go too soon, it's nothing.
    press(&mut host, Button::Stop, true);
    host.clock(5_300 * MS);
    press(&mut host, Button::Stop, false);
    host.clock(9_000 * MS);
    assert!(held(&mut host).is_empty());

    // Pulled out while it's held, too.
    press(&mut host, Button::Stop, true);
    host.refresh(DESK);
    host.clock(20_000 * MS);
    assert!(held(&mut host).is_empty());
}

#[test]
fn a_double_press_outside_the_window_does_nothing() {
    let mut host = desk(&[("stop", Call::new("perform.stop_setlist"), Guard::Twice { within_ms: 500 })]);
    let mut tap = |at: u64| {
        host.clock(at * MS);
        held(&mut host);
        let done = press(&mut host, Button::Stop, true);
        press(&mut host, Button::Stop, false);
        done
    };
    assert!(tap(0).is_empty());
    assert!(tap(501).is_empty(), "too late: a first press again");
    assert_eq!(tap(900), ["perform.stop_setlist"]);
    assert!(tap(1_000).is_empty(), "a third is a first");
}

/// A pedal that says 127 again and again while it's down is held once, and
/// a network button that never says it's let go can't be held.
#[test]
fn a_pedal_that_repeats_is_held_and_a_button_with_no_release_is_not() {
    let target = Target::Run {
        call: Call::new("perform.stop_setlist"),
    };
    let learn = SurfaceAction::LearnControl {
        surface: None,
        target,
        guard: Guard::HOLD,
    };
    let mut host = SurfaceHost::new(|name| name.contains('.'));
    let surface = profile(Wire::Midi, DESK, None, None);
    host.apply(&SurfaceAction::AddSurface { surface }).unwrap();
    host.apply(&learn).unwrap();
    let hear = host.input(DESK, &[0xb0, 64, 127], &song()).remove(0);
    let mut body = serde_json::to_value(hear.to_value()).unwrap();
    body["action"] = "hear_control".into();
    host.apply(&serde_json::from_value(body).unwrap()).unwrap();
    host.input(DESK, &[0xb0, 64, 0], &song());
    for at in [0, 200, 400] {
        host.clock(at * MS);
        assert!(host.input(DESK, &[0xb0, 64, 127], &song()).is_empty());
        assert!(held(&mut host).is_empty());
    }
    host.clock(600 * MS);
    assert_eq!(held(&mut host), ["perform.stop_setlist"], "from its first");

    let mut surface = profile(Wire::Osc, "tablet", None, None);
    let stop = surface.mappings.iter_mut().find(|mapping| mapping.control == "stop").unwrap();
    stop.guard = Guard::HOLD;
    host.apply(&SurfaceAction::AddSurface { surface }).unwrap();
    let say = |arguments| {
        crate::osc::encode(&crate::osc::Message {
            address: "/stop".into(),
            arguments,
        })
    };
    host.input("tablet", &say(vec![]), &song());
    host.clock(9_000 * MS);
    assert!(held(&mut host).is_empty());
    host.input("tablet", &say(vec![crate::osc::Argument::Number(1.0)]), &song());
    host.clock(9_600 * MS);
    assert_eq!(held(&mut host), ["transport.stop"]);
}

#[test]
fn a_queued_section_flashes_until_it_lands() {
    let next = Call::new("perform.next_section");
    let mut host = desk(&[
        ("right", next, Guard::Once),
        ("left", Call::new("perform.previous_section"), Guard::Once),
    ]);
    let playing = Show {
        playing: true,
        ..Show::default()
    };
    host.sees(playing.clone());
    assert_eq!(lit(&mut host, Button::Right), Some(false));
    assert_eq!(press(&mut host, Button::Right, true), ["perform.next_section"]);
    // Seen once more before it's queued.
    host.sees(playing.clone());
    let to = MoveTo::Section {
        section: 7,
        name: "Chorus".into(),
        start: 32.0,
    };
    let queued = |on_the_beat| Show {
        queued: Some(to.clone()),
        on_the_beat,
        ..playing.clone()
    };
    for _ in 0..3 {
        host.sees(queued(true));
        assert_eq!(lit(&mut host, Button::Right), Some(true), "on the beat");
        host.sees(queued(false));
        assert_eq!(lit(&mut host, Button::Right), Some(false), "between beats");
    }
    host.sees(queued(true));
    let sent = host.feedback(DESK, &song());
    assert_eq!(sent, [mcu::encode_button_led(Button::Right, true).to_vec()], "that button alone");
    host.sees(playing.clone());
    assert_eq!(lit(&mut host, Button::Right), Some(false), "it landed");
    host.sees(queued(true));
    assert_eq!(lit(&mut host, Button::Right), None, "another's, asked for on a screen");
}

#[test]
fn a_shows_buttons_are_lit_by_what_it_does() {
    let mut host = desk(&[
        ("cycle", Call::new("perform.vamp_section"), Guard::Once),
        ("click", Call::new("perform.set_live").with("on", Value::Bool(true)), Guard::Once),
        ("stop", Call::new("transport.stop"), Guard::HOLD),
    ]);
    assert_eq!(lit(&mut host, Button::Play), None, "nobody has said how the show is");
    host.sees(Show::default());
    let sent = host.feedback(DESK, &song());
    for (button, on) in [
        (Button::Play, false),
        (Button::Stop, true),
        (Button::Cycle, false),
        (Button::Record, false),
    ] {
        assert!(sent.contains(&mcu::encode_button_led(button, on).to_vec()), "{button:?}");
    }
    host.sees(Show {
        playing: true,
        vamping: true,
        live: true,
        recording: true,
        ..Show::default()
    });
    let sent = host.feedback(DESK, &song());
    for (button, on) in [
        (Button::Play, true),
        (Button::Stop, false),
        (Button::Cycle, true),
        (Button::Click, true),
        (Button::Record, true),
    ] {
        assert!(sent.contains(&mcu::encode_button_led(button, on).to_vec()), "{button:?}");
    }
    // Held, it flashes quickly till it's done.
    host.clock(1);
    press(&mut host, Button::Stop, true);
    assert_eq!(lit(&mut host, Button::Stop), Some(true));
    host.clock(100 * MS);
    assert_eq!(lit(&mut host, Button::Stop), Some(false));
}

#[test]
fn a_wheel_and_the_rewind_go_from_where_the_song_is() {
    let mut host = desk(&[]);
    let seconds = |host: &mut SurfaceHost, bytes: &[u8]| {
        let calls = host.input(DESK, bytes, &song());
        calls.first().map(|call| {
            assert_eq!((call.name.as_str(), call.args.len()), ("transport.seek", 1));
            match call.args["seconds"] {
                Value::Float(seconds) => seconds,
                ref other => panic!("{other:?}"),
            }
        })
    };
    let rewind = [0x90, mcu::note_for_button(Button::Rewind), 0x7f];
    assert_eq!(seconds(&mut host, &rewind), None, "nobody has said where it is");
    let at = |seconds| Show {
        seconds,
        ..Show::default()
    };
    host.sees(at(12.0));
    assert_eq!(seconds(&mut host, &rewind), Some(7.0));
    assert_eq!(seconds(&mut host, &[0xb0, 0x3c, 0x03]), Some(15.0));
    assert_eq!(seconds(&mut host, &[0xb0, 0x3c, 0x41]), Some(11.0));
    host.sees(at(2.0));
    assert_eq!(seconds(&mut host, &rewind), Some(0.0), "not before the start");
}

#[test]
fn a_strips_buttons_pick_its_track_and_turn_its_monitoring_round() {
    let monitor = Call::new("mixer.set_monitoring");
    let mut host = desk(&[("rec1", monitor, Guard::Once)]);
    let calls = host.input(DESK, &[0x90, 0x18, 0x7f], &song());
    assert_eq!(calls[0].name, "timeline.select_tracks");
    assert_eq!(calls[0].args["tracks"], Value::List(vec![Value::Uint(1)]));
    let calls = host.input(DESK, &[0x90, 0x00, 0x7f], &song());
    assert_eq!(calls[0].args["monitoring"], Value::Text("on".into()));
    let calls = host.input(DESK, &[0x90, 0x20, 0x7f], &song());
    assert_eq!(
        (calls[0].name.as_str(), &calls[0].args["pan"]),
        ("mixer.set_pan", &Value::Float(0.0))
    );
}
