//! A processor's own face, drawn as hardware in each form factor from a
//! [`Design`] its `-view` crate declares: what is printed on it, its finish,
//! which of its parameters are knobs and which switches (by the ids of its
//! own contract), and a picture of its own drawn from its parameters
//! ([`Display`]: the compressor's curve, the delay's repeats). The kit draws
//! the enclosure the form factor asks for (a stomp box with its footswitch,
//! an amp head's panel, a rack unit with its ears, a strip in a lane) and
//! the controls, so a face is usable in any chain and in a mixer's insert.
//!
//! A knob turns by dragging up or down ([`turned`]: [`DRAG`] pixels from
//! end to end); a switch steps through its choices; the footswitch (or a
//! lamp, where there is no footswitch) bypasses it. Every move goes out
//! through the face's `on_change` as the parameter's plain value.
//!
//! The colours are the kit's ([`INK`], [`FAINT`], [`TRACK`]) and the
//! design's own finish and accent: no theme of its own.

use dioxus::prelude::*;
use face_form::FormFactor;
use parameters::{Normalized, Parameter, ParameterId, Unit};
use std::{cell::Cell, rc::Rc};

use crate::registry::FaceProps;

/// Text on a dark finish.
pub const INK: &str = "#ece9e2";
/// Labels, values.
pub const FAINT: &str = "#9a9ca3";
/// A knob's unlit arc.
pub const TRACK: &str = "#3a3d45";
/// Pixels a knob is dragged to turn it from one end to the other.
pub const DRAG: f64 = 160.0;

/// A picture a processor draws of itself from its parameters, in a box
/// of the given width and height (pixels).
pub type Display = fn(&FaceProps, f64, f64) -> Element;

/// How a processor's face looks: everything here is the processor's own;
/// the enclosure and the controls are the kit's.
pub struct Design {
    /// What's printed on it.
    pub label: &'static str,
    /// Its body.
    pub finish: &'static str,
    /// What's printed on it, in this colour.
    pub ink: &'static str,
    /// Its knobs' lit arc and its lamp.
    pub accent: &'static str,
    /// The parameters drawn as knobs, most important first (a small form
    /// shows the first few: `FormFactor::exposes`).
    pub knobs: &'static [&'static str],
    /// The parameters drawn as switches (a toggle, a choice).
    pub switches: &'static [&'static str],
    /// Its own picture, where the form has room for one.
    pub display: Option<Display>,
}

/// A design, compared by where it is (each processor's is one static).
#[derive(Clone, Copy)]
pub struct DesignRef(pub &'static Design);

impl PartialEq for DesignRef {
    fn eq(&self, other: &DesignRef) -> bool {
        core::ptr::eq(self.0, other.0)
    }
}

/// `props` drawn as `design`, in `props.form`.
pub fn draw(props: FaceProps, design: &'static Design) -> Element {
    rsx! { HardwareFace { face: props, design: DesignRef(design) } }
}

/// A parameter of the face's, by its contract's id, with its plain value.
pub fn value_of(face: &FaceProps, id: &str) -> Option<(Parameter, f64)> {
    let at = face
        .parameters
        .iter()
        .position(|parameter| matches!(&parameter.id, ParameterId::Name(name) if name == id))?;
    let parameter = face.parameters[at].clone();
    let plain = face.values.get(at).copied().unwrap_or(parameter.default);
    Some((parameter, plain))
}

/// A parameter's plain value, or `fallback` when the face hasn't it.
pub fn plain_of(face: &FaceProps, id: &str, fallback: f64) -> f64 {
    let Some(at) = face
        .parameters
        .iter()
        .position(|parameter| matches!(&parameter.id, ParameterId::Name(name) if name == id))
    else {
        return fallback;
    };
    face.values.get(at).copied().unwrap_or(face.parameters[at].default)
}

/// The plain value of `parameter` dragged `up` pixels (down is negative)
/// from `from`, its position before the drag: along its taper, kept in
/// range.
pub fn turned(parameter: &Parameter, from: Normalized, up: f64) -> f64 {
    parameter.plain(Normalized::new((from.get() + up / DRAG).clamp(0.0, 1.0)))
}

/// What one form factor draws: its size (width `None`: the host's), its
/// knob size, how many knobs and whether there's room for switches and the
/// picture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Room {
    pub width: Option<f64>,
    pub height: f64,
    pub knob: f64,
    pub knobs: usize,
    pub switches: bool,
    pub display: bool,
}

