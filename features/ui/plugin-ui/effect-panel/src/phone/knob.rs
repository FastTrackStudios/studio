//! A knob for a thumb: slid up or to the right it turns, held still its
//! value is typed, tapped twice it goes back.

use std::rc::Rc;
use std::time::Duration;

use dioxus::prelude::*;
use web_time::Instant;

/// A slide this long, px, is all of a knob's travel.
const TRAVEL: f64 = 190.0;
/// A finger that went less far than this didn't slide.
const SLOP: f64 = 5.0;
/// Two taps this close together are a double tap.
const TWICE: Duration = Duration::from_millis(320);
/// Held still so long, the value is typed.
const STILL: Duration = Duration::from_millis(480);

/// How high a knob is by its width: its ring is open below.
pub(super) const TALL: f64 = 0.8;

/// The letters of its name, px.
pub(super) fn caption(size: f64) -> f64 {
    (size * 0.125).clamp(12.0, 15.0)
}

/// A finger on it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Finger {
    pointer: i32,
    /// Where it came down (once it slides: where it began to), in the window.
    from: (f64, f64),
    /// Where the knob was then.
    at: f64,
    sliding: bool,
    /// Which press it is, for what waits on it staying still.
    nth: u32,
}

/// The knob called `name` at `at`, 0 to 1, `size` px across with its name
/// under it. `from` is where its light starts; `glow`, 0 to 1, how much of
/// it is behind the cap, on which `text` stands. A press without a slide is `on_press`; where that
/// isn't asked for, the second of two is `on_reset`.
#[component]
pub fn Knob(
    id: String,
    name: String,
    text: String,
    at: f64,
    #[props(default)] from: f64,
    size: f64,
    light: String,
    #[props(default)] glow: f64,
    on_turn: EventHandler<f64>,
    #[props(default)] on_hold: Option<EventHandler<bool>>,
    #[props(default)] on_reset: Option<EventHandler<()>>,
    #[props(default)] on_type: Option<EventHandler<()>>,
    #[props(default)] on_press: Option<EventHandler<()>>,
) -> Element {
    let mut finger = use_signal(|| None::<Finger>);
    let mut presses = use_signal(|| 0_u32);
    let last = use_hook(|| Rc::new(std::cell::Cell::new(None::<Instant>)));
    let hold = move |on: bool| {
        if let Some(on_hold) = on_hold {
            on_hold.call(on);
        }
    };
    // Gone with a finger still on it: that drag is over.
    use_drop(move || {
        if finger.peek().is_some_and(|finger| finger.sliding) {
            hold(false);
        }
    });
    let held = finger.read().is_some_and(|finger| finger.sliding);
    let cap = size * 0.61;
    let letters = size
        * match text.chars().count() {
            0..=5 => 0.155,
            6 | 7 => 0.13,
            _ => 0.108,
        };
    rsx! {
        div {
            class: "pf-knob",
            "data-phone-knob": "{id}",
            "data-phone-value": "{text}",
            "data-pointer-capture": "",
            role: "slider",
            aria_label: "{name}",
            aria_valuetext: "{text}",
            onpointerdown: move |event: PointerEvent| {
                event.prevent_default();
                event.stop_propagation();
                if finger.peek().is_some() {
                    return;
                }
                let from = event.client_coordinates();
                let nth = presses.peek().wrapping_add(1);
                presses.set(nth);
                finger.set(Some(Finger { pointer: event.pointer_id(), from: (from.x, from.y), at, sliding: false, nth }));
                let Some(on_type) = on_type else { return };
                spawn(async move {
                    futures_timer::Delay::new(STILL).await;
                    let still = finger.peek().is_some_and(|finger| finger.nth == nth && !finger.sliding);
                    if still {
                        finger.set(None);
                        on_type.call(());
                    }
                });
            },
            onpointermove: move |event: PointerEvent| {
                let Some(mut now) = finger.peek().filter(|finger| finger.pointer == event.pointer_id()) else { return };
                let to = event.client_coordinates();
                let went = (now.from.1 - to.y) + (to.x - now.from.0);
                if now.sliding {
                    on_turn.call((now.at + went / TRAVEL).clamp(0.0, 1.0));
                } else if (to.x - now.from.0).hypot(to.y - now.from.1) > SLOP {
                    // From here, so it doesn't jump by the slop.
                    now.sliding = true;
                    now.from = (to.x, to.y);
                    finger.set(Some(now));
                    hold(true);
                }
            },
            onpointerup: move |event: PointerEvent| {
                let Some(was) = finger.peek().filter(|finger| finger.pointer == event.pointer_id()) else { return };
                finger.set(None);
                if was.sliding {
                    last.set(None);
                    return hold(false);
                }
                if let Some(on_press) = on_press {
                    return on_press.call(());
                }
                let twice = last.take().is_some_and(|before| before.elapsed() <= TWICE);
                match on_reset.filter(|_| twice) {
                    Some(on_reset) => on_reset.call(()),
                    None => last.set(Some(Instant::now())),
                }
            },
            onpointercancel: move |_| {
                let was = finger.write().take();
                if was.is_some_and(|was| was.sliding) {
                    hold(false);
                }
            },
            div { class: "pf-dial", style: "width:{size}px; height:{size * TALL}px;",
                Arc { size, at, from, light: light.clone(), glow: if held { 1.0 } else { glow } }
                div { class: "pf-cap", style: "width:{cap}px; height:{cap}px; left:{(size - cap) / 2.0}px; top:{(size * TALL - cap) / 2.0}px; font-size:{letters}px;", "{text}" }
            }
            span { class: "pf-name", style: "font-size:{caption(size)}px;", "{name}" }
        }
    }
}

