//! The shared timeline on screen: the ruler, the bands and the lanes,
//! painted by the arrangement's canvas, the play cursor over them; the
//! wheel scrolls and zooms (Ctrl) the view this window keeps, and a click
//! seeks. Every gesture's maths is [`crate::gesture`]'s.

use std::rc::Rc;

use arrangement_canvas::{Aim, Camera, Canvas, Lanes};
use dioxus::html::geometry::WheelDelta;
use dioxus::prelude::*;
use timeline::View;

use crate::gesture;

/// The timeline: `lanes` (built by [`crate::lanes`]) in a box that fills
/// its parent, fitted to `end` seconds once it knows its width; `play` is
/// where the play cursor is (fed from the transport), `onseek` told the
/// second a click asks for.
#[component]
pub fn Timeline(
    lanes: ReadSignal<Rc<Lanes>>,
    /// Where the song ends, seconds: what the view is first fitted to.
    end: f64,
    #[props(default)] play: Option<arrangement_canvas::cursor::Play>,
    #[props(default)] onseek: Option<EventHandler<f64>>,
    #[props(default)] style: String,
) -> Element {
    let aim = use_hook(Aim::new);
    let mut view = use_signal(|| View { zoom: 20.0, ..View::default() });
    let mut size = use_signal(|| (0.0f64, 0.0f64));
    let mut fitted = use_signal(|| false);
    let panel = lanes.read().panel;
    // Fitted to the song once the box has a width.
    if !*fitted.peek() && size.peek().0 > panel {
        fitted.set(true);
        let zoom = gesture::fit(end, size.peek().0 - panel);
        view.with_mut(|view| view.zoom = zoom);
    }
    let now = view.read().clone();
    aim.set(Camera { scroll: now.scroll, zoom: now.zoom, top: now.top, width: (size.peek().0 - panel).max(0.0), height: size.peek().1, rows: 1.0 });
    let camera = aim.get();
    rsx! {
        div {
            "data-timeline": "",
            "data-zoom": "{now.zoom}",
            "data-scroll": "{now.scroll}",
            style: "position:relative; width:100%; height:100%; overflow:hidden; {style}",
            onclick: move |evt: MouseEvent| {
                let at = evt.element_coordinates();
                let (Some(camera), Some(onseek)) = (camera, onseek) else { return };
                if at.x > panel {
                    onseek.call(gesture::seconds_at(&camera, at.x - panel));
                }
            },
            onwheel: move |evt: WheelEvent| {
                evt.prevent_default();
                let notches = match evt.delta() {
                    WheelDelta::Lines(lines) => (lines.y, lines.x),
                    WheelDelta::Pixels(px) => (px.y / gesture::NOTCH_PX, px.x / gesture::NOTCH_PX),
                    WheelDelta::Pages(pages) => (pages.y * 10.0, pages.x * 10.0),
                };
                let x = evt.element_coordinates().x - panel;
                let held = evt.modifiers();
                let current = view.peek().clone();
                if let Some(action) = gesture::wheel(&current, x.max(0.0), notches, held.ctrl() || held.meta()) {
                    view.set(gesture::moved(&current, &action));
                }
            },
            Canvas {
                lanes,
                aim: aim.clone(),
                play,
                onsize: move |now: (f64, f64)| size.set(now),
                style: "width:100%; height:100%;",
            }
        }
    }
}
