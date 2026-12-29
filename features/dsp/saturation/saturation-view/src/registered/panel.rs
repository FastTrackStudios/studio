//! The panel edits the same plain values as automation and saved slots.
mod ffp;
mod gestures;
mod import;
mod sequence;
mod spectrum;
use dioxus::prelude::*;
#[derive(Clone, Copy)]
struct Routing {
    drag: Signal<Option<usize>>,
    connect: EventHandler<(usize, ModTarget)>,
    route: Signal<usize>,
    source: Signal<usize>,
    show_pads: Signal<bool>,
    pad: Signal<usize>,
}
use face::{
    DragSurface, FaceProps,
    hardware::{EditKey, edit_key},
};
use parameters::{Normalized, Parameter, ParameterId, Unit};
use saturation::{LEGACY_PARAMETER_COUNT as BASE, STYLES, multiband::*};
use saturation_dsp::multiband::evaluate_style_transfer;

const SOURCES: usize = MB_GLOBAL_PARAMETERS + MAX_BANDS * MB_BAND_PARAMETERS;
const ROUTES: usize = SOURCES + MAX_MOD_SOURCES * MOD_SOURCE_PARAMETERS;
const COLORS: [&str; 6] = ["#ffac69", "#f0ce78", "#78d9bf", "#83baf9", "#bb9cf6", "#ed94b2"];

pub(super) fn draw(props: FaceProps) -> Element {
    let slot = props.session.as_ref().map(|s| s.slot.clone()).unwrap_or_default();
    rsx! {
        components::DropdownRoom{style:"position:relative;width:100%;height:100%", Editor { key:"{slot}", face:props } }
    }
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
    let links = gestures::target(i).map_or_else(Vec::new, |target| {
        (0..MAX_MOD_SLOTS)
            .filter_map(|slot| {
                let at = ROUTES + slot * 3;
                if plain(face, at + 1) != target.to_index() as f64 {
                    return None;
                }
                Some(Link {
                    slot,
                    source: plain(face, at) as usize,
                    muted: plain(face, SLOT_FLAGS + slot * 2) > 0.,
                    depth: plain(face, at + 2),
                    id: face.parameters[BASE + at + 2].id.clone(),
                })
            })
            .collect()
    });
    rsx! { Field { key:"{i}", index:i, param, value, links, label:label.to_owned(), change:face.on_change } }
}

#[derive(Clone, PartialEq)]
struct Link {
    slot: usize,
    source: usize,
    muted: bool,
    depth: f64,
    id: ParameterId,
}

fn slot(route: usize) -> String {
    format!("Slot {}", route + 1)
}

fn source_label(from: usize) -> String {
    if from < MAX_MOD_SOURCES {
        format!("S{}", from + 1)
    } else {
        format!("XY{} {}", 1 + (from - MAX_MOD_SOURCES) / 2, if from % 2 == 0 { "X" } else { "Y" })
    }
}

