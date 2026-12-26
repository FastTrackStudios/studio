//! The Action List (REAPER's Actions window and its Mouse Modifiers):
//! the actions a person binds to keys (and, asked, every action there is:
//! the ones scripts and agents use through `session do`), the keys bound to each, and what a drag does
//! from each place with each combination of keys held, seen and changed in
//! one window. Every change is a `key_bindings.*` action the window runs
//! ([`Ask`]), so the command line and an agent change the same keymap the
//! same way; this only shows it and asks.
//!
//! Worked out first as plain values ([`model`]).

mod model;
#[cfg(test)]
mod tests;

pub use model::{
    ActionRow, Ask, Catalogued, HELD, MousePlace, Shortcut, Showing, args, filtered, held_words, mouse_places, pressed, rows, words,
};

use dioxus::prelude::*;
use key_bindings::{Modifiers, MouseBinding};

const STYLE: &str = include_str!("action_list.css");

/// Held while the filter or a key capture has the keyboard: the window's
/// keys stand aside.
static TYPING: keyboard_focus::Flag = keyboard_focus::Flag::new();

/// The most rows drawn at once: a filter finds the rest.
const MOST_ROWS: usize = 250;

/// Which half of the list is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Actions,
    Mouse,
}

/// The Action List over `rows` (every action, its keys) and `mouse` (the
/// mouse map by place); every change asked of `ask`.
#[component]
pub fn ActionList(rows: Vec<ActionRow>, mouse: Vec<MousePlace>, ask: EventHandler<Ask>) -> Element {
    use_drop(|| TYPING.set(false));
    let mut tab = use_signal(|| Tab::Actions);
    let on = |which: Tab| if tab() == which { "fts-al-tab on" } else { "fts-al-tab" };
    rsx! {
        style { {STYLE} }
        div { class: "fts-al", "data-action-list": "",
            div { class: "fts-al-head",
                span { class: "fts-al-title", "Action List" }
                div { class: on(Tab::Actions), "data-action-list-tab": "actions", onclick: move |_| tab.set(Tab::Actions), "Actions" }
                div { class: on(Tab::Mouse), "data-action-list-tab": "mouse", onclick: move |_| tab.set(Tab::Mouse), "Mouse Modifiers" }
                div { class: "fts-al-spacer" }
                div { class: "fts-al-button", "data-action-list-reset-all": "", title: "Undo every change of yours, keys and mouse", onclick: move |_| ask.call(Ask::ResetAll), "Reset all" }
            }
            match tab() {
                Tab::Actions => rsx! { Actions { rows, ask } },
                Tab::Mouse => rsx! { Mouse { mouse, ask } },
            }
        }
    }
}

/// Every action, filtered as typed, with its keys: add keys by pressing
/// them, take keys away, run it.
#[component]
fn Actions(rows: Vec<ActionRow>, ask: EventHandler<Ask>) -> Element {
    let mut showing = use_signal(Showing::default);
    let mut capturing = use_signal(|| Option::<String>::None);
    let shown = filtered(&rows, &showing.read());
    let total = shown.len();
    let count = format!("{total} actions");
    rsx! {
        div { class: "fts-al-bar",
            input {
                class: "fts-al-filter",
                "data-action-filter": "",
                placeholder: "Find an action or a key",
                value: "{showing.read().query}",
                onkeydown: move |e| e.stop_propagation(),
                onkeyup: move |e| e.stop_propagation(),
                onfocusin: move |_| TYPING.set(true),
                onfocusout: move |_| TYPING.set(false),
                oninput: move |event| showing.write().query = event.value(),
            }
            label { class: "fts-al-check",
                input {
                    r#type: "checkbox",
                    "data-action-bound-only": "",
                    checked: showing.read().bound_only,
                    onchange: move |event| showing.write().bound_only = event.checked(),
                }
                "With keys only"
            }
            label { class: "fts-al-check", title: "Also the actions scripts and agents use (`session do`): reads, and ones that need more than a name",
                input {
                    r#type: "checkbox",
                    "data-action-everything": "",
                    checked: showing.read().everything,
                    onchange: move |event| showing.write().everything = event.checked(),
                }
                "Scripting actions too"
            }
            span { class: "fts-al-count", "{count}" }
        }
        div { class: "fts-al-rows",
            for row in shown.into_iter().take(MOST_ROWS).cloned() {
                ActionLine { key: "{row.name}", capturing: capturing() == Some(row.name.clone()), row, ask, on_capture: move |name| capturing.set(name) }
            }
            if total > MOST_ROWS {
                div { class: "fts-al-more", "{total - MOST_ROWS} more: type to find them" }
            }
            if total == 0 {
                div { class: "fts-al-more", "No action matches" }
            }
        }
    }
}