/// What `form` has room for (the most knobs is the form's own rule).
pub fn room(form: FormFactor) -> Room {
    let most = form.exposes().controls.unwrap_or(usize::MAX);
    let room = |width: Option<f64>, height: f64, knob: f64, knobs: usize, switches: bool, display: bool| Room {
        width,
        height,
        knob,
        knobs: knobs.min(most),
        switches,
        display,
    };
    match form {
        FormFactor::Pedal => room(Some(160.0), 330.0, 34.0, 6, true, false),
        FormFactor::AmpHead => room(Some(380.0), 150.0, 38.0, 8, true, true),
        FormFactor::Rack { units } => {
            let units = f64::from(units.clamp(1, 3));
            room(
                Some(780.0),
                44.0 * units,
                if units < 2.0 { 22.0 } else { 30.0 },
                8,
                units >= 2.0,
                units >= 2.0,
            )
        }
        FormFactor::Lane => room(None, 84.0, 30.0, 8, true, true),
        FormFactor::LaneTall => room(None, 164.0, 42.0, 8, true, true),
        FormFactor::Block => room(Some(96.0), 96.0, 30.0, 2, false, false),
        FormFactor::Series500 { slots } => room(Some(140.0 * f64::from(slots.clamp(1, 2))), 320.0, 36.0, 6, true, true),
        FormFactor::Panel => room(Some(520.0), 300.0, 44.0, 16, true, true),
        FormFactor::Mini => room(None, 64.0, 28.0, usize::MAX, false, false),
    }
}

/// A knob being dragged: which, where the pointer was, and its position then.
#[derive(Debug, Clone, PartialEq)]
pub struct Grab {
    parameter: Parameter,
    y: f64,
    from: Normalized,
    horizontal_log: Option<(f64, f64)>,
}

/// Optional host undo grouping for a continuous turn.
#[derive(Clone, Copy)]
pub struct Hold(pub Callback<bool>);

/// A face's shared drag area. The knob supplies its own parameter and
/// start position so motion can continue over other controls.
#[component]
pub fn KnobSurface(
    grab: Signal<Option<Grab>>,
    on_change: EventHandler<(ParameterId, f64)>,
    children: Element,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    let hold = try_use_context::<Hold>();
    let drag = move |event: MouseEvent| {
        let Some(held) = grab.peek().clone() else { return };
        let scale = if event.modifiers().shift() { 0.1 } else { 1.0 };
        let up = (held.y - event.client_coordinates().y) * scale;
        let value = if let Some((x, width)) = held.horizontal_log {
            let ratio = held.parameter.max / held.parameter.min;
            held.parameter
                .clamp(held.parameter.plain(held.from) * ratio.powf((event.client_coordinates().x - x) * scale / width))
        } else {
            turned(&held.parameter, held.from, up)
        };
        on_change.call((held.parameter.id, value));
    };
    crate::generic::DragSurface(crate::generic::DragSurfaceProps {
        cross_controls: false,
        pressed: Some(EventHandler::new(move |_| {
            if grab.peek().is_some()
                && let Some(Hold(hold)) = hold
            {
                hold.call(true)
            }
        })),
        moved: EventHandler::new(drag),
        released: EventHandler::new(move |_| {
            if grab.peek().is_some()
                && let Some(Hold(hold)) = hold
            {
                hold.call(false)
            }
            grab.set(None)
        }),
        attributes,
        children,
    })
}

