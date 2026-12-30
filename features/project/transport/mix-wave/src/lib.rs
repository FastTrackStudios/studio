//! The mix as it plays: its waveform glides under a line that stays in the
//! middle and fades out at both edges. A press goes to a place, and a finger
//! along it moves the song under the line, there once it lets go.
//!
//! The host draws a [`MixWave`] over its song and puts in it what travels
//! with the wave: anything at a moment ([`Travels`]: a pin, a name), and a
//! stretch of the song lit ([`Lit`]). The rules are plain functions:
//! [`glide`] (which moment is where, what a finger does) and [`shape`] (how
//! loud the mix is, from its recordings).

#![forbid(unsafe_code)]

pub mod glide;
mod sections;
pub mod shape;

use std::fmt::Write as _;
use std::sync::Arc;

use dioxus::prelude::*;
use glide::{Finger, View};
use media::{MediaId, MediaPeaks};
use project::ProjectState;

const STYLE: &str = include_str!("../assets/wave.css");

/// Px a second, where the host doesn't say: a phone shows the better part of
/// a minute.
pub const SCALE: f64 = 8.0;
/// Its bars, px from one to the next, and half of one's width.
const GAP: f64 = 3.5;
const HALF_BAR: f64 = 1.1;
/// Half the shortest bar, px: silence is seen to be silence.
const SILENCE: f64 = 1.5;
/// Under the wave, px: the line's end.
const UNDER: f64 = 8.0;

/// What the recordings look like: the host's, asked for as they're drawn.
#[derive(Clone, Copy, PartialEq)]
pub struct Shapes {
    pub of: Callback<MediaId, Option<Arc<MediaPeaks>>>,
    /// Counts up as more are known.
    pub version: ReadSignal<u64>,
}

/// What of the song is on the wave now, for what travels with it (in context).
#[derive(Clone, Copy, PartialEq)]
struct Glides(Memo<View>);

/// The wave of `project`'s mix, `width` by `height` px, `top` of them left
/// free over it for what travels, and the times under it.
#[component]
pub fn MixWave(
    project: ReadSignal<ProjectState>,
    /// Where the song is, seconds.
    playhead: ReadSignal<f64>,
    /// Where a finger on the wave has it, while one does: the host's, which
    /// may show it elsewhere too.
    finger: Signal<Option<f64>>,
    /// None where nobody can say: then it's drawn as long as it is, and flat.
    shapes: Option<Shapes>,
    width: f64,
    height: f64,
    #[props(default)] top: f64,
    /// Px a second.
    #[props(default = SCALE)]
    scale: f64,
    /// The song to these seconds.
    on_go: Callback<f64>,
    /// These seconds pressed; the song goes there where the host doesn't say.
    #[props(default)]
    on_press: Option<Callback<f64>>,
    /// Colour and label sections, with this colour for those without one.
    #[props(default)]
    section_colour: Option<String>,
    /// What travels with it.
    #[props(default)]
    children: Element,
) -> Element {
    let mut finger = finger;
    let mut down = use_signal(|| None::<Finger>);
    let song = use_memo(move || progress_view_model::song(&project.read()));
    let view = use_memo(use_reactive!(|width, scale| {
        let at = finger().unwrap_or_else(|| playhead());
        let song = song.read();
        View::new((song.start, song.end), at, width, scale)
    }));
    use_context_provider(|| Glides(view));
    let labels = section_colour.is_some() && !song.read().sections.is_empty();
    let mut section_start = use_signal(|| None::<f64>);
    let mut let_go = move |up: bool| {
        // No press began here (a mouse passing over): the host's own is its.
        if down.peek().is_none() {
            return;
        }
        let (was, to) = (down.write().take(), finger.write().take());
        let Some(was) = was.filter(|_| up) else { return };
        if !was.slides() {
            if let Some(start) = *section_start.peek() {
                on_go.call(start);
            } else {
                on_press.unwrap_or(on_go).call(was.on);
            }
        } else if let Some(to) = to {
            on_go.call(to);
        }
    };
    let (start, end) = (song.read().start, song.read().end);
    rsx! {
        style { {STYLE} }
        div { class: "mw", "data-mix-wave": "", role: "slider", aria_label: "Through the song",
            onpointerdown: move |event: PointerEvent| {
                if down.peek().is_none() {
                    let on = view.peek().second(event.element_coordinates().x);
                    let in_names = labels && (height..height + 26.).contains(&event.element_coordinates().y);
                    let start = in_names.then(|| {
                        let song = song.peek();
                        progress_view_model::current(&song, on).map(|n| song.sections[n].start)
                    }).flatten();
                    section_start.set(start);
                    down.set(Some(Finger::new(event.pointer_id(), event.client_coordinates().x, on)));
                }
            },
            onpointermove: move |event| {
                let Some(mut now) = down.peek().filter(|down| down.pointer == event.pointer_id()) else { return };
                let to = now.moved(&view.peek(), event.client_coordinates().x);
                if to.is_some() {
                    down.set(Some(now));
                    finger.set(to);
                }
            },
            onpointerup: move |_| let_go(true),
            onpointercancel: move |_| let_go(false),
            onpointerleave: move |_| let_go(true),
            div { class: "mw-in", style: "height:{height}px",
                Bars { project, shapes, song: (start, end), view, width, height, top, scale, sections: song, fallback: section_colour.clone() }
                {children}
                i { class: "mw-line", style: "top:{top}px; bottom:{UNDER}px" }
            }
            if labels {
                div { class: "mw-names",
                    for span in sections::visible(&song.read(), &view.read(), section_colour.as_deref().unwrap_or_default()) {
                        span {
                            "data-wave-section": "{span.start}", aria_current: "{span.current}",
                            style: "left:{span.left}px;width:{span.right-span.left}px;--mw-ink:{span.colour}",
                            "{span.title}"
                        }
                    }
                }
            }
            Times { view }
            // The finger may leave the wave and still move the song.
            if down().is_some() { div { class: "mw-over" } }
        }
    }
}

