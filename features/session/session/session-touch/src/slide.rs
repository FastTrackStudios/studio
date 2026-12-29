//! A row that is a slider, all of it: a finger that goes along it moves it
//! by as much as it goes, one that scrolls past moves nothing, and two taps
//! put it back.

use dioxus::prelude::*;

use crate::Touch;
use crate::mix::{Goes, TWICE_MS, dragged, goes, leaves};

/// A finger on one.
#[derive(Debug, Clone, PartialEq)]
struct Held {
    pointer: i32,
    id: String,
    from: f64,
    x: f64,
    y: f64,
    width: f64,
    moving: bool,
}

/// The finger on a row of [`Slides`], and the last tap.
#[derive(Clone, Copy, PartialEq)]
struct Finger {
    held: Signal<Option<Held>>,
    tapped: Signal<Option<(f64, String)>>,
}

/// The rows of a page that slide: `on_slide` is told which, and where it is
/// now (0 to 1), `on_reset` which was tapped twice.
#[component]
pub(crate) fn Slides(on_slide: EventHandler<(String, f64)>, on_reset: EventHandler<String>, children: Element) -> Element {
    let touch = use_context::<Touch>();
    let finger = Finger {
        held: use_signal(|| None),
        tapped: use_signal(|| None),
    };
    use_context_provider(|| finger);
    let Finger { mut held, mut tapped } = finger;
    let mut let_go = move |event: &PointerEvent, up: bool| {
        // Another finger's: this one is still on it.
        if held.peek().as_ref().is_none_or(|now| now.pointer != event.pointer_id()) {
            return;
        }
        let Some(now) = held.write().take() else { return };
        if now.moving {
            touch.held.call(false);
            return;
        }
        let at = (touch.now_ms)();
        let twice = tapped
            .peek()
            .as_ref()
            .is_some_and(|(then, on)| *on == now.id && at - then < TWICE_MS);
        tapped.set((up && !twice).then(|| (at, now.id.clone())));
        if up && twice {
            on_reset.call(now.id);
        }
    };
    // Gone with a finger still on it: that drag is over.
    use_drop(move || {
        if held.peek().as_ref().is_some_and(|now| now.moving) {
            touch.held.call(false);
        }
    });
    rsx! {
        div {
            class: "st-slides",
            onpointermove: move |event| {
                let Some(mut now) = held.peek().clone() else { return };
                if now.pointer != event.pointer_id() {
                    return;
                }
                let at = event.client_coordinates();
                if now.moving {
                    // The finger is the row's: it scrolls nothing.
                    event.prevent_default();
                    on_slide.call((now.id, dragged(now.from, at.x - now.x, now.width)));
                    return;
                }
                match goes(at.x - now.x, at.y - now.y) {
                    Goes::Nowhere => {}
                    Goes::Elsewhere => {
                        held.set(None);
                        tapped.set(None);
                    }
                    Goes::Along => {
                        tapped.set(None);
                        // From here, so it doesn't jump by the slop.
                        now.moving = true;
                        now.x = at.x;
                        held.set(Some(now));
                        touch.held.call(true);
                        event.prevent_default();
                    }
                }
            },
            onpointerup: move |event| let_go(&event, true),
            onpointercancel: move |event| let_go(&event, false),
            onpointerleave: move |event| if leaves(&event) { let_go(&event, false) },
            {children}
        }
    }
}

/// One row: `at` along it, 0 to 1, filled from `centre` where it goes either
/// way of one.
#[component]
pub(crate) fn Slide(
    id: String,
    name: String,
    text: String,
    at: f64,
    width: f64,
    #[props(default)] centre: Option<f64>,
    #[props(default)] colour: Option<String>,
    #[props(default)] off: bool,
) -> Element {
    let Finger { mut held, .. } = use_context();
    let from = centre.unwrap_or(0.0);
    let (left, wide) = (at.min(from) * 100.0, (at - from).abs() * 100.0);
    let colour = colour.map(|colour| format!("--c:{colour}")).unwrap_or_default();
    rsx! {
        div {
            class: "st-fader st-slide",
            class: if off { "off" },
            style: "{colour}",
            "data-touch-slide": "{id}",
            "data-touch-value": "{text}",
            "data-pointer-capture": "",
            role: "slider",
            aria_label: "{name}",
            aria_valuetext: "{text}",
            onpointerdown: move |event: PointerEvent| {
                if held.peek().is_some() && !event.is_primary() {
                    return;
                }
                let down = event.client_coordinates();
                held.set(Some(Held { pointer: event.pointer_id(), id: id.clone(), from: at, x: down.x, y: down.y, width, moving: false }));
            },
            div { class: "st-level", style: "left:{left}%; right:auto; width:{wide}%;" }
            div { class: "edge", style: "left:{at * 100.0}%" }
            div { class: "words",
                span { class: "n", "{name}" }
                span { class: "db num", "{text}" }
            }
        }
    }
}
