//! The plug-in's own bindings, provided to its editor: its keymap and mouse
//! map (`plugin_input`), with the changes kept in its settings folder, as a
//! context every control and screen below reads (`fts_audio_ui::gesture`
//! does).

use action_list::{ActionList, ActionRow, Ask, Catalogued, MousePlace};
use dioxus::prelude::*;
use key_bindings::{Binding, KeyAction};
use plugin_input::{Offered, PluginInput, SharedInput, saved};

/// The plug-in's bindings for everything below: those already provided
/// above, else `offered()` with the changes kept for it. Called once at an
/// editor's root; a root that ships its own actions (the EQ's) calls it
/// before the shared chrome, which then finds them.
pub fn use_plugin_input(offered: impl FnOnce() -> Offered) -> SharedInput {
    let above = try_use_context::<SharedInput>();
    use_hook(move || match above {
        Some(input) => input,
        None => provide_context(load(offered())),
    })
}

/// `offered` with the changes kept for it. A file that can't be read is
/// the factory's bindings, and says so once.
fn load(offered: Offered) -> SharedInput {
    let (changes, unread) = saved::load(&offered.plugin);
    if let Some(error) = unread {
        tracing::warn!(plugin = %offered.plugin, %error, "plug-in bindings unread: using the factory's");
    }
    SharedInput::new(PluginInput::new(offered, changes))
}

/// What every FTS plug-in editor's keys start from: its bindings provided
/// (`plugin`'s factory's, unless its editor provided its own above), `?`
/// (`editor.show_bindings`, rebindable) showing its action list over it,
/// and the focus taken once mounted (Blitz sends a key to the focused node,
/// else to the document root, above anything rendered: with nothing
/// focused every key was lost). Wraps an editor's whole face.
#[component]
pub fn PluginKeys(plugin: String, children: Element) -> Element {
    let input = use_plugin_input(move || Offered::new(plugin));
    let mut shown = use_signal(|| false);
    // `autofocus` set as a change after the first render: Blitz focuses on
    // the attribute's mutation, not on an element born with it.
    let mut mounted = use_signal(|| false);
    use_effect(move || mounted.set(true));
    let keys = input.clone();
    rsx! {
        div {
            "data-plugin-keys": "",
            tabindex: "0",
            autofocus: "{mounted()}",
            style: "position:relative; width:100%; height:100%; outline:none;",
            onkeydown: move |evt: KeyboardEvent| {
                let held = evt.modifiers();
                let held = key_bindings::Modifiers { ctrl: held.ctrl(), alt: held.alt(), shift: held.shift(), meta: held.meta() };
                // Only the editor's own (`?`): every other key is its
                // controls' or the host's.
                if let plugin_input::KeyDown::Run(call) = keys.key_down(&key_bindings::Context::Global, &evt.key().to_string(), held)
                    && call.name == plugin_input::SHOW_BINDINGS
                {
                    let plugin = keys.read().plugin().to_owned();
                    plugin_input::traced(&plugin, &call.name, plugin_input::Source::Key, || shown.toggle());
                    evt.prevent_default();
                    evt.stop_propagation();
                }
            },
            onkeyup: move |evt: KeyboardEvent| {
                let _ = input.key_up(&evt.key().to_string());
            },
            {children}
            if shown() {
                InputList { on_close: move |_| shown.set(false) }
            }
        }
    }
}

/// The editor's action list: every action of the plug-in with its keys,
/// and its mouse map by place, seen and changed from inside the editor
/// (the `action-list` crate's view, over the plug-in's bindings). Every
/// change is the contract's action, applied and kept in the plug-in's
/// settings file; a refused one says why.
#[component]
pub fn InputList(on_close: EventHandler<()>) -> Element {
    let input = use_context::<SharedInput>();
    // Bumped at each change: the bindings aren't reactive, the list is.
    let mut changed = use_signal(|| 0_u64);
    let mut refused = use_signal(|| Option::<String>::None);
    // Read only to redraw at each change (its value says nothing).
    let _ = changed();
    let (rows, mouse) = listed(&input.read());
    let ask = move |asked: Ask| {
        // Run: the action itself, as its key runs it, in the editor. Its
        // list shown or hidden is the list's own close.
        if let Ask::Run { name } = &asked {
            if name == plugin_input::SHOW_BINDINGS {
                on_close.call(());
                return;
            }
            match input.run(name, plugin_input::Source::List) {
                Ok(()) => refused.set(None),
                Err(why) => refused.set(Some(why.to_string())),
            }
            return;
        }
        let Some(action) = key_action(&input.read(), asked) else { return };
        match input.change(&action) {
            Ok(()) => refused.set(None),
            Err(error) => refused.set(Some(error.to_string())),
        }
        changed += 1;
    };
    rsx! {
        div {
            style: "{LIST_STYLE}",
            "data-plugin-input-list": "",
            // Typing in the filter, or keys pressed to bind, are the list's:
            // they don't reach the editor's keymap below.
            onkeydown: move |evt: KeyboardEvent| evt.stop_propagation(),
            onkeyup: move |evt: KeyboardEvent| evt.stop_propagation(),
            div { style: "display:flex; align-items:center; gap:8px; padding:4px 10px; background:#111215; color:#8b9099; font-size:12px;",
                span { style: "flex:1 1 auto;",
                    if let Some(why) = refused() { "{why}" } else { "Keys and mouse: this plug-in's own" }
                }
                div { style: "cursor:pointer; padding:2px 8px; border-radius:6px; background:#26282e; color:#e5e7eb;", onclick: move |_| on_close.call(()), "Close" }
            }
            div { style: "flex:1 1 0; min-height:0;", ActionList { rows, mouse, ask } }
        }
    }
}

