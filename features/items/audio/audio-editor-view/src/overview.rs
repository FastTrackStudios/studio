//! The strip over the lanes: the whole song, where its hits are thickest,
//! the places worth a listen, and the stretch on show as a window to drag.

use std::cell::{Cell, RefCell};
use std::hash::{Hash as _, Hasher as _};
use std::rc::Rc;

use audio_editor::{Camera, Extent};
use audio_editor_canvas::{Aim, Held, Inks, Layered, Live, Painter};
use dioxus::html::input_data::MouseButton;
use dioxus::prelude::*;
use peniko::kurbo::{BezPath, Rect, Shape as _};
use peniko::{Brush, Color, Fill};

use crate::model::overview::{Crowd, FINGER, Grip, MOUSE, Strip};

/// How tall the strip is: a finger's.
pub const TALL: f64 = 32.0;

/// What the strip draws, but for the camera and the playhead.
#[derive(Clone, Default, PartialEq)]
pub struct Drawn {
    pub crowd: Rc<Crowd>,
    pub inks: Option<Inks>,
}

/// The strip, as wide as it's given; `onlook` is told where to look and
/// `onwide` how wide it is.
#[component]
pub fn Overview(
    drawn: Held<Drawn>,
    aim: Aim,
    live: Held<Live>,
    extent: Rc<Cell<Option<Extent>>>,
    onlook: EventHandler<Camera>,
    onwide: EventHandler<f64>,
) -> Element {
    let wide = use_hook(|| Rc::new(Cell::new(0.0f64)));
    let painter = {
        let (aim, extent) = (aim.clone(), extent.clone());
        use_hook(move || painter(drawn, aim, live, extent))
    };
    let grip = use_hook(|| Rc::new(RefCell::new(Grip::default())));
    // The pointer that holds it, and the strip's left edge on the page.
    let holder = use_hook(|| Rc::new(Cell::new((0i32, 0.0f64))));
    let began = use_hook(web_time::Instant::now);
    let strip = {
        let wide = wide.clone();
        move || {
            Some(Strip {
                wide: wide.get(),
                extent: extent.get()?,
            })
            .filter(|strip| strip.wide > 0.0)
        }
    };
    let pressed = {
        let (grip, holder, strip) = (grip.clone(), holder.clone(), strip.clone());
        move |event: PointerEvent| {
            let mouse = event.pointer_type() == "mouse";
            if mouse && event.trigger_button() != Some(MouseButton::Primary) {
                return;
            }
            if !mouse {
                event.prevent_default();
            }
            let (Some(strip), Some(camera)) = (strip(), aim.with(|camera| *camera)) else {
                return;
            };
            let x = event.element_coordinates().x;
            holder.set((event.pointer_id(), event.client_coordinates().x - x));
            let now = began.elapsed().as_secs_f64() * 1000.0;
            let next = grip.borrow_mut().press(x, now, if mouse { MOUSE } else { FINGER }, camera, &strip);
            if let Some(next) = next {
                onlook.call(next);
            }
        }
    };
    let moved = {
        let (grip, holder) = (grip.clone(), holder.clone());
        move |event: PointerEvent| {
            let (id, left) = holder.get();
            if event.pointer_id() != id {
                return;
            }
            // Let go of outside the page.
            if event.pointer_type() == "mouse" && event.held_buttons().is_empty() {
                grip.borrow_mut().lift();
                return;
            }
            let Some(strip) = strip() else { return };
            let next = grip.borrow_mut().slide(event.client_coordinates().x - left, &strip);
            if let Some(next) = next {
                onlook.call(next);
            }
        }
    };
    let let_go = move |event: PointerEvent| {
        if event.pointer_id() == holder.get().0 {
            grip.borrow_mut().lift();
        }
    };
    let gone = let_go.clone();
    rsx! {
        div {
            "data-overview": "",
            "data-pointer-capture": "",
            "aria-label": "Overview",
            style: "position:relative; flex:none; height:{TALL}px; overflow:hidden; touch-action:none; cursor:default;",
            onpointerdown: pressed,
            onpointermove: moved,
            onpointerup: let_go,
            onpointercancel: gone,
            Layered {
                painter,
                onsize: move |(now, _): (f64, f64)| {
                    wide.set(now);
                    onwide.call(now);
                },
            }
        }
    }
}