#[component]
fn HardwareFace(face: FaceProps, design: DesignRef) -> Element {
    crate::generic::count(|renders| &renders.faces);
    let design = design.0;
    let room = room(face.form);
    let grab = use_signal(|| None::<Grab>);
    let knobs: Vec<(Parameter, f64)> = design.knobs.iter().filter_map(|id| value_of(&face, id)).take(room.knobs).collect();
    let switches: Vec<(Parameter, f64)> = if room.switches {
        design.switches.iter().filter_map(|id| value_of(&face, id)).collect()
    } else {
        Vec::new()
    };
    let on_change = face.on_change;
    let lit = !face.bypassed;
    let width = room.width.map_or_else(|| "100%".to_owned(), |width| format!("{width}px"));
    let knob_row = rsx! {
        for (parameter, plain) in knobs.clone() {
            Knob { key: "{parameter.name}", parameter, plain, size: room.knob, accent: design.accent, ink: design.ink, grab, on_change }
        }
    };
    let switch_row = rsx! {
        for (parameter, plain) in switches.clone() {
            Switch { key: "{parameter.name}", parameter, plain, ink: design.ink, on_change }
        }
    };
    let bypass = face.on_bypass;
    let bypassed = face.bypassed;
    let (lamp_colour, glow) = if lit { (design.accent, 8) } else { ("#2a2a2e", 0) };
    let lamp = rsx! {
        div {
            "data-face-bypass": if bypassed { "off" } else { "on" },
            title: if bypassed { "Off: press to switch it on" } else { "On: press to bypass it" },
            style: "width:12px; height:12px; border-radius:50%; flex:0 0 auto; cursor:pointer; background:{lamp_colour}; box-shadow:0 0 {glow}px {design.accent}; border:1px solid #000;",
            onclick: move |_| if let Some(handler) = bypass { handler.call(!bypassed) },
        }
    };
    let label = rsx! {
        div { style: "display:flex; flex-direction:column; min-width:0;",
            span { style: "font-weight:700; letter-spacing:2px; text-transform:uppercase; font-size:12px; color:{design.ink}; white-space:nowrap;", "{design.label}" }
            if face.form.exposes().name && !face.name.is_empty() && face.name != design.label {
                span { "data-face-name": "", style: "font-size:10px; color:{design.ink}; opacity:0.7; white-space:nowrap; overflow:hidden;", "{face.name}" }
            }
        }
    };
    let picture = |width: f64, height: f64| -> Element {
        match design.display.filter(|_| room.display) {
            Some(display) => rsx! {
                div { "data-face-display": "", style: "width:{width}px; height:{height}px; flex:0 0 auto; background:#0e0f12; border:1px solid #000; border-radius:3px; overflow:hidden;",
                    {display(&face, width, height)}
                }
            },
            None => rsx! {},
        }
    };
    // A rack unit is one row; the panel has room to wrap.
    let rack_wrap = if matches!(face.form, FormFactor::Panel) { "wrap" } else { "nowrap" };
    let body = match face.form {
        FormFactor::Pedal | FormFactor::Series500 { .. } => rsx! {
            div { style: "display:flex; justify-content:space-between; align-items:center; width:100%;", {label} {lamp} }
            div { style: "display:flex; flex-wrap:wrap; justify-content:center; gap:6px 10px;", {knob_row} }
            div { style: "display:flex; flex-wrap:wrap; justify-content:center; gap:4px;", {switch_row} }
            {picture(room.width.unwrap_or(160.0) - 24.0, 44.0)}
            div { style: "flex:1 1 auto;" }
            div {
                "data-footswitch": if bypassed { "off" } else { "on" },
                title: "The footswitch: on or bypassed",
                style: "width:44px; height:44px; border-radius:50%; cursor:pointer; background:radial-gradient(circle at 40% 35%, #e4e4e4, #8a8a8a 55%, #3c3c3c); border:2px solid #222; box-shadow:0 2px 3px #0008;",
                onclick: move |_| if let Some(handler) = bypass { handler.call(!bypassed) },
            }
        },
        FormFactor::AmpHead => rsx! {
            div { style: "display:flex; align-items:center; gap:10px; width:100%; padding:6px 10px; box-sizing:border-box; background:#121214; border-radius:4px 4px 0 0; border-bottom:2px solid {design.accent};",
                {label}
                div { style: "flex:1 1 auto;" }
                {picture(160.0, 30.0)}
                {lamp}
            }
            div { style: "display:flex; flex-wrap:wrap; align-items:flex-start; gap:6px 12px; padding:8px 10px; box-sizing:border-box; width:100%;",
                {knob_row}
                {switch_row}
            }
        },
        FormFactor::Rack { .. } | FormFactor::Panel => rsx! {
            div { style: "width:10px; align-self:stretch; background:#2b2d33; border-right:1px solid #000;" }
            div { style: "display:flex; flex-direction:column; gap:4px; padding:4px 8px; width:96px; flex:0 0 auto;", {label} {lamp} }
            {picture(130.0, (room.height - 12.0).max(20.0))}
            div { style: "display:flex; flex-wrap:{rack_wrap}; align-items:center; gap:4px 6px; padding:0 8px; flex:1 1 auto; min-width:0; overflow:hidden;", {knob_row} {switch_row} }
            div { style: "width:10px; align-self:stretch; background:#2b2d33; border-left:1px solid #000;" }
        },
        FormFactor::Lane | FormFactor::LaneTall | FormFactor::Mini => rsx! {
            div { style: "display:flex; flex-direction:column; gap:4px; padding:4px 8px; width:96px; flex:0 0 auto;", {label} {lamp} }
            div { style: "display:flex; flex-wrap:wrap; align-items:center; gap:2px 8px; flex:1 1 auto; min-width:0;", {knob_row} {switch_row} }
            {picture(140.0, room.height - 12.0)}
        },
        FormFactor::Block => rsx! {
            div { style: "display:flex; justify-content:space-between; align-items:center; width:100%;", {label} {lamp} }
            div { style: "display:flex; gap:4px; justify-content:center;", {knob_row} }
        },
    };
    let column = matches!(
        face.form,
        FormFactor::Pedal | FormFactor::Series500 { .. } | FormFactor::AmpHead | FormFactor::Block
    );
    let direction = if column { "column" } else { "row" };
    let height = if matches!(face.form, FormFactor::Mini) {
        "auto".to_owned()
    } else {
        format!("{}px", room.height)
    };
    let corner = if matches!(face.form, FormFactor::Pedal) { 10 } else { 4 };
    let padding = if column { 8 } else { 0 };
    rsx! {
        KnobSurface {
            grab, on_change,
            class: "face face-hardware",
            "data-form": face.form.id(),
            "data-design": design.label,
            style: "display:flex; flex-direction:{direction}; align-items:center; gap:6px; width:{width}; height:{height}; box-sizing:border-box; padding:{padding}px; background:{design.finish}; color:{design.ink}; border:1px solid #000; border-radius:{corner}px; box-shadow:inset 0 1px 0 #ffffff22; font-family:Fira Sans, DejaVu Sans, sans-serif; user-select:none; overflow:hidden;",
            {body}
        }
    }
}

