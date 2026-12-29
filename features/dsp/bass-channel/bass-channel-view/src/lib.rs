//! Bass Channel. A live Frame spectrum behind three movable handles.
mod browser;
mod cabinet;
use audio_editor_canvas::{Held, Layered, Painter};
use bass_channel::{DEFAULTS, Values};
pub use browser::{BassPreset, Library, Save};
use dioxus::prelude::*;
use face::{FaceProps, ProcessorFaces, hardware};
use face_form::FormFactor;
use parameters::{Parameter, ParameterId, Unit};
use std::rc::Rc;
#[derive(Clone, Copy)]
pub struct Live(pub ReadSignal<Vec<f32>>, pub ReadSignal<Option<[f64; 2]>>);
/// Session groups the live changes between press and release into one undo.
#[derive(Clone, Copy)]
pub struct Hand(pub Callback<bool>);

static DESIGN: hardware::Design = hardware::Design {
    label: "Bass Channel",
    finish: "#191d23",
    ink: "#eef4ff",
    accent: "#65b1ff",
    knobs: &["compression", "mid_drive", "high_drive", "low_pass", "high_pass", "output"],
    switches: &["gate", "cab", "eq"],
    display: None,
};
fn compact(face: FaceProps) -> Element {
    hardware::draw(face, &DESIGN)
}
fn panel(face: FaceProps) -> Element {
    rsx! {
        Panel { face }
    }
}
pub static FACES: ProcessorFaces = ProcessorFaces {
    processor: "fts:bass-channel",
    faces: &[
        (FormFactor::Rack { units: 2 }, compact),
        (FormFactor::Block, compact),
        (FormFactor::Lane, compact),
        (FormFactor::LaneTall, compact),
        (FormFactor::Pedal, compact),
        (FormFactor::Panel, panel),
    ],
    named: &[],
};
const LEVEL: [usize; 3] = [9, 12, 16];
const TINT: [&str; 3] = ["#62b6ff", "#a5ddcd", "#ffc982"];
fn x(hz: f64) -> f64 {
    (hz / 20.).log10() / 3.
}
fn span(i: usize, v: &Values) -> (f64, f64) {
    let a = x(v[8]);
    let b = x(v[15]);
    [(0., a), (a.min(b), a.max(b)), (b, 1.)][i]
}
fn apply(face: &FaceProps, edits: Vec<(usize, f64)>, state: Option<String>) {
    let changes: Vec<_> = edits.into_iter().map(|(i, v)| (face.parameters[i].id.clone(), v)).collect();
    if let Some(session) = &face.session {
        session.apply.call((changes, state));
    } else {
        for change in changes {
            face.on_change.call(change)
        }
    }
}
#[component]
fn Trace() -> Element {
    let live = try_use_context::<Live>();
    let data = use_hook(Held::<Vec<f32>>::default);
    if let Some(live) = live {
        data.change(|v| v.clone_from(&live.0.read()));
    }
    let painter = use_hook(move || {
        let version = data.clone();
        Painter {
            stamp: Rc::new(move || version.version()),
            paint: Rc::new(move |(width, height), at, canvas| {
                use kurbo::{BezPath, Stroke};
                use peniko::{Brush, Color};
                let mut grid = BezPath::new();
                for hz in [50., 100., 200., 400., 800., 1600., 3200., 6400., 12800.] {
                    let px = x(hz) * width;
                    grid.move_to((px, 0.));
                    grid.line_to((px, height));
                }
                for i in 1..4 {
                    let y = height * i as f64 / 4.;
                    grid.move_to((0., y));
                    grid.line_to((width, y));
                }
                canvas.stroke(at, &Stroke::new(1.), &Brush::Solid(Color::from_rgb8(39, 49, 62)), &grid);
                data.with(|bands| {
                    let mut line = BezPath::new();
                    for (i, db) in bands.iter().enumerate() {
                        let hz = if bands.len() == 10 {
                            31.25 * 2_f64.powi(i as i32)
                        } else {
                            1000. * 2_f64.powf((i as f64 - 17.) / 3.)
                        };
                        let p = (x(hz) * width, height * (-f64::from(*db) / 90.).clamp(0., 1.));
                        if i == 0 { line.move_to(p) } else { line.line_to(p) }
                    }
                    if !bands.is_empty() {
                        let mut area = line.clone();
                        area.line_to((width, height));
                        area.line_to((0., height));
                        area.close_path();
                        canvas.fill(
                            at,
                            peniko::Fill::NonZero,
                            &Brush::Solid(Color::from_rgba8(69, 138, 221, 52)),
                            None,
                            &area,
                        );
                    }
                    canvas.stroke(at, &Stroke::new(2.), &Brush::Solid(Color::from_rgb8(95, 157, 226)), &line);
                });
            }),
        }
    });
    rsx! {
        Layered { painter }
    }
}

