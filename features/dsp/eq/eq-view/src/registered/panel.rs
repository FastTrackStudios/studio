//! The full-size Signal face edits the same parameter IDs as the compact faces.
use super::*;
use eq::id;

pub(super) fn draw(face: FaceProps) -> Element {
    if hardware::plain_of(&face, id::MODEL, 0.) > 0.5 {
        return super::eq_face(face);
    }
    rsx! {
        components::DropdownRoom { style: "position:relative;height:100%;min-width:300px", Panel { face } }
    }
}

#[component]
fn Panel(face: FaceProps) -> Element {
    let mut help = use_signal(|| false);
    let mut selected = use_signal(|| 0_usize);
    let band = selected();
    let initial = try_consume_context::<std::sync::Arc<eq_dsp::analyzer::Analyzer>>();
    let source = use_signal(|| initial.as_ref().map(|a| a.id()));
    let snapshot = use_signal(|| initial.as_ref().map(|a| a.snapshot()).unwrap_or_default());
    let mut grabbing = use_signal(|| false);
    let file = use_signal(|| None);
    let mut drag = use_signal(|| None::<(f64, f64, f64)>);
    let grab_face = face.clone();
    let mut moving = use_signal(|| None::<(usize, f64, f64, f64, f64)>);
    let node_face = face.clone();
    let mut drawing = use_signal(|| false);
    let mut stroke = use_signal(Vec::<(f64, f64)>::new);
    let mut width = use_signal(|| 960.);
    let edit_face = face.clone();
    let point = move |evt: &MouseEvent| {
        let p = evt.element_coordinates();
        ((p.x * 960. / width()).clamp(0., 960.), (p.y * 960. / width()).clamp(0., 270.))
    };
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
        div { class: "eq-mix-panel", style: "background:#12171e;color:#eef2f9;font:13px system-ui;padding:16px;box-sizing:border-box;overflow:auto;height:100%;min-width:300px;color-scheme:dark",
            style { ".eq-mix-panel button {{ color:#dce7f3; background:#263342; border:1px solid #415267; border-radius:4px; font:12px system-ui; padding:4px 8px; cursor:pointer }} .eq-mix-panel button:hover {{ border-color:#90e7d5 }} .eq-mix-panel button:disabled {{ opacity:.5;cursor:default }}" }
            div { style: "display:flex;gap:14px;align-items:center;flex-wrap:wrap",
                strong { style: "font-size:18px;letter-spacing:1px;margin-right:auto", "EQ" }
                for name in [id::MODEL, id::PHASE_MODE, id::LINEAR_PHASE_RES, id::CHARACTER, id::PROPORTIONAL_Q, id::PHASE_INVERT] {
                    if name != id::LINEAR_PHASE_RES || linear {
                        {control(&face, name, false)}
                    }
                }
            }
            div { style: "display:flex;align-items:center;gap:10px;flex-wrap:wrap;margin-top:12px",
                button { onclick: move |_| { grabbing.set(false); drawing.toggle(); stroke.write().clear(); }, if drawing() { "Cancel sketch" } else { "Sketch" } }
                button { onclick:move |_| help.toggle(), if help() {"Hide help"} else {"Help"} }
                history::HistoryBar { face: face.clone(), band }
                tools::Monitor { face: face.clone(), selected, snapshot, source, grabbing, file, drawing }
            }
            if help() {
                div {style:"line-height:1.6;margin:10px 0;color:#c4d1df",
                    div { strong {"Sketch  "} "Draw boosts and cuts across the graph. Drag numbered bands to adjust frequency and gain. Click a piano key to tune a band." }
                    div { strong {"Grab peaks  "} "Choose a monitor, freeze the spectrum with Grab peaks, then drag a blue peak up or down." }
                    div { strong {"Match EQ  "} "Choose a comparison or WAV, capture a passage, and set the correction amount and band limit. Applying uses disabled bands." }
                    div { strong {"MIDI Learn  "} "Expand the monitored EQ, choose a target, press Learn CC and move a controller. Edits here affect the monitored instance." }
                }
            }
            svg { onresize: move |event| if let Ok(size) = event.get_content_box_size() && size.width > 0. { width.set(size.width); },
                view_box: "0 0 960 270", width: "100%", style: "background:#0b1017;margin:14px 0 10px;border-radius:6px;display:block",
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
                {tools::spectrum(&snapshot.read())}
                polyline { points, stroke: "#7de0d1", stroke_width: "2.5", fill: "none" }
                for i in 0..eq::BANDS {
                    if value(&eq::band_id(id::BAND_ON, i), 0.0) > 0.5 {
                        {let x = x_at(value(&eq::band_id(id::BAND_FREQ, i), 1000.));
                        let y = 135. - value(&eq::band_id(id::BAND_GAIN, i), 0.) * 7.;
                        // A bypassed band is still here to edit, and faint.
                        let opacity = if value(&eq::band_id(id::BAND_BYPASS, i), 0.) > 0.5 { "0.4" } else { "1" };
                        rsx! { g { style: "cursor:move", opacity,
                            onmousedown: move |evt| {
                                evt.prevent_default();
                                let p=evt.client_coordinates();
                                selected.set(i);
                                moving.set(Some((i,x,y,p.x,p.y)));
                            },
                            circle { cx: "{x}", cy: "{y}", r: "11", fill: if band == i { "#90e7d5" } else { "#abc5ff" } }
                            text { x: "{x}", y: "{y+4.}", text_anchor: "middle", font_size: "11", font_weight: "700", fill: "#101822", "{i+1}" }
                        }}}
                    }
                }
                if let Some((i,x,y,px,py))=moving() {
                    rect {width:"960",height:"270",fill:"transparent",style:"cursor:move",
                        onmousemove:move |evt| {
                            let p=evt.client_coordinates();
                            let (hz,gain)=node_position(x+(p.x-px)*960./width(),y+(p.y-py)*960./width(),snap());
                            for (field,v) in [(id::BAND_FREQ,hz),(id::BAND_GAIN,gain)] {
                                if let Some((param,_))=hardware::value_of(&node_face,&eq::band_id(field,i)){
                                    node_face.on_change.call((param.id.clone(),param.clamp(v)));
                                }
                            }
                        },
                        onmouseup:move |_|moving.set(None),
                        onmouseleave:move |_|moving.set(None)
                    }
                }
                if grabbing() && !drawing() {
                    for (hz,db) in tools::peaks(&snapshot.read()) {
                        { let x=x_at(hz); let y=(-db*2.5).clamp(6.,240.); rsx! {
                            circle { cx:"{x}",cy:"{y}",r:"6",stroke:"#fff",fill:"#3673bd",style:"cursor:ns-resize",
                                onmousedown:move |evt| {evt.prevent_default();drag.set(Some((hz,evt.client_coordinates().y,0.)));},
                                title { "{hz:.0} Hz · Drag up or down to create a bell" }
                            }
                        }}
                    }
                    if let Some((hz,start,gain))=drag() {
                        line {x1:"{x_at(hz)}",x2:"{x_at(hz)}",y1:"135",y2:"{135.-gain*7.}",stroke:"#ffe595",stroke_width:"3"}
                        text { x:"{x_at(hz).clamp(10.,810.)}", y:"24",fill:"#ffe595","{hz:.0} Hz   {gain:.1} dB" }
                        rect { width:"960",height:"270",fill:"transparent",style:"cursor:ns-resize",
                            onmousemove:move |evt| drag.set(Some((hz,start,((start-evt.client_coordinates().y)*960./width()/7.).clamp(-18.,18.)))),
                            onmouseup:move |_| {
                                if gain.abs()>0.05 && let Some(i)=tools::add_bells(&grab_face,&[(hz,gain,4.)]) {selected.set(i);}
                                drag.set(None);
                            },
                            onmouseleave:move |_| drag.set(None)
                        }
                    }
                }
                if drawing() {
                    polyline { stroke: "#ffce84", fill: "none", stroke_width: "2", points: stroke.read().iter().map(|(x,y)| format!("{x},{y} ")).collect::<String>() }
                    rect { width: "960", height: "270", fill: "transparent", style: "cursor:crosshair",
                        onmousedown: move |evt| stroke.set(vec![point(&evt)]),
                        onmousemove: move |evt| if !stroke.peek().is_empty() { stroke.write().push(point(&evt)); },
                        onmouseup: move |_| {
                            if let Some(i) = tools::add_bells(&edit_face, &fitting::sketch(&stroke.read())) { selected.set(i); }
                            stroke.write().clear();
                            drawing.set(false);
                        },
                        onmouseleave: move |_| stroke.write().clear()
                    }
                }
            }
            if grabbing() { div {style:"margin-bottom:12px","Drag a blue peak vertically to create a bell. The spectrum stays frozen while grabbing." } }
            {keyboard(&face,band,pitch)}
            div { style: "display:flex;gap:4px;flex-wrap:wrap;margin-bottom:14px",
                for i in 0..eq::BANDS {
                    {let active = value(&eq::band_id(id::BAND_ON, i), 0.0) > 0.5;
                    let ink = if active || band == i { "#080f17" } else { "#d4dfeb" };
                    let bypassed = active && value(&eq::band_id(id::BAND_BYPASS, i), 0.) > 0.5;
                    let (mark, title) = if bypassed { ("line-through", "Bypassed") } else { ("none", "") };
                    let color = if band == i { "#90e7d5" } else if active { "#abc5ff" } else { "#343f4d" };
                    rsx! { button { title, style: "text-decoration:{mark};background:{color};border:0;color:{ink};min-width:26px;flex:1;padding:5px 0;border-radius:3px;font-weight:650;cursor:pointer",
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
                for field in eq::BAND_IDS.into_iter().chain([id::BAND_BYPASS]) {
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

pub(super) fn x_at(hz: f64) -> f64 {
    (hz / 20.).log10().clamp(0., 3.) * 320.
}

fn node_position(x: f64, y: f64, snap: bool) -> (f64, f64) {
    let hz = 20. * 10_f64.powf(x.clamp(0., 960.) / 320.);
    (if snap { note_hz(hz) } else { hz }, ((135. - y) / 7.).clamp(-18., 18.))
}

fn note_hz(hz: f64) -> f64 {
    440. * (((hz / 440.).log2() * 12.).round() / 12.).exp2()
}

pub(super) fn control(face: &FaceProps, name: &str, snap: bool) -> Element {
    let Some((parameter, plain)) = hardware::value_of(face, name) else {
        return rsx! {};
    };
    let label = parameter
        .name
        .split_once(' ')
        .filter(|(n, _)| n.starts_with('B') && n[1..].parse::<usize>().is_ok())
        .map_or(parameter.name.as_str(), |(_, label)| label);
    let label = match label {
        "Focus" => "Solo",
        "Freq" => "Frequency (Hz)",
        "Gain" => "Gain (dB)",
        "Dyn Range" => "Range (dB)",
        "Dyn Threshold" => "Threshold (dB)",
        "Dyn Attack" => "Attack (%)",
        "Dyn Release" => "Release (%)",
        "Dyn Ext SC" => "External key",
        "SC Low" => "Key low (Hz)",
        "SC High" => "Key high (Hz)",
        "Scale" => "Scale (%)",
        "Output" => "Output (dB)",
        _ => label,
    };
    let label = if label == "Slope" {
        let db = if plain <= 6. {
            plain * 6.
        } else if plain <= 7. {
            36. + (plain - 6.) * 12.
        } else {
            48. + (plain - 7.) * 24.
        };
        if plain >= 9.5 {
            "Slope · Brickwall".to_owned()
        } else {
            format!("Slope · {:.1} dB/oct", db.min(96.))
        }
    } else {
        label.to_owned()
    };
    let default = parameter.default;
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
        Field { key: "{name}", label, plain, options, default,
            parse: Callback::new(parse), change: EventHandler::new(set) }
    }
}

/// A value as its field says it: to two decimals, a zero without its sign.
fn typed_as(plain: f64) -> String {
    format!("{}", (plain * 100.0).round() / 100.0 + 0.0)
}

#[component]
fn Field(
    label: String,
    plain: f64,
    options: Vec<String>,
    default: f64,
    parse: Callback<String, Option<f64>>,
    change: EventHandler<f64>,
) -> Element {
    let mut editing = use_signal(|| false);
    let mut text = use_signal(String::new);
    let mut typing = move || {
        text.set(plain.to_string());
        editing.set(true);
    };
    let style = "width:100%;box-sizing:border-box;background:#202b38;border:1px solid #354353;border-radius:4px;color:#edf4ff;padding:6px;font:13px system-ui";
    rsx! {
        div { style: "display:grid;gap:5px;min-width:90px;flex:1",
            ondoubleclick: move |evt| {
                if evt.modifiers().alt() {
                    typing();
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
            } else if let [off, on] = &options[..] {
                button { style: "{style};text-align:left", role: "switch", aria_label: "{label}", aria_checked: "{plain > 0.5}",
                    onclick: move |_| change.call(f64::from(plain <= 0.5)), if plain > 0.5 { "{on}" } else { "{off}" } }
            } else if !options.is_empty() {
                components::Dropdown { style, aria_label: "{label}",
                    shown: options.get(plain as usize).cloned().unwrap_or_default(),
                    rows: components::choices(&options, Some(plain as usize)),
                    onpick: move |n| change.call(n as f64),
                    onreset: move |()| change.call(default),
                    ontype: move |()| typing() }
            } else {
                input { "data-number": "{label}", style, aria_label: "{label}", r#type: "text", inputmode: "decimal", value: "{typed_as(plain)}",
                    onkeydown: move |event| event.stop_propagation(),
                    onkeyup: move |event| event.stop_propagation(),
                    onchange: move |evt| if let Some(v) = parse.call(evt.value()) { change.call(v); }
                }
            }
        }
    }
}

fn keyboard(face: &FaceProps, band: usize, pitch: f64) -> Element {
    let Some((p, _)) = hardware::value_of(face, &eq::band_id(id::BAND_FREQ, band)) else {
        return rsx! {};
    };
    let change = face.on_change;
    let step = 320. * 2_f64.log10() / 12.;
    rsx! {
        svg { width:"100%",view_box:"0 0 960 35",style:"display:block;margin:-8px 0 12px",
            for black in [false,true] {
                for midi in 16..=135 {
                    if matches!(midi%12,1|3|6|8|10)==black {
                        {let hz=440.*2_f64.powf(f64::from(midi-69)/12.);
                        let id=p.id.clone();
                        let x=x_at(hz);
                        let left=if black {step*0.4} else if matches!(midi%12,0|5) {step*0.5} else {step};
                        let right=if black {step*0.4} else if matches!(midi%12,4|11) {step*0.5} else {step};
                        let color=if (pitch/hz).log2().abs()<1./24. {"#61d5c4"} else if black {"#151c26"} else {"#d8e3ed"};
                        let note=["C","C♯","D","D♯","E","F","F♯","G","G♯","A","A♯","B"][midi as usize%12];
                        rsx! {
                            rect { x:"{x-left}",y:"0",width:"{left+right}",height:if black {"20"} else {"34"},fill:color,stroke:"#12171e",stroke_width:"0.7",style:"cursor:pointer",
                                onclick:move |_| change.call((id.clone(),hz)),
                                title { "{note}{midi/12-1} · {hz:.2} Hz" }
                            }
                            if midi%12==0 {text {x:"{x}",y:"31",font_size:"7",text_anchor:"middle",fill:"#131a21",pointer_events:"none","C{midi/12-1}"}}
                        }}
                    }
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
        assert_eq!(node_position(320., 107., false), (200., 4.));
        assert!((node_position(x_at(441.), 135., true).0 - 440.).abs() < 1e-8);
        assert!((note_hz(441.) - 440.).abs() < 1e-8);
        assert!((note_hz(258.) - 261.625565).abs() < 1e-5);
    }

    fn measured_spectrum() -> std::sync::Arc<eq_dsp::analyzer::Analyzer> {
        use eq_dsp::analyzer::{Analyzer, AnalyzerSettings};
        let (analyzer, mut feed) = Analyzer::new(0xE012, 48_000.);
        analyzer.set_label("Lead");
        analyzer.set_settings(AnalyzerSettings {
            show_collisions: true,
            show_external: true,
            freeze: true,
            ..Default::default()
        });
        let harmonics = |root: f32| {
            (0..16384)
                .map(|i| {
                    let t = i as f32 * std::f32::consts::TAU / 48000.;
                    (1..=36).map(|k| (root * k as f32 * t).sin() * 0.25 / k as f32).sum::<f32>()
                })
                .collect::<Vec<_>>()
        };
        feed.push_post(&harmonics(220.));
        feed.push_sidechain(&harmonics(330.));
        analyzer.tick(25.);
        assert!(analyzer.snapshot().collision.iter().any(|&v| v > 0.));
        analyzer
    }

    #[component]
    fn Fixture(mode: f64) -> Element {
        if mode == 2. {
            provide_context(measured_spectrum());
        }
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
            ("bypass_4", 1.),
        ] {
            values[eq::position(id).unwrap()] = value;
        }
        draw(FaceProps {
            session: None,
            parameters,
            values,
            form: FormFactor::Panel,
            name: "EQ".into(),
            processor: PROCESSOR.into(),
            bypassed: false,
            on_change: EventHandler::new(|_| {}),
            on_bypass: None,
        })
    }

    #[test]
    fn render_signal_panel() {
        for mode in [1., 2.] {
            let html = dioxus_ssr::render_element(rsx! { Fixture { mode } });
            assert!(html.contains("Solo") && html.contains("Spectral Density"));
            assert_eq!(html.contains("Linear Phase Resolution"), mode == 2.);
            // The app's window draws no text in a field of the "number" kind.
            assert!(html.contains("inputmode=\"decimal\"") && !html.contains("type=\"number\""));
            if let Ok(dir) = std::env::var("EQ_PANEL_CAPTURE") {
                std::fs::write(
                    format!("{dir}/panel-{mode}.html"),
                    format!("<!doctype html><meta charset=utf-8><body style='margin:0;background:#12171e'>{html}"),
                )
                .unwrap();
            }
        }
    }

    #[test]
    fn a_field_says_its_value_to_two_decimals() {
        let said = [1_000., 0.300_000_012, 349.228_231, -0.001, -4.5].map(typed_as);
        assert_eq!(said, ["1000", "0.3", "349.23", "0", "-4.5"]);
    }

    /// Every band but the first two bypassed and not in use; a bell drawn
    /// into the third, and what the panel sent for it.
    #[component]
    fn Sketched() -> Element {
        let parameters = eq::parameters();
        let mut values = parameters.iter().map(|p| p.default).collect::<Vec<_>>();
        for band in 2..eq::BANDS {
            values[eq::bypass_position(band)] = 1.;
        }
        let mut sent = use_hook(|| CopyValue::new(Vec::new()));
        let face = FaceProps {
            session: None,
            parameters,
            values,
            form: FormFactor::Panel,
            name: "EQ".into(),
            processor: PROCESSOR.into(),
            bypassed: false,
            on_change: EventHandler::new(move |(id, value): (parameters::ParameterId, f64)| sent.write().push(format!("{id:?}={value}"))),
            on_bypass: None,
        };
        let band = tools::add_bells(&face, &[(1_000., 6., 1.)]);
        rsx! { "{band:?} {sent.read().join(\" \")}" }
    }

    #[test]
    fn a_bell_drawn_into_a_bypassed_band_is_heard() {
        let html = dioxus_ssr::render_element(rsx! { Sketched {} });
        assert!(
            html.contains("Some(2)") && html.contains("bypass_3") && html.contains("on_3"),
            "{html}"
        );
        assert!(!html.contains("bypass_4"), "{html}");
    }

    #[test]
    fn a_bypassed_band_is_flat_and_shown_as_bypassed() {
        let of = |bypassed: f64| {
            let value = move |id: &str, fallback: f64| match id {
                "on_3" => 1.,
                "gain_3" => 12.,
                "bypass_3" => bypassed,
                _ => fallback,
            };
            response(&value, &[1_000.])[0]
        };
        assert!(of(0.) > 3. && of(1.).abs() < 0.1, "{} and {}", of(0.), of(1.));
        let html = dioxus_ssr::render_element(rsx! { Fixture { mode: 1. } });
        assert!(html.contains("line-through") && html.contains("Bypass"));
    }
}
