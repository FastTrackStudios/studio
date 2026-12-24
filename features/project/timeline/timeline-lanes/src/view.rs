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

/// A click on the timeline, right of the panel: the second under it, the
/// lane under it (an index into the lanes it was built from; none over the
/// ruler and the bands) and where it was, in the timeline's pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Press {
    pub seconds: f64,
    pub lane: Option<usize>,
    pub x: f64,
    pub y: f64,
}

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
    /// Told each click with the lane it's on, as well as `onseek`.
    #[props(default)]
    onpress: Option<EventHandler<Press>>,
    #[props(default)] style: String,
    /// The view, when its owner moves it too (zoom buttons, following the
    /// playhead); none: this timeline's own. `None` inside: fitted.
    #[props(default)]
    view: Option<Signal<Option<View>>>,
    /// Told the lanes' width (right of the panel) when layout changes it.
    #[props(default)]
    onwidth: Option<EventHandler<f64>>,
) -> Element {
    let aim = use_hook(Aim::new);
    // The view as the wheel moved it; none: the song fitted to the box.
    let own = use_signal(|| None::<View>);
    let mut moved = view.unwrap_or(own);
    let mut size = use_signal(|| (0.0f64, 0.0f64));
    // Peeked: the canvas follows the lanes itself, and a signal read both
    // here and in the canvas below re-rendered the two without end.
    let panel = lanes.peek().panel;
    let (width, height) = *size.read();
    let now = moved.read().clone().unwrap_or_else(|| View {
        zoom: gesture::fit(end, width - panel),
        ..View::default()
    });
    aim.set(Camera {
        scroll: now.scroll,
        zoom: now.zoom,
        top: now.top,
        width: (width - panel).max(0.0),
        height,
        rows: 1.0,
    });
    let camera = aim.get();
    rsx! {
        div {
            "data-timeline": "",
            "data-zoom": "{now.zoom}",
            "data-scroll": "{now.scroll}",
            "data-width": "{width}",
            style: "position:relative; width:100%; height:100%; overflow:hidden; {style}",
            onclick: move |evt: MouseEvent| {
                let at = evt.element_coordinates();
                let Some(camera) = camera else { return };
                if at.x > panel {
                    let seconds = gesture::seconds_at(&camera, at.x - panel);
                    if let Some(onseek) = onseek {
                        onseek.call(seconds);
                    }
                    if let Some(onpress) = onpress {
                        let lane = gesture::row_at(&lanes.peek(), camera.top, at.y);
                        onpress.call(Press { seconds, lane, x: at.x, y: at.y });
                    }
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
                let current = moved.peek().clone().unwrap_or_else(|| View { zoom: gesture::fit(end, size.peek().0 - panel), ..View::default() });
                if let Some(action) = gesture::wheel(&current, x.max(0.0), notches, held.ctrl() || held.meta()) {
                    moved.set(Some(gesture::moved(&current, &action)));
                }
            },
            Canvas {
                lanes,
                aim: aim.clone(),
                play,
                // Told the size layout gave it, from its render: set after it.
                onsize: move |now: (f64, f64)| {
                    spawn(async move {
                        if *size.peek() != now {
                            size.set(now);
                            if let Some(onwidth) = onwidth {
                                onwidth.call((now.0 - panel).max(0.0));
                            }
                        }
                    });
                },
                style: "width:100%; height:100%;",
            }
        }
    }
}
