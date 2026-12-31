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
    ActionRow, Ask, Catalogued, HELD, MousePlace, Shortcut, Showing, action_words, args, filtered, held_words, key_words, mouse_places,
    pressed, rows, words,
};

use dioxus::prelude::*;
use key_bindings::{Modifiers, MouseBinding};
use window_parts::{Button, Choices, Field, Parts, Tick, Tone};

const STYLE: &str = include_str!("action_list.css");

/// The most rows drawn at once: a filter finds the rest.
const MOST_ROWS: usize = 250;

/// Which half of the list is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Actions,
    Mouse,
    Macros,
}

/// The Action List over `rows` (every action, its keys) and `mouse` (the
/// mouse map by place); every change asked of `ask`. What `children` give
/// sits in the head (whose key set it is).
#[component]
pub fn ActionList(
    rows: Vec<ActionRow>,
    mouse: Vec<MousePlace>,
    ask: EventHandler<Ask>,
    /// The search has the keyboard as the list opens.
    #[props(default)]
    typing: bool,
    /// Escape in the search, where the list can be closed by it.
    onclose: Option<EventHandler<()>>,
    /// The macros, on a page of their own (none: no such page).
    #[props(default)]
    macros: Option<Element>,
    children: Element,
) -> Element {
    let mut tab = use_signal(|| Tab::Actions);
    rsx! {
        Parts {}
        style { {STYLE} }
        div {
            class: "fts-al",
            "data-action-list": "",
            onkeydown: move |event| {
                if let Some(onclose) = onclose && event.key().to_string() == "Escape" {
                    event.prevent_default();
                    event.stop_propagation();
                    onclose.call(());
                }
            },
            div { class: "fts-al-head",
                Choices {
                    mark: "action-list-tab",
                    names: ["Actions", "Mouse", "Macros"].into_iter().take(if macros.is_some() { 3 } else { 2 }).map(str::to_owned).collect::<Vec<_>>(),
                    lit: vec![tab() as usize],
                    onpick: move |n| tab.set([Tab::Actions, Tab::Mouse, Tab::Macros][n]),
                }
                div { class: "fts-al-spacer" }
                Button { bar: true, "data-action-list-reset-all": "", title: "Undo every change of yours, keys and mouse",
                    onpress: move |()| ask.call(Ask::ResetAll),
                    "Reset all"
                }
                {children}
            }
            match tab() {
                Tab::Actions => rsx! { Actions { rows, ask, typing } },
                Tab::Mouse => rsx! { Mouse { mouse, ask } },
                Tab::Macros => rsx! { {macros} },
            }
        }
    }
}

