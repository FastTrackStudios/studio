//! A Mackie Control surface simulated at the host's byte interface: bytes
//! in, calls out; the project's state in, bytes out. Fader 1 on the banked
//! track, the motor following a change made elsewhere, banking, touch,
//! toggles and their lights, meters at their rate.

use crate::{METER_EVERY_US, SurfaceHost, mackie_control_profile};
use action_call::{Call, Value};
use control_surface::{Mapping, SurfaceAction, Target};
use mackie_control::{mcu, taper};
use mixer::MixerAction;
use project::{ProjectAction, ProjectState};
use track::{Track, TrackId};

/// Ten tracks, `Track 1` to `Track 10`.
fn song() -> ProjectState {
    ProjectState::from_parts((1..=10).map(|n| Track::new(TrackId(n), format!("Track {n}"))), [])
}

fn host() -> SurfaceHost {
    let mut host = SurfaceHost::new(|name| name.contains('.'));
    host.apply(&SurfaceAction::AddSurface {
        surface: mackie_control_profile("desk", None, None),
    })
    .expect("the profile is a good surface");
    host
}

fn mix(project: &ProjectState, action: MixerAction) -> ProjectState {
    project.apply(&ProjectAction::Mixer(action)).unwrap()
}

/// The call's argument.
fn arg<'a>(call: &'a Call, name: &str) -> &'a Value {
    call.args.get(name).unwrap_or_else(|| panic!("{} has no {name}", call.name))
}

#[test]
fn moving_fader_1_sets_the_volume_of_the_track_banked_there() {
    let mut host = host();
    let project = song();
    let calls = host.input("desk", &mcu::encode_fader(0, 12_000), &project);
    assert_eq!(calls.len(), 1);
    assert_eq!(
        (calls[0].name.as_str(), arg(&calls[0], "id")),
        ("mixer.set_volume", &Value::Uint(1))
    );
    let Value::Float(gain) = arg(&calls[0], "gain") else {
        panic!("a gain")
    };
    assert!((gain - taper::fader_to_volume(12_000)).abs() < 1e-12);
    host.apply(&SurfaceAction::BankSurface {
        surface: "desk".into(),
        by: 8,
    })
    .unwrap();
    let calls = host.input("desk", &mcu::encode_fader(0, 12_000), &project);
    assert_eq!(arg(&calls[0], "id"), &Value::Uint(9), "banked by 8: track 9");
    assert!(
        host.input("desk", &mcu::encode_fader(2, 12_000), &project).is_empty(),
        "strip 3 shows no track (there are 10)"
    );
}

#[test]
fn a_volume_changed_elsewhere_moves_the_motor_fader_once() {
    let mut host = host();
    let first = host.feedback("desk", &song());
    assert!(
        first.contains(&mcu::encode_fader(0, taper::volume_to_fader(1.0)).to_vec()),
        "everything is sent first"
    );
    assert!(host.feedback("desk", &song()).is_empty(), "nothing changed, nothing sent");
    let quieter = mix(
        &song(),
        MixerAction::SetVolume {
            id: TrackId(1).into(),
            gain: 0.5,
        },
    );
    assert_eq!(
        host.feedback("desk", &quieter),
        [mcu::encode_fader(0, taper::volume_to_fader(0.5)).to_vec()]
    );
}

#[test]
fn bank_buttons_bank_through_the_dispatch_and_the_strips_show_the_new_tracks() {
    let mut host = host();
    let project = song();
    host.feedback("desk", &project);
    let calls = host.input("desk", &[0x90, 0x31, 0x7f], &project); // channel right
    assert_eq!(calls.len(), 1);
    assert_eq!(
        (calls[0].name.as_str(), arg(&calls[0], "by")),
        ("control_surface.bank_surface", &Value::Uint(1))
    );
    assert!(
        host.input("desk", &[0x90, 0x2e, 0x7f], &project)[0].args["by"] == Value::Int(-8),
        "bank left"
    );
    // The dispatch runs it back here.
    host.apply(&SurfaceAction::BankSurface {
        surface: "desk".into(),
        by: 1,
    })
    .unwrap();
    let sent = host.feedback("desk", &project);
    assert!(sent.contains(&mcu::encode_lcd(0, 0, "Track 2")), "strip 1 names track 2");
    assert!(sent.contains(&mcu::encode_lcd(7, 0, "Track 9")));
}

#[test]
fn a_touched_fader_isn_t_moved_and_is_sent_where_its_value_is_once_let_go() {
    let mut host = host();
    let project = song();
    host.feedback("desk", &project);
    assert!(host.input("desk", &[0x90, 0x68, 0x7f], &project).is_empty(), "a touch runs nothing");
    let moved = mix(
        &project,
        MixerAction::SetVolume {
            id: TrackId(1).into(),
            gain: 0.25,
        },
    );
    assert!(
        !host.feedback("desk", &moved).iter().any(|message| message[0] == 0xe0),
        "the hand has it"
    );
    host.input("desk", &[0x90, 0x68, 0x00], &moved);
    assert_eq!(
        host.feedback("desk", &moved),
        [mcu::encode_fader(0, taper::volume_to_fader(0.25)).to_vec()],
        "let go: where its value is"
    );
    assert!(host.feedback("desk", &moved).is_empty(), "once");
}

