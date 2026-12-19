//! The full-size Signal face edits the same parameter IDs as the compact faces.
use super::*;
use eq::id;

pub(super) fn draw(face: FaceProps) -> Element {
    rsx! { Panel { face } }
}

#[component]
fn Panel(face: FaceProps) -> Element {
    let mut selected = use_signal(|| 0_usize);
    let band = selected();
    let value = |name: &str, fallback| hardware::plain_of(&face, name, fallback);
    let curve = response(&value, &grid(360));
    let points = curve
        .iter()
        .enumerate()
        .map(|(i, db)| format!("{:.1},{:.1} ", i as f64 * 960.0 / 359.0, 135.0 - db * 7.0))
        .collect::<String>();
    let phase = value(id::PHASE_MODE, 0.0);
    let linear = phase.round() == 2.0;
    let mut snap = use_signal(|| false);
    let frequency = eq::band_id(id::BAND_FREQ, band);
    let pitch = value(&frequency, 1000.0);
    let note = (69.0 + 12.0 * (pitch / 440.).log2()).round() as i32;
    let pitch_name = ["C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B"][note.rem_euclid(12) as usize];
    let apply = face.on_change;
    let freq_param = hardware::value_of(&face, &frequency);
    rsx! {
        div { style: "background:#12171e;color:#eef2f9;font:13px system-ui;padding:16px;box-sizing:border-box;overflow:auto;height:100%;min-width:300px;color-scheme:dark",
            div { style: "display:flex;gap:14px;align-items:center;flex-wrap:wrap",
                strong { style: "font-size:18px;letter-spacing:1px;margin-right:auto", "EQ" }
                for name in [id::PHASE_MODE, id::LINEAR_PHASE_RES, id::CHARACTER, id::PROPORTIONAL_Q, id::PHASE_INVERT] {
                    if name != id::LINEAR_PHASE_RES || linear {
                        {control(&face, name, false)}
                    }
                }
            }
            svg { view_box: "0 0 960 270", width: "100%", style: "background:#0b1017;margin:14px 0 10px;border-radius:6px;display:block",
                for db in [-12, -6, 0, 6, 12] {
                    line { x1: "0", x2: "960", y1: "{135-db*7}", y2: "{135-db*7}", stroke: if db == 0 { "#485562" } else { "#202c37" } }
                    text { x: "8", y: "{130-db*7}", fill: "#93a0ae", font_size: "11", "{db} dB" }
                }
                for hz in [50, 100, 200, 500, 1000, 2000, 5000, 10000] {
                    {let x = x_at(f64::from(hz)); rsx! {
                        line { x1: "{x}", x2: "{x}", y1: "0", y2: "246", stroke: "#202c37" }
                        text { x: "{x}", y: "261", fill: "#93a0ae", font_size: "12", text_anchor: "middle", "{hz}" }
                    }}
                }
                polyline { points, stroke: "#7de0d1", stroke_width: "2.5", fill: "none" }
                for i in 0..eq::BANDS {
                    if value(&eq::band_id(id::BAND_ON, i), 0.0) > 0.5 {
                        {let x = x_at(value(&eq::band_id(id::BAND_FREQ, i), 1000.));
                        let y = 135. - value(&eq::band_id(id::BAND_GAIN, i), 0.) * 7.;
                        rsx! { g { style: "cursor:pointer", onclick: move |_| selected.set(i),
                            circle { cx: "{x}", cy: "{y}", r: "11", fill: if band == i { "#90e7d5" } else { "#abc5ff" } }
                            text { x: "{x}", y: "{y+4.}", text_anchor: "middle", font_size: "11", font_weight: "700", fill: "#101822", "{i+1}" }
                        }}}
                    }
                }
            }
            div { style: "display:flex;gap:4px;flex-wrap:wrap;margin-bottom:14px",
                for i in 0..eq::BANDS {
                    {let active = value(&eq::band_id(id::BAND_ON, i), 0.0) > 0.5;
                    let color = if band == i { "#90e7d5" } else if active { "#abc5ff" } else { "#343f4d" };
                    rsx! { button { style: "background:{color};border:0;color:#080f17;min-width:26px;flex:1;padding:5px 0;border-radius:3px;font-weight:650;cursor:pointer",
                        onclick: move |_| selected.set(i), "{i+1}" } }}
                }
            }
            div { style: "display:flex;align-items:center;gap:12px;margin-bottom:12px",
                strong { "Band {band+1}" }
                button { title: "Snap frequency to the nearest equal-tempered note", onclick: move |_| {
                    snap.toggle();
                    if snap() && let Some((p, _)) = &freq_param {
                        apply.call((p.id.clone(), p.clamp(note_hz(pitch))));
                    }
                }, "Snap {pitch_name}{note.div_euclid(12)-1}" }
                span { style: "color:#96a5b8;margin-left:auto", "Double-click to reset · Alt + double-click to type" }
            }
            div { style: "display:grid;grid-template-columns:repeat(auto-fit,minmax(112px,1fr));gap:12px 10px",
                for field in eq::BAND_IDS {
                    {control(&face, &eq::band_id(field, band), snap() && field == id::BAND_FREQ)}
                }
            }
            div { style: "display:flex;flex-wrap:wrap;gap:16px;border-top:1px solid #33404e;padding-top:14px;margin-top:16px",
                for name in [id::GAIN_SCALE, id::AUTO_GAIN, id::DELTA, id::OUTPUT_PAN, id::OUTPUT] {
                    {control(&face, name, false)}
                }
            }
        }
    }
}

fn x_at(hz: f64) -> f64 {
    (hz / 20.).log10().clamp(0., 3.) * 320.
}

