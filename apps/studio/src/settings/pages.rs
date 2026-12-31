use super::*;
use device_settings::{EditingDefaults, ExportDefaults, RecordingDefaults, RecoveryDefaults};

/// What a setting that's on or off is a [`Choice`] of.
const ON_OFF: &[(u32, &str)] = &[(0, "Off"), (1, "On")];

#[component]
fn Choice(
    label: &'static str,
    group: &'static str,
    field: &'static str,
    value: u32,
    options: &'static [(u32, &'static str)],
    #[props(default)] flag: bool,
) -> Element {
    let apply = use_context::<Apply>().0;
    // On or off is a switch, on every page.
    if options == ON_OFF {
        return rsx! {
            Field{label,
                Toggle{mark:field,on:value!=0,ontoggle:move |on:bool|{
                    let value=if flag{json!(on)}else{json!(u32::from(on))};
                    apply.call(json!({(group):{(field):value}}));
                }}
            }
        };
    }
    rsx! {
        Field{label,
            Segments{mark:field,values:options.iter().map(|p|p.0).collect::<Vec<_>>(),on:Some(value),
                words:move |n:u32|options.iter().find(|p|p.0==n).map_or("",|p|p.1).to_owned(),
                onpick:move |n:u32|{
                    let value=if flag{json!(n!=0)}else{json!(n)};
                    apply.call(json!({(group):{(field):value}}));
                }}
        }
    }
}

#[component]
fn Text(
    label: &'static str,
    group: &'static str,
    field: &'static str,
    #[props(default)] channel: Option<String>,
    value: String,
    default: &'static str,
    hint: String,
) -> Element {
    let apply = use_context::<Apply>().0;
    let mut draft = use_signal(|| None::<String>);
    let shown = draft().unwrap_or(value);
    let channel = use_signal(move || channel);
    let mut commit = move || {
        let text = draft.take();
        if let Some(text) = text {
            let value = if text.trim().is_empty() { default } else { text.trim() };
            if let Some(name) = channel.read().as_ref() {
                apply.call(json!({"recording":{"input_name":{"channel":name,"label":value}}}));
            } else {
                apply.call(json!({(group):{(field):value}}));
            }
        }
    };
    rsx! {
        Field{label,
            input{style:INPUT,aria_label:label,value:"{shown}",placeholder:hint,
                oninput:move|e|draft.set(Some(e.value())),
                onblur:move |_|commit(),
                ondoubleclick:move |_|{draft.set(Some(default.into()));commit();},
                onkeydown:move |e|{
                    e.stop_propagation();
                    match e.key().to_string().as_str(){
                        "Enter"=>commit(),
                        "Escape"=>draft.set(None),
                        _=>{}
                    }
                }
            }
        }
    }
}

#[component]
pub(super) fn Recovery(p: RecoveryDefaults) -> Element {
    rsx! {
        Group{title:"Recovery",
            Choice{label:"Autosave",group:"recovery",field:"minutes", value:p.minutes,options:&[(0,"Off"),(1,"1 min"),(5,"5 min"),(10,"10 min"),(30,"30 min")]}
            Note{"Saves a recovery copy of changed songs without replacing the original."}
            Choice{label:"Copies per song",group:"recovery",field:"copies",value:p.copies,options:&[(3,"3"),(5,"5"),(10,"10"),(25,"25"),(50,"50")]}
            Text{label:"Backup folder",group:"recovery",field:"folder",value:p.folder,default:"",hint:"Backups in the song folder"}
            Choice{label:"Undo steps",group:"recovery",field:"undo",value:p.undo,options:&[(25,"25"),(50,"50"),(100,"100"),(250,"250"),(500,"500")]}
        }
    }
}

