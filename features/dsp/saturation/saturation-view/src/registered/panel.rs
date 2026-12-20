//! The panel edits the same plain values as automation and saved slots.
use dioxus::prelude::*;
use face::FaceProps;
use parameters::{Normalized, Parameter, ParameterId, Unit};
use saturation::{LEGACY_PARAMETER_COUNT as BASE, STYLES, multiband::*};
use saturation_dsp::multiband::evaluate_style_transfer;

const SOURCES: usize = MB_GLOBAL_PARAMETERS + MAX_BANDS * MB_BAND_PARAMETERS;
const ROUTES: usize = SOURCES + MAX_MOD_SOURCES * MOD_SOURCE_PARAMETERS;
const COLORS: [&str; 6] = ["#ffac69", "#f0ce78", "#78d9bf", "#83baf9", "#bb9cf6", "#ed94b2"];

pub(super) fn draw(props: FaceProps) -> Element {
    rsx! { Editor { face:props } }
}

fn plain(face: &FaceProps, i: usize) -> f64 {
    let p = &face.parameters[BASE + i];
    p.clamp(face.values.get(BASE + i).copied().filter(|v| v.is_finite()).unwrap_or(p.default))
}

fn field(face: &FaceProps, i: usize, label: &str) -> Element {
    control(face, i, label, None)
}

fn control(face: &FaceProps, i: usize, label: &str, choices: Option<Vec<String>>) -> Element {
    let mut param = face.parameters[BASE + i].clone();
    if let Some(names) = choices {
        param.unit = Unit::Choice(names);
    }
    let value = match &param.unit {
        Unit::Choice(names) if plain(face, i) as usize >= names.len() => 0.,
        _ => plain(face, i),
    };
    rsx! { Field { key:"{i}", param, value, label:label.to_owned(), change:face.on_change } }
}

#[derive(Debug, PartialEq)]
enum DoubleClick {
    Reset(f64),
    Type(String),
}

fn double_click(param: &Parameter, value: f64, alt: bool) -> DoubleClick {
    if alt {
        DoubleClick::Type(param.text(value))
    } else {
        DoubleClick::Reset(param.default)
    }
}

#[component]
fn Field(param: Parameter, value: f64, label: String, change: EventHandler<(ParameterId, f64)>) -> Element {
    let mut entry = use_signal(|| None::<String>);
    let id = param.id.clone();
    let send = move |v| change.call((id.clone(), v));
    let reset = send.clone();
    let edit = send.clone();
    let display = param.text(value);
    let gesture = param.clone();
    let scale = param.clone();
    let fill = param.normalize(value).get() * 100.0;
    rsx! {
        div { class:"sat-field", title:"Double-click to reset · Alt + double-click to type",
            ondoubleclick:move |e| match double_click(&gesture,value,e.modifiers().alt()){
                DoubleClick::Type(text)=>entry.set(Some(text)),
                DoubleClick::Reset(value)=>reset(value),
            },
            span { "{label}" }
            if let Some(draft)=entry() {
                input { r#type:"text", autofocus:true, value:draft,
                    oninput:move |e|entry.set(Some(e.value())),
                    onblur:move |_|entry.set(None),
                    onkeydown:move |e|match e.key(){
                        Key::Named(NamedKey::Enter)=>if let Some(v)=entry().and_then(|s|scale.parse(&s).ok()){edit(v);entry.set(None);},
                        Key::Named(NamedKey::Escape)=>entry.set(None), _=>{}
                    }
                }
            }else{
                match &param.unit{
                    Unit::Choice(names)=>rsx!{
                        select { "aria-label":"{label}", value:"{value}", onchange:move |e|if let Ok(v)=e.value().parse(){send(v);},
                            for (i,name) in names.iter().enumerate(){option{value:"{i}",selected:i==value as usize,"{name}"}}
                        }
                    },
                    Unit::Toggle=>rsx!{button{class:if value>=0.5{"lit"}else{""},onclick:move |_|send(if value>=0.5{0.0}else{1.0}),"{display}"}},
                    _=>rsx!{
                        strong{"{display}"}
                        input {r#type:"range","aria-label":"{label}",min:"0",max:"1000",step:"1",value:"{fill*10.0}",
                            oninput:move |e|if let Ok(v)=e.value().parse::<f64>(){send(param.plain(Normalized::new(v/1000.0)));}}
                    }
                }
            }
        }
    }
}

