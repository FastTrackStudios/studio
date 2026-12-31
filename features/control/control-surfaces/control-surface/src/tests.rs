extern crate std;
use std::{string::ToString, vec, vec::Vec};

use action_call::Value;
use track::Track;

use super::{SurfaceAction::*, *};

fn control(id: &str, kind: ControlKind, strip: Option<u32>) -> Control {
    Control {
        id: id.into(),
        kind,
        strip,
        takeover: Takeover::Jump,
    }
}

fn map(control: &str, target: Target) -> Mapping {
    Mapping {
        control: control.into(),
        zone: HOME.into(),
        modifiers: Vec::new(),
        target,
        fixed: false,
        guard: Guard::Once,
    }
}

fn known(name: &str) -> bool {
    ["mixer.set_volume", "mixer.set_mute", "transport.play"].contains(&name)
}

/// A two-strip desk: a fader, a mute button and a display on each strip,
/// play and shift.
fn desk() -> Surface {
    let mut controls = Vec::new();
    for strip in 0..2 {
        controls.push(control(&std::format!("fader{strip}"), ControlKind::Fader, Some(strip)));
        controls.push(control(&std::format!("mute{strip}"), ControlKind::Button, Some(strip)));
        controls.push(control(&std::format!("lcd{strip}"), ControlKind::Display, Some(strip)));
    }
    controls.push(control("play", ControlKind::Button, None));
    controls.push(control("shift", ControlKind::Button, None));
    Surface {
        id: "x-touch".into(),
        name: "X-Touch".into(),
        controls,
        bank_size: 2,
        bank: 0,
        zone: HOME.into(),
        mappings: Vec::new(),
        input: None,
        output: None,
        wire: Wire::Mackie,
        flipped: false,
    }
}

fn added() -> Surfaces {
    Surfaces::default()
        .apply(&AddSurface { surface: desk() }, &known)
        .expect("a new surface")
}

fn after(surfaces: &Surfaces, action: SurfaceAction) -> Surfaces {
    surfaces.apply(&action, &known).expect("allowed")
}

fn project() -> ProjectState {
    let mut project = ProjectState::from_parts(
        [
            Track::new(TrackId(1), "Kick"),
            Track::new(TrackId(2), "Snare"),
            Track::new(TrackId(3), "Bass"),
        ],
        [],
    );
    project.mixer = project
        .mixer
        .apply(
            &project.tracks,
            &mixer::MixerAction::SetPan {
                id: TrackId(2).into(),
                pan: -0.12,
            },
        )
        .expect("a pan");
    project
}

#[test]
fn a_surface_is_added_with_its_mappings_and_removed() {
    let mut surface = desk();
    surface.mappings.push(map(
        "play",
        Target::Run {
            call: Call::new("transport.play"),
        },
    ));
    let surfaces = after(&Surfaces::default(), AddSurface { surface });
    assert_eq!(surfaces.surface("x-touch").map(|surface| surface.mappings.len()), Some(1));
    assert!(after(&surfaces, RemoveSurface { id: "x-touch".into() }).all().is_empty());
}

#[test]
fn adding_is_refused_twice_with_no_strips_or_two_controls_of_one_name() {
    assert_eq!(
        added().apply(&AddSurface { surface: desk() }, &known),
        Err(SurfaceError::SurfaceExists { id: "x-touch".into() })
    );
    let mut none = desk();
    none.bank_size = 0;
    assert_eq!(
        Surfaces::default().apply(&AddSurface { surface: none }, &known),
        Err(SurfaceError::NoStrips)
    );
    let mut twice = desk();
    twice.controls.push(control("play", ControlKind::Button, None));
    assert_eq!(
        Surfaces::default().apply(&AddSurface { surface: twice }, &known),
        Err(SurfaceError::ControlTwice { control: "play".into() })
    );
    let mut badly = desk();
    badly.mappings.push(map(
        "lcd0",
        Target::Run {
            call: Call::new("transport.play"),
        },
    ));
    assert!(matches!(
        Surfaces::default().apply(&AddSurface { surface: badly }, &known),
        Err(SurfaceError::WrongKind { .. })
    ));
}