#[component]
pub(super) fn Export(p: ExportDefaults) -> Element {
    let apply = use_context::<Apply>().0;
    rsx! {
        Group{title:"Render defaults",
            Field{label:"Format",Segments{mark:"aiff",values:vec![0,1],on:Some(u32::from(p.aiff)),words:|n:u32|if n==0{"WAV".to_string()}else{"AIFF".to_string()},onpick:move|n:u32|{
                let sample=if n==1 && p.sample==3 {1}else{p.sample};
                apply.call(json!({"export_defaults":{"aiff":n==1,"sample":sample}}));
            }}}
            if p.aiff {
                Choice{label:"Depth",group:"export_defaults",field:"sample",value:p.sample,options:&[(0,"16-bit"),(1,"24-bit"),(2,"32-bit")]}
            }else{
                Choice{label:"Depth",group:"export_defaults",field:"sample",value:p.sample,options:&[(0,"16-bit"),(1,"24-bit"),(2,"32-bit"),(3,"32-bit float")]}
            }
            Choice{label:"Sample rate",group:"export_defaults",field:"rate",value:p.rate,options:&[(44100,"44.1 kHz"),(48000,"48 kHz"),(88200,"88.2 kHz"),(96000,"96 kHz")]}
            Choice{label:"Channels",group:"export_defaults",field:"mono",flag:true,value:u32::from(p.mono),options:&[(0,"Stereo"),(1,"Mono")]}
            if p.sample!=3 {
                Choice{label:"Dither",group:"export_defaults",field:"dither",flag:true,value:u32::from(p.dither),options:&[(0,"Off"),(1,"Triangular")]}
            }
            Choice{label:"Level",group:"export_defaults",field:"level",value:p.level,options:&[(0,"As mixed"),(1,"−14 LUFS"),(2,"Peak −1 dBFS")]}
            Text{label:"Render folder",group:"export_defaults",field:"folder",value:p.folder,default:"Renders",hint:"Renders"}
            Text{label:"File name",group:"export_defaults",field:"pattern",value:p.pattern,default:"$project",hint:"$project"}
            Note{"Use $project, $track, $tracknumber or $region. The folder is in the song's, or a whole path (~ is your home)."}
        }
    }
}