fn curve(style: usize, drive: f64) -> String {
    use std::fmt::Write;
    let mut points = String::new();
    for i in 0..=128 {
        let y = evaluate_style_transfer(&STYLES[style], drive as f32, i as f32 / 64.0 - 1.0);
        write!(&mut points, "{i},{:.2} ", 36.0 - 30.0 * y.clamp(-1.15, 1.15)).expect("string write");
    }
    points
}

fn pad_position(x: f64, y: f64) -> [f64; 2] {
    [(x / 180.).clamp(0., 1.), (1. - y / 112.).clamp(0., 1.)]
}

fn pad_editor(face: &FaceProps, pad: usize) -> Element {
    let at = XY + pad * 3;
    let left = plain(face, at) * 100.;
    let top = (1. - plain(face, at + 1)) * 100.;
    let ids = [face.parameters[BASE + at].id.clone(), face.parameters[BASE + at + 1].id.clone()];
    let change = face.on_change;
    let update = move |x, y| {
        for (id, v) in ids.iter().zip(pad_position(x, y)) {
            change.call((id.clone(), v));
        }
    };
    let drag = update.clone();
    let reset = update.clone();
    rsx! {
        div{class:"sat-pad",key:"{pad}", title:"Drag to set X and Y. Double-click to centre.",
            onmousedown:move|event|{let p=event.element_coordinates();update(p.x,p.y);},
            onmousemove:move|event|if !event.held_buttons().is_empty(){let p=event.element_coordinates();drag(p.x,p.y);},
            ondoubleclick:move |_|reset(90.,56.),
            span{style:"left:{left}%;top:{top}%"}
        }
        {field(face,at,"X")}{field(face,at+1,"Y")}{field(face,at+2,"Bipolar")}
    }
}