#[test]
fn a_strip_control_acts_on_its_track_through_the_bank() {
    let surfaces = after(
        &added(),
        MapControl {
            surface: "x-touch".into(),
            mapping: map(
                "fader1",
                Target::Move {
                    call: Call::new("mixer.set_volume"),
                    argument: "gain".into(),
                    shows: Some(Shows::Volume),
                },
            ),
        },
    );
    let surface = surfaces.surface("x-touch").expect("there");
    let target = surface.target("fader1", &[]).expect("mapped");
    let track = surface.track_of(1, &project());
    assert_eq!(track, Some(TrackId(2)));
    let call = Surface::call_for(target, track).expect("a call");
    assert_eq!(
        (call.name.as_str(), call.args.get("id")),
        ("mixer.set_volume", Some(&Value::Uint(2)))
    );
    let banked = after(
        &surfaces,
        BankSurface {
            surface: "x-touch".into(),
            by: 1,
        },
    );
    assert_eq!(
        banked.surface("x-touch").and_then(|surface| surface.track_of(1, &project())),
        Some(TrackId(3))
    );
    let back = after(
        &banked,
        BankSurface {
            surface: "x-touch".into(),
            by: -8,
        },
    );
    assert_eq!(
        back.surface("x-touch").map(|surface| surface.bank),
        Some(0),
        "banking stops at the first track"
    );
    assert_eq!(
        banked.surface("x-touch").and_then(|surface| surface.track_of(5, &project())),
        None,
        "past the last track"
    );
}

#[test]
fn modifiers_and_zones_choose_the_mapping() {
    let mut shifted = map(
        "mute0",
        Target::Run {
            call: Call::new("transport.play"),
        },
    );
    shifted.modifiers = vec!["shift".into()];
    let mut sends = map("mute0", Target::GoToZone { zone: HOME.into() });
    sends.zone = "sends".into();
    let surfaces = [
        map(
            "mute0",
            Target::Run {
                call: Call::new("mixer.set_mute"),
            },
        ),
        shifted,
        sends,
    ]
    .into_iter()
    .fold(added(), |surfaces, mapping| {
        after(
            &surfaces,
            MapControl {
                surface: "x-touch".into(),
                mapping,
            },
        )
    });
    let name = |surfaces: &Surfaces, mods: &[std::string::String]| {
        surfaces
            .surface("x-touch")
            .and_then(|surface| surface.target("mute0", mods))
            .map(|target| target.word())
    };
    assert_eq!(name(&surfaces, &[]), Some("run"));
    assert_eq!(
        surfaces
            .surface("x-touch")
            .and_then(|surface| surface.target("mute0", &["shift".to_string()]))
            .and_then(Target::call)
            .map(|call| call.name.clone()),
        Some("transport.play".to_string())
    );
    let in_sends = after(
        &surfaces,
        GoToZone {
            surface: "x-touch".into(),
            zone: "sends".into(),
        },
    );
    assert_eq!(name(&in_sends, &[]), Some("go_to_zone"));
}

#[test]
fn mapping_is_refused_for_what_isnt_there_doesnt_fit_or_is_taken() {
    let surfaces = after(
        &added(),
        MapControl {
            surface: "x-touch".into(),
            mapping: map(
                "play",
                Target::Run {
                    call: Call::new("transport.play"),
                },
            ),
        },
    );
    let refuse = |mapping| {
        surfaces.apply(
            &MapControl {
                surface: "x-touch".into(),
                mapping,
            },
            &known,
        )
    };
    assert_eq!(
        refuse(map("jog", Target::Bank { by: 1 })),
        Err(SurfaceError::NoSuchControl { control: "jog".into() })
    );
    assert_eq!(
        refuse(map(
            "fader0",
            Target::Run {
                call: Call::new("transport.play")
            }
        )),
        Err(SurfaceError::WrongKind {
            control: "fader0".into(),
            kind: ControlKind::Fader,
            target: "run".into()
        })
    );
    assert_eq!(
        refuse(map("mute0", Target::Run { call: Call::new("fly") })),
        Err(SurfaceError::UnknownAction { name: "fly".into() })
    );
    assert_eq!(
        refuse(map("play", Target::Bank { by: 8 })),
        Err(SurfaceError::ControlTaken {
            control: "play".into(),
            zone: HOME.into()
        })
    );
    let mut held = map("mute0", Target::Bank { by: 1 });
    held.modifiers = vec!["lcd0".into()];
    assert_eq!(
        refuse(held),
        Err(SurfaceError::NoSuchControl { control: "lcd0".into() }),
        "only a button is held"
    );
    assert_eq!(
        surfaces.apply(
            &MapControl {
                surface: "nope".into(),
                mapping: map("play", Target::Bank { by: 1 })
            },
            &known
        ),
        Err(SurfaceError::NoSuchSurface { id: "nope".into() })
    );
}

