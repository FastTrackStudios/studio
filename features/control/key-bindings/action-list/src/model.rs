//! The Action List as plain values: every action with the keys bound to
//! it, filtered as typed; the mouse map by place; and what a gesture on it
//! asks for ([`Ask`]), which the window runs as `key_bindings.*` actions.

use action_call::Call;
use key_bindings::{Binding, Chord, Context, Keys, Modifiers, MouseBinding};

/// One line of the list: an action, or one of the ways its keys run it
/// (`nudge_items` earlier, later, by a sample), with the keys that do.
#[derive(Debug, Clone, PartialEq)]
pub struct ActionRow {
    /// `contract.op`.
    pub name: String,
    /// What it does, in words: its binding's own, else its name's.
    pub said: String,
    /// What running it, or binding more keys to it, runs.
    pub run: Call,
    /// Whether it's one a person binds to keys: it needs nothing more
    /// than its name (or a binding gives what it needs). The rest are for
    /// scripts and agents (`session do`), listed only when asked.
    pub bindable: bool,
    /// `reads`, `changes` or `destroys`.
    pub effect: String,
    pub shortcuts: Vec<Shortcut>,
}

impl ActionRow {
    /// Told from every other row: the name, and the arguments it runs with.
    #[must_use]
    pub fn key(&self) -> String {
        let args = args(&self.run);
        if args.is_empty() {
            self.name.clone()
        } else {
            format!("{} {args}", self.name)
        }
    }
}