#[component]
fn Editor(face: FaceProps) -> Element {
    let mut selected = use_signal(|| 0usize);
    let mut source = use_signal(|| 0usize);
    let mut step = use_signal(|| 0usize);
    let mut pad = use_signal(|| 0usize);
    let mut show_pads = use_signal(|| false);
    let mut route = use_signal(|| 0usize);
    if face.parameters.len() < saturation::PARAMETER_COUNT {
        return super::drive(face);
    }
    let enabled = plain(&face, 0) >= 0.5;
    let count = (1 + plain(&face, 1) as usize).min(MAX_BANDS);
    let band = selected().min(count - 1);
    let b = MB_GLOBAL_PARAMETERS + band * MB_BAND_PARAMETERS;
    let color = COLORS[band];
    let style = &STYLES[plain(&face, b) as usize];
    let s = SOURCES + source() * MOD_SOURCE_PARAMETERS;
    let r = ROUTES + route() * MOD_SLOT_PARAMETERS;
    rsx! {
        div {class:"sat-panel",style:"--heat:{color}",
            style { {include_str!("panel.css")} }
            header {
                h2 {"Saturation"}
                {field(&face,0,"Multiband")}
                if enabled{
                    {field(&face,1,"Bands")}{field(&face,2,"Phase")}{field(&face,3,"Slope")}
                    {field(&face,4,"Oversampling")}{field(&face,5,"Offline")}
                }
            }
            if !enabled{
                {super::drive(face.clone())}
            }else{
                div {class:"sat-bands",
                    for i in 0..count {
                        {let at=MB_GLOBAL_PARAMETERS+i*MB_BAND_PARAMETERS;
                        let profile=plain(&face,at) as usize;
                        let name=STYLES[profile].name;
                        let points=curve(profile,plain(&face,at+1));
                        let tint=COLORS[i];
                        rsx!{
                            button {key:"{i}",style:"--ink:{tint}",class:if i==band{"active"}else{""},onclick:move |_|selected.set(i),
                                span{"0{i+1}"} b{"{name}"}
                                svg {view_box:"0 0 128 72",preserve_aspect_ratio:"none",
                                    path {d:"M0 36H128 M64 0V72 M0 66L128 6",stroke:"#38414b",fill:"none"}
                                    polyline {points,stroke:"currentColor",stroke_width:"2",fill:"none"}
                                }
                            }
                        }}
                    }
                }
                if count>1{
                    div {class:"sat-row",for i in 0..count-1{{field(&face,SPLIT_SLOPES+i,&format!("Slope {} / {}",i+1,i+2))}}}
                    div {class:"sat-row",for i in 0..count-1{{field(&face,10+i,&format!("Split {} / {}",i+1,i+2))}}}
                }
                section {
                    div { class:"sat-row",
                        h3 {"Band {band+1}"} {field(&face,b,"Style")}
                        for (i,label) in ["Auto gain","Solo","Mute","Bypass"].iter().enumerate(){{field(&face,b+8+i,label)}}
                    }
                    p {"{style.description}"}
                    div {class:"sat-row",for (i,label) in ["Drive","Dynamics","Tone","Feedback","Frequency","Mix","Level"].iter().enumerate(){{field(&face,b+1+i,label)}}}
                    div {class:"sat-row",for (i,label) in COLOR_LABELS.iter().enumerate(){{field(&face,COLOR+band*6+i,label)}}}
                }
                section {
                    div {class:"sat-row",h3{"Modulation"}
                        div {class:"sat-tabs",for i in 0..MAX_MOD_SOURCES{
                            button{class:if i==source(){"lit"}else{""},onclick:move |_|source.set(i),"{i+1}"}
                        }}
                    }
                    div {class:"sat-row",{source_fields(&face,s)}}
                    div {class:"sat-row",
                        button {class:if show_pads(){"lit"}else{""},onclick:move |_|show_pads.toggle(),"X/Y pads"}
                        if show_pads(){
                            div {class:"sat-tabs",for i in 0..PADS{
                                button{class:if i==pad(){"lit"}else{""},onclick:move |_|pad.set(i),"{i+1}"}
                            }}
                            {pad_editor(&face,pad())}
                        }
                    }
                    if plain(&face,s)==0. && plain(&face,s+4)==6.{
                        {let o=SOURCE_OPTIONS+source()*SOURCE_STRIDE;
                        let length=plain(&face,o+16).round() as usize;
                        let selected=step().min(length-1);
                        let at=STEP_OPTIONS+source()*48+selected*3;
                        rsx!{
                            div {class:"sat-row",{field(&face,o+16,"Length")}{field(&face,o+27,"Randomness")}
                            div {class:"sat-field",span{"Edit step"}select{value:"{selected}",onchange:move |e|if let Ok(v)=e.value().parse(){step.set(v);},
                            for i in 0..length{option{value:"{i}",selected:i==selected,"Step {i+1}"}}}}
                            {field(&face,at,"Step glide")}{field(&face,at+1,"Curve")}{field(&face,at+2,"Variation")}}
                            div {class:"sat-row sat-steps",for i in 0..plain(&face,o+16).round() as usize{{field(&face,o+i,&format!("Step {}",i+1))}}}
                        }}
                    }
                    div {class:"sat-row",
                        div {class:"sat-field",span{"Route"} select {value:"{route()}",onchange:move |e|if let Ok(v)=e.value().parse(){route.set(v);},
                            for i in 0..MAX_MOD_SLOTS{option{value:"{i}",selected:route()==i,"Slot {i+1}"}}}}
                        {field(&face,r,"From")}{field(&face,r+1,"Destination")}{field(&face,r+2,"Depth")}{field(&face,SLOT_FLAGS+2*route(),"Bypass")}{field(&face,SLOT_FLAGS+2*route()+1,"Invert")}
                    }
                }
                footer { h3{"Master"} {field(&face,MASTER,"Channels")}{field(&face,MASTER+1,"Input pan")}{field(&face,MASTER+2,"Output pan")}{field(&face,MASTER+3,"Free feedback")}{field(&face,MASTER+4,"Bypass all")} }
                div {class:"sat-row", {field(&face,6,"Input")}{field(&face,8,"Global mix")}{field(&face,7,"Output")}{field(&face,9,"Auto gain")} }
            }
        }
    }
}

