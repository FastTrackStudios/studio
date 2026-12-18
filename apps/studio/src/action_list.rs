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
    let rows = rows(&screen.keymap(), &yours);
    let mouse = mouse(&screen.mouse.0.borrow().1, &screen.values.0.borrow().1, &yours, &screen.your_tool_ids.borrow());
    let running = screen.clone();
    let ask = move |asked: Ask| run(&running, asked);
    rsx! {
        action_list::ActionList { rows, mouse, ask }
    }
}

/// Every action in the catalog, with the keymap's keys for each.
fn rows(keymap: &key_bindings::KeyBindings, yours: &key_bindings::KeyBindings) -> Vec<ActionRow> {
    let catalog: Vec<Catalogued> = actions::CATALOG
        .iter()
        .map(|entry| Catalogued {
            name: entry.name.to_string(),
            effect: match entry.effect {
                actions::Effect::Reads => "reads",
                actions::Effect::Changes => "changes",
                actions::Effect::Destroys => "destroys",
            }
            .into(),
        })
        .collect();
    let mine = yours.yours().map(|profile| profile.bindings.as_slice()).unwrap_or_default();
    action_list::rows(&catalog, keymap.bound(), mine)
}

/// The mouse map by place (the arrangement's, your tools offered on each
/// of its places, then the value controls'), what each offers, yours
/// marked.
fn mouse(bindings: &timeline_view_model::bindings::Bindings, values: &value_drag::ValueBindings, yours: &key_bindings::KeyBindings, tools: &[String]) -> Vec<MousePlace> {
    let rows: Vec<_> = bindings.rows().into_iter().chain(values.rows()).collect();
    action_list::mouse_places(&crate::keys::mouse_places(tools), &rows, yours.mouse())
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
