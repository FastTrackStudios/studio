//! The bar over the arrangement: the session-mode switcher (`ModeDropdown`)
//! and the caller's actions (`TopToolbar`), each button the look's
//! `toolbar.button` page.
//!
//! `daw-ui` doesn't know what a "session mode" is (`session::modes::Mode`
//! lives in the session, which depends on the views, not the other way),
//! so `ModeDropdown` takes a plain `Vec<ModeOption>` the caller builds, and
//! the caller owns which mode is on. (Old daw-ui's `LeftToolbar` and
//! `ModeIndicator`, a rail and a badge of the same modes, had no user here
//! and did not move to pages.)

use ::theme::current::use_look;
use ::theme::look::{Color, Look};
use ::theme::pages::Values;

use crate::prelude::*;
use timeline_lanes::painted::{self, picture};

/// One mode a `ModeDropdown` can show, entirely owned by the caller.
#[derive(Clone, PartialEq)]
pub struct ModeOption {
    /// Stable id (`session::modes::Mode::slug()`, e.g. `"organize"`).
    pub slug: String,
    pub label: String,
    /// A single glyph (plain text).
    pub glyph: String,
}

/// One button in a `TopToolbar`/`RightToolbar` action list.
#[derive(Clone, PartialEq)]
pub struct ToolbarAction {
    /// Stable id, owned: a per-time-signature button (`"timesig-4-4"`) is
    /// built at runtime from data.
    pub id: String,
    pub label: String,
    pub glyph: String,
    pub active: bool,
    /// The button's own colour (REAPER's section-marker colours for the
    /// Organize toolbar's section and marker buttons), CSS `#rrggbb`;
    /// `None` for an ordinary button.
    pub color: Option<String>,
    /// Receives the raw click so a caller can branch on modifiers.
    pub on_click: EventHandler<MouseEvent>,
}

/// The height of a tool bar button.
const BUTTON_H: f32 = 22.0;

/// A button's width for its text: about 6.4 px a character at the page's
/// 10 px, and room either side.
fn button_width(text: &str) -> f32 {
    (text.chars().count() as f32 * 6.4 + 18.0).max(BUTTON_H)
}

/// A button's fields for `toolbar.button`.
fn button_values(label: &str, on: bool, hover: bool, tint: Option<Color>) -> Values {
    Values::new()
        .text("button.label", label)
        .flag("button.on", on)
        .flag("button.hover", hover)
        .flag("button.enabled", true)
        .flag("button.has_tint", tint.is_some())
        .color("button.tint", tint.unwrap_or(Color::rgb(0, 0, 0)))
}

/// One button, drawn by the pack.
#[component]
fn ToolbarButton(
    id: String,
    label: String,
    #[props(default)] on: bool,
    #[props(default)] tint: Option<String>,
    onclick: EventHandler<MouseEvent>,
) -> Element {
    let look = use_look();
    let mut hover = use_signal(|| false);
    let width = button_width(&label);
    let tint = tint.as_deref().and_then(Color::hex);
    let drawn = painted::draw(
        &look,
        "toolbar.button",
        (width, BUTTON_H),
        &button_values(&label, on, hover(), tint),
        &format!("tb-{id}"),
    );
    rsx! {
        div {
            "data-toolbar": "{id}",
            title: "{label}",
            style: "position:relative; flex:0 0 auto; width:{width}px; height:{BUTTON_H}px; cursor:pointer;",
            onmouseenter: move |_| hover.set(true),
            onmouseleave: move |_| hover.set(false),
            onclick: move |evt| onclick.call(evt),
            {picture(&drawn, 0.0, 0.0)}
        }
    }
}

/// The text a button shows: its glyph and its label.
fn shown(glyph: &str, label: &str) -> String {
    match (glyph.is_empty(), label.is_empty()) {
        (true, _) => label.to_owned(),
        (false, true) => glyph.to_owned(),
        (false, false) => format!("{glyph} {label}"),
    }
}

/// The session-mode switcher as a dropdown: the active mode, and the
/// others under it while open.
#[component]
pub fn ModeDropdown(modes: Vec<ModeOption>, active_slug: String, on_mode_change: EventHandler<String>) -> Element {
    let mut open = use_signal(|| false);
    let active = modes.iter().find(|m| m.slug == active_slug).cloned();
    let label = active
        .as_ref()
        .map_or_else(|| "Mode".to_owned(), |m| format!("{} \u{25be}", shown(&m.glyph, &m.label)));
    rsx! {
        div { style: "position:relative;",
            ToolbarButton { id: "mode", label, on: true, onclick: move |_| open.toggle() }
            if open() {
                components::OnTop { on_close: move |()| open.set(false) }
                div { style: "position:fixed; inset:0; z-index:20;", onclick: move |_| open.set(false) }
                div {
                    style: "position:absolute; top:100%; left:0; margin-top:4px; z-index:30; display:flex; flex-direction:column; gap:2px;",
                    for m in modes {
                        {
                            let slug = m.slug.clone();
                            rsx! {
                                ToolbarButton {
                                    key: "{m.slug}",
                                    id: "mode-{m.slug}",
                                    label: shown(&m.glyph, &m.label),
                                    on: m.slug == active_slug,
                                    onclick: move |_| {
                                        on_mode_change.call(slug.clone());
                                        open.set(false);
                                    },
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// A horizontal action bar. Actions are entirely caller-supplied; its own
/// scroll, so a mode with many buttons doesn't widen the window.
#[component]
pub fn TopToolbar(actions: Vec<ToolbarAction>) -> Element {
    rsx! {
        div {
            style: "position:relative; display:flex; flex-direction:row; gap:4px; height:{BUTTON_H + 8.0}px; \
                    flex:1 1 0; min-width:0; overflow-x:scroll; overflow-y:hidden; scrollbar-width:none; \
                    padding:4px 6px; align-items:center;",
            for action in actions {
                ToolbarButton {
                    key: "{action.id}",
                    id: action.id.clone(),
                    label: shown(&action.glyph, &action.label),
                    on: action.active,
                    tint: action.color.clone(),
                    onclick: move |evt| action.on_click.call(evt),
                }
            }
        }
    }
}

/// A vertical action rail on the right edge.
#[component]
pub fn RightToolbar(actions: Vec<ToolbarAction>) -> Element {
    if actions.is_empty() {
        return rsx! {};
    }
    rsx! {
        div {
            style: "display:flex; flex-direction:column; gap:4px; flex:0 0 auto; padding:4px;",
            for action in actions {
                ToolbarButton {
                    key: "{action.id}",
                    id: action.id.clone(),
                    label: shown(&action.glyph, &action.label),
                    on: action.active,
                    tint: action.color.clone(),
                    onclick: move |evt| action.on_click.call(evt),
                }
            }
        }
    }
}

/// The bar's own ground, the width and height it's given: `toolbar`.
pub(crate) fn ground(look: &Look, width: f32, height: f32) -> std::rc::Rc<::theme::pages::Drawn> {
    painted::draw(look, "toolbar", (width, height), &Values::new(), "toolbar")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_buttons_fields_are_the_ones_the_spec_lists_for_it() {
        let part = ::theme::spec::part("toolbar.button").expect("in the spec");
        for name in button_values("Zoom", true, false, Some(Color::rgb(1, 2, 3))).named() {
            assert!(part.fields.contains(&name), "{name}");
        }
    }
}