fn source_fields(face: &FaceProps, s: usize) -> Element {
    let kind = ModSourceKind::from_index(plain(face, s) as usize);
    let xlfo = kind == ModSourceKind::Xlfo;
    let o = SOURCE_OPTIONS + (s - SOURCES) / MOD_SOURCE_PARAMETERS * SOURCE_STRIDE;
    let names = match kind {
        ModSourceKind::Xlfo => Some(XlfoWave::LABELS.iter().map(|n| n.to_string()).collect()),
        ModSourceKind::Midi => Some(MidiSourceKind::LABELS.iter().map(|n| n.to_string()).collect()),
        ModSourceKind::EnvelopeFollower | ModSourceKind::EnvelopeGenerator => {
            let first = if kind == ModSourceKind::EnvelopeFollower {
                "Input"
            } else {
                "MIDI gate"
            };
            Some(
                std::iter::once(first.to_owned())
                    .chain((1..=MAX_BANDS).map(|i| format!("Band {i}")))
                    .chain(["Main input".into(), "Side chain".into()])
                    .collect(),
            )
        }
    };
    rsx! {
        {field(face,s,"Source")}
        {control(face,s+4,if xlfo{"Waveform"}else{"Listen to"},names)}
        if xlfo{
            {field(face,o+24,"MIDI trigger")}{field(face,s+1,"Tempo sync")}
            if plain(face,s+1)>=0.5{{field(face,s+2,"Note")}}else{{field(face,s+3,"Rate")}}
        }
        if kind==ModSourceKind::Midi{
            {field(face,o+25,"Response")}
            if plain(face,s+4)==5.{{field(face,o+17,"CC number")}}
        }
        if kind==ModSourceKind::EnvelopeFollower{{field(face,o+23,"Transients")}}
        if kind==ModSourceKind::EnvelopeGenerator{
            {field(face,o+18,"Delay")}{field(face,o+19,"Hold")}{field(face,o+20,"Decay")}{field(face,o+21,"Sustain")}{field(face,o+22,"Threshold")}{field(face,o+26,"Neutral sustain")}
        }
        if kind!=ModSourceKind::Midi{
            {field(face,s+5,if xlfo{"Phase"}else{"Attack"})}
            {field(face,s+6,if xlfo{"Glide"}else{"Release"})}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use face_form::FormFactor;

    #[test]
    fn double_click_restores_the_default_and_alt_opens_the_displayed_unit() {
        let params = multiband_parameters();
        let split = &params[10];
        assert_eq!(double_click(split, 2200.0, false), DoubleClick::Reset(120.0));
        assert_eq!(double_click(split, 2200.0, true), DoubleClick::Type("2.20 kHz".into()));
        assert_eq!(split.parse("3.5 kHz").unwrap(), 3500.0);
        assert_eq!(params[MB_BAND_PARAMETERS + MB_GLOBAL_PARAMETERS + 1].parse("54%").unwrap(), 0.54);
        assert!(split.parse("NaN").is_err());
    }

    #[test]
    fn pads_center_and_clamp_outside_the_surface() {
        assert_eq!(pad_position(90., 56.), [0.5; 2]);
        assert_eq!(pad_position(-5., -5.), [0., 1.]);
        assert_eq!(pad_position(200., 180.), [1., 0.]);
    }

    fn fixture<const N: usize>() -> Element {
        let parameters = saturation::parameters();
        let mut values: Vec<_> = parameters.iter().map(|p| p.default).collect();
        let v = &mut values[BASE..];
        v[0] = 1.0;
        v[1] = (N - 1) as f64;
        v[2] = if N == 6 { 1.0 } else { 0.0 };
        v[5] = 3.0;
        if N == 6 {
            v[SOURCES + 4] = 6.;
            v[5] = 4.;
            v[MASTER] = 1.;
            v[SPLIT_SLOPES] = 1.;
            v[COLOR + 2] = 2.5;
        }
        v[8] = 0.82;
        for (i, style) in [1, 6, 13, 16, 20, 25].into_iter().enumerate() {
            let b = MB_GLOBAL_PARAMETERS + i * MB_BAND_PARAMETERS;
            v[b] = style as f64;
            v[b + 1] = [0.54, 0.24, 0.7, 0.38, 0.5, 0.3][i];
        }
        v[MB_GLOBAL_PARAMETERS + 2] = 0.22;
        v[MB_GLOBAL_PARAMETERS + 3] = -0.12;
        v[MB_GLOBAL_PARAMETERS + 8] = 1.0;
        v[ROUTES + 1] = 9.0;
        v[ROUTES + 2] = 0.18;
        draw(FaceProps {
            processor: super::super::PROCESSOR.into(),
            parameters,
            values,
            form: FormFactor::Panel,
            name: String::new(),
            bypassed: false,
            on_change: EventHandler::new(|_| {}),
            on_bypass: None,
        })
    }

    #[test]
    fn panel_renders_the_contract_and_dsp_curves() {
        for (count, app) in [(3, fixture::<3> as fn() -> Element), (6, fixture::<6>)] {
            let mut dom = VirtualDom::new(app);
            dom.rebuild_in_place();
            let html = dioxus_ssr::render(&dom);
            assert_eq!(html.matches("<polyline").count(), count);
            for text in [
                "Warm Tube",
                "Global mix",
                "Band 1 Drive",
                "16x HQ",
                "Tempo sync",
                "Slot 50",
                "Drive pan",
                "Presence",
                "Mid / Side",
                "32x HQ",
            ] {
                assert!(html.contains(text), "{text}");
            }
            if let Some(dir) = std::env::var_os("SATURATION_SCREENSHOTS") {
                std::fs::write(
                    std::path::Path::new(&dir).join(format!("bands-{count}.html")),
                    format!("<!doctype html><meta charset=utf-8><body style='margin:0;background:#101419'>{html}"),
                )
                .unwrap();
            }
        }
    }
}
