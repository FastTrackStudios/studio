//! The listening pair lives with the device. Solo routing lives with the song.
use crate::screen::{Screen, ScreenHandle};
use actions::Action;
use audio_device::{ListenMode as Mode, MonitorSwitch as Switch, OutputAction};
use dioxus::prelude::*;
use mixer::SoloMode;

/// How wide the bar's button is, px: the longest it says (`RIGHT CUT`), so
/// Dim or Cut moves nothing beside it.
pub(crate) const WIDTH: f64 = 70.;

/// What a solo is heard on, when it isn't in place.
fn listening(solo: SoloMode) -> Option<&'static str> {
    match solo {
        SoloMode::Pfl => Some("PFL"),
        SoloMode::Afl => Some("AFL"),
        SoloMode::InPlace | SoloMode::IgnoreRouting => None,
    }
}

/// What the bar's button says: what's heard (PFL or AFL for plain stereo),
/// then the level, or Cut or Dim in its place.
fn says(m: audio_device::Monitor, solo: SoloMode) -> String {
    let mode = match m.mode {
        Mode::Stereo => listening(solo).unwrap_or("MON"),
        Mode::Mono => "MONO",
        Mode::Difference => "L−R",
        Mode::Left => "LEFT",
        Mode::Right => "RIGHT",
    };
    if m.cut {
        format!("{mode} CUT")
    } else if m.dim {
        format!("{mode} DIM")
    } else {
        format!("{mode} {}", m.level_db)
    }
}