#[component]
fn Scope(face: FaceProps, values: Values, grab: Signal<Option<hardware::Grab>>) -> Element {
    let mut width = use_signal(|| 720.);
    let control = |i: usize, color: &'static str, kind: &'static str| {
        rsx! {
            Control {
                parameter: face.parameters[i].clone(),
                value: values[i],
                grab,
                change: face.on_change,
                color,
                kind,
                width: width(),
            }
        }
    };
    rsx! {
        div {
            style: "position:relative;height:290px;user-select:none;background:#11151b;overflow:hidden;border:1px solid #2c313b;",
            onresize: move |event| {
                if let Ok(size) = event.data().get_content_box_size() {
                    width.set(size.width.max(1.))
                }
            },
            for band in 0..3 {
                {
                    let (a, b) = span(band, &values);
                    let color = TINT[band];
                    let on = [6, 10, 13][band];
                    let shade = if values[on] > 0.5 { "1c" } else { "06" };
                    rsx! {
                        div { style: "position:absolute;top:0;bottom:0;left:{100.*a}%;width:{100.*(b-a)}%;background:{color}{shade};" }
                    }
                }
            }
            div { style: "position:absolute;inset:0;pointer-events:none;", Trace {} }
            for (hz, label) in [
                (50., "50"),
                (100., "100"),
                (200., "200"),
                (400., "400"),
                (800., "800"),
                (1600., "1.6k"),
                (3200., "3.2k"),
                (6400., "6.4k"),
                (12800., "12.8k"),
            ]
            {
                span { style: "position:absolute;bottom:6px;left:{100.*x(hz)}%;transform:translateX(-50%);font-size:10px;color:#a9b8ca;pointer-events:none;",
                    "{label}"
                }
            }
            for i in [8usize, 15] {
                {
                    let color = if i == 8 { TINT[0] } else { TINT[2] };
                    let y = if i == 8 && (x(values[8]) - x(values[15])).abs() < 0.13 {
                        202
                    } else {
                        234
                    };
                    rsx! {
                        div { style: "position:absolute;top:0;bottom:22px;width:2px;left:{100.*x(values[i])}%;background:{color};pointer-events:none;" }
                        div { style: "position:absolute;top:{y}px;left:{100.*x(values[i])}%;width:86px;transform:translateX(-50%);",
                            {control(i, color, "edge")}
                        }
                    }
                }
            }
            for band in 0..3 {
                {
                    let (a, b) = span(band, &values);
                    let center = match band {
                        0 => b * 0.46,
                        1 => ((a + b) * 0.5).max(x(values[8]) * 0.46 + 0.18),
                        _ => (a + 1.) / 2.,
                    };
                    let color = TINT[band];
                    let level = LEVEL[band];
                    let top = 56. - values[level] * hardware::DRAG / 48.;
                    let name = ["L", "M", "H"][band];
                    let on = [6, 10, 13][band];
                    rsx! {
                        div { style: "position:absolute;left:{100.*center}%;top:8px;width:156px;transform:translateX(-50%);display:flex;align-items:center;",
                            {control(on, color, "switch")}
                            {control(on + 1, color, "drive")}
                        }
                        div { style: "position:absolute;left:{100.*a}%;width:{100.*(b-a)}%;height:1px;background:{color};top:{top+12.}px;pointer-events:none;" }
                        div {
                            "data-handle": "{name}",
                            style: "position:absolute;left:{100.*center}%;transform:translateX(-50%);width:84px;top:{top}px;",
                            {control(level, color, "level")}
                        }
                    }
                }
            }
        }
    }
}
fn mic_coordinates(text: &str) -> Option<[f64; 2]> {
    let (x, y) = text.split_once(',')?;
    let pair = [x.trim().parse::<f64>().ok()?, y.trim().parse::<f64>().ok()?];
    pair.iter().all(|v| v.is_finite()).then(|| pair.map(|v| (v / 100.).clamp(0., 1.)))
}
#[component]
fn Speaker(face: FaceProps, values: Values) -> Element {
    let mut held = use_signal(|| None::<usize>);
    let mut preview = use_signal(|| None::<(f64, f64)>);
    let mut editing = use_signal(|| None::<usize>);
    let mut draft = use_signal(String::new);
    let release = face.clone();
    rsx! {
        div {
            style: "position:relative;width:276px;height:276px;flex-shrink:0;background:#101317;border-radius:50%;user-select:none;",
            onmousemove: move |e| {
                if held().is_some() {
                    let p = e.element_coordinates();
                    preview.set(Some((p.x, p.y)));
                }
            },
            onmouseleave: move |_| {
                held.set(None);
                preview.set(None);
            },
            onmouseup: move |_| {
                if let (Some(i), Some((x, y))) = (held(), preview()) {
                    let dir = if i == 27 { -1. } else { 1. };
                    apply(
                        &release,
                        vec![
                            (i, ((dir * (x - 138.) - 16.) / 108.).clamp(0., 1.)),
                            (i + 1, ((y - 88.) / 100.).clamp(0., 1.)),
                        ],
                        None,
                    );
                }
                held.set(None);
                preview.set(None);
            },
            for (inset, color) in [
                (6, "#292e36"),
                (15, "#15191f"),
                (26, "#353a43"),
                (36, "#2a3039"),
                (45, "#252a31"),
                (57, "#20242b"),
                (72, "#1c2026"),
                (90, "#101317"),
                (93, "#383e47"),
            ]
            {
                div { style: "position:absolute;inset:{inset}px;border-radius:50%;border:1px solid #414750;background:{color};pointer-events:none;" }
            }
            for (i, label, color, dir) in [(27usize, "A", TINT[0], -1.), (34, "B", TINT[2], 1.)] {
                {
                    let (x, y) = preview()
                        .filter(|_| held() == Some(i))
                        .unwrap_or((
                            138. + dir * (16. + 108. * values[i]),
                            88. + 100. * values[i + 1],
                        ));
                    let mouse = if held().is_some() { "none" } else { "auto" };
                    let reset = face.clone();
                    let enter = face.clone();
                    rsx! {
                        div { style: "position:absolute;top:{y}px;left:{x}px;transform:translateX(-50%);width:8px;height:{276.-y}px;background:#48505c;pointer-events:none;" }
                        button {
                            "data-mic": "{label}",
                            style: "position:absolute;left:{x}px;top:{y}px;transform:translate(-50%,-50%);border-radius:12px;border:2px solid {color};width:30px;height:48px;background:#15191f;color:{color};font-weight:bold;cursor:move;pointer-events:{mouse};",
                            onmousedown: move |_| held.set(Some(i)),
                            title: "Position, distance (%)",
                            ondoubleclick: move |e| {
                                if e.modifiers().alt() {
                                    draft.set(String::new());
                                    editing.set(Some(i));
                                } else {
                                    apply(&reset, vec![(i, DEFAULTS[i]), (i + 1, DEFAULTS[i + 1])], None);
                                }
                            },
                            "{label}"
                        }
                        if editing() == Some(i) {
                            input {
                                style: "position:absolute;top:120px;left:64px;width:148px;background:#11151b;border:1px solid {color};color:white;padding:6px;",
                                autofocus: true,
                                placeholder: "Position, distance %",
                                onmounted: move |e| async move {
                                    let _ = e.data().set_focus(true).await;
                                },
                                value: "{draft}",
                                oninput: move |e| draft.set(e.value()),
                                onblur: move |_| editing.set(None),
                                onkeydown: move |e| {
                                    e.stop_propagation();
                                    match e.key() {
                                        Key::Named(NamedKey::Escape) => editing.set(None),
                                        Key::Named(NamedKey::Enter) => {
                                            if let Some([a, b]) = mic_coordinates(&draft()) {
                                                apply(&enter, vec![(i, a), (i + 1, b)], None);
                                                editing.set(None);
                                            }
                                        }
                                        _ => {}
                                    }
                                },
                            }
                        }
                    }
                }
            }
        }
    }
}
#[component]
fn Control(
    parameter: Parameter,
    value: f64,
    grab: Signal<Option<hardware::Grab>>,
    change: EventHandler<(ParameterId, f64)>,
    #[props(default = "#65b1ff")] color: &'static str,
    #[props(default = "plain")] kind: &'static str,
    #[props(default)] width: f64,
) -> Element {
    let switch = matches!(parameter.unit, Unit::Choice(_) | Unit::Toggle);
    let id = parameter.id.clone();
    let label = parameter.name.clone();
    let text = parameter.text(value);
    let p = parameter.clone();
    let next = if value >= parameter.max { parameter.min } else { value + 1. };
    let percent = parameter.normalize(value).get() * 100.;
    let toggle = matches!(parameter.unit, Unit::Toggle);
    let light = if value >= 0.5 { color } else { "#49505b" };
    let horizontal = (kind == "edge").then(|| width * (x(p.max) - x(p.min)));
    let readout = if kind == "level" || kind == "edge" {
        let cursor = if kind == "level" { "ns-resize" } else { "ew-resize" };
        rsx! {
            div { style: "background:{color};color:#111922;cursor:{cursor};text-align:center;font-size:12px;font-weight:650;line-height:24px;border-radius:12px;",
                "{text}"
            }
        }
    } else if toggle {
        rsx! {
            div {
                style: "display:flex;align-items:center;justify-content:center;gap:6px;height:34px;cursor:pointer;",
                title: (parameter.id == ParameterId::from("splice")).then_some("Lower delay when transposing. Sustained notes may sound less smooth."),
                onclick: move |e| {
                    if !e.modifiers().alt() {
                        change.call((id.clone(), next))
                    }
                },
                div { style: "width:10px;height:10px;border-radius:50%;background:{light};" }
                span { style: "color:#d9dde5;font-weight:600;font-size:12px;", "{label}" }
            }
        }
    } else {
        rsx! {
            div {
                style: "padding:7px 4px;cursor:pointer;text-align:center;user-select:none;",
                onclick: move |e| {
                    if switch && !e.modifiers().alt() {
                        change.call((id.clone(), next));
                    }
                },
                div { style: "font-size:11px;color:#a9b8ca;",
                    if kind == "drive" {
                        if label == "Compression" {
                            "Comp"
                        } else {
                            "Drive"
                        }
                    } else {
                        "{label}"
                    }
                }
                div { style: "font-size:13px;margin-top:3px;color:{color};", "{text}" }
            }
            if !switch {
                div { style: "height:2px;margin:0 12px;background:#333d48;",
                    div { style: "height:2px;width:{percent}%;background:{color};" }
                }
            }
        }
    };
    rsx! {
        div {
            tabindex: "0",
            style: "flex:1;min-width:60px;user-select:none;",
            onkeydown: move |e| {
                let delta = match e.key() {
                    Key::Named(NamedKey::ArrowUp) | Key::Named(NamedKey::ArrowRight) => 1.,
                    Key::Named(NamedKey::ArrowDown) | Key::Named(NamedKey::ArrowLeft) => -1.,
                    Key::Named(NamedKey::Enter) if switch => {
                        change.call((p.id.clone(), next));
                        return;
                    }
                    Key::Named(NamedKey::Home) => {
                        change.call((p.id.clone(), p.default));
                        return;
                    }
                    _ => return,
                };
                e.prevent_default();
                change
                    .call((
                        p.id.clone(),
                        p.clamp(value + delta * if switch { 1. } else { (p.max - p.min) / 100. }),
                    ));
            },
            hardware::KnobControl {
                horizontal_log_width: horizontal,
                parameter,
                plain: value,
                grab,
                on_change: change,
                label,
                text,
                readout,
                size: 52.,
                accent: "#65b1ff",
                style: "width:100%;",
                start_empty: true,
                click_only: switch,
                entry_style: "width:100%;height:46px;box-sizing:border-box;background:#101317;color:white;border:1px solid #65b1ff;",
                {None::<VNode>}
            }
        }
    }
}

