//! The laptop layout's left side on Ignition's tab: one manual busking
//! panel, the Console (look, colour, focus, BACK · GO · AUTO, the GO mode
//! badge, energy, the executors: hit, fill, build, stop; the holds and
//! masters), and nothing beside it. No cue list and no section progress:
//! the top bar and the arrangement show where the song is; nor the link's
//! chip, which the window's top bar has.

use dioxus::prelude::*;
use launcher_model::desk::PhoneDesk;
use launcher_model::ignition::{IgnitionPress, Shows};
use launcher_model::live_fx::LightAsk;

const STYLE: &str = r"
.lw-busk { position:absolute; inset:0; border-radius:8px; overflow:hidden; }
.lw-busk > .cn { position:absolute; inset:0; }
.lw-busk .cn .cn-showstage { display:none; }
.lw-busk .cn .cn-link { display:none; }
.lw-busk .cn .cn-lbl { white-space:normal; font-size:14.5px; letter-spacing:.01em; }
.lw-busk .cn .cn-lbl br { display:inline; }
";

/// The left side; `on_press` is told a pick among the song's shows.
#[component]
pub fn BuskSide(desk: PhoneDesk, on_light: Callback<LightAsk>, #[props(default)] venue: Option<String>, #[props(default)] shows: Shows, on_press: Callback<IgnitionPress>) -> Element {
    rsx! {
        style { {STYLE} }
        div { class: "lw-busk", "data-busk-side": "",
            crate::pages::console::Console { desk, on_light, feed: rsx! {}, feed_shown: false, on_toggle_feed: move |()| {}, venue, shows, on_show: Some(on_press) }
        }
    }
}