/// One action's line: its name, its keys, and its buttons; while
/// `capturing`, the next key pressed is bound to it.
#[component]
fn ActionLine(row: ActionRow, capturing: bool, ask: EventHandler<Ask>, on_capture: EventHandler<Option<String>>) -> Element {
    let name = row.name.clone();
    let (bind_name, run_name, capture_name) = (name.clone(), name.clone(), name.clone());
    rsx! {
        div { class: "fts-al-row", "data-action": "{name}",
            span { class: "fts-al-name", "{name}" }
            span { class: "fts-al-effect {row.effect}", "{row.effect}" }
            div { class: "fts-al-keys",
                for shortcut in row.shortcuts.iter().cloned() {
                    ShortcutChip { shortcut, ask }
                }
                if capturing {
                    div {
                        class: "fts-al-capture",
                        "data-action-capture": "",
                        tabindex: "0",
                        onmounted: move |event| async move {
                            let _ = event.data().set_focus(true).await;
                        },
                        onfocusin: move |_| TYPING.set(true),
                        onfocusout: move |_| {
                            TYPING.set(false);
                            on_capture.call(None);
                        },
                        onkeydown: move |event| {
                            event.prevent_default();
                            event.stop_propagation();
                            let held = event.modifiers();
                            let key = event.key().to_string();
                            if key == "Escape" {
                                on_capture.call(None);
                                return;
                            }
                            let held = Modifiers { ctrl: held.ctrl(), alt: held.alt(), shift: held.shift(), meta: held.meta() };
                            if let Some(keys) = pressed(&key, held) {
                                ask.call(Ask::bind(&bind_name, keys));
                                on_capture.call(None);
                            }
                        },
                        "Press keys… (Esc: cancel)"
                    }
                } else {
                    div { class: "fts-al-add", "data-action-add-keys": "{name}", title: "Bind keys to this", onclick: move |_| on_capture.call(Some(capture_name.clone())), "+ Keys" }
                }
            }
            div { class: "fts-al-button", "data-action-run": "{name}", title: "Run it now", onclick: move |_| ask.call(Ask::Run { name: run_name.clone() }), "Run" }
        }
    }
}

/// Keys bound to an action: × takes them away; yours (a dot) can be reset
/// to the keymap files'.
#[component]
fn ShortcutChip(shortcut: Shortcut, ask: EventHandler<Ask>) -> Element {
    let (keys, context) = (shortcut.keys.clone(), shortcut.context.clone());
    let (reset_keys, reset_context) = (keys.clone(), context.clone());
    let said = if shortcut.args.is_empty() {
        shortcut.keys.to_string()
    } else {
        format!("{} · {}", shortcut.keys, shortcut.args)
    };
    let class = if shortcut.yours { "fts-al-chip yours" } else { "fts-al-chip" };
    rsx! {
        span { class, "data-shortcut": "{shortcut.keys}",
            "{said}"
            if shortcut.yours {
                span { class: "fts-al-chip-x", title: "Back to the keymap's", onclick: move |_| ask.call(Ask::Reset { keys: reset_keys.clone(), context: reset_context.clone() }), "↺" }
            }
            span { class: "fts-al-chip-x", title: "Take these keys away", onclick: move |_| ask.call(Ask::Unbind { keys: keys.clone(), context: context.clone() }), "×" }
        }
    }
}

/// The mouse map by place: each combination of keys held, what a drag
/// does with it, and the behaviours that place offers to pick from.
#[component]
fn Mouse(mouse: Vec<MousePlace>, ask: EventHandler<Ask>) -> Element {
    let mut open = use_signal(|| Option::<(String, Modifiers)>::None);
    rsx! {
        div { class: "fts-al-rows",
            for place in mouse.iter().cloned() {
                div { class: "fts-al-place", key: "{place.place}",
                    div { class: "fts-al-place-name", "Drag from: {words(&place.place)}" }
                    for (held, does, yours) in place.held.iter().cloned() {
                        MouseLine {
                            key: "{place.place}-{held_words(held)}",
                            place: place.place.clone(),
                            offers: place.offers.clone(),
                            held,
                            does,
                            yours,
                            open: open() == Some((place.place.clone(), held)),
                            on_open: move |which| open.set(which),
                            ask,
                        }
                    }
                }
            }
        }
    }
}

/// One combination of keys on a place: what it does; opened, the
/// behaviours to pick from, nothing, and back to the factory's.
#[component]
fn MouseLine(
    place: String,
    offers: Vec<String>,
    held: Modifiers,
    does: Option<String>,
    yours: bool,
    open: bool,
    on_open: EventHandler<Option<(String, Modifiers)>>,
    ask: EventHandler<Ask>,
) -> Element {
    let shown = does.as_deref().map_or_else(|| "—".to_owned(), words);
    let toggle_place = place.clone();
    let class = if yours { "fts-al-does yours" } else { "fts-al-does" };
    rsx! {
        div { class: "fts-al-mouse", "data-mouse": "{place} {held_words(held)}",
            span { class: "fts-al-held", "{held_words(held)}" }
            span { class, onclick: move |_| on_open.call(if open { None } else { Some((toggle_place.clone(), held)) }), "{shown}" }
            if open {
                div { class: "fts-al-offers",
                    for offer in offers.iter().cloned() {
                        OfferButton { place: place.clone(), held, offer: offer.clone(), on: does.as_deref() == Some(offer.as_str()), ask, on_open }
                    }
                    span { class: "fts-al-offer", onclick: {
                        let place = place.clone();
                        move |_| { ask.call(Ask::UnbindMouse { place: place.clone(), held }); on_open.call(None); }
                    }, "Nothing" }
                    if yours {
                        span { class: "fts-al-offer", onclick: {
                            let place = place.clone();
                            move |_| { ask.call(Ask::ResetMouse { place: place.clone(), held }); on_open.call(None); }
                        }, "↺ Factory's" }
                    }
                }
            }
        }
    }
}

/// A behaviour to pick for keys on a place.
#[component]
fn OfferButton(
    place: String,
    held: Modifiers,
    offer: String,
    on: bool,
    ask: EventHandler<Ask>,
    on_open: EventHandler<Option<(String, Modifiers)>>,
) -> Element {
    let class = if on { "fts-al-offer on" } else { "fts-al-offer" };
    let said = words(&offer);
    rsx! {
        span {
            class,
            "data-mouse-offer": "{offer}",
            onclick: move |_| {
                ask.call(Ask::BindMouse { binding: MouseBinding { place: place.clone(), held, does: offer.clone() } });
                on_open.call(None);
            },
            "{said}"
        }
    }
}
