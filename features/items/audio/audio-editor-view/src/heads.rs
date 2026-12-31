//! What stands beside the lanes: each mic with its drum and whether it's a
//! trigger's signal, and each drum's hits over them.

use audio_editor_canvas::{HIT_ROW, RULER};
use dioxus::prelude::*;
use editing::ClassLabel;
use track::TrackId;

use crate::controls::{Number, icon};

/// How wide the heads are.
pub const HEADS: f64 = 216.0;
/// How wide they are on a phone, holding only names.
pub const NAMES: f64 = 96.0;
/// How tall a chip is.
const CHIP: f64 = 18.0;

/// A mic's head.
#[derive(Debug, Clone, PartialEq)]
pub struct Mic {
    pub track: TrackId,
    pub name: String,
    pub ink: String,
    pub class: Option<ClassLabel>,
    pub trigger: bool,
    /// Edited on its own, not with the kit.
    pub alone: bool,
    /// Always: it's none of the kit's.
    pub apart: bool,
    /// A take lane of the track.
    pub take: bool,
}

/// A drum's hits.
#[derive(Debug, Clone, PartialEq)]
pub struct Drum {
    pub class: ClassLabel,
    pub ink: String,
    pub count: usize,
    pub sensitivity: f64,
}

/// Every mic beside its lane; `onclass` is asked for the drums to choose
/// from, at how far down.
#[component]
pub fn Mics(
    mics: Vec<Mic>,
    /// How far the lanes are scrolled, how tall each is.
    stand: ReadSignal<(f64, f64)>,
    head: f64,
    /// Whether they're a kit's: each on a drum or on none.
    kit: bool,
    onclass: EventHandler<(TrackId, f64)>,
    ontrigger: EventHandler<(TrackId, bool)>,
    onalone: EventHandler<(TrackId, bool)>,
) -> Element {
    let look = theme::current::use_look();
    let chrome = &look.chrome;
    let (top, lane) = stand();
    rsx! {
        for (n, left, mic) in mics.into_iter().enumerate().map(|(n, mic)| (n, if mic.take { 22 } else { 8 }, mic)) {
            div {
                key: "{mic.track.0}:{n}",
                "data-mic": "{mic.name}",
                style: "position:absolute; left:0; right:0; top:{head + n as f64 * lane - top}px; height:{lane - 1.0}px; padding:0 6px 0 {left}px; box-sizing:border-box; overflow:hidden; \
                        display:flex; align-items:center; gap:6px; background:{chrome.surface.css()};",
                div { style: "flex:none; width:4px; height:60%; max-height:40px; border-radius:2px; background:{mic.ink};" }
                div { style: "flex:1 1 0; min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; font-size:12px; color:{chrome.text.css()};", "{mic.name}" }
                if kit {
                    if !mic.apart {
                        Linked { name: "{mic.name}: edited with the kit", on: !mic.alone, onpress: move |()| onalone.call((mic.track, !mic.alone)) }
                    }
                    Chip {
                        name: "{mic.name}: drum",
                        word: mic.class.as_ref().map_or_else(|| "None".to_owned(), |class| class.0.clone()),
                        ink: if mic.class.is_some() { mic.ink.clone() } else { chrome.text_dim.css() },
                        onpress: move |()| onclass.call((mic.track, head + n as f64 * lane - top + (lane + CHIP) / 2.0)),
                    }
                    if mic.class.is_some() {
                        Chip {
                            name: "{mic.name}: trigger",
                            word: "Trig",
                            on: mic.trigger,
                            ink: chrome.text_dim.css(),
                            onpress: move |()| ontrigger.call((mic.track, !mic.trigger)),
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn Chip(name: String, word: String, ink: String, #[props(default)] on: bool, onpress: EventHandler<()>) -> Element {
    let look = theme::current::use_look();
    let chrome = &look.chrome;
    let (ground, ink) = if on {
        (chrome.accent.css(), chrome.text_bright.css())
    } else {
        (chrome.surface_deep.css(), ink)
    };
    rsx! {
        div {
            "data-chip": "{name}",
            "data-on": "{on}",
            role: "button",
            "aria-label": "{name}",
            title: "{name}",
            style: "flex:none; height:{CHIP}px; padding:0 7px; display:flex; align-items:center; border-radius:5px; background:{ground}; color:{ink}; font-size:10.5px; white-space:nowrap; cursor:pointer;",
            onclick: move |event: MouseEvent| {
                event.stop_propagation();
                onpress.call(());
            },
            "{word}"
        }
    }
}

/// A mic's link to the kit: on, every cut goes through it too.
#[component]
fn Linked(name: String, on: bool, onpress: EventHandler<()>) -> Element {
    let look = theme::current::use_look();
    let ink = if on { look.chrome.text_dim.css() } else { look.chrome.accent.css() };
    let path = if on { icon::LINKED } else { icon::APART };
    rsx! {
        div {
            "data-chip": "{name}",
            "data-on": "{on}",
            role: "button",
            "aria-label": "{name}",
            title: "{name}",
            style: "flex:none; width:{CHIP}px; height:{CHIP}px; display:flex; align-items:center; justify-content:center; cursor:pointer;",
            onclick: move |event: MouseEvent| {
                event.stop_propagation();
                onpress.call(());
            },
            svg { width: "14", height: "14", view_box: "0 0 16 16", style: "width:14px; height:14px;",
                path { d: path, fill: "none", stroke: "{ink}", stroke_width: "1.5", stroke_linecap: "round", stroke_linejoin: "round" }
            }
        }
    }
}

/// Each drum's hits, beside its row: how many, and how quiet a stroke is
/// still one.
#[component]
pub fn Drums(drums: Vec<Drum>, busy: bool, onsense: EventHandler<(ClassLabel, f64)>) -> Element {
    let look = theme::current::use_look();
    let chrome = &look.chrome;
    rsx! {
        for (n, drum) in drums.into_iter().enumerate() {
            div {
                key: "{drum.class.0}",
                "data-hit-row": "{drum.class.0}",
                "data-hits": "{drum.count}",
                style: "position:absolute; left:0; right:0; top:{RULER + n as f64 * HIT_ROW}px; height:{HIT_ROW}px; padding:0 6px 0 18px; box-sizing:border-box; \
                        display:flex; align-items:center; gap:7px; font-size:11px; color:{drum.ink}; white-space:nowrap;",
                "{drum.class.0}"
                span { style: "flex:1 1 0; color:{chrome.text_dim.css()}; font-variant-numeric:tabular-nums;", "{drum.count}" }
                Number {
                    name: "{drum.class.0}: sensitivity",
                    value: drum.sensitivity,
                    home: 0.0,
                    range: (-24.0, 24.0),
                    per_px: 0.2,
                    step: 1.0,
                    unit: " dB",
                    signed: true,
                    off: busy,
                    onset: {
                        let class = drum.class.clone();
                        move |db| onsense.call((class.clone(), db))
                    },
                }
            }
        }
    }
}
