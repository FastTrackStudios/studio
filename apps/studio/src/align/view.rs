use super::*;

#[component]
pub(crate) fn Window() -> Element {
    let screen: Screen = use_context();
    if !(screen.align)() {
        return rsx! {};
    }
    rsx! {Choose{}}
}

#[component]
fn Choose() -> Element {
    let screen: Screen = use_context();
    let mut open = screen.align;
    let mut kit = use_signal(|| false);
    // Samples on the hits already: others are offered, in their place.
    let swaps = use_hook(|| crate::replace::kit::swap_view::has_samples(&screen.project.peek()));
    let mode = use_signal(|| !samples::groups(&screen.project.peek(), &screen.timeline.peek().presence.tracks).is_empty());
    rsx! {div{style:"position:absolute;inset:0;z-index:800;background:#080a0ec9;display:flex;align-items:center;justify-content:center;",
        crate::dialogs::Escape {close:move |_|open.set(false)}
        if kit(){
            if swaps {crate::replace::kit::swap_view::Panel{}} else {crate::replace::kit::view::Panel{}}
        }
        else{
            div{style:"display:flex;flex-direction:column;max-width:96%;max-height:96%;gap:6px;overflow:auto;",
                button{ "data-kit-open":"yes",style:"flex:none;align-self:flex-start;background:#254a75;color:white;border-radius:6px;padding:10px 16px;",onclick:move |_|kit.set(true),if swaps {"Drum samples…"} else {"Kit on the hits…"}}
                if mode(){samples::Panel{mode}}else{Load{}}
            }
        }
    }}
}

#[component]
fn Load() -> Element {
    crate::screen::use_dialog_keys();
    let screen: Screen = use_context();
    let mut open = screen.align;
    let Some(hub) = screen.platform.hub.as_ref() else {
        return rsx! {button{onclick:move |_|open.set(false),"No engine · Close"}};
    };
    let engine = hub.borrow().engine().clone();
    let stop = engine.clone();
    use_drop(move || {
        stop.audition.stop();
    });
    let song = use_hook(|| screen.project.peek().clone());
    let from = use_hook(|| {
        let timeline = screen.timeline.peek();
        timeline.presence.time_selection.map_or(timeline.presence.edit_cursor, |r| r.start)
    });
    let mut ready = use_signal(|| None::<Result<Kit, String>>);
    use_hook(|| {
        let engine = engine.clone();
        let song = song.clone();
        let timeline = screen.timeline.peek();
        let tracks = timeline.presence.tracks.clone();

        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || drop(tx.send(measure(&engine, &song, &tracks, None, from))));
        spawn(async move {
            loop {
                match rx.try_recv() {
                    Ok(result) => {
                        ready.set(Some(result));
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => futures_timer::Delay::new(std::time::Duration::from_millis(40)).await,
                    Err(_) => {
                        ready.set(Some(Err("Measurement interrupted".into())));
                        break;
                    }
                }
            }
        });
    });
    let mut refused = screen.refused;
    match ready() {
        Some(Ok(data)) => rsx! {Page{data,
            close:move |_|open.set(false),
            apply:move |(kit,items):(Kit,bool)|{
                if *screen.project.peek()!=song{refused.set(Some("Song changed. Measure again.".into()));open.set(false);return}
                let edits=if items {
                    match kit.item_edits(&song,from) {
                        Ok(edits) => edits,
                        Err(why) => { refused.set(Some(why)); return }
                    }
                } else { kit.edits(&song) };
                if !edits.is_empty(){screen.run_actions(edits)}
                open.set(false);
            },
            listen:move |x:Vec<f32>|{
                let rate=engine.audition.rate as usize;
                let generation=engine.audition.stop();
                let samples=(0..x.len()*rate/RATE).map(|i|[x[i*RATE/rate];2]).collect();
                if let Err(why)=engine.audition.play(generation,samples){refused.set(Some(why))}
            }
        }},
        other => {
            let text = other.and_then(Result::err).unwrap_or_else(|| "Measuring microphones…".into());
            rsx! {
                div { class: "fts-w-box", style: "width:420px;",
                    window_parts::Head { title: "Align microphones", onclose: move |()| open.set(false) }
                    div { class: "fts-w-note", "{text}" }
                }
            }
        }
    }
}

fn wave(m: &Mic, fix: Fix, t: usize) -> String {
    use std::fmt::Write;
    let points = (t - 480..t + 960).map(|i| m.sample(i, fix)).collect::<Vec<_>>();
    let peak = points.iter().map(|x| x.abs()).fold(1e-6f32, f32::max);
    let mut s = String::new();
    for (i, v) in points.iter().enumerate() {
        write!(s, "{i},{:.1} ", 66. - v * 60. / peak).unwrap()
    }
    s
}
fn delay(f: Fix) -> String {
    format!(
        "{:+}  ·  {:+.3} ms  {}",
        f.samples,
        f.samples as f64 / 48.,
        if f.flip { "Ø" } else { "+" }
    )
}

