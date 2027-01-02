//! Somebody listens, and nothing may disturb the sound: the one press that
//! says so, in the window of the computer that plays, on a phone and on a
//! page connected to it.

use dioxus::prelude::*;

use crate::icon::{I, Icon};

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

/// The switch: a row in a list of a window's or a sheet's, or only the
/// headphones (`small`), where a bar has no room for the words.
#[component]
pub fn UndisturbedSwitch(undisturbed: Undisturbed, #[props(default)] small: bool) -> Element {
    let Undisturbed { on, listen } = undisturbed;
    // Nothing for one that can't switch it, while there's nothing to know.
    if listen.is_none() && !on {
        return rsx! {};
    }
    let style = if small {
        let lit = if on {
            "color:#5fe0a8; background:rgba(95,224,168,.16);"
        } else {
            "color:inherit; background:transparent;"
        };
        format!(
            "flex:none; width:34px; height:34px; display:grid; place-items:center; padding:0; border:0; \
             border-radius:999px; cursor:pointer; {lit}"
        )
    } else {
        "flex:none; width:100%; box-sizing:border-box; display:flex; align-items:center; justify-content:space-between; \
         gap:8px; padding:5px 12px; text-align:left; color:inherit; background:transparent; cursor:pointer;"
            .to_owned()
    };
    let why = "Renders, measurements and agents' edits wait while this is on. Playing and your own edits go on.";
    rsx! {
        button {
            "data-testid": "status-listening",
            "data-listening": "{on}",
            aria_pressed: on,
            aria_label: small.then(|| said(on)),
            disabled: listen.is_none(),
            title: if small { format!("{}. {why}", said(on)) } else { why.to_owned() },
            style,
            onclick: move |_| if let Some(listen) = listen { listen.call(!on) },
            if small {
                Icon { name: I::Listening, size: 20 }
            } else {
                span { {said(on)} }
                if listen.is_some() {
                    span { style: "flex:none; font-weight:600;", if on { "Done listening" } else { "Turn on" } }
                }
            }
        }
    }
}