/// A point on a knob's arc: `degrees` clockwise from straight up, at
/// `radius` from the centre of a 100 × 100 box.
fn at(degrees: f64, radius: f64) -> (f64, f64) {
    let radians = degrees.to_radians();
    (50.0 + radius * radians.sin(), 50.0 - radius * radians.cos())
}

/// An arc from `from` to `to` degrees (clockwise from up), as SVG path data.
fn arc(from: f64, to: f64, radius: f64) -> String {
    let (x0, y0) = at(from, radius);
    let (x1, y1) = at(to.max(from + 0.01), radius);
    let large = u8::from(to - from > 180.0);
    format!("M {x0:.2} {y0:.2} A {radius} {radius} 0 {large} 1 {x1:.2} {y1:.2}")
}

/// Where a knob's travel starts and ends, degrees from up.
const SWEEP: (f64, f64) = (-135.0, 135.0);

fn id_text(id: &ParameterId) -> String {
    match id {
        ParameterId::Name(name) => name.clone(),
        ParameterId::Number(number) => number.to_string(),
    }
}

/// Parse a user-typed string for `parameter` into a clamped plain value.
///
/// Extends [`Parameter::parse`] with `inf` / `∞` / `inf:1` / `∞:1` for
/// [`Unit::Ratio`] so brickwall limiting can be typed directly.
#[must_use]
pub fn parse_input(parameter: &Parameter, text: &str) -> Option<f64> {
    let trimmed = text.trim();
    if matches!(parameter.unit, Unit::Ratio) {
        let bare = trimmed
            .strip_suffix(":1")
            .or_else(|| trimmed.strip_suffix(": 1"))
            .unwrap_or(trimmed)
            .trim();
        if bare.eq_ignore_ascii_case("inf") || bare.eq_ignore_ascii_case("infinity") || bare == "∞" {
            return Some(parameter.clamp(parameter.max));
        }
    }
    parameter.parse(trimmed).ok()
}