#[component]
pub(super) fn Page(data: Kit, close: EventHandler<()>, apply: EventHandler<(Kit, bool)>, listen: EventHandler<Vec<f32>>) -> Element {
    let mut kit = use_signal(|| data);
    let mut first = use_signal(|| true);
    let mut focus = use_signal(|| {
        kit.peek()
            .mics
            .iter()
            .position(|m| m.name.to_lowercase().contains("snare"))
            .unwrap_or(0)
    });
    let mut after = use_signal(|| true);
    let mut phrase = use_signal(|| false);
    let k = kit.read();
    let selected = focus();
    let a = &k.mics[k.reference];
    let b = &k.mics[selected];
    let kick = if first() {
        k.mics
            .iter()
            .find(|m| m.name.to_lowercase().contains("kick") && !m.name.to_lowercase().contains("trig"))
            .unwrap_or(b)
    } else {
        b
    };
    let button = "background:#303741;color:#ecf2fa;border:0;border-radius:3px;padding:5px 8px;font:inherit;";
    let row = "display:grid;grid-template-columns:40px 165px 157px 157px 110px 102px 1fr;align-items:center;min-height:30px;gap:4px;padding:0 8px;";
    let mut adjust = move |(i, by): (usize, i32)| {
        let mut k = kit.write();
        if k.reference == i || k.mics[i].follows.is_some() {
            return;
        }
        let m = &mut k.mics[i];
        m.apply = true;
        if by == 0 {
            m.proposed.flip ^= true
        } else {
            m.proposed.samples = (m.proposed.samples + by).clamp(-4800, 4800)
        }
        k.link();
    };
    rsx! {
        div{style:"width:1040px;max-width:100%;max-height:96%;overflow:scroll;padding:18px;background:#191e25;color:#dbe2eb;font:13px sans-serif;display:flex;flex-direction:column;gap:8px;",
            tabindex:0,autofocus:true,
            onkeydown:move|e|{
                e.stop_propagation();
                let i=focus();
                match e.key().to_string().as_str(){
                    "u"|"U"=>{let mut k=kit.write();if i!=k.reference && k.mics[i].follows.is_none(){k.mics[i].apply^=true;k.link()}},
                    "Escape"=>close.call(()),"ArrowUp"=>{first.set(false);focus.set(i.saturating_sub(1))},"ArrowDown"=>{first.set(false);focus.set((i+1).min(kit.peek().mics.len()-1))},
                    "ArrowLeft"=>adjust((i,-1)),"ArrowRight"=>adjust((i,1)),"f"|"F"=>adjust((i,0)),
                    "a"|"A"=>listen.call(kit.peek().matched(None)[0].clone()),"b"|"B"=>listen.call(kit.peek().matched(None)[1].clone()),
                    _=>{}
                }
            },
            div{style:"display:flex;align-items:center;gap:10px;",
                strong{style:"font-size:18px;","Align microphones"}
                span{style:"margin-left:auto;color:#75b8ff;","Reference · {a.name}"}
                button{style:button,disabled:selected==k.reference || !b.audio.iter().any(|x|x.abs()>1e-7),onclick:move |_|{
                    // The reference button is disabled on silent rows.
                    kit.write().choose(focus()).expect("audible reference");
                },"Use focused mic"}
                button{style:button,onclick:move |_|close.call(()),"Close"}
            }
            div{style:"display:flex;gap:10px;color:#9caebe;",
                span{style:"color:#75b8ff;","{a.name}"} span{style:"color:#ffb865;","Microphone"}
                span{if after(){"After"}else{"Before"}}
                button{style:button, "data-anchors":"toggle",disabled:selected==k.reference,onclick: move |_| phrase.toggle(),
                    if phrase() {"Hide phrase anchors"} else {"Preview phrase anchors"}
                }
            }
            if phrase() && selected!=k.reference {
                Phrase { key:"{k.reference}-{selected}", reference:a.clone(),target:b.clone() }
            }
            div{style:"display:flex;gap:10px;",
                for (n,(title,mic)) in [("Kick",kick),("Snare",b)].into_iter().enumerate(){
                    div{style:"width:49%;background:#10151b;padding:6px;",
                        {format!("{} hit   ·   {}   ·   30 ms    r {:+.3}",title,mic.name,correlation(a,mic,mic.value(after()),k.hits[n]))}
                        svg{view_box:"0 0 1440 132",width:"100%",height:"100",preserve_aspect_ratio:"none",
                            path{d:"M0 66H1440 M480 0V132",stroke:"#394553",stroke_width:"2"}
                            polyline{fill:"none",stroke:"#75b8ff",stroke_width:"2",points:wave(a,a.old,k.hits[n])}
                            polyline{fill:"none",stroke:"#ffb865",stroke_width:"2",points:wave(mic,mic.value(after()),k.hits[n])}
                        }
                    }
                }
            }
            div{style:"display:flex;gap:12px;color:#b5cbe0;",
                for p in k.readings(){
                    span{style:"width:49%;",{format!("{} pair   r {:+.3} → {:+.3}    ·    20–120 Hz   {:.2} → {:.2} dBFS",p.drum,p.before.r,p.after.r,p.before.low_dbfs,p.after.low_dbfs)}}
                }
            }
            div{style:"{row}color:#97a8bd;",span{"Use"}span{"Microphone"}span{"Before · smp / ms"}span{"Proposed · smp / ms"}span{"r before → after"}span{"Sample / Ø"}span{"Status"}}
            div{style:"overflow:scroll;min-height:120px;",
                for (i,m) in k.mics.iter().enumerate(){
                    div{style:"{row}border-top:1px solid #2b323a;",background:if selected==i{"#233f5e"}else{"#191e25"},
                        button{role:"checkbox",aria_checked:if m.apply{"true"}else{"false"},aria_label:"Use {m.name}",
                            style:"width:17px;height:17px;border-radius:3px;border:1px solid #66778b;padding:0;color:white;display:flex;align-items:center;justify-content:center;",
                            background:if m.apply{"#176cbc"}else{"#10151b"},disabled:i==k.reference||m.follows.is_some(),
                            onclick:move |_|{let mut k=kit.write();k.mics[i].apply^=true;k.link();},
                            if m.apply{svg{width:"14",height:"14",view_box:"0 0 16 16",path{d:"M3 8L6 11L13 4",fill:"none",stroke:"white",stroke_width:"2"}}}
                        }
                        button{style:"{button}text-align:left;background:transparent;",onclick:move |_|{first.set(false);focus.set(i)},"{m.name}"}
                        span{{delay(m.old)}}span{{delay(m.proposed)}}
                        span{{format!("{:+.2} → {:+.2}",correlation(a,m,m.old,k.at(i)),correlation(a,m,m.value(true),k.at(i)))}}
                        div{if i!=k.reference && m.follows.is_none(){
                            for (text,by) in [("−",-1),("+",1),("Ø",0)]{
                                button{style:button,onclick:move |_|{first.set(false);focus.set(i);adjust((i,by))},"{text}"}
                            }
                        }}
                        span{style:"color:#a8b8ca;","{m.reason}"}
                    }
                }
            }
            div{style:"display:flex;gap:8px;align-items:center;",
                for (name,changed,pair) in [("Kit A",false,false),("Kit B",true,false),("Pair A",false,true),("Pair B",true,true)]{
                    button{style:button,onclick:move |_|{after.set(changed);listen.call(kit.peek().matched(pair.then_some(focus()))[usize::from(changed)].clone());},"{name}"}
                }
                button{style:button,onclick:move |_|listen.call(Vec::new()),"Stop"}
                span{style:"color:#9fafc0;","Level matched · 48 kHz"}
                button{style:"{button}margin-left:auto;",onclick:move |_| apply.call((kit(),true)),"Apply to items"}
                button{style:"{button}background:#196bc1;",onclick:move |_|apply.call((kit(),false)),"Apply to tracks"}
            }
        }
    }
}

