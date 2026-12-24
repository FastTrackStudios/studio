//! Studio's keybind files ([`crate::proto`]) as the `key-bindings`
//! contract's [`Profile`]: each `KeybindDef` a [`Binding`] (its keys in vim
//! notation, `<C-z>`, `g g`, read by [`Keys::parse`]; its context; the
//! action it runs, as the file names it), each which-key tree flattened
//! into the key sequences its leaves are at.
//!
//! A binding runs what its file says: a named action (`transport.play`),
//! or a Studio command (`command.play_stop`), with its arguments as
//! `name=value` after the name ([`said`], [`call_of`]). Mouse wheel
//! bindings have no place in the contract and are not read.

use action_call::Call;
use key_bindings::{Binding, Context, Keys, Label, Profile};

use crate::proto::{KeybindContext, KeybindDef, WhichKeyEntryDef, WhichKeyTreeDef};

/// The contract's context for a file's.
#[must_use]
pub fn context(ctx: &KeybindContext) -> Context {
    match ctx {
        KeybindContext::Global => Context::Global,
        KeybindContext::Main => Context::Main,
        KeybindContext::Midi => Context::Midi,
        KeybindContext::MidiInline => Context::MidiInline,
        KeybindContext::MediaExplorer => Context::MediaExplorer,
        KeybindContext::Custom(name) => Context::Custom(name.clone()),
    }
}

/// A call as a keymap file writes it: its name, then each argument as
/// `name=value` (`command.step_track by=-1 extend=true`). Only plain
/// values are said (true and false, numbers, words without spaces).
#[must_use]
pub fn said(call: &Call) -> String {
    use action_call::Value;
    let mut out = call.name.clone();
    for (name, value) in &call.args {
        let value = match value {
            Value::Bool(on) => on.to_string(),
            Value::Int(n) => n.to_string(),
            Value::Uint(n) => n.to_string(),
            Value::Float(x) => x.to_string(),
            Value::Text(text) => text.clone(),
            _ => continue,
        };
        out.push_str(&format!(" {name}={value}"));
    }
    out
}

/// The call a keymap file's action says ([`said`]): its name, and its
/// `name=value` arguments read as true or false, a whole number, a number,
/// else a word.
#[must_use]
pub fn call_of(action: &str) -> Call {
    use action_call::Value;
    let mut words = action.split_whitespace();
    let name = words.next().unwrap_or_default().to_owned();
    let args = words
        .filter_map(|word| word.split_once('='))
        .map(|(name, value)| {
            let value = match value {
                "true" => Value::Bool(true),
                "false" => Value::Bool(false),
                _ => match (value.parse::<u64>(), value.parse::<i64>(), value.parse::<f64>()) {
                    (Ok(n), _, _) => Value::Uint(n),
                    (_, Ok(n), _) => Value::Int(n),
                    (_, _, Ok(x)) => Value::Float(x),
                    _ => Value::Text(value.to_owned()),
                },
            };
            (name.to_owned(), value)
        })
        .collect();
    Call { name, args }
}

/// A profile named `name` from these definitions and trees, in file
/// order: a later binding of the same keys in the same context replaces
/// the earlier (later files win). Keys that don't read are skipped.
#[must_use]
pub fn profile(name: &str, bindings: &[KeybindDef], trees: &[WhichKeyTreeDef]) -> Profile {
    let mut profile = Profile {
        name: name.to_owned(),
        bindings: Vec::new(),
        labels: labels(trees),
    };
    let mut put = |binding: Binding| {
        profile
            .bindings
            .retain(|held| !(held.keys == binding.keys && held.context == binding.context));
        profile.bindings.push(binding);
    };
    for def in bindings {
        let Some(keys) = Keys::parse(&def.keys) else { continue };
        let context = def.context.as_ref().map_or(Context::Global, context);
        put(Binding {
            keys,
            run: call_of(&def.action),
            context,
            description: def.desc.clone(),
            release: def.release.as_deref().map(call_of),
        });
    }
    for (keys, action, label) in flatten(trees) {
        put(Binding {
            keys,
            context: Context::Global,
            run: call_of(&action),
            description: Some(label),
            release: None,
        });
    }
    profile
}

/// Every leaf of `trees` at the key sequence it's bound at (the prefix,
/// then each key down the branches), with its action and label.
#[must_use]
pub fn flatten(trees: &[WhichKeyTreeDef]) -> Vec<(Keys, String, String)> {
    fn walk(at: &Keys, entries: &[WhichKeyEntryDef], out: &mut Vec<(Keys, String, String)>) {
        for entry in entries {
            let Some(key) = Keys::parse(&entry.key) else { continue };
            let keys = Keys(at.0.iter().chain(&key.0).cloned().collect());
            match (&entry.children, &entry.action) {
                (Some(children), _) if !children.is_empty() => walk(&keys, children, out),
                (_, Some(action)) => out.push((keys, action.clone(), entry.label.clone())),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    for tree in trees {
        if let Some(prefix) = Keys::parse(&tree.prefix) {
            walk(&prefix, &tree.entries, &mut out);
        }
    }
    out
}

/// The labels of `trees`' prefixes and branches, for a which-key popup:
/// `z` → "Zoom".
#[must_use]
pub fn labels(trees: &[WhichKeyTreeDef]) -> Vec<Label> {
    fn walk(at: &Keys, entries: &[WhichKeyEntryDef], out: &mut Vec<Label>) {
        for entry in entries {
            let Some(key) = Keys::parse(&entry.key) else { continue };
            let keys = Keys(at.0.iter().chain(&key.0).cloned().collect());
            out.push(Label {
                keys: keys.clone(),
                label: entry.label.clone(),
            });
            if let Some(children) = &entry.children {
                walk(&keys, children, out);
            }
        }
    }
    let mut out = Vec::new();
    for tree in trees {
        if let Some(prefix) = Keys::parse(&tree.prefix) {
            out.push(Label {
                keys: prefix.clone(),
                label: tree.label.clone(),
            });
            walk(&prefix, &tree.entries, &mut out);
        }
    }
    out
}
