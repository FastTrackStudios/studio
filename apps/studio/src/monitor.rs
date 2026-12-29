//! The listening pair lives with the device. Solo routing lives with the song.
use crate::screen::{Screen, ScreenHandle};
use actions::Action;
use audio_device::{ListenMode as Mode, MonitorSwitch as Switch, OutputAction};
use dioxus::prelude::*;
use mixer::SoloMode;
use window_parts::{Button as Press, Choices, Field, Head, look};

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
    const ROW: &str = "display:flex; gap:8px; align-items:center;";
    const WIDE: &str = "flex:1 1 0;";
    const MODES: [(&str, Mode); 5] = [
        ("Stereo", Mode::Stereo),
        ("Mono", Mode::Mono),
        ("L−R", Mode::Difference),
        ("L", Mode::Left),
        ("R", Mode::Right),
    ];
    const SOLOS: [(&str, SoloMode); 4] = [
        ("In place", SoloMode::InPlace),
        ("Direct", SoloMode::IgnoreRouting),
        ("PFL", SoloMode::Pfl),
        ("AFL", SoloMode::Afl),
    ];
    // Lit as a desk's own: dimmed amber, cut red.
    let dimmed = if m.dim { "background:#995314; border-color:#995314;" } else { "" };
    let silent = if m.cut { "background:#b4323a; border-color:#b4323a;" } else { "" };
    let (picks, dims, cuts, quieter, louder, refer, keeps, solos) = (
        send.clone(),
        send.clone(),
        send.clone(),
        send.clone(),
        send.clone(),
        send.clone(),
        send.clone(),
        send.clone(),
    );
    rsx! {
        div {
            style: "position:absolute; inset:0; z-index:900; display:flex; align-items:flex-start; justify-content:center;",
            onmousedown: move |_| open.set(false),
            onkeydown: move |e| if e.key().to_string() == "Escape" {
                open.set(false);
                e.stop_propagation();
            },
            components::OnTop { on_close: move |()| open.set(false) }
            div {
                class: "fts-w-box",
                style: "margin-top:8px; width:360px;",
                onmousedown: move |e| e.stop_propagation(),
                Head { title: "Monitor 1–2", onclose: move |()| open.set(false) }
                Choices {
                    names: MODES.map(|(name, _)| name.to_owned()).to_vec(),
                    lit: MODES.iter().position(|(_, mode)| *mode == m.mode).into_iter().collect::<Vec<_>>(),
                    mark: "monitor",
                    onpick: move |n: usize| picks(Action::AudioOutput(OutputAction::SetMonitor {
                        mode: MODES.get(n).map(|(_, mode)| *mode),
                        dim: None,
                        cut: None,
                        dim_db: None,
                        level_db: None,
                        reference_db: None,
                    })),
                }
                div { style: ROW,
                    Press { "data-monitor": "Dim", aria_pressed: "{m.dim}", style: "{WIDE} {dimmed}", onpress: move |()| dims(switch(Switch::Dim)), "Dim {m.dim_db} dB" }
                    Press { "data-monitor": "Cut", aria_pressed: "{m.cut}", style: "{WIDE} {silent}", onpress: move |()| cuts(switch(Switch::Cut)), "Cut" }
                }
                div { style: ROW,
                    Press { style: WIDE, title: "Quieter", aria_label: "Quieter", onpress: move |()| quieter(switch(Switch::Quieter)), "−" }
                    if let Some(text) = typed() {
                        div {
                            style: "flex:2 1 0; display:flex;",
                            onfocusout: move |_| typed.set(None),
                            onkeydown: move |e| if e.key().to_string() == "Escape" {
                                e.stop_propagation();
                                typed.set(None);
                            },
                            Field {
                                value: text.clone(),
                                first: true,
                                style: "flex:1 1 0; text-align:center;",
                                oninput: move |said| typed.set(Some(said)),
                                onenter: move |()| if let Ok(db) = text.trim().parse::<i16>() {
                                    send(level(Some(db), None));
                                    typed.set(None);
                                },
                            }
                        }
                    } else {
                        div {
                            style: "flex:2 1 0; height:28px; display:flex; align-items:center; justify-content:center; border-radius:6px; background:{look::GROUND}; font-variant-numeric:tabular-nums;",
                            title: "Double-click for unity, Alt+double-click to type dB",
                            ondoubleclick: move |e: MouseEvent| if e.modifiers().alt() { typed.set(Some(m.level_db.to_string())) } else { send(level(Some(0), None)) },
                            "{m.level_db} dB"
                        }
                    }
                    Press { style: WIDE, title: "Louder", aria_label: "Louder", onpress: move |()| louder(switch(Switch::Louder)), "+" }
                }
                div { style: ROW,
                    Press { style: WIDE, onpress: move |()| refer(switch(Switch::Reference)), "Ref {m.reference_db} dB" }
                    Press { style: WIDE, onpress: move |()| keeps(level(None, Some(m.level_db))), "Set reference" }
                }
                span { class: "fts-w-note", "Track solo" }
                Choices {
                    names: SOLOS.map(|(name, _)| name.to_owned()).to_vec(),
                    lit: SOLOS.iter().position(|(_, mode)| *mode == solo).into_iter().collect::<Vec<_>>(),
                    mark: "monitor",
                    onpick: move |n: usize| if let Some((_, mode)) = SOLOS.get(n) { solos(Action::Mixer(mixer::MixerAction::SetSoloMode { mode: *mode })) },
                }
            }
        }
    }
}