#[test]
fn unmapping() {
    let surfaces = after(
        &added(),
        MapControl {
            surface: "x-touch".into(),
            mapping: map("play", Target::Bank { by: 2 }),
        },
    );
    let unmap = UnmapControl {
        surface: "x-touch".into(),
        control: "play".into(),
        zone: HOME.into(),
        modifiers: vec![],
    };
    let gone = after(&surfaces, unmap.clone());
    assert_eq!(gone.surface("x-touch").and_then(|surface| surface.target("play", &[])), None);
    assert_eq!(gone.apply(&unmap, &known), Err(SurfaceError::NotMapped { control: "play".into() }));
}

#[test]
fn a_zone_must_have_mappings_to_go_to() {
    assert_eq!(
        added().apply(
            &GoToZone {
                surface: "x-touch".into(),
                zone: "fx".into()
            },
            &known
        ),
        Err(SurfaceError::NoSuchZone { zone: "fx".into() })
    );
    assert_eq!(
        after(
            &added(),
            GoToZone {
                surface: "x-touch".into(),
                zone: HOME.into()
            }
        )
        .surface("x-touch")
        .map(|s| s.zone.clone()),
        Some(HOME.into())
    );
    assert_eq!(
        added().apply(&RemoveSurface { id: "nope".into() }, &known),
        Err(SurfaceError::NoSuchSurface { id: "nope".into() })
    );
}

#[test]
fn what_a_display_shows_comes_from_the_project() {
    let project = project();
    assert_eq!(
        shown(&Shows::TrackName, Some(TrackId(1).into()), &project),
        Shown::Text("Kick".into())
    );
    assert_eq!(shown(&Shows::Pan, Some(TrackId(2).into()), &project), Shown::Text("12L".into()));
    assert_eq!(shown(&Shows::Volume, Some(TrackId(1).into()), &project), Shown::Number(1.0));
    assert_eq!(shown(&Shows::Muted, Some(TrackId(1).into()), &project), Shown::On(false));
    assert_eq!(shown(&Shows::Level, Some(TrackId(1).into()), &project), Shown::Live);
    assert_eq!(shown(&Shows::TrackName, None, &project), Shown::Nothing);
    assert_eq!(shown(&Shows::Text { text: "FX".into() }, None, &project), Shown::Text("FX".into()));
    assert_eq!(
        [pan_text(0.0), pan_text(0.4), pan_text(-1.0), pan_text(0.004)],
        ["C", "40R", "100L", "C"]
    );
}

#[test]
fn as_json() {
    let action: SurfaceAction = serde_json::from_str(
        r#"{"action": "map_control", "surface": "x-touch", "mapping": {"control": "fader0", "target": {"does": "move", "call": {"action": "mixer.set_volume"}, "argument": "gain"}}}"#,
    )
    .unwrap();
    let MapControl { mapping, .. } = action else {
        panic!("map_control")
    };
    assert_eq!(mapping.zone, HOME);
    assert!(matches!(mapping.target, Target::Move { .. }));
}

#[test]
fn a_toggle_is_a_button_s_and_shows_what_it_sets() {
    let toggle = Target::Toggle {
        call: Call::new("mixer.set_mute"),
        argument: "muted".into(),
        shows: Shows::Muted,
    };
    assert!(toggle.fits(ControlKind::Button) && !toggle.fits(ControlKind::Fader));
    assert_eq!(toggle.shows(), Some(&Shows::Muted));
    assert_eq!(toggle.call().map(|call| call.name.as_str()), Some("mixer.set_mute"));
    let moved = Target::Move {
        call: Call::new("mixer.set_pan"),
        argument: "pan".into(),
        shows: None,
    };
    assert_eq!(moved.shows(), None, "a fader shows what it moves only when it says");
}

fn volume(id: Option<u64>) -> Target {
    let call = Call::new("mixer.set_volume");
    Target::Move {
        call: match id {
            Some(id) => call.with("id", Value::Uint(id)),
            None => call,
        },
        argument: "gain".into(),
        shows: Some(Shows::Volume),
    }
}

/// Flipped, a strip's fader and knob change places, and each is itself
/// again when it's put back; the buttons stay.
#[test]
fn flip_puts_the_knobs_on_the_faders() {
    let mut surface = desk();
    surface.controls.push(control("knob0", ControlKind::Encoder, Some(0)));
    let pan = Target::Move {
        call: Call::new("mixer.set_mute"),
        argument: "pan".into(),
        shows: Some(Shows::Pan),
    };
    surface.mappings = vec![map("fader0", volume(None)), map("knob0", pan.clone()), map("fader1", volume(None))];
    let surfaces = after(&Surfaces::default(), AddSurface { surface });
    let set = |surfaces: &Surfaces, on| {
        let surface = "x-touch".into();
        after(surfaces, SetFlip { surface, on })
    };
    let flipped = set(&surfaces, true);
    let does = |surfaces: &Surfaces, control: &str| surfaces.surface("x-touch").unwrap().target(control, &[]).cloned();
    assert_eq!(does(&flipped, "fader0"), Some(pan.clone()));
    assert_eq!(does(&flipped, "knob0"), Some(volume(None)));
    assert_eq!(does(&flipped, "fader1"), Some(volume(None)), "its strip has no knob");
    assert_eq!(does(&set(&flipped, false), "fader0"), Some(volume(None)));
}

