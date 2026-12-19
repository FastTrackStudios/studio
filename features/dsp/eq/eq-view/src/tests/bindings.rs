//! The EQ's own keymap and mouse map: the factory's is what the EQ did,
//! every key and every combination of keys held, and a person's change
//! takes its place.

use action_call::Call;
use key_bindings::{Binding, Context, KeyAction, Keys, Modifiers, MouseBinding};
use plugin_input::{Held, KeyDown, Named, PluginInput};

use crate::ui::eq_bindings::{EqDoes, EqKey, EqMouse, EqPlace, factory_does, offered};
use crate::ui::eq_graph_interaction::{
    CreateMode, DotAction, DragMode, KeyAction as Old, Mods, WheelTarget, create_mode, dot_action, drag_mode, fine_scale, key_action,
    wheel_target,
};
use crate::ui::eq_graph_model::StereoMode;

fn modifiers(held: Held) -> Modifiers {
    held.modifiers()
}

fn old(key: &str, held: Held) -> Option<EqKey> {
    Some(match key_action(key, Mods::new(held.alt, held.shift, held.ctrl)) {
        Old::DeleteSelected => EqKey::RemoveBands,
        Old::Place(mode) => EqKey::Place(mode),
        Old::Focus => EqKey::Focus,
        Old::Delta => EqKey::Delta,
        Old::Sweep { cut } => EqKey::Sweep { cut },
        Old::Pass => return None,
    })
}

/// Every key the window might report, as typed with the keys held.
fn typed(letter: &str, held: Held) -> String {
    if held.shift && letter.len() == 1 {
        letter.to_uppercase()
    } else {
        letter.to_owned()
    }
}

#[test]
fn the_factory_keys_do_what_the_eqs_key_table_did_with_any_keys_held() {
    let keys = [
        "Delete",
        "Backspace",
        "m",
        "s",
        "l",
        "r",
        "n",
        "f",
        "d",
        "b",
        "x",
        "q",
        "Enter",
        "ArrowUp",
    ];
    for key in keys {
        for held in Held::ALL {
            for meta in [false, true] {
                let mut input = PluginInput::factory(offered());
                let typed = typed(key, held);
                // Cmd is Ctrl.
                let pressed = Modifiers {
                    meta: meta && held.ctrl,
                    ctrl: held.ctrl && !meta,
                    ..modifiers(held)
                };
                let got = match input.key_down(&Context::Global, &typed, pressed) {
                    KeyDown::Run(call) => EqKey::named(&call.name),
                    KeyDown::Repeat | KeyDown::Pass => None,
                };
                assert_eq!(got, old(&typed, held), "{typed} with {held:?} (meta {meta})");
            }
        }
    }
}

#[test]
fn focus_and_the_sweeps_are_held_and_let_go_whichever_shift_comes_up_first() {
    let mut input = PluginInput::factory(offered());
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    assert_eq!(
        input.key_down(&Context::Global, "f", Modifiers::default()),
        KeyDown::Run(Call::new("eq.focus"))
    );
    assert_eq!(input.key_down(&Context::Global, "f", Modifiers::default()), KeyDown::Repeat);
    assert_eq!(input.key_up("f"), vec![Call::new("eq.unfocus")]);
    assert_eq!(
        input.key_down(&Context::Global, "B", shift),
        KeyDown::Run(Call::new("eq.sweep_cut"))
    );
    assert_eq!(input.key_up("b"), vec![Call::new("eq.sweep_end")]);
    assert_eq!(EqKey::named("eq.sweep_cut"), Some(EqKey::Sweep { cut: true }));
    assert_eq!(EqKey::named("eq.place_side"), Some(EqKey::Place(StereoMode::Side)));
    for name in [
        "eq.remove_bands",
        "eq.place_mid",
        "eq.focus",
        "eq.unfocus",
        "eq.delta",
        "eq.sweep",
        "eq.sweep_end",
    ] {
        assert_eq!(EqKey::named(name).map(EqKey::name), Some(name));
    }
}

