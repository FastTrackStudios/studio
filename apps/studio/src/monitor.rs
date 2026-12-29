//! The listening pair lives with the device. Solo routing lives with the song.
use crate::screen::{Screen, ScreenHandle};
use actions::Action;
use audio_device::{ListenMode as Mode, MonitorSwitch as Switch, OutputAction};
use dioxus::prelude::*;
use mixer::SoloMode;

#[component]
pub(crate) fn Button(screen: ScreenHandle) -> Element {
    let screen = screen.0;
    let m = (screen.monitor)();
    let mut open = screen.monitor_open;
    let project = screen.project.read();
    let solo = match project.mixer.solo_mode {
        SoloMode::Pfl => " PFL",
        SoloMode::Afl => " AFL",
        _ => "",
    };
    let mode = match m.mode {
        Mode::Stereo => "MON",
        Mode::Mono => "MONO",
        Mode::Difference => "L−R",
        Mode::Left => "LEFT",
        Mode::Right => "RIGHT",
    };
    let dim = if m.dim { " DIM" } else { "" };
    let cut = if m.cut { " CUT" } else { "" };
    let bg = if m.cut {
        "#a83a45"
    } else if m.dim || (!solo.is_empty() && project.mixer.soloing()) {
        "#985516"
    } else if m.mode != Mode::Stereo || m.level_db != 0 || open() {
        "#175e9e"
    } else {
        "#26282d"
    };
    rsx! {
        button{"data-monitor":"open",title:"Monitor outputs 1–2",style:"box-sizing:border-box;height:22px;padding:0 8px;background:{bg};color:#e8e9ec;border:1px solid #2a2c31;border-radius:5px;font-family:inherit;font-size:12px;font-weight:500;line-height:1;white-space:nowrap;cursor:pointer;",
            onclick:move |_|open.toggle(),"{mode} {m.level_db}{dim}{cut}{solo}"
        }
    }
}

fn level(level_db: Option<i16>, reference_db: Option<i16>) -> Action {
    Action::AudioOutput(OutputAction::SetMonitor {
        mode: None,
        dim: None,
        cut: None,
        dim_db: None,
        level_db,
        reference_db,
    })
}

#[component]
pub(crate) fn Window() -> Element {
    let screen: Screen = use_context();
    rsx! {if (screen.monitor_open)(){Controls{}}}
}

#[component]
fn Controls() -> Element {
    crate::screen::use_dialog_keys();
    let screen: Screen = use_context();
    let mut open = screen.monitor_open;
    let mut typed = use_signal(|| None::<String>);
    let m = (screen.monitor)();
    let solo = screen.project.read().mixer.solo_mode;
    let send = move |action| screen.run_action(action);
    let switch = move |control| Action::AudioOutput(OutputAction::ToggleMonitor { control });
    const ROW: &str = "display:flex;gap:5px;align-items:center;";
    const KEY: &str =
        "border:0;border-radius:4px;color:#f5f7fc;background:#373c43;padding:7px 10px;font-size:13px;flex:1;white-space:nowrap;";
    rsx! {
        div{style:"position:absolute;inset:0;z-index:900;display:flex;align-items:flex-start;justify-content:center;",
            onmousedown:move |_|open.set(false),
            onkeydown:move|e|if e.key().to_string()=="Escape"{open.set(false);e.stop_propagation()},
            components::OnTop{on_close:move |()|open.set(false)}
            div{style:"margin-top:8px;width:360px;padding:16px;display:flex;flex-direction:column;gap:10px;background:#202328;border:1px solid #50555e;border-radius:8px;color:#edf1f6;font-size:13px;box-shadow:0 8px 24px #0009;",
                onmousedown:move|e|e.stop_propagation(),
                div{style:ROW,
                    strong{style:"flex:1;","Monitor   1–2"}
                    button{style:"color:white;background:transparent;border:0;",autofocus:true,onclick:move |_|open.set(false),"×"}
                }
                div{style:ROW,
                    for (label,mode) in [("Stereo",Mode::Stereo),("Mono",Mode::Mono),("L−R",Mode::Difference),("L",Mode::Left),("R",Mode::Right)]{
                        {let bg=if mode==m.mode{"#176cbc"}else{"#373c43"};let send=send.clone();rsx!{
                            button{style:"{KEY}background:{bg};","data-monitor":"{mode:?}",
                                onclick:move |_|send(Action::AudioOutput(OutputAction::SetMonitor{mode:Some(mode),dim:None,cut:None,dim_db:None,level_db:None,reference_db:None})),
                                "{label}"
                            }
                        }}
                    }
                }
                div{style:ROW,
                    for (label,control,bg) in [(format!("Dim  {} dB",m.dim_db),Switch::Dim,if m.dim{"#995314"}else{"#373c43"}),("Cut".into(),Switch::Cut,if m.cut{"#ac3743"}else{"#373c43"})]{
                        {let send=send.clone();rsx!{button{style:"{KEY}background:{bg};","data-monitor":"{control:?}",onclick:move |_|send(switch(control)),"{label}"}}}
                    }
                }
                div{style:ROW,
                    button{style:KEY,onclick:{let send=send.clone();move |_|send(switch(Switch::Quieter))},"−"}
                    if let Some(text)=typed(){
                        input{style:"{KEY}flex:2;min-width:0;text-align:center;background:#15181d;",autofocus:true,value:"{text}",
                            oninput:move |e|typed.set(Some(e.value())),
                            onblur:move |_|typed.set(None),
                            onkeydown:{let send=send.clone();move|e:KeyboardEvent|{
                                e.stop_propagation();
                                if e.key().to_string()=="Enter" && let Ok(db)=text.trim().parse::<i16>(){send(level(Some(db),None));typed.set(None);}
                                if e.key().to_string()=="Escape"{typed.set(None);}
                            }}
                        }
                    }else{
                        button{style:"{KEY}flex:2;background:#15181d;font-variant-numeric:tabular-nums;",title:"Double-click for unity, Alt+double-click to type dB",
                            ondoubleclick:{let send=send.clone();move |e:MouseEvent|if e.modifiers().alt(){typed.set(Some(m.level_db.to_string()))}else{send(level(Some(0),None))}},"{m.level_db} dB"}
                    }
                    button{style:KEY,onclick:{let send=send.clone();move |_|send(switch(Switch::Louder))},"+"}
                }
                div{style:ROW,
                    button{style:KEY,onclick:{let send=send.clone();move |_|send(switch(Switch::Reference))},"Ref  {m.reference_db} dB"}
                    button{style:KEY,onclick:{let send=send.clone();move |_|send(level(None,Some(m.level_db)))},"Set reference"}
                }
                strong{style:"margin-top:5px;","Track solo"}
                div{style:ROW,
                    for (label,mode) in [("In place",SoloMode::InPlace),("Direct",SoloMode::IgnoreRouting),("PFL",SoloMode::Pfl),("AFL",SoloMode::Afl)]{
                        {let bg=if mode==solo{"#176cbc"}else{"#373c43"};let send=send.clone();rsx!{
                            button{style:"{KEY}background:{bg};","data-monitor":"{mode:?}",onclick:move |_|send(Action::Mixer(mixer::MixerAction::SetSoloMode{mode})),"{label}"}
                        }}
                    }
                }
            }
        }
    }
}
