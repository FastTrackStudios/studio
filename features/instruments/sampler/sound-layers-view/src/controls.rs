//! What a hand takes hold of: sliders, dials and buttons.

use dioxus::prelude::*;
use face::hardware::{self, Grab};
use parameters::{Normalized, Parameter, ParameterId};
use sound_layers::{Action, LayerId, PartChange, PartId};

use crate::edit::{self, Dial};

pub(crate) const TEXT: &str = "#e4e4e4";
pub(crate) const DIM: &str = "#8f8f8f";
pub(crate) const FAINT: &str = "#626262";

/// Leave the artwork centred in a finger-sized target.
pub(crate) fn target() -> &'static str {
    if use_context::<Memo<bool>>()() {
        "min-width:44px; min-height:44px;"
    } else {
        ""
    }
}

/// What a slider moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Grip {
    Part(PartId),
    Layer(LayerId),
}

impl Grip {
    pub(crate) fn turn(self, value: f64) -> Action {
        match self {
            Grip::Part(part) => Action::SetPart {
                part,
                change: PartChange::LevelDb(value as f32),
            },
            Grip::Layer(layer) => Dial::Level.turn_layer(layer, value),
        }
    }
}

/// What a hand holds, from where it took hold.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Drag {
    Pad {
        part: PartId,
        x: f64,
        y: f64,
        from: f64,
        layer: usize,
    },
    Dial {
        layer: LayerId,
        dial: Dial,
        y: f64,
        from: f64,
    },
    /// A slider `width` long that stood at `from` (0 to 1).
    Slider {
        grip: Grip,
        x: f64,
        width: f64,
        from: f64,
    },
    /// One end of the strengths a layer answers, on a scale `width` long.
    End {
        layer: LayerId,
        end: usize,
        x: f64,
        width: f64,
        from: f64,
    },
}

/// The hands on this screen: what every control on it works with.
#[derive(Clone, Copy)]
pub(crate) struct Hands {
    pub drag: Signal<Option<Drag>>,
    pub dial: Signal<Option<Grab>>,
    /// The drum and the layer that are chosen.
    pub part: Signal<Option<PartId>>,
    pub layer: Signal<Option<LayerId>>,
    /// Do these, now: one step to undo.
    pub edit: Callback<Vec<Action>>,
    /// This is how it is now: in the song at once, or, while something is
    /// held, when it's let go of.
    pub turn: Callback<Action>,
    /// Strike the drum, this hard.
    pub strike: Callback<(PartId, u8)>,
    /// The drum under a pressed button, and how hard it was struck.
    pub struck: Signal<Option<(PartId, u8)>>,
}

/// A level's slider. Taken hold of anywhere it never jumps: it moves as far
/// as the hand does (a tenth of it with Shift).
#[component]
pub(crate) fn Slider(grip: Grip, value: f64, width: f64, colour: String) -> Element {
    let hands: Hands = use_context();
    let parameter = Dial::Level.parameter();
    let at = parameter.normalize(value).get();
    let (filled, text) = (at * width, parameter.text(value));
    let hit = target();
    let mut drag = hands.drag;
    let wheel = parameter.clone();
    let id = match grip {
        Grip::Part(part) => format!("part-{}", part.0),
        Grip::Layer(layer) => format!("layer-{}", layer.0),
    };
    rsx! {
        div {
            "data-pointer-capture": "",
            "data-slider": "{id}",
            title: "{text} (double-click for 0 dB)",
            style: "position:relative; flex:0 0 {width}px; width:{width}px; height:26px; {hit} touch-action:none; cursor:ew-resize;",
            onpointerdown: move |event| drag.set(Some(Drag::Slider { grip, x: event.client_coordinates().x, width, from: at })),
            ondoubleclick: move |_| {
                drag.set(None);
                hands.turn.call(grip.turn(0.0));
            },
            onwheel: move |event| {
                let delta = event.delta().strip_units();
                if delta.y != 0.0 {
                    event.prevent_default();
                    event.stop_propagation();
                    let step = if event.modifiers().shift() { 0.1 } else { 0.5 };
                    hands.turn.call(grip.turn(wheel.clamp(value - step * delta.y.signum())));
                }
            },
            div { style: "pointer-events:none; position:absolute; left:0; top:calc(50% - 2px); width:{width}px; height:4px; border-radius:2px; background:#ffffff24;" }
            div { style: "pointer-events:none; position:absolute; left:0; top:calc(50% - 2px); width:{filled}px; height:4px; border-radius:2px; background:{colour};" }
            div { style: "pointer-events:none; position:absolute; left:{filled - 6.0}px; top:calc(50% - 6px); width:12px; height:12px; box-sizing:border-box; border-radius:50%; background:#0a0a0a; border:2px solid #ffffff;" }
        }
    }
}

/// Where a slider or an end is, moved by a hand from `x` to `now`.
pub(crate) fn dragged(drag: Drag, now: f64, fine: bool) -> f64 {
    let (Drag::Slider { x, width, from, .. } | Drag::End { x, width, from, .. }) = drag else {
        unreachable!("horizontal control")
    };
    let moved = (now - x) / width * if fine { 0.1 } else { 1.0 };
    (from + moved).clamp(0.0, 1.0)
}