#[test]
fn the_factory_mouse_map_is_what_the_eqs_resolvers_decided() {
    let mouse = EqMouse::default();
    for held in Held::ALL {
        let m = Mods::new(held.alt, held.shift, held.ctrl);
        let pressed = modifiers(held);
        assert_eq!(mouse.dot(pressed).map(|(_, action)| action), Some(dot_action(m)), "{held:?}");
        let (mode, fine) = mouse.drag(pressed).expect("a band drags");
        assert_eq!(mode, drag_mode(m, 0.0, 0.0), "{held:?}");
        if mode == DragMode::Resonance {
            assert_eq!(fine, fine_scale(m), "{held:?}");
        }
        for uses_slope in [false, true] {
            let (_, target, fine) = mouse.wheel(pressed, uses_slope).expect("a band scrolls");
            assert_eq!(target, wheel_target(m, uses_slope), "{held:?}");
            assert_eq!(fine, fine_scale(m), "{held:?}");
        }
        assert_eq!(mouse.create(pressed).map(|(_, mode)| mode), Some(create_mode(m)), "{held:?}");
        assert_eq!(mouse.marquee(pressed), Some(held.shift), "Shift keeps the selection: {held:?}");
        // A double-click resets the band's gain, as every value control;
        // with Alt it names the band.
        assert_eq!(mouse.names(pressed), held.alt, "Alt+double-click names the band: {held:?}");
        assert_eq!(mouse.resets(pressed), !held.alt, "a double-click resets the band: {held:?}");
    }
    assert_eq!(
        mouse.dot(modifiers(Held { alt: true, ..Held::NONE })),
        Some((EqDoes::ToggleBypass, DotAction::ToggleBypass))
    );
    assert_eq!(
        mouse
            .create(modifiers(Held {
                alt: true,
                shift: true,
                ..Held::NONE
            }))
            .map(|(_, mode)| mode),
        Some(CreateMode::Spectral)
    );
    assert_eq!(
        mouse
            .wheel(modifiers(Held { ctrl: true, ..Held::NONE }), false)
            .map(|(_, target, _)| target),
        Some(WheelTarget::Gain)
    );
}

#[test]
fn every_place_offers_what_the_factory_binds_there_and_names_read_back() {
    for place in EqPlace::all() {
        assert_eq!(EqPlace::named(place.name()), Some(*place));
        for held in Held::ALL {
            let does = factory_does(*place, held).expect("bound");
            assert!(plugin_input::Place::offers(*place).contains(&does), "{place:?} {held:?} {does:?}");
        }
    }
    for does in EqDoes::all() {
        assert_eq!(EqDoes::named(does.name()), Some(*does));
    }
}

#[test]
fn a_change_to_the_eqs_maps_takes_the_factorys_place() {
    let mut input = PluginInput::factory(offered());
    // Alt-drag moves freely; plain drag only moves the frequency.
    for (held, does) in [(Held { alt: true, ..Held::NONE }, "drag.move"), (Held::NONE, "drag.frequency")] {
        let change = KeyAction::BindMouse {
            binding: MouseBinding {
                place: "eq.band".into(),
                held: held.modifiers(),
                does: does.into(),
            },
        };
        input.apply(&change).expect("bound");
    }
    let mouse = EqMouse::of(&input);
    assert_eq!(
        mouse
            .drag(Modifiers {
                alt: true,
                ..Modifiers::default()
            })
            .map(|(mode, _)| mode),
        Some(DragMode::Free)
    );
    assert_eq!(mouse.drag(Modifiers::default()).map(|(mode, _)| mode), Some(DragMode::FreqOnly));
    // `x` places the band on the sides; `s` does nothing any more.
    let bind = Binding {
        keys: Keys::parse("x").expect("keys"),
        context: Context::Global,
        run: Call::new("eq.place_side"),
        description: None,
        release: None,
    };
    input.apply(&KeyAction::Bind { binding: bind }).expect("bound");
    input
        .apply(&KeyAction::Unbind {
            keys: Keys::parse("s").expect("keys"),
            context: Context::Global,
        })
        .expect("unbound");
    assert_eq!(
        input.key_down(&Context::Global, "x", Modifiers::default()),
        KeyDown::Run(Call::new("eq.place_side"))
    );
    assert_eq!(input.key_down(&Context::Global, "s", Modifiers::default()), KeyDown::Pass);
    // A plain knob, untouched, still steps.
    assert_eq!(
        input.key_down(&plugin_input::controls::context(), "ArrowUp", Modifiers::default()),
        KeyDown::Run(Call::new("control.step_up"))
    );
}

#[test]
fn an_editor_embedding_the_graph_without_its_places_gets_the_factorys() {
    let input = PluginInput::factory(plugin_input::Offered::new("FTS Saturator"));
    assert_eq!(EqMouse::of(&input), EqMouse::default());
}