#[component]
pub(super) fn Recording(p: RecordingDefaults, song: recording::RecordingSettings, audio: EventHandler<AudioChange>) -> Element {
    let apply = use_context::<Apply>().0;
    let inputs = use_context::<View>().engine.map(|e| e.physical_input_names()).unwrap_or_default();
    rsx! {
        Group{title:"Takes",
            Field{label:"WAV depth",Segments{mark:"depth",values:vec![32,24,16],on:Some(if p.pcm16{16}else if p.pcm24{24}else{32}),
                words:|bits:u32|if bits==32{"32-bit float".to_owned()}else{format!("{bits}-bit")},
                onpick:move|bits:u32|apply.call(json!({"recording":{"pcm24":bits==24,"pcm16":bits==16}}))
            }}
            Note{"32-bit float is the default. 24-bit and 16-bit clip above full scale; 16-bit is dithered."}
            Text{label:"Take name",group:"recording",field:"pattern",value:p.pattern,default:"$track",hint:"$track"}
            Note{"$track, $song, $date and $time say the take's own. Session adds the take number."}
            Text{label:"Recording folder",group:"recording",field:"folder",value:p.folder,default:"",hint:"Song media folder"}
            Choice{label:"Warn when less than",group:"recording",field:"warn_minutes",value:p.warn_minutes,options:&[(1,"1 min"),(5,"5 min"),(10,"10 min"),(30,"30 min")]}
            Choice{label:"Keep what you play",group:"recording",field:"keep_before",value:p.keep_before,options:&[(0,"Off"),(30,"30 s"),(60,"1 min"),(120,"2 min"),(300,"5 min")]}
            Note{"Armed audio inputs are kept in memory with nothing recording, so \"Capture what was just played\" can make a take of it. Many inputs are kept for less."}
        }
        Group{title:"Timing · this song",
            Field{label:"Click",Segments{mark:"click-when",values:vec![0,1,2,3],on:recording::ClickWhen::ALL.iter().position(|when|*when==song.click).and_then(|n|u32::try_from(n).ok()),
                words:|n:u32|["Always","Count-in","Pre-roll","Recording"][n as usize].to_owned(),
                onpick:move|n:u32|audio.call(AudioChange::Click(recording::ClickWhen::ALL[n as usize]))
            }}
            Field{label:"Count-in",Toggle{mark:"count-in",on:song.pre_roll.count_in,ontoggle:move|on|{if on && !song.pre_roll.on {audio.call(AudioChange::Roll(true,true));}audio.call(AudioChange::Count(on));}}}
            for (pre,roll,measures,label,mark,bars) in [(true,song.pre_roll.on,song.pre_roll.measures,"Pre-roll","pre-roll","pre-bars"),(false,song.post_roll.on,song.post_roll.measures,"Post-roll","post-roll","post-bars")]{
                Field{label,
                    Toggle{mark,on:roll,ontoggle:move|on|audio.call(AudioChange::Roll(pre,on))}
                    div{style:"margin-left:10px;",
                        Segments{mark:bars,values:vec![1,2,4,8],on:Some((measures*2.).round() as u32),
                            words:|v:u32|match v{1=>"½ bar".into(),2=>"1 bar".into(),_=>format!("{} bars",v/2)},onpick:move|v|audio.call(AudioChange::Bars(pre,v))}
                    }
                }
            }
        }
        Group{title:"Inputs",
            Choice{label:"Round-trip budget",group:"recording",field:"monitor_ms",value:p.monitor_ms,options:&[(6,"6 ms"),(10,"10 ms"),(20,"20 ms"),(50,"50 ms")]}
            Choice{label:"Low-latency monitoring",group:"recording",field:"low_latency",value:p.low_latency,options:&[(0,"Automatic"),(1,"Always"),(2,"Off")]}
            Note{"Automatic routes directly when mix delay exceeds 3 ms or the remaining budget. Changes apply at the next start."}
            Choice{label:"Monitor new tracks",group:"recording",field:"monitor",value:p.monitor,options:&[(0,"Off"),(1,"Auto"),(2,"On")]}
            if inputs.is_empty() { Field{label:"Input names","No open inputs"} }
            for name in inputs {
                Text{key:"{name}",label:"Input name",group:"recording",field:"inputs",channel:name.clone(),value:p.inputs.get(&name).cloned().unwrap_or_default(),default:"",hint:name.clone()}
            }
        }
    }
}

#[component]
pub(super) fn Edits(p: EditingDefaults) -> Element {
    rsx! {
        Group{title:"Arrangement",
            Choice{label:"Snap",group:"editing",field:"snap",flag:true,value:u32::from(p.snap),options:ON_OFF}
            Choice{label:"Ripple",group:"editing",field:"ripple",value:p.ripple,options:&[(0,"Off"),(1,"Track"),(2,"All tracks")]}
            Choice{label:"Double-click an item",group:"editing",field:"item_open",value:p.item_open,options:&[(0,"Open editor"),(1,"Select only")]}
        }
        Group{title:"Fades",
            Choice{label:"Split fade",group:"editing",field:"fade_ms",value:p.fade_ms,options:&[(0,"None"),(2,"2 ms"),(5,"5 ms"),(10,"10 ms"),(20,"20 ms")]}
            Choice{label:"Crossfade",group:"editing",field:"crossfade_ms",value:p.crossfade_ms,options:&[(2,"2 ms"),(5,"5 ms"),(10,"10 ms"),(20,"20 ms"),(50,"50 ms")]}
            Choice{label:"Fade shape",group:"editing",field:"shape",value:p.shape,options:&[(0,"Equal power"),(1,"Linear"),(2,"S-curve")]}
            Choice{label:"Auto-crossfade",group:"editing",field:"auto_crossfade",flag:true,value:u32::from(p.auto_crossfade),options:ON_OFF}
        }
    }
}
