//! The song on one strip: its sections, where most plays, the playhead and
//! the stretch the arrangement shows. That stretch dragged scrolls the
//! arrangement, up nearer and down further; by an edge, it's longer or
//! shorter. A click looks there, a double click plays from there: a stray
//! click never moves the transport.
//!
//! What each gesture asks for is [`model`]'s; the arrangement's own view
//! says what's on show, and moves.

pub mod model;
#[cfg(test)]
mod tests;

pub use model::{Ask, Stretch};

use dioxus::html::geometry::WheelDelta;
use dioxus::html::input_data::MouseButton;
use dioxus::prelude::*;
use model::{COLUMNS, FINGER, Grip, MOUSE, Strip};
use progress_view_model::Section;
use project::ProjectState;

/// How tall the strip is, px.
pub const TALL: f64 = 24.0;
/// A wheel's one line, px.
const NOTCH: f64 = 40.0;

/// What the strip draws of a song: made again only when the song changes.
#[derive(Debug, Clone, PartialEq)]
pub struct Drawn {
    length: f64,
    sections: Vec<Section>,
    /// Where most plays, as an SVG path.
    busy: String,
}

impl Drawn {
    #[must_use]
    pub fn of(project: &ProjectState) -> Drawn {
        let length = model::length(project);
        Drawn {
            length,
            sections: progress_view_model::song(project).sections,
            busy: model::path(&model::busy(project, length)),
        }
    }
}

/// Someone else, and the stretch their arrangement shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Elsewhere {
    pub key: String,
    pub name: String,
    pub initials: String,
    /// Their colour, as CSS.
    pub colour: String,
    pub shown: Stretch,
}

/// The strip of a song, `shown` on show and the playhead at `playhead`
/// seconds; each gesture's ask goes to `onask`.
#[component]
pub fn Overview(
    drawn: ReadSignal<Drawn>,
    shown: ReadSignal<Stretch>,
    others: ReadSignal<Vec<Elsewhere>>,
    playhead: ReadSignal<f32>,
    onask: EventHandler<Ask>,
) -> Element {
    let mut wide = use_signal(|| 0.0_f64);
    let mut grip = use_signal(Grip::default);
    // The pointer that holds it, and where the strip is on the page.
    let mut holder = use_signal(|| (0_i32, (0.0_f64, 0.0_f64)));
    let began = use_hook(web_time::Instant::now);
    let now = move || began.elapsed().as_secs_f64() * 1000.0;
    let strip = move || Strip {
        wide: *wide.peek(),
        length: drawn.peek().length,
    };
    let ask = move |asked: Option<Ask>| {
        if let Some(asked) = asked {
            onask.call(asked);
        }
    };
    let Drawn { length, sections, busy } = &*drawn.read();
    let length = *length;
    // Along the song (which may start later than the strip), as a part of it.
    let part = |at: f64| at / length * 100.0;
    rsx! {
        div {
            "data-arrangement-overview": "",
            "data-pointer-capture": "",
            "aria-label": "Overview",
            style: "position:relative; flex:0 0 auto; height:{TALL}px; overflow:hidden; touch-action:none; cursor:default; background:#16171a; border-bottom:1px solid #2a2c31; box-sizing:border-box;",
            onresize: move |event| {
                if let Ok(size) = event.get_content_box_size() && size.width > 0.0 && *wide.peek() != size.width {
                    wide.set(size.width);
                }
            },
            onpointerdown: move |event: PointerEvent| {
                let mouse = event.pointer_type() == "mouse";
                if mouse && event.trigger_button() != Some(MouseButton::Primary) {
                    return;
                }
                event.stop_propagation();
                let (on, page) = (event.element_coordinates(), event.client_coordinates());
                holder.set((event.pointer_id(), (page.x - on.x, page.y - on.y)));
                let slop = if mouse { MOUSE } else { FINGER };
                let asked = grip.write().press(strip(), *shown.peek(), (on.x, on.y), slop, now());
                ask(asked);
            },
            onpointermove: move |event: PointerEvent| {
                let (id, (left, top)) = *holder.peek();
                if event.pointer_id() != id || !grip.peek().holds() {
                    return;
                }
                // Let go of outside the page.
                if event.pointer_type() == "mouse" && event.held_buttons().is_empty() {
                    grip.write().lift();
                    return;
                }
                let at = event.client_coordinates();
                let asked = grip.write().drag(strip(), (at.x - left, at.y - top));
                ask(asked);
            },
            onpointerup: move |event: PointerEvent| {
                let (id, (left, _)) = *holder.peek();
                if event.pointer_id() == id {
                    let asked = grip.write().release(strip(), event.client_coordinates().x - left, now());
                    ask(asked);
                }
            },
            onpointercancel: move |_| grip.write().lift(),
            onwheel: move |event: WheelEvent| {
                event.prevent_default();
                event.stop_propagation();
                let lines = match event.delta() {
                    WheelDelta::Lines(by) => by.x + by.y,
                    WheelDelta::Pixels(by) => (by.x + by.y) / NOTCH,
                    WheelDelta::Pages(by) => (by.x + by.y) * 8.0,
                };
                let held = event.modifiers();
                let x = event.element_coordinates().x;
                onask.call(Ask::Look(model::wheel(strip(), *shown.peek(), x, lines, held.ctrl() || held.meta())));
            },
            for (at, section) in sections.iter().enumerate() {
                div {
                    key: "{at}",
                    "data-overview-section": "{section.name}",
                    title: "{section.name}",
                    style: "position:absolute; top:0; bottom:0; left:{part(section.start)}%; width:{part(section.end - section.start)}%; background:{section.colour}; opacity:0.42; border-left:1px solid #16171a; box-sizing:border-box; pointer-events:none;",
                }
            }
            svg {
                view_box: "0 0 {COLUMNS} 1",
                preserve_aspect_ratio: "none",
                style: "position:absolute; left:0; bottom:0; width:100%; height:70%; pointer-events:none;",
                path { d: "{busy}", fill: "#e8e9ec", fill_opacity: "0.34" }
            }
            Others { others, length }
            Shown { shown, length }
            Playhead { playhead, length }
        }
    }
}