fn note_hz(hz: f64) -> f64 {
    440. * (((hz / 440.).log2() * 12.).round() / 12.).exp2()
}

fn control(face: &FaceProps, name: &str, snap: bool) -> Element {
    let Some((parameter, plain)) = hardware::value_of(face, name) else {
        return rsx! {};
    };
    let label = parameter
        .name
        .split_once(' ')
        .filter(|(n, _)| n.starts_with('B') && n[1..].parse::<usize>().is_ok())
        .map_or(parameter.name.as_str(), |(_, label)| label);
    let label = if label == "Focus" { "Solo" } else { label };
    let label = label.to_owned();
    let (default, low, high) = (parameter.default, parameter.min, parameter.max);
    let callback = face.on_change;
    let solo = name.starts_with("focus_");
    let others = if solo {
        (0..eq::BANDS)
            .filter_map(|i| hardware::value_of(face, &eq::band_id(id::BAND_FOCUS, i)))
            .filter(|(p, v)| p.id != parameter.id && *v > 0.5)
            .map(|(p, _)| p.id)
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let p = parameter.clone();
    let set = move |value: f64| {
        if value > 0.5 {
            for other in &others {
                callback.call((other.clone(), 0.));
            }
        }
        callback.call((p.id.clone(), p.clamp(if snap { note_hz(value) } else { value })));
    };
    let steps = parameter.step_count().unwrap_or_default();
    let options = (0..steps).map(|i| parameter.text(parameter.min + f64::from(i))).collect::<Vec<_>>();
    let parse = move |s: String| parameter.parse(&s).ok();
    rsx! {
        Field { key: "{name}", label, plain, options, default, low, high,
            parse: Callback::new(parse), change: EventHandler::new(set) }
    }
}

#[component]
fn Field(
    label: String,
    plain: f64,
    options: Vec<String>,
    default: f64,
    low: f64,
    high: f64,
    parse: Callback<String, Option<f64>>,
    change: EventHandler<f64>,
) -> Element {
    let mut editing = use_signal(|| false);
    let mut text = use_signal(String::new);
    let style = "width:100%;box-sizing:border-box;background:#202b38;border:1px solid #354353;border-radius:4px;color:#edf4ff;padding:6px;font:13px system-ui";
    rsx! {
        div { style: "display:grid;gap:5px;min-width:90px;flex:1",
            ondoubleclick: move |evt| {
                if evt.modifiers().alt() {
                    text.set(plain.to_string());
                    editing.set(true);
                } else {
                    change.call(default);
                }
            },
            span { style: "color:#aebdce;font-size:11px", "{label}" }
            if editing() {
                input { style, autofocus: true, aria_label: "{label}", value: "{text}",
                    oninput: move |evt| text.set(evt.value()),
                    onblur: move |_| editing.set(false),
                    onkeydown: move |evt| match evt.key() {
                        Key::Named(NamedKey::Enter) => if let Some(v) = parse.call(text()) { change.call(v); editing.set(false); },
                        Key::Named(NamedKey::Escape) => editing.set(false),
                        _ => {}
                    }
                }
            } else if !options.is_empty() {
                select { style, aria_label: "{label}", value: "{plain}", onchange: move |evt| if let Ok(v) = evt.value().parse() { change.call(v); },
                    for (i, option) in options.iter().enumerate() {
                        option { value: "{i}", selected: i as f64 == plain, "{option}" }
                    }
                }
            } else {
                input { style, aria_label: "{label}", r#type: "number", step: "any", min: "{low}", max: "{high}", value: "{plain}",
                    onchange: move |evt| if let Some(v) = parse.call(evt.value()) { change.call(v); }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pitch_snap_uses_concert_a() {
        assert!((note_hz(441.) - 440.).abs() < 1e-8);
        assert!((note_hz(258.) - 261.625565).abs() < 1e-5);
    }

    #[component]
    fn Fixture(mode: f64) -> Element {
        let parameters = eq::parameters();
        let mut values = parameters.iter().map(|p| p.default).collect::<Vec<_>>();
        for (id, value) in [
            ("phase_mode", mode),
            ("linear_phase_res", 2.),
            ("proportional_q", 1.),
            ("gain_1", -4.),
            ("freq_1", 105.),
            ("gain_2", 3.),
            ("freq_2", 9000.),
            ("on_3", 1.),
            ("freq_3", 310.),
            ("gain_3", -5.),
            ("q_3", 1.5),
            ("on_4", 1.),
            ("freq_4", 3400.),
            ("gain_4", 2.5),
            ("q_4", 1.1),
            ("dynrange_1", -4.),
            ("spectral_1", 1.),
            ("character", mode - 1.),
        ] {
            values[eq::position(id).unwrap()] = value;
        }
        rsx! {
            Panel { face: FaceProps {
                parameters, values, form: FormFactor::Panel, name: "EQ".into(), processor: PROCESSOR.into(),
                bypassed: false, on_change: EventHandler::new(|_| {}), on_bypass: None
            }}
        }
    }

    #[test]
    fn render_signal_panel() {
        for mode in [1., 2.] {
            let html = dioxus_ssr::render_element(rsx! { Fixture { mode } });
            assert!(html.contains("Solo") && html.contains("Spectral Density"));
            assert_eq!(html.contains("Linear Phase Resolution"), mode == 2.);
            if let Ok(dir) = std::env::var("EQ_PANEL_CAPTURE") {
                std::fs::write(
                    format!("{dir}/panel-{mode}.html"),
                    format!("<!doctype html><meta charset=utf-8><body style='margin:0;background:#12171e'>{html}"),
                )
                .unwrap();
            }
        }
    }
}
