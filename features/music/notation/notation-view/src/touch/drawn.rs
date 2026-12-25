//! What a finger sees: the loupe over it (the page near what it enters,
//! large enough to aim), and the selection's two handles.

use std::sync::Arc;

use dioxus::prelude::*;
use tool::{Point, Rect};

use super::{KNOB, ZOOM};
use crate::shadow::Shadow;
use crate::{Same, Sheet, Shown};

/// The loupe's size on screen, and how far over the finger it stands.
const WIDE: f64 = 196.0;
const TALL: f64 = 132.0;
const OVER: f64 = 56.0;
/// A staff space in it, on screen.
const SPACE: f64 = 16.0;

/// What a finger that rested shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Loupe {
    /// The finger, in the window.
    pub finger: Point,
    /// The note it enters or moves.
    pub shadow: Option<Shadow>,
    /// Where the chord it carries goes, on the page.
    pub to: Option<Rect>,
    /// What it carries: the note's name, the chord.
    pub word: String,
}

fn note_ink(shadow: &Shadow, colour: &str) -> Element {
    let Some(ink) = shadow.ink() else { return rsx! {} };
    let Rect { x, y, w, h } = ink.rect;
    rsx! {
        svg {
            width: "{w}",
            height: "{h}",
            view_box: "0 0 {w} {h}",
            style: "position:absolute; left:{x}px; top:{y}px; width:{w}px; height:{h}px; overflow:visible;",
            for (n, d) in ink.shapes.into_iter().enumerate() {
                path { key: "{n}", d, fill: "{colour}" }
            }
        }
    }
}

/// The loupe, and the place a chord goes. `zoom`: how near the page is.
#[component]
pub(crate) fn LoupeOver(loupe: Signal<Option<Loupe>>, shown: Same<Option<Shown>>) -> Element {
    let look = ::theme::current::use_look();
    let colour = look.chrome.accent.css();
    let Some(Loupe { finger, shadow, word, .. }) = loupe() else {
        return rsx! {};
    };
    // Over the finger; under it at the window's top.
    let top = if finger.y > TALL + OVER {
        finger.y - TALL - OVER
    } else {
        finger.y + OVER
    };
    let left = finger.x - WIDE / 2.0;
    let placed = format!(
        "position:fixed; z-index:40; pointer-events:none; left:clamp(8px, {left:.0}px, calc(100vw - {}px));",
        WIDE + 8.0
    );
    let Some(shadow) = shadow else {
        let top = (finger.y - 92.0).max(8.0);
        return rsx! {
            div { "data-touch": "carried", style: "{placed} top:{top:.0}px; width:{WIDE}px; display:flex; justify-content:center;",
                div { style: "padding:8px 16px; border-radius:12px; background:{colour}; color:#fff; font:700 20px system-ui, sans-serif; font-variant-numeric:tabular-nums; box-shadow:0 6px 24px rgba(0,0,0,0.45);", "{word}" }
            }
        };
    };
    let near = (SPACE / shadow.space.max(0.5)).max(ZOOM.0);
    let at = Point {
        x: shadow.x + shadow.space * 0.6,
        y: shadow.top + f64::from(shadow.line) * shadow.space / 2.0,
    };
    let (across, down) = (WIDE / 2.0 - at.x * near, (TALL - 26.0) / 2.0 - at.y * near);
    rsx! {
        div {
            "data-touch": "loupe",
            "data-note": "{word}",
            style: "{placed} top:{top:.0}px; width:{WIDE}px; height:{TALL}px; box-sizing:border-box; border-radius:18px; overflow:hidden; background:#fff; border:2px solid {colour}; box-shadow:0 10px 32px rgba(0,0,0,0.5);",
            div { style: "position:absolute; left:0; top:0; transform-origin:0 0; transform:translate({across:.1}px, {down:.1}px) scale({near:.3});",
                if let Some(shown) = &shown.0 {
                    for (n, (sheet, picture)) in shown.engraved.pages.iter().zip(shown.pictures.iter()).enumerate() {
                        if at.y >= sheet.top - 40.0 && at.y <= sheet.top + sheet.height + 40.0 {
                            Sheet { key: "{n}", top: sheet.top, width: sheet.width, height: sheet.height, picture: Same(picture.clone()), page: Arc::clone(sheet), n }
                        }
                    }
                }
                {note_ink(&shadow, &colour)}
            }
            div { style: "position:absolute; left:0; right:0; bottom:0; height:26px; display:flex; align-items:center; justify-content:center; background:{colour}; color:#fff; font:700 14px system-ui, sans-serif; font-variant-numeric:tabular-nums;", "{word}" }
        }
    }
}

/// Where the chord held goes, lit on the page.
#[component]
pub(crate) fn ChordGoes(loupe: Signal<Option<Loupe>>) -> Element {
    let look = ::theme::current::use_look();
    let to = use_memo(move || loupe.read().as_ref().and_then(|loupe| loupe.to));
    let Some(Rect { x, y, w, h }) = to() else { return rsx! {} };
    let colour = look.chrome.accent.css();
    rsx! {
        div { "data-touch": "goes", style: "position:absolute; left:{x}px; top:{y}px; width:{w}px; height:{h}px; pointer-events:none; border-radius:3px; background:{colour}; opacity:0.28;" }
    }
}

/// The selection's two handles, as big on screen however near the page is.
#[component]
pub(crate) fn Handles(at: [Rect; 2], zoom: f64) -> Element {
    let look = ::theme::current::use_look();
    let colour = look.chrome.accent.css();
    let (knob, line) = (14.0 / zoom, 2.0 / zoom);
    let stand = KNOB / zoom;
    let [first, last] = at;
    let ends = [
        ("first", first.x, first.y, first.h + stand, first.h + stand - knob / 2.0),
        ("last", last.x, last.y, last.h + stand, last.h + stand - knob / 2.0),
    ];
    let (left, beside) = (line / 2.0, (line - knob) / 2.0);
    rsx! {
        for (name, x, top, tall, round) in ends {
            div { key: "{name}", "data-touch": "handle-{name}", style: "position:absolute; pointer-events:none; left:{x - left}px; top:{top}px; width:{line}px; height:{tall}px; background:{colour};",
                div { style: "position:absolute; left:{beside}px; top:{round}px; width:{knob}px; height:{knob}px; border-radius:{knob}px; background:{colour};" }
            }
        }
    }
}