/// Where a slider's level is when it stands at `at`.
pub(crate) fn level_at(at: f64) -> f64 {
    // In tenths, as it is written beside it.
    (Dial::Level.parameter().plain(Normalized::new(at)) * 10.0).round() / 10.0
}

/// A value as a dial has it inside: without its unit where that is written
/// under it.
fn number(parameter: &Parameter, value: f64) -> (String, String) {
    let text = parameter.text(value);
    match text.rsplit_once(' ') {
        Some((number, unit)) => (number.to_owned(), unit.to_owned()),
        None => (text, String::new()),
    }
}

/// A point `degrees` from straight up, clockwise, on a dial 100 wide.
fn at(degrees: f64, radius: f64) -> (f64, f64) {
    let (sin, cos) = degrees.to_radians().sin_cos();
    (50.0 + radius * sin, 50.0 - radius * cos)
}

/// The way of a dial's arc, a part of its three quarters of a circle.
pub(crate) fn arc(from: f64, to: f64, radius: f64) -> String {
    let degrees = |at: f64| -135.0 + 270.0 * at;
    let (from, to) = (degrees(from.min(to)), degrees(from.max(to)));
    let ((x0, y0), (x1, y1)) = (at(from, radius), at(to.max(from + 0.5), radius));
    let large = u8::from(to - from > 180.0);
    format!("M {x0:.2} {y0:.2} A {radius} {radius} 0 {large} 1 {x1:.2} {y1:.2}")
}

/// Where a dial or a drum's ring ends: the bright dot on it.
pub(crate) fn dot(to: f64, radius: f64) -> (f64, f64) {
    at(-135.0 + 270.0 * to, radius)
}

/// A dial of the chosen layer. Turning, the wheel, typing and going back to
/// what it was are the kit's shared knob's.
#[component]
pub(crate) fn Knob(layer: LayerId, dial: Dial, value: f64, colour: String, #[props(default = 58.0)] size: f64) -> Element {
    let hands: Hands = use_context();
    let mut drag = hands.drag;
    let parameter = dial.parameter();
    let at = parameter.normalize(value).get();
    // From where nothing is changed: the middle for a tuning or a side.
    let from = if parameter.min < 0.0 && dial != Dial::Level { 0.5 } else { 0.0 };
    let (track, lit) = (arc(0.0, 1.0, 46.0), arc(from, at, 46.0));
    let (x, y) = dot(at, 46.0);
    let (number, unit) = number(&parameter, value);
    let name = parameter.name.clone();
    let text = parameter.text(value);
    let on_change = use_callback(move |(id, value): (ParameterId, f64)| dialled(hands, Some(layer), id, value));
    rsx! {
        div { style: "touch-action:none; display:flex; flex-direction:column; align-items:center; gap:5px; width:{size + 12.0}px;",
            "data-pointer-capture": "",
            onpointerdown: move |event:PointerEvent| if event.pointer_type()=="touch" {
                drag.set(Some(Drag::Dial{layer,dial,y:event.client_coordinates().y,from:at}));
            },
            hardware::KnobControl {
                parameter, plain: value, grab: hands.dial, on_change,
                label: name.clone(), text, size,
                accent: DIM,
                style: "position:relative; width:{size}px; height:{size}px; cursor:ns-resize;",
                entry_style: "position:absolute; left:4px; top:{size / 2.0 - 11.0}px; width:{size - 8.0}px; height:22px; box-sizing:border-box; padding:0 2px; text-align:center; font-size:11px; background:#0a0a0a; color:#ffffff; border:1px solid {colour}; border-radius:4px;",
                readout: rsx! {
                    div { style: "pointer-events:none; position:absolute; left:0; top:{size / 2.0 - 13.0}px; width:{size}px; text-align:center;",
                        div { style: "font-size:13px; line-height:15px; font-weight:600; color:#f7f7f7;", "{number}" }
                        div { style: "font-size:9px; line-height:11px; color:{DIM};", "{unit}" }
                    }
                },
                div { style: "pointer-events:none; position:absolute; left:6px; top:6px; right:6px; bottom:6px; border-radius:50%; background:radial-gradient(circle at 45% 30%, #2c2c2c, #181818 60%, #101010); box-shadow:0 2px 5px #000000aa;" }
                svg { style: "pointer-events:none; position:absolute; left:0; top:0;", width: "{size}", height: "{size}", view_box: "0 0 100 100",
                    path { d: "{track}", stroke: "#ffffff", stroke_opacity: "0.16", stroke_width: "3.5", fill: "none", stroke_linecap: "round" }
                    path { d: "{lit}", stroke: "{colour}", stroke_width: "4.5", fill: "none", stroke_linecap: "round" }
                    circle { cx: "{x:.2}", cy: "{y:.2}", r: "4.5", fill: "#ffffff" }
                }
            }
            div { style: "font-size:11px; color:#b5b5b5;", "{name}" }
        }
    }
}

