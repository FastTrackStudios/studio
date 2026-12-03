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

/// Where the popup sits, px, from the bottom-right corner of the box it is
/// placed in (old Studio's `right:22px`, clear of the vertical scrollbar,
/// and 16 px over the bottom edge: `daw-view-kit/src/which_key.rs:71-78`).
/// Placement, not look: no theme token says where a popup goes.
pub const RIGHT: f32 = 22.0;
pub const BOTTOM: f32 = 16.0;
/// Old Studio's narrowest popup, px (`which_key.rs:79`).
pub const MIN_WIDTH: f32 = 240.0;

/// The popup: a card floating over the bottom-right corner of the box it
/// is placed in (that box is `position:relative`), taking no layout space,
/// so nothing under it moves when it shows. One column, the heading (keys
/// typed, then the group's name) in the accent over a rule, each row its
/// key in the accent and what it does, `+` before a group, dimmed when the
/// window doesn't do it. Old Studio's (`daw-view-kit/src/which_key.rs:43-102`),
/// in the window's look: `surface.raised`, `border`, `text`, `text.faint`,
/// `accent`, `size.body`, `radius.panel` and the spacing tokens. The shadow
/// is old Studio's own: the theme has no token for one.
#[component]
pub fn Panel(showing: Option<WhichKey>) -> Element {
    let look = theme::current::use_look();
    let (chrome, space) = (&look.chrome, look.spacing);
    let display = if showing.is_some() { "block" } else { "none" };
    let which = showing.unwrap_or_default();
    let heading = heading(&which);
    let (text, faint, accent) = (chrome.text.css(), chrome.text_faint.css(), chrome.accent.css());
    let rows: Vec<(String, String, String)> = which
        .entries
        .into_iter()
        .map(|entry| {
            let label = if entry.group { format!("+{}", entry.label) } else { entry.label };
            let ink = if entry.available { text.clone() } else { faint.clone() };
            (entry.key, label, ink)
        })
        .collect();
    // Old Studio's 12 px across and 6 px down, 2 px a row, 10 px from key to label.
    let across = space.pad + space.unit;
    let (down, row, apart) = (space.gap, space.unit / 2.0, space.gap + space.unit);
    let (surface, border, font, size, radius) = (chrome.surface_raised.css(), chrome.border.css(), &look.type_.ui, look.type_.body, look.radii.panel);
    rsx! {
        div {
            "data-testid": "which-key",
            style: "display:{display}; position:absolute; right:{RIGHT}px; bottom:{BOTTOM}px; z-index:50; \
                    min-width:{MIN_WIDTH}px; padding:{down}px 0; border-radius:{radius}px; \
                    border:1px solid {border}; background:{surface}; color:{text}; \
                    font-family:{font}, system-ui, sans-serif; font-size:{size}px; white-space:nowrap; pointer-events:none; \
                    box-shadow:0 6px 24px rgba(0,0,0,0.45);",
            div {
                style: "padding:{row}px {across}px {down}px; margin-bottom:{space.unit}px; \
                        border-bottom:1px solid {border}; color:{accent}; font-weight:600;",
                "{heading}"
            }
            for (key, label, ink) in rows.into_iter() {
                div {
                    key: "{key}",
                    style: "display:flex; gap:{apart}px; padding:{row}px {across}px;",
                    span { style: "min-width:26px; font-weight:600; color:{accent};", "{key}" }
                    span { style: "color:{ink};", "{label}" }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
