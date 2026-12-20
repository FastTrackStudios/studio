//! Frequency selection and the selected band's ordinary compressor controls.
use super::*;

const WIDTH: f64 = 928.;
const HEIGHT: f64 = 246.;
const COLORS: [&str; 6] = ["#55b9ff", "#42d8ba", "#d3dc77", "#ffbb60", "#f78685", "#be9afa"];

fn x(hz: f64) -> f64 {
    WIDTH * (hz / 20.).log10() / 3.
}

#[component]
pub(super) fn Bands(face: FaceProps, readings: MeterReadings) -> Element {
    let grab = use_signal(|| None::<Grab>);
    let mut selected = use_signal(|| 0_usize);
    let count = (plain_of(&face, "bands", 2.).round() as usize + 1).clamp(2, 6);
    let index = selected().min(count - 1);
    let color = COLORS[index];
    let on_change = face.on_change;
    let edges: Vec<_> = (0..count - 1).filter_map(|i| value_of(&face, &band_id("split", i))).collect();
    let edge_limits: Vec<_> = edges.iter().map(|(_, hz)| *hz).collect();
    let move_edge = EventHandler::new(move |(id, value): (ParameterId, f64)| {
        if let Some(i) = (0..edge_limits.len()).find(|&i| id == ParameterId::name(band_id("split", i))) {
            let low = if i == 0 { 20. } else { edge_limits[i - 1] * 1.07 };
            let high = edge_limits.get(i + 1).map_or(20000., |hz| hz / 1.07);
            on_change.call((id, value.clamp(low.min(high), high)));
        } else {
            on_change.call((id, value));
        }
    });
    let mut path = String::from("M0 246");
    for (i, db) in readings.spectrum_db.iter().enumerate() {
        let at = WIDTH * i as f64 / 95.;
        let y = HEIGHT * (-f64::from(*db) / 90.).clamp(0., 1.);
        let _ = write!(path, " L{at:.1} {y:.1}");
    }
    path.push_str(" L928 246 Z");
    let knobs: Vec<_> = comp::BAND_PARAMS
        .iter()
        .filter_map(|name| value_of(&face, &band_id(&format!("mb_{name}"), index)))
        .collect();
    rsx! {
        KnobSurface{grab,on_change:move_edge,class:"face face-pro-c",
            style:"display:flex; flex-direction:column; width:{PANEL_WIDTH}px; height:{PANEL_HEIGHT}px; max-width:100%; box-sizing:border-box; overflow:auto; background:{BG_SHELL}; color:{INK}; padding:14px 24px; gap:12px; font-family:DejaVu Sans,sans-serif; border:1px solid {BORDER}; border-radius:8px; user-select:none;",
            div {style:"display:flex; align-items:center; gap:12px;",
                strong {style:"font-size:14px; letter-spacing:2px;", "FTS COMP" }
                span {style:"font-size:11px; color:{CYAN};","MULTIBAND"}
                PillButton {data_id:"wide",label:"WIDEBAND",active:false,accent:CYAN,on_click:move |_|on_change.call((ParameterId::name("bands"),0.)),on_reset:move |_|on_change.call((ParameterId::name("bands"),0.))}
                div {style:"flex:1;"}
                for name in ["bands","phase","lookahead","mix","makeup"] {
                    if let Some((parameter,plain))=value_of(&face,name) {
                        ProCKnob {parameter,plain,label_override:if name=="makeup"{Some("Output".into())}else{None},size:48.,accent:CYAN,grab,on_change}
                    }
                }
            }
            div {style:"position:relative; flex:none; width:{WIDTH}px; height:{HEIGHT}px; background:{BG_SCOPE}; border:1px solid {BORDER};",
                svg {width:"{WIDTH}",height:"{HEIGHT}",
                    for db in [15,30,45,60,75] {
                        line {x1:"0",x2:"928",y1:"{HEIGHT*db as f64/90.}",y2:"{HEIGHT*db as f64/90.}",stroke:"{BORDER_SUBTLE}"}
                    }
                    for (hz,label) in [(50.,"50"),(100.,"100"),(200.,"200"),(500.,"500"),(1000.,"1k"),(2000.,"2k"),(5000.,"5k"),(10000.,"10k")]{
                        line{x1:"{x(hz)}",x2:"{x(hz)}",y1:"0",y2:"246",stroke:"{BORDER_SUBTLE}"}
                        text{x:"{x(hz)+3.}",y:"239",font_size:"10",fill:"{INK_MUTED}","{label}"}
                    }
                    path {d:"{path}",fill:"#44779c",fill_opacity:"0.42",stroke:"#84b4dd",stroke_width:"1.5"}
                    for i in 0..count {
                        {let start=if i==0{0.}else{x(edges[i-1].1)};
                        let end=edges.get(i).map_or(WIDTH,|e|x(e.1));
                        let gr=f64::from(readings.band_gr_db[i]);
                        let h=(gr.abs()*6.).min(140.);
                        let tint=COLORS[i];
                        rsx!{
                            rect{x:"{start}",y:"0",width:"{(end-start).max(0.)}",height:"246",fill:"{tint}",opacity:if index==i{"0.12"}else{"0.035"},onclick:move |_|selected.set(i)}
                            rect{x:"{start}",width:"{(end-start).max(0.)}",y:if gr>=0.{"0".into()}else{format!("{}",HEIGHT-h)},height:"{h}",fill:"{tint}",opacity:"0.57"}
                        }}
                    }
                }
                for (i,(parameter,plain)) in edges.into_iter().enumerate(){
                    KnobControl{key:"edge-{i}",parameter,plain,grab,on_change:move_edge,horizontal_log_width:WIDTH,label:"Crossover",text:format!("{plain:.1}"),size:54.,accent:CYAN,
                        style:"position:absolute; top:0; left:{x(plain)-8.}px; width:16px; height:215px; display:flex; flex-direction:column; align-items:center; cursor:ew-resize;",
                        readout:rsx!{span{style:"padding:3px 5px; border-radius:3px; background:#313944; color:{INK}; font:10px monospace; white-space:nowrap;","{plain:.0} Hz"}},
                        div {style:"width:2px; height:186px; flex:none; background:{COLORS[i]};"}
                    }
                }
            }
            div{style:"display:flex; gap:5px;",
                for i in 0..count {
                    button{style:"flex:1; padding:8px; background:{BG_CARD}; color:{COLORS[i]}; border:1px solid {BORDER}; border-bottom:3px solid {COLORS[i]}; font-size:11px; cursor:pointer;",onclick:move |_|selected.set(i),"Band {i+1}    {readings.band_gr_db[i]:.1} dB GR"}
                }
            }
            div {style:"display:flex; align-items:center; gap:16px; padding:12px; background:{BG_CARD}; border-radius:6px;",
                strong{style:"color:{color};font-size:12px;","BAND {index+1}"}
                for (parameter,plain) in knobs.iter().take(9).cloned() {
                    ProCKnob{parameter,plain,size:58.,accent:color,grab,on_change}
                }
            }
            div {style:"display:flex; align-items:center; gap:22px; padding:0 12px;",
                span{style:"color:{INK_MUTED};font-size:11px;","KEY"}
                for (parameter,plain) in knobs.into_iter().skip(9) {
                    ProCKnob{parameter,plain,size:48.,accent:color,grab,on_change}
                }
                div{style:"flex:1;"}
                {render_meters(&readings,165.,80.)}
            }
        }
    }
}
