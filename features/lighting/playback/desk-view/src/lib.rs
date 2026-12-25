//! **The desk screen** (#1149): a show's desk, live. A card per column, in
//! the desk's order, each with its name, what it sets, who has it now (the
//! timeline, the automation or a person) and whether it's locked, and a
//! button per entry lit while it's selected or held. Pressing does what a
//! hand on a console does, by the same actions an agent sends
//! (`playback.*`, [`model`]): a latch selects, a flash is held while
//! pressed, a column is released or locked, everything released at once.
//! The window runs them (the engine's), and the lights have them from the
//! next frame.
//!
//! Laid out for Blitz: the board scrolls across when its columns don't fit
//! (a show's desk can be a hundred columns wide), each card scrolls down
//! its entries, nothing has a width that has to add up to the window's.

pub mod model;

use dioxus::prelude::*;
use model::{Board, ColumnCard, EntryButton};
use playback::{PlaybackAction, Tier};

/// The colours the screen draws in (the window's theme hands them over).
#[derive(Debug, Clone, PartialEq)]
pub struct DeskLook {
    pub ground: String,
    pub card: String,
    pub ink: String,
    pub faint: String,
    pub rule: String,
    /// A live entry, a held column.
    pub accent: String,
    /// What's drawn on the accent.
    pub on_accent: String,
}

impl Default for DeskLook {
    fn default() -> Self {
        DeskLook {
            ground: "#16181c".into(),
            card: "#1e2126".into(),
            ink: "#e8e6e1".into(),
            faint: "#6b6f78".into(),
            rule: "#3a3e46".into(),
            accent: "#4aa3ff".into(),
            on_accent: "#0b0d10".into(),
        }
    }
}

/// What a [`DeskView`]'s names point at, for scripts.
pub const POINTING: &[(&str, &str)] = &[
    ("data-desk", "the board"),
    ("data-desk-column", "a column's card, by its name"),
    ("data-desk-entry", "an entry's button, by its name; data-live, data-held"),
    ("data-desk-release", "a column's release"),
    ("data-desk-lock", "a column's lock; data-locked"),
    ("data-desk-release-all", "everything released"),
];

/// The board, `board` as the engine has it now; each press `press`'s, its
/// refusal (if any) shown at the top.
#[component]
pub fn DeskView(board: Board, #[props(default)] look: DeskLook, press: Callback<PlaybackAction, Result<(), String>>) -> Element {
    let mut refused = use_signal(|| None::<String>);
    let mut run = move |action: Option<PlaybackAction>| {
        let Some(action) = action else { return };
        match press.call(action) {
            Ok(()) => refused.set(None),
            Err(why) => refused.set(Some(why)),
        }
    };
    if board.columns.is_empty() {
        return rsx! {
            div {
                "data-desk": "empty",
                style: "padding:12px; color:{look.faint}; background:{look.ground}; height:100%; box-sizing:border-box; font-size:12px;",
                "The show has no desk: add columns (desk.add_column), or convert the show's lighting to presses (desk_convert.convert_show)."
            }
        };
    }
    let held = board.columns.iter().filter(|c| c.active && c.whose != "timeline").count();
    let cards = board.columns.iter().map(
        |column| rsx! { Card { key: "{column.id.0}", column: column.clone(), look: look.clone(), press: move |action| run(Some(action)) } },
    );
    rsx! {
        div {
            "data-desk": "{board.columns.len()}",
            style: "display:flex; flex-direction:column; width:100%; height:100%; min-width:0; min-height:0; overflow:hidden; background:{look.ground}; color:{look.ink}; font-size:11px; box-sizing:border-box;",
            div {
                style: "display:flex; flex-direction:row; align-items:center; gap:8px; padding:4px 8px; border-bottom:1px solid {look.rule}; min-width:0;",
                span { style: "color:{look.faint}; white-space:nowrap; overflow:hidden; min-width:0; flex:1 1 0;",
                    "{board.columns.len()} columns · {held} held by hand"
                }
                if let Some(why) = refused() {
                    span { "data-desk-refused": "true", style: "color:{look.accent}; white-space:nowrap; overflow:hidden; min-width:0; flex:2 1 0;", "{why}" }
                }
                div {
                    "data-desk-release-all": "true",
                    style: "padding:2px 8px; border:1px solid {look.rule}; border-radius:3px; cursor:pointer; white-space:nowrap;",
                    onclick: move |_| run(Some(PlaybackAction::ReleaseAll)),
                    "Release all"
                }
            }
            div {
                style: "display:grid; grid-auto-flow:column; grid-auto-columns:minmax(132px, 1fr); gap:6px; padding:6px; flex:1 1 0; min-height:0; min-width:0; overflow-x:scroll; overflow-y:hidden;",
                {cards}
            }
        }
    }
}