/// A dial of the layer that is shown is at `value` now.
pub(crate) fn dialled(hands: Hands, layer: Option<LayerId>, id: ParameterId, value: f64) {
    let dial = Dial::OF_A_LAYER.into_iter().find(|dial| dial.parameter().id == id);
    if let (Some(dial), Some(layer)) = (dial, layer) {
        hands.turn.call(dial.turn_layer(layer, value));
    }
}

/// M or S: a letter that is lit while it's on.
#[component]
pub(crate) fn Letter(letter: &'static str, title: &'static str, on: bool, lit: &'static str, onclick: EventHandler<()>) -> Element {
    let hit = target();
    let colours = if on {
        format!("background:{lit}; color:#0a0a0a;")
    } else {
        format!("background:#00000000; color:{DIM};")
    };
    rsx! {
        button {
            "data-letter": "{letter}", "aria-pressed": if on { "true" } else { "false" }, title,
            style: "{hit} flex:0 0 24px; width:24px; height:24px; padding:0; border:none; border-radius:12px; font-size:12px; font-weight:600; cursor:pointer; display:flex; align-items:center; justify-content:center; background:transparent;",
            onmousedown: move |event| event.stop_propagation(),
            onclick: move |event| {
                event.stop_propagation();
                onclick.call(());
            },
            span { style:"pointer-events:none; width:24px; height:24px; line-height:24px; text-align:center; border-radius:12px; {colours}", "{letter}" }
        }
    }
}

pub(crate) const MUTED: &str = "#e8a15a";
pub(crate) const SOLOED: &str = "#f1dc6b";

/// A rounded button with words on it.
#[component]
pub(crate) fn Pill(
    id: &'static str,
    #[props(default)] on: bool,
    #[props(default)] title: String,
    onclick: EventHandler<()>,
    children: Element,
) -> Element {
    let hit = target();
    let ground = if on {
        "background:linear-gradient(#4a4a4a, #333333); color:#ffffff;"
    } else {
        "background:linear-gradient(#2e2e2e, #1e1e1e); color:#e4e4e4;"
    };
    rsx! {
        button {
            "data-kit-button": id, title,
            style: "{hit} display:flex; align-items:center; justify-content:center; gap:6px; height:28px; padding:0 14px; box-sizing:border-box; border:1px solid #ffffff1c; border-radius:14px; font-size:12px; font-weight:500; white-space:nowrap; cursor:pointer; {ground}",
            onclick: move |_| onclick.call(()),
            {children}
        }
    }
}

/// A sign without a ground: ‹ › ×.
#[component]
pub(crate) fn Sign(id: &'static str, title: String, onclick: EventHandler<()>, children: Element) -> Element {
    let hit = target();
    rsx! {
        button {
            "data-kit-button": id, title,
            style: "{hit} flex:0 0 26px; width:26px; height:28px; padding:0; border:none; background:#00000000; color:#b5b5b5; font-size:18px; line-height:26px; cursor:pointer;",
            onclick: move |event| {
                event.stop_propagation();
                onclick.call(());
            },
            {children}
        }
    }
}

/// The strengths a layer answers, on a scale from soft to hard: its two ends
/// are handles.
#[component]
pub(crate) fn Strengths(layer: LayerId, span: note_range::Span, width: f64, colour: String) -> Element {
    let hands: Hands = use_context();
    let hit = target();
    let mut drag = hands.drag;
    let place = move |strength: u8| (f64::from(strength) - 1.0) / 126.0 * width;
    let [low, high] = edit::ends(span);
    let (left, right) = (place(low), place(high));
    rsx! {
        div {
            "data-pointer-capture": "",
            "data-strengths": "{layer.0}",
            title: "Sounds from {low} to {high} (double-click for all)",
            style: "position:relative; flex:0 0 {width}px; width:{width}px; height:26px; {hit} touch-action:none; cursor:ew-resize;",
            onpointerdown: move |event| {
                let at = 1.0 + event.element_coordinates().x / width * 126.0;
                let end = edit::nearest_end(span, at);
                let from = (f64::from(edit::ends(span)[end]) - 1.0) / 126.0;
                drag.set(Some(Drag::End { layer, end, x: event.client_coordinates().x, width, from }));
            },
            ondoubleclick: move |_| {
                drag.set(None);
                let change = sound_layers::LayerChange::Strengths(note_range::Span::ALL);
                hands.edit.call(vec![Action::SetLayer { layer, change }]);
            },
            div { style: "pointer-events:none; position:absolute; left:0; top:calc(50% - 9px); width:{width}px; height:18px; border-radius:4px; background:#ffffff12;" }
            div { style: "pointer-events:none; position:absolute; left:{left}px; top:calc(50% - 9px); width:{(right - left).max(2.0)}px; height:18px; border-radius:4px; background:{colour}; opacity:0.55;" }
            for (end, at) in [left, right].into_iter().enumerate() {
                div { key: "{end}", style: "pointer-events:none; position:absolute; left:{at - 2.0}px; top:calc(50% - 11px); width:4px; height:22px; border-radius:2px; background:#ffffff;" }
            }
        }
    }
}
