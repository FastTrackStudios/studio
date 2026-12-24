//! The Action List as plain values: every action with the keys bound to
//! it, filtered as typed; the mouse map by place; and what a gesture on it
//! asks for ([`Ask`]), which the window runs as `key_bindings.*` actions.

use action_call::Call;
use key_bindings::{Binding, Chord, Context, Keys, Modifiers, MouseBinding};

/// One action of the catalog, with the keys that run it.
#[derive(Debug, Clone, PartialEq)]
pub struct ActionRow {
    /// `contract.op`.
    pub name: String,
    /// Whether it's one a person binds to keys: it needs nothing more
    /// than its name (or a binding gives what it needs). The rest are for
    /// scripts and agents (`session do`), listed only when asked.
    pub bindable: bool,
    /// `reads`, `changes` or `destroys`.
    pub effect: String,
    pub shortcuts: Vec<Shortcut>,
}

/// Keys bound to an action: in a context, with the arguments the binding
/// gives it (`slot=2`), and whether it's your change or the keymap files'.
#[derive(Debug, Clone, PartialEq)]
pub struct Shortcut {
    pub keys: Keys,
    pub context: Context,
    pub args: String,
    pub yours: bool,
}

/// A catalog entry as the list takes it: its name and effect.
#[derive(Debug, Clone, PartialEq)]
pub struct Catalogued {
    pub name: String,
    pub effect: String,
    /// One a person binds to keys ([`ActionRow::bindable`]).
    pub bindable: bool,
}

/// Every action in `catalog`, in its order, with the bindings in `keymap`
/// that run it; a binding in `yours` (your changes) is marked yours.
#[must_use]
pub fn rows(catalog: &[Catalogued], keymap: &[Binding], yours: &[Binding]) -> Vec<ActionRow> {
    catalog
        .iter()
        .map(|entry| ActionRow {
            name: entry.name.clone(),
            bindable: entry.bindable,
            effect: entry.effect.clone(),
            shortcuts: keymap
                .iter()
                .filter(|binding| binding.run.name == entry.name)
                .map(|binding| shortcut(binding, yours))
                .collect(),
        })
        .collect()
}

/// `binding` as a shortcut on its action's row.
fn shortcut(binding: &Binding, yours: &[Binding]) -> Shortcut {
    Shortcut {
        keys: binding.keys.clone(),
        context: binding.context.clone(),
        args: args(&binding.run),
        yours: yours
            .iter()
            .any(|mine| mine.keys == binding.keys && mine.context == binding.context),
    }
}