/// Matching a phrase can take longer than a frame. Changing either mic
/// drops the old receiver, so the preview can never show another pair.
#[component]
fn Phrase(reference: Mic, target: Mic) -> Element {
    let name = target.name.clone();
    let rows = use_resource(move || {
        let (tx, rx) = std::sync::mpsc::channel();
        let (a, b) = (reference.clone(), target.clone());
        std::thread::spawn(move || {
            let _ = tx.send(items::anchors(&a, &b));
        });
        async move {
            loop {
                match rx.try_recv() {
                    Ok(anchors) => return anchors,
                    Err(std::sync::mpsc::TryRecvError::Empty) => futures_timer::Delay::new(std::time::Duration::from_millis(20)).await,
                    Err(_) => return Vec::new(),
                }
            }
        }
    });
    rsx! {
        div { style:"display:flex;flex-wrap:wrap;gap:10px;max-height:90px;overflow:auto;padding:8px;background:#10151b;",
            strong {"{name} · phrase preview only"}
            if let Some(points) = rows.read().as_ref() {
                if points.is_empty() { span { "No shared onsets" } }
                for point in points {
                    span { "data-anchor":"onset", style:"color:#b5cbe0;",
                        {format!("{:.3} → {:.3} s  ({:+.1} ms)",point.source,point.reference,(point.reference-point.source)*1000.)}
                    }
                }
            } else { span {"Matching onsets…"} }
        }
    }
}
