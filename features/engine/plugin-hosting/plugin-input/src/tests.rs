use action_call::Call;
use key_bindings::{Binding, Context, KeyAction, Keys, Modifiers, MouseBinding, UNBOUND};

use crate::controls::{self, Control, ControlDoes, ControlKey, ControlPlace, Fineness, Trigger};
use crate::{Described, Held, InputError, KeyDown, MouseMap, Named, Offered, PluginInput, saved, traced};

const NONE: Modifiers = Modifiers {
    ctrl: false,
    alt: false,
    shift: false,
    meta: false,
};
const SHIFT: Modifiers = Modifiers { shift: true, ..NONE };
const CTRL: Modifiers = Modifiers { ctrl: true, ..NONE };
const META: Modifiers = Modifiers { meta: true, ..NONE };
const ALT: Modifiers = Modifiers { alt: true, ..NONE };

fn keys(notation: &str) -> Keys {
    Keys::parse(notation).expect("keys")
}

/// A plug-in with one plain and one held action, like the EQ's.
fn offered() -> Offered {
    let bind = |notation: &str, run: &str, release: Option<&str>| Binding {
        keys: keys(notation),
        context: Context::Global,
        run: Call::new(run),
        description: None,
        release: release.map(Call::new),
    };
    Offered::new("Test EQ").with(
        vec![
            Described {
                name: "eq.place_mid",
                description: "Mid",
            },
            Described {
                name: "eq.focus",
                description: "Focus",
            },
            Described {
                name: "eq.unfocus",
                description: "Unfocus",
            },
        ],
        vec![
            bind("m", "eq.place_mid", None),
            bind("M", "eq.place_mid", None),
            bind("f", "eq.focus", Some("eq.unfocus")),
            bind("F", "eq.focus", Some("eq.unfocus")),
        ],
        vec![("eq.band".into(), vec!["drag.move".into(), "drag.frequency".into()])],
        vec![MouseBinding {
            place: "eq.band".into(),
            held: NONE,
            does: "drag.move".into(),
        }],
    )
}

fn run(name: &str) -> KeyDown {
    KeyDown::Run(Call::new(name))
}

/// What the value controls did before their gestures were data
/// (`fts_audio_ui::gesture::fine_multiplier`): Ctrl or Cmd, or Shift, fine;
/// both, ultra-fine; Alt nothing.
fn old_fine_multiplier(held: Held) -> f64 {
    match (held.ctrl, held.shift) {
        (true, true) => controls::ULTRA_FINE,
        (true, false) | (false, true) => controls::FINE,
        (false, false) => 1.0,
    }
}

#[test]
fn the_factory_value_control_map_is_what_the_controls_did() {
    let map = controls::factory_map();
    for control in [Control::Knob, Control::Slider, Control::Pad] {
        for held in Held::ALL {
            let at = |trigger| map.does(ControlPlace::new(control, trigger), held).expect("bound");
            assert_eq!(
                at(Trigger::Click),
                if held.alt { ControlDoes::ClickReset } else { ControlDoes::Grab },
                "{control:?} {held:?}"
            );
            assert_eq!(at(Trigger::Drag).fineness(), old_fine_multiplier(held), "{control:?} {held:?}");
            assert_eq!(at(Trigger::Wheel).fineness(), old_fine_multiplier(held), "{control:?} {held:?}");
            // A double click resets, as it always did; with Alt it types
            // a value (as on the mixer's strips).
            let double = if held.alt {
                ControlDoes::DoubleClickType
            } else {
                ControlDoes::DoubleClickReset
            };
            assert_eq!(at(Trigger::DoubleClick), double, "{control:?} {held:?}");
        }
    }
}

#[test]
fn every_place_and_behaviour_has_a_name_it_reads_back_from() {
    for place in ControlPlace::all() {
        assert_eq!(ControlPlace::named(place.name()), Some(*place));
    }
    for does in ControlDoes::all() {
        assert_eq!(ControlDoes::named(does.name()), Some(*does));
    }
    for (key, name) in [
        (ControlKey::StepUp(Fineness::Fine), "control.step_up_fine"),
        (ControlKey::Reset, "control.reset"),
        (ControlKey::TypeValue, "control.type_value"),
    ] {
        assert_eq!(key.name(), name);
        assert_eq!(ControlKey::named(name), Some(key));
    }
}

