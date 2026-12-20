//! The gate in the chain editor. Only the meter subscribes to live levels.
use crate::LiveTaps;
use dioxus::prelude::*;
use face::{FaceProps, ProcessorFaces, hardware};
use face_form::FormFactor;
use gate::id;
use parameters::{Parameter, ParameterId, Unit};

#[derive(Clone, Copy)]
pub(crate) struct Tap(pub Option<usize>);

pub(crate) static FACES: ProcessorFaces = ProcessorFaces {
    processor: "fts:gate",
    faces: &[
        (FormFactor::Rack { units: 2 }, draw),
        (FormFactor::Lane, draw),
        (FormFactor::LaneTall, draw),
        (FormFactor::Panel, draw),
    ],
    named: &[],
};

fn draw(face: FaceProps) -> Element {
    let drum = hardware::plain_of(&face, id::STYLE, 0.0) >= 0.5;
    let trim = if drum { hardware::plain_of(&face, id::OUTPUT, 0.0) } else { 0.0 };
    let controls: &[&str] = if drum {
        &[
            id::STYLE,
            id::MODE,
            id::THRESHOLD,
            id::REDUCTION,
            id::LENGTH,
            id::DEBLEED,
            id::OUTPUT,
            id::GHOST,
            id::SIDECHAIN,
        ]
    } else {
        &[
            id::STYLE,
            id::KEY,
            id::THRESHOLD,
            id::RANGE,
            id::ATTACK,
            id::HOLD,
            id::RELEASE,
            id::HYSTERESIS,
        ]
    };
    let width = if face.form == FormFactor::Panel { 456 } else { 736 };
    rsx! {
        div { "data-form": "{face.form.id()}", style: "width:{width}px;box-sizing:border-box;padding:12px;background:#20242a;border:1px solid #383f47;border-radius:7px;color:#eff2f4;font-family:sans-serif;display:flex;flex-direction:column;gap:10px;",
            Meter { bypassed: face.bypassed, trim }
            div { style:"display:flex;gap:5px;flex-wrap:wrap;",
                for &name in controls {
                    if let Some((parameter, value)) = hardware::value_of(&face, name) {
                        Control { key:"{name}", name, parameter, value, change:face.on_change }
                    }
                }
            }
        }
    }
}

/// The engine supplies 150 ms RMS levels, so this is the net attenuation over the tap
/// interval. Neither the detector envelope nor the HF gain can be inferred.
fn reading(levels: &[f32], index: usize, trim: f64) -> Option<(f64, f64)> {
    let &[input, output, ..] = levels.get(index..)? else { return None };
    if !input.is_finite() || !output.is_finite() || input <= -120.0 || output <= -120.0 {
        return None;
    }
    Some((input.into(), (f64::from(input - output) + trim).max(0.0)))
}

#[component]
fn Meter(bypassed: bool, trim: f64) -> Element {
    let tap = try_use_context::<Tap>().and_then(|tap| tap.0);
    let live = try_use_context::<LiveTaps>();
    let values = tap
        .zip(live)
        .and_then(|(index, live)| reading(&live.0.read().levels, index, trim))
        .filter(|_| !bypassed);
    let status = if bypassed {
        "BYPASS"
    } else if let Some((_, reduction)) = values {
        if reduction >= 0.5 { "CUT" } else { "PASS" }
    } else {
        "IDLE"
    };
    rsx! {
        div { style:"display:flex;align-items:center;gap:14px;",
            span { style:"font-size:14px;font-weight:700;", "GATE" }
            for (label, colour, value, fill) in [
                ("Input","#69d5bc",values.map(|v|v.0),values.map_or(0.0,|v|60.0+v.0)),
                ("Reduction","#f7b955",values.map(|v|v.1),values.map_or(0.0,|v|v.1))
            ] {
                div { style:"flex:1;display:flex;align-items:center;gap:6px;font-size:11px;",
                    span { "{label}" }
                    div { style:"flex:1;height:6px;background:#101317;border-radius:3px;overflow:hidden;",
                        div { style:"height:6px;background:{colour};width:{(fill/60.0).clamp(0.0,1.0)*100.0}%;" }
                    }
                    span { style:"width:54px;text-align:right;color:{colour};", {value.map_or_else(|| "—".into(),|v|format!("{v:.1} dB"))} }
                }
            }
            span { "data-gate-status":"{status}", title:"Net reduction over 150 ms, excluding output trim. CUT starts at 0.5 dB.",
                style:"width:42px;text-align:right;font-weight:600;font-size:10px;color:#c6cfd8;", "{status}" }
        }
    }
}