const LIST_STYLE: &str = "position:absolute; inset:24px; z-index:50; display:flex; flex-direction:column; \
                          border:1px solid #2a2c31; border-radius:8px; overflow:hidden; background:#18191c;";

/// The list's rows from the plug-in's bindings: its actions with their
/// keys, its places with what each combination of keys held does.
fn listed(input: &PluginInput) -> (Vec<ActionRow>, Vec<MousePlace>) {
    let catalog: Vec<Catalogued> = input
        .offered()
        .actions
        .iter()
        .map(|action| Catalogued {
            name: action.name.into(),
            effect: "changes".into(),
            bindable: true,
        })
        .collect();
    let rows = action_list::rows(&catalog, input.keys(), input.yours());
    let mouse = action_list::mouse_places(&input.offered().places, input.mouse(), input.changes().mouse());
    (rows, mouse)
}

/// What a gesture on the list asks for, as the contract's action: keys
/// bound to an action go to its context (a focused control's are
/// `control`). A run is no change to the bindings: none (the list runs it
/// through [`plugin_input::SharedInput::run`]).
fn key_action(input: &PluginInput, asked: Ask) -> Option<KeyAction> {
    Some(match asked {
        Ask::Run { .. } | Ask::RunCall { .. } => return None,
        Ask::Bind { binding } => {
            let context = input.context_of(&binding.run.name);
            KeyAction::Bind {
                binding: Binding { context, ..binding },
            }
        }
        Ask::Unbind { keys, context } => KeyAction::Unbind { keys, context },
        Ask::Reset { keys, context } => KeyAction::Reset { keys, context },
        Ask::BindMouse { binding } => KeyAction::BindMouse { binding },
        Ask::UnbindMouse { place, held } => KeyAction::UnbindMouse { place, held },
        Ask::ResetMouse { place, held } => KeyAction::ResetMouse { place, held },
        Ask::ResetAll => KeyAction::ResetAll,
    })
}

#[cfg(test)]
mod tests {
    use action_list::Ask;
    use key_bindings::{Context, KeyAction, Keys};
    use plugin_input::{Offered, PluginInput, controls};

    use super::{key_action, listed};

    #[test]
    fn keys_bound_from_the_list_go_to_the_actions_context_and_a_run_is_not_the_lists() {
        let input = PluginInput::factory(Offered::new("Test"));
        let keys = Keys::parse("x").expect("keys");
        let Some(KeyAction::Bind { binding }) = key_action(&input, Ask::bind("control.reset", keys.clone())) else {
            panic!("a bind")
        };
        assert_eq!(binding.context, controls::context());
        let Some(KeyAction::Bind { binding }) = key_action(&input, Ask::bind(plugin_input::SHOW_BINDINGS, keys)) else {
            panic!("a bind")
        };
        assert_eq!(binding.context, Context::Global);
        assert_eq!(
            key_action(
                &input,
                Ask::Run {
                    name: "control.reset".into()
                }
            ),
            None
        );
    }

    #[test]
    fn the_list_draws_the_plugins_actions_and_places() {
        use dioxus::prelude::*;

        #[component]
        fn Editor() -> Element {
            use_context_provider(|| plugin_input::SharedInput::new(PluginInput::factory(Offered::new("Test"))));
            rsx! { super::InputList { on_close: |_| {} } }
        }
        let mut dom = VirtualDom::new(Editor);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("data-plugin-input-list"), "{html}");
        assert!(html.contains("editor.show_bindings"), "the actions are listed");
        assert!(html.contains("control.reset"), "the controls' actions are listed");
    }

    /// Every FTS editor's keys: its bindings provided under its name, its
    /// face inside, the list not shown until `?`.
    #[test]
    fn plugin_keys_provides_the_plugins_bindings_around_its_face() {
        use dioxus::prelude::*;

        #[component]
        fn Face() -> Element {
            let input = use_context::<plugin_input::SharedInput>();
            let plugin = input.read().plugin().to_owned();
            rsx! { div { "data-face": "{plugin}" } }
        }
        #[component]
        fn Editor() -> Element {
            rsx! { super::PluginKeys { plugin: "FTS Delay".to_owned(), Face {} } }
        }
        let mut dom = VirtualDom::new(Editor);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("data-plugin-keys"), "{html}");
        assert!(
            html.contains("data-face=\"FTS Delay\""),
            "the face reads the plug-in's bindings: {html}"
        );
        assert!(!html.contains("data-plugin-input-list"), "the list waits for `?`");
        let input = plugin_input::PluginInput::factory(plugin_input::Offered::new("FTS Delay"));
        assert!(
            input.keys().iter().any(|binding| binding.run.name == plugin_input::SHOW_BINDINGS),
            "`?` is bound"
        );
    }

    #[test]
    fn the_list_shows_every_action_with_its_keys_and_every_place() {
        let input = PluginInput::factory(Offered::new("Test"));
        let (rows, mouse) = listed(&input);
        let reset = rows.iter().find(|row| row.name == "control.reset").expect("listed");
        assert_eq!(reset.shortcuts.len(), 16, "Delete and Backspace, every combination of keys held");
        assert!(
            rows.iter()
                .any(|row| row.name == plugin_input::SHOW_BINDINGS && row.shortcuts.len() == 1)
        );
        let knob = mouse.iter().find(|place| place.place == "control.knob").expect("listed");
        assert!(knob.held.iter().all(|(_, does, yours)| does.is_some() && !yours));
    }
}
