//! The arrangement on screen: a transport row (play or pause, loop the
//! section, zoom out, in and fit, the clock), the shared timeline under it.
//! Its colours are CSS variables an app sets (`--sa-*`), each with a dark
//! default, so Ignition's Console and Signal's tokens both dress it.

use std::rc::Rc;

use arrangement_canvas::Play;
use dioxus::prelude::*;
use theme::current::use_look;
use timeline::View;
use timeline_lanes::{Layout, Press, Timeline};

use crate::{Arrangement, Ask, NUDGE_FIRST, ZOOM_STEP, clock, followed, loop_press, next_nudge, section_step, zoomed};

const STYLE: &str = "
.sa { outline:none; display:flex; flex-direction:column; min-height:0; height:100%; background:var(--sa-ground, #101010); color:var(--sa-ink, #e8e2d6); border-radius:8px; overflow:hidden; }
.sa-bar { display:flex; align-items:center; gap:6px; padding:6px 8px; flex:none; border-bottom:1px solid var(--sa-line, #2a2a2a); font:600 12px/1 system-ui, sans-serif; }
.sa-bar button { display:inline-flex; align-items:center; justify-content:center; min-width:30px; height:28px; padding:0 9px; border-radius:6px; border:1px solid var(--sa-line, #2a2a2a); background:var(--sa-button, #1b1b1b); color:inherit; font:inherit; cursor:pointer; }
.sa-bar button.on { background:var(--sa-accent, #f0a020); color:var(--sa-on-accent, #111); border-color:transparent; }
.sa-bar .sa-gap { flex:1; }
.sa-bar .sa-sep { width:1px; height:18px; background:var(--sa-line, #2a2a2a); margin:0 4px; }
.sa-bar .sa-word { color:var(--sa-dim, #9a9488); font-weight:600; }
.sa-bar button.sa-amount { min-width:56px; font-variant-numeric:tabular-nums; }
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
    #[props(default)] looping: bool,
    on_ask: EventHandler<Ask>,
    /// The lanes' name panel width, pixels.
    #[props(default = 112.0)]
    panel: f64,
    /// Where the nudges have put it, in words (`+40 ms`), when the app keeps one.
    #[props(default)]
    nudged: Option<String>,
    /// Whether the app loops a section and nudges its lights: without, the
    /// bar has neither.
    #[props(default = true)]
    loops_and_nudges: bool,
    /// Its own keys ([`crate::keys`]: the shipped profile's arrangement
    /// bindings), for an app with no keymap of its own; else (Ignition in
    /// Studio's window) the window's keymap takes them as they bubble on.
    #[props(default)]
    keys: bool,
    /// A click on a lane (an index into the arrangement's lanes: 0 is the
    /// reference) told here instead of seeking; none: every click seeks.
    #[props(default)]
    on_lane: Option<EventHandler<Press>>,
) -> Element {
    let mut nudge = use_signal(|| NUDGE_FIRST);
    let look = use_look();
    // What the canvas paints, made again when the arrangement changes (a
    // signal, not a memo: what's painted has no equality). Never read here:
    // the canvas follows it itself.
    let paint = move |look: &theme::look::Look, shown: &Arrangement| {
        Rc::new(timeline_lanes::lanes(
            look,
            &shown.song,
            &shown.lanes,
            Layout {
                panel,
                ..Layout::default()
            },
        ))
    };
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
    let looped = looping;
    // A key sequence's first keys (`z` of `z z`), while it's waiting.
    let mut pending = use_signal(Vec::<key_bindings::Chord>::new);
    let keymap = use_hook(|| Rc::new(crate::keys::Keymap::shipped()));
    let on_key = move |event: KeyboardEvent| {
        if !keys {
            return;
        }
        let held = event.modifiers();
        let Some(chord) = crate::keys::chord(&event.key().to_string(), held.ctrl(), held.alt(), held.shift(), held.meta()) else {
            return;
        };
        let mut sequence = pending.peek().clone();
        sequence.push(chord);
        match keymap.pressed(&sequence) {
            crate::keys::Pressed::Wait => {
                event.prevent_default();
                pending.set(sequence);
            }
            crate::keys::Pressed::Nothing => pending.set(Vec::new()),
            crate::keys::Pressed::Command(command) => {
                event.prevent_default();
                pending.set(Vec::new());
                let answer = {
                    let shown = arrangement.peek();
                    crate::keys::answer(command, &shown.song, shown.end(), *position.peek(), playing, looping)
                };
                match answer {
                    Some(crate::keys::Answer::Ask(ask)) => on_ask.call(ask),
                    Some(crate::keys::Answer::Zoom(factor)) => zoom(factor),
                    Some(crate::keys::Answer::Fit) => view.set(None),
                    None => {}
                }
            }
        }
    };
    // Keys land here once it's pressed anywhere (a bar button included,
    // so Space isn't that button's): the app's keymap takes them as they
    // bubble on (Space plays and stops, the arrows, markers, undo).
    let mut root = use_signal(|| None::<Rc<MountedData>>);
    let take_focus = move || {
        if let Some(mounted) = root.peek().clone() {
            spawn(async move {
                let _ = mounted.set_focus(true).await; // A host that can't focus leaves keys where they were.
            });
        }
    };
    rsx! {
        style { {STYLE} }
        div { class: "sa", "data-song-arrangement": "", tabindex: "0",
            onmounted: move |event: MountedEvent| root.set(Some(event.data())),
            onpointerup: move |_| take_focus(),
            onkeydown: on_key,
            div { class: "sa-bar",
                button { title: "The section before", "data-arrangement-press": "section-back",
                    onclick: move |_| {
                        if let Some(at) = section_step(&arrangement.peek().song, *position.peek(), -1) {
                            on_ask.call(Ask::Seek(at));
                        }
                    },
                    svg { width: "14", height: "14", view_box: "0 0 24 24", fill: "currentColor", path { d: "M6 5h2.5v14H6zM20 5v14L9.5 12z" } }
                }
                button {
                    class: if playing { "on" } else { "" },
                    title: if playing { "Pause" } else { "Play" },
                    "data-arrangement-press": "play",
                    onclick: move |_| on_ask.call(if playing { Ask::Pause } else { Ask::Play }),
                    svg { key: "{playing}", width: "14", height: "14", view_box: "0 0 24 24", fill: "currentColor",
                        path { d: if playing { "M6 5h4v14H6zM14 5h4v14h-4z" } else { "M7 5v14l12-7z" } }
                    }
                }
                button { title: "The section after", "data-arrangement-press": "section-forward",
                    onclick: move |_| {
                        if let Some(at) = section_step(&arrangement.peek().song, *position.peek(), 1) {
                            on_ask.call(Ask::Seek(at));
                        }
                    },
                    svg { width: "14", height: "14", view_box: "0 0 24 24", fill: "currentColor", path { d: "M15.5 5H18v14h-2.5zM4 5l10.5 7L4 19z" } }
                }
                if loops_and_nudges {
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
                    span { class: "sa-sep" }
                    span { class: "sa-word", "Nudge" }
                    button { title: "The lights earlier by the nudge", "data-arrangement-press": "nudge-earlier", onclick: move |_| on_ask.call(Ask::Nudge { ms: -nudge() }), "◀" }
                    button { class: "sa-amount", title: "The nudge's size (press for the next)", "data-arrangement-press": "nudge-amount", onclick: move |_| nudge.set(next_nudge(nudge())), "{nudge:.0} ms" }
                    button { title: "The lights later by the nudge", "data-arrangement-press": "nudge-later", onclick: move |_| on_ask.call(Ask::Nudge { ms: nudge() }), "▶" }
                    if let Some(nudged) = nudged {
                        span { class: "sa-word", "data-arrangement-nudged": "", "{nudged}" }
                    }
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
                    onpress: move |press: Press| match (on_lane, press.lane) {
                        (Some(on_lane), Some(_)) => on_lane.call(press),
                        _ => on_ask.call(Ask::Seek(press.seconds)),
                    },
                    view: Some(view),
                    onwidth: move |now: f64| width.set(now),
                }
            }
        }
    }
}