/// Every action, filtered as typed, with its keys: add keys by pressing
/// them, take keys away, run it. The arrows walk the list from the search
/// and Enter runs the row they're on.
#[component]
fn Actions(rows: Vec<ActionRow>, ask: EventHandler<Ask>, typing: bool) -> Element {
    let mut showing = use_signal(Showing::default);
    let mut capturing = use_signal(|| Option::<String>::None);
    let mut at = use_signal(|| 0_usize);
    let shown: Vec<ActionRow> = filtered(&rows, &showing.read()).into_iter().cloned().collect();
    let total = shown.len();
    let last = total.min(MOST_ROWS).saturating_sub(1);
    let lit = (!showing.read().query.trim().is_empty() || at() > 0).then(|| at().min(last));
    let named = showing.read().everything;
    let entered = lit.and_then(|n| shown.get(n)).map(Ask::run);
    rsx! {
        div {
            class: "fts-al-bar",
            onkeydown: move |event| {
                let now = at.peek().min(last);
                match event.key().to_string().as_str() {
                    "ArrowDown" => at.set((now + 1).min(last)),
                    "ArrowUp" => at.set(now.saturating_sub(1)),
                    _ => return,
                }
                event.prevent_default();
                event.stop_propagation();
            },
            Field {
                style: "flex:0 1 320px;",
                "data-action-filter": "",
                placeholder: "Find an action or a key",
                value: showing.read().query.clone(),
                first: typing,
                oninput: move |text| {
                    showing.write().query = text;
                    at.set(0);
                },
                onenter: move |()| if let Some(run) = entered.clone() { ask.call(run) },
            }
            Tick { "data-action-bound-only": "", label: "With keys only", on: showing.read().bound_only,
                ontick: move |on| showing.write().bound_only = on,
            }
            Tick { "data-action-everything": "", label: "Scripting actions too", on: named,
                title: "Also the actions scripts and agents use (`session do`): reads, and ones that need more than a name",
                ontick: move |on| showing.write().everything = on,
            }
            div { class: "fts-al-spacer" }
            span { class: "fts-al-count", "{total}" }
        }
        div { class: "fts-al-rows",
            for (n, row) in shown.into_iter().take(MOST_ROWS).enumerate() {
                ActionLine { key: "{row.key()}", capturing: capturing() == Some(row.key()), lit: lit == Some(n), named, row, ask, on_capture: move |name| capturing.set(name) }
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

/// While it's there the keyboard is a key capture's: the window's keys stand
/// aside.
#[component]
fn HoldsKeyboard() -> Element {
    use_hook(|| std::rc::Rc::new(keyboard_focus::claim()));
    rsx! {}
}

/// One action's line: what it does, its keys, and its buttons; while
/// `capturing`, the next key pressed is bound to it.
#[component]
fn ActionLine(
    row: ActionRow,
    capturing: bool,
    lit: bool,
    /// Its name shown beside what it does: what a script calls it.
    named: bool,
    ask: EventHandler<Ask>,
    on_capture: EventHandler<Option<String>>,
) -> Element {
    let name = row.name.clone();
    let capture_key = row.key();
    let (runs, twice) = (Ask::run(&row), Ask::run(&row));
    let (bind_run, bind_said) = (row.run.clone(), (!args(&row.run).is_empty()).then(|| row.said.clone()));
    rsx! {
        div {
            class: if lit { "fts-al-row lit" } else { "fts-al-row" },
            "data-action": "{name}",
            div { class: "fts-al-name", title: "{row.key()}", ondoubleclick: move |_| ask.call(twice.clone()),
                span { class: "fts-al-said", "{row.said}" }
                if named { span { class: "fts-al-program", "{row.key()}" } }
            }
            div { class: "fts-al-keys",
                for shortcut in row.shortcuts.iter().cloned() {
                    // No key of its own: the same keys can be there twice, in two places.
                    ShortcutChip { shortcut, ask }
                }
                if capturing {
                    HoldsKeyboard {}
                    div {
                        class: "fts-al-capture",
                        "data-action-capture": "",
                        tabindex: "0",
                        onmounted: move |event| async move {
                            let _ = event.data().set_focus(true).await;
                        },
                        onfocusout: move |_| on_capture.call(None),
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
                                ask.call(Ask::bind_call(bind_run.clone(), bind_said.clone(), keys));
                                on_capture.call(None);
                            }
                        },
                        "Press keys… (Esc: cancel)"
                    }
                }
            }
            if !capturing {
                div { class: "fts-al-acts",
                    Button { bar: true, tone: Tone::Quiet, "data-action-add-keys": "{name}", title: "Bind keys to this",
                        onpress: move |()| on_capture.call(Some(capture_key.clone())),
                        "+ Keys"
                    }
                    Button { bar: true, "data-action-run": "{name}", title: "Run it now", onpress: move |()| ask.call(runs.clone()), "Run" }
                }
            }
        }
    }
}

/// Keys bound to an action: × takes them away; yours (a dot) can be reset
/// to the keymap files'.
#[component]
fn ShortcutChip(shortcut: Shortcut, ask: EventHandler<Ask>) -> Element {
    let (keys, context) = (shortcut.keys.clone(), shortcut.context.clone());
    let (reset_keys, reset_context) = (keys.clone(), context.clone());
    let said = key_words(&shortcut.keys);
    let class = if shortcut.yours { "fts-al-chip yours" } else { "fts-al-chip" };
    rsx! {
        span { class, "data-shortcut": "{shortcut.keys}",
            "{said}"
            if shortcut.yours {
                span { class: "fts-al-chip-x back", title: "Back to the keymap's", onclick: move |_| ask.call(Ask::Reset { keys: reset_keys.clone(), context: reset_context.clone() }), "↺" }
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