/// How loud the mix is, a bar a step; its past brighter than what's to come.
#[component]
fn Bars(
    project: ReadSignal<ProjectState>,
    shapes: Option<Shapes>,
    song: (f64, f64),
    sections: Memo<progress_view_model::Song>,
    fallback: Option<String>,
    view: Memo<View>,
    width: f64,
    height: f64,
    top: f64,
    scale: f64,
) -> Element {
    let known = use_memo(use_reactive!(|shapes, song, scale| {
        let points = ((song.1 - song.0) * scale / GAP).ceil().max(0.0);
        let loud = shapes.map_or_else(Vec::new, |shapes| {
            // Read again as more is known.
            let _ = (shapes.version)();
            let whole = (song.0, song.0 + points * GAP / scale);
            shape::mix(&project.read(), whole, points as usize, |id| shapes.of.call(id.clone()))
        });
        let known = !loud.is_empty();
        // Nobody knows yet: as long as it is, and silent.
        (if known { loud } else { vec![0.0; points as usize] }, known)
    }));
    let half = (height - top - UNDER) / 2.0;
    let bars = bars(&known.read().0, &view.read(), top + half, half);
    let sections = sections.read();
    let coloured = fallback.is_some() && !sections.sections.is_empty();
    let spans = if let Some(ink) = fallback.as_deref() {
        sections::visible(&sections, &view.read(), ink)
    } else {
        vec![]
    };
    let fill = format!("mw-{width:.0}-{coloured}");
    rsx! {
        svg { class: "mw-bars", "data-mix-wave-known": "{known.read().1}", width: "{width}", height: "{height}", view_box: "0 0 {width} {height}",
            defs {
                linearGradient { id: "{fill}", gradient_units: "userSpaceOnUse", x1: "0", y1: "0", x2: "{width}", y2: "0",
                    if coloured {
                        for (offset, colour, alpha) in sections::stops(&spans, &view.read()) {
                            stop { offset: "{offset}", stop_color: "{colour}", stop_opacity: "{alpha}" }
                        }
                    } else {
                        stop { offset: "0", stop_color: "#fff", stop_opacity: "0" }
                        stop { offset: "{glide::EDGE}", stop_color: "#fff", stop_opacity: ".92" }
                        stop { offset: ".5", stop_color: "#fff", stop_opacity: ".92" }
                        stop { offset: ".5", stop_color: "#fff", stop_opacity: ".29" }
                        stop { offset: "{1.0 - glide::EDGE}", stop_color: "#fff", stop_opacity: ".29" }
                        stop { offset: "1", stop_color: "#fff", stop_opacity: "0" }
                    }
                }
            }
            path { d: "{bars}", fill: "url(#{fill})" }
            for span in spans {
                if span.left > 0. {
                    line { x1: "{span.left}", x2: "{span.left}", y1: "{top}", y2: "{height-UNDER}", stroke: "#fff", stroke_opacity: ".35" }
                }
            }
        }
    }
}