#[test]
fn a_focused_controls_keys_are_what_they_were_with_any_keys_held() {
    let mut input = PluginInput::factory(offered());
    let control = controls::context();
    let mut press = |key: &str, held| input.key_down(&control, key, held);
    assert_eq!(press("ArrowUp", NONE), run("control.step_up"));
    assert_eq!(press("ArrowRight", SHIFT), run("control.step_up_fine"));
    assert_eq!(press("ArrowDown", META), run("control.step_down_fine"), "Cmd is Ctrl");
    assert_eq!(
        press(
            "ArrowLeft",
            Modifiers {
                ctrl: true,
                shift: true,
                ..NONE
            }
        ),
        run("control.step_down_finest")
    );
    assert_eq!(press("ArrowUp", ALT), run("control.step_up"), "Alt changes nothing");
    assert_eq!(press("PageUp", NONE), run("control.page_up"));
    assert_eq!(press("PageDown", CTRL), run("control.page_down"));
    assert_eq!(press("Home", ALT), run("control.to_min"));
    assert_eq!(press("End", SHIFT), run("control.to_max"));
    assert_eq!(press("Delete", NONE), run("control.reset"));
    assert_eq!(press("Backspace", CTRL), run("control.reset"));
    assert_eq!(press("Enter", NONE), run("control.type_value"));
    assert_eq!(press("m", NONE), KeyDown::Pass, "the editor's keys aren't a control's");
}

#[test]
fn an_editors_keys_run_in_its_context_and_a_modified_one_passes() {
    let mut input = PluginInput::factory(offered());
    assert_eq!(input.key_down(&Context::Global, "m", NONE), run("eq.place_mid"));
    assert_eq!(input.key_down(&Context::Global, "M", SHIFT), run("eq.place_mid"));
    assert_eq!(input.key_down(&Context::Global, "m", CTRL), KeyDown::Pass, "the host's");
    assert_eq!(
        input.key_down(&Context::Global, "ArrowUp", NONE),
        KeyDown::Pass,
        "a control's keys aren't the editor's"
    );
    assert_eq!(input.key_down(&Context::Global, "Shift", SHIFT), KeyDown::Pass);
}

#[test]
fn a_held_key_runs_once_as_it_goes_down_and_its_release_as_it_comes_up() {
    let mut input = PluginInput::factory(offered());
    assert_eq!(input.key_down(&Context::Global, "f", NONE), run("eq.focus"));
    assert_eq!(input.key_down(&Context::Global, "f", NONE), KeyDown::Repeat);
    assert_eq!(input.key_up("f"), vec![Call::new("eq.unfocus")]);
    assert_eq!(input.key_up("f"), Vec::<Call>::new(), "once");
    // Shift let go before the key: the same key comes up.
    assert_eq!(input.key_down(&Context::Global, "F", SHIFT), run("eq.focus"));
    assert_eq!(input.key_up("f"), vec![Call::new("eq.unfocus")]);
}

#[test]
fn your_changes_bind_over_the_factorys_and_reset_back() {
    let mut input = PluginInput::factory(offered());
    let bind = KeyAction::Bind {
        binding: Binding {
            keys: keys("m"),
            context: Context::Global,
            run: Call::new("eq.focus"),
            description: None,
            release: None,
        },
    };
    input.apply(&bind).expect("bound");
    assert_eq!(input.key_down(&Context::Global, "m", NONE), run("eq.focus"));
    assert_eq!(input.yours().len(), 1);
    input
        .apply(&KeyAction::Unbind {
            keys: keys("M"),
            context: Context::Global,
        })
        .expect("unbound");
    assert_eq!(input.key_down(&Context::Global, "M", SHIFT), KeyDown::Pass);
    input.apply(&KeyAction::ResetAll).expect("reset");
    assert_eq!(input.key_down(&Context::Global, "m", NONE), run("eq.place_mid"));
    assert_eq!(input.key_down(&Context::Global, "M", SHIFT), run("eq.place_mid"));
}