#[test]
fn a_mute_button_flips_what_it_shows_and_lights_as_the_track_is() {
    let mut host = host();
    let project = song();
    host.feedback("desk", &project);
    let press = [0x90, 0x10, 0x7f];
    let calls = host.input("desk", &press, &project);
    assert_eq!(
        (calls[0].name.as_str(), arg(&calls[0], "muted")),
        ("mixer.set_mute", &Value::Bool(true))
    );
    assert!(
        host.input("desk", &[0x90, 0x10, 0x00], &project).is_empty(),
        "a release runs nothing"
    );
    let muted = mix(
        &project,
        MixerAction::SetMute {
            id: TrackId(1).into(),
            muted: true,
        },
    );
    assert_eq!(
        host.feedback("desk", &muted),
        [mcu::encode_button_led(mcu::Button::Mute(0), true).to_vec()]
    );
    assert_eq!(
        arg(&host.input("desk", &press, &muted)[0], "muted"),
        &Value::Bool(false),
        "pressed again: unmute"
    );
}

/// A button mapped to flash a look: down while it's held, let go with it,
/// though its bank or its page is another by then.
#[test]
fn a_flash_on_a_button_is_let_go_with_it() {
    let mut host = host();
    let project = song();
    let flash = |down: bool| {
        Call::new("playback.flash_entry")
            .with("column", Value::Uint(1))
            .with("entry", Value::Uint(2))
            .with("down", Value::Bool(down))
    };
    let button = host
        .surfaces()
        .surface("desk")
        .and_then(|desk| {
            desk.controls
                .iter()
                .find(|control| control.id.eq_ignore_ascii_case("rewind"))
                .map(|control| control.id.clone())
        })
        .expect("a rewind button");
    let was = host
        .surfaces()
        .surface("desk")
        .is_some_and(|desk| desk.target(&button, &[]).is_some());
    if was {
        host.apply(&SurfaceAction::UnmapControl {
            surface: "desk".into(),
            control: button.clone(),
            zone: "home".into(),
            modifiers: Vec::new(),
        })
        .unwrap();
    }
    host.apply(&SurfaceAction::MapControl {
        surface: "desk".into(),
        mapping: Mapping {
            control: button,
            zone: "home".into(),
            modifiers: Vec::new(),
            target: Target::Run { call: flash(true) },
        },
    })
    .unwrap();
    assert_eq!(host.input("desk", &[0x90, 0x5b, 0x7f], &project), [flash(true)]);
    host.apply(&SurfaceAction::BankSurface {
        surface: "desk".into(),
        by: 1,
    })
    .unwrap();
    assert_eq!(host.input("desk", &[0x90, 0x5b, 0x00], &project), [flash(false)]);
    assert!(host.input("desk", &[0x90, 0x5b, 0x00], &project).is_empty(), "once");
    // Its cable pulled while it's held: let go, once.
    assert_eq!(host.input("desk", &[0x90, 0x5b, 0x7f], &project), [flash(true)]);
    assert_eq!(host.gone("desk"), [flash(false)]);
    assert!(host.gone("desk").is_empty() && host.input("desk", &[0x90, 0x5b, 0x00], &project).is_empty());
}

#[test]
fn a_v_pot_turns_the_pan_from_where_it_is_and_shift_runs_nothing() {
    let mut host = host();
    let project = mix(
        &song(),
        MixerAction::SetPan {
            id: TrackId(2).into(),
            pan: 0.5,
        },
    );
    let calls = host.input("desk", &[0xb0, 0x11, 0x03], &project);
    assert_eq!(calls[0].name, "mixer.set_pan");
    assert_eq!(arg(&calls[0], "pan"), &Value::Float(0.56));
    assert!(
        host.input("desk", &[0x90, 0x46, 0x7f], &project).is_empty(),
        "shift is held, not run"
    );
    assert!(
        host.input("desk", &mcu::encode_fader(0, 100), &project).is_empty(),
        "nothing is mapped with shift held"
    );
}

#[test]
fn meters_go_out_at_their_rate_and_only_as_they_rise() {
    let mut host = host();
    let project = song();
    let full = |_: TrackId| Some(1.0);
    let first = host.meters("desk", &project, 0, full);
    assert_eq!(first.len(), 8, "every strip with a track");
    assert!(
        host.meters("desk", &project, METER_EVERY_US - 1, full).is_empty(),
        "not again before its time"
    );
    assert!(
        host.meters("desk", &project, METER_EVERY_US, full).is_empty(),
        "level held: the surface keeps it"
    );
    let quiet = |_: TrackId| Some(0.01);
    assert!(
        host.meters("desk", &project, 2 * METER_EVERY_US, quiet).is_empty(),
        "falling: the surface lets it fall"
    );
    assert_eq!(host.meters("desk", &project, 3 * METER_EVERY_US, full).len(), 8, "rising again");
}