/// Where everyone else looks, each in their colour with their initials: a
/// leaf of its own, as they move without this window.
#[component]
fn Others(others: ReadSignal<Vec<Elsewhere>>, length: f64) -> Element {
    let at = |seconds: f64| (seconds / length * 100.0).clamp(0.0, 100.0);
    rsx! {
        for Elsewhere { key, name, initials, colour, shown } in others() {
            div {
                key: "{key}",
                "data-overview-other": "{name}",
                style: "position:absolute; top:2px; bottom:2px; left:{at(shown.from)}%; width:{at(shown.to) - at(shown.from)}%; min-width:3px; box-sizing:border-box; border:1px solid {colour}; border-radius:3px; pointer-events:none;",
                div { style: "position:absolute; right:1px; bottom:0; font-size:8px; line-height:10px; font-weight:700; color:{colour};", "{initials}" }
            }
        }
    }
}

/// The stretch on show: a leaf of its own, as the view moves with every
/// scroll.
#[component]
fn Shown(shown: ReadSignal<Stretch>, length: f64) -> Element {
    let Stretch { from, to } = shown();
    let (left, right) = ((from / length * 100.0).min(100.0), (to / length * 100.0).min(100.0));
    rsx! {
        div {
            "data-overview-shown": "",
            style: "position:absolute; top:0; bottom:0; left:{left}%; width:{right - left}%; min-width:3px; box-sizing:border-box; border:1px solid #ffffff; border-radius:3px; background:rgba(255,255,255,0.14); pointer-events:none;",
        }
    }
}

/// The playhead: a leaf of its own, as it moves with every frame.
#[component]
fn Playhead(playhead: ReadSignal<f32>, length: f64) -> Element {
    // A tenth of a percent is under a pixel of most strips.
    let part = use_memo(use_reactive!(|length| {
        ((f64::from(playhead()) / length * 1000.0).round() / 10.0).clamp(0.0, 100.0)
    }));
    rsx! {
        div {
            "data-overview-playhead": "",
            style: "position:absolute; top:0; bottom:0; left:{part}%; width:1px; background:#ff5a52; pointer-events:none;",
        }
    }
}
