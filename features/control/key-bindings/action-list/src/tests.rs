//! The list's rows, its filter, the mouse map by place and what a key
//! pressed asks for, with plain values.

use std::{cell::Cell, rc::Rc};

use action_call::Call;
use dioxus::prelude::*;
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
    assert_eq!(
        rows.iter().map(|row| row.said.as_str()).collect::<Vec<_>>(),
        ["Recall screenset (slot=1)", "Transport: play", "Undo"],
        "by what they do"
    );
    let undo = &rows[2];
    assert_eq!(
        undo.shortcuts.iter().map(|shortcut| shortcut.keys.to_string()).collect::<Vec<_>>(),
        ["u", "<C-z>"]
    );
    assert_eq!(
        undo.shortcuts.iter().map(|shortcut| shortcut.yours).collect::<Vec<_>>(),
        [false, true],
        "yours marked"
    );
    assert_eq!(
        rows[0].key(),
        "command.recall_screenset slot=1",
        "what the binding gives it is kept"
    );
    assert!(rows[1].shortcuts.is_empty(), "an action with no keys is listed too");
}

/// One command its keys run several ways is a row for each, in its
/// binding's own words, and running or binding that row runs that way.
#[test]
fn an_action_its_keys_run_several_ways_is_a_row_for_each() {
    let nudge = |notation: &str, by: i64, words: &str| Binding {
        description: Some(words.into()),
        ..binding(notation, Call::new("command.nudge_items").with("by", action_call::Value::Int(by)))
    };
    let catalog = [Catalogued {
        name: "command.nudge_items".into(),
        effect: "changes".into(),
        bindable: true,
    }];
    let keymap = [
        nudge("<S-right>", 1, "Nudge items later"),
        nudge("<S-left>", -1, "Nudge items earlier"),
    ];
    let rows = rows(&catalog, &keymap, &[]);
    assert_eq!(
        rows.iter().map(|row| row.said.as_str()).collect::<Vec<_>>(),
        ["Nudge items earlier", "Nudge items later"]
    );
    assert_eq!(
        Ask::run(&rows[0]),
        Ask::RunCall {
            run: keymap[1].run.clone()
        }
    );
}

/// U undoes in the arrangement and in the audio editor: one row with the
/// same keys twice, drawn again as what's bound to it changes.
#[test]
fn a_row_with_the_same_keys_in_two_places_is_drawn_again() {
    #[component]
    fn List() -> Element {
        let turn = use_context::<Rc<Cell<usize>>>();
        let undo = || Call::new("command.undo");
        let mut keymap = vec![binding("u", undo()), binding("u", undo())];
        keymap[1].context = Context::Custom("audio_editor".into());
        if turn.replace(1) == 1 {
            keymap.push(binding("<C-z>", undo()));
        }
        rsx! { crate::ActionList { rows: rows(&catalog(), &keymap, &[]), mouse: Vec::new(), ask: |_| {} } }
    }
    let mut window = VirtualDom::new(List).with_root_context(Rc::new(Cell::new(0_usize)));
    window.rebuild_in_place();
    window.mark_dirty(dioxus::dioxus_vdom::ScopeId::APP);
    window.render_immediate(&mut dioxus::dioxus_vdom::NoOpMutations);
}

#[test]
fn keys_read_as_a_person_says_them() {
    for (notation, said) in [
        ("<C-A-h>", "Ctrl+Alt+H"),
        ("t", "T"),
        ("T", "Shift+T"),
        ("<S-left>", "Shift+Left"),
        ("<space>", "Space"),
        ("<escape>", "Esc"),
        ("z z", "Z Z"),
        ("?", "?"),
        ("<minus>", "-"),
        ("<F8>", "F8"),
    ] {
        assert_eq!(key_words(&keys(notation)), said, "{notation}");
    }
}

#[test]
fn what_begins_with_the_words_typed_comes_first() {
    let catalog: Vec<Catalogued> = ["command.toggle_mixer", "command.mix_versions", "command.remix"]
        .map(|name| Catalogued {
            name: name.into(),
            effect: "changes".into(),
            bindable: true,
        })
        .into();
    let rows = rows(&catalog, &[], &[]);
    let showing = Showing {
        query: "mix".into(),
        ..Showing::default()
    };
    assert_eq!(
        filtered(&rows, &showing).iter().map(|row| row.said.as_str()).collect::<Vec<_>>(),
        ["Mix versions", "Toggle mixer", "Remix"]
    );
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
            query: "ctrl+1".into(),
            ..Showing::default()
        }),
        ["command.recall_screenset"],
        "by keys as said"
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
        ["command.recall_screenset", "command.undo"]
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