/// One column's card.
#[component]
fn Card(column: ColumnCard, look: DeskLook, press: EventHandler<PlaybackAction>) -> Element {
    let edge = if column.active && column.whose != "timeline" {
        look.accent.clone()
    } else {
        look.rule.clone()
    };
    let tier = match column.tier {
        Tier::Look => "",
        Tier::Pin => " · pin",
        Tier::Hit => " · hit",
    };
    let (release, lock) = (column.release(), column.toggle_lock());
    let lock_style = if column.locked {
        format!("background:{}; color:{};", look.accent, look.on_accent)
    } else {
        String::new()
    };
    let entries = column
        .entries
        .iter()
        .map(|entry| rsx! { Button { key: "{entry.id.0}", entry: entry.clone(), look: look.clone(), press } });
    rsx! {
        div {
            "data-desk-column": "{column.name}",
            style: "display:flex; flex-direction:column; min-width:0; min-height:0; background:{look.card}; border:1px solid {edge}; border-radius:4px; overflow:hidden;",
            div { style: "padding:4px 6px; font-weight:600; white-space:nowrap; overflow:hidden; min-width:0;", "{column.name}" }
            div { style: "padding:0 6px 4px; color:{look.faint}; white-space:nowrap; overflow:hidden; min-width:0;",
                "{column.family}{tier} · {column.whose}"
            }
            div {
                style: "display:flex; flex-direction:column; gap:3px; padding:4px 6px; flex:1 1 0; min-height:0; overflow-y:scroll;",
                {entries}
            }
            div {
                style: "display:flex; flex-direction:row; gap:4px; padding:4px 6px; border-top:1px solid {look.rule};",
                div {
                    "data-desk-release": "{column.name}",
                    style: "flex:1 1 0; min-width:0; text-align:center; padding:2px 0; border:1px solid {look.rule}; border-radius:3px; cursor:pointer;",
                    onclick: move |_| press.call(release.clone()),
                    "Release"
                }
                div {
                    "data-desk-lock": "{column.name}",
                    "data-locked": "{column.locked}",
                    style: "flex:1 1 0; min-width:0; text-align:center; padding:2px 0; border:1px solid {look.rule}; border-radius:3px; cursor:pointer; {lock_style}",
                    onclick: move |_| press.call(lock.clone()),
                    "Lock"
                }
            }
        }
    }
}

/// One entry's button: lit while selected or held; a flash held from the
/// press to the letting go.
#[component]
fn Button(entry: EntryButton, look: DeskLook, press: EventHandler<PlaybackAction>) -> Element {
    let on = entry.live || entry.held;
    let fill = if on {
        format!("background:{}; color:{};", look.accent, look.on_accent)
    } else {
        String::new()
    };
    let (down, up) = (entry.press(true), entry.press(false));
    // Down on it: a flash is let go once, here or slid off it.
    let mut pressed = use_signal(|| false);
    let let_go = use_callback(move |()| {
        if pressed.replace(false)
            && let Some(action) = up.clone()
        {
            press.call(action);
        }
    });
    // Its panel closed with a finger on it: let go too.
    use_drop(move || let_go.call(()));
    let flash = if entry.flash { " ⚡" } else { "" };
    rsx! {
        div {
            "data-desk-entry": "{entry.name}",
            "data-live": "{entry.live}",
            "data-held": "{entry.held}",
            style: "display:flex; flex-direction:column; padding:4px 6px; border:1px solid {look.rule}; border-radius:3px; cursor:pointer; min-width:0; {fill}",
            onpointerdown: move |_| {
                if let Some(action) = down.clone() {
                    pressed.set(true);
                    press.call(action);
                }
            },
            onpointerup: move |_| let_go.call(()),
            onpointerleave: move |_| let_go.call(()),
            onpointercancel: move |_| let_go.call(()),
            span { style: "white-space:nowrap; overflow:hidden; min-width:0;", "{entry.name}{flash}" }
            span { style: "white-space:nowrap; overflow:hidden; min-width:0; opacity:0.7; font-size:10px;", "{entry.plays}" }
        }
    }
}