/// A call's arguments as a keymap file writes them: `by=-1 extend=true`.
#[must_use]
pub fn args(call: &Call) -> String {
    let value = serde_json::to_value(call).unwrap_or_default();
    let Some(fields) = value.as_object() else { return String::new() };
    fields
        .iter()
        .filter(|(name, _)| *name != "action")
        .map(|(name, value)| match value {
            serde_json::Value::String(text) => format!("{name}={text}"),
            other => format!("{name}={other}"),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Which rows the list shows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Showing {
    /// Words typed: every one in the name or the keys.
    pub query: String,
    /// Only actions with keys bound.
    pub bound_only: bool,
    /// Every action, the ones for scripts and agents too; else only the
    /// bindable ones and those with keys.
    pub everything: bool,
}

/// The rows `showing` asks for, in order: each typed word (any case) in
/// the row's name or one of its keys.
#[must_use]
pub fn filtered<'a>(rows: &'a [ActionRow], showing: &Showing) -> Vec<&'a ActionRow> {
    let words: Vec<String> = showing.query.split_whitespace().map(str::to_lowercase).collect();
    rows.iter()
        .filter(|row| showing.everything || row.bindable || !row.shortcuts.is_empty())
        .filter(|row| !showing.bound_only || !row.shortcuts.is_empty())
        .filter(|row| {
            let said = format!(
                "{} {}",
                row.name,
                row.shortcuts
                    .iter()
                    .map(|shortcut| shortcut.keys.to_string())
                    .collect::<Vec<_>>()
                    .join(" ")
            )
            .to_lowercase();
            words.iter().all(|word| said.contains(word.as_str()))
        })
        .collect()
}

/// The keys a key press makes, as the keymap writes them; none for a
/// modifier alone.
#[must_use]
pub fn pressed(key: &str, held: Modifiers) -> Option<Keys> {
    Chord::from_key(key, held).map(|chord| Keys(vec![chord]))
}

/// The modifier keys a mouse binding can hold, every combination, none first.
pub const HELD: [Modifiers; 8] = {
    const fn held(ctrl: bool, shift: bool, alt: bool) -> Modifiers {
        Modifiers {
            ctrl,
            alt,
            shift,
            meta: false,
        }
    }
    [
        held(false, false, false),
        held(false, true, false),
        held(true, false, false),
        held(false, false, true),
        held(true, true, false),
        held(true, false, true),
        held(false, true, true),
        held(true, true, true),
    ]
};

/// Keys held, in words: `Ctrl+Shift`, or `No keys`.
#[must_use]
pub fn held_words(held: Modifiers) -> String {
    let words: Vec<&str> = [(held.ctrl || held.meta, "Ctrl"), (held.shift, "Shift"), (held.alt, "Alt")]
        .into_iter()
        .filter(|(on, _)| *on)
        .map(|(_, word)| word)
        .collect();
    if words.is_empty() { "No keys".to_owned() } else { words.join("+") }
}

/// One place of the mouse map: what a drag from it can do, and what it
/// does with each combination of keys held.
#[derive(Debug, Clone, PartialEq)]
pub struct MousePlace {
    pub place: String,
    pub offers: Vec<String>,
    /// Every combination in [`HELD`]'s order: what it does (none: nothing),
    /// and whether that's your change.
    pub held: Vec<(Modifiers, Option<String>, bool)>,
}

/// The mouse map by place: `places` (each with what it offers), what's
/// bound (`bound`), and your changes (`yours`).
#[must_use]
pub fn mouse_places(places: &[(String, Vec<String>)], bound: &[MouseBinding], yours: &[MouseBinding]) -> Vec<MousePlace> {
    places
        .iter()
        .map(|(place, offers)| MousePlace {
            place: place.clone(),
            offers: offers.clone(),
            held: HELD
                .iter()
                .map(|held| {
                    let does = bound
                        .iter()
                        .find(|binding| binding.place == *place && binding.held == *held)
                        .map(|binding| binding.does.clone());
                    let mine = yours.iter().any(|binding| binding.place == *place && binding.held == *held);
                    (*held, does, mine)
                })
                .collect(),
        })
        .collect()
}

/// A place or behaviour's name in words: `item_edge` is "Item edge",
/// `drag.move_item` is "Move item".
#[must_use]
pub fn words(name: &str) -> String {
    let last = name.rsplit('.').next().unwrap_or(name).replace('_', " ");
    let mut chars = last.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// What a gesture on the list asks for: each the `key_bindings.*` action
/// of the same name, or an action run.
#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    /// Run the action, as its keys would.
    Run {
        name: String,
    },
    Bind {
        binding: Binding,
    },
    Unbind {
        keys: Keys,
        context: Context,
    },
    Reset {
        keys: Keys,
        context: Context,
    },
    BindMouse {
        binding: MouseBinding,
    },
    UnbindMouse {
        place: String,
        held: Modifiers,
    },
    ResetMouse {
        place: String,
        held: Modifiers,
    },
    /// Every change of yours undone, keys and mouse.
    ResetAll,
}

impl Ask {
    /// The keys `keys` bound to `name` in every context, as your change.
    #[must_use]
    pub fn bind(name: &str, keys: Keys) -> Ask {
        Ask::Bind {
            binding: Binding {
                keys,
                context: Context::Global,
                run: Call::new(name),
                description: None,
                release: None,
            },
        }
    }
}
