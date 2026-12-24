//! The list's rows, its filter, the mouse map by place and what a key
//! pressed asks for, with plain values.

use action_call::Call;
use key_bindings::{Binding, Context, Keys, Modifiers, MouseBinding};

use crate::model::*;

fn keys(notation: &str) -> Keys {
    Keys::parse(notation).expect("keys")
}

fn binding(notation: &str, run: Call) -> Binding {
    Binding {
        keys: keys(notation),
        context: Context::Global,
        run,
        description: None,
        release: None,
    }
}

fn catalog() -> Vec<Catalogued> {
    ["command.undo", "command.recall_screenset", "transport.play"]
        .into_iter()
        .map(|name| Catalogued {
            name: name.into(),
            effect: "changes".into(),
            bindable: name != "transport.play",
        })
        .collect()
}

fn keymap() -> Vec<Binding> {
    vec![
        binding("u", Call::new("command.undo")),
        binding("<C-z>", Call::new("command.undo")),
        binding(
            "<C-1>",
            Call::new("command.recall_screenset").with("slot", action_call::Value::Uint(1)),
        ),
    ]
}

#[test]
fn every_action_is_a_row_with_the_keys_that_run_it() {
    let yours = vec![binding("<C-z>", Call::new("command.undo"))];
    let rows = rows(&catalog(), &keymap(), &yours);
    assert_eq!(rows.len(), 3, "every action, bound or not");
    let undo = &rows[0];
    assert_eq!(
        undo.shortcuts.iter().map(|shortcut| shortcut.keys.to_string()).collect::<Vec<_>>(),
        ["u", "<C-z>"]
    );
    assert_eq!(
        undo.shortcuts.iter().map(|shortcut| shortcut.yours).collect::<Vec<_>>(),
        [false, true],
        "yours marked"
    );
    assert_eq!(rows[1].shortcuts[0].args, "slot=1", "a binding's arguments shown");
    assert!(rows[2].shortcuts.is_empty(), "an action with no keys is listed too");
}

#[test]
fn the_filter_finds_by_name_and_by_keys_and_can_hide_the_unbound() {
    let rows = rows(&catalog(), &keymap(), &[]);
    let names = |showing: Showing| {
        filtered(&rows, &showing)
            .into_iter()
            .map(|row| row.name.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        names(Showing {
            query: "UNDO".into(),
            ..Showing::default()
        }),
        ["command.undo"],
        "any case"
    );
    assert_eq!(
        names(Showing {
            query: "<c-1>".into(),
            ..Showing::default()
        }),
        ["command.recall_screenset"],
        "by keys"
    );
    assert_eq!(
        names(Showing {
            query: "command screen".into(),
            ..Showing::default()
        }),
        ["command.recall_screenset"],
        "every word"
    );
    assert_eq!(
        names(Showing {
            bound_only: true,
            ..Showing::default()
        }),
        ["command.undo", "command.recall_screenset"]
    );
    assert!(
        !names(Showing::default()).contains(&"transport.play".to_owned()),
        "one for scripts isn't listed unless asked"
    );
    assert!(
        names(Showing {
            everything: true,
            ..Showing::default()
        })
        .contains(&"transport.play".to_owned()),
        "asked: every action"
    );
}

#[test]
fn a_key_pressed_is_keys_and_a_modifier_alone_is_none() {
    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::default()
    };
    assert_eq!(pressed("k", ctrl), Some(keys("<C-k>")));
    assert_eq!(pressed("Control", ctrl), None);
    let Ask::Bind { binding } = Ask::bind("transport.play", keys("<C-k>")) else {
        panic!("a bind")
    };
    assert_eq!((binding.run.name.as_str(), binding.context), ("transport.play", Context::Global));
}

#[test]
fn the_mouse_map_shows_every_combination_of_keys_on_each_place() {
    let places = vec![("item".to_owned(), vec!["drag.move_item".to_owned(), "drag.copy_item".to_owned()])];
    let alt = Modifiers {
        alt: true,
        ..Modifiers::default()
    };
    let bound = vec![
        MouseBinding {
            place: "item".into(),
            held: Modifiers::default(),
            does: "drag.move_item".into(),
        },
        MouseBinding {
            place: "item".into(),
            held: alt,
            does: "drag.copy_item".into(),
        },
    ];
    let yours = vec![bound[1].clone()];
    let shown = mouse_places(&places, &bound, &yours);
    assert_eq!(shown[0].held.len(), HELD.len());
    assert_eq!(shown[0].held[0], (Modifiers::default(), Some("drag.move_item".into()), false));
    let alone = shown[0].held.iter().find(|(held, ..)| *held == alt).expect("alt");
    assert_eq!(alone, &(alt, Some("drag.copy_item".into()), true), "yours marked");
    assert!(
        shown[0].held.iter().any(|(_, does, _)| does.is_none()),
        "an unbound combination shows as nothing"
    );
}

#[test]
fn names_read_as_words() {
    assert_eq!(words("item_edge"), "Item edge");
    assert_eq!(words("drag.move_item"), "Move item");
    assert_eq!(
        held_words(Modifiers {
            ctrl: true,
            shift: true,
            ..Modifiers::default()
        }),
        "Ctrl+Shift"
    );
    assert_eq!(held_words(Modifiers::default()), "No keys");
}