/// A route's depth, -1 to 1, with its slider's thumb at `at`: in tenths of a
/// percent, as it is said.
fn depth_at(at: f64) -> f64 {
    ((at * 2. - 1.) * 1000.).round() / 1000.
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
fn Field(index: usize, param: Parameter, value: f64, links: Vec<Link>, label: String, change: EventHandler<(ParameterId, f64)>) -> Element {
    let Routing {
        mut drag,
        connect,
        mut route,
        mut source,
        mut show_pads,
        mut pad,
    } = use_context::<Routing>();
    let target = gestures::target(index);
    let mut entry = use_signal(|| None::<String>);
    let id = param.id.clone();
    let send = move |v| change.call((id.clone(), v));
    let reset = send.clone();
    let edit = send.clone();
    let display = param.text(value);
    let gesture = param.clone();
    let scale = param.clone();
    let fill = param.normalize(value).get();
    let nudge = param.step_count().map_or(0.01, |n| 1. / f64::from(n.saturating_sub(1).max(1)));
    rsx! {
        DragSurface { cross_controls:true, moved:move |_|{}, style:"display:contents",
            released:move|_|if let (Some(source),Some(destination))=(drag(),target){connect.call((source,destination));drag.set(None);},
            div { class:if target.is_some()&&drag().is_some(){"sat-field sat-destination"}else{"sat-field"},
            ondragover:move|e|if target.is_some(){e.prevent_default();},
            ondrop:move|e|{e.prevent_default();if let (Some(source),Some(destination))=(drag(),target){connect.call((source,destination));drag.set(None);}},
            title:"Double-click to reset · Alt + double-click to type",
            ondoubleclick:move |e| match double_click(&gesture,value,e.modifiers().alt()){
                DoubleClick::Type(text)=>entry.set(Some(text)),
                DoubleClick::Reset(value)=>reset(value),
            },
            span { "{label}" }
            if !links.is_empty(){
                div{class:"sat-assigned",ondoubleclick:move |e|e.stop_propagation(),
                    for link in links{
                        {let Link{slot,source:from,depth,id,muted}=link;
                        let origin=source_label(from);
                        let depth_id=id.clone();
                        rsx!{div{key:"{slot}",class:if muted{"muted"}else{""},
                            button{title:"Show route {slot+1}",onclick:move |_|{
                                route.set(slot);show_pads.set(from>=MAX_MOD_SOURCES);
                                if from<MAX_MOD_SOURCES{source.set(from);}else{pad.set((from-MAX_MOD_SOURCES)/2);}
                            },"{origin}"}
                            components::Slider{class:"sat-depth",aria_label:"{origin} to {label} depth",title:"{depth*100.:+.1}%",
                                ink:"#71e8c4",style:"flex:1;",from:0.5,step:0.005,at:(depth+1.)/2.,
                                onmove:move |at|{route.set(slot);change.call((depth_id.clone(),depth_at(at)));},
                                onreset:move |()|change.call((id.clone(),0.))}
                        }}
                        }
                    }
                }
            }
            if let Some(draft)=entry() {
                input { r#type:"text", autofocus:true, value:draft,
                    oninput:move |e|entry.set(Some(e.value())),
                    onblur:move |_|entry.set(None),
                    onkeydown:move |e|{e.stop_propagation();match edit_key(e.key()){
                        Some(EditKey::Commit)=>if let Some(v)=entry().and_then(|s|scale.parse(&s).ok()){edit(v);entry.set(None);},
                        Some(EditKey::Cancel)=>entry.set(None), None=>{}}
                    }
                }
            }else{
                match &param.unit{
                    Unit::Choice(names)=>{
                        let (start,back)=(param.default,send.clone());
                        rsx!{
                            components::Dropdown{class:"sat-choice",aria_label:"{label}",shown:display.clone(),
                                rows:components::choices(names,Some(value as usize)),
                                onpick:move |i|send(i as f64),onreset:move |()|back(start)}
                        }
                    },
                    Unit::Toggle=>rsx!{button{class:if value>=0.5{"lit"}else{""},onclick:move |_|send(if value>=0.5{0.0}else{1.0}),"{display}"}},
                    _=>rsx!{
                        strong{"{display}"}
                        components::Slider{class:"sat-slide",aria_label:"{label}",ink:"var(--heat)",at:fill,step:nudge,
                            onmove:move |at|send(param.plain(Normalized::new(at)))}
                    }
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
        DragSurface{released:move |_|{},class:"sat-pad",key:"{pad}", title:"Drag to set X and Y. Double-click to centre.",
            pressed:move|event:MouseEvent|{let p=event.element_coordinates();update(p.x,p.y);},
            moved:move|event:MouseEvent|if !event.held_buttons().is_empty(){let p=event.element_coordinates();drag(p.x,p.y);},
            ondoubleclick:move |_|reset(90.,56.),
            span{style:"left:{left}%;top:{top}%"}
        }
        {field(face,at,"X")}{field(face,at+1,"Y")}{field(face,at+2,"Bipolar")}
    }
}

#[component]
fn Editor(face: FaceProps) -> Element {
    let mut group = use_signal(|| 1usize);
    let mut learn = use_signal(|| None::<usize>);
    let levels = use_signal(|| [0f32; MAX_MOD_SOURCES]);
    let online = use_signal(|| false);
    let mut drag = use_signal(|| None::<usize>);
    let mut full = use_signal(|| false);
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
    let original = face.clone();
    let connect = use_callback(move |(from, to)| {
        if let Some((i, edits)) = gestures::route(&original, from, to) {
            gestures::commit(&original, edits, None);
            route.set(i);
            full.set(false);
        } else {
            full.set(true);
        }
    });
    use_context_provider(|| Routing {
        drag,
        connect,
        route,
        source,
        pad,
        show_pads,
    });
    let mut face = face;
    let before = face.clone();
    face.on_change = use_callback(move |(id, value): (ParameterId, f64)| {
        if let Some(index) = before.parameters[BASE..].iter().position(|p| p.id == id) {
            let snapped = (SOURCE_OPTIONS..XY).contains(&index)
                && (index - SOURCE_OPTIONS) % SOURCE_STRIDE < 16
                && plain(&before, SOURCE_SHAPE + (index - SOURCE_OPTIONS) / SOURCE_STRIDE * SHAPE_STRIDE + 6) >= 0.5;
            let value = if snapped { (value * 8.).round() / 8. } else { value };
            let edits = gestures::group(&before, index, value, group(), count);
            if edits.len() > 1 {
                gestures::commit(&before, edits, None);
            } else {
                before.on_change.call((id, value));
            }
        } else {
            before.on_change.call((id, value));
        }
    });
    let band = selected().min(count - 1);
    let b = MB_GLOBAL_PARAMETERS + band * MB_BAND_PARAMETERS;
    let color = COLORS[band];
    let style = &STYLES[plain(&face, b) as usize];
    let s = SOURCES + source() * MOD_SOURCE_PARAMETERS;
    let r = ROUTES + route() * MOD_SLOT_PARAMETERS;
    rsx! {
        DragSurface {class:"sat-panel",moved:move |_|{},released:move |_|drag.set(None),style:"--heat:{color}",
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
                gestures::Presets{face:face.clone()}
                spectrum::Display{face:face.clone(),count,learn,online,levels}
                div {class:"sat-bands",
                    for i in 0..count {
                        {let at=MB_GLOBAL_PARAMETERS+i*MB_BAND_PARAMETERS;
                        let profile=plain(&face,at) as usize;
                        let name=STYLES[profile].name;
                        let points=curve(profile,plain(&face,at+1));
                        let tint=COLORS[i];
                        rsx!{
                            button {key:"{i}",style:"--ink:{tint}",class:if i==band||group()&(1<<i)!=0{"active"}else{""},title:"Shift-click to group bands",
                                onclick:move |e|{
                                    if e.modifiers().shift(){
                                        let mask=(group()^(1<<i))&((1<<count)-1);
                                        if mask!=0{group.set(mask);selected.set(if mask&(1<<i)!=0{i}else{mask.trailing_zeros() as usize});}
                                    }else{group.set(1<<i);selected.set(i);}
                                },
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
                        h3 {"Band {band+1}"}
                        if count>1{button{class:if group().count_ones()>1{"lit"}else{""},onclick:move |_|group.set(if group().count_ones()>1{1<<band}else{(1<<count)-1}),
                            if group().count_ones()>1{"Ungroup"}else{"Link all"}}}
                        {field(&face,b,"Style")}
                        for (i,label) in ["Auto gain","Solo","Mute","Bypass"].iter().enumerate(){{field(&face,b+8+i,label)}}
                    }
                    p {"{style.description}"}
                    div {class:"sat-row",for (i,label) in ["Drive","Dynamics","Tone","Feedback","Frequency","Mix","Level"].iter().enumerate(){{field(&face,b+1+i,label)}}}
                    div {class:"sat-row",for (i,label) in COLOR_LABELS.iter().enumerate(){{field(&face,COLOR+band*6+i,label)}}}
                }
                section {
                    div {class:"sat-row",h3{"Modulation"}
                        div {class:"sat-tabs",for i in 0..MAX_MOD_SOURCES{
                            DragSurface{style:"display:contents",cross_controls:true,pressed:move |_:MouseEvent|drag.set(Some(i)),moved:move |_|{},released:move |_|drag.set(None),
                            button{class:if i==source(){"lit"}else{""},draggable:"true",title:"Drag to a control to route",
                                ondragstart:move |_|drag.set(Some(i)),ondragend:move |_|drag.set(None),
                                onclick:move |_|source.set(i),"{i+1}" SourceMeter{levels,index:i}}}
                        }}
                    }
                    div {class:"sat-row sat-source-fields",{source_fields(&face,s)}
                        button{disabled:!online(),class:if learn().is_some(){"lit"}else{""},title:"Assign the next incoming CC to this source",onclick:move|_|learn.set(if learn().is_none(){Some(source())}else{None}),
                            if let Some(n)=learn(){"Move CC · {n+1} ×"}else{"MIDI learn"}}
                    }
                    if full(){p{"All 50 routes are in use. Clear a destination first."}}
                    div {class:"sat-row",
                        button {class:if show_pads(){"lit"}else{""},onclick:move |_|show_pads.toggle(),"X/Y pads"}
                        if show_pads(){
                            div {class:"sat-tabs",for i in 0..PADS{
                                button{class:if i==pad(){"lit"}else{""},onclick:move |_|pad.set(i),"{i+1}"}
                            }}
                            {pad_editor(&face,pad())}
                            for axis in 0..2 {
                                {let from=MAX_MOD_SOURCES+2*pad()+axis;
                                rsx!{
                                    DragSurface{style:"display:contents",cross_controls:true,pressed:move |_:MouseEvent|drag.set(Some(from)),moved:move |_|{},released:move |_|drag.set(None),
                                    button{draggable:"true",title:"Drag this axis to a control",
                                        ondragstart:move |_|drag.set(Some(from)),ondragend:move |_|drag.set(None),
                                        if axis==0{"Route X"}else{"Route Y"}}}
                                }}
                            }
                        }
                    }
                    if plain(&face,s)==0. && plain(&face,s+4)==6.{
                        {let o=SOURCE_OPTIONS+source()*SOURCE_STRIDE;
                        let length=plain(&face,o+16).round() as usize;
                        let selected=step().min(length-1);
                        let at=STEP_OPTIONS+source()*48+selected*3;
                        rsx!{
                            div {class:"sat-row",{field(&face,o+16,"Length")}{field(&face,SOURCE_SHAPE+source()*SHAPE_STRIDE+6,"Snap")}{field(&face,o+27,"Randomness")}
                            div {class:"sat-field",span{"Edit step"}components::Dropdown{class:"sat-choice",aria_label:"Edit step",shown:format!("Step {}",selected+1),
                                rows:components::choices((1..=length).map(|i|format!("Step {i}")),Some(selected)),onpick:move |i|step.set(i)}}
                            {field(&face,at,"Step glide")}{field(&face,at+1,"Curve")}{field(&face,at+2,"Variation")}}
                            {sequence::draw(&face,source(),length,step)}
                            div {class:"sat-row sat-steps",for i in 0..plain(&face,o+16).round() as usize{{field(&face,o+i,&format!("Step {}",i+1))}}}
                        }}
                    }
                    {route_list(&face,route,source,pad,show_pads,selected,group)}
                    div {class:"sat-row",
                        div {class:"sat-field",span{"Route"} components::Dropdown{class:"sat-choice",aria_label:"Route",shown:slot(route()),
                            rows:components::choices((0..MAX_MOD_SLOTS).map(slot),Some(route())),onpick:move |i|route.set(i)}}
                        {field(&face,r,"From")}{field(&face,r+1,"Destination")}{field(&face,r+2,"Depth")}{field(&face,SLOT_FLAGS+2*route(),"Bypass")}{field(&face,SLOT_FLAGS+2*route()+1,"Invert")}
                    }
                }
                footer { h3{"Master"} {field(&face,MASTER,"Channels")}{field(&face,MASTER+1,"Input pan")}{field(&face,MASTER+2,"Output pan")}{field(&face,MASTER+3,"Free feedback")}{field(&face,MASTER+4,"Bypass all")} }
                div {class:"sat-row", {field(&face,6,"Input")}{field(&face,8,"Global mix")}{field(&face,7,"Output")}{field(&face,9,"Auto gain")} }
            }
        }
    }
}

#[component]
fn SourceMeter(levels: Signal<[f32; MAX_MOD_SOURCES]>, index: usize) -> Element {
    let value = levels.read()[index].clamp(-1., 1.) * 50.;
    let start = 50. + value.min(0.);
    let width = value.abs();
    rsx! {i{class:"sat-meter",style:"left:{start}%;width:{width}%"}}
}

fn route_list(
    face: &FaceProps,
    mut route: Signal<usize>,
    mut source: Signal<usize>,
    mut pad: Signal<usize>,
    mut show_pads: Signal<bool>,
    mut selected: Signal<usize>,
    mut group: Signal<usize>,
) -> Element {
    let live: Vec<_> = (0..MAX_MOD_SLOTS).filter(|i| plain(face, ROUTES + i * 3 + 1) > 0.).collect();
    if live.is_empty() {
        return rsx! {p{"Drag a numbered source to a control to add a route."}};
    }
    rsx! {
        div{class:"sat-links",
            for i in live{
                {let at=ROUTES+i*3;
                let from=plain(face,at) as usize;
                let origin=source_label(from);
                let dest=ModTarget::from_index(plain(face,at+1) as usize);
                let label=dest.label();
                let depth=plain(face,at+2)*if plain(face,SLOT_FLAGS+2*i+1)>0.{-100.}else{100.};
                let muted=plain(face,SLOT_FLAGS+2*i)>0.;
                let change=face.on_change;
                let id=face.parameters[BASE+at+1].id.clone();
                rsx!{
                    div{key:"{i}",class:if muted{"muted"}else{""},
                        button{class:if i==route(){"lit"}else{""},title:"Show source and destination",onclick:move |_|{
                            route.set(i);show_pads.set(from>=MAX_MOD_SOURCES);
                            if from<MAX_MOD_SOURCES{source.set(from);}else{pad.set((from-MAX_MOD_SOURCES)/2);}
                            if let ModTarget::Band{band,..}|ModTarget::Color{band,..}=dest{selected.set(band);group.set(1<<band);}
                        },"{origin} → {label}  {depth:+.1}%"}
                        button{title:"Remove route","aria-label":"Remove route {i+1}",onclick:move |_|change.call((id.clone(),0.)),"×"}
                    }
                }}
            }
        }
    }
}

fn source_fields(face: &FaceProps, s: usize) -> Element {
    let kind = ModSourceKind::from_index(plain(face, s) as usize);
    let shape = SOURCE_SHAPE + (s - SOURCES) / MOD_SOURCE_PARAMETERS * SHAPE_STRIDE;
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
            if plain(face,s+1)>=0.5{{field(face,s+2,"Note")}{field(face,shape+5,"Period")}}else{{field(face,s+3,"Rate")}}
        }
        if xlfo{{field(face,shape,"Rate offset")}{field(face,shape+1,"Balance")}}
        if kind==ModSourceKind::Midi{
            {field(face,o+25,"Response")}
            if plain(face,s+4)==5.{{field(face,o+17,"CC number")}}
        }
        if kind==ModSourceKind::EnvelopeFollower{{field(face,o+23,"Transients")}}
        if kind==ModSourceKind::EnvelopeGenerator{
            {field(face,o+18,"Delay")}{field(face,o+19,"Hold")}{field(face,o+20,"Decay")}{field(face,o+21,"Sustain")}{field(face,o+22,"Threshold")}{field(face,o+26,"Neutral sustain")}{field(face,shape+2,"Attack slope")}{field(face,shape+3,"Decay slope")}{field(face,shape+4,"Release slope")}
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
            for i in 0..16 {
                v[STEP_OPTIONS + 3 * i] = 0.75;
                v[STEP_OPTIONS + 3 * i + 1] = 3.;
            }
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
        let id = format!("spectrum-fixture-{N}");
        let _processor = use_hook(|| {
            use saturation_dsp::multiband::{MultibandConfig, MultibandProcessor, ProcessSpec, monitor::Analyzer};
            let mut config = MultibandConfig::new().with_band_count(N);
            config.crossover_mode = CrossoverMode::from_index(v[2] as usize);
            config.stereo.mid_side = N == 6;
            for (i, band) in config.bands.iter_mut().enumerate() {
                let at = MB_GLOBAL_PARAMETERS + i * MB_BAND_PARAMETERS;
                band.style_index = v[at] as usize;
                band.drive = v[at + 1];
                band.dynamics = v[at + 2];
                band.tone = v[at + 3];
                band.auto_gain = v[at + 8] > 0.;
            }
            if N == 6 {
                config.mod_sources[0].mode = 6;
                config.mod_sources[0].options.glide = [0.75; 16];
                config.mod_sources[0].options.shapes = [3; 16];
                config.split_slopes[0] = Some(CrossoverSlope::Db6);
                config.bands[0].eq_db[0] = 2.5;
            }
            let mut processor = MultibandProcessor::new(&config.prepare(ProcessSpec::new(48000., 256).unwrap()).unwrap()).unwrap();
            processor.monitor(&id);
            let mut seed = 413u32;
            let mut l = vec![0.; 8192];
            let mut r = l.clone();
            for (i, (a, b)) in l.iter_mut().zip(&mut r).enumerate() {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let noise = (seed as f64 / u32::MAX as f64 - 0.5) * 0.13;
                let x = i as f64 * std::f64::consts::TAU / 48000.;
                *a = noise + 0.32 * (x * 94.).sin() + 0.19 * (x * 375.).sin() + 0.08 * (x * 1300.).sin();
                *b = 0.8 * *a - noise + 0.05 * (x * 4500.).sin();
            }
            processor.process_stereo(&mut l[..6144], &mut r[..6144]).unwrap();
            Analyzer::default().poll(&id, N);
            processor.process_stereo(&mut l[6144..], &mut r[6144..]).unwrap();
            std::rc::Rc::new(processor)
        });
        draw(FaceProps {
            session: Some(face::PanelSession {
                slot: id,
                state: None,
                apply: EventHandler::new(|_| {}),
            }),
            processor: super::super::PROCESSOR.into(),
            parameters,
            values,
            form: FormFactor::Panel,
            name: String::new(),
            bypassed: false,
            on_change: {
                let told = try_consume_context::<Told>();
                EventHandler::new(move |change| {
                    if let Some(told) = &told {
                        told.0.borrow_mut().push(change);
                    }
                })
            },
            on_bypass: None,
        })
    }

    /// What the panel asked for.
    #[derive(Clone, Default)]
    struct Told(std::rc::Rc<std::cell::RefCell<Vec<(ParameterId, f64)>>>);

    /// In the app's own window, which draws less than a browser does.
    #[test]
    fn its_sliders_are_drawn_and_move_what_they_say() {
        let told = Told::default();
        let mut window = headless_window::Headless::new(VirtualDom::new(fixture::<3>).with_root_context(told.clone()), (1100, 900), 0.);
        window.settle(16.);
        if let Some(dir) = std::env::var_os("SATURATION_SCREENSHOTS") {
            headless_window::write_png(&std::path::Path::new(&dir).join("window-3.png"), &window.pixels()).unwrap();
        }
        let mut drag = |slider: &str, now: f64| {
            let (x, y) = window
                .middle(&format!("{slider} [data-thumb]"))
                .unwrap_or_else(|| panic!("no thumb at {slider}"));
            told.0.borrow_mut().clear();
            window.down((x, y), now);
            window.settle(now + 10.);
            // Down too, off the slider.
            window.move_to((x + 20., y + 30.), true, now + 20.);
            window.up((x + 20., y + 30.), now + 30.);
            window.settle(now + 40.);
            told.0.borrow().last().cloned().unwrap_or_else(|| panic!("{slider} moved nothing"))
        };
        let parameters = saturation::parameters();
        let index = |id: &ParameterId| parameters[BASE..].iter().position(|p| p.id == *id).unwrap();
        let (drive, to) = drag("[aria-label=Drive]", 1000.);
        assert_eq!(index(&drive), MB_GLOBAL_PARAMETERS + 1);
        assert!(to > 0.54, "{to}");
        let (split, to) = drag("[data-split=1]", 2000.);
        assert_eq!(index(&split), 11, "the second crossover, though the first lies over it");
        assert!(to > parameters[BASE + 11].default, "{to} Hz");
        let (depth, to) = drag(".sat-depth", 3000.);
        assert_eq!(index(&depth), ROUTES + 2);
        assert!(to > 0.18, "{to}");
    }

    #[test]
    fn a_routes_depth_is_nothing_in_the_middle() {
        assert_eq!([0., 0.5, 0.59, 1.].map(depth_at), [-1., 0., 0.18, 1.]);
    }

    #[test]
    fn the_lists_offer_every_style_quality_and_channel_mode() {
        let parameters = saturation::parameters();
        let offered = |name: &str| {
            parameters
                .iter()
                .any(|p| matches!(&p.unit, Unit::Choice(names) if names.iter().any(|n| n == name)))
        };
        for name in ["Warm Tube", "16x HQ", "32x HQ", "Mid / Side"] {
            assert!(offered(name), "{name}");
        }
    }

    #[test]
    fn panel_renders_the_contract_and_dsp_curves() {
        for (count, app) in [(3, fixture::<3> as fn() -> Element), (6, fixture::<6>)] {
            let mut dom = VirtualDom::new(app);
            dom.rebuild_in_place();
            let html = dioxus_ssr::render(&dom);
            let (bands, steps) = html.split_once("class=\"sat-sequence\"").unwrap_or((&html, ""));
            assert_eq!(bands.matches("<polyline").count(), count);
            assert_eq!(steps.matches("<polyline").count(), if count == 6 { 16 } else { 0 });
            for text in [
                "Import .ffp",
                "Remove route 1",
                "BAND OUTPUT · dBFS",
                "Link all",
                "MIDI learn",
                "Copy A to B",
                "Global mix",
                "Band 1 Drive",
                "Tempo sync",
                "Load preset…",
                "Slot 1",
                "Drive pan",
                "Presence",
            ] {
                assert!(html.contains(text), "{text}");
            }
            // The lists are drawn when they're opened: the page says what's chosen.
            assert!(
                !html.contains("Slot 50") && !html.contains("<select"),
                "no list is on the page unopened"
            );
            assert!(!html.contains("type=\"range\""), "the app's window draws none");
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

/// Use the face's preset calibration and parameter IDs for offline replacements too.
pub fn saved_program(bytes: &[u8]) -> Result<(Vec<(String, f64)>, String), &'static str> {
    let params = saturation::parameters();
    let (program, muted) = ffp::replacement(bytes, &params)?;
    let mut values = Vec::with_capacity(program.edits.len());
    for (i, value) in program.edits {
        let ParameterId::Name(name) = &params[BASE + i].id else {
            return Err("Unknown saturation parameter");
        };
        values.push((name.clone(), value));
    }
    let mut report = format!(
        "{} settings · {} modulation routes · {} skipped · {} limited · nearest quality and drive styles",
        values.len(),
        program.routes,
        program.skipped,
        program.limited
    );
    if muted > 0 {
        report.push_str(&format!(" · {muted} envelope routes muted because Punch Tape follows the input"));
    }
    Ok((values, report))
}
