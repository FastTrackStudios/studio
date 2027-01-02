//! The last step on a window's bottom line: its words (a press lists the
//! steps, where the app has a list), and beside them what takes it back or
//! makes it again. Every app draws this one; which presses it has is the app's.

use dioxus::prelude::*;

/// A press beside the last step: what it's called, and what it does.
#[derive(Clone, PartialEq)]
pub struct Press {
    /// Its name for a test or an agent (`data-testid`).
    pub id: &'static str,
    pub name: &'static str,
    /// What it would do now.
    pub title: String,
    /// Whether there's anything for it to do.
    pub can: bool,
    pub on_press: EventHandler<()>,
}

/// A press of the words: the list of steps, and whether it's open.
#[derive(Clone, Copy, PartialEq)]
pub struct Lists {
    pub open: bool,
    pub on_press: EventHandler<()>,
}

/// The last step's `words` in `tone`, cut where there's no room for them, and
/// the `presses` beside it in `ink`, which keep `room` pixels.
#[component]
pub fn LastStep(
    words: String,
    tone: String,
    ink: String,
    presses: Vec<Press>,
    room: u32,
    #[props(default)] lists: Option<Lists>,
) -> Element {
    const WORDS: &str = "flex:0 1 auto; min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; \
                         padding:0 10px; font-size:12px; background:transparent;";
    rsx! {
        div { style: "flex:1 1 0; min-width:{room}px; overflow:hidden; display:flex;",
            match lists {
                Some(lists) => rsx! {
                    button {
                        "data-testid": "last-step",
                        title: "What was done to the song, and by whom",
                        aria_expanded: lists.open,
                        style: "{WORDS} color:{tone}; cursor:pointer;",
                        onclick: move |_| lists.on_press.call(()),
                        "{words}"
                    }
                },
                None if words.is_empty() => rsx! {},
                None => rsx! {
                    span { "data-testid": "last-step", style: "{WORDS} align-self:center; color:{tone};", "{words}" }
                },
            }
            for press in presses {
                button { key: "{press.id}",
                    "data-testid": press.id,
                    title: "{press.title}",
                    disabled: !press.can,
                    // Both are always named: a page keeps what a new style leaves out.
                    style: format!(
                        "flex:none; padding:0 10px; font-size:12px; color:{ink}; background:transparent; {}",
                        if press.can { "cursor:pointer; opacity:1;" } else { "cursor:default; opacity:0.4;" },
                    ),
                    onclick: move |_| if press.can { press.on_press.call(()) },
                    "{press.name}"
                }
            }
        }
    }
}