#[component]
fn Knob(
    parameter: Parameter,
    plain: f64,
    size: f64,
    accent: &'static str,
    ink: &'static str,
    grab: Signal<Option<Grab>>,
    on_change: EventHandler<(ParameterId, f64)>,
) -> Element {
    crate::generic::count(|renders| &renders.controls);
    let position = parameter.normalize(plain);
    let angle = SWEEP.0 + position.get() * (SWEEP.1 - SWEEP.0);
    let (x, y) = at(angle, 30.0);
    let track = arc(SWEEP.0, SWEEP.1, 42.0);
    let value = arc(SWEEP.0, angle, 42.0);
    let text = parameter.text(plain);
    let small = size < 30.0;
    let readout = rsx! {
        if !small {
            span { style: "font-size:9px; color:{ink}; opacity:0.65; white-space:nowrap;", "{text}" }
        }
    };
    let label = parameter.name.clone();
    rsx! {
        KnobControl {
            parameter, plain, grab, on_change, text, readout, accent, size,
            label: label.clone(),
            style: "display:flex; flex-direction:column; align-items:center; width:{size + 16.0}px; cursor:ns-resize;",
            if !small {
                span { style: "font-size:9px; color:{ink}; opacity:0.8; white-space:nowrap; overflow:hidden; max-width:{size + 16.0}px;", "{label}" }
            }
            svg { width: "{size}", height: "{size}", view_box: "0 0 100 100",
                path { d: "{track}", stroke: TRACK, stroke_width: "8", fill: "none", stroke_linecap: "round" }
                path { d: "{value}", stroke: accent, stroke_width: "8", fill: "none", stroke_linecap: "round" }
                circle { cx: "50", cy: "50", r: "34", fill: "#18191d", stroke: "#000", stroke_width: "2" }
                line { x1: "50", y1: "50", x2: "{x:.2}", y2: "{y:.2}", stroke: INK, stroke_width: "7", stroke_linecap: "round" }
            }
        }
    }
}

/// Where a knob stands: as it was last drawn, and what the wheel and the
/// arrow keys turned it since. Several notches can come between two
/// pictures, and each goes on from the one before it, not from the value
/// still on screen.
#[derive(Clone, Default)]
struct Stands(Rc<Cell<Normalized>>);

impl Stands {
    fn drawn(&self, at: Normalized) {
        self.0.set(at);
    }

    /// Turned by one notch or key press, a hundredth of its way or one of
    /// its steps: the plain value to set.
    fn nudged(&self, parameter: &Parameter, up: bool, fine: bool) -> f64 {
        let by = parameter
            .step_count()
            .map_or(if fine { 0.001 } else { 0.01 }, |n| 1. / f64::from(n.saturating_sub(1).max(1)));
        self.0.set(Normalized::new(self.0.get().get() + if up { by } else { -by }));
        parameter.plain(self.0.get())
    }
}