/// The next control moved does what's waiting, on its own track wherever
/// the bank is; one already taken is refused and the wait goes on.
#[test]
fn a_learned_control_is_the_next_one_moved_and_a_taken_one_is_refused() {
    let taken = MapControl {
        surface: "x-touch".into(),
        mapping: map("fader0", volume(None)),
    };
    let surfaces = after(&added(), taken);
    let hear = |control: Control| HearControl {
        surface: "x-touch".into(),
        control,
    };
    let knob = control("cc1.20", ControlKind::Knob, None);
    assert_eq!(surfaces.apply(&hear(knob.clone()), &known), Err(SurfaceError::NotLearning));
    let learn = |target| LearnControl {
        surface: None,
        target,
        guard: Guard::Once,
    };
    assert_eq!(
        surfaces.apply(&learn(Target::Show { shows: Shows::Pan }), &known),
        Err(SurfaceError::NothingToLearn)
    );
    let waiting = after(&surfaces, learn(volume(Some(3))));
    assert_eq!(
        waiting.apply(&hear(control("fader0", ControlKind::Fader, Some(0))), &known),
        Err(SurfaceError::ControlTaken {
            control: "fader0".into(),
            zone: HOME.into()
        })
    );
    assert!(waiting.learning().is_some());
    assert!(after(&waiting, CancelLearn {}).learning().is_none());
    let learned = after(&waiting, hear(knob));
    assert!(learned.learning().is_none(), "once");
    let surface = learned.surface("x-touch").unwrap();
    let mapping = surface.mapping("cc1.20", &[]).expect("the control is the surface's now");
    assert_eq!(surface.acts_on(mapping, "cc1.20", &project()), Ok(Some(TrackId(3).into())));
    let does = volume(Some(3));
    assert_eq!(learned.learned(does.call().unwrap()).count(), 1);
    assert!(
        Surfaces::default()
            .apply(&learn(volume(Some(1))), &|_| false)
            .is_err_and(|why| matches!(why, SurfaceError::UnknownAction { .. }))
    );
}

/// A button learned with a guard has it, it's changed by the call it runs,
/// and a guard that waits for nothing or for ever is refused.
#[test]
fn a_guard_is_learned_with_its_button_and_changed_by_what_it_runs() {
    let play = Call::new("transport.play");
    let target = Target::Run { call: play.clone() };
    let learn = |guard| LearnControl {
        surface: None,
        target: target.clone(),
        guard,
    };
    for ms in [0, Guard::MOST_MS + 1] {
        let refused = Err(SurfaceError::NotAGuard { ms });
        assert_eq!(added().apply(&learn(Guard::Hold { ms }), &known), refused);
        assert_eq!(added().apply(&learn(Guard::Twice { within_ms: ms }), &known), refused);
    }
    let set = |guard| SetGuard { call: play.clone(), guard };
    assert_eq!(
        added().apply(&set(Guard::HOLD), &known),
        Err(SurfaceError::NotMapped {
            control: "transport.play".into()
        }),
        "nothing runs it yet"
    );
    let hear = HearControl {
        surface: "x-touch".into(),
        control: control("play", ControlKind::Button, None),
    };
    let learned = after(&after(&added(), learn(Guard::HOLD)), hear);
    let guard = |surfaces: &Surfaces| surfaces.learned(&play).next().expect("learned").1.guard;
    assert_eq!(guard(&learned), Guard::HOLD);
    assert_eq!(guard(&after(&learned, set(Guard::TWICE))), Guard::TWICE);
    let kept = serde_json::to_string(&learned).expect("written");
    assert_eq!(serde_json::from_str::<Surfaces>(&kept).expect("read"), learned);
}

/// A strip's button that picks tracks names its own in a list.
#[test]
fn a_select_button_names_its_track_in_a_list() {
    let target = Target::Run {
        call: Call::new("timeline.select_tracks").with("how", Value::Text("only".into())),
    };
    let call = Surface::call_for(&target, Some(TrackId(4))).expect("it runs something");
    assert_eq!(call.args.get("tracks"), Some(&Value::List(vec![Value::Uint(4)])));
    assert_eq!(call.args.get("id"), None);
}