#[test]
fn a_change_naming_what_the_plugin_lacks_is_refused_and_changes_nothing() {
    let mut input = PluginInput::factory(offered());
    let session = KeyAction::Bind {
        binding: Binding {
            keys: keys("p"),
            context: Context::Global,
            run: Call::new("transport.play"),
            description: None,
            release: None,
        },
    };
    assert!(
        matches!(input.apply(&session), Err(InputError::Keys(_))),
        "Session's actions aren't a plug-in's"
    );
    let razor = KeyAction::BindMouse {
        binding: MouseBinding {
            place: "eq.band".into(),
            held: NONE,
            does: "drag.razor".into(),
        },
    };
    assert_eq!(
        input.apply(&razor),
        Err(InputError::NotOffered {
            place: "eq.band".into(),
            does: "drag.razor".into()
        })
    );
    assert_eq!(input, PluginInput::factory(offered()));
}

#[test]
fn a_mouse_change_moves_fine_adjust_and_takes_reset_away() {
    let mut input = PluginInput::factory(offered());
    let knob = |trigger| ControlPlace::new(Control::Knob, trigger);
    let fine_on_alt = KeyAction::BindMouse {
        binding: MouseBinding {
            place: "control.knob".into(),
            held: ALT,
            does: "drag.adjust_fine".into(),
        },
    };
    input.apply(&fine_on_alt).expect("bound");
    assert_eq!(
        input.controls().does(knob(Trigger::Drag), Held { alt: true, ..Held::NONE }),
        Some(ControlDoes::AdjustFine)
    );
    assert_eq!(
        input
            .controls()
            .does(ControlPlace::new(Control::Slider, Trigger::Drag), Held { alt: true, ..Held::NONE }),
        Some(ControlDoes::Adjust),
        "only the knob's"
    );
    input
        .apply(&KeyAction::UnbindMouse {
            place: "control.knob.double_click".into(),
            held: NONE,
        })
        .expect("unbound");
    assert_eq!(input.controls().does(knob(Trigger::DoubleClick), Held::NONE), None);
    input
        .apply(&KeyAction::ResetMouse {
            place: "control.knob.double_click".into(),
            held: NONE,
        })
        .expect("reset");
    assert_eq!(
        input.controls().does(knob(Trigger::DoubleClick), Held::NONE),
        Some(ControlDoes::DoubleClickReset)
    );
    assert!(
        input.mouse().iter().any(|row| row.place == "eq.band" && row.does == "drag.move"),
        "the plug-in's own rows stay"
    );
}

#[test]
fn the_mouse_map_lists_every_place_with_what_it_offers() {
    let places = MouseMap::<ControlPlace>::places();
    assert_eq!(places.len(), 12);
    assert!(places.contains(&(
        "control.slider.wheel".into(),
        vec!["wheel.step".into(), "wheel.step_fine".into(), "wheel.step_finest".into()]
    )));
    let rows = controls::factory_map().rows();
    assert_eq!(rows.len(), 12 * 8, "every place, every combination of keys");
    assert_eq!(
        MouseMap::<ControlPlace>::from_rows(&rows),
        controls::factory_map(),
        "rows read back"
    );
    assert!(!rows.iter().any(|row| row.does == UNBOUND));
}