/// Its light: a thin ring for all of its travel and a bright one as far as
/// it is turned, which shines (rings wider and fainter, as a blur costs too
/// much on a phone).
#[component]
fn Arc(size: f64, at: f64, from: f64, light: String, glow: f64) -> Element {
    let (middle, cap) = (size / 2.0, size * 0.305);
    let on = |along: f64, r: f64| {
        let turn = (0.75 + 1.5 * along) * std::f64::consts::PI;
        (middle + turn.cos() * r, middle + turn.sin() * r)
    };
    let ring = |a: f64, b: f64, r: f64| {
        let ((x0, y0), (x1, y1)) = (on(a, r), on(b, r));
        let large = u8::from((b - a) * 270.0 > 180.0);
        format!("M{x0:.2} {y0:.2}A{r:.2} {r:.2} 0 {large} 1 {x1:.2} {y1:.2}")
    };
    let (lit, all) = (cap + 2.5, cap + 5.0);
    let (a, b) = (at.min(from), at.max(from));
    let path = (b - a > 0.004).then(|| ring(a, b, lit));
    let (bead_x, bead_y) = on(at, lit);
    let wide = size * 0.038;
    rsx! {
        svg { width: "{size}", height: "{size}", view_box: "0 0 {size} {size}", style: "top:{size * (TALL - 1.0) / 2.0}px;",
            if glow > 0.01 {
                for (n, share) in [(1, 0.5), (2, 0.28), (3, 0.14)] {
                    circle { key: "{n}", cx: "{middle}", cy: "{middle}", r: "{cap + size * 0.055 * f64::from(n)}", fill: "{light}", fill_opacity: "{share * glow * 0.5:.3}" }
                }
            }
            path { d: ring(0.0, 1.0, all), fill: "none", stroke: "#ffffff", stroke_opacity: "0.12", stroke_width: "1.5", stroke_linecap: "round" }
            if let Some(path) = path {
                for (n, more, share) in [(1, 13.0, 0.05), (2, 9.0, 0.09), (3, 5.5, 0.16), (4, 2.5, 0.3)] {
                    path { key: "{n}", d: "{path}", fill: "none", stroke: "{light}", stroke_width: "{wide + more * size / 98.0:.2}", stroke_opacity: "{share}", stroke_linecap: "round" }
                }
                path { d: "{path}", fill: "none", stroke: "{light}", stroke_width: "{wide:.2}", stroke_linecap: "round" }
            }
            circle { cx: "{bead_x:.2}", cy: "{bead_y:.2}", r: "{size * 0.055:.2}", fill: "{light}", fill_opacity: "0.35" }
            circle { cx: "{bead_x:.2}", cy: "{bead_y:.2}", r: "{size * 0.032:.2}", fill: "#ffffff" }
        }
    }
}
