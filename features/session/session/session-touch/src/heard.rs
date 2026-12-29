//! What is heard of the song: its finished reference mix alone, or its
//! tracks. By the reference no fader, mute or effect changes anything heard,
//! so every page says it and offers the tracks.

use dioxus::prelude::*;

use crate::Touch;

/// Whether the reference is heard, and the other heard from now on.
#[derive(Clone, Copy, PartialEq)]
pub struct Heard {
    pub by_reference: ReadSignal<bool>,
    /// By the reference (true), or the tracks.
    pub hear: Callback<bool>,
}

/// The reference or the tracks, pressed to hear it. There once the reference
/// is heard, and from then on: the two are compared by going back and forth.
#[component]
pub fn Switch(heard: Heard) -> Element {
    let reference = (heard.by_reference)();
    let mut offered = use_signal(|| reference);
    if reference && !*offered.peek() {
        offered.set(true);
    }
    if !offered() {
        return rsx! {};
    }
    rsx! {
        div { class: "st-heard", role: "radiogroup", aria_label: "What you hear", "data-touch-heard-by": if reference { "reference" } else { "tracks" },
            for (says, by) in [("Reference", true), ("Tracks", false)] {
                button { role: "radio", aria_checked: "{by == reference}", class: if by == reference { "on" }, "data-touch-hear": "{says}",
                    onclick: move |_| {
                        if by != reference {
                            heard.hear.call(by);
                        }
                    },
                    "{says}"
                }
            }
        }
    }
}

/// How this device's engine hears the song played here; nothing for one that
/// another computer plays.
pub fn here(touch: &Touch) -> Option<Heard> {
    touch.heard.filter(|_| touch.far.read().is_none())
}
