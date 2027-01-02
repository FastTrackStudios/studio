//! Somebody listens, and nothing may disturb the sound: the one press that
//! says so, in the window of the computer that plays, on a phone and on a
//! page connected to it.

use dioxus::prelude::*;

/// Whether somebody listens where the song plays.
#[derive(Clone, PartialEq)]
pub struct Undisturbed {
    pub on: bool,
    /// Say so, or no more. None on a device that may only listen: it's shown
    /// there and isn't its to switch.
    pub listen: Option<Callback<bool>>,
}

/// What it says.
#[must_use]
pub fn said(on: bool) -> &'static str {
    if on {
        "Listening · renders wait, agents don't edit"
    } else {
        "Keep the sound undisturbed while I listen"
    }
}

/// The switch, in a list of a window's or a sheet's.
#[component]
pub fn UndisturbedSwitch(undisturbed: Undisturbed) -> Element {
    let Undisturbed { on, listen } = undisturbed;
    // Nothing for one that can't switch it, while there's nothing to know.
    if listen.is_none() && !on {
        return rsx! {};
    }
    rsx! {
        button {
            "data-testid": "status-listening",
            "data-listening": "{on}",
            aria_pressed: on,
            disabled: listen.is_none(),
            title: "Renders, measurements and agents' edits wait while this is on. Playing and your own edits go on.",
            style: "flex:none; width:100%; box-sizing:border-box; display:flex; align-items:center; justify-content:space-between; \
                    gap:8px; padding:5px 12px; text-align:left; color:inherit; background:transparent; cursor:pointer;",
            onclick: move |_| if let Some(listen) = listen { listen.call(!on) },
            span { {said(on)} }
            if listen.is_some() {
                span { style: "flex:none; font-weight:600;", if on { "Done listening" } else { "Turn on" } }
            }
        }
    }
}
