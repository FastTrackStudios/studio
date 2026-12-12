//! The arrangement on screen: a transport row (play or pause, loop the
//! section, zoom out, in and fit, the clock), the shared timeline under it.
//! Its colours are CSS variables an app sets (`--sa-*`), each with a dark
//! default, so Ignition's Console and Signal's tokens both dress it.

use std::rc::Rc;

use arrangement_canvas::Play;
use dioxus::prelude::*;
use theme::current::use_look;
use timeline::View;
use timeline_lanes::{Layout, Timeline};

use crate::{Arrangement, Ask, ZOOM_STEP, clock, followed, loop_press, zoomed};

const STYLE: &str = "
.sa { display:flex; flex-direction:column; min-height:0; height:100%; background:var(--sa-ground, #101010); color:var(--sa-ink, #e8e2d6); border-radius:8px; overflow:hidden; }
.sa-bar { display:flex; align-items:center; gap:6px; padding:6px 8px; flex:none; border-bottom:1px solid var(--sa-line, #2a2a2a); font:600 12px/1 system-ui, sans-serif; }
.sa-bar button { min-width:30px; height:28px; padding:0 9px; border-radius:6px; border:1px solid var(--sa-line, #2a2a2a); background:var(--sa-button, #1b1b1b); color:inherit; font:inherit; cursor:pointer; }
.sa-bar button.on { background:var(--sa-accent, #f0a020); color:var(--sa-on-accent, #111); border-color:transparent; }
.sa-bar .sa-gap { flex:1; }
.sa-bar .sa-clock { font-variant-numeric:tabular-nums; color:var(--sa-dim, #9a9488); min-width:56px; text-align:right; }
.sa-lanes { position:relative; flex:1; min-height:0; }
";

/// The arrangement: `arrangement` drawn (made by [`Arrangement::of`]),
/// the play cursor at `position` seconds, `playing` and `looping` as the
/// transport says; every press an [`Ask`] to `on_ask`.
#[component]
pub fn SongArrangement(
    arrangement: ReadSignal<Rc<Arrangement>>,
    position: ReadSignal<f64>,
    playing: bool,
    #[props(default)] looping: Option<(f64, f64)>,
    on_ask: EventHandler<Ask>,
    /// The lanes' name panel width, pixels.
    #[props(default = 112.0)]
    panel: f64,
) -> Element {
    let look = use_look();
    // What the canvas paints, made again when the arrangement changes (a
    // signal, not a memo: what's painted has no equality). Never read here:
    // the canvas follows it itself.
    let paint = move |look: &theme::look::Look, shown: &Arrangement| Rc::new(timeline_lanes::lanes(look, &shown.song, &shown.lanes, Layout { panel, ..Layout::default() }));
    let mut painted = {
        let look = look.clone();
        use_signal(move || paint(&look, &arrangement.peek()))
    };
    use_effect(move || {
        let made = paint(&look, &arrangement.read());
        painted.set(made);
    });
    let play = use_hook(Play::new);
    let mut view = use_signal(|| None::<View>);
    let mut width = use_signal(|| 0.0f64);
    // The cursor fed from the transport, and the view paged on with it.
    {
        let play = play.clone();
        use_effect(move || {
            let at = position();
            play.report(at, web_time::Instant::now());
            let next = followed(view.peek().as_ref(), *width.peek(), at);
            if let Some(next) = next {
                view.set(Some(next));
            }
        });
    }
    let end = arrangement.peek().end();
    let mut zoom = move |factor: f64| {
        let next = zoomed(view.peek().as_ref(), end, *width.peek(), factor, *position.peek());
        view.set(Some(next));
    };
    let looped = looping.is_some();
    rsx! {
        style { {STYLE} }
        div { class: "sa", "data-song-arrangement": "",
            div { class: "sa-bar",
                button {
                    class: if playing { "on" } else { "" },
                    title: if playing { "Pause" } else { "Play" },
                    "data-arrangement-press": "play",
                    onclick: move |_| on_ask.call(if playing { Ask::Pause } else { Ask::Play }),
                    if playing { "❚❚" } else { "▶" }
                }
                button {
                    class: if looped { "on" } else { "" },
                    title: if looped { "Stop looping" } else { "Loop the section under the playhead" },
                    "data-arrangement-press": "loop",
                    onclick: move |_| {
                        if let Some(ask) = loop_press(&arrangement.peek().song, *position.peek(), looping) {
                            on_ask.call(ask);
                        }
                    },
                    "Loop"
                }
                span { class: "sa-gap" }
                button { title: "Zoom out", "data-arrangement-press": "zoom-out", onclick: move |_| zoom(1.0 / ZOOM_STEP), "−" }
                button { title: "Zoom in", "data-arrangement-press": "zoom-in", onclick: move |_| zoom(ZOOM_STEP), "+" }
                button { title: "The whole song", "data-arrangement-press": "fit", onclick: move |_| view.set(None), "Fit" }
                span { class: "sa-clock", "data-arrangement-clock": "", {clock(position())} }
            }
            div { class: "sa-lanes",
                Timeline {
                    lanes: painted,
                    end,
                    play: Some(play.clone()),
                    onseek: move |at: f64| on_ask.call(Ask::Seek(at)),
                    view: Some(view),
                    onwidth: move |now: f64| width.set(now),
                }
            }
        }
    }
}
