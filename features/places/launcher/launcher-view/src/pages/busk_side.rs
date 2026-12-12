//! The laptop layout's left side on Ignition's tab: the manual busking
//! controls alone, no cue list and no section progress (the top bar and
//! the arrangement show where the song is). The Console (look, colour,
//! focus, BACK · GO · AUTO, the GO mode badge, energy, the executors: hit,
//! fill, build, stop; the holds and masters) beside the palettes page
//! (groups, colour, FX, dimmer, position, beam) or the FX page (rate, size,
//! spread), one at a time (their own executor deck and masters hidden:
//! the Console has them). Over them, whether the programmed show runs or
//! the hands do.

use dioxus::prelude::*;
use launcher_model::desk::{DeskPress, PhoneDesk};
use launcher_model::ignition::{IgnitionPress, Mode, Shows};
use launcher_model::live_fx::LightAsk;

const STYLE: &str = r"
.lw-busk { position:absolute; inset:0; display:flex; flex-direction:row; gap:10px; }
.lw-busk-console { position:relative; flex:0 0 404px; min-height:0; overflow:hidden; border-radius:8px; }
.lw-busk-console > .cn { position:absolute; inset:0; }
.lw-busk-console .cn-showstage { display:none; }
.lw-busk-side { position:relative; flex:1 1 0px; min-width:0; min-height:0; display:flex; flex-direction:column; gap:8px; background:#000; border-radius:8px; overflow:hidden; }
.lw-busk-head { flex:none; display:flex; flex-direction:column; gap:8px; padding:10px 10px 0; }
.lw-seg { display:flex; gap:4px; padding:3px; border-radius:10px; background:#161617; }
.lw-seg button { flex:1 1 0px; min-height:44px; border:none; border-radius:8px; background:transparent; color:#9b958a; font-size:15px; font-weight:700; letter-spacing:.02em; cursor:pointer; }
.lw-seg button.on { background:#2a2a2d; color:#ece6da; }
.lw-seg.mode button.on.busk { background:#ffb02e; color:#161208; }
.lw-busk-page { position:relative; flex:1 1 0px; min-height:0; display:flex; flex-direction:column; }
.lw-busk-page > .bk { padding:4px 10px 16px; }
.lw-busk-page .lv-actions, .lw-busk-page .lv-masters { display:none; }
.lw-seg button { display:flex; align-items:center; justify-content:center; text-align:center; }
";

/// The right half's page: the palettes, or the effects' settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Palettes,
    Fx,
}

/// The left side. `mode` is Ignition's now: the show playing (Synced or
/// Cues) or the hands (Manual or Auto); `on_press` is told a switch.
#[component]
pub fn BuskSide(
    desk: PhoneDesk,
    on_light: Callback<LightAsk>,
    desk_press: Callback<DeskPress>,
    #[props(default)] venue: Option<String>,
    #[props(default)] shows: Shows,
    on_press: Callback<IgnitionPress>,
    mode: Mode,
) -> Element {
    let mut page = use_signal(|| Page::Palettes);
    let by_hand = matches!(mode, Mode::Manual | Mode::Auto);
    let has_show = shows.loaded.is_some();
    let shown = page();
    rsx! {
        style { {STYLE} }
        div { class: "lw-busk", "data-busk-side": "",
            div { class: "lw-busk-console",
                crate::pages::console::Console { desk: desk.clone(), on_light, feed: rsx! {}, feed_shown: false, on_toggle_feed: move |()| {}, venue, shows: shows.clone(), on_show: Some(on_press) }
            }
            div { class: "lw-busk-side",
                div { class: "lw-busk-head",
                    if has_show {
                        div { class: "lw-seg mode", "data-busk-mode": if by_hand { "busk" } else { "show" },
                            button { class: if by_hand { "" } else { "on" }, "data-busk-press": "show",
                                title: "The programmed light show plays, following the song",
                                onclick: move |_| if by_hand { on_press.call(IgnitionPress::Resume) },
                                "Show"
                            }
                            button { class: if by_hand { "on busk" } else { "busk" }, "data-busk-press": "busk",
                                title: "Take over: the lights by hand from here",
                                onclick: move |_| if !by_hand { on_press.call(IgnitionPress::TakeOver) },
                                "Busk"
                            }
                        }
                    }
                    div { class: "lw-seg", "data-busk-page": if shown == Page::Fx { "fx" } else { "palettes" },
                        button { class: if shown == Page::Palettes { "on" } else { "" }, "data-busk-press": "palettes", onclick: move |_| page.set(Page::Palettes), "Palettes" }
                        button { class: if shown == Page::Fx { "on" } else { "" }, "data-busk-press": "fx", onclick: move |_| page.set(Page::Fx), "FX" }
                    }
                }
                div { class: "lw-busk-page",
                    div { class: "bk",
                        match shown {
                            Page::Palettes => rsx! { crate::pages::macros::PhoneMacros { desk: desk.clone(), press: desk_press, on_light } },
                            Page::Fx => rsx! { crate::pages::desk::PhoneFx { desk: desk.clone(), press: desk_press, on_light } },
                        }
                    }
                }
            }
        }
    }
}