#[component]
pub(crate) fn Button(screen: ScreenHandle) -> Element {
    let screen = screen.0;
    let m = (screen.monitor)();
    let mut open = screen.monitor_open;
    let project = screen.project.read();
    let solo = listening(project.mixer.solo_mode);
    let heard = solo.map_or_else(String::new, |solo| format!(", {solo}"));
    let face = says(m, project.mixer.solo_mode);
    let bg = if m.cut {
        "#a83a45"
    } else if m.dim || (solo.is_some() && project.mixer.soloing()) {
        "#985516"
    } else if m.mode != Mode::Stereo || m.level_db != 0 || open() {
        "#175e9e"
    } else {
        "#26282d"
    };
    rsx! {
        button{"data-monitor":"open",title:"Monitor outputs 1–2: {m.level_db} dB{heard}",style:"flex:none;box-sizing:border-box;width:{WIDTH}px;height:22px;padding:0;display:flex;align-items:center;justify-content:center;background:{bg};color:#e8e9ec;border:1px solid #2a2c31;border-radius:5px;font-family:inherit;font-size:12px;font-weight:500;line-height:1;white-space:nowrap;cursor:pointer;",
            onclick:move |_|open.toggle(),"{face}"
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

/// A cue is a return outside the main mix. Its name, balance and output
/// routing live with ordinary tracks, so rename, undo and recall all work.
fn cues(song: &project::ProjectState) -> impl Iterator<Item = &track::Track> {
    song.tracks.all().iter().filter(|t| {
        !song.routing.parent_send(t.id)
            && song.routing.receives(t.id).any(|s| s.audio.is_some())
            && !song.routing.sends_from(t.id).any(|s| s.to_track_id().is_some())
    })
}

/// Copy the top-level mix once. A folder already contains its children.
/// Pre-fader sends let the two balances diverge from here on.
fn new_cue(song: &project::ProjectState, name: &str) -> Vec<Action> {
    use routing::{RoutingAction, Send, Tap};
    let id = song.next_track();
    let track = track::Track::new(id, name);
    let mut actions = vec![
        Action::Track(track::TrackAction::AddTrack { track }),
        Action::Routing(RoutingAction::SetParentSend { track: id, on: false }),
    ];
    let sources = song
        .tracks
        .all()
        .iter()
        .filter(|t| t.parent.is_none() && song.routing.parent_send(t.id) && !song.vca_control(t.id));
    actions.extend(sources.zip(song.next_sends()).map(|(source, send)| {
        let strip = song.mixer.strip(source.id);
        Action::Routing(RoutingAction::AddSend {
            send: Send {
                tap: Tap::PreFader,
                gain: strip.gain,
                pan: strip.pan,
                muted: strip.muted,
                ..Send::to_track(send, source.id, id).beside()
            },
        })
    }));
    actions
}

#[component]
fn Controls() -> Element {
    crate::screen::use_dialog_keys();
    let screen: Screen = use_context();
    let mut open = screen.monitor_open;
    let mut typed = use_signal(|| None::<String>);
    let m = (screen.monitor)();
    let solo = screen.project.read().mixer.solo_mode;
    let mut typed_name = use_signal(String::new);
    let project = screen.project.read();
    let buses: Vec<_> = cues(&project)
        .map(|t| (t.id, t.name.clone(), solo == SoloMode::Afl && project.mixer.strip(t.id).soloed))
        .collect();
    let taken = |name: &str| project.tracks.all().iter().any(|t| t.name == name);
    let suggested = (1..).map(|n| format!("Cue {n}")).find(|s| !taken(s)).unwrap();
    let chosen = if typed_name.read().trim().is_empty() {
        suggested.clone()
    } else {
        typed_name.read().trim().to_owned()
    };
    let can_add = !taken(&chosen)
        && project
            .tracks
            .all()
            .iter()
            .any(|t| t.parent.is_none() && project.routing.parent_send(t.id) && !project.vca_control(t.id));
    let cue_active = buses.iter().any(|(_, _, active)| *active);
    drop(project);
    let change = screen.clone();
    let dispatch = screen.clone();
    let send = move |action| dispatch.run_action(action);
    let switch = move |control| Action::AudioOutput(OutputAction::ToggleMonitor { control });
    const ROW: &str = "display:flex;gap:5px;align-items:center;";
    const KEY: &str =
        "border:0;border-radius:4px;color:#f5f7fc;background:#373c43;padding:7px 10px;font-size:13px;flex:1;white-space:nowrap;";
    rsx! {
        div{style:"position:absolute;inset:0;z-index:900;display:flex;align-items:flex-start;justify-content:center;",
            onmousedown:move |_|open.set(false),
            onkeydown:move|e|if e.key().to_string()=="Escape"{open.set(false);e.stop_propagation()},
            components::OnTop{on_close:move |()|open.set(false)}
            div{style:"margin-top:8px;box-sizing:border-box;width:min(392px,100%);max-height:calc(100% - 16px);overflow:auto;padding:16px;display:flex;flex-direction:column;gap:10px;background:#202328;border:1px solid #50555e;border-radius:8px;color:#edf1f6;font-size:13px;box-shadow:0 8px 24px #0009;",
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
                div {style:ROW,
                    strong {style:"flex:1;", "Monitor source"}
                    button {style:KEY,"data-monitor":"master",title:"Clear solos to hear the master",onclick:{let send=send.clone();move |_|send(Action::Mixer(mixer::MixerAction::ClearSolo))},"Master"}
                }
                for (id,name,active) in buses {
                    {let bg=if active{"#176cbc"}else{"#373c43"}; let listen=screen.clone(); let mut sheet=screen.render_sheet; let mut faders=screen.send_faders;rsx!{
                        div {key:"{id.0}",style:ROW,
                            button {style:"{KEY}background:{bg};min-width:0;overflow:hidden;text-overflow:ellipsis;",title:"Listen to {name} alone via AFL","data-monitor":"cue-{id.0}",
                                onclick:move |_|listen.run_actions(vec![
                                    Action::Mixer(mixer::MixerAction::SetSoloMode{mode:SoloMode::Afl}),
                                    Action::Mixer(mixer::MixerAction::SoloOnly{id}),
                                ]),"{name}"}
                            button {style:KEY,"data-monitor":"faders-{id.0}",onclick:move |_|{ faders.set(Some(id)); open.set(false); },"On faders"}
                            button {style:KEY,"data-monitor":"export-{id.0}",title:"Render {name} alone after its fader",onclick:move |_|{
                                let mut setup=sheet.peek().opened();
                                setup.stems=Some(vec![id]);
                                setup.cue=true;
                                sheet.set(setup);
                                open.set(false);
                            },"Export…"}
                        }
                    }}
                }
                div {style:ROW,
                    input {style:"{KEY}min-width:0;background:#15181d;",placeholder:"Cue name",value:"{typed_name}",oninput:move |e|typed_name.set(e.value()),onkeydown:move |e|e.stop_propagation()}
                    button {style:KEY,"data-monitor":"new-cue",disabled:!can_add,onclick:move |_|{
                        let actions=new_cue(&screen.project.peek(),&chosen);
                        screen.run_actions(actions);
                        typed_name.set(String::new());
                    },"New cue"}
                }
                strong{style:"margin-top:5px;","Track solo"}
                div{style:ROW,
                    for (label,mode) in [("In place",SoloMode::InPlace),("Direct",SoloMode::IgnoreRouting),("PFL",SoloMode::Pfl),("AFL",SoloMode::Afl)]{
                        {let bg=if mode==solo{"#176cbc"}else{"#373c43"};let change=change.clone();rsx!{
                            button{style:"{KEY}background:{bg};","data-monitor":"{mode:?}",onclick:move |_|{ let action=Action::Mixer(mixer::MixerAction::SetSoloMode{mode}); if cue_active && mode!=solo {change.run_actions(vec![Action::Mixer(mixer::MixerAction::ClearSolo),action])}else{change.run_action(action)} },"{label}"}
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
    use audio_device::Monitor;

    #[test]
    fn dim_or_cut_takes_the_levels_place_and_pfl_the_modes() {
        let down = Monitor {
            level_db: -12,
            ..Monitor::default()
        };
        let dimmed = Monitor { dim: true, ..down };
        let cut = Monitor { cut: true, ..dimmed };
        for (m, solo, face) in [
            (down, SoloMode::InPlace, "MON -12"),
            (dimmed, SoloMode::InPlace, "MON DIM"),
            (cut, SoloMode::InPlace, "MON CUT"),
            (down, SoloMode::Pfl, "PFL -12"),
            (dimmed, SoloMode::Afl, "AFL DIM"),
            (Monitor { mode: Mode::Mono, ..cut }, SoloMode::Pfl, "MONO CUT"),
        ] {
            assert_eq!(says(m, solo), face);
        }
    }
}