#[component]
fn Panel(face: FaceProps) -> Element {
    let grab = use_signal(|| None::<hardware::Grab>);
    let hand = try_use_context::<Hand>();
    let mut held = use_signal(|| false);
    use_effect(move || {
        let active = grab.read().is_some();
        if let Some(Hand(hold)) = hand
            && active != *held.peek()
        {
            held.set(active);
            hold.call(active);
        }
    });
    use_drop(move || {
        if let Some(Hand(hold)) = hand
            && *held.peek()
        {
            hold.call(false);
        }
    });
    let mut cabinet = use_signal(|| false);
    let values = std::array::from_fn(|i| face.values.get(i).copied().unwrap_or(DEFAULTS[i]));
    let state = face.session.as_ref().and_then(|session| session.state.clone());
    let on = values[24] >= 0.5;
    let missing = use_memo(use_reactive((&state, &on), |(state, on)| {
        bass_channel_dsp::pack::missing(state.as_deref()).filter(|_| on).map(str::to_owned)
    }));
    let meters = try_use_context::<Live>().and_then(|live| (live.1)());
    let gate = match meters {
        _ if values[2] < 0.5 => "Bypass",
        Some([_, g]) if g > 0.98 => "Open",
        Some([_, g]) if g < 0.05 => "Closed",
        Some(_) => "Closing",
        None => "—",
    };
    let reduction = meters.map(|v| v[0]).unwrap_or_default();
    let row = |indices: &[usize]| {
        rsx! {
            div { style: "display:flex;align-items:center;gap:5px;margin-bottom:7px;flex-wrap:wrap;",
                for &i in indices {
                    Control {
                        key: "{i}",
                        parameter: face.parameters[i].clone(),
                        value: values[i],
                        grab,
                        change: face.on_change,
                    }
                }
            }
        }
    };
    let mut soft = DEFAULTS;
    soft[7..9].copy_from_slice(&[0.38, 150.]);
    soft[11] = 0.1;
    soft[14..17].copy_from_slice(&[0.12, 1200., -18.]);
    let mut bite = DEFAULTS;
    bite[7..10].copy_from_slice(&[0.65, 170., -11.]);
    bite[11..13].copy_from_slice(&[0.72, -10.]);
    bite[14..17].copy_from_slice(&[0.35, 960., -15.]);
    bite[22] = 1.5;
    rsx! {
        hardware::KnobSurface {
            grab,
            on_change: face.on_change,
            style: "box-sizing:border-box;max-width:910px;min-width:864px;width:100%;padding:16px;background:#171c23;color:#eef4ff;font:13px system-ui;font-variant-numeric:tabular-nums;",
            div { style: "display:flex;gap:8px;align-items:center;margin-bottom:12px;",
                strong { style: "flex:1;font-size:18px;", "Bass Channel" }
                browser::Browser { face:face.clone() }
                for (label, show) in [("Channel", false), ("Cabinet", true)] {
                    button {
                        "data-cabinet": "{show}",
                        style: if cabinet() == show { "color:#101822;background:#7abdff;border:0;padding:6px 12px;border-radius:4px;" } else { "color:#cbd3df;background:#252e39;border:0;padding:6px 12px;border-radius:4px;" },
                        onclick: move |_| cabinet.set(show),
                        "{label}"
                    }
                }
                for (name, settings) in [("Soft edge", soft), ("Bite", bite), ("Reset", DEFAULTS)] {
                    {
                        let preset = face.clone();
                        rsx! {
                            button {
                                "data-preset": "{name}",
                                style: "color:#cbd3df;background:#252e39;border:0;padding:6px 12px;border-radius:4px;",
                                onclick: move |_| apply(&preset, settings.into_iter().enumerate().collect(), None),
                                "{name}"
                            }
                        }
                    }
                }
            }
            if let Some(pack) = missing() {
                div {
                    "data-speaker": "missing",
                    role: "alert",
                    style: "background:#3a2a17;color:#ffc181;border-radius:4px;padding:8px 12px;margin-bottom:12px;",
                    "No speaker: the microphone pack “{pack}” isn't on this computer. Install it, or choose another under Cabinet."
                }
            }
            {row(&[0, 2, 3, 4, 40, 39, 1])}
            div { style: "display:flex;align-items:center;gap:12px;height:30px;color:#a9b8ca;font-size:11px;border-top:1px solid #303640;",
                "GATE   {gate}"
                div { style: "flex:1;" }
                "LOW   GR"
                div { style: "width:120px;background:#343b44;height:5px;display:flex;justify-content:flex-end;",
                    div { style: "width:{(reduction/24.).clamp(0.,1.)*100.}%;background:#62b6ff;height:5px;" }
                }
                "{reduction:.1} dB"
            }
            if cabinet() {
                cabinet::Packs {face:face.clone(),values}
                div { style: "display:flex;align-items:center;gap:20px;justify-content:space-around;background:#14171c;padding:14px;flex-wrap:wrap;",
                    Speaker { face: face.clone(), values }
                    div { style: "flex:1;min-width:330px;",
                        for (slot, index) in [(0usize, 25usize), (1, 32)] {
                            div { style: "border-top:2px solid {TINT[slot*2]};padding:8px 0;",
                                {row(&[index, index + 1, index + 6])}
                                {row(&[index + 2, index + 3, index + 4, index + 5])}
                            }
                            if values[index + 1] >= 5.5 && bass_channel_dsp::pack::name(face.session.as_ref().and_then(|s|s.state.as_deref())).is_none() {
                                if let Some(session) = face.session.clone() {
                                    {
                                        let mut files: [Option<String>; 2] = session
                                            .state
                                            .as_deref()
                                            .and_then(|s| serde_json::from_str(s).ok())
                                            .unwrap_or_default();
                                        let text = files[slot].clone().unwrap_or_default();
                                        rsx! {
                                            input {
                                                "data-cabinet-file": "{slot}",
                                                style: "box-sizing:border-box;width:100%;padding:7px;margin-bottom:10px;background:#10151c;color:#dae5ef;border:1px solid #435064;",
                                                placeholder: "Impulse response file",
                                                value: "{text}",
                                                onkeydown: move |event| event.stop_propagation(),
                                                onkeyup: move |event| event.stop_propagation(),
                                                onchange: move |event| {
                                                    let name = event.value();
                                                    files[slot] = (!name.trim().is_empty()).then(|| name.trim().to_owned());
                                                    if let Ok(state) = serde_json::to_string(&files) {
                                                        session.apply.call((vec![], Some(state)));
                                                    }
                                                },
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                {row(&[24])}
            } else {
                Scope { face: face.clone(), values, grab }
                {row(&[5, 41, 17, 18, 19, 20, 21, 22, 23, 24])}
            }
        }
    }
}
#[cfg(test)]
mod screen {
    use super::*;
    use headless_window::Headless;
    thread_local! {
        static GESTURES: std::cell::RefCell<Vec<bool>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    fn example() -> Element {
        let hold = use_callback(move |active| GESTURES.with_borrow_mut(|events| events.push(active)));
        use_context_provider(|| Hand(hold));
        let spectrum = use_signal(|| {
            vec![
                -71., -68., -62., -58., -46., -32., -28., -22., -34., -30., -32., -49., -46., -60., -73., -69., -58., -53., -56., -50.,
                -49., -52., -58., -69., -85., -90., -90., -90., -90., -90., -90.,
            ]
        });
        let meters = use_signal(|| Some([5.8, 1.]));
        use_context_provider(|| Live(spectrum.into(), meters.into()));
        let mut values = use_signal(|| DEFAULTS.to_vec());
        let on_change = use_callback(move |(id, value): (ParameterId, f64)| {
            if let Some(i) = bass_channel::parameters().iter().position(|p| p.id == id) {
                values.write()[i] = value;
            }
        });
        panel(FaceProps {
            session: None,
            parameters: bass_channel::parameters(),
            values: values(),
            form: FormFactor::Panel,
            name: "Bass Channel".into(),
            processor: "fts:bass-channel".into(),
            bypassed: false,
            on_change,
            on_bypass: None,
        })
    }
    /// An amp whose pack is nowhere (such a name is never valid), its
    /// cabinet switched on or off.
    fn without_pack(cabinet: f64) -> Element {
        let mut values = DEFAULTS.to_vec();
        values[24] = cabinet;
        panel(FaceProps {
            session: Some(face::PanelSession {
                slot: "1".into(),
                state: Some("cabinet:../gone".into()),
                apply: use_callback(|_| {}),
            }),
            parameters: bass_channel::parameters(),
            values,
            form: FormFactor::Panel,
            name: "Bass Channel".into(),
            processor: "fts:bass-channel".into(),
            bypassed: false,
            on_change: use_callback(|_| {}),
            on_bypass: None,
        })
    }
    #[test]
    fn a_missing_speaker_is_said_on_the_amp() {
        let said = |amp: fn() -> Element| {
            let mut window = Headless::new(VirtualDom::new(amp), (900, 620), 0.);
            window.middle("[data-speaker=missing]").is_some()
        };
        assert!(said(|| without_pack(1.)));
        assert!(!said(|| without_pack(0.)), "a cabinet switched off is a choice");
        assert!(!said(example), "the built-in microphones are always there");
    }
    #[test]
    fn channel_and_cabinet_panels() {
        let mut window = Headless::new(VirtualDom::new(example), (900, 570), 0.);
        let save = |name: &str, w: &mut Headless| {
            if let Some(dir) = std::env::var_os("BASS_CHANNEL_SHOTS") {
                headless_window::write_png(&std::path::PathBuf::from(dir).join(name), &w.pixels()).unwrap();
            }
        };
        assert!(window.middle("[data-knob=low_pass]").is_some());
        save("channel.png", &mut window);
        let button = window.middle("[data-cabinet=true]").unwrap();
        window.down(button, 10.);
        window.up(button, 20.);
        assert!(window.middle("[data-knob=b_mic]").is_some());
        save("cabinet.png", &mut window);
        let mic = window.middle("[data-mic=A]").unwrap();
        window.down(mic, 23.);
        let moved = (mic.0 - 30., mic.1 + 40.);
        window.move_to(moved, true, 26.);
        window.up(moved, 29.);
        let now = window.middle("[data-mic=A]").unwrap();
        assert!((now.0 - moved.0).abs() < 2. && (now.1 - moved.1).abs() < 2., "{now:?} vs {moved:?}");
        let button = window.middle("[data-cabinet=false]").unwrap();
        window.down(button, 40.);
        window.up(button, 50.);
        let edge = window.middle("[data-knob=low_pass]").unwrap();
        window.down(edge, 60.);
        let moved = (edge.0 - 50., edge.1);
        window.move_to((edge.0 - 20., edge.1), true, 65.);
        window.move_to(moved, true, 70.);
        window.up(moved, 80.);
        GESTURES.with_borrow(|events| assert_eq!(events.as_slice(), [true, false]));
        let now = window.middle("[data-knob=low_pass]").unwrap();
        assert!((now.0 - moved.0).abs() < 2.);
        let before = window.middle("[data-handle=M]").unwrap();
        window.down(before, 100.);
        let after = (before.0, before.1 + 35.);
        window.move_to(after, true, 140.);
        window.up(after, 180.);
        let moved = window.middle("[data-handle=M]").unwrap();
        assert!((moved.1 - after.1).abs() < 2., "{before:?} {moved:?}");
        let bite = window.middle("[data-preset=Bite]").unwrap();
        window.down(bite, 400.);
        window.up(bite, 410.);
        assert!(window.middle("[data-handle=M]").unwrap().1 < before.1);
        let reset = window.middle("[data-preset=Reset]").unwrap();
        window.down(reset, 500.);
        window.up(reset, 510.);
        assert_eq!(window.middle("[data-handle=M]").unwrap().1, before.1);
        assert_eq!(window.middle("[data-knob=low_pass]").unwrap(), edge);
    }
}