#[test]
fn the_changes_are_kept_in_a_file_and_read_back() {
    let folder = std::env::temp_dir().join(format!("plugin-input-test-{}", std::process::id()));
    let file = folder.join("Test EQ").join("input.json");
    assert_eq!(saved::read(&file).expect("none yet"), key_bindings::KeyBindings::default());
    let mut input = PluginInput::factory(offered());
    input
        .apply(&KeyAction::Unbind {
            keys: keys("m"),
            context: Context::Global,
        })
        .expect("unbound");
    input
        .apply(&KeyAction::BindMouse {
            binding: MouseBinding {
                place: "control.knob".into(),
                held: ALT,
                does: "drag.adjust_fine".into(),
            },
        })
        .expect("bound");
    saved::write(&file, input.changes()).expect("written");
    let again = PluginInput::new(offered(), saved::read(&file).expect("read"));
    assert_eq!(again.keys(), input.keys());
    assert_eq!(again.mouse(), input.mouse());
    // A write that fails, as on a full disk, leaves them as they were.
    std::fs::create_dir(file.with_extension("part")).expect("in the way");
    assert!(saved::write(&file, &key_bindings::KeyBindings::default()).is_err());
    assert_eq!(&saved::read(&file).expect("still there"), input.changes());
    std::fs::write(&file, "not json").expect("written");
    assert!(matches!(saved::read(&file), Err(saved::SavedError::Format { .. })));
    // Written over, what didn't read is kept beside.
    std::fs::remove_dir(file.with_extension("part")).expect("out of the way");
    saved::write(&file, input.changes()).expect("written");
    assert_eq!(std::fs::read_to_string(file.with_extension("unread-1")).expect("kept"), "not json");
    assert_eq!(&saved::read(&file).expect("read"), input.changes());
    std::fs::remove_dir_all(&folder).expect("cleaned up");
}

#[test]
fn an_action_runs_inside_its_span_and_gives_back_what_it_did() {
    assert_eq!(traced("Test EQ", "eq.place_mid", crate::Source::Key, || 3), 3);
}

#[test]
fn every_editor_shows_its_bindings_on_a_question_mark_and_keys_bound_to_a_control_action_go_to_its_context() {
    let mut input = PluginInput::factory(offered());
    assert_eq!(
        input.key_down(&Context::Global, "?", SHIFT),
        run(crate::SHOW_BINDINGS),
        "? is typed with Shift"
    );
    assert_eq!(input.context_of("control.reset"), controls::context());
    assert_eq!(input.context_of("eq.place_mid"), Context::Global);
    assert_eq!(input.context_of(crate::SHOW_BINDINGS), Context::Global);
}

/// The action list's Run: the plug-in's own action, through what its keys
/// run it by; a control's, a held one, or none of its own refused, saying so.
#[test]
fn a_run_from_the_list_goes_through_the_editors_runner() {
    use std::{cell::RefCell, rc::Rc};

    use crate::{RunError, SharedInput, Source};

    let offered = Offered::new("Test").with(
        vec![
            Described {
                name: "test.flip",
                description: "Flip it",
            },
            Described {
                name: "test.hold",
                description: "While held",
            },
        ],
        vec![
            key_bindings::Binding {
                keys: Keys::parse("f").expect("keys"),
                context: Context::Global,
                run: action_call::Call::new("test.flip"),
                description: None,
                release: None,
            },
            key_bindings::Binding {
                keys: Keys::parse("h").expect("keys"),
                context: Context::Global,
                run: action_call::Call::new("test.hold"),
                description: None,
                release: Some(action_call::Call::new("test.hold_end")),
            },
        ],
        Vec::new(),
        Vec::new(),
    );
    let input = SharedInput::new(PluginInput::factory(offered));
    assert_eq!(
        input.run("test.flip", Source::List),
        Err(RunError::NoRunner { plugin: "Test".into() })
    );
    let ran = Rc::new(RefCell::new(Vec::new()));
    let heard = ran.clone();
    input.runs_with(Rc::new(move |call: &action_call::Call| {
        heard.borrow_mut().push(call.name.clone());
        Ok(())
    }));
    assert_eq!(input.run("test.flip", Source::List), Ok(()));
    assert_eq!(*ran.borrow(), ["test.flip"], "run as its key runs it");
    assert_eq!(
        input.run("test.hold", Source::List),
        Err(RunError::Held { name: "test.hold".into() })
    );
    assert_eq!(
        input.run("control.reset", Source::List),
        Err(RunError::NeedsAControl {
            name: "control.reset".into()
        })
    );
    assert_eq!(
        input.run("test.nothing", Source::List),
        Err(RunError::NoSuchAction {
            plugin: "Test".into(),
            name: "test.nothing".into()
        })
    );
    assert_eq!(ran.borrow().len(), 1, "none of the refused ran");
}
