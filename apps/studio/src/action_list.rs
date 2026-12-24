//! The Action List in a window: every action in the catalog with the keys
//! the window's keymap binds to it, and the mouse map by place, drawn from
//! the window's own (your changes on this device marked), each change run
//! as the `key_bindings.*` action it is, as this window's person: what
//! `session do key_bindings.bind …` runs too. Opened with `?`, the View
//! menu, or `session do command.toggle_action_list`.

use action_list::{ActionRow, Ask, Catalogued, MousePlace};
use dioxus::prelude::*;
use key_bindings::KeyAction;

use crate::screen::Screen;

/// The Action List, on this window's keymap and mouse map.
#[component]
pub(crate) fn ActionListHere() -> Element {
    let screen: Screen = use_context();
    // Drawn again when the keymap or the mouse map is made again.
    let _ = (screen.keys_version)();
    let yours = screen.your_changes();
    // The catalog as the list takes it, worked out once: whether each is
    // bindable reads its schema.
    let catalog = use_hook(|| std::rc::Rc::new(catalog()));
    let rows = rows(&catalog, &screen.keymap(), &yours);
    let mouse = mouse(&screen.mouse_rows(), &yours, &screen.your_tool_ids.borrow());
    let running = screen.clone();
    let ask = move |asked: Ask| run(&running, asked);
    rsx! {
        action_list::ActionList { rows, mouse, ask }
    }
}

/// Every action in the catalog, with the keymap's keys for each.
fn rows(catalog: &[Catalogued], keymap: &key_bindings::KeyBindings, yours: &key_bindings::KeyBindings) -> Vec<ActionRow> {
    let mine = yours.yours().map(|profile| profile.bindings.as_slice()).unwrap_or_default();
    action_list::rows(catalog, keymap.bound(), mine)
}

/// Every action in the catalog, each said bindable or not.
pub(crate) fn catalog() -> Vec<Catalogued> {
    actions::CATALOG
        .iter()
        .map(|entry| Catalogued {
            name: entry.name.to_string(),
            effect: match entry.effect {
                actions::Effect::Reads => "reads",
                actions::Effect::Changes => "changes",
                actions::Effect::Destroys => "destroys",
            }
            .into(),
            bindable: bindable(entry),
        })
        .collect()
}

/// Whether a person binds `entry` to keys (the Action List's own level):
/// it does something, and its name is all it needs (a keymap command's
/// arguments come from its binding). A read, or one that needs more (an
/// id, a position, an amount), is for scripts and agents (`session do`).
pub(crate) fn bindable(entry: &actions::Entry) -> bool {
    if entry.effect == actions::Effect::Reads {
        return false;
    }
    if entry.name.contract == "command" {
        return true;
    }
    let schema = serde_json::to_value((entry.schema)()).unwrap_or_default();
    required(&schema, entry.name.action).is_some_and(|fields| fields.iter().all(|field| field == "action"))
}

/// The fields the variant `op` of a contract's schema requires.
fn required(schema: &serde_json::Value, op: &str) -> Option<Vec<String>> {
    match schema {
        serde_json::Value::Object(fields) => {
            let names = fields
                .get("properties")
                .and_then(|p| p.get("action"))
                .and_then(|a| a.get("const"))
                .and_then(serde_json::Value::as_str);
            if names == Some(op) {
                let listed = fields.get("required").and_then(serde_json::Value::as_array).into_iter().flatten();
                return Some(listed.filter_map(|field| field.as_str().map(str::to_owned)).collect());
            }
            fields.values().find_map(|value| required(value, op))
        }
        serde_json::Value::Array(values) => values.iter().find_map(|value| required(value, op)),
        _ => None,
    }
}

/// The mouse map by place (the arrangement's, your tools offered on each
/// of its places, then the value controls'), what each offers, yours
/// marked.
fn mouse(rows: &[key_bindings::MouseBinding], yours: &key_bindings::KeyBindings, tools: &[String]) -> Vec<MousePlace> {
    action_list::mouse_places(&crate::keys::mouse_places(tools), rows, yours.mouse())
}

/// What the list asked, run as this window's person.
fn run(screen: &Screen, asked: Ask) {
    let change = match asked {
        Ask::Run { name } => return screen.run_named(&name),
        Ask::Bind { binding } => KeyAction::Bind { binding },
        Ask::Unbind { keys, context } => KeyAction::Unbind { keys, context },
        Ask::Reset { keys, context } => KeyAction::Reset { keys, context },
        Ask::BindMouse { binding } => KeyAction::BindMouse { binding },
        Ask::UnbindMouse { place, held } => KeyAction::UnbindMouse { place, held },
        Ask::ResetMouse { place, held } => KeyAction::ResetMouse { place, held },
        Ask::ResetAll => KeyAction::ResetAll,
    };
    screen.change_keys(change);
}