/// Keys bound to a row, in a context, and whether it's your change or the
/// keymap files'.
#[derive(Debug, Clone, PartialEq)]
pub struct Shortcut {
    pub keys: Keys,
    pub context: Context,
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

/// Every action in `catalog`, by what it does, with the bindings in
/// `keymap` that run it: one row for each way they do. A binding in
/// `yours` (your changes) is marked yours.
#[must_use]
pub fn rows(catalog: &[Catalogued], keymap: &[Binding], yours: &[Binding]) -> Vec<ActionRow> {
    let mut rows: Vec<ActionRow> = catalog.iter().flat_map(|entry| ways(entry, keymap, yours)).collect();
    rows.sort_by_cached_key(|row| row.said.to_lowercase());
    rows
}

/// The rows of one action: one for each call its bindings make, or the
/// action itself when no key runs it.
fn ways(entry: &Catalogued, keymap: &[Binding], yours: &[Binding]) -> Vec<ActionRow> {
    let mut rows = Vec::<ActionRow>::new();
    for binding in keymap.iter().filter(|binding| binding.run.name == entry.name) {
        let words = binding.description.as_deref().filter(|words| !words.is_empty());
        let row = match rows.iter().position(|row| row.run == binding.run) {
            Some(n) => &mut rows[n],
            None => {
                rows.push(row(entry, binding.run.clone(), words));
                rows.last_mut().expect("just added")
            }
        };
        row.shortcuts.push(shortcut(binding, yours));
    }
    if rows.is_empty() {
        rows.push(row(entry, Call::new(entry.name.clone()), None));
    }
    rows
}

fn row(entry: &Catalogued, run: Call, words: Option<&str>) -> ActionRow {
    let said = words.map_or_else(
        || {
            let args = args(&run);
            if args.is_empty() {
                action_words(&entry.name)
            } else {
                format!("{} ({args})", action_words(&entry.name))
            }
        },
        str::to_owned,
    );
    ActionRow {
        name: entry.name.clone(),
        said,
        run,
        bindable: entry.bindable,
        effect: entry.effect.clone(),
        shortcuts: Vec::new(),
    }
}

/// An action's name in words: `command.toggle_mixer` is "Toggle mixer",
/// and one that isn't a window's command says whose it is ("Transport:
/// play").
#[must_use]
pub fn action_words(name: &str) -> String {
    match name.split_once('.') {
        Some(("command", op)) => words(op),
        Some((contract, op)) => format!("{}: {}", words(contract), op.replace('_', " ")),
        None => words(name),
    }
}

/// `binding` as a shortcut on its action's row.
fn shortcut(binding: &Binding, yours: &[Binding]) -> Shortcut {
    Shortcut {
        keys: binding.keys.clone(),
        context: binding.context.clone(),
        yours: yours
            .iter()
            .any(|mine| mine.keys == binding.keys && mine.context == binding.context),
    }
}

/// Keys as a person says them: `Ctrl+Alt+H`, and one after another `Z Z`.
#[must_use]
pub fn key_words(keys: &Keys) -> String {
    keys.0.iter().map(chord_words).collect::<Vec<_>>().join(" ")
}

fn chord_words(chord: &Chord) -> String {
    let mut held = chord.modifiers;
    let mut letters = chord.key.chars();
    let key = match (letters.next(), letters.next()) {
        // A capital is its letter with Shift held.
        (Some(one), None) => {
            held.shift |= one.is_uppercase();
            one.to_uppercase().collect()
        }
        _ => match chord.key.as_str() {
            "minus" => "-".to_owned(),
            "plus" => "+".to_owned(),
            "escape" => "Esc".to_owned(),
            "pageup" => "Page Up".to_owned(),
            "pagedown" => "Page Down".to_owned(),
            other => words(other),
        },
    };
    if held == Modifiers::default() {
        key
    } else {
        format!("{}+{key}", held_words(held))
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

/// The rows `showing` asks for: each typed word (any case) in what the row
/// does, its name or its keys, as said or as a keymap file writes them.
/// The ones that begin with what's typed come first.
#[must_use]
pub fn filtered<'a>(rows: &'a [ActionRow], showing: &Showing) -> Vec<&'a ActionRow> {
    let query = showing.query.trim().to_lowercase();
    let typed: Vec<&str> = query.split_whitespace().collect();
    let mut shown: Vec<&ActionRow> = rows
        .iter()
        .filter(|row| showing.everything || row.bindable || !row.shortcuts.is_empty())
        .filter(|row| !showing.bound_only || !row.shortcuts.is_empty())
        .filter(|row| {
            let text = searched(row);
            typed.iter().all(|word| text.contains(word))
        })
        .collect();
    if !query.is_empty() {
        shown.sort_by_cached_key(|row| nearness(&row.said.to_lowercase(), &query));
    }
    shown
}

/// Everything a row is found by.
fn searched(row: &ActionRow) -> String {
    let mut text = format!("{} {}", row.said, row.name);
    for shortcut in &row.shortcuts {
        text.push(' ');
        text.push_str(&key_words(&shortcut.keys));
        text.push(' ');
        text.push_str(&shortcut.keys.to_string());
    }
    text.to_lowercase()
}

/// How near `said` is to what's typed: 0 begins with it, 1 has a word that
/// does, 2 holds it somewhere.
fn nearness(said: &str, query: &str) -> u8 {
    if said.starts_with(query) {
        0
    } else if said.split_whitespace().any(|word| word.starts_with(query)) {
        1
    } else {
        2
    }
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
    /// Run it with what one of its bindings gives it.
    RunCall {
        run: Call,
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
        Ask::bind_call(Call::new(name), None, keys)
    }

    /// The keys `keys` bound to `run`, said as `said`.
    #[must_use]
    pub fn bind_call(run: Call, said: Option<String>, keys: Keys) -> Ask {
        Ask::Bind {
            binding: Binding {
                keys,
                context: Context::Global,
                run,
                description: said,
                release: None,
            },
        }
    }

    /// `row` run, as its keys would.
    #[must_use]
    pub fn run(row: &ActionRow) -> Ask {
        if args(&row.run).is_empty() {
            Ask::Run { name: row.name.clone() }
        } else {
            Ask::RunCall { run: row.run.clone() }
        }
    }
}
