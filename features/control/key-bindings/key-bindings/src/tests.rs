extern crate std;
use std::{string::ToString, vec};

use super::{KeyAction::*, *};

fn keys(notation: &str) -> Keys {
    Keys::parse(notation).expect("keys")
}

fn binding(notation: &str, context: Context, action: &str) -> Binding {
    Binding {
        keys: keys(notation),
        context,
        run: Call::new(action),
        description: None,
    }
}

fn known(name: &str) -> bool {
    ["transport.play", "stop", "set_zoom", "undo", "redo"].contains(&name)
}

fn after(bindings: &KeyBindings, action: KeyAction) -> KeyBindings {
    bindings.apply(&action, &known).expect("allowed")
}

/// A profile "Mine" in use: space plays, `g g` undoes, Ctrl-Z in the MIDI editor stops.
fn mine() -> KeyBindings {
    let bindings = after(&KeyBindings::default(), AddProfile { name: "Mine".into() });
    let bindings = after(&bindings, UseProfile { name: Some("Mine".into()) });
    let bind = |bindings: &KeyBindings, b| after(bindings, BindKeys { profile: "Mine".into(), binding: b });
    let bindings = bind(&bindings, binding("<space>", Context::Global, "transport.play"));
    let bindings = bind(&bindings, binding("g g", Context::Main, "undo"));
    bind(&bindings, binding("<C-z>", Context::Midi, "stop"))
}

#[test]
fn keys_read_and_write_old_studios_notation() {
    assert_eq!(
        keys("<C-S-s>"),
        Keys(vec![Chord {
            key: "s".into(),
            modifiers: Modifiers { ctrl: true, shift: true, ..Modifiers::default() }
        }])
    );
    assert_eq!(keys("g g").0.len(), 2);
    assert_eq!(keys("gg"), keys("g g"));
    assert_eq!(keys("<CR>"), keys("<enter>"));
    assert_eq!(keys("<D-z>").0[0].modifiers.meta, true);
    assert_eq!(keys("<C-->").0[0].key, "-");
    for notation in ["<C-S-s>", "g g", "<space>", "<A-left>", "?"] {
        assert_eq!(keys(notation).to_string(), notation, "round trip");
    }
    assert_eq!(Keys::parse("  "), None);
    assert_eq!(Keys::parse("<Q-x>"), None, "no such modifier");
}

#[test]
fn profiles_are_added_used_and_removed() {
    let bindings = mine();
    assert_eq!(bindings.active.as_deref(), Some("Mine"));
    assert_eq!(bindings.profile("Mine").map(|profile| profile.bindings.len()), Some(3));
    let none = after(&bindings, UseProfile { name: None });
    assert_eq!(none.lookup(&Context::Global, &keys("<space>")), Lookup::Miss);
    let gone = after(&bindings, RemoveProfile { name: "Mine".into() });
    assert!(gone.profiles().is_empty());
    assert_eq!(gone.active, None, "removing the profile in use uses none");
}

#[test]
fn profile_actions_are_refused_for_names_that_are_missing_taken_or_empty() {
    let bindings = mine();
    assert_eq!(
        bindings.apply(&AddProfile { name: "Mine".into() }, &known),
        Err(KeyError::ProfileExists { name: "Mine".into() })
    );
    assert_eq!(bindings.apply(&AddProfile { name: " ".into() }, &known), Err(KeyError::NoName));
    for action in [
        RemoveProfile { name: "Theirs".into() },
        UseProfile { name: Some("Theirs".into()) },
        BindKeys { profile: "Theirs".into(), binding: binding("x", Context::Global, "stop") },
        UnbindKeys { profile: "Theirs".into(), keys: keys("x"), context: Context::Global },
    ] {
        assert_eq!(bindings.apply(&action, &known), Err(KeyError::NoSuchProfile { name: "Theirs".into() }), "{action:?}");
    }
}

#[test]
fn a_context_binding_wins_over_a_global_one_and_a_prefix_waits() {
    let bindings = after(
        &mine(),
        BindKeys { profile: "Mine".into(), binding: binding("<space>", Context::Midi, "stop") },
    );
    let run = |context, notation| match bindings.lookup(&context, &keys(notation)) {
        Lookup::Run(binding) => Some(binding.run.name.clone()),
        Lookup::Prefix | Lookup::Miss => None,
    };
    assert_eq!(run(Context::Main, "<space>").as_deref(), Some("transport.play"), "global, from the arrangement");
    assert_eq!(run(Context::Midi, "<space>").as_deref(), Some("stop"), "the MIDI editor's own");
    assert_eq!(run(Context::Main, "g g").as_deref(), Some("undo"));
    assert_eq!(bindings.lookup(&Context::Main, &keys("g")), Lookup::Prefix);
    assert_eq!(bindings.lookup(&Context::Midi, &keys("g g")), Lookup::Miss, "the arrangement's, not the MIDI editor's");
}

#[test]
fn binding_keys_already_held_or_overlapping_is_a_conflict_naming_the_holder() {
    let bindings = mine();
    let bind = |b| bindings.apply(&BindKeys { profile: "Mine".into(), binding: b }, &known);
    assert_eq!(
        bind(binding("<space>", Context::Global, "stop")),
        Err(KeyError::Conflict {
            keys: "<space>".into(),
            context: Context::Global,
            bound_to: "transport.play".into()
        })
    );
    assert_eq!(
        bind(binding("g", Context::Main, "stop")),
        Err(KeyError::Conflict { keys: "g g".into(), context: Context::Main, bound_to: "undo".into() }),
        "g would start g g"
    );
    assert!(matches!(bind(binding("g g x", Context::Main, "stop")), Err(KeyError::Conflict { .. })), "g g would start it");
    assert!(bind(binding("g", Context::Midi, "stop")).is_ok(), "another context is no conflict");
}

#[test]
fn binding_is_refused_with_no_keys_or_an_action_nobody_has() {
    let bindings = mine();
    let mut empty = binding("x", Context::Global, "stop");
    empty.keys = Keys(vec![]);
    assert_eq!(bindings.apply(&BindKeys { profile: "Mine".into(), binding: empty }, &known), Err(KeyError::NoKeys));
    assert_eq!(
        bindings.apply(&BindKeys { profile: "Mine".into(), binding: binding("x", Context::Global, "fly") }, &known),
        Err(KeyError::UnknownAction { name: "fly".into() })
    );
}

#[test]
fn unbinding() {
    let bindings = after(&mine(), UnbindKeys { profile: "Mine".into(), keys: keys("g g"), context: Context::Main });
    assert_eq!(bindings.lookup(&Context::Main, &keys("g g")), Lookup::Miss);
    assert_eq!(
        bindings.apply(&UnbindKeys { profile: "Mine".into(), keys: keys("g g"), context: Context::Main }, &known),
        Err(KeyError::NotBound { keys: "g g".into() })
    );
}

#[test]
fn as_json() {
    let action: KeyAction = serde_json::from_str(
        r#"{"action": "bind_keys", "profile": "Mine", "binding": {"keys": [{"key": "s", "ctrl": true}], "run": {"action": "transport.play"}}}"#,
    )
    .unwrap();
    let KeyAction::BindKeys { binding, .. } = action else { panic!("bind_keys") };
    assert_eq!((binding.keys.to_string(), binding.context, binding.run.name), ("<C-s>".into(), Context::Global, "transport.play".into()));
}
