//! The Action List in a window: every action in the catalog with the keys
//! the window's keymap binds to it, and the mouse map by place, drawn from
//! the window's own (your changes on this device marked), each change run
//! as the `key_bindings.*` action it is, as this window's person: what
//! `session do key_bindings.bind …` runs too. Opened with `?`, the View
//! menu, or `session do command.toggle_action_list`.

use action_list::{ActionRow, Ask, Catalogued, MousePlace};
use dioxus::html::HasFileData;
use dioxus::prelude::*;
use key_bindings::KeyAction;

use crate::screen::Screen;

/// The Action List, on this window's keymap and mouse map.
#[component]
pub(crate) fn ActionListHere() -> Element {
    let screen: Screen = use_context();
    // Closing the floating list removes the focused button. Give the
    // next keystroke to the arrangement, even after previewing a file.
    let home = try_use_context::<components::WindowKeys>();
    use_drop(move || {
        if let Some(home) = home {
            home.0.call(());
        }
    });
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
        div { style: "display:flex;flex-direction:column;width:100%;height:100%;min-height:0",
            KeySet {}
            div { style: "flex:1;min-height:0", action_list::ActionList { rows, mouse, ask } }
        }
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

#[component]
fn KeySet() -> Element {
    let screen: Screen = use_context();
    let _ = (screen.keys_version)();
    let enabled = screen.your_changes().reaper.is_some();
    let mut previous = screen.previous_keys;
    let mut redo = use_signal(|| false);
    let mut field = use_signal(|| None::<std::rc::Rc<MountedData>>);
    // A native text input must give up focus before it leaves the tree.
    let home = try_use_context::<components::WindowKeys>();
    let blur = EventHandler::new(move |_: ()| {
        if let Some(home) = home {
            home.0.call(());
        }
        if let Some(input) = field.peek().clone() {
            spawn(async move {
                let _ = input.set_focus(false).await;
            });
        }
    });
    let mut path = use_signal(String::new);
    let mut notice = use_signal(String::new);
    let mut opened = use_signal(|| false);
    let mut preview = use_signal(factory_settings::reaper::Preview::default);
    let change = screen.clone();
    let switch = EventHandler::new(move |bindings: Option<key_bindings::ReaperKeys>| {
        blur.call(());
        let old = change.your_changes().reaper;
        if old != bindings {
            change.change_keys(KeyAction::SetReaperKeys {
                bindings: bindings.clone(),
            });
            if change.your_changes().reaper == bindings {
                previous.set(Some(old));
                redo.set(false);
            }
        }
        opened.set(false);
    });
    let read = EventHandler::new(move |file: String| {
        blur.call(());
        path.set(file.clone());
        preview.set(Default::default());
        let file = std::path::Path::new(file.trim());
        if !file.is_file()
            || !file.extension().is_some_and(|x| x.eq_ignore_ascii_case("ini"))
            || file.metadata().is_ok_and(|m| m.len() > 4_194_304)
        {
            notice.set("Choose a keyboard or mouse INI file up to 4 MB".into());
            return;
        }
        match std::fs::read_to_string(file) {
            Err(e) => notice.set(e.to_string()),
            Ok(text) => {
                let mut mine = screen
                    .platform
                    .keymaps
                    .as_deref()
                    .map(|p| factory_settings::keymaps::yours(p).0.profile("personal").bindings)
                    .unwrap_or_default();
                if let Some(p) = screen.your_changes().yours() {
                    mine.extend(p.bindings.iter().cloned());
                }
                let existing = screen.your_changes();
                let mut result = if text.contains("[MM_CTX_") {
                    let mut mouse = factory_settings::reaper_mouse::preview(&text, &screen.mouse_rows(), existing.mouse());
                    if let Some(old) = existing.reaper {
                        mouse.set.bindings = old.bindings;
                        mouse.set.wheel = old.wheel;
                    }
                    mouse
                } else {
                    let mut keys = factory_settings::reaper::preview(&text, screen.keymap().bound(), &mine);
                    if let Some(old) = existing.reaper {
                        keys.set.mouse = old.mouse;
                    }
                    keys
                };
                let count = if text.contains("[MM_CTX_") {
                    result.set.mouse.len()
                } else {
                    result.set.bindings.len() + result.set.wheel.len()
                };
                if count == 0 {
                    result.set = Default::default();
                }
                let conflicts = result.rows.iter().filter(|r| r.starts_with("Conflict")).count();
                let unmatched = result.rows.iter().filter(|r| r.starts_with("No match")).count();
                notice.set(format!(
                    "{count} to apply over REAPER · {conflicts} conflicts · {unmatched} unmatched · personal keys stay in place"
                ));
                preview.set(result);
            }
        }
    });
    let shown = preview();
    let ready = !shown.set.bindings.is_empty() || !shown.set.wheel.is_empty() || !shown.set.mouse.is_empty();
    rsx! {
        style {"
            .key-set {{background:#23252a;color:#e2e4eb;font:12px sans-serif;padding:6px;flex:none;}}
            .key-set button,.key-set input {{color:inherit;font:inherit;border:1px solid #49505b;border-radius:4px;background:#32363d;padding:5px 8px;}}
            .key-set button:hover {{background:#444b57}}
            .key-set button.on {{background:#245f9d;border-color:#4e9cf0}}
            .key-set button:disabled {{opacity:.45}}
        "}
        div { class: "key-set",
            div { style: "display:flex;align-items:center;gap:5px;flex-wrap:wrap;",
                span { "Key set" }
                button { class: if !enabled {"on"} else {""}, onclick: move |_| switch.call(None), "Session" }
                button { class: if enabled {"on"} else {""}, onclick: move |_| {
                    if !enabled { switch.call(Some(previous().flatten().unwrap_or_default())); }
                }, "REAPER" }
                button { onclick: move |_| opened.set(true), "Import REAPER keys…" }
                if let Some(old) = previous() {
                    button {
                        onclick: move |_| {
                            let next = !redo();
                            switch.call(old.clone());
                            redo.set(next);
                        },
                        if redo() { "Redo key set" } else { "Undo key set" }
                    }
                }
            }
            if opened() {
                div {
                    style: "padding-top:6px",
                    ondragover: move |e| e.prevent_default(),
                    ondrop: move |e| {
                        e.prevent_default();
                        e.stop_propagation();
                        if let Some(f) = e.files().first() { read.call(f.path().display().to_string()); }
                    },
                    div { style: "display:flex;gap:4px;",
                        input {
                            style: "flex:1;min-width:50px",
                            placeholder: "Drop reaper-kb.ini or reaper-mouse.ini, or enter a path",
                            value: "{path}",
                            onmounted: move |e| field.set(Some(e.data())),
                            onkeyup: move |e| e.stop_propagation(),
                            onkeydown: move |e| {
                                e.stop_propagation();
                                match e.key() {
                                    Key::Named(NamedKey::Enter) => read.call(path()),
                                    Key::Named(NamedKey::Escape) => { blur.call(()); opened.set(false); }
                                    _ => {}
                                }
                            },
                            oninput: move |e| {
                                path.set(e.value());
                                preview.set(Default::default());
                                notice.set(String::new());
                            }
                        }
                        button { onclick: move |_| read.call(path()), "Preview" }
                        button { disabled: !ready, onclick: move |_| switch.call(Some(shown.set.clone())), "Apply" }
                        button { onclick: move |_| { blur.call(()); opened.set(false); }, "Cancel" }
                    }
                    div { style: "padding:5px 0", "{notice}" }
                    div { style: "max-height:190px;overflow:auto;line-height:19px",
                        for row in shown.rows {
                            div { style: if row.starts_with("Conflict") {"color:#ffca78"} else if row.starts_with("No match") {"color:#afb4bf"} else {"color:#a4cdfa"}, "{row}" }
                        }
                    }
                }
            }
        }
    }
}