/// The bars of `loud` (0 to 1, one every [`GAP`] from the song's start) that
/// `view` shows, as one path about `middle`, the loudest `half` px each way.
fn bars(loud: &[f32], view: &View, middle: f64, half: f64) -> String {
    let start = view.x(view.start());
    let first = ((-start / GAP).floor().max(0.0)) as usize;
    let shown = (view.width() / GAP).ceil() as usize + 2;
    let mut path = String::with_capacity(shown * 64);
    for (n, loud) in loud.iter().enumerate().skip(first).take(shown) {
        let x = start + n as f64 * GAP;
        let tall = (f64::from(*loud) * half).max(SILENCE) - HALF_BAR;
        let (top, wide, down) = (middle - tall, HALF_BAR * 2.0, tall * 2.0);
        write!(
            path,
            "M{x:.1} {top:.1}a{HALF_BAR} {HALF_BAR} 0 0 1 {wide} 0v{down:.1}a{HALF_BAR} {HALF_BAR} 0 0 1 -{wide} 0z"
        )
        .expect("a string takes it");
    }
    path
}

/// Where the song is, and how long it is.
#[component]
fn Times(view: Memo<View>) -> Element {
    let at = use_memo(move || clock(view.read().at() - view.read().start()));
    let long = use_memo(move || clock(view.read().end() - view.read().start()));
    rsx! {
        div { class: "mw-times", "data-mix-wave-at": "{at}",
            span { "{at}" }
            span { "{long}" }
        }
    }
}

/// Something at a moment of the song, its left edge there and its top the
/// wave's: it travels with the wave, and fades with it.
#[component]
pub fn Travels(at: f64, children: Element) -> Element {
    let Glides(view) = use_context();
    // None out of sight: then nothing is drawn again as the song goes on.
    let place = use_memo(use_reactive!(|at| {
        let view = view.read();
        view.sees(at).then(|| (view.x(at), view.fade(view.x(at))))
    }));
    rsx! {
        if let Some((x, fade)) = place() {
            div { class: "mw-travels", "data-mix-wave-travels": "{at}", style: "transform:translateX({x}px); opacity:{fade}", {children} }
        }
    }
}

/// A stretch of the song in `colour`, `top` px from the wave's.
#[component]
pub fn Lit(from: f64, to: f64, colour: String, #[props(default)] top: f64) -> Element {
    let Glides(view) = use_context();
    let place = use_memo(use_reactive!(|from, to| {
        let view = view.read();
        let (left, right) = (view.x(from).max(0.0), view.x(to).min(view.width()));
        (right > left).then_some((left, right - left, view.width()))
    }));
    rsx! {
        if let Some((left, wide, all)) = place() {
            div { class: "mw-lit", "data-mix-wave-lit": "{from}", style: "left:{left}px; width:{wide}px; top:{top}px; bottom:{UNDER}px",
                // As wide as the wave, so that it fades where that does.
                i { style: "--mw-c:{colour}; left:-{left}px; width:{all}px" }
            }
        }
    }
}

/// `1:12`.
pub fn clock(seconds: f64) -> String {
    let seconds = seconds.max(0.0) as u64;
    match seconds / 3600 {
        0 => format!("{}:{:02}", seconds / 60, seconds % 60),
        hours => format!("{hours}:{:02}:{:02}", seconds / 60 % 60, seconds % 60),
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod window;
