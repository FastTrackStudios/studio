//! The which-key popup: after the first key of a sequence (`z`, "Zoom"),
//! what can follow it and what each does, from the key profile's own
//! labels. Ported from old Studio's `daw-view-kit/src/which_key.rs`
//! (6985ad98f).
//!
//! [`WhichKey::of`] is what to show, worked out from the bindings
//! (`KeyBindings::continuations`); [`Panel`] draws it. A binding the
//! window can't do yet is still listed, dimmed, so the group reads as the
//! profile has it. Inline styles only, and one DOM shape whether showing
//! or not (an absent popup is `display:none`, not an absent element: Blitz
//! walks a stale path through nodes that come and go).

use dioxus::prelude::*;
use key_bindings::{Binding, Context, KeyBindings, Keys, Next};

/// What the popup shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WhichKey {
    /// The group's name: "Zoom" (empty when the profile names none).
    pub title: String,
    /// The keys typed so far: "z".
    pub typed: String,
    pub entries: Vec<Entry>,
}

/// One row: a key and what it does.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub key: String,
    pub label: String,
    /// It opens a further group rather than doing something.
    pub group: bool,
    /// The window does what it's bound to.
    pub available: bool,
}

impl WhichKey {
    /// What can follow `typed` in `context`; `None` when nothing is typed
    /// or nothing follows. `available` says whether the window does what a
    /// binding runs.
    pub fn of(bindings: &KeyBindings, context: &Context, typed: &Keys, available: impl Fn(&Binding) -> bool) -> Option<WhichKey> {
        if typed.0.is_empty() {
            return None;
        }
        let entries: Vec<Entry> = bindings
            .continuations(context, typed)
            .into_iter()
            .map(|next| {
                let key = Keys(vec![next.chord]).to_string();
                match next.next {
                    Next::Group => Entry { key, label: next.label.unwrap_or_default().to_owned(), group: true, available: true },
                    Next::Binding(binding) => Entry {
                        key,
                        label: next.label.map_or_else(|| binding.run.name.clone(), str::to_owned),
                        group: false,
                        available: available(binding),
                    },
                }
            })
            .collect();
        (!entries.is_empty()).then(|| WhichKey { title: bindings.label(typed).unwrap_or_default().to_owned(), typed: typed.to_string(), entries })
    }
}

/// The popup's heading: the keys typed, then the group's name.
pub fn heading(which: &WhichKey) -> String {
    if which.title.is_empty() { which.typed.clone() } else { format!("{}  {}", which.typed, which.title) }
}

/// The popup, in the window's flow where it's placed (the key line's place).
#[component]
pub fn Panel(showing: Option<WhichKey>) -> Element {
    let display = if showing.is_some() { "block" } else { "none" };
    let which = showing.unwrap_or_default();
    let heading = heading(&which);
    let rows: Vec<(String, String, &'static str)> = which
        .entries
        .into_iter()
        .map(|entry| {
            let label = if entry.group { format!("+{}", entry.label) } else { entry.label };
            let ink = if entry.available { "#e4e4e7" } else { "#71717a" };
            (entry.key, label, ink)
        })
        .collect();
    rsx! {
        div {
            "data-testid": "which-key",
            style: "display:{display}; flex:0 0 auto; padding:4px 0; border-top:1px solid #2b2b31; background:#18181b; \
                    color:#e4e4e7; font-size:12px;",
            div {
                style: "padding:2px 12px 4px; color:#a78bfa; font-weight:600; font-family:ui-monospace, monospace;",
                "{heading}"
            }
            div {
                style: "display:flex; flex-wrap:wrap; padding:0 6px;",
                for (key, label, ink) in rows.into_iter() {
                    div {
                        key: "{key}",
                        style: "display:flex; gap:8px; padding:1px 6px; min-width:200px;",
                        span { style: "min-width:26px; font-weight:600; color:#a78bfa; font-family:ui-monospace, monospace;", "{key}" }
                        span { style: "color:{ink};", "{label}" }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