#[component]
fn Control(name: &'static str, parameter: Parameter, value: f64, change: EventHandler<(ParameterId, f64)>) -> Element {
    let mut editing = use_signal(|| None::<String>);
    let mut grab = use_signal(|| None::<(f64, f64)>);
    let position = parameter.normalize(value).get();
    let switch = matches!(parameter.unit, Unit::Choice(_) | Unit::Toggle);
    let send = move |v| change.call((ParameterId::name(name), v));
    let reset = parameter.default;
    let next = if value >= parameter.max { parameter.min } else { value + 1.0 };
    let drag = parameter.clone();
    let field = editing.read().clone();
    rsx! {
        div { "data-gate-control":"{name}", "data-value":"{value}", title:"Drag vertically or click a switch. Double-click to reset. Alt+double-click to type.",
            style:"flex:1 0 68px;min-width:68px;background:#15191e;border-radius:4px;overflow:hidden;",
            if let Some(draft) = field {
                input { "data-gate-entry":"{name}", autofocus:true, placeholder:"{parameter.text(value)}",
                    onmounted:move |e| async move {
                        let _ = e.set_focus(true).await; // Hosts without programmatic focus still allow a click.
                    }, value:"{draft}", style:"width:100%;height:44px;box-sizing:border-box;background:#101317;color:white;border:1px solid #69d5bc;",
                    oninput:move |e| editing.set(Some(e.value())),
                    onblur:move |_| editing.set(None),
                    onkeydown:move |e| {
                        e.stop_propagation();
                        match e.key() {
                            Key::Named(NamedKey::Enter) => if let Ok(v)=parameter.parse(&draft) {send(v);editing.set(None);},
                            Key::Named(NamedKey::Escape) => editing.set(None),
                            _ => {}
                        }
                    }
                }
            } else {
                div { style:"padding:6px 4px;cursor:pointer;text-align:center;user-select:none;",
                    onmousedown:move |e| grab.set(Some((e.client_coordinates().y,position))),
                    onmouseup:move |_| grab.set(None),
                    onmouseleave:move |_| grab.set(None),
                    onmousemove:move |e| {
                        if !switch && let Some((y,start))=*grab.peek() {
                            send(hardware::turned(&drag,parameters::Normalized::new(start),y-e.client_coordinates().y));
                        }
                    },
                    onclick:move |e| if switch && !e.modifiers().alt() { send(next); },
                    ondoubleclick:move |e| if e.modifiers().alt() {editing.set(Some(String::new()));} else {send(reset);},
                    div { style:"font-size:10px;color:#acb5c0;", "{parameter.name}" }
                    div { style:"font-size:12px;font-weight:600;margin-top:3px;", "{parameter.text(value)}" }
                }
                div { style:"height:2px;width:{position*100.0}%;background:#69d5bc;" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use headless_window::Headless;

    #[test]
    fn net_reduction_removes_output_trim_and_needs_two_live_taps() {
        assert_eq!(reading(&[-15.0, -34.0, -48.0], 1, 6.0), Some((-34.0, 20.0)));
        assert_eq!(reading(&[-120.0, -120.0], 0, 0.0), None);
        assert_eq!(reading(&[-30.0], 0, 0.0), None);
        assert_eq!(reading(&[-30.0, -120.0], 0, 0.0), None);
    }

    fn example() -> Element {
        let live = use_signal(|| crate::Live {
            levels: vec![-34.0, -54.0],
            ..Default::default()
        });
        use_context_provider(|| LiveTaps(live.into()));
        use_context_provider(|| Tap(Some(0)));
        let parameters = gate::parameters();
        let mut values = use_signal(|| {
            let mut v: Vec<_> = parameters.iter().map(|p| p.default).collect();
            for (name, value) in [
                (id::STYLE, 1.0),
                (id::THRESHOLD, -28.0),
                (id::LENGTH, 250.0),
                (id::REDUCTION, -20.0),
                (id::DEBLEED, 25.0),
            ] {
                v[gate::position(name).unwrap()] = value;
            }
            v
        });
        let change = use_callback(move |(id, value)| {
            let at = gate::parameters().iter().position(|p| p.id == id).unwrap();
            values.write()[at] = value;
        });
        draw(FaceProps {
            parameters,
            values: values(),
            form: FormFactor::LaneTall,
            name: "Gate".into(),
            processor: "fts:gate".into(),
            bypassed: false,
            on_change: change,
            on_bypass: None,
        })
    }

    #[test]
    fn double_click_resets_and_alt_double_click_edits_the_threshold() {
        let mut window = Headless::new(VirtualDom::new(example), (752, 116), 0.0);
        if let Some(dir) = std::env::var_os("GATE_SCREENSHOTS") {
            headless_window::write_png(&std::path::Path::new(&dir).join("drum.png"), &window.pixels()).unwrap();
        }
        assert!(window.middle("[data-gate-status=CUT]").is_some());
        let at = window.middle("[data-gate-control=threshold]").unwrap();
        for _ in 0..2 {
            window.down(at, 10.0);
            window.up(at, 10.0);
        }
        assert!(window.middle("[data-gate-control=threshold][data-value=-30]").is_some());
        window.hold(Modifiers::ALT);
        let at = (at.0 + 14.0, at.1); // Start a new double-click away from the previous pair.
        for _ in 0..2 {
            window.down(at, 1000.0);
            window.up(at, 1000.0);
        }
        window.hold(Modifiers::empty());
        let entry = window.middle("[data-gate-entry=threshold]").expect("value entry");
        if let Some(dir) = std::env::var_os("GATE_SCREENSHOTS") {
            headless_window::write_png(&std::path::Path::new(&dir).join("entry.png"), &window.pixels()).unwrap();
        }
        window.down(entry, 1100.0);
        window.up(entry, 1100.0);
        for key in ["-", "3", "1", "Enter"] {
            window.key(key, 1200.0);
        }
        assert!(window.middle("[data-gate-control=threshold][data-value=-31]").is_some());
        let style = window.middle("[data-gate-control=style]").unwrap();
        window.down(style, 1500.0);
        window.up(style, 1500.0);
        assert!(window.middle("[data-gate-control=attack]").is_some());
        if let Some(dir) = std::env::var_os("GATE_SCREENSHOTS") {
            headless_window::write_png(&std::path::Path::new(&dir).join("classic.png"), &window.pixels()).unwrap();
        }
    }
}