/// The song's shapes as last made, and what of.
struct Shapes {
    crowd: Rc<Crowd>,
    size: (f64, f64),
    bins: BezPath,
    places: BezPath,
}

fn painter(drawn: Held<Drawn>, aim: Aim, live: Held<Live>, extent: Rc<Cell<Option<Extent>>>) -> Painter {
    let stamp = {
        let (drawn, aim, live, extent) = (drawn.clone(), aim.clone(), live.clone(), extent.clone());
        move || {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            (drawn.version(), aim.version(), live.version()).hash(&mut hasher);
            extent
                .get()
                .map(|extent| [extent.width, extent.start, extent.end].map(f64::to_bits))
                .hash(&mut hasher);
            hasher.finish()
        }
    };
    let kept = RefCell::new(None::<Shapes>);
    Painter {
        stamp: Rc::new(stamp),
        paint: Rc::new(move |size, at, canvas| {
            let Drawn { crowd, inks: Some(inks) } = drawn.with(Clone::clone) else {
                return;
            };
            let mut kept = kept.borrow_mut();
            let shapes = match kept.take() {
                Some(shapes) if Rc::ptr_eq(&shapes.crowd, &crowd) && shapes.size == size => shapes,
                _ => shapes(crowd, size),
            };
            let (wide, tall) = size;
            let mut fill = |color: Color, shape: &BezPath| canvas.fill(at, Fill::NonZero, &Brush::Solid(color), None, shape);
            fill(inks.head, &boxed(0.0, 0.0, wide, tall));
            fill(inks.text_dim.multiply_alpha(0.6), &shapes.bins);
            if let Some((extent, camera)) = extent.get().zip(aim.with(|camera| *camera)) {
                let strip = Strip { wide, extent };
                let (a, b) = strip.window(&camera);
                fill(inks.accent.multiply_alpha(0.22), &boxed(a, 0.0, b, tall));
                fill(inks.accent, &boxed(a, 0.0, a + 2.0, tall));
                fill(inks.accent, &boxed(b - 2.0, 0.0, b, tall));
                let x = strip.x_of(live.with(|live| live.playhead));
                fill(inks.playhead.multiply_alpha(0.7), &boxed(x, 0.0, x + 1.0, tall));
            }
            fill(inks.text, &shapes.places);
            fill(inks.rule, &boxed(0.0, tall - 1.0, wide, tall));
            *kept = Some(shapes);
        }),
    }
}

fn boxed(x0: f64, y0: f64, x1: f64, y1: f64) -> BezPath {
    Rect::new(x0, y0, x1, y1).to_path(0.1)
}

/// The hits as bars from the foot, the places as marks at the top.
fn shapes(crowd: Rc<Crowd>, size: (f64, f64)) -> Shapes {
    let (wide, tall) = size;
    let step = wide / crowd.bins.len().max(1) as f64;
    // A gap between two once there's room for one.
    let gap = if step >= 3.0 { 1.0 } else { 0.0 };
    let (mut bins, mut places) = (BezPath::new(), BezPath::new());
    for (n, bin) in crowd.bins.iter().enumerate().filter(|(_, bin)| **bin > 0.0) {
        let x = n as f64 * step;
        let high = (f64::from(*bin) * (tall - 10.0)).max(1.5);
        bins.extend(Rect::new(x, tall - 1.0 - high, x + step - gap, tall - 1.0).path_elements(0.1));
    }
    for part in &crowd.places {
        let x = part * wide;
        places.extend(Rect::new(x - 1.0, 0.0, x + 1.0, 7.0).path_elements(0.1));
    }
    Shapes { crowd, size, bins, places }
}