/// The interaction shared by a hardware knob and custom panel artwork.
/// The face supplies the dial and formatted readout. The kit owns the
/// gesture, accessible title, reset and text editor.
#[component]
pub fn KnobControl(
    horizontal_log_width: Option<f64>,
    parameter: Parameter,
    plain: f64,
    grab: Signal<Option<Grab>>,
    on_change: EventHandler<(ParameterId, f64)>,
    label: String,
    text: String,
    style: String,
    size: f64,
    accent: &'static str,
    readout: Element,
    entry_style: Option<String>,
    #[props(default)] start_empty: bool,
    #[props(default)] click_only: bool,
    children: Element,
) -> Element {
    let mut editing = use_signal(|| false);
    let mut draft = use_signal(String::new);
    let position = parameter.normalize(plain);
    let stands = use_hook(Stands::default);
    stands.drawn(position);
    let key = id_text(&parameter.id);
    let id_dbl = parameter.id.clone();
    let id_commit = parameter.id.clone();
    let id_blur = parameter.id.clone();
    let param_commit = parameter.clone();
    let param_blur = parameter.clone();
    let default_val = parameter.default;
    let text_for_edit = if start_empty { String::new() } else { text.clone() };
    let input_style = entry_style.unwrap_or_else(|| format!("width:{}px; font-size:9px; padding:0 2px; text-align:center; background:#121317; color:{INK}; border:1px solid {accent}; border-radius:2px; outline:none;", size + 12.0));
    let is_editing = *editing.read();
    let param_step = parameter.clone();
    let nudge = move |up: bool, fine: bool| {
        on_change.call((param_step.id.clone(), stands.nudged(&param_step, up, fine)));
    };
    let wheel = nudge.clone();
    rsx! {
        div {
            "data-knob": "{key}",
            tabindex:"0",
            onwheel:move |event:WheelEvent|{
                let delta=event.delta().strip_units();
                let y=if delta.y!=0.{delta.y}else{delta.x};
                if !is_editing && y!=0. {
                    event.prevent_default();
                    event.stop_propagation();
                    wheel(y<0.,event.modifiers().shift());
                }
            },
            onkeydown:move |event:KeyboardEvent|{
                if is_editing{return;}
                let up=match event.key().to_string().as_str(){
                    "ArrowRight"|"ArrowUp"=>true,
                    "ArrowLeft"|"ArrowDown"=>false,
                    _=>return,
                };
                event.prevent_default();
                event.stop_propagation();
                nudge(up,event.modifiers().shift());
            },
            "data-value": "{text}",
            title: "{label}: {text} (double-click to reset, Alt+double-click to type)",
            style: "{style}",
            onmousedown: move |event: MouseEvent| {
                if !click_only && !*editing.read() {
                    grab.set(Some(Grab { parameter: parameter.clone(), y: event.client_coordinates().y, from: position,horizontal_log:horizontal_log_width.map(|w|(event.client_coordinates().x,w)) }));
                }
            },
            ondoubleclick: move |event: MouseEvent| {
                grab.set(None);
                if event.modifiers().alt() {
                    draft.set(text_for_edit.clone());
                    editing.set(true);
                } else {
                    editing.set(false);
                    on_change.call((id_dbl.clone(), default_val));
                }
            },
            {children}
            if is_editing {
                input {
                    r#type: "text",
                    "data-knob-input": "{key}",
                    autofocus: true,
                    value: "{draft}",
                    style: "{input_style}",
                    placeholder: "{text}",
                    onmounted: move |event| async move {
                        let _ = event.set_focus(true).await;
                    },
                    oninput: move |event| draft.set(event.value()),
                    onkeydown: move |event: KeyboardEvent| {
                        event.stop_propagation();
                        match edit_key(event.key()) {
                            Some(EditKey::Commit) => {
                                if let Some(parsed) = parse_input(&param_commit, &draft.read()) {
                                    on_change.call((id_commit.clone(), parsed));
                                }
                                editing.set(false);
                            }
                            Some(EditKey::Cancel) => {
                                editing.set(false);
                            }
                            _ => {}
                        }
                    },
                    onblur: move |_| {
                        if *editing.read() {
                            if let Some(parsed) = parse_input(&param_blur, &draft.read()) {
                                on_change.call((id_blur.clone(), parsed));
                            }
                            editing.set(false);
                        }
                    },
                }
            } else {
                {readout}
            }
        }
    }
}

#[component]
fn Switch(parameter: Parameter, plain: f64, ink: &'static str, on_change: EventHandler<(ParameterId, f64)>) -> Element {
    let key = id_text(&parameter.id);
    let id = parameter.id.clone();
    let id_dbl = parameter.id.clone();
    let default_val = parameter.default;
    let (shown, next) = match &parameter.unit {
        Unit::Choice(names) => {
            let count = names.len().max(1);
            let chosen = (plain.round().max(0.0) as usize).min(count - 1);
            (names.get(chosen).cloned().unwrap_or_default(), ((chosen + 1) % count) as f64)
        }
        Unit::Toggle => (
            if plain >= 0.5 { "On".to_owned() } else { "Off".to_owned() },
            if plain >= 0.5 { 0.0 } else { 1.0 },
        ),
        _ => (parameter.text(plain), parameter.default),
    };
    rsx! {
        div {
            "data-switch": "{key}",
            title: "{parameter.name} (double-click to reset)",
            style: "display:flex; flex-direction:column; align-items:center; cursor:pointer;",
            onclick: move |_| on_change.call((id.clone(), next)),
            ondoubleclick: move |_| on_change.call((id_dbl.clone(), default_val)),
            span { style: "font-size:9px; color:{ink}; opacity:0.8;", "{parameter.name}" }
            span { style: "font-size:10px; padding:1px 6px; border:1px solid #000; border-radius:3px; background:#1a1b1f; color:{INK}; white-space:nowrap;", "{shown}" }
        }
    }
}

/// Commands shared by typed knob and panel values.
pub enum EditKey {
    Commit,
    Cancel,
}

pub fn edit_key(key: Key) -> Option<EditKey> {
    match key {
        Key::Named(NamedKey::Enter) => Some(EditKey::Commit),
        Key::Named(NamedKey::Escape) => Some(EditKey::Cancel),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gain() -> Parameter {
        Parameter::new("gain", "Gain", Unit::Decibels, -12.0, 12.0, 0.0)
    }

    #[test]
    fn a_knob_dragged_up_turns_up_along_its_taper_and_stops_at_its_ends() {
        let gain = gain();
        let middle = gain.normalize(0.0);
        assert_eq!(turned(&gain, middle, DRAG / 4.0), 6.0);
        assert_eq!(turned(&gain, middle, -DRAG / 4.0), -6.0);
        assert_eq!(turned(&gain, middle, DRAG * 3.0), 12.0, "kept in range");
        assert_eq!(turned(&gain, middle, 0.0), 0.0);
    }

    #[test]
    fn every_notch_counts_however_many_come_between_two_pictures() {
        let gain = gain();
        let near = |plain: f64, to: f64| assert!((plain - to).abs() < 1e-9, "{plain}, not {to}");
        let stands = Stands::default();
        stands.drawn(gain.normalize(0.0));
        near(stands.nudged(&gain, true, false), 0.24);
        for _ in 0..3 {
            stands.nudged(&gain, true, false);
        }
        near(stands.nudged(&gain, true, false), 1.2);
        near(stands.nudged(&gain, false, true), 1.176);
        // Drawn again, it stands where the song has it, whoever put it there.
        stands.drawn(gain.normalize(-6.0));
        near(stands.nudged(&gain, false, false), -6.24);
        for _ in 0..100 {
            stands.nudged(&gain, false, false);
        }
        near(stands.nudged(&gain, true, false), -11.76);
    }

    #[test]
    fn every_form_has_room_for_at_most_what_it_exposes() {
        for form in FormFactor::ALL.into_iter().chain([FormFactor::Panel]) {
            let most = form.exposes().controls.unwrap_or(usize::MAX);
            assert!(room(form).knobs <= most, "{form:?}");
            assert!(room(form).height > 0.0, "{form:?}");
        }
        assert_eq!(room(FormFactor::Block).knobs, 2);
        assert_eq!(room(FormFactor::Pedal).knobs, 6);
    }

    #[test]
    fn an_arc_is_drawn_clockwise_from_its_start() {
        assert_eq!(at(0.0, 10.0), (50.0, 40.0));
        assert_eq!(arc(-135.0, 135.0, 42.0).split(' ').nth(7), Some("1"), "the long way round");
        assert_eq!(arc(-135.0, -90.0, 42.0).split(' ').nth(7), Some("0"));
    }

    #[test]
    fn typed_input_parses_units_and_infinity_ratios() {
        let g = gain();
        assert_eq!(parse_input(&g, "-6 dB"), Some(-6.0));
        assert_eq!(parse_input(&g, "99"), Some(12.0));
        assert_eq!(parse_input(&g, "not a number"), None);

        let r = Parameter::new("ratio", "Ratio", Unit::Ratio, 1.0, 100.0, 4.0);
        assert_eq!(parse_input(&r, "4:1"), Some(4.0));
        assert_eq!(parse_input(&r, "inf"), Some(100.0));
        assert_eq!(parse_input(&r, "∞:1"), Some(100.0));
        assert_eq!(parse_input(&r, "INF:1"), Some(100.0));
    }
}
